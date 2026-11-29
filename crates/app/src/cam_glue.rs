//! Cámara del juego: conexión del crate `camera` con la aplicación.
//!
//! [`CamDirector`] posee el [`CameraRig`] (compartido como `Rc<RefCell<..>>` para poder guardarlo con el resto del
//! estado y para que los comandos de los guiones lo manejen), las zonas de cámara del mapa, las rutas con nombre y
//! los efectos de guion. Vive dentro de [`crate::game::Game`], que le da cada fotograma el contexto del jugador.
//!
//! Banderas (detrás del mapa):
//! - `--camera third|first|fixed|side|iso`: modo base (por defecto `third`, que conserva el aspecto de siempre:
//!   5 m, 1.4 m de altura, FOV 55 grados).
//! - `--cam-dist M`, `--cam-height M`, `--cam-fov GRADOS`, `--cam-shoulder left|right|M`, `--cam-ortho ALTO`
//!   (proyección ortográfica con ese alto visible; vale para `side` e `iso`).
//! - `--cam-show-self`: no ocultar el modelo del jugador en primera persona (por defecto se oculta, con su sombra;
//!   cada juego decide con [`CamOpts::hide_self`]).
//! - `--cam-paths fichero`: rutas con nombre (formato `campath 1`, ver [`parse_paths`]).
//!
//! Zonas: triggers del `.dmap` con `prop camera ZONA` (ver `world::camera_zone`). Al entrar el jugador se pasa a esa
//! cámara con su transición; al salir se vuelve a la anterior (la cámara base). Con zonas solapadas gana la de mayor
//! `camera_priority`; los comandos de guion (`camera`, `camera_zone`...) mandan hasta el siguiente cruce de zona.
//!
//! Con la feature `events`, [`CameraHost`] atiende los comandos de cámara de los guiones (gramática en
//! `events::camera_cmds`) y delega el resto en el anfitrión que envuelve, igual que `audio::AudioHost`.
use camera::modes::fixed_zone::LookFollow;
use camera::{
    CameraCollider, CameraCtx, CameraMode, CameraPath, CameraPose, CameraRig, Curve, FirstPerson, FixedZone, Interp, Isometric, Orbit, PathMode,
    Shake, Side, ThirdPerson, TransitionSpec,
};
use events::camera_cmds::{CameraCmd, LookTarget};
use collide::TriSource;
use glam::Vec3;
use render::map::MapTrigger;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use world::camera_zone::{CameraZoneDef, ZoneMode};

/// Transición por defecto (s).
pub const DEFAULT_BLEND: f32 = 0.8;

/// Opciones de cámara de la sesión.
#[derive(Clone, Debug, PartialEq)]
pub struct CamOpts {
    /// `third`, `first`, `fixed`, `side`, `iso` u `orbit`.
    pub kind: String,
    pub dist: Option<f32>,
    pub height: Option<f32>,
    pub fov_deg: Option<f32>,
    /// Desplazamiento lateral del hombro (m, positivo = derecha).
    pub shoulder: Option<f32>,
    pub ortho: Option<f32>,
    /// Ocultar el modelo propio cuando la cámara lo pide (primera persona). Lo decide cada juego.
    pub hide_self: bool,
}
impl Default for CamOpts {
    fn default() -> Self {
        CamOpts { kind: "third".into(), dist: None, height: None, fov_deg: None, shoulder: None, ortho: None, hide_self: true }
    }
}
fn flag(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}
fn flag_num(a: &[String], k: &str) -> Result<Option<f32>, String> {
    match flag(a, k) {
        None => Ok(None),
        Some(s) => s.parse::<f32>().ok().filter(|v| v.is_finite()).map(Some).ok_or_else(|| format!("{k}: '{s}' no es un número")),
    }
}
impl CamOpts {
    /// Lee las banderas `--camera`, `--cam-*` de la línea de órdenes.
    pub fn from_args(a: &[String]) -> Result<CamOpts, String> {
        let mut o = CamOpts::default();
        if let Some(k) = flag(a, "--camera") {
            o.kind = match k.as_str() {
                "third" | "first" | "fixed" | "side" | "iso" | "orbit" => k,
                x => return Err(format!("--camera: modo '{x}' desconocido (third|first|fixed|side|iso)")),
            };
        }
        o.dist = flag_num(a, "--cam-dist")?;
        o.height = flag_num(a, "--cam-height")?;
        o.fov_deg = flag_num(a, "--cam-fov")?;
        o.ortho = flag_num(a, "--cam-ortho")?;
        if o.dist.is_some_and(|d| d <= 0.0) {
            return Err("--cam-dist debe ser > 0".into());
        }
        if o.fov_deg.is_some_and(|f| !(1.0..=170.0).contains(&f)) {
            return Err("--cam-fov fuera de 1..170 grados".into());
        }
        if o.ortho.is_some_and(|d| d <= 0.0) {
            return Err("--cam-ortho debe ser > 0".into());
        }
        o.shoulder = match flag(a, "--cam-shoulder").as_deref() {
            None => None,
            Some("left") => Some(-0.6),
            Some("right") => Some(0.6),
            Some(s) => Some(s.parse::<f32>().map_err(|_| format!("--cam-shoulder: '{s}' (left|right|metros)"))?),
        };
        o.hide_self = !a.iter().any(|x| x == "--cam-show-self");
        Ok(o)
    }
}

