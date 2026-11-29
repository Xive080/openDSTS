//! Cámaras de los visores: orbital (modelos) y libre (mapas), con funciones puras y probables.
//!
//! Convención de ángulos (la de `render::Camera::frame`): en la órbita `yaw` 0 coloca el ojo en +Z mirando hacia -Z y
//! `pitch` positivo lo sube. En la cámara libre `yaw` 0 mira hacia -Z y `yaw` positivo gira hacia +X.
//! [`CameraRig`] guarda las dos y deja pasar de una a otra conservando la vista ([`CameraRig::toggle`]).

use crate::input::FrameInput;
use glam::Vec3;
use render::Camera;

const FOV_Y: f32 = 40.0 * std::f32::consts::PI / 180.0;
const MAX_PITCH: f32 = 1.55;

/// Distancia a la que una esfera de `radius` cabe entera en un campo de visión vertical `fov_y`.
pub fn frame_distance(radius: f32, fov_y: f32) -> f32 {
    radius.max(1e-4) / (fov_y * 0.5).sin() * 1.02
}

/// Centro y radio de la esfera que envuelve el AABB.
pub fn aabb_sphere(min: Vec3, max: Vec3) -> (Vec3, f32) {
    ((min + max) * 0.5, ((max - min).length() * 0.5).max(1e-4))
}

fn dir_from(yaw: f32, pitch: f32) -> Vec3 {
    Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos())
}

/// Cámara orbital alrededor de `target`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Orbit {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
    pub fov_y: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Orbit { target: Vec3::ZERO, yaw: 0.6, pitch: 0.4, dist: 5.0, fov_y: FOV_Y }
    }
}

impl Orbit {
    /// Encuadra el AABB conservando yaw/pitch.
    pub fn frame(&mut self, min: Vec3, max: Vec3) {
        let (c, r) = aabb_sphere(min, max);
        self.target = c;
        self.dist = frame_distance(r, self.fov_y);
    }
    /// Gira `dx`, `dy` píxeles del ratón (0,006 rad por píxel).
    pub fn rotate(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.006;
        self.pitch = (self.pitch + dy * 0.006).clamp(-MAX_PITCH, MAX_PITCH);
    }
    /// Acerca (rueda positiva) o aleja: cada paso escala la distancia por 0,9.
    pub fn zoom(&mut self, wheel: f32) {
        self.dist = (self.dist * 0.9f32.powf(wheel)).clamp(1e-3, 1e6);
    }
    /// Desplaza el objetivo en el plano de la pantalla; `dx`, `dy` en píxeles, `h` alto de la ventana.
    pub fn pan(&mut self, dx: f32, dy: f32, h: u32) {
        let (right, up) = self.right_up();
        let k = 2.0 * self.dist * (self.fov_y * 0.5).tan() / h.max(1) as f32;
        self.target += (-right * dx + up * dy) * k;
    }
    fn right_up(&self) -> (Vec3, Vec3) {
        let f = -dir_from(self.yaw, self.pitch);
        let right = f.cross(Vec3::Y).normalize_or_zero();
        (right, right.cross(f).normalize_or_zero())
    }
    pub fn eye(&self) -> Vec3 {
        self.target + dir_from(self.yaw, self.pitch) * self.dist
    }
    pub fn camera(&self) -> Camera {
        Camera { eye: self.eye(), target: self.target, near: (self.dist * 0.01).max(1e-3), far: self.dist * 50.0 + 100.0, fov_y: self.fov_y, projection: Default::default(), roll: 0.0 }
    }
    /// Órbita equivalente a una cámara (mismo ojo y dirección), con el objetivo a su distancia actual.
    pub fn from_camera(c: &Camera) -> Orbit {
        let d = c.eye - c.target;
        let dist = d.length().max(1e-3);
        let n = d / dist;
        Orbit { target: c.target, yaw: n.x.atan2(n.z), pitch: n.y.clamp(-1.0, 1.0).asin(), dist, fov_y: c.fov_y }
    }
}

/// Cámara libre (vuelo).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FreeCam {
    pub pos: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    /// Metros por segundo.
    pub speed: f32,
    pub fov_y: f32,
}

