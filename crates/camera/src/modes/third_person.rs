//! Tercera persona configurable: cámara detrás del objetivo con hombro, lag, límites de pitch,
//! colisión con acercamiento rápido y recuperación lenta, y auto-recentrado opcional.
use crate::kv::{Reader, Writer};
use crate::math::*;
use crate::{CameraCtx, CameraMode, CameraPose};
use glam::Vec3;

/// Tercera persona. El apuntado lo da `ctx.aim_yaw/aim_pitch`; la cámara lo sigue con retardo.
#[derive(Clone, Debug)]
pub struct ThirdPerson {
    /// Distancia deseada del pivote al ojo (m).
    pub distance: f32,
    /// Altura del pivote sobre los pies (m).
    pub height: f32,
    /// Desplazamiento lateral del hombro (m): positivo = derecha, negativo = izquierda.
    pub shoulder: f32,
    /// Desplazamiento extra del objetivo en el marco de la cámara (x derecha, y arriba, z adelante).
    pub target_offset: Vec3,
    /// Constante de tiempo (s) del seguimiento de posición; 0 = rígido.
    pub follow_lag: f32,
    /// Constante de tiempo (s) del seguimiento de orientación; 0 = rígido.
    pub rotation_lag: f32,
    /// Límites de pitch (rad), `min < max`.
    pub pitch_min: f32,
    pub pitch_max: f32,
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
    /// Margen (m) que la cámara guarda respecto a la pared.
    pub collision_margin: f32,
    /// Distancia mínima permitida por colisión (m).
    pub min_distance: f32,
    /// Constante de tiempo al acercarse por una pared (corta = rápido) y al recuperarse (larga = suave).
    pub approach_tau: f32,
    pub recover_tau: f32,
    /// Auto-recentrado tras andar: `Some((espera_s, velocidad_rad_s))`.
    pub auto_recenter: Option<(f32, f32)>,
    // --- estado
    pivot: Vec3,
    yaw: f32,
    pitch: f32,
    cur_dist: f32,
    yaw_bias: f32,
    idle: f32,
    last_aim: Option<(f32, f32)>,
    started: bool,
}
impl Default for ThirdPerson {
    fn default() -> Self {
        ThirdPerson {
            distance: 5.0, height: 1.5, shoulder: 0.0, target_offset: Vec3::ZERO, follow_lag: 0.0, rotation_lag: 0.0,
            pitch_min: -60f32.to_radians(), pitch_max: 70f32.to_radians(), fov_y: 55f32.to_radians(), near: 0.1, far: 300.0,
            collision_margin: 0.25, min_distance: 0.4, approach_tau: 0.04, recover_tau: 0.45, auto_recenter: None,
            pivot: Vec3::ZERO, yaw: 0.0, pitch: 0.0, cur_dist: 5.0, yaw_bias: 0.0, idle: 0.0, last_aim: None, started: false,
        }
    }
}
impl ThirdPerson {
    pub fn new() -> ThirdPerson { ThirdPerson::default() }
    /// Hombro izquierdo (`m` metros) o derecho.
    pub fn with_shoulder(mut self, m: f32) -> Self { self.shoulder = m; self }
    pub fn with_lag(mut self, follow: f32, rotation: f32) -> Self { self.follow_lag = follow; self.rotation_lag = rotation; self }
    pub fn with_auto_recenter(mut self, wait: f32, speed: f32) -> Self { self.auto_recenter = Some((wait, speed)); self }
    /// Cambia de hombro (invierte el signo del desplazamiento).
    pub fn swap_shoulder(&mut self) { self.shoulder = -self.shoulder; }
    /// Distancia actual tras colisión (m).
    pub fn current_distance(&self) -> f32 { self.cur_dist }
    /// Corrección de yaw (rad) que el recentrado ha sumado al apuntado del juego.
    pub fn yaw_bias(&self) -> f32 { self.yaw_bias }
    /// Orientación efectiva actual (yaw, pitch).
    pub fn yaw_pitch(&self) -> (f32, f32) { (self.yaw, self.pitch) }