fn fov_rad(deg: Option<f32>, default_deg: f32) -> f32 {
    deg.unwrap_or(default_deg).to_radians()
}

/// Seguimiento amplio para cámaras fijas creadas sin zona (siguen al jugador sin perderlo de vista).
fn wide_follow() -> LookFollow {
    LookFollow { max_yaw: 80f32.to_radians(), max_pitch: 50f32.to_radians(), ..Default::default() }
}

/// Construye un modo por nombre. `anchor`: pies del jugador; `from`: pose actual (la cámara `fixed` se congela ahí).
pub fn build_mode(kind: &str, o: &CamOpts, anchor: Vec3, from: Option<&CameraPose>) -> Result<Box<dyn CameraMode>, String> {
    Ok(match kind {
        "third" => {
            let mut m = ThirdPerson::new();
            m.distance = o.dist.unwrap_or(5.0);
            m.height = o.height.unwrap_or(1.4);
            m.fov_y = fov_rad(o.fov_deg, 55.0);
            m.shoulder = o.shoulder.unwrap_or(0.0);
            // mismos límites que la cámara orbital de siempre (de 12 grados bajo el horizonte a 80 sobre él)
            m.pitch_min = -80f32.to_radians();
            m.pitch_max = 12f32.to_radians();
            Box::new(m)
        }
        "first" => {
            let mut m = FirstPerson::new();
            if let Some(f) = o.fov_deg {
                m.fov_y = f.to_radians();
            }
            if let Some(h) = o.height {
                m.eye_height = Some(h);
            }
            Box::new(m)
        }
        "fixed" => {
            let eye = from.map_or(anchor + Vec3::new(0.0, o.height.unwrap_or(3.0), o.dist.unwrap_or(8.0)), |p| p.eye);
            let mut m = FixedZone::new(eye, anchor + Vec3::Y, fov_rad(o.fov_deg, 50.0)).following(wide_follow());
            m.far = 300.0;
            Box::new(m)
        }
        "side" => {
            let mut m = Side::new();
            m.plane_point = anchor;
            m.distance = o.dist.unwrap_or(12.0);
            if let Some(h) = o.ortho {
                m = m.orthographic(h);
            } else if let Some(f) = o.fov_deg {
                m.projection = camera::SideProjection::Perspective { fov_y: f.to_radians() };
            }
            Box::new(m)
        }
        "iso" => {
            let mut m = Isometric::new();
            if let Some(d) = o.dist {
                m.distance = d;
            }
            match (o.ortho, o.fov_deg) {
                (Some(h), _) => m.ortho_height = Some(h),
                (None, Some(f)) => {
                    m.ortho_height = None;
                    m.fov_y = f.to_radians();
                    m.distance = o.dist.unwrap_or(16.0);
                }
                _ => {}
            }
            Box::new(m)
        }
        "orbit" => {
            let mut m = Orbit::new(anchor + Vec3::Y, o.dist.unwrap_or(8.0));
            m.follow = true;
            m.use_aim = true;
            if let Some(f) = o.fov_deg {
                m.fov_y = f.to_radians();
            }
            Box::new(m)
        }
        x => return Err(format!("modo de cámara desconocido '{x}'")),
    })
}

fn v3(p: [f32; 3]) -> Vec3 {
    Vec3::from_array(p)
}

