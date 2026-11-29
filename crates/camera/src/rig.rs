//! `CameraRig`: modo actual, transiciones entre modos, cola de peticiones, cortes, pila push/pop,
//! efectos aditivos, zonas con nombre y estado guardable (`state::Persist`).
//!
//! Durante una transición se siguen actualizando los dos modos (el actual y el siguiente) y las poses se
//! mezclan con una curva: posición por slerp esférico alrededor del objetivo o lineal, orientación por slerp
//! y FOV (o alto ortográfico) lineal. En `k = 0` y `k = 1` la pose es exactamente la de cada extremo.
use crate::effects::Effects;
use crate::math::*;
use crate::modes::{self, CameraMode};
use crate::path::{PathEvent, PathMode};
use crate::{CameraCtx, CameraPose};
use glam::{Quat, Vec3};
use std::collections::{HashMap, VecDeque};

/// Curva de la mezcla de una transición, `t` y resultado en `[0,1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Linear,
    SmoothStep,
    /// Arranca lento (cuadrática).
    EaseIn,
    /// Termina lento (cuadrática).
    EaseOut,
    /// Lento en ambos extremos (cúbica).
    EaseInOut,
    /// Sin mezcla: se mantiene la pose de origen y salta al final de la duración.
    Cut,
}
impl Curve {
    pub fn eval(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Curve::Linear => t,
            Curve::SmoothStep => smoothstep(t),
            Curve::EaseIn => t * t,
            Curve::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            Curve::EaseInOut => if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 },
            Curve::Cut => if t >= 1.0 { 1.0 } else { 0.0 },
        }
    }
}
/// Interpolación de la posición del ojo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Interp {
    Linear,
    /// Gira la dirección objetivo->ojo con slerp y mezcla la distancia: la cámara "orbita" en vez de cortar camino.
    Spherical,
}

/// Cómo pasar de un modo a otro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransitionSpec {
    /// Duración en segundos; <= 0 = corte instantáneo.
    pub duration: f32,
    pub curve: Curve,
    pub interp: Interp,
}
impl TransitionSpec {
    pub fn new(duration: f32, curve: Curve, interp: Interp) -> TransitionSpec { TransitionSpec { duration, curve, interp } }
    /// Corte instantáneo.
    pub fn cut() -> TransitionSpec { TransitionSpec { duration: 0.0, curve: Curve::Cut, interp: Interp::Linear } }
    /// Mezcla suave (`smoothstep`, esférica).
    pub fn smooth(duration: f32) -> TransitionSpec { TransitionSpec { duration, curve: Curve::SmoothStep, interp: Interp::Spherical } }
}

/// Mezcla dos poses con el factor ya curvado `k` en `[0,1]`.
pub fn blend_pose(a: &CameraPose, b: &CameraPose, k: f32, interp: Interp) -> CameraPose {
    if k <= 0.0 { return *a; }
    if k >= 1.0 { return *b; }
    let (qa, qb) = (a.rotation(), b.rotation());
    let q = qa.slerp(qb, k);
    let (oa, ob) = (a.eye - a.target, b.eye - b.target);
    let (la, lb) = (oa.length(), ob.length());
    let eye = match interp {
        Interp::Spherical if la > 1e-4 && lb > 1e-4 => {
            let pivot = a.target.lerp(b.target, k);
            let (da, db) = (oa / la, ob / lb);
            let dir = Quat::IDENTITY.slerp(Quat::from_rotation_arc(da, db), k) * da;
            pivot + dir * (la + (lb - la) * k)
        }
        _ => a.eye.lerp(b.eye, k),
    };
    // proyección: si alguna es ortográfica se mezcla el alto equivalente a la distancia al objetivo
    let dist = a.distance() + (b.distance() - a.distance()) * k;
    let height = |p: &CameraPose| p.ortho_height.unwrap_or_else(|| 2.0 * p.distance().max(1e-3) * (p.fov_y * 0.5).tan());
    let (fov_y, ortho_height) = if a.ortho_height.is_none() && b.ortho_height.is_none() {
        (a.fov_y + (b.fov_y - a.fov_y) * k, None)
    } else {
        let h = height(a) + (height(b) - height(a)) * k;
        if k >= 0.5 { (b.fov_y, Some(h)) } else { (2.0 * (h * 0.5 / dist.max(1e-3)).atan(), None) }
    };
    let mut p = CameraPose { eye, target: eye, up: Vec3::Y, fov_y, ortho_height, near: a.near + (b.near - a.near) * k, far: a.far + (b.far - a.far) * k, hide_target: if k < 0.5 { a.hide_target } else { b.hide_target } };
    p = p.with_rotation(q, dist.max(1e-3));
    p
}

