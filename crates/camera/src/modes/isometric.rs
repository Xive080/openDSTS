//! Cámara isométrica/táctica: ángulo fijo (yaw/elevación), ortográfica o en perspectiva, rotación por pasos
//! (p. ej. 45 grados) opcional y zoom.
use crate::kv::{Reader, Writer};
use crate::math::*;
use crate::{CameraCtx, CameraMode, CameraPose};
use glam::Vec3;
use std::f32::consts::FRAC_PI_4;

#[derive(Clone, Debug)]
pub struct Isometric {
    /// Elevación sobre el horizonte (rad, 0..~1.5): cuánto mira hacia abajo.
    pub elevation: f32,
    /// Distancia al foco (m).
    pub distance: f32,
    /// Alto visible base (m) en ortográfica; `None` = perspectiva con `fov_y`.
    pub ortho_height: Option<f32>,
    pub fov_y: f32,
    /// Paso de rotación (rad); `None` = rotación libre con `rotate_by`.
    pub step: Option<f32>,
    pub rotation_tau: f32,
    pub follow_lag: f32,
    /// Altura sobre los pies del foco.
    pub focus_height: f32,
    pub zoom_min: f32,
    pub zoom_max: f32,
    pub zoom_tau: f32,
    pub near: f32,
    pub far: f32,
    yaw_goal: f32,
    cur_yaw: f32,
    zoom_goal: f32,
    cur_zoom: f32,
    focus: Vec3,
    started: bool,
}
impl Default for Isometric {
    fn default() -> Self {
        Isometric {
            elevation: 35.264f32.to_radians(), distance: 40.0, ortho_height: Some(12.0), fov_y: 40f32.to_radians(), step: Some(FRAC_PI_4),
            rotation_tau: 0.12, follow_lag: 0.15, focus_height: 0.5, zoom_min: 0.4, zoom_max: 4.0, zoom_tau: 0.1, near: 0.1, far: 200.0,
            yaw_goal: FRAC_PI_4, cur_yaw: FRAC_PI_4, zoom_goal: 1.0, cur_zoom: 1.0, focus: Vec3::ZERO, started: false,
        }
    }
}
impl Isometric {
    pub fn new() -> Isometric { Isometric::default() }
    /// Yaw inicial de la vista (rad), sin animación.
    pub fn with_yaw(mut self, yaw: f32) -> Self { self.yaw_goal = yaw; self.cur_yaw = yaw; self }
    /// Gira `n` pasos (`+` a la izquierda). Con `step = None` gira 45 grados por paso.
    pub fn rotate_step(&mut self, n: i32) {
        let st = self.step.unwrap_or(FRAC_PI_4);
        let base = (self.yaw_goal / st).round() * st;
        self.yaw_goal = base + st * n as f32;
    }
    /// Rotación libre; sin efecto si hay `step` (modo por pasos).
    pub fn rotate_by(&mut self, rad: f32) { if self.step.is_none() { self.yaw_goal += rad; } }
    /// Fija el zoom (1 = base; >1 acerca), limitado a `[zoom_min, zoom_max]`.
    pub fn set_zoom(&mut self, z: f32) { self.zoom_goal = z.clamp(self.zoom_min, self.zoom_max); }
    pub fn zoom_by(&mut self, factor: f32) { self.set_zoom(self.zoom_goal * factor); }
    pub fn zoom(&self) -> f32 { self.cur_zoom }
    pub fn zoom_goal(&self) -> f32 { self.zoom_goal }
    /// Yaw de destino (rad) y yaw actual.
    pub fn yaw_goal(&self) -> f32 { self.yaw_goal }
    pub fn current_yaw(&self) -> f32 { self.cur_yaw }
}
impl CameraMode for Isometric {
    fn snap(&mut self, ctx: &CameraCtx) {
        self.focus = ctx.target_pos + Vec3::Y * self.focus_height;
        self.cur_yaw = self.yaw_goal;
        self.cur_zoom = self.zoom_goal;
        self.started = true;
    }
    fn update(&mut self, ctx: &CameraCtx, dt: f32) -> CameraPose {
        if !self.started { self.snap(ctx); }
        self.cur_yaw = self.cur_yaw + (self.yaw_goal - self.cur_yaw) * damp(dt, self.rotation_tau);
        self.cur_zoom = damp_f(self.cur_zoom, self.zoom_goal, dt, self.zoom_tau);
        self.focus = damp_v(self.focus, ctx.target_pos + Vec3::Y * self.focus_height, dt, self.follow_lag);
        let dir = dir_from_yaw_pitch(self.cur_yaw, -self.elevation.clamp(0.05, 1.5));
        let z = self.cur_zoom.max(1e-3);
        let (dist, ortho) = match self.ortho_height {
            Some(h) => (self.distance, Some(h / z)),
            None => (self.distance / z, None),
        };
        CameraPose { eye: self.focus - dir * dist, target: self.focus, up: Vec3::Y, fov_y: self.fov_y, ortho_height: ortho, near: self.near, far: self.far.max(dist * 2.5), hide_target: false }
    }
    fn kind(&self) -> &'static str { "isometric" }
    fn save_text(&self) -> String {
        let mut w = Writer::new();
        w.f("elevation", self.elevation).f("distance", self.distance);
        if let Some(h) = self.ortho_height { w.f("ortho_height", h); }
        w.f("fov_y", self.fov_y);
        if let Some(s) = self.step { w.f("step", s); }
        w.f("rotation_tau", self.rotation_tau).f("follow_lag", self.follow_lag).f("focus_height", self.focus_height).f("zoom_min", self.zoom_min)
            .f("zoom_max", self.zoom_max).f("zoom_tau", self.zoom_tau).f("near", self.near).f("far", self.far).f("yaw_goal", self.yaw_goal).f("zoom_goal", self.zoom_goal);
        w.finish()
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        let r = Reader::new(text);
        r.set_f("elevation", &mut self.elevation)?; r.set_f("distance", &mut self.distance)?;
        self.ortho_height = r.f("ortho_height")?;
        r.set_f("fov_y", &mut self.fov_y)?;
        self.step = r.f("step")?;
        r.set_f("rotation_tau", &mut self.rotation_tau)?; r.set_f("follow_lag", &mut self.follow_lag)?; r.set_f("focus_height", &mut self.focus_height)?;
        r.set_f("zoom_min", &mut self.zoom_min)?; r.set_f("zoom_max", &mut self.zoom_max)?; r.set_f("zoom_tau", &mut self.zoom_tau)?;
        r.set_f("near", &mut self.near)?; r.set_f("far", &mut self.far)?;
        r.set_f("yaw_goal", &mut self.yaw_goal)?;
        r.set_f("zoom_goal", &mut self.zoom_goal)?;
        self.started = false;
        Ok(())
    }
    crate::mode_boilerplate!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoCollider;
    #[test]
    fn angulo_fijo_y_ortografica() {
        let mut m = Isometric { follow_lag: 0.0, ..Default::default() };
        let ctx = CameraCtx::at(Vec3::new(3.0, 0.0, -2.0), &NoCollider);
        let p = m.update(&ctx, 0.016);
        assert_eq!(p.ortho_height, Some(12.0));
        let f = p.forward();
        // mira hacia abajo con la elevación configurada y yaw de 45 grados
        assert!((f.y + m.elevation.sin()).abs() < 1e-4, "{f:?}");
        let (yaw, _) = yaw_pitch_from_dir(f);
        assert!((yaw - FRAC_PI_4).abs() < 1e-4);
        assert!((p.target - Vec3::new(3.0, 0.5, -2.0)).length() < 1e-4);
        assert!((p.distance() - 40.0).abs() < 1e-3);
    }
    #[test]
    fn rotacion_por_pasos_de_45_y_vuelta_completa() {
        let mut m = Isometric::default();
        let ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        m.update(&ctx, 0.016);
        let y0 = m.yaw_goal();
        m.rotate_step(1);
        assert!((m.yaw_goal() - y0 - FRAC_PI_4).abs() < 1e-5);
        for _ in 0..600 { m.update(&ctx, 1.0 / 60.0); }
        assert!((m.current_yaw() - m.yaw_goal()).abs() < 1e-3);
        for _ in 0..7 { m.rotate_step(1); }
        assert!((m.yaw_goal() - y0 - 2.0 * std::f32::consts::PI).abs() < 1e-4);
        m.rotate_by(1.0); // con step es no-op
        assert!((m.yaw_goal() - y0 - 2.0 * std::f32::consts::PI).abs() < 1e-4);
        let mut libre = Isometric { step: None, ..Default::default() };
        libre.update(&ctx, 0.016);
        let g = libre.yaw_goal();
        libre.rotate_by(0.3);
        assert!((libre.yaw_goal() - g - 0.3).abs() < 1e-6);
    }
    #[test]
    fn zoom_limitado_en_ortografica_y_perspectiva() {
        let ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        let mut m = Isometric::default();
        m.zoom_by(100.0);
        assert_eq!(m.zoom_goal(), 4.0);
        for _ in 0..600 { m.update(&ctx, 1.0 / 60.0); }
        assert!((m.update(&ctx, 0.016).ortho_height.unwrap() - 3.0).abs() < 1e-2);
        let mut p = Isometric { ortho_height: None, ..Default::default() };
        p.set_zoom(2.0);
        for _ in 0..600 { p.update(&ctx, 1.0 / 60.0); }
        let pose = p.update(&ctx, 0.016);
        assert!(pose.ortho_height.is_none() && (pose.distance() - 20.0).abs() < 0.05);
        p.set_zoom(0.0);
        assert_eq!(p.zoom_goal(), 0.4);
    }
    #[test]
    fn guardado_ida_y_vuelta() {
        let mut m = Isometric::default();
        m.rotate_step(2);
        m.zoom_by(1.5);
        let mut n = Isometric::default();
        n.load_text(&m.save_text()).unwrap();
        assert_eq!(n.save_text(), m.save_text());
    }
}