/// Modo de una zona del mapa a partir de su definición resuelta.
pub fn build_zone_mode(d: &CameraZoneDef, w: &world::World, o: &CamOpts, anchor: Vec3, center: Vec3) -> Result<Box<dyn CameraMode>, String> {
    let r = d.resolve(w)?;
    let fov = r.fov_deg.or(o.fov_deg);
    let zo = CamOpts { fov_deg: fov, ortho: d.ortho.or(o.ortho), ..o.clone() };
    Ok(match d.mode {
        ZoneMode::Fixed => {
            let pos = v3(r.pos.ok_or("zona fixed sin posición")?);
            let target = r.target.map_or(anchor + Vec3::Y, v3);
            Box::new(FixedZone::new(pos, target, fov_rad(fov, 50.0)).following(LookFollow::default()))
        }
        ZoneMode::Side => {
            let mut m = Side::new();
            // sin objetivo, el plano de juego pasa por el centro del trigger (el jugador anda dentro de él)
            m.plane_point = r.target.map_or(center, v3);
            if let (Some(p), Some(t)) = (r.pos, r.target) {
                let dv = v3(t) - v3(p);
                let h = Vec3::new(dv.x, 0.0, dv.z);
                if h.length() > 1e-3 {
                    m.depth_dir = h.normalize();
                    m.distance = h.length();
                }
            }
            match d.ortho {
                Some(h) => m = m.orthographic(h),
                None => {
                    if let Some(f) = fov {
                        m.projection = camera::SideProjection::Perspective { fov_y: f.to_radians() };
                    }
                }
            }
            Box::new(m)
        }
        ZoneMode::Iso => build_mode("iso", &zo, anchor, None)?,
        ZoneMode::Third => build_mode("third", &zo, anchor, None)?,
        ZoneMode::First => build_mode("first", &zo, anchor, None)?,
        ZoneMode::Orbit => build_mode("orbit", &zo, anchor, None)?,
    })
}

/// Rutas con nombre de un fichero de texto `campath 1`. Una ruta por bloque; las líneas de claves usan el formato
/// de `--record --path` (`t x y z tx ty tz [fov] [@evento]`, `#` comenta):
///
/// ```text
/// campath 1
/// path intro [ease 0.35]
/// 0   0 3 10   0 1 0   50
/// 4   6 3 4    0 1 0   50 @llega
/// path otra
/// ...
/// ```
pub fn parse_paths(src: &str) -> Result<HashMap<String, CameraPath>, String> {
    let mut out = HashMap::new();
    let mut lines = src.lines().enumerate().map(|(i, l)| (i + 1, l.split('#').next().unwrap_or("").trim())).filter(|(_, l)| !l.is_empty());
    match lines.next() {
        Some((_, "campath 1")) => {}
        Some((n, l)) => return Err(format!("línea {n}: se esperaba la cabecera 'campath 1', hay '{l}'")),
        None => return Err("fichero vacío: falta la cabecera 'campath 1'".into()),
    }
    let mut cur: Option<(String, usize, Option<f32>, String)> = None;
    let finish = |c: Option<(String, usize, Option<f32>, String)>, out: &mut HashMap<String, CameraPath>| -> Result<(), String> {
        if let Some((name, ln, ease, body)) = c {
            let mut p = CameraPath::parse(&body).map_err(|e| format!("ruta '{name}' (línea {ln}): {e}"))?;
            if let Some(e) = ease {
                p = p.with_ease(e);
            }
            if out.insert(name.clone(), p).is_some() {
                return Err(format!("ruta '{name}' repetida"));
            }
        }
        Ok(())
    };
    for (n, l) in lines {
        if let Some(rest) = l.strip_prefix("path ") {
            finish(cur.take(), &mut out)?;
            let t: Vec<&str> = rest.split_whitespace().collect();
            let ease = match t.as_slice() {
                [_] => None,
                [_, "ease", v] => Some(v.parse::<f32>().map_err(|_| format!("línea {n}: ease '{v}' no es un número"))?),
                _ => return Err(format!("línea {n}: uso: path NOMBRE [ease N]")),
            };
            cur = Some((t[0].to_string(), n, ease, String::new()));
        } else {
            match &mut cur {
                Some(c) => {
                    c.3.push_str(l);
                    c.3.push('\n');
                }
                None => return Err(format!("línea {n}: clave de ruta antes de 'path NOMBRE'")),
            }
        }
    }
    finish(cur.take(), &mut out)?;
    Ok(out)
}

/// Estado de una ruta de guion.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PathState {
    Idle,
    /// Empujada; esperando a que acabe.
    Playing,
    /// Terminada: se hizo `pop` y se espera a que acabe la transición de vuelta.
    Returning,
}

