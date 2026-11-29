//! Rutas de cinemática: puntos clave `(t, ojo, objetivo, fov)` con curva Catmull-Rom (la misma del modo
//! `--record` de la app), reproducción con velocidad, pausa y bucle, y eventos al llegar a un punto.
//!
//! Formato de texto (una línea por clave, `#` comenta): `t x y z tx ty tz [fov_grados] [@evento]`.
use crate::kv::{Reader, Writer};
use crate::{CameraCtx, CameraMode, CameraPose};
use glam::Vec3;

/// Punto clave de la ruta.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub t: f32,
    pub eye: Vec3,
    pub target: Vec3,
    /// FOV vertical en grados.
    pub fov: f32,
    /// Evento que se emite al alcanzar la clave.
    pub event: Option<String>,
}
impl Key {
    pub fn new(t: f32, eye: Vec3, target: Vec3, fov: f32) -> Key { Key { t, eye, target, fov, event: None } }
    pub fn with_event(mut self, name: &str) -> Key { self.event = Some(name.to_string()); self }
}

/// Evento emitido al pasar por una clave.
#[derive(Clone, Debug, PartialEq)]
pub struct PathEvent {
    pub name: String,
    pub key_index: usize,
    pub time: f32,
}

/// Curva Catmull-Rom uniforme entre `p1` y `p2` con `u` en `[0,1]`.
pub fn catmull(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, u: f32) -> Vec3 {
    let (u2, u3) = (u * u, u * u * u);
    0.5 * ((2.0 * p1) + (p2 - p0) * u + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * u2 + (3.0 * p1 - p0 - 3.0 * p2 + p3) * u3)
}

/// Ruta de cámara.
#[derive(Clone, Debug)]
pub struct CameraPath {
    pub keys: Vec<Key>,
    /// Mezcla (0..1) con `smoothstep` en cada tramo: arranque y parada suaves sin frenar del todo.
    /// 0.35 reproduce la ruta de `--record`; 0 es Catmull-Rom puro.
    pub ease: f32,
    pub near: f32,
    pub far: f32,
}
impl CameraPath {
    /// Ruta con al menos 2 claves, ordenadas por tiempo.
    pub fn new(mut keys: Vec<Key>) -> Result<CameraPath, String> {
        if keys.len() < 2 { return Err("ruta: hacen falta al menos 2 fotogramas clave".into()); }
        if keys.iter().any(|k| !k.t.is_finite() || !k.eye.is_finite() || !k.target.is_finite() || !k.fov.is_finite()) { return Err("ruta: valores no finitos".into()); }
        keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(CameraPath { keys, ease: 0.35, near: 0.1, far: 400.0 })
    }
    pub fn with_ease(mut self, e: f32) -> Self { self.ease = e.clamp(0.0, 1.0); self }
    /// Lee el formato de texto.
    pub fn parse(src: &str) -> Result<CameraPath, String> {
        let mut keys = Vec::new();
        for (i, l) in src.lines().enumerate() {
            let l = l.split('#').next().unwrap_or("").trim();
            if l.is_empty() { continue; }
            let (nums, event) = match l.split_once('@') { Some((a, b)) => (a.trim(), Some(b.trim().to_string())), None => (l, None) };
            let n: Vec<f32> = nums.split_whitespace().map(|x| x.parse::<f32>().map_err(|_| format!("ruta, línea {}: número inválido `{x}`", i + 1))).collect::<Result<_, _>>()?;
            if n.len() < 7 { return Err(format!("ruta, línea {}: faltan campos (t x y z tx ty tz [fov])", i + 1)); }
            keys.push(Key { t: n[0], eye: Vec3::new(n[1], n[2], n[3]), target: Vec3::new(n[4], n[5], n[6]), fov: n.get(7).copied().unwrap_or(55.0), event });
        }
        CameraPath::new(keys)
    }
    pub fn start_time(&self) -> f32 { self.keys[0].t }
    pub fn end_time(&self) -> f32 { self.keys[self.keys.len() - 1].t }
    pub fn duration(&self) -> f32 { self.end_time() - self.start_time() }
    /// `(ojo, objetivo, fov en grados)` en el instante `t` (limitado al rango de la ruta).
    pub fn sample(&self, t: f32) -> (Vec3, Vec3, f32) {
        let k = &self.keys;
        let t = t.clamp(self.start_time(), self.end_time());
        let i = (0..k.len() - 1).rev().find(|&i| k[i].t <= t).unwrap_or(0);
        let (a, b) = (&k[i], &k[i + 1]);
        let u = if b.t > a.t { ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0) } else { 0.0 };
        let u = u * u * (3.0 - 2.0 * u) * self.ease + u * (1.0 - self.ease);
        let g = |j: isize| &k[j.clamp(0, k.len() as isize - 1) as usize];
        let (p0, p3) = (g(i as isize - 1), g(i as isize + 2));
        (catmull(p0.eye, a.eye, b.eye, p3.eye, u), catmull(p0.target, a.target, b.target, p3.target, u), a.fov + (b.fov - a.fov) * u)
    }
    /// Pose en el instante `t`.
    pub fn pose(&self, t: f32) -> CameraPose {
        let (eye, target, fov) = self.sample(t);
        CameraPose { eye, target, up: Vec3::Y, fov_y: fov.to_radians(), ortho_height: None, near: self.near, far: self.far, hide_target: false }
    }
}

