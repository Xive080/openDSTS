//! Órbita libre: para depurar y para cinematicas manuales. Se controla por métodos (`orbit`, `zoom`, `pan`)
//! o, si `use_aim`, con el apuntado del contexto; opcionalmente sigue al objetivo.
use crate::kv::{Reader, Writer};
use crate::math::*;
use crate::{CameraCtx, CameraMode, CameraPose};
use glam::Vec3;

#[derive(Clone, Debug)]
pub struct Orbit {
    pub center: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub min_distance: f32,
    pub max_distance: f32,
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
    /// El centro sigue al objetivo (más `follow_height`).
    pub follow: bool,
    pub follow_height: f32,
    pub follow_lag: f32,
    /// Toma yaw/pitch de `ctx.aim_*`.
    pub use_aim: bool,
}
impl Default for Orbit {
    fn default() -> Self {
        Orbit { center: Vec3::ZERO, yaw: 0.0, pitch: -20f32.to_radians(), distance: 8.0, min_distance: 0.3, max_distance: 500.0, fov_y: 50f32.to_radians(), near: 0.05, far: 2000.0, follow: false, follow_height: 1.0, follow_lag: 0.0, use_aim: false }
    }
}
impl Orbit {
    pub fn new(center: Vec3, distance: f32) -> Orbit { Orbit { center, distance, ..Default::default() } }
    /// Gira alrededor del centro; el pitch se limita a +-89 grados.
    pub fn orbit(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw += dyaw;
        self.pitch = (self.pitch + dpitch).clamp(-89f32.to_radians(), 89f32.to_radians());
    }
    /// Multiplica la distancia por `factor` (<1 acerca), dentro de los límites.
    pub fn zoom(&mut self, factor: f32) { self.distance = (self.distance * factor).clamp(self.min_distance, self.max_distance); }
    /// Desplaza el centro en el plano de la pantalla (m).
    pub fn pan(&mut self, right: f32, up: f32) {
        let d = dir_from_yaw_pitch(self.yaw, self.pitch);
        let r = d.cross(Vec3::Y).normalize_or_zero();
        let u = r.cross(d);
        self.center += r * right + u * up;
    }
}
impl CameraMode for Orbit {
    fn snap(&mut self, ctx: &CameraCtx) { if self.follow { self.center = ctx.target_pos + Vec3::Y * self.follow_height; } }
    fn update(&mut self, ctx: &CameraCtx, dt: f32) -> CameraPose {
        if self.use_aim {
            self.yaw = ctx.aim_yaw;
            self.pitch = ctx.aim_pitch.clamp(-89f32.to_radians(), 89f32.to_radians());
        }
        if self.follow { self.center = damp_v(self.center, ctx.target_pos + Vec3::Y * self.follow_height, dt, self.follow_lag); }
        let d = dir_from_yaw_pitch(self.yaw, self.pitch);
        CameraPose { eye: self.center - d * self.distance, target: self.center, up: Vec3::Y, fov_y: self.fov_y, ortho_height: None, near: self.near, far: self.far, hide_target: false }
    }
    fn kind(&self) -> &'static str { "orbit" }
    fn save_text(&self) -> String {
        let mut w = Writer::new();
        w.v3("center", self.center).f("yaw", self.yaw).f("pitch", self.pitch).f("distance", self.distance).f("min_distance", self.min_distance)
            .f("max_distance", self.max_distance).f("fov_y", self.fov_y).f("near", self.near).f("far", self.far).b("follow", self.follow)
            .f("follow_height", self.follow_height).f("follow_lag", self.follow_lag).b("use_aim", self.use_aim);
        w.finish()
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        let r = Reader::new(text);
        r.set_v3("center", &mut self.center)?; r.set_f("yaw", &mut self.yaw)?; r.set_f("pitch", &mut self.pitch)?; r.set_f("distance", &mut self.distance)?;
        r.set_f("min_distance", &mut self.min_distance)?; r.set_f("max_distance", &mut self.max_distance)?; r.set_f("fov_y", &mut self.fov_y)?;
        r.set_f("near", &mut self.near)?; r.set_f("far", &mut self.far)?; r.set_b("follow", &mut self.follow)?; r.set_f("follow_height", &mut self.follow_height)?;
        r.set_f("follow_lag", &mut self.follow_lag)?; r.set_b("use_aim", &mut self.use_aim)?;
        Ok(())
    }
    crate::mode_boilerplate!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoCollider;
    #[test]
    fn orbita_a_distancia_constante_y_pitch_limitado() {
        let mut o = Orbit::new(Vec3::new(1.0, 2.0, 3.0), 10.0);
        let ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        for i in 0..50 {
            o.orbit(0.3, 0.2 * (i % 3) as f32 - 0.1);
            let p = o.update(&ctx, 0.016);
            assert!((p.eye.distance(Vec3::new(1.0, 2.0, 3.0)) - 10.0).abs() < 1e-3);
        }
        o.orbit(0.0, 10.0);
        assert!(o.pitch <= 89f32.to_radians() + 1e-6);
    }
    #[test]
    fn zoom_limitado_pan_y_seguimiento() {
        let mut o = Orbit::default();
        o.zoom(1e-6);
        assert_eq!(o.distance, o.min_distance);
        o.zoom(1e9);
        assert_eq!(o.distance, o.max_distance);
        let c0 = o.center;
        o.pan(1.0, 0.0);
        assert!((o.center - c0).length() > 0.99);
        let mut f = Orbit { follow: true, follow_height: 1.0, ..Default::default() };
        let ctx = CameraCtx::at(Vec3::new(5.0, 0.0, 5.0), &NoCollider);
        assert!((f.update(&ctx, 0.016).target - Vec3::new(5.0, 1.0, 5.0)).length() < 1e-5);
    }
    #[test]
    fn guardado_ida_y_vuelta() {
        let mut o = Orbit::new(Vec3::new(1.0, 2.0, 3.0), 4.0);
        o.orbit(0.5, 0.1);
        let mut n = Orbit::default();
        n.load_text(&o.save_text()).unwrap();
        assert_eq!(n.save_text(), o.save_text());
    }
}
