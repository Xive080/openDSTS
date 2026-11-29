//! Cámaras de zona: [`FixedZone`] (posición, objetivo y FOV fijos, con "seguir al jugador con la mirada" y límites
//! de paneo) y [`RailCamera`] (la cámara se desliza por un carril/ruta limitada mirando al jugador).
use crate::kv::{Reader, Writer};
use crate::math::*;
use crate::{CameraCtx, CameraMode, CameraPose};
use glam::Vec3;

/// Seguimiento con la mirada de una cámara fija.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookFollow {
    /// 0 = ignora al jugador, 1 = lo mira del todo (dentro de los límites).
    pub weight: f32,
    /// Constante de tiempo del giro (s).
    pub lag: f32,
    /// Giro máximo respecto a la dirección base (rad), en yaw y pitch.
    pub max_yaw: f32,
    pub max_pitch: f32,
    /// Altura sobre los pies del punto que se mira (m).
    pub look_height: f32,
}
impl Default for LookFollow {
    fn default() -> Self { LookFollow { weight: 1.0, lag: 0.25, max_yaw: 35f32.to_radians(), max_pitch: 20f32.to_radians(), look_height: 1.0 } }
}

/// Cámara fija de zona.
#[derive(Clone, Debug)]
pub struct FixedZone {
    pub position: Vec3,
    pub target: Vec3,
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
    /// `Some` = la cámara gira (sin moverse) para seguir al jugador.
    pub follow: Option<LookFollow>,
    off_yaw: f32,
    off_pitch: f32,
}
impl Default for FixedZone {
    fn default() -> Self {
        FixedZone { position: Vec3::new(0.0, 3.0, 8.0), target: Vec3::new(0.0, 1.0, 0.0), fov_y: 50f32.to_radians(), near: 0.1, far: 300.0, follow: None, off_yaw: 0.0, off_pitch: 0.0 }
    }
}
impl FixedZone {
    pub fn new(position: Vec3, target: Vec3, fov_y: f32) -> FixedZone { FixedZone { position, target, fov_y, ..Default::default() } }
    /// Activa el seguimiento con la mirada.
    pub fn following(mut self, f: LookFollow) -> Self { self.follow = Some(f); self }
    /// Desvío actual (yaw, pitch) respecto a la dirección base.
    pub fn pan_offset(&self) -> (f32, f32) { (self.off_yaw, self.off_pitch) }
}
impl CameraMode for FixedZone {
    fn snap(&mut self, ctx: &CameraCtx) {
        let (y, p) = self.wanted(ctx);
        self.off_yaw = y;
        self.off_pitch = p;
    }
    fn update(&mut self, ctx: &CameraCtx, dt: f32) -> CameraPose {
        let (wy, wp) = self.wanted(ctx);
        let lag = self.follow.map_or(0.0, |f| f.lag);
        self.off_yaw = damp_f(self.off_yaw, wy, dt, lag);
        self.off_pitch = damp_f(self.off_pitch, wp, dt, lag);
        let base = self.target - self.position;
        let len = base.length().max(1e-3);
        let (by, bp) = yaw_pitch_from_dir(base);
        let dir = dir_from_yaw_pitch(by + self.off_yaw, (bp + self.off_pitch).clamp(-1.5, 1.5));
        CameraPose { eye: self.position, target: self.position + dir * len, up: Vec3::Y, fov_y: self.fov_y, ortho_height: None, near: self.near, far: self.far, hide_target: false }
    }
    fn kind(&self) -> &'static str { "fixed_zone" }
    fn save_text(&self) -> String {
        let mut w = Writer::new();
        w.v3("position", self.position).v3("target", self.target).f("fov_y", self.fov_y).f("near", self.near).f("far", self.far);
        if let Some(f) = self.follow { w.s("follow", &format!("{:?} {:?} {:?} {:?} {:?}", f.weight, f.lag, f.max_yaw, f.max_pitch, f.look_height)); }
        w.f("off_yaw", self.off_yaw).f("off_pitch", self.off_pitch);
        w.finish()
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        let r = Reader::new(text);
        r.set_v3("position", &mut self.position)?; r.set_v3("target", &mut self.target)?; r.set_f("fov_y", &mut self.fov_y)?;
        r.set_f("near", &mut self.near)?; r.set_f("far", &mut self.far)?;
        self.follow = match r.raw("follow") {
            Some(v) => {
                let n: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                if n.len() != 5 { return Err(format!("follow inválido: `{v}`")); }
                Some(LookFollow { weight: n[0], lag: n[1], max_yaw: n[2], max_pitch: n[3], look_height: n[4] })
            }
            None => None,
        };
        r.set_f("off_yaw", &mut self.off_yaw)?; r.set_f("off_pitch", &mut self.off_pitch)?;
        Ok(())
    }
    crate::mode_boilerplate!();
}
impl FixedZone {
    /// Desvío (yaw, pitch) deseado: hacia el jugador, ponderado y limitado.
    fn wanted(&self, ctx: &CameraCtx) -> (f32, f32) {
        let Some(f) = self.follow else { return (0.0, 0.0) };
        let (by, bp) = yaw_pitch_from_dir(self.target - self.position);
        let to = ctx.target_pos + Vec3::Y * f.look_height - self.position;
        if to.length_squared() < 1e-8 { return (0.0, 0.0); }
        let (ty, tp) = yaw_pitch_from_dir(to);
        let dy = (wrap_angle(ty - by) * f.weight).clamp(-f.max_yaw, f.max_yaw);
        let dp = ((tp - bp) * f.weight).clamp(-f.max_pitch, f.max_pitch);
        (dy, dp)
    }
}