/// Reproductor: avanza el tiempo con velocidad, pausa y bucle y emite eventos de las claves cruzadas.
#[derive(Clone, Debug)]
pub struct PathPlayer {
    pub path: CameraPath,
    /// Tiempo actual (mismo dominio que `Key::t`).
    pub time: f32,
    /// Multiplicador de velocidad (>= 0).
    pub speed: f32,
    pub paused: bool,
    pub looping: bool,
    finished: bool,
    /// Último instante ya procesado para eventos (`None` = nada emitido aún).
    last: Option<f32>,
}
impl PathPlayer {
    pub fn new(path: CameraPath) -> PathPlayer {
        let time = path.start_time();
        PathPlayer { path, time, speed: 1.0, paused: false, looping: false, finished: false, last: None }
    }
    pub fn finished(&self) -> bool { self.finished }
    /// Vuelve al principio.
    pub fn restart(&mut self) { self.time = self.path.start_time(); self.finished = false; self.last = None; }
    fn emit(&self, from: Option<f32>, to: f32, out: &mut Vec<PathEvent>) {
        for (i, k) in self.path.keys.iter().enumerate() {
            let crossed = from.map_or(k.t <= to, |f| k.t > f && k.t <= to);
            if crossed {
                if let Some(e) = &k.event { out.push(PathEvent { name: e.clone(), key_index: i, time: k.t }); }
            }
        }
    }
    /// Avanza `dt` s y devuelve los eventos cruzados.
    pub fn advance(&mut self, dt: f32) -> Vec<PathEvent> {
        let mut ev = Vec::new();
        if self.paused || self.finished { return ev; }
        let (start, end) = (self.path.start_time(), self.path.end_time());
        let new_t = self.time + dt.max(0.0) * self.speed.max(0.0);
        if new_t >= end {
            self.emit(self.last, end, &mut ev);
            if self.looping && end > start {
                self.time = start + (new_t - start) % (end - start);
                self.last = None;
                self.emit(None, self.time, &mut ev);
                self.last = Some(self.time);
            } else {
                self.time = end;
                self.finished = true;
                self.last = Some(end);
            }
        } else {
            self.emit(self.last, new_t, &mut ev);
            self.time = new_t;
            self.last = Some(new_t);
        }
        ev
    }
    pub fn pose(&self) -> CameraPose { self.path.pose(self.time) }
}