struct ZoneRt {
    name: String,
    trigger: MapTrigger,
    priority: i32,
    blend: f32,
}

/// Dirige la cámara del juego: rig, zonas, rutas, efectos de guion y esperas.
pub struct CamDirector {
    pub rig: Rc<RefCell<CameraRig>>,
    pub opts: CamOpts,
    base: Box<dyn CameraMode>,
    zones: Vec<ZoneRt>,
    sel: Option<usize>,
    synced: bool,
    /// Posiciones de entidades por nombre (para `camera_look ENTIDAD`).
    pub points: HashMap<String, Vec3>,
    pub paths: HashMap<String, CameraPath>,
    path_state: PathState,
    cut_next: bool,
    finish_now: bool,
    fov_cur: Option<f32>,
    fov_goal: Option<f32>,
    fov_tau: f32,
    waiters: Vec<u64>,
    ready: Vec<u64>,
    /// Errores de comandos acumulados (no abortan el guion).
    pub errors: Vec<String>,
    /// Eventos de ruta (`@nombre`) pendientes de entregar al guion.
    pub path_events: Vec<String>,
    anchor: Vec3,
    /// Pose final (con efectos) del último fotograma.
    pub pose: CameraPose,
}

impl CamDirector {
    /// Director con la cámara base de `opts` colocada en `anchor` (pies del jugador).
    pub fn new(opts: CamOpts, anchor: Vec3) -> CamDirector {
        let base = build_mode(&opts.kind, &opts, anchor, None).unwrap_or_else(|_| Box::new(ThirdPerson::new()));
        let rig = CameraRig::new(base.clone_box());
        CamDirector {
            rig: Rc::new(RefCell::new(rig)),
            opts,
            base,
            zones: vec![],
            sel: None,
            synced: false,
            points: HashMap::new(),
            paths: HashMap::new(),
            path_state: PathState::Idle,
            cut_next: false,
            finish_now: false,
            fov_cur: None,
            fov_goal: None,
            fov_tau: 0.0,
            waiters: vec![],
            ready: vec![],
            errors: vec![],
            path_events: vec![],
            anchor,
            pose: CameraPose::default(),
        }
    }
    /// Registra las zonas de cámara del mapa: `triggers` son las cajas del mapa (por nombre de entidad). Devuelve avisos.
    pub fn load_zones(&mut self, w: &world::World, triggers: &[MapTrigger]) -> Vec<String> {
        let (defs, mut warns) = world::camera_zone::camera_zones(w);
        for d in defs {
            let Some(t) = triggers.iter().find(|t| t.name == d.trigger) else {
                warns.push(format!("zona de cámara '{}': el trigger '{}' no está en el mapa cargado", d.name, d.trigger));
                continue;
            };
            match build_zone_mode(&d, w, &self.opts, self.anchor, t.center) {
                Ok(m) => {
                    self.rig.borrow_mut().add_zone(&d.name, m);
                    self.zones.push(ZoneRt { name: d.name.clone(), trigger: t.clone(), priority: d.priority, blend: d.blend });
                }
                Err(e) => warns.push(format!("zona de cámara '{}': {e}", d.name)),
            }
        }
        // posiciones de todas las entidades, para `camera_look`
        for e in &w.entities {
            if let Some(m) = w.world_matrix(&e.name) {
                self.points.insert(e.name.clone(), Vec3::new(m.0[12], m.0[13], m.0[14]));
            }
        }
        warns
    }
    /// Cantidad de zonas cargadas.
    pub fn zone_count(&self) -> usize {
        self.zones.len()
    }
    /// ¿Hay que ocultar el modelo propio en este momento?
    pub fn hide_target(&self) -> bool {
        self.opts.hide_self && self.pose.hide_target
    }
    /// Tipo del modo actual del rig.
    pub fn kind(&self) -> &'static str {
        self.rig.borrow().kind()
    }
    /// ¿Hay algo en marcha que `camera_wait` deba esperar (transición, cola, ruta)?
    pub fn busy(&self) -> bool {
        let r = self.rig.borrow();
        r.in_transition() || r.queued() > 0 || self.path_state != PathState::Idle
    }
    fn spec(&mut self, blend: Option<f32>) -> TransitionSpec {
        let b = if std::mem::take(&mut self.cut_next) { 0.0 } else { blend.unwrap_or(DEFAULT_BLEND) };
        if b <= 0.0 {
            TransitionSpec::cut()
        } else {
            TransitionSpec::new(b, Curve::SmoothStep, Interp::Spherical)
        }
    }
    fn best_zone(&self, body: Vec3) -> Option<usize> {
        let mut best: Option<usize> = None;
        for (i, z) in self.zones.iter().enumerate() {
            if z.trigger.contains(body) && best.map_or(true, |b| z.priority > self.zones[b].priority) {
                best = Some(i);
            }
        }
        best
    }

    /// Avanza la cámara. `body`: punto del cuerpo del jugador para las zonas.
    pub fn update(&mut self, ctx: &CameraCtx, dt: f32, body: Vec3) -> CameraPose {
        self.anchor = ctx.target_pos;
        // zonas (suspendidas mientras corre una ruta de guion)
        if self.path_state == PathState::Idle {
            let sel = self.best_zone(body);
            if !self.synced {
                self.synced = true;
                // tras cargar un guardado, si ya se está en la zona guardada no se repite la transición
                let cur = self.rig.borrow().zone().map(str::to_string);
                if sel.map(|i| self.zones[i].name.clone()) == cur {
                    self.sel = sel;
                }
            }
            if sel != self.sel {
                match sel {
                    Some(i) => {
                        let (name, blend) = (self.zones[i].name.clone(), self.zones[i].blend);
                        let spec = self.spec(Some(blend));
                        self.rig.borrow_mut().enter_zone(&name, spec);
                    }
                    None => {
                        let blend = self.sel.map_or(DEFAULT_BLEND, |i| self.zones[i].blend);
                        let spec = self.spec(Some(blend));
                        self.rig.borrow_mut().leave_zone(self.base.clone_box(), spec);
                    }
                }
                self.sel = sel;
            }
        }
        // ruta de guion: al acabar se vuelve al modo anterior
        if self.path_state != PathState::Idle {
            let mut r = self.rig.borrow_mut();
            let (finished, is_path) = r.mode_ref::<PathMode>().map_or((false, false), |p| (p.player.finished(), true));
            match self.path_state {
                PathState::Playing if is_path && finished && !r.in_transition() => {
                    r.pop(TransitionSpec::smooth(0.5));
                    self.path_state = PathState::Returning;
                }
                PathState::Returning if !is_path && !r.in_transition() && r.queued() == 0 => self.path_state = PathState::Idle,
                _ => {}
            }
        }
        let mut pose = {
            let mut r = self.rig.borrow_mut();
            if std::mem::take(&mut self.finish_now) && r.in_transition() {
                r.update(ctx, 10.0);
            }
            let p = r.update(ctx, dt);
            for e in r.take_path_events() {
                self.path_events.push(e.name);
            }
            p
        };
        // FOV de guion
        if let Some(cur) = self.fov_cur {
            let goal = self.fov_goal.unwrap_or(pose.fov_y);
            let n = camera::math::damp_f(cur, goal, dt, self.fov_tau);
            if self.fov_goal.is_none() && (n - goal).abs() < 1e-3 {
                self.fov_cur = None;
            } else {
                self.fov_cur = Some(n);
                pose.fov_y = n;
            }
        }
        self.pose = pose;
        // esperas
        if !self.waiters.is_empty() && !self.busy() {
            self.ready.append(&mut self.waiters);
        }
        pose
    }

    /// Esperas resueltas desde la última llamada.
    pub fn take_ready(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.ready)
    }
    /// Errores acumulados (se vacían).
    pub fn take_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.errors)
    }
    /// Eventos de ruta acumulados (se vacían).
    pub fn take_path_events(&mut self) -> Vec<String> {
        std::mem::take(&mut self.path_events)
    }

    /// Ejecuta un comando de cámara. Devuelve `true` si el guion debe esperar (`camera_wait` con algo en marcha); la
    /// espera `id` se resuelve en `take_ready`. Los errores quedan en `errors`.
    pub fn exec(&mut self, cmd: CameraCmd, id: u64) -> bool {
        match self.exec_inner(cmd, id) {
            Ok(wait) => wait,
            Err(e) => {
                self.errors.push(e);
                false
            }
        }
    }
    fn exec_inner(&mut self, cmd: CameraCmd, id: u64) -> Result<bool, String> {
        let pose = self.pose;
        match cmd {
            CameraCmd::Mode { mode, blend } => {
                let m = build_mode(&mode, &self.opts, self.anchor, Some(&pose))?;
                let spec = self.spec(blend);
                self.base = m.clone_box();
                let mut r = self.rig.borrow_mut();
                r.set_zone_name(None);
                r.request(m, spec);
            }
            CameraCmd::Push { mode, blend } => {
                let m = build_mode(&mode, &self.opts, self.anchor, Some(&pose))?;
                let spec = self.spec(blend);
                self.rig.borrow_mut().push(m, spec);
            }
            CameraCmd::Pop { blend } => {
                let spec = self.spec(blend);
                let mut r = self.rig.borrow_mut();
                if r.stack_depth() == 0 {
                    return Err("camera_pop sin camera_push previo".into());
                }
                r.pop(spec);
            }
            CameraCmd::Zone { zone: Some(z), blend } => {
                let spec = self.spec(blend);
                if !self.rig.borrow_mut().enter_zone(&z, spec) {
                    return Err(format!("camera_zone: zona '{z}' desconocida en este mapa"));
                }
            }
            CameraCmd::Zone { zone: None, blend } => {
                let spec = self.spec(blend);
                self.rig.borrow_mut().leave_zone(self.base.clone_box(), spec);
            }
            CameraCmd::Cut => {
                self.cut_next = true;
                self.finish_now = true;
            }
            CameraCmd::Shake { intensity, duration } => {
                let seed = (self.pose.eye.x * 31.0 + self.pose.eye.z * 17.0).abs() as u32 + 1;
                self.rig.borrow_mut().effects.add_shake(Shake::new(intensity, 22.0, 2.0).lasting(duration).with_seed(seed));
            }
            CameraCmd::Fov { deg, blend } => {
                let b = blend.unwrap_or(DEFAULT_BLEND).max(0.0);
                self.fov_tau = b / 3.0;
                if self.fov_cur.is_none() {
                    self.fov_cur = Some(pose.fov_y);
                }
                self.fov_goal = deg.map(f32::to_radians);
                if b == 0.0 {
                    self.fov_cur = self.fov_goal.or(self.fov_cur);
                }
            }
            CameraCmd::Look { target, blend } => {
                let p = match target {
                    LookTarget::Point(p) => Vec3::from_array(p),
                    LookTarget::Entity(n) => *self.points.get(&n).ok_or_else(|| format!("camera_look: entidad '{n}' desconocida"))?,
                };
                self.rig.borrow_mut().effects.look_at(p, blend.unwrap_or(0.5), 1.0);
            }
            CameraCmd::LookOff { blend } => self.rig.borrow_mut().effects.release_look(blend.unwrap_or(0.5)),
            CameraCmd::Roll { deg, blend } => self.rig.borrow_mut().effects.set_roll(deg.to_radians(), blend.unwrap_or(0.5) / 3.0),
            CameraCmd::Path { name, speed } => {
                let p = self.paths.get(&name).ok_or_else(|| format!("camera_path: ruta '{name}' desconocida (--cam-paths)"))?.clone();
                if self.path_state != PathState::Idle {
                    return Err("camera_path: ya hay una ruta en curso".into());
                }
                let mut m = PathMode::new(p);
                m.player.speed = speed;
                self.rig.borrow_mut().push(Box::new(m), TransitionSpec::smooth(0.4));
                self.path_state = PathState::Playing;
            }
            CameraCmd::Wait => {
                if self.busy() {
                    self.waiters.push(id);
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// Enlace al director de cámara de la sesión actual: el anfitrión de eventos vive más que un mapa, así que apunta a
/// este enlace y la aplicación lo repunta al cambiar de mapa.
pub type CamLink = Rc<RefCell<Rc<RefCell<CamDirector>>>>;

/// Adaptador de colisión: un rayo contra el mundo (`collide`).
pub struct MeshCollider<'a>(pub &'a collide::CollisionWorld);
impl CameraCollider for MeshCollider<'_> {
    fn raycast(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<f32> {
        let ray = collide::Ray { origin: collide::Vec3::new(origin.x, origin.y, origin.z), dir: collide::Vec3::new(dir.x, dir.y, dir.z) };
        self.0.raycast(&ray, max).map(|h| h.t)
    }
}

#[cfg(feature = "events")]
pub use host::CameraHost;
#[cfg(feature = "events")]
mod host {
    use super::*;
    use events::camera_cmds::parse_camera;
    use events::{Answer, EventHost, Reply};

    /// Anfitrión que atiende los comandos de cámara de los guiones y delega todo lo demás en `inner`.
    /// `camera_wait` responde `Later` mientras haya transición o ruta y reanuda el guion cuando acaban.
    pub struct CameraHost<H: EventHost> {
        pub inner: H,
        dir: CamLink,
    }
    impl<H: EventHost> CameraHost<H> {
        pub fn new(inner: H, dir: CamLink) -> Self {
            CameraHost { inner, dir }
        }
    }
    impl<H: EventHost> EventHost for CameraHost<H> {
        fn say(&mut self, id: u64, who: &str, text: &str) -> Reply {
            self.inner.say(id, who, text)
        }
        fn choice(&mut self, id: u64, prompt: &str, options: &[String]) -> Reply {
            self.inner.choice(id, prompt, options)
        }
        fn command(&mut self, id: u64, name: &str, args: &[String]) -> Reply {
            match parse_camera(name, args) {
                Ok(None) => self.inner.command(id, name, args),
                Ok(Some(c)) => {
                    if self.dir.borrow().clone().borrow_mut().exec(c, id) {
                        Reply::Later
                    } else {
                        Reply::Done
                    }
                }
                Err(e) => {
                    self.dir.borrow().clone().borrow_mut().errors.push(e);
                    Reply::Done
                }
            }
        }
        fn poll_answers(&mut self) -> Vec<(u64, Answer)> {
            let mut v = self.inner.poll_answers();
            v.extend(self.dir.borrow().clone().borrow_mut().take_ready().into_iter().map(|id| (id, Answer::Done)));
            v
        }
        fn begin(&mut self, event: &str) {
            self.inner.begin(event)
        }
        fn end(&mut self, event: &str) {
            self.inner.end(event)
        }
        fn failed(&mut self, event: &str, line: usize, msg: &str) {
            self.inner.failed(event, line, msg)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camera::NoCollider;
    use glam::Quat;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    const MAPA: &str = "dmap 1
name t
entity vista custom camera
  pos 0 6 20
entity sala trigger
  pos 0 1 10
  half 5 3 3
  prop camera alta
  prop camera_pos vista
  prop camera_target 0 1 10
  prop camera_blend 1
  prop camera_priority 1
entity grande trigger
  pos 0 1 10
  half 20 3 20
  prop camera ancha
  prop camera_mode side
  prop camera_ortho 9
";
    fn caja(w: &world::World, n: &str) -> MapTrigger {
        let e = w.entity(n).unwrap();
        let world::Kind::Trigger { half, .. } = &e.kind else { panic!() };
        MapTrigger { name: n.into(), event: String::new(), center: Vec3::new(e.pos.x, e.pos.y, e.pos.z), half: Vec3::new(half.x, half.y, half.z), rot: Quat::IDENTITY }
    }
    fn director() -> CamDirector {
        let w = world::World::parse(MAPA).unwrap();
        let mut d = CamDirector::new(CamOpts::default(), Vec3::ZERO);
        let warns = d.load_zones(&w, &[caja(&w, "sala"), caja(&w, "grande")]);
        assert!(warns.is_empty(), "{warns:?}");
        d
    }
    /// Avanza `secs` con el jugador en `pos`.
    fn run(d: &mut CamDirector, pos: Vec3, secs: f32) {
        let ctx = CameraCtx::at(pos, &NoCollider);
        for _ in 0..(secs * 60.0) as usize {
            d.update(&ctx, 1.0 / 60.0, pos + Vec3::Y * 0.9);
        }
    }

    #[test]
    fn zona_por_trigger_con_transicion_prioridad_y_vuelta() {
        let mut d = director();
        assert_eq!(d.zone_count(), 2);
        run(&mut d, Vec3::new(0.0, 0.0, -30.0), 0.5);
        assert_eq!((d.kind(), d.rig.borrow().zone().map(String::from)), ("third_person", None));
        // dentro de `grande` (prioridad 0) pero fuera de `sala`: lateral ortográfica
        run(&mut d, Vec3::new(0.0, 0.0, 25.0), 0.1);
        assert!(d.rig.borrow().in_transition(), "debe haber transición");
        assert_eq!(d.rig.borrow().zone(), Some("ancha"));
        run(&mut d, Vec3::new(0.0, 0.0, 25.0), 1.2);
        assert!(!d.rig.borrow().in_transition());
        assert_eq!(d.kind(), "side");
        assert!(d.pose.ortho_height.is_some());
        // entra en `sala` (solapada con `grande`): gana la prioridad 1, con su transición de 1 s
        run(&mut d, Vec3::new(0.0, 0.0, 10.0), 0.5);
        assert_eq!(d.rig.borrow().zone(), Some("alta"));
        let k = d.rig.borrow().transition_progress().unwrap();
        assert!(k > 0.2 && k < 0.8, "a mitad de la transición: {k}");
        run(&mut d, Vec3::new(0.0, 0.0, 10.0), 1.0);
        assert_eq!(d.kind(), "fixed_zone");
        assert!((d.pose.eye - Vec3::new(0.0, 6.0, 20.0)).length() < 1e-3, "{:?}", d.pose.eye);
        // sale de todo: vuelve a la cámara de juego
        run(&mut d, Vec3::new(0.0, 0.0, -30.0), 1.5);
        assert_eq!((d.kind(), d.rig.borrow().zone().is_none()), ("third_person", true));
    }

    #[test]
    fn primera_persona_oculta_el_modelo_si_el_juego_quiere() {
        for (hide, kind, want) in [(true, "first", true), (false, "first", false), (true, "third", false)] {
            let mut d = CamDirector::new(CamOpts { kind: kind.into(), hide_self: hide, ..Default::default() }, Vec3::ZERO);
            run(&mut d, Vec3::ZERO, 0.2);
            assert_eq!(d.hide_target(), want, "{kind} hide_self={hide}");
        }
    }

    #[test]
    fn banderas() {
        let o = CamOpts::from_args(&s(&["--camera", "iso", "--cam-dist", "20", "--cam-ortho", "10", "--cam-shoulder", "left", "--cam-fov", "60"])).unwrap();
        assert_eq!((o.kind.as_str(), o.dist, o.ortho, o.fov_deg), ("iso", Some(20.0), Some(10.0), Some(60.0)));
        assert!(o.shoulder.unwrap() < 0.0 && o.hide_self);
        assert!(!CamOpts::from_args(&s(&["--cam-show-self"])).unwrap().hide_self);
        for mal in [&["--camera", "x"][..], &["--cam-dist", "0"], &["--cam-fov", "300"], &["--cam-ortho", "a"], &["--cam-shoulder", "zzz"]] {
            assert!(CamOpts::from_args(&s(mal)).is_err(), "{mal:?}");
        }
        // el valor por defecto conserva la cámara de siempre
        let d = CamDirector::new(CamOpts::default(), Vec3::ZERO);
        let r = d.rig.borrow();
        let t = r.mode_ref::<ThirdPerson>().unwrap();
        assert_eq!((t.distance, t.height, t.fov_y), (5.0, 1.4, 55f32.to_radians()));
    }

    #[test]
    fn rutas_con_nombre() {
        let m = parse_paths("campath 1\n# comentario\npath a\n0 0 3 10 0 1 0 50\n2 5 3 5 0 1 0 50 @llega\npath b ease 0.5\n0 0 0 0 0 0 -1\n1 0 0 1 0 0 -1\n").unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(m["a"].duration(), 2.0);
        assert_eq!(m["b"].ease, 0.5);
        for mal in ["", "campath 2\n", "campath 1\n0 0 0 0 0 0 0\n", "campath 1\npath a\n0 x\n", "campath 1\npath a\n0 0 0 0 0 0 1\n1 0 0 1 0 0 1\npath a\n0 0 0 0 0 0 1\n1 0 0 1 0 0 1\n", "campath 1\npath\n"] {
            assert!(parse_paths(mal).is_err(), "{mal:?}");
        }
    }

    #[test]
    fn comandos_aplican_y_acumulan_errores() {
        use events::camera_cmds::parse_camera;
        let mut d = director();
        run(&mut d, Vec3::new(0.0, 0.0, -30.0), 0.2);
        fn x(d: &mut CamDirector, n: &str, a: &[&str]) -> bool {
            let c = parse_camera(n, &s(a)).unwrap().unwrap();
            d.exec(c, 1)
        }
        assert!(!x(&mut d, "camera_zone", &["inexistente"]));
        assert!(!x(&mut d, "camera_look", &["nadie"]));
        assert!(!x(&mut d, "camera_path", &["nada"]));
        assert!(!x(&mut d, "camera_pop", &[]));
        assert_eq!(d.take_errors().len(), 4);
        assert!(!x(&mut d, "camera", &["iso", "0"]));
        run(&mut d, Vec3::new(0.0, 0.0, -30.0), 0.1);
        assert_eq!(d.kind(), "isometric");
        // camera_wait solo espera si hay algo en marcha
        assert!(!x(&mut d, "camera_wait", &[]));
        assert!(!x(&mut d, "camera_zone", &["alta", "1"]));
        assert!(x(&mut d, "camera_wait", &[]), "transición en curso: espera");
    }
}