impl Default for FreeCam {
    fn default() -> Self {
        FreeCam { pos: Vec3::new(0.0, 2.0, 8.0), yaw: 0.0, pitch: 0.0, speed: 6.0, fov_y: FOV_Y }
    }
}

impl FreeCam {
    pub fn forward(&self) -> Vec3 {
        Vec3::new(self.yaw.sin() * self.pitch.cos(), self.pitch.sin(), -self.yaw.cos() * self.pitch.cos())
    }
    pub fn right(&self) -> Vec3 {
        Vec3::new(self.yaw.cos(), 0.0, self.yaw.sin())
    }
    /// Gira con el movimiento del ratón en píxeles.
    pub fn look(&mut self, dx: f32, dy: f32) {
        self.yaw += dx * 0.004;
        self.pitch = (self.pitch - dy * 0.004).clamp(-MAX_PITCH, MAX_PITCH);
    }
    /// Cambia la velocidad con la rueda: cada paso la multiplica por 1,25 (entre 0,05 y 2000 m/s).
    pub fn scroll_speed(&mut self, wheel: f32) {
        self.speed = (self.speed * 1.25f32.powf(wheel)).clamp(0.05, 2000.0);
    }
    /// Mueve: `fwd` y `strafe` en [-1,1] siguen la mirada, `up` sube en vertical; `fast` (Shift) multiplica por 4.
    pub fn step(&mut self, dt: f32, fwd: f32, strafe: f32, up: f32, fast: bool) {
        let v = self.forward() * fwd + self.right() * strafe + Vec3::Y * up;
        self.pos += v * self.speed * if fast { 4.0 } else { 1.0 } * dt;
    }
    pub fn camera(&self) -> Camera {
        Camera { eye: self.pos, target: self.pos + self.forward(), near: 0.05, far: 4000.0, fov_y: self.fov_y, projection: Default::default(), roll: 0.0 }
    }
    pub fn from_camera(c: &Camera) -> FreeCam {
        let f = (c.target - c.eye).normalize_or_zero();
        FreeCam { pos: c.eye, yaw: f.x.atan2(-f.z), pitch: f.y.clamp(-1.0, 1.0).asin(), speed: 6.0, fov_y: c.fov_y }
    }
    /// Se coloca para ver el AABB entero desde donde ya mira (retrocede a la distancia de encuadre).
    pub fn frame(&mut self, min: Vec3, max: Vec3) {
        let (c, r) = aabb_sphere(min, max);
        self.pos = c - self.forward() * frame_distance(r, self.fov_y);
        self.speed = (r * 0.5).clamp(0.5, 500.0);
    }
}

/// Petición de cámara de un visor: posición del ojo y ángulos de la cámara libre (`yaw` 0 mira hacia -Z, `pitch` positivo
/// mira hacia arriba). Sirve para fijar la cámara inicial y para teletransportarla durante la sesión.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraRequest {
    pub pos: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}

/// Radio (en unidades del mundo) a partir del cual un mapa con niebla se considera «grande».
pub const LARGE_MAP_RADIUS: f32 = 60.0;

impl CameraRequest {
    /// Mira a `target` desde `dist` metros, colocándose en la dirección `from` (desde el objetivo hacia el ojo; se normaliza).
    pub fn look_at(target: Vec3, from: Vec3, dist: f32) -> CameraRequest {
        let d = from.normalize_or_zero();
        let d = if d == Vec3::ZERO { Vec3::Z } else { d };
        let f = -d;
        CameraRequest { pos: target + d * dist, yaw: f.x.atan2(-f.z), pitch: f.y.clamp(-1.0, 1.0).asin() }
    }
    /// Vista general «desde arriba y atrás»: mira hacia -Z con la cabeza inclinada 35 grados, a la distancia que
    /// encuadra la esfera del AABB pero sin pasar de `max_dist` (con niebla, más lejos todo sería niebla).
    pub fn overview(min: Vec3, max: Vec3, fov_y: f32, max_dist: f32) -> CameraRequest {
        let (c, r) = aabb_sphere(min, max);
        let pitch = -35f32.to_radians();
        let fwd = Vec3::new(0.0, pitch.sin(), -pitch.cos());
        CameraRequest { pos: c - fwd * frame_distance(r, fov_y).min(max_dist), yaw: 0.0, pitch }
    }
}

