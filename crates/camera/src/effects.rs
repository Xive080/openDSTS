//! Efectos aditivos sobre la pose final: temblor, golpe de FOV, balanceo de caminar, alabeo (roll) y
//! "mirar a un punto" con mezcla suave de entrada y salida. Todos son deterministas (ruido por semilla)
//! y decaen hasta desaparecer.
use crate::kv::{Reader, Writer};
use crate::math::*;
use crate::CameraPose;
use glam::{Quat, Vec3};

/// Temblor. Amplitud `intensity * e^(-decay * t)`, opcionalmente con fundido lineal a 0 en `duration` s.
#[derive(Clone, Debug, PartialEq)]
pub struct Shake {
    /// Desplazamiento máximo inicial (m).
    pub intensity: f32,
    /// Frecuencia (Hz) del ruido.
    pub frequency: f32,
    /// Decaimiento exponencial (1/s); 0 = no decae por sí solo.
    pub decay: f32,
    /// Si es `Some`, el temblor es solo a lo largo de esa dirección del mundo; si no, en el plano de la pantalla.
    pub direction: Option<Vec3>,
    /// Alabeo máximo inicial (rad) que acompaña al temblor.
    pub roll: f32,
    /// Duración total (s); `None` = hasta que la amplitud sea despreciable.
    pub duration: Option<f32>,
    pub seed: u32,
    pub t: f32,
}
impl Shake {
    pub fn new(intensity: f32, frequency: f32, decay: f32) -> Shake { Shake { intensity, frequency, decay, direction: None, roll: 0.0, duration: None, seed: 1, t: 0.0 } }
    pub fn along(mut self, dir: Vec3) -> Self { self.direction = Some(dir.normalize_or_zero()); self }
    pub fn lasting(mut self, secs: f32) -> Self { self.duration = Some(secs); self }
    pub fn with_seed(mut self, s: u32) -> Self { self.seed = s; self }
    /// Factor de amplitud actual en `[0, 1]`.
    pub fn envelope(&self) -> f32 {
        let e = (-self.decay * self.t).exp();
        match self.duration { Some(d) if d > 0.0 => e * (1.0 - self.t / d).max(0.0), Some(_) => 0.0, None => e }
    }
    pub fn finished(&self) -> bool { self.envelope() < 1e-3 || self.duration.map_or(false, |d| self.t >= d) }
    /// Desplazamiento en el marco de cámara `(derecha, arriba)` o a lo largo de `direction` (devuelto como vector mundo)
    /// y alabeo, en el instante actual.
    fn sample(&self, right: Vec3, up: Vec3) -> (Vec3, f32) {
        let a = self.intensity * self.envelope();
        let x = self.t * self.frequency;
        let off = match self.direction {
            Some(d) => d * smooth_noise(x, self.seed) * a,
            None => right * smooth_noise(x, self.seed) * a + up * smooth_noise(x, self.seed.wrapping_add(101)) * a,
        };
        (off, smooth_noise(x, self.seed.wrapping_add(202)) * self.roll * self.envelope())
    }
}

/// Golpe de FOV: sube hasta `amount` en `attack` s y vuelve a 0 en `release` s.
#[derive(Clone, Debug, PartialEq)]
pub struct Punch {
    /// Variación del FOV (rad); negativa = acercar.
    pub amount: f32,
    pub attack: f32,
    pub release: f32,
    pub t: f32,
}
impl Punch {
    pub fn new(amount: f32, attack: f32, release: f32) -> Punch { Punch { amount, attack, release, t: 0.0 } }
    /// Variación actual del FOV (rad).
    pub fn value(&self) -> f32 {
        let k = if self.t < self.attack { smoothstep(self.t / self.attack.max(1e-6)) } else { 1.0 - smoothstep((self.t - self.attack) / self.release.max(1e-6)) };
        self.amount * k
    }
    pub fn finished(&self) -> bool { self.t >= self.attack + self.release }
}

/// Balanceo de caminar aditivo: oscilación vertical y lateral ligada a la velocidad del objetivo.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkBob {
    pub enabled: bool,
    /// Amplitud vertical y lateral (m).
    pub amplitude: f32,
    pub sway: f32,
    /// Pasos por metro recorrido.
    pub steps_per_meter: f32,
    weight: f32,
    phase: f32,
}
impl Default for WalkBob {
    fn default() -> Self { WalkBob { enabled: false, amplitude: 0.04, sway: 0.02, steps_per_meter: 0.6, weight: 0.0, phase: 0.0 } }
}