/// Cámara sobre carril: el ojo recorre una poligonal (`points`) hasta el punto más cercano al jugador y mira al jugador.
#[derive(Clone, Debug)]
pub struct RailCamera {
    pub points: Vec<Vec3>,
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
    /// Altura sobre los pies del punto que se mira (m).
    pub look_height: f32,
    /// Constante de tiempo del deslizamiento (s).
    pub lag: f32,
    /// Velocidad máxima del ojo sobre el carril (m/s); 0 = sin límite.
    pub max_speed: f32,
    s: f32,
    started: bool,
}
impl Default for RailCamera {
    fn default() -> Self {
        RailCamera { points: vec![Vec3::new(-5.0, 3.0, 6.0), Vec3::new(5.0, 3.0, 6.0)], fov_y: 50f32.to_radians(), near: 0.1, far: 300.0, look_height: 1.0, lag: 0.3, max_speed: 0.0, s: 0.0, started: false }
    }
}
impl RailCamera {
    pub fn new(points: Vec<Vec3>, fov_y: f32) -> RailCamera { RailCamera { points, fov_y, ..Default::default() } }
    /// Parámetro actual sobre el carril (`índice_segmento + fracción`).
    pub fn rail_param(&self) -> f32 { self.s }
    fn goal(&self, ctx: &CameraCtx) -> f32 { closest_on_polyline(&self.points, ctx.target_pos).1 }
    fn seg_len(&self) -> f32 {
        let n = self.points.len();
        if n < 2 { 1.0 } else { (0..n - 1).map(|i| self.points[i].distance(self.points[i + 1])).sum::<f32>() / (n - 1) as f32 }
    }
}
impl CameraMode for RailCamera {
    fn snap(&mut self, ctx: &CameraCtx) {
        self.s = self.goal(ctx);
        self.started = true;
    }
    fn update(&mut self, ctx: &CameraCtx, dt: f32) -> CameraPose {
        if !self.started { self.snap(ctx); }
        let goal = self.goal(ctx);
        let mut next = damp_f(self.s, goal, dt, self.lag);
        if self.max_speed > 0.0 {
            let max_ds = self.max_speed * dt / self.seg_len().max(1e-3);
            next = self.s + (next - self.s).clamp(-max_ds, max_ds);
        }
        self.s = next;
        let eye = point_on_polyline(&self.points, self.s);
        CameraPose { eye, target: ctx.target_pos + Vec3::Y * self.look_height, up: Vec3::Y, fov_y: self.fov_y, ortho_height: None, near: self.near, far: self.far, hide_target: false }
    }
    fn kind(&self) -> &'static str { "rail" }
    fn save_text(&self) -> String {
        let mut w = Writer::new();
        w.f("fov_y", self.fov_y).f("near", self.near).f("far", self.far).f("look_height", self.look_height).f("lag", self.lag).f("max_speed", self.max_speed).f("s", self.s);
        for p in &self.points { w.v3("point", *p); }
        w.finish()
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        let r = Reader::new(text);
        r.set_f("fov_y", &mut self.fov_y)?; r.set_f("near", &mut self.near)?; r.set_f("far", &mut self.far)?; r.set_f("look_height", &mut self.look_height)?;
        r.set_f("lag", &mut self.lag)?; r.set_f("max_speed", &mut self.max_speed)?; r.set_f("s", &mut self.s)?;
        // `point` se repite: Reader solo guarda la última, así que se lee a mano
        let pts: Vec<Vec3> = text.lines().filter_map(|l| l.trim().strip_prefix("point ")).map(|v| {
            let n: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if n.len() == 3 { Ok(Vec3::new(n[0], n[1], n[2])) } else { Err(format!("point inválido: `{v}`")) }
        }).collect::<Result<_, _>>()?;
        if !pts.is_empty() { self.points = pts; }
        self.started = true;
        Ok(())
    }
    crate::mode_boilerplate!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoCollider;
    #[test]
    fn fija_no_se_mueve_ni_gira_sin_seguimiento() {
        let mut z = FixedZone::new(Vec3::new(0.0, 3.0, 10.0), Vec3::new(0.0, 1.0, 0.0), 0.8);
        let mut ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        let a = z.update(&ctx, 0.016);
        ctx.target_pos = Vec3::new(8.0, 0.0, 0.0);
        let b = z.update(&ctx, 0.016);
        assert_eq!(a.eye, Vec3::new(0.0, 3.0, 10.0));
        assert!((a.target - b.target).length() < 1e-5 && (a.target - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-4);
        assert_eq!(a.fov_y, 0.8);
    }
    #[test]
    fn seguimiento_con_mirada_respeta_los_limites_de_paneo() {
        let f = LookFollow { lag: 0.0, max_yaw: 0.3, ..Default::default() };
        let mut z = FixedZone::new(Vec3::new(0.0, 2.0, 10.0), Vec3::new(0.0, 1.0, 0.0), 0.8).following(f);
        let mut ctx = CameraCtx::at(Vec3::new(100.0, 0.0, 0.0), &NoCollider);
        z.update(&ctx, 0.016);
        assert!((z.pan_offset().0.abs() - 0.3).abs() < 1e-5, "limitado a max_yaw: {:?}", z.pan_offset());
        // dentro del rango mira exactamente al jugador
        ctx.target_pos = Vec3::new(1.0, 0.0, 0.0);
        let p = z.update(&ctx, 0.016);
        let esperado = (Vec3::new(1.0, 1.0, 0.0) - z.position).normalize();
        assert!((p.forward() - esperado).length() < 1e-4, "{:?} {:?}", p.forward(), esperado);
        assert_eq!(p.eye, z.position);
    }
    #[test]
    fn carril_proyecta_al_punto_mas_cercano_y_limita_velocidad() {
        let mut r = RailCamera::new(vec![Vec3::new(0.0, 3.0, 5.0), Vec3::new(10.0, 3.0, 5.0), Vec3::new(10.0, 3.0, -5.0)], 0.9);
        r.lag = 0.0;
        let mut ctx = CameraCtx::at(Vec3::new(4.0, 0.0, 0.0), &NoCollider);
        let p = r.update(&ctx, 0.016);
        assert!((p.eye - Vec3::new(4.0, 3.0, 5.0)).length() < 1e-4);
        assert!((p.target - Vec3::new(4.0, 1.0, 0.0)).length() < 1e-4);
        ctx.target_pos = Vec3::new(50.0, 0.0, -50.0); // fuera: queda en el extremo del carril
        let p = r.update(&ctx, 0.016);
        assert!((p.eye - Vec3::new(10.0, 3.0, -5.0)).length() < 1e-4);
        let mut l = RailCamera::new(vec![Vec3::ZERO, Vec3::new(100.0, 0.0, 0.0)], 0.9);
        l.lag = 0.0;
        l.max_speed = 5.0;
        l.update(&CameraCtx::at(Vec3::ZERO, &NoCollider), 0.016);
        let p = l.update(&CameraCtx::at(Vec3::new(100.0, 0.0, 0.0), &NoCollider), 1.0);
        assert!((p.eye.x - 5.0).abs() < 1e-3, "{}", p.eye.x);
    }
    #[test]
    fn guardado_ida_y_vuelta() {
        let z = FixedZone::new(Vec3::new(1.0, 2.0, 3.0), Vec3::ZERO, 0.7).following(LookFollow::default());
        let mut n = FixedZone::default();
        n.load_text(&z.save_text()).unwrap();
        assert_eq!(n.save_text(), z.save_text());
        let r = RailCamera::new(vec![Vec3::ZERO, Vec3::X, Vec3::new(1.0, 0.0, 4.0)], 0.7);
        let mut m = RailCamera::default();
        m.load_text(&r.save_text()).unwrap();
        assert_eq!(m.points, r.points);
        assert_eq!(m.save_text(), r.save_text());
    }
}