/// Cámara inicial por defecto de un mapa: con niebla (`fog_far` = distancia a la que es total) y radio mayor que
/// [`LARGE_MAP_RADIUS`] se encuadra desde arriba y atrás, a lo sumo a 0,5 veces la distancia de niebla total (a ras de
/// suelo la niebla lo taparía casi todo); en los demás casos `None` (la libre normal).
pub fn default_map_camera(bounds: Option<(Vec3, Vec3)>, fog_far: Option<f32>) -> Option<CameraRequest> {
    let (lo, hi) = bounds?;
    let far = fog_far?;
    (aabb_sphere(lo, hi).1 > LARGE_MAP_RADIUS).then(|| CameraRequest::overview(lo, hi, FOV_Y, (far * 0.5).max(10.0)))
}

/// Qué cámara está activa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraKind {
    Orbit,
    Free,
}

/// Las dos cámaras y la activa.
#[derive(Debug, Clone, Copy)]
pub struct CameraRig {
    pub kind: CameraKind,
    pub orbit: Orbit,
    pub free: FreeCam,
}

impl CameraRig {
    pub fn new(kind: CameraKind) -> Self {
        CameraRig { kind, orbit: Orbit::default(), free: FreeCam::default() }
    }
    pub fn camera(&self) -> Camera {
        match self.kind {
            CameraKind::Orbit => self.orbit.camera(),
            CameraKind::Free => self.free.camera(),
        }
    }
    /// Pasa a la otra cámara sin saltos de vista.
    pub fn toggle(&mut self) {
        let cam = self.camera();
        match self.kind {
            CameraKind::Orbit => {
                self.free = FreeCam { speed: self.free.speed, ..FreeCam::from_camera(&cam) };
                self.kind = CameraKind::Free;
            }
            CameraKind::Free => {
                self.orbit = Orbit::from_camera(&Camera { target: cam.eye + (cam.target - cam.eye) * self.orbit.dist, ..cam });
                self.kind = CameraKind::Orbit;
            }
        }
    }
    /// Coloca la cámara según una petición de un visor. La órbita conserva su distancia y pasa a mirar en esa dirección.
    pub fn apply_request(&mut self, req: CameraRequest) {
        self.free.pos = req.pos;
        self.free.yaw = req.yaw;
        self.free.pitch = req.pitch.clamp(-MAX_PITCH, MAX_PITCH);
        let cam = self.free.camera();
        self.orbit = Orbit::from_camera(&Camera { target: cam.eye + (cam.target - cam.eye) * self.orbit.dist, ..cam });
    }
    /// Encuadra el AABB con la cámara activa (tecla F).
    pub fn frame(&mut self, min: Vec3, max: Vec3) {
        self.orbit.frame(min, max);
        self.free.frame(min, max);
    }
    /// Avanza un fotograma con la entrada. Si el cursor está sobre el panel (`input.over_panel`) se ignoran ratón y rueda.
    pub fn update(&mut self, dt: f32, inp: &FrameInput, h: u32) {
        let mouse = !inp.over_panel;
        let (dx, dy) = inp.mouse_delta;
        match self.kind {
            CameraKind::Orbit => {
                if mouse {
                    if inp.left {
                        self.orbit.rotate(dx, dy);
                    }
                    if inp.right || inp.middle {
                        self.orbit.pan(dx, dy, h);
                    }
                    self.orbit.zoom(inp.wheel);
                }
                // teclado: A/D giran, W/S acercan, Q/E (o flechas arriba/abajo) cambian la altura de la órbita
                let ax = |p: &str, n: &str| inp.held(p) as i32 as f32 - inp.held(n) as i32 as f32;
                self.orbit.yaw += ax("a", "d") * dt * 1.5;
                self.orbit.zoom(ax("w", "s") * dt * 8.0);
                self.orbit.pitch = (self.orbit.pitch + ax("q", "e") * dt * 1.0).clamp(-MAX_PITCH, MAX_PITCH);
            }
            CameraKind::Free => {
                if mouse {
                    if inp.left || inp.right {
                        self.free.look(dx, dy);
                    }
                    self.free.scroll_speed(inp.wheel);
                }
                let ax = |p: &str, n: &str| inp.held(p) as i32 as f32 - inp.held(n) as i32 as f32;
                self.free.step(dt, ax("w", "s"), ax("d", "a"), ax("e", "q") - inp.held("ctrl") as i32 as f32, inp.held("shift"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    fn corners(min: Vec3, max: Vec3) -> Vec<Vec3> {
        (0..8).map(|i| Vec3::new(if i & 1 == 0 { min.x } else { max.x }, if i & 2 == 0 { min.y } else { max.y }, if i & 4 == 0 { min.z } else { max.z })).collect()
    }
    fn assert_visible(c: &Camera, aspect: f32, pts: &[Vec3]) {
        let vp = c.view_proj(aspect);
        for p in pts {
            let q = vp * p.extend(1.0);
            assert!(q.w > 0.0, "detrás de la cámara");
            let (x, y, z) = (q.x / q.w, q.y / q.w, q.z / q.w);
            assert!(x.abs() <= 1.0 && y.abs() <= 1.0 && (0.0..=1.0).contains(&z), "{p:?} fuera: {x} {y} {z}");
        }
    }

    #[test]
    fn encuadre_deja_todo_el_aabb_a_la_vista() {
        for (min, max) in [(Vec3::splat(-1.0), Vec3::splat(1.0)), (Vec3::new(10.0, 0.0, 5.0), Vec3::new(12.0, 30.0, 6.0)), (Vec3::splat(2.0), Vec3::splat(2.001))] {
            let mut o = Orbit::default();
            o.frame(min, max);
            for aspect in [1.0, 16.0 / 9.0] {
                assert_visible(&o.camera(), aspect, &corners(min, max));
            }
            assert!((o.target - (min + max) * 0.5).length() < 1e-5);
        }
    }
    #[test]
    fn encuadre_orbital_coincide_con_render_camera_frame() {
        let (min, max) = (Vec3::new(-1.0, 0.0, -2.0), Vec3::new(3.0, 2.0, 1.0));
        let mut o = Orbit { yaw: 0.7, pitch: 0.3, ..Default::default() };
        o.frame(min, max);
        let r = Camera::frame(min, max, 0.7, 0.3);
        assert!((o.camera().eye - r.eye).length() < 1e-3);
    }
    #[test]
    fn orbita_gira_hace_zoom_y_limita_el_pitch() {
        let mut o = Orbit { target: Vec3::new(1.0, 2.0, 3.0), yaw: 0.0, pitch: 0.0, dist: 10.0, fov_y: FOV_Y };
        assert!((o.eye() - Vec3::new(1.0, 2.0, 13.0)).length() < 1e-5);
        o.rotate(0.0, 1e6);
        assert!(o.pitch <= MAX_PITCH + 1e-6);
        let d0 = o.dist;
        o.zoom(2.0);
        assert!(o.dist < d0 && (o.dist - d0 * 0.81).abs() < 1e-4);
        // la distancia al objetivo se conserva al girar
        o.rotate(100.0, -50.0);
        assert!(((o.eye() - o.target).length() - o.dist).abs() < 1e-4);
    }
    #[test]
    fn desplazar_mueve_el_objetivo_en_el_plano_de_pantalla() {
        let mut o = Orbit { yaw: 0.0, pitch: 0.0, dist: 10.0, ..Default::default() };
        let t0 = o.target;
        o.pan(100.0, 0.0, 720);
        let d = o.target - t0;
        assert!(d.x < 0.0 && d.y.abs() < 1e-6 && d.z.abs() < 1e-6, "arrastrar a la derecha mueve la escena a la derecha: {d:?}");
        o.pan(0.0, 50.0, 720);
        assert!(o.target.y > 0.0);
    }
    #[test]
    fn libre_avanza_por_la_mirada_y_shift_multiplica() {
        let mut c = FreeCam { pos: Vec3::ZERO, yaw: 0.0, pitch: 0.0, speed: 2.0, fov_y: FOV_Y };
        c.step(1.0, 1.0, 0.0, 0.0, false);
        assert!((c.pos - Vec3::new(0.0, 0.0, -2.0)).length() < 1e-5);
        c.step(1.0, 0.0, 1.0, 0.0, true);
        assert!((c.pos - Vec3::new(8.0, 0.0, -2.0)).length() < 1e-5);
        c.yaw = std::f32::consts::FRAC_PI_2;
        assert!((c.forward() - Vec3::X).length() < 1e-5);
        c.look(0.0, -1e6);
        assert!(c.pitch <= MAX_PITCH + 1e-6);
        c.speed = 1.0;
        c.scroll_speed(1.0);
        assert!((c.speed - 1.25).abs() < 1e-5);
        c.scroll_speed(-1e6);
        assert!(c.speed >= 0.05);
    }
    #[test]
    fn tab_conserva_la_vista_en_los_dos_sentidos() {
        let mut rig = CameraRig::new(CameraKind::Orbit);
        rig.orbit.frame(Vec3::splat(-1.0), Vec3::splat(1.0));
        let a = rig.camera();
        rig.toggle();
        assert_eq!(rig.kind, CameraKind::Free);
        let b = rig.camera();
        assert!((a.eye - b.eye).length() < 1e-4);
        assert!(((a.target - a.eye).normalize() - (b.target - b.eye).normalize()).length() < 1e-4);
        rig.toggle();
        assert_eq!(rig.kind, CameraKind::Orbit);
        assert!((rig.camera().eye - a.eye).length() < 1e-3);
        let _ = Mat4::IDENTITY;
    }
    #[test]
    fn libre_encuadra_el_aabb() {
        let (min, max) = (Vec3::splat(-5.0), Vec3::splat(5.0));
        let mut c = FreeCam::default();
        c.frame(min, max);
        assert_visible(&c.camera(), 1.5, &corners(min, max));
    }
    #[test]
    fn mapa_grande_con_niebla_se_encuadra_desde_arriba_y_atras() {
        let b = Some((Vec3::new(-300.0, 0.0, -300.0), Vec3::new(300.0, 40.0, 300.0)));
        let r = default_map_camera(b, Some(400.0)).expect("grande y con niebla");
        assert!(r.pos.y > 40.0 && r.pos.z > 100.0, "{:?}", r.pos);
        assert!((r.pos - Vec3::new(0.0, 20.0, 0.0)).length() <= 200.0 + 1e-3, "no pasa de 0,5 x niebla total");
        assert!(r.pitch < 0.0 && r.yaw == 0.0);
        let mut rig = CameraRig::new(CameraKind::Free);
        rig.apply_request(r);
        let cam = rig.camera();
        let (c, _) = aabb_sphere(b.unwrap().0, b.unwrap().1);
        let to_c = (c - cam.eye).normalize();
        assert!(to_c.dot((cam.target - cam.eye).normalize()) > 0.999, "el centro del mapa queda en el eje de la cámara");
        assert!(default_map_camera(b, None).is_none(), "sin niebla se queda a ras de suelo");
        assert!(default_map_camera(Some((Vec3::splat(-5.0), Vec3::splat(5.0))), Some(50.0)).is_none(), "un mapa pequeño no cambia");
        assert!(default_map_camera(None, Some(50.0)).is_none());
    }
    #[test]
    fn mirar_a_un_punto() {
        let t = Vec3::new(10.0, 2.0, -3.0);
        let r = CameraRequest::look_at(t, Vec3::new(1.0, 1.0, 1.0), 8.0);
        let mut c = FreeCam::default();
        c.pos = r.pos;
        c.yaw = r.yaw;
        c.pitch = r.pitch;
        assert!((r.pos - t).length() - 8.0 < 1e-4);
        assert!(c.forward().dot((t - r.pos).normalize()) > 0.9999);
    }
    #[test]
    fn la_peticion_mueve_las_dos_camaras() {
        let mut rig = CameraRig::new(CameraKind::Orbit);
        let req = CameraRequest { pos: Vec3::new(3.0, 4.0, 5.0), yaw: 0.5, pitch: -0.3 };
        rig.apply_request(req);
        assert!((rig.orbit.eye() - req.pos).length() < 1e-3, "la órbita queda con el ojo en la posición pedida");
        rig.toggle();
        assert!((rig.free.pos - req.pos).length() < 1e-3);
        assert!((rig.free.yaw - 0.5).abs() < 1e-3 && (rig.free.pitch + 0.3).abs() < 1e-3);
    }
}