/// Encuadre de un punto (p. ej. un NPC en un diálogo) con mezcla de entrada y de salida.
#[derive(Clone, Debug, PartialEq)]
pub struct LookAt {
    pub point: Vec3,
    /// Fuerza final de la mezcla (0..1; 1 = mira del todo al punto).
    pub strength: f32,
    pub blend_in: f32,
    pub blend_out: f32,
    /// Giro máximo respecto a la pose original (rad).
    pub max_angle: Option<f32>,
    releasing: bool,
    /// Progreso lineal 0..1 de la mezcla.
    progress: f32,
}

/// Conjunto de efectos activos.
#[derive(Clone, Debug, Default)]
pub struct Effects {
    pub shakes: Vec<Shake>,
    pub punches: Vec<Punch>,
    pub bob: WalkBob,
    roll: f32,
    roll_goal: f32,
    roll_tau: f32,
    look: Option<LookAt>,
    next_seed: u32,
}
impl Effects {
    pub fn new() -> Effects { Effects::default() }
    /// Añade un temblor. Si la semilla es la de por defecto, usa una distinta por temblor (determinista).
    pub fn add_shake(&mut self, mut s: Shake) {
        if s.seed == 1 {
            self.next_seed = self.next_seed.wrapping_add(1);
            s.seed = 1 + self.next_seed;
        }
        self.shakes.push(s);
    }
    pub fn add_punch(&mut self, p: Punch) { self.punches.push(p); }
    pub fn clear_shakes(&mut self) { self.shakes.clear(); }
    /// Inclina la imagen hasta `angle` (rad) con constante de tiempo `tau` (s).
    pub fn set_roll(&mut self, angle: f32, tau: f32) { self.roll_goal = angle; self.roll_tau = tau; }
    pub fn roll(&self) -> f32 { self.roll }
    /// Empieza a encuadrar `point`; vuelve a llamar para seguir a un objetivo móvil.
    pub fn look_at(&mut self, point: Vec3, blend_in: f32, strength: f32) {
        match &mut self.look {
            Some(l) => { l.point = point; l.strength = strength; l.blend_in = blend_in; l.releasing = false; }
            None => self.look = Some(LookAt { point, strength, blend_in, blend_out: 0.5, max_angle: None, releasing: false, progress: 0.0 }),
        }
    }
    /// Limita el giro del encuadre (rad).
    pub fn set_look_max_angle(&mut self, a: Option<f32>) { if let Some(l) = &mut self.look { l.max_angle = a; } }
    /// Actualiza el punto encuadrado sin reiniciar la mezcla.
    pub fn set_look_point(&mut self, p: Vec3) { if let Some(l) = &mut self.look { l.point = p; } }
    /// Suelta el encuadre con retorno suave de `blend_out` s.
    pub fn release_look(&mut self, blend_out: f32) { if let Some(l) = &mut self.look { l.releasing = true; l.blend_out = blend_out; } }
    /// Mezcla actual del encuadre (0..1, ya con curva y fuerza), o `None` si no hay.
    pub fn look_weight(&self) -> Option<f32> { self.look.as_ref().map(|l| smoothstep(l.progress) * l.strength) }
    pub fn looking(&self) -> bool { self.look.is_some() }
    /// `true` si ningún efecto altera la pose.
    pub fn is_idle(&self) -> bool {
        self.shakes.is_empty() && self.punches.is_empty() && !self.bob.enabled && self.bob.weight < 1e-3 && self.roll.abs() < 1e-4 && self.roll_goal.abs() < 1e-4 && self.look.is_none()
    }
    /// Avanza `dt`; `speed` = velocidad horizontal del objetivo (m/s) para el balanceo.
    pub fn update(&mut self, dt: f32, speed: f32) {
        for s in &mut self.shakes { s.t += dt; }
        self.shakes.retain(|s| !s.finished());
        for p in &mut self.punches { p.t += dt; }
        self.punches.retain(|p| !p.finished());
        self.roll = if self.roll_tau <= 0.0 { self.roll_goal } else { damp_f(self.roll, self.roll_goal, dt, self.roll_tau) };
        if (self.roll - self.roll_goal).abs() < 1e-5 { self.roll = self.roll_goal; }
        let b = &mut self.bob;
        b.phase = (b.phase + speed * dt * b.steps_per_meter * std::f32::consts::TAU) % (std::f32::consts::TAU * 1000.0);
        b.weight = damp_f(b.weight, if b.enabled && speed > 0.1 { 1.0 } else { 0.0 }, dt, 0.12);
        if b.weight < 1e-4 { b.weight = 0.0; }
        if let Some(l) = &mut self.look {
            if l.releasing {
                l.progress -= if l.blend_out <= 0.0 { 1.0 } else { dt / l.blend_out };
                if l.progress <= 0.0 { self.look = None; }
            } else {
                l.progress = (l.progress + if l.blend_in <= 0.0 { 1.0 } else { dt / l.blend_in }).min(1.0);
            }
        }
    }
    /// Aplica los efectos a `pose`.
    pub fn apply(&self, pose: &CameraPose) -> CameraPose {
        let mut p = *pose;
        // 1) encuadre a un punto: gira la cámara sin moverla
        if let Some(l) = &self.look {
            let w = smoothstep(l.progress) * l.strength;
            let to = l.point - p.eye;
            if w > 0.0 && to.length_squared() > 1e-8 {
                let q0 = p.rotation();
                let desired = CameraPose { target: l.point, ..p }.rotation();
                let mut k = w;
                if let Some(max) = l.max_angle {
                    let ang = q0.angle_between(desired);
                    if ang > 1e-6 { k = k.min(max / ang); }
                }
                p = p.with_rotation(q0.slerp(desired, k.clamp(0.0, 1.0)), pose.distance().max(1e-3));
            }
        }
        let (fwd, mut up) = (p.forward(), p.up.normalize_or(Vec3::Y));
        let right = fwd.cross(up).normalize_or_zero();
        up = right.cross(fwd);
        let mut shift = Vec3::ZERO;
        // 2) balanceo de caminar
        let b = &self.bob;
        if b.weight > 0.0 {
            shift += up * (((b.phase * 2.0).sin().abs() * 2.0 - 1.0) * b.amplitude * b.weight) + right * (b.phase.sin() * b.sway * b.weight);
        }
        // 3) temblor
        let mut roll = self.roll;
        for s in &self.shakes {
            let (o, r) = s.sample(right, up);
            shift += o;
            roll += r;
        }
        p.eye += shift;
        p.target += shift;
        // 4) alabeo
        if roll != 0.0 {
            p.up = Quat::from_axis_angle(p.forward(), roll) * p.up;
        }
        // 5) golpes de FOV
        let dfov: f32 = self.punches.iter().map(Punch::value).sum();
        if dfov != 0.0 {
            match p.ortho_height {
                // en ortográfica el cambio de FOV equivale a escalar el alto con la misma razón de tangentes (ref. 60 grados)
                Some(h) => {
                    let r = 60f32.to_radians();
                    p.ortho_height = Some(h * ((r + dfov) * 0.5).tan().max(1e-3) / (r * 0.5).tan());
                }
                None => p.fov_y = (p.fov_y + dfov).clamp(0.05, 3.0),
            }
        }
        p
    }