    fn ideal_pivot(&self, ctx: &CameraCtx) -> Vec3 { ctx.target_pos + Vec3::Y * self.height }
    fn want_angles(&self, ctx: &CameraCtx) -> (f32, f32) {
        (ctx.aim_yaw + self.yaw_bias, ctx.aim_pitch.clamp(self.pitch_min, self.pitch_max))
    }
    fn frame(yaw: f32) -> (Vec3, Vec3) {
        let fwd = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
        (fwd, Vec3::new(-fwd.z, 0.0, fwd.x))
    }
}
impl CameraMode for ThirdPerson {
    fn snap(&mut self, ctx: &CameraCtx) {
        let (y, p) = self.want_angles(ctx);
        self.yaw = y;
        self.pitch = p;
        self.pivot = self.ideal_pivot(ctx);
        self.cur_dist = self.distance;
        self.last_aim = Some((ctx.aim_yaw, ctx.aim_pitch));
        self.started = true;
    }
    fn update(&mut self, ctx: &CameraCtx, dt: f32) -> CameraPose {
        if !self.started { self.snap(ctx); }
        // auto-recentrado: tras `espera` s sin tocar el apuntado y andando, el yaw va hacia la dirección de marcha
        if let Some((wait, speed)) = self.auto_recenter {
            let moved = self.last_aim.map_or(false, |(y, p)| (y - ctx.aim_yaw).abs() > 1e-4 || (p - ctx.aim_pitch).abs() > 1e-4);
            if moved { self.idle = 0.0; } else if ctx.speed() > 0.2 { self.idle += dt; }
            if self.idle >= wait && ctx.speed() > 0.2 {
                let v = ctx.target_velocity;
                let heading = (-v.x).atan2(-v.z);
                let diff = wrap_angle(heading - (ctx.aim_yaw + self.yaw_bias));
                let step = (speed * dt).min(diff.abs());
                self.yaw_bias = wrap_angle(self.yaw_bias + step * diff.signum());
            }
        }
        self.last_aim = Some((ctx.aim_yaw, ctx.aim_pitch));
        let (wy, wp) = self.want_angles(ctx);
        self.yaw = damp_angle(self.yaw, wy, dt, self.rotation_lag);
        self.pitch = damp_f(self.pitch, wp, dt, self.rotation_lag);
        self.pivot = damp_v(self.pivot, self.ideal_pivot(ctx), dt, self.follow_lag);
        let (fwd, right) = Self::frame(self.yaw);
        let look = dir_from_yaw_pitch(self.yaw, self.pitch);
        let focus = self.pivot + right * self.target_offset.x + Vec3::Y * self.target_offset.y + fwd * self.target_offset.z;
        let back = -look;
        // origen del rayo: el foco desplazado al hombro (el ojo se coloca a ese lado)
        let anchor = focus + right * self.shoulder;
        let dist = match ctx.collider.raycast(anchor, back, self.distance + self.collision_margin) {
            Some(t) => (t - self.collision_margin).clamp(self.min_distance.min(self.distance), self.distance),
            None => self.distance,
        };
        let tau = if dist < self.cur_dist { self.approach_tau } else { self.recover_tau };
        self.cur_dist = damp_f(self.cur_dist, dist, dt, tau).clamp(self.min_distance.min(self.distance), self.distance);
        let eye = anchor + back * self.cur_dist;
        CameraPose { eye, target: anchor + look * 10.0_f32.max(self.distance), up: Vec3::Y, fov_y: self.fov_y, ortho_height: None, near: self.near, far: self.far, hide_target: false }
    }
    fn kind(&self) -> &'static str { "third_person" }
    fn save_text(&self) -> String {
        let mut w = Writer::new();
        w.f("distance", self.distance).f("height", self.height).f("shoulder", self.shoulder).v3("target_offset", self.target_offset)
            .f("follow_lag", self.follow_lag).f("rotation_lag", self.rotation_lag).f("pitch_min", self.pitch_min).f("pitch_max", self.pitch_max)
            .f("fov_y", self.fov_y).f("near", self.near).f("far", self.far).f("collision_margin", self.collision_margin).f("min_distance", self.min_distance)
            .f("approach_tau", self.approach_tau).f("recover_tau", self.recover_tau);
        if let Some((a, b)) = self.auto_recenter { w.s("auto_recenter", &format!("{a:?} {b:?}")); }
        w.f("yaw_bias", self.yaw_bias).f("cur_dist", self.cur_dist);
        w.finish()
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        let r = Reader::new(text);
        r.set_f("distance", &mut self.distance)?; r.set_f("height", &mut self.height)?; r.set_f("shoulder", &mut self.shoulder)?;
        r.set_v3("target_offset", &mut self.target_offset)?; r.set_f("follow_lag", &mut self.follow_lag)?; r.set_f("rotation_lag", &mut self.rotation_lag)?;
        r.set_f("pitch_min", &mut self.pitch_min)?; r.set_f("pitch_max", &mut self.pitch_max)?; r.set_f("fov_y", &mut self.fov_y)?;
        r.set_f("near", &mut self.near)?; r.set_f("far", &mut self.far)?; r.set_f("collision_margin", &mut self.collision_margin)?;
        r.set_f("min_distance", &mut self.min_distance)?; r.set_f("approach_tau", &mut self.approach_tau)?; r.set_f("recover_tau", &mut self.recover_tau)?;
        self.auto_recenter = match r.raw("auto_recenter") {
            Some(v) => {
                let n: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                if n.len() != 2 { return Err(format!("auto_recenter inválido: `{v}`")); }
                Some((n[0], n[1]))
            }
            None => None,
        };
        r.set_f("yaw_bias", &mut self.yaw_bias)?; r.set_f("cur_dist", &mut self.cur_dist)?;
        self.started = false; // recoloca el pivote en el siguiente update
        Ok(())
    }
    crate::mode_boilerplate!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CameraCollider, NoCollider};

    /// Pared simulada: plano en Z = `z` que bloquea rayos que lo cruzan.
    struct Wall(f32);
    impl CameraCollider for Wall {
        fn raycast(&self, o: Vec3, d: Vec3, max: f32) -> Option<f32> {
            if d.z.abs() < 1e-6 { return None; }
            let t = (self.0 - o.z) / d.z;
            (t >= 0.0 && t <= max).then_some(t)
        }
    }

    #[test]
    fn posicion_esperada_detras_del_objetivo() {
        let mut m = ThirdPerson::default();
        let ctx = CameraCtx::at(Vec3::new(2.0, 0.0, 3.0), &NoCollider);
        let p = m.update(&ctx, 1.0 / 60.0);
        // yaw 0 mira a -Z: la cámara queda a +Z, a `distance` del pivote y a su altura (pitch 0)
        assert!((p.eye - Vec3::new(2.0, 1.5, 8.0)).length() < 1e-4, "{:?}", p.eye);
        assert!((p.forward() - (-Vec3::Z)).length() < 1e-4);
    }
    #[test]
    fn hombro_desplaza_a_los_lados() {
        let ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        let d = ThirdPerson::default().with_shoulder(0.8).update(&ctx, 0.016);
        let i = ThirdPerson::default().with_shoulder(-0.8).update(&ctx, 0.016);
        // yaw 0: derecha = +X
        assert!((d.eye.x - 0.8).abs() < 1e-4 && (i.eye.x + 0.8).abs() < 1e-4);
    }
    #[test]
    fn colision_acerca_rapido_y_recupera_suave() {
        let mut m = ThirdPerson::default();
        let libre = CameraCtx::at(Vec3::ZERO, &NoCollider);
        m.update(&libre, 0.016);
        let pared = Wall(3.0); // pivote en z=0, ojo ideal en z=5 => pared a 3 m
        let ctx = CameraCtx::at(Vec3::ZERO, &pared);
        for _ in 0..120 { m.update(&ctx, 1.0 / 60.0); }
        let p = m.update(&ctx, 1.0 / 60.0);
        assert!(p.eye.z <= 3.0 - m.collision_margin + 0.02 && p.eye.z > 2.0, "ojo en {}", p.eye.z);
        assert!(m.current_distance() < m.distance);
        // se acerca más rápido de lo que se recupera
        let mut a = ThirdPerson::default();
        a.update(&libre, 0.016);
        a.update(&ctx, 0.1);
        let acercado = a.distance - a.current_distance();
        let mut b = a.clone();
        for _ in 0..120 { b.update(&ctx, 1.0 / 60.0); }
        let antes = b.current_distance();
        b.update(&libre, 0.1);
        assert!(b.current_distance() - antes < acercado, "recuperar debe ser más lento que acercar");
        for _ in 0..600 { b.update(&libre, 1.0 / 60.0); }
        assert!((b.current_distance() - b.distance).abs() < 0.01);
    }
    #[test]
    fn amortiguacion_converge() {
        let mut m = ThirdPerson::default().with_lag(0.3, 0.2);
        let mut ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        m.update(&ctx, 0.016);
        ctx.target_pos = Vec3::new(10.0, 0.0, 0.0);
        ctx.aim_yaw = 1.0;
        let primero = m.update(&ctx, 1.0 / 60.0);
        assert!(primero.eye.x < 5.0, "con lag no salta al destino");
        for _ in 0..600 { m.update(&ctx, 1.0 / 60.0); }
        let mut rigido = ThirdPerson::default();
        let esperado = rigido.update(&ctx, 1.0 / 60.0);
        let p = m.update(&ctx, 1.0 / 60.0);
        assert!((p.eye - esperado.eye).length() < 1e-2, "{:?} vs {:?}", p.eye, esperado.eye);
    }
    #[test]
    fn limites_de_pitch() {
        let mut m = ThirdPerson::default();
        let mut ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        ctx.aim_pitch = 3.0;
        m.update(&ctx, 0.016);
        assert!((m.yaw_pitch().1 - m.pitch_max).abs() < 1e-5);
        ctx.aim_pitch = -3.0;
        m.update(&ctx, 0.016);
        assert!((m.yaw_pitch().1 - m.pitch_min).abs() < 1e-5);
    }
    #[test]
    fn auto_recentrado_solo_tras_andar_sin_tocar() {
        let mut m = ThirdPerson::default().with_auto_recenter(0.5, 2.0);
        let mut ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        ctx.target_velocity = Vec3::new(-3.0, 0.0, 0.0); // marcha hacia -X => heading = atan2(3, 0) = +PI/2
        for _ in 0..20 { m.update(&ctx, 1.0 / 60.0); }
        assert_eq!(m.yaw_bias(), 0.0, "aún dentro de la espera");
        for _ in 0..240 { m.update(&ctx, 1.0 / 60.0); }
        assert!((m.yaw_bias() - std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{}", m.yaw_bias());
        // tocar el apuntado reinicia la espera
        let mut m2 = ThirdPerson::default().with_auto_recenter(0.5, 2.0);
        for i in 0..240 { ctx.aim_yaw = i as f32 * 0.001; m2.update(&ctx, 1.0 / 60.0); }
        assert_eq!(m2.yaw_bias(), 0.0);
    }
    #[test]
    fn guardado_ida_y_vuelta() {
        let mut m = ThirdPerson::default().with_shoulder(0.7).with_auto_recenter(1.0, 2.0);
        m.distance = 6.5;
        let t = m.save_text();
        let mut n = ThirdPerson::default();
        n.load_text(&t).unwrap();
        assert_eq!(n.save_text(), t);
        assert!(n.load_text("distance x").is_err());
    }
}