enum Kind { Switch, Push, Pop }
struct Request { mode: Option<Box<dyn CameraMode>>, spec: TransitionSpec, kind: Kind }
struct Active { to: Box<dyn CameraMode>, spec: TransitionSpec, elapsed: f32, kind: Kind }

/// Gestor de cámara de la partida.
pub struct CameraRig {
    current: Box<dyn CameraMode>,
    active: Option<Active>,
    queue: VecDeque<Request>,
    stack: Vec<Box<dyn CameraMode>>,
    /// Efectos aditivos (públicos para añadir temblores, golpes, mirar a un punto...).
    pub effects: Effects,
    zone: Option<String>,
    zones: HashMap<String, Box<dyn CameraMode>>,
    factories: HashMap<String, Box<dyn Fn() -> Box<dyn CameraMode>>>,
    snap_pending: bool,
    pose: CameraPose,
}

impl CameraRig {
    /// Rig que empieza en `mode`.
    pub fn new(mode: Box<dyn CameraMode>) -> CameraRig {
        CameraRig { current: mode, active: None, queue: VecDeque::new(), stack: Vec::new(), effects: Effects::new(), zone: None, zones: HashMap::new(), factories: HashMap::new(), snap_pending: true, pose: CameraPose::default() }
    }
    /// Registra cómo crear un modo propio del juego para poder restaurarlo desde un guardado.
    pub fn register_kind(&mut self, kind: &str, make: impl Fn() -> Box<dyn CameraMode> + 'static) { self.factories.insert(kind.to_string(), Box::new(make)); }

    // --- consulta
    /// Tipo del modo actual (el de origen mientras dura una transición).
    pub fn kind(&self) -> &'static str { self.current.kind() }
    pub fn current(&self) -> &dyn CameraMode { self.current.as_ref() }
    /// Acceso tipado al modo actual (para pasarle órdenes: `rotate_step`, `orbit`...).
    pub fn mode_mut<T: CameraMode>(&mut self) -> Option<&mut T> { self.current.as_any_mut().downcast_mut::<T>() }
    pub fn mode_ref<T: CameraMode>(&self) -> Option<&T> { self.current.as_any().downcast_ref::<T>() }
    /// `Some(progreso 0..1)` mientras hay una transición en curso (progreso lineal, sin curva).
    pub fn transition_progress(&self) -> Option<f32> { self.active.as_ref().map(|a| if a.spec.duration <= 0.0 { 1.0 } else { (a.elapsed / a.spec.duration).clamp(0.0, 1.0) }) }
    pub fn in_transition(&self) -> bool { self.active.is_some() }
    pub fn queued(&self) -> usize { self.queue.len() }
    pub fn stack_depth(&self) -> usize { self.stack.len() }
    /// Última pose calculada (con efectos).
    pub fn pose(&self) -> &CameraPose { &self.pose }
    /// Cámara de `render` de la última pose.
    pub fn render_camera(&self) -> render::Camera { self.pose.to_render() }
    pub fn zone(&self) -> Option<&str> { self.zone.as_deref() }

    // --- órdenes
    /// Pide pasar a `mode`; si hay una transición en curso, queda en cola.
    pub fn request(&mut self, mode: Box<dyn CameraMode>, spec: TransitionSpec) { self.queue.push_back(Request { mode: Some(mode), spec, kind: Kind::Switch }); }
    /// Cambio instantáneo ahora mismo: aborta la transición en curso (la cola se conserva) y descarta el modo anterior.
    pub fn cut(&mut self, mode: Box<dyn CameraMode>) {
        self.active = None;
        self.current = mode;
        self.snap_pending = true;
    }
    /// Como `request`, pero guarda el modo actual en la pila para volver con [`CameraRig::pop`].
    pub fn push(&mut self, mode: Box<dyn CameraMode>, spec: TransitionSpec) { self.queue.push_back(Request { mode: Some(mode), spec, kind: Kind::Push }); }
    /// Vuelve al modo guardado por el último `push` (sin efecto si la pila está vacía).
    pub fn pop(&mut self, spec: TransitionSpec) { self.queue.push_back(Request { mode: None, spec, kind: Kind::Pop }); }
    /// Descarta las peticiones pendientes (no la transición en curso).
    pub fn clear_queue(&mut self) { self.queue.clear(); }

    // --- zonas
    /// Registra una zona con nombre: al entrar se pasa a una copia de `mode`.
    pub fn add_zone(&mut self, name: &str, mode: Box<dyn CameraMode>) { self.zones.insert(name.to_string(), mode); }
    /// Entra en la zona `name` con la transición dada. Devuelve `false` si no existe; si ya se está en ella, no hace nada.
    pub fn enter_zone(&mut self, name: &str, spec: TransitionSpec) -> bool {
        let Some(m) = self.zones.get(name) else { return false };
        if self.zone.as_deref() != Some(name) {
            let m = m.clone_box();
            self.request(m, spec);
            self.zone = Some(name.to_string());
        }
        true
    }
    /// Sale de la zona actual hacia `mode` (la cámara de juego).
    pub fn leave_zone(&mut self, mode: Box<dyn CameraMode>, spec: TransitionSpec) { self.zone = None; self.request(mode, spec); }
    pub fn set_zone_name(&mut self, name: Option<&str>) { self.zone = name.map(str::to_string); }

    /// Eventos de ruta acumulados en los modos `path` (actual y en transición).
    pub fn take_path_events(&mut self) -> Vec<PathEvent> {
        let mut ev = Vec::new();
        if let Some(p) = self.current.as_any_mut().downcast_mut::<PathMode>() { ev.extend(p.take_events()); }
        if let Some(a) = &mut self.active {
            if let Some(p) = a.to.as_any_mut().downcast_mut::<PathMode>() { ev.extend(p.take_events()); }
        }
        ev
    }

    fn start_next(&mut self, ctx: &CameraCtx) {
        while self.active.is_none() {
            let Some(r) = self.queue.pop_front() else { break };
            let mut to = match r.kind {
                Kind::Pop => match self.stack.pop() { Some(m) => m, None => continue },
                _ => r.mode.expect("petición sin modo"),
            };
            to.snap(ctx);
            if r.spec.duration <= 0.0 {
                self.finish(Active { to, spec: r.spec, elapsed: 0.0, kind: r.kind });
            } else {
                self.active = Some(Active { to, spec: r.spec, elapsed: 0.0, kind: r.kind });
            }
        }
    }
    fn finish(&mut self, a: Active) {
        let old = std::mem::replace(&mut self.current, a.to);
        if let Kind::Push = a.kind { self.stack.push(old); }
    }

    /// Avanza `dt` y devuelve la pose final (modo/transición + efectos).
    pub fn update(&mut self, ctx: &CameraCtx, dt: f32) -> CameraPose {
        if self.snap_pending {
            self.current.snap(ctx);
            self.snap_pending = false;
        }
        self.start_next(ctx);
        let mut pose = self.current.update(ctx, dt);
        if let Some(a) = &mut self.active {
            a.elapsed += dt.max(0.0);
            let to_pose = a.to.update(ctx, dt);
            let t = (a.elapsed / a.spec.duration.max(1e-6)).min(1.0);
            pose = blend_pose(&pose, &to_pose, a.spec.curve.eval(t), a.spec.interp);
            if t >= 1.0 {
                let a = self.active.take().unwrap();
                pose = blend_pose(&pose, &to_pose, 1.0, a.spec.interp);
                self.finish(a);
                self.start_next(ctx);
            }
        }
        self.effects.update(dt, ctx.speed());
        self.pose = self.effects.apply(&pose);
        self.pose
    }
}

// --- estado guardable ---------------------------------------------------------------------------------------

fn block(out: &mut String, tag: &str, kind: &str, body: &str) {
    out.push_str(&format!("begin {tag} {kind}\n{body}"));
    if !body.ends_with('\n') && !body.is_empty() { out.push('\n'); }
    out.push_str("end\n");
}

impl CameraRig {
    /// Modo y pila "efectivos" para guardar: si hay transición en curso, se guarda el destino.
    fn resolved(&self) -> (&dyn CameraMode, Vec<&dyn CameraMode>) {
        let mut stack: Vec<&dyn CameraMode> = self.stack.iter().map(|m| m.as_ref()).collect();
        match &self.active {
            Some(a) => {
                if let Kind::Push = a.kind { stack.push(self.current.as_ref()); }
                (a.to.as_ref(), stack)
            }
            None => (self.current.as_ref(), stack),
        }
    }
    fn make(&self, kind: &str) -> Result<Box<dyn CameraMode>, String> {
        if let Some(f) = self.factories.get(kind) { return Ok(f()); }
        modes::builtin(kind).ok_or_else(|| format!("modo de cámara desconocido: `{kind}`"))
    }
}

impl state::Persist for CameraRig {
    /// Guarda modo actual (con su configuración y estado), pila, zona y efectos activos. La cola y la
    /// transición en curso no se guardan: se guarda el modo de destino.
    fn save_text(&self) -> String {
        let mut out = String::from("camera 1\n");
        if let Some(z) = &self.zone { out.push_str(&format!("zone {z}\n")); }
        let (cur, stack) = self.resolved();
        for m in stack { block(&mut out, "stack", m.kind(), &m.save_text()); }
        block(&mut out, "mode", cur.kind(), &cur.save_text());
        block(&mut out, "effects", "-", &self.effects.save_text());
        out
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        let mut zone = None;
        let mut mode: Option<Box<dyn CameraMode>> = None;
        let mut stack: Vec<Box<dyn CameraMode>> = Vec::new();
        let mut effects = Effects::new();
        let mut lines = text.lines();
        match lines.next().map(str::trim) {
            Some("camera 1") => {}
            Some(l) if l.starts_with("camera ") => return Err(format!("versión de cámara no soportada: `{l}`")),
            _ => return Err("falta la cabecera `camera 1`".into()),
        }
        while let Some(l) = lines.next() {
            let l = l.trim();
            if l.is_empty() || l.starts_with('#') { continue; }
            if let Some(z) = l.strip_prefix("zone ") { zone = Some(z.trim().to_string()); continue; }
            if let Some(rest) = l.strip_prefix("begin ") {
                let (tag, kind) = rest.split_once(' ').ok_or_else(|| format!("bloque inválido: `{l}`"))?;
                let mut body = String::new();
                let mut closed = false;
                for b in lines.by_ref() {
                    if b.trim() == "end" { closed = true; break; }
                    body.push_str(b);
                    body.push('\n');
                }
                if !closed { return Err(format!("bloque `{tag}` sin `end`")); }
                match tag {
                    "mode" | "stack" => {
                        let mut m = self.make(kind)?;
                        m.load_text(&body).map_err(|e| format!("modo `{kind}`: {e}"))?;
                        if tag == "mode" { mode = Some(m); } else { stack.push(m); }
                    }
                    "effects" => effects.load_text(&body).map_err(|e| format!("efectos: {e}"))?,
                    _ => {}
                }
                continue;
            }
            return Err(format!("línea no reconocida: `{l}`"));
        }
        let mode = mode.ok_or("falta el bloque `mode`")?;
        // todo se leyó bien: se aplica de una vez
        self.current = mode;
        self.stack = stack;
        self.effects = effects;
        self.zone = zone;
        self.active = None;
        self.queue.clear();
        self.snap_pending = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Shake;
    use crate::modes::{FirstPerson, FixedZone, Isometric, Orbit, ThirdPerson};
    use crate::NoCollider;
    use state::Persist;

    fn ctx() -> CameraCtx<'static> { CameraCtx::at(Vec3::new(1.0, 0.0, 2.0), &NoCollider) }
    fn pose_a() -> CameraPose { CameraPose { eye: Vec3::new(0.0, 2.0, 10.0), target: Vec3::ZERO, fov_y: 0.8, near: 0.1, far: 100.0, ..Default::default() } }
    fn pose_b() -> CameraPose { CameraPose { eye: Vec3::new(10.0, 4.0, 0.0), target: Vec3::new(0.0, 1.0, 0.0), fov_y: 1.2, near: 0.2, far: 200.0, hide_target: true, ..Default::default() } }

    #[test]
    fn extremos_exactos_en_todas_las_interpolaciones() {
        for i in [Interp::Linear, Interp::Spherical] {
            assert_eq!(blend_pose(&pose_a(), &pose_b(), 0.0, i), pose_a());
            assert_eq!(blend_pose(&pose_a(), &pose_b(), 1.0, i), pose_b());
        }
    }
    #[test]
    fn extremos_cercanos_se_parecen_a_cada_pose() {
        for i in [Interp::Linear, Interp::Spherical] {
            let a = blend_pose(&pose_a(), &pose_b(), 1e-4, i);
            let b = blend_pose(&pose_a(), &pose_b(), 1.0 - 1e-4, i);
            assert!((a.eye - pose_a().eye).length() < 0.05 && (a.target - pose_a().target).length() < 0.05);
            assert!((b.eye - pose_b().eye).length() < 0.05 && (b.target - pose_b().target).length() < 0.05);
        }
    }
    #[test]
    fn curvas_extremos_y_monotonia() {
        for c in [Curve::Linear, Curve::SmoothStep, Curve::EaseIn, Curve::EaseOut, Curve::EaseInOut, Curve::Cut] {
            assert_eq!(c.eval(0.0), 0.0, "{c:?}");
            assert_eq!(c.eval(1.0), 1.0, "{c:?}");
            let mut prev = 0.0;
            for i in 0..=1000 {
                let v = c.eval(i as f32 / 1000.0);
                assert!(v >= prev - 1e-6 && (0.0..=1.0).contains(&v), "{c:?} en {i}");
                prev = v;
            }
        }
        assert_eq!(Curve::Cut.eval(0.99), 0.0);
        assert!(Curve::EaseIn.eval(0.5) < 0.5 && Curve::EaseOut.eval(0.5) > 0.5);
    }
    #[test]
    fn la_mezcla_avanza_de_forma_monotona_en_posicion() {
        let mut prev = 0.0;
        for i in 0..=100 {
            let p = blend_pose(&pose_a(), &pose_b(), Curve::SmoothStep.eval(i as f32 / 100.0), Interp::Spherical);
            assert!(p.is_finite());
            let d = p.eye.distance(pose_a().eye);
            assert!(d >= prev - 1e-3, "distancia al origen no decrece: {d} < {prev}");
            prev = d;
        }
    }
    #[test]
    fn esferica_mantiene_la_distancia_al_objetivo_entre_los_extremos() {
        // dos poses con el mismo objetivo y la misma distancia: el slerp esférico no se acerca al centro (el lineal sí)
        let a = CameraPose { eye: Vec3::new(10.0, 0.0, 0.0), target: Vec3::ZERO, ..Default::default() };
        let b = CameraPose { eye: Vec3::new(-10.0, 0.0, 1e-3), target: Vec3::ZERO, ..Default::default() };
        let e = blend_pose(&a, &b, 0.5, Interp::Spherical);
        assert!((e.eye.length() - 10.0).abs() < 0.05, "{}", e.eye.length());
        assert!(blend_pose(&a, &b, 0.5, Interp::Linear).eye.length() < 1.0);
    }
    #[test]
    fn mezcla_de_proyeccion_ortografica_y_perspectiva_es_continua() {
        let a = CameraPose { eye: Vec3::new(0.0, 0.0, 10.0), target: Vec3::ZERO, fov_y: 1.0, ..Default::default() };
        let equiv = 2.0 * 10.0 * 0.5f32.tan();
        let b = CameraPose { ortho_height: Some(equiv), ..a };
        for k in [0.1, 0.49, 0.51, 0.9] {
            let p = blend_pose(&a, &b, k, Interp::Linear);
            let h = p.ortho_height.unwrap_or_else(|| 2.0 * p.distance() * (p.fov_y * 0.5).tan());
            assert!((h - equiv).abs() < 1e-3, "k {k}: {h} vs {equiv}");
        }
        assert!(blend_pose(&a, &b, 0.3, Interp::Linear).ortho_height.is_none());
        assert!(blend_pose(&a, &b, 0.7, Interp::Linear).ortho_height.is_some());
    }
    #[test]
    fn transicion_del_rig_dura_lo_pedido_y_termina_en_el_destino() {
        let mut rig = CameraRig::new(Box::new(FixedZone::new(Vec3::new(0.0, 3.0, 10.0), Vec3::ZERO, 0.8)));
        let c = ctx();
        rig.update(&c, 1.0 / 60.0);
        let origen = *rig.pose();
        let destino = FixedZone::new(Vec3::new(-8.0, 2.0, 0.0), Vec3::new(0.0, 1.0, 0.0), 1.1);
        rig.request(Box::new(destino.clone()), TransitionSpec::smooth(1.0));
        let mut vistos = Vec::new();
        for _ in 0..30 { vistos.push(rig.update(&c, 1.0 / 60.0)); }
        assert!(rig.in_transition());
        let p = rig.transition_progress().unwrap();
        assert!((p - 0.5).abs() < 0.02, "{p}");
        assert!(vistos.last().unwrap().eye.distance(origen.eye) > 0.5);
        for _ in 0..40 { rig.update(&c, 1.0 / 60.0); }
        assert!(!rig.in_transition());
        let fin = rig.update(&c, 1.0 / 60.0);
        assert!((fin.eye - destino.position).length() < 1e-4 && (fin.fov_y - 1.1).abs() < 1e-5);
        assert_eq!(rig.kind(), "fixed_zone");
    }
    #[test]
    fn corte_instantaneo_y_corte_con_retardo() {
        let c = ctx();
        let mut rig = CameraRig::new(Box::new(FixedZone::new(Vec3::new(0.0, 3.0, 10.0), Vec3::ZERO, 0.8)));
        rig.update(&c, 0.016);
        rig.cut(Box::new(FirstPerson::default()));
        let p = rig.update(&c, 0.016);
        assert!(p.hide_target && rig.kind() == "first_person" && !rig.in_transition());
        // duración 0 en la petición: cambia en el siguiente update
        rig.request(Box::new(Orbit::default()), TransitionSpec::cut());
        assert_eq!(rig.queued(), 1);
        rig.update(&c, 0.016);
        assert_eq!((rig.kind(), rig.queued(), rig.in_transition()), ("orbit", 0, false));
        // curva Cut con duración: mantiene el origen y salta al final
        rig.request(Box::new(FirstPerson::default()), TransitionSpec::new(0.5, Curve::Cut, Interp::Linear));
        let p = rig.update(&c, 0.1);
        assert!(!p.hide_target);
        for _ in 0..40 { rig.update(&c, 0.016); }
        assert!(rig.pose().hide_target && rig.kind() == "first_person");
    }
    #[test]
    fn cola_en_orden() {
        let c = ctx();
        let mut rig = CameraRig::new(Box::new(Orbit::default()));
        rig.request(Box::new(FirstPerson::default()), TransitionSpec::smooth(0.2));
        rig.request(Box::new(Isometric::default()), TransitionSpec::smooth(0.2));
        rig.request(Box::new(ThirdPerson::default()), TransitionSpec::smooth(0.2));
        rig.update(&c, 0.016);
        assert_eq!(rig.queued(), 2, "la primera está en curso");
        let mut orden = vec![rig.kind()];
        for _ in 0..120 {
            rig.update(&c, 0.016);
            if orden.last() != Some(&rig.kind()) { orden.push(rig.kind()); }
        }
        assert_eq!(orden, ["orbit", "first_person", "isometric", "third_person"]);
    }
    #[test]
    fn push_y_pop_vuelven_a_la_camara_de_juego() {
        let c = ctx();
        let mut rig = CameraRig::new(Box::new(ThirdPerson::default()));
        for _ in 0..10 { rig.update(&c, 0.016); }
        let juego = *rig.pose();
        let cine = PathMode::new(crate::CameraPath::parse("0 5 5 5 0 0 0 40\n2 -5 5 5 0 0 0 40").unwrap());
        rig.push(Box::new(cine), TransitionSpec::smooth(0.3));
        for _ in 0..60 { rig.update(&c, 0.016); }
        assert_eq!((rig.kind(), rig.stack_depth()), ("path", 1));
        rig.pop(TransitionSpec::smooth(0.3));
        for _ in 0..60 { rig.update(&c, 0.016); }
        assert_eq!((rig.kind(), rig.stack_depth()), ("third_person", 0));
        let vuelta = *rig.pose();
        assert!((vuelta.eye - juego.eye).length() < 1e-3 && (vuelta.fov_y - juego.fov_y).abs() < 1e-5);
        rig.pop(TransitionSpec::cut()); // pila vacía: no hace nada
        rig.update(&c, 0.016);
        assert_eq!(rig.kind(), "third_person");
    }
    #[test]
    fn zonas_entran_una_vez_y_se_guardan_por_nombre() {
        let c = ctx();
        let mut rig = CameraRig::new(Box::new(ThirdPerson::default()));
        rig.add_zone("sala", Box::new(FixedZone::new(Vec3::new(0.0, 4.0, 9.0), Vec3::ZERO, 0.9)));
        assert!(!rig.enter_zone("nada", TransitionSpec::cut()));
        assert!(rig.enter_zone("sala", TransitionSpec::cut()));
        assert!(rig.enter_zone("sala", TransitionSpec::cut()));
        assert_eq!(rig.queued(), 1, "no se encola dos veces");
        rig.update(&c, 0.016);
        assert_eq!((rig.kind(), rig.zone()), ("fixed_zone", Some("sala")));
        rig.leave_zone(Box::new(ThirdPerson::default()), TransitionSpec::cut());
        rig.update(&c, 0.016);
        assert_eq!((rig.kind(), rig.zone()), ("third_person", None));
    }
    #[test]
    fn los_efectos_se_aplican_al_final_y_decaen() {
        let c = ctx();
        let mut rig = CameraRig::new(Box::new(FixedZone::new(Vec3::new(0.0, 3.0, 10.0), Vec3::ZERO, 0.8)));
        rig.update(&c, 0.016);
        let base = *rig.pose();
        rig.effects.add_shake(Shake::new(0.5, 20.0, 5.0));
        let mut movio = false;
        for _ in 0..20 { movio |= rig.update(&c, 0.016).eye.distance(base.eye) > 1e-3; }
        assert!(movio);
        for _ in 0..600 { rig.update(&c, 0.016); }
        assert_eq!(*rig.pose(), base);
    }

    fn rig_complejo() -> CameraRig {
        let mut rig = CameraRig::new(Box::new(ThirdPerson::default().with_shoulder(0.6)));
        rig.add_zone("z", Box::new(FixedZone::default()));
        rig.enter_zone("z", TransitionSpec::cut());
        rig.update(&ctx(), 0.016);
        rig.push(Box::new(Isometric::default()), TransitionSpec::cut());
        rig.update(&ctx(), 0.016);
        rig.effects.add_shake(Shake::new(0.2, 8.0, 1.0).with_seed(7));
        rig.effects.set_roll(0.15, 0.2);
        rig.effects.look_at(Vec3::new(3.0, 1.0, 3.0), 0.5, 0.9);
        rig.update(&ctx(), 0.1);
        rig
    }
    #[test]
    fn persist_ida_y_vuelta() {
        let rig = rig_complejo();
        let t = rig.save_text();
        let mut otro = CameraRig::new(Box::new(Orbit::default()));
        otro.load_text(&t).unwrap();
        assert_eq!(otro.save_text(), t);
        assert_eq!((otro.kind(), otro.zone(), otro.stack_depth()), ("isometric", Some("z"), 1));
        assert!(!otro.effects.shakes.is_empty() && otro.effects.looking());
        // tras volver, la pila devuelve la tercera persona... con su configuración
        otro.pop(TransitionSpec::cut());
        otro.update(&ctx(), 0.016);
        assert_eq!(otro.kind(), "fixed_zone");
    }
    #[test]
    fn persist_guarda_el_destino_si_hay_transicion_y_rechaza_basura_sin_tocar_nada() {
        let mut rig = CameraRig::new(Box::new(Orbit::default()));
        rig.update(&ctx(), 0.016);
        rig.request(Box::new(Isometric::default()), TransitionSpec::smooth(5.0));
        rig.update(&ctx(), 0.016);
        assert!(rig.save_text().contains("begin mode isometric"));
        let antes = rig.save_text();
        for malo in ["", "camera 9\n", "camera 1\nbasura\n", "camera 1\nbegin mode orbit\ndistance x\nend\n", "camera 1\nbegin mode nope\nend\n", "camera 1\nbegin mode orbit\n", "camera 1\nzone a\n"] {
            assert!(rig.load_text(malo).is_err(), "{malo:?}");
        }
        assert_eq!(rig.save_text(), antes, "una carga fallida no modifica el rig");
    }
    #[test]
    fn modo_propio_registrado_se_restaura() {
        #[derive(Clone, Default)]
        struct Mio(f32);
        impl CameraMode for Mio {
            fn update(&mut self, _c: &CameraCtx, _d: f32) -> CameraPose { CameraPose::default() }
            fn kind(&self) -> &'static str { "mio" }
            fn save_text(&self) -> String { format!("v {:?}\n", self.0) }
            fn load_text(&mut self, t: &str) -> Result<(), String> { self.0 = crate::kv::Reader::new(t).f("v")?.unwrap_or(0.0); Ok(()) }
            crate::mode_boilerplate!();
        }
        let mut a = CameraRig::new(Box::new(Mio(2.5)));
        let t = a.save_text();
        let mut b = CameraRig::new(Box::new(Orbit::default()));
        assert!(b.load_text(&t).is_err(), "sin registrar no se conoce");
        b.register_kind("mio", || Box::new(Mio::default()));
        b.load_text(&t).unwrap();
        assert_eq!(b.mode_ref::<Mio>().unwrap().0, 2.5);
        assert!(a.mode_mut::<Orbit>().is_none());
    }
    #[test]
    fn persist_via_registro_de_state() {
        use std::{cell::RefCell, rc::Rc};
        let rig = Rc::new(RefCell::new(rig_complejo()));
        let mut reg = state::Registry::new();
        reg.register("camera", rig.clone()).unwrap();
        let mut data = state::SaveData::default();
        reg.collect(&mut data);
        let texto = rig.borrow().save_text();
        let nuevo = Rc::new(RefCell::new(CameraRig::new(Box::new(Orbit::default()))));
        let mut reg2 = state::Registry::new();
        reg2.register("camera", nuevo.clone()).unwrap();
        assert!(reg2.restore(&data).is_empty());
        assert_eq!(nuevo.borrow().save_text(), texto);
    }
    #[test]
    fn eventos_de_ruta_a_traves_del_rig() {
        let c = ctx();
        let ruta = crate::CameraPath::parse("0 0 2 5 0 0 0 @a\n1 1 2 5 0 0 0 @b").unwrap();
        let mut rig = CameraRig::new(Box::new(PathMode::new(ruta)));
        let mut n = Vec::new();
        for _ in 0..90 { rig.update(&c, 1.0 / 60.0); n.extend(rig.take_path_events().into_iter().map(|e| e.name)); }
        assert_eq!(n, ["a", "b"]);
    }
}