    pub fn save_text(&self) -> String {
        let mut w = Writer::new();
        w.f("roll", self.roll).f("roll_goal", self.roll_goal).f("roll_tau", self.roll_tau).u("next_seed", self.next_seed);
        let b = &self.bob;
        w.b("bob_enabled", b.enabled).f("bob_amplitude", b.amplitude).f("bob_sway", b.sway).f("bob_steps", b.steps_per_meter).f("bob_phase", b.phase).f("bob_weight", b.weight);
        let mut out = w.finish();
        for s in &self.shakes {
            let (d, hd) = s.direction.map_or((Vec3::ZERO, 0), |d| (d, 1));
            out.push_str(&format!("shake {:?} {:?} {:?} {:?} {:?} {:?} {:?} {} {:?} {} {:?}\n", s.intensity, s.frequency, s.decay, d.x, d.y, d.z, s.roll, hd, s.duration.unwrap_or(-1.0), s.seed, s.t));
        }
        for p in &self.punches { out.push_str(&format!("punch {:?} {:?} {:?} {:?}\n", p.amount, p.attack, p.release, p.t)); }
        if let Some(l) = &self.look {
            out.push_str(&format!("look {:?} {:?} {:?} {:?} {:?} {:?} {:?} {} {:?}\n", l.point.x, l.point.y, l.point.z, l.strength, l.blend_in, l.blend_out, l.max_angle.unwrap_or(-1.0), l.releasing as u8, l.progress));
        }
        out
    }
    pub fn load_text(&mut self, text: &str) -> Result<(), String> {
        let r = Reader::new(text);
        let mut e = Effects::default();
        r.set_f("roll", &mut e.roll)?; r.set_f("roll_goal", &mut e.roll_goal)?; r.set_f("roll_tau", &mut e.roll_tau)?;
        if let Some(v) = r.f("next_seed")? { e.next_seed = v as u32; }
        r.set_b("bob_enabled", &mut e.bob.enabled)?; r.set_f("bob_amplitude", &mut e.bob.amplitude)?; r.set_f("bob_sway", &mut e.bob.sway)?;
        r.set_f("bob_steps", &mut e.bob.steps_per_meter)?; r.set_f("bob_phase", &mut e.bob.phase)?; r.set_f("bob_weight", &mut e.bob.weight)?;
        for l in text.lines().map(str::trim) {
            let mut it = l.split_whitespace();
            let key = it.next().unwrap_or("");
            let n: Vec<f32> = it.map(|x| x.parse::<f32>().map_err(|_| format!("número inválido `{x}` en `{l}`"))).collect::<Result<_, _>>()?;
            match key {
                "shake" => {
                    if n.len() != 11 { return Err(format!("shake inválido: `{l}`")); }
                    e.shakes.push(Shake { intensity: n[0], frequency: n[1], decay: n[2], direction: (n[7] != 0.0).then(|| Vec3::new(n[3], n[4], n[5])), roll: n[6], duration: (n[8] >= 0.0).then_some(n[8]), seed: n[9] as u32, t: n[10] });
                }
                "punch" => {
                    if n.len() != 4 { return Err(format!("punch inválido: `{l}`")); }
                    e.punches.push(Punch { amount: n[0], attack: n[1], release: n[2], t: n[3] });
                }
                "look" => {
                    if n.len() != 9 { return Err(format!("look inválido: `{l}`")); }
                    e.look = Some(LookAt { point: Vec3::new(n[0], n[1], n[2]), strength: n[3], blend_in: n[4], blend_out: n[5], max_angle: (n[6] >= 0.0).then_some(n[6]), releasing: n[7] != 0.0, progress: n[8] });
                }
                _ => {}
            }
        }
        *self = e;
        Ok(())
    }
}