/// Modo de cámara que reproduce una ruta (para usarlo en transiciones del `CameraRig`).
#[derive(Clone, Debug)]
pub struct PathMode {
    pub player: PathPlayer,
    pending: Vec<PathEvent>,
}
impl Default for PathMode {
    fn default() -> Self {
        let path = CameraPath::new(vec![Key::new(0.0, Vec3::new(0.0, 2.0, 6.0), Vec3::ZERO, 55.0), Key::new(1.0, Vec3::new(0.0, 2.0, 5.0), Vec3::ZERO, 55.0)]).unwrap();
        PathMode { player: PathPlayer::new(path), pending: Vec::new() }
    }
}
impl PathMode {
    pub fn new(path: CameraPath) -> PathMode { PathMode { player: PathPlayer::new(path), pending: Vec::new() } }
    /// Eventos acumulados desde la última llamada.
    pub fn take_events(&mut self) -> Vec<PathEvent> { std::mem::take(&mut self.pending) }
}
impl CameraMode for PathMode {
    fn snap(&mut self, _ctx: &CameraCtx) { self.player.restart(); }
    fn update(&mut self, _ctx: &CameraCtx, dt: f32) -> CameraPose {
        let ev = self.player.advance(dt);
        self.pending.extend(ev);
        self.player.pose()
    }
    fn kind(&self) -> &'static str { "path" }
    fn save_text(&self) -> String {
        let p = &self.player;
        let mut w = Writer::new();
        w.f("time", p.time).f("speed", p.speed).b("paused", p.paused).b("looping", p.looping).b("finished", p.finished).f("ease", p.path.ease).f("near", p.path.near).f("far", p.path.far);
        let mut out = w.finish();
        for k in &p.path.keys {
            out.push_str(&format!("key {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}{}\n", k.t, k.eye.x, k.eye.y, k.eye.z, k.target.x, k.target.y, k.target.z, k.fov, k.event.as_ref().map_or(String::new(), |e| format!(" @{e}"))));
        }
        out
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        let r = Reader::new(text);
        let keys_src: String = text.lines().filter_map(|l| l.trim().strip_prefix("key ")).collect::<Vec<_>>().join("\n");
        let mut path = if keys_src.is_empty() { self.player.path.clone() } else { CameraPath::parse(&keys_src)? };
        r.set_f("ease", &mut path.ease)?; r.set_f("near", &mut path.near)?; r.set_f("far", &mut path.far)?;
        let mut p = PathPlayer::new(path);
        r.set_f("time", &mut p.time)?; r.set_f("speed", &mut p.speed)?; r.set_b("paused", &mut p.paused)?; r.set_b("looping", &mut p.looping)?; r.set_b("finished", &mut p.finished)?;
        p.last = Some(p.time); // los eventos ya pasados no se repiten tras cargar
        self.player = p;
        self.pending.clear();
        Ok(())
    }
    crate::mode_boilerplate!();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ruta() -> CameraPath {
        CameraPath::new(vec![
            Key::new(0.0, Vec3::new(0.0, 2.0, 10.0), Vec3::ZERO, 50.0).with_event("inicio"),
            Key::new(2.0, Vec3::new(5.0, 3.0, 5.0), Vec3::new(1.0, 1.0, 0.0), 40.0).with_event("medio"),
            Key::new(4.0, Vec3::new(10.0, 2.0, 0.0), Vec3::new(2.0, 1.0, 0.0), 60.0),
            Key::new(5.0, Vec3::new(12.0, 2.0, -3.0), Vec3::new(2.0, 1.0, -2.0), 55.0).with_event("fin"),
        ])
        .unwrap()
    }
    #[test]
    fn pasa_exactamente_por_los_puntos_clave() {
        for ease in [0.0, 0.35, 1.0] {
            let p = ruta().with_ease(ease);
            for k in &p.keys {
                let (e, t, f) = p.sample(k.t);
                assert!((e - k.eye).length() < 1e-4 && (t - k.target).length() < 1e-4 && (f - k.fov).abs() < 1e-3, "ease {ease} t {}", k.t);
            }
        }
    }
    #[test]
    fn replica_la_formula_de_la_app() {
        // misma entrada que app::path_camera: u' = smoothstep(u)*0.35 + u*0.65 y Catmull con extremos duplicados
        let p = ruta();
        let (e, _, _) = p.sample(1.0);
        let u = 0.5f32;
        let u = u * u * (3.0 - 2.0 * u) * 0.35 + u * 0.65;
        let k = &p.keys;
        assert!((e - catmull(k[0].eye, k[0].eye, k[1].eye, k[2].eye, u)).length() < 1e-5);
    }
    #[test]
    fn fuera_de_rango_se_limita_y_es_continua() {
        let p = ruta();
        assert_eq!(p.sample(-5.0).0, p.keys[0].eye);
        assert_eq!(p.sample(99.0).0, p.keys[3].eye);
        let mut prev = p.sample(0.0).0;
        for i in 1..=500 {
            let e = p.sample(i as f32 * 0.01).0;
            assert!(e.distance(prev) < 0.2);
            prev = e;
        }
    }
    #[test]
    fn parse_con_eventos_y_errores() {
        let p = CameraPath::parse("# ruta\n0 0 1 5 0 0 0 50 @a\n2 1 1 5 0 0 0\n").unwrap();
        assert_eq!(p.keys[0].event.as_deref(), Some("a"));
        assert_eq!(p.keys[1].fov, 55.0);
        assert!(CameraPath::parse("0 0 1 5 0 0 0").is_err());
        assert!(CameraPath::parse("0 0 1 5 0 0\n1 0 0 0 0 0 0").is_err());
        assert!(CameraPath::parse("0 0 x 5 0 0 0\n1 0 0 0 0 0 0").is_err());
    }
    #[test]
    fn reproduccion_eventos_una_sola_vez_y_fin() {
        let mut pl = PathPlayer::new(ruta());
        let mut nombres = Vec::new();
        for _ in 0..600 { nombres.extend(pl.advance(0.01).into_iter().map(|e| e.name)); }
        assert_eq!(nombres, ["inicio", "medio", "fin"]);
        assert!(pl.finished());
        assert!((pl.time - 5.0).abs() < 1e-5);
        assert!(pl.advance(1.0).is_empty());
    }
    #[test]
    fn velocidad_pausa_y_bucle() {
        let mut a = PathPlayer::new(ruta());
        a.speed = 2.0;
        a.advance(1.0);
        assert!((a.time - 2.0).abs() < 1e-6);
        a.paused = true;
        a.advance(1.0);
        assert!((a.time - 2.0).abs() < 1e-6);
        let mut l = PathPlayer::new(ruta());
        l.looping = true;
        let mut n = 0;
        for _ in 0..1100 { n += l.advance(0.01).iter().filter(|e| e.name == "inicio").count(); }
        assert!(!l.finished());
        assert_eq!(n, 3, "inicio al empezar y en cada vuelta (2)");
        assert!(l.time >= 0.0 && l.time <= 5.0);
    }
    #[test]
    fn evento_en_un_salto_grande_no_se_pierde() {
        let mut pl = PathPlayer::new(ruta());
        let ev = pl.advance(100.0);
        assert_eq!(ev.len(), 3);
        assert_eq!(ev[2].key_index, 3);
    }
    #[test]
    fn modo_ida_y_vuelta() {
        let mut m = PathMode::new(ruta());
        m.player.speed = 1.5;
        m.player.looping = true;
        let ctx = CameraCtx::at(Vec3::ZERO, &crate::NoCollider);
        m.update(&ctx, 1.0);
        let t = m.save_text();
        let mut n = PathMode::default();
        n.load_text(&t).unwrap();
        assert_eq!(n.save_text(), t);
        assert_eq!(n.player.path.keys, m.player.path.keys);
        assert!(n.take_events().is_empty());
        assert_eq!(m.take_events().len(), 1);
    }
}