impl Writer {
    /// Entero sin signo (como número).
    pub fn u(&mut self, k: &str, v: u32) -> &mut Self { self.0.push_str(&format!("{k} {v}\n")); self }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn base() -> CameraPose { CameraPose { eye: Vec3::new(0.0, 2.0, 10.0), target: Vec3::new(0.0, 2.0, 0.0), ..Default::default() } }

    #[test]
    fn temblor_decae_a_cero_y_desaparece() {
        let mut e = Effects::new();
        e.add_shake(Shake::new(0.5, 20.0, 4.0));
        let mut max_primero = 0.0f32;
        for _ in 0..30 {
            e.update(1.0 / 60.0, 0.0);
            max_primero = max_primero.max(e.apply(&base()).eye.distance(base().eye));
        }
        assert!(max_primero > 0.05);
        for _ in 0..600 { e.update(1.0 / 60.0, 0.0); }
        assert!(e.shakes.is_empty());
        assert_eq!(e.apply(&base()), base());
        assert!(e.is_idle());
    }
    #[test]
    fn temblor_direccional_solo_se_mueve_en_su_eje() {
        let mut e = Effects::new();
        e.add_shake(Shake::new(0.4, 15.0, 1.0).along(Vec3::Y));
        for _ in 0..20 {
            e.update(1.0 / 60.0, 0.0);
            let d = e.apply(&base()).eye - base().eye;
            assert!(d.x.abs() < 1e-6 && d.z.abs() < 1e-6);
        }
    }
    #[test]
    fn temblor_es_determinista_y_acotado() {
        let run = || {
            let mut e = Effects::new();
            e.add_shake(Shake::new(0.3, 10.0, 0.5).lasting(2.0));
            (0..100).map(|_| { e.update(0.02, 0.0); e.apply(&base()).eye }).collect::<Vec<_>>()
        };
        let (a, b) = (run(), run());
        assert_eq!(a, b);
        assert!(a.iter().all(|p| p.distance(base().eye) <= 0.3 * 2f32.sqrt() + 1e-4));
    }
    #[test]
    fn golpe_de_fov_sube_y_vuelve() {
        let mut e = Effects::new();
        e.add_punch(Punch::new(-0.2, 0.1, 0.4));
        let f0 = base().fov_y;
        e.update(0.1, 0.0);
        assert!((e.apply(&base()).fov_y - (f0 - 0.2)).abs() < 1e-5, "pico");
        e.update(0.2, 0.0);
        let mid = e.apply(&base()).fov_y;
        assert!(mid > f0 - 0.2 && mid < f0);
        e.update(0.3, 0.0);
        assert_eq!(e.apply(&base()).fov_y, f0);
        assert!(e.punches.is_empty());
    }
    #[test]
    fn golpe_en_ortografica_escala_el_alto() {
        let mut e = Effects::new();
        e.add_punch(Punch::new(-0.3, 0.0, 1.0));
        e.update(0.001, 0.0);
        let p = e.apply(&CameraPose { ortho_height: Some(10.0), ..base() });
        assert!(p.ortho_height.unwrap() < 10.0);
    }
    #[test]
    fn balanceo_solo_con_velocidad_y_vuelve_a_cero() {
        let mut e = Effects::new();
        e.bob.enabled = true;
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for _ in 0..240 { e.update(1.0 / 60.0, 4.0); let y = e.apply(&base()).eye.y; lo = lo.min(y); hi = hi.max(y); }
        assert!(hi - lo > 0.04);
        for _ in 0..240 { e.update(1.0 / 60.0, 0.0); }
        assert_eq!(e.apply(&base()), base());
    }
    #[test]
    fn roll_converge_y_gira_el_up() {
        let mut e = Effects::new();
        e.set_roll(0.3, 0.1);
        for _ in 0..300 { e.update(1.0 / 60.0, 0.0); }
        assert!((e.roll() - 0.3).abs() < 1e-3);
        assert!((e.apply(&base()).roll() - 0.3).abs() < 1e-3);
        e.set_roll(0.0, 0.1);
        for _ in 0..300 { e.update(1.0 / 60.0, 0.0); }
        assert_eq!(e.apply(&base()), base());
    }
    #[test]
    fn mirar_a_un_punto_mezcla_y_retorna() {
        let mut e = Effects::new();
        let npc = Vec3::new(8.0, 2.0, 0.0);
        e.look_at(npc, 0.5, 1.0);
        let dir_npc = (npc - base().eye).normalize();
        e.update(0.25, 0.0);
        let medio = e.apply(&base()).forward();
        assert!(medio.dot(dir_npc) > base().forward().dot(dir_npc) && medio.dot(dir_npc) < 0.9999);
        e.update(0.5, 0.0);
        assert!((e.apply(&base()).forward() - dir_npc).length() < 1e-3, "mira al punto");
        assert_eq!(e.apply(&base()).eye, base().eye, "no se mueve");
        e.release_look(0.5);
        e.update(0.25, 0.0);
        let vuelta = e.apply(&base()).forward();
        assert!(vuelta.dot(base().forward()) > e.apply(&base()).forward().dot(dir_npc) - 1.0);
        e.update(0.5, 0.0);
        assert!(!e.looking());
        assert_eq!(e.apply(&base()), base());
    }
    #[test]
    fn mirar_con_limite_de_angulo() {
        let mut e = Effects::new();
        e.look_at(Vec3::new(50.0, 2.0, 10.0), 0.0, 1.0);
        e.set_look_max_angle(Some(0.2));
        e.update(0.1, 0.0);
        let ang = e.apply(&base()).forward().angle_between(base().forward());
        assert!((ang - 0.2).abs() < 1e-3, "{ang}");
    }
    #[test]
    fn guardado_ida_y_vuelta() {
        let mut e = Effects::new();
        e.add_shake(Shake::new(0.3, 9.0, 1.5).along(Vec3::X).lasting(3.0));
        e.add_shake(Shake::new(0.1, 5.0, 0.5));
        e.add_punch(Punch::new(0.1, 0.1, 0.3));
        e.set_roll(0.2, 0.3);
        e.bob.enabled = true;
        e.look_at(Vec3::new(1.0, 2.0, 3.0), 0.4, 0.8);
        e.update(0.05, 2.0);
        let t = e.save_text();
        let mut n = Effects::new();
        n.load_text(&t).unwrap();
        assert_eq!(n.save_text(), t);
        assert_eq!(n.apply(&base()), e.apply(&base()));
        assert!(n.load_text("shake 1 2").is_err());
    }
}
