//! Primera persona: ojos a una altura configurable sobre los pies, pitch/yaw libres, balanceo al andar
//! opcional y `hide_target = true` para que el juego oculte el modelo propio.
use crate::kv::{Reader, Writer};
use crate::math::*;
use crate::{CameraCtx, CameraMode, CameraPose};
use glam::Vec3;

#[derive(Clone, Debug)]
pub struct FirstPerson {
    /// Altura de los ojos sobre los pies (m). Si es `None`, `ctx.target_height * eye_ratio`.
    pub eye_height: Option<f32>,
    /// Fracción de la altura de la cápsula usada cuando `eye_height` es `None`.
    pub eye_ratio: f32,
    /// Desplazamiento hacia delante del ojo respecto al eje de la cápsula (m).
    pub forward_offset: f32,
    pub pitch_min: f32,
    pub pitch_max: f32,
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
    /// Balanceo al andar: amplitud vertical (m), lateral (m) y pasos por metro recorrido; 0 = sin balanceo.
    pub bob_amplitude: f32,
    pub bob_sway: f32,
    pub bob_steps_per_meter: f32,
    phase: f32,
    bob_weight: f32,
}
impl Default for FirstPerson {
    fn default() -> Self {
        FirstPerson {
            eye_height: Some(1.6), eye_ratio: 0.9, forward_offset: 0.0, pitch_min: -85f32.to_radians(), pitch_max: 85f32.to_radians(),
            fov_y: 75f32.to_radians(), near: 0.05, far: 300.0, bob_amplitude: 0.0, bob_sway: 0.0, bob_steps_per_meter: 0.6, phase: 0.0, bob_weight: 0.0,
        }
    }
}
impl FirstPerson {
    pub fn new() -> FirstPerson { FirstPerson::default() }
    /// Activa el balanceo al andar.
    pub fn with_bob(mut self, vertical: f32, sway: f32) -> Self { self.bob_amplitude = vertical; self.bob_sway = sway; self }
    /// Fase actual del balanceo (rad).
    pub fn bob_phase(&self) -> f32 { self.phase }
}
impl CameraMode for FirstPerson {
    fn update(&mut self, ctx: &CameraCtx, dt: f32) -> CameraPose {
        let h = self.eye_height.unwrap_or(ctx.target_height * self.eye_ratio);
        let pitch = ctx.aim_pitch.clamp(self.pitch_min, self.pitch_max);
        let look = dir_from_yaw_pitch(ctx.aim_yaw, pitch);
        let right = Vec3::new(-look.z, 0.0, look.x).normalize_or_zero();
        let flat = Vec3::new(look.x, 0.0, look.z).normalize_or_zero();
        let mut eye = ctx.target_pos + Vec3::Y * h + flat * self.forward_offset;
        // balanceo: la fase avanza con la distancia recorrida; el peso se funde al empezar/parar
        let spd = ctx.speed();
        self.phase = (self.phase + spd * dt * self.bob_steps_per_meter * std::f32::consts::TAU) % (std::f32::consts::TAU * 1000.0);
        self.bob_weight = damp_f(self.bob_weight, if spd > 0.1 { 1.0 } else { 0.0 }, dt, 0.12);
        if self.bob_amplitude != 0.0 || self.bob_sway != 0.0 {
            let w = self.bob_weight;
            eye += Vec3::Y * ((self.phase * 2.0).sin().abs() * 2.0 - 1.0) * self.bob_amplitude * w + right * self.phase.sin() * self.bob_sway * w;
        }
        CameraPose { eye, target: eye + look, up: Vec3::Y, fov_y: self.fov_y, ortho_height: None, near: self.near, far: self.far, hide_target: true }
    }
    fn kind(&self) -> &'static str { "first_person" }
    fn save_text(&self) -> String {
        let mut w = Writer::new();
        if let Some(h) = self.eye_height { w.f("eye_height", h); }
        w.f("eye_ratio", self.eye_ratio).f("forward_offset", self.forward_offset).f("pitch_min", self.pitch_min).f("pitch_max", self.pitch_max)
            .f("fov_y", self.fov_y).f("near", self.near).f("far", self.far).f("bob_amplitude", self.bob_amplitude).f("bob_sway", self.bob_sway)
            .f("bob_steps_per_meter", self.bob_steps_per_meter).f("phase", self.phase);
        w.finish()
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        let r = Reader::new(text);
        self.eye_height = r.f("eye_height")?;
        r.set_f("eye_ratio", &mut self.eye_ratio)?; r.set_f("forward_offset", &mut self.forward_offset)?; r.set_f("pitch_min", &mut self.pitch_min)?;
        r.set_f("pitch_max", &mut self.pitch_max)?; r.set_f("fov_y", &mut self.fov_y)?; r.set_f("near", &mut self.near)?; r.set_f("far", &mut self.far)?;
        r.set_f("bob_amplitude", &mut self.bob_amplitude)?; r.set_f("bob_sway", &mut self.bob_sway)?;
        r.set_f("bob_steps_per_meter", &mut self.bob_steps_per_meter)?; r.set_f("phase", &mut self.phase)?;
        Ok(())
    }
    crate::mode_boilerplate!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoCollider;
    #[test]
    fn ojos_a_la_altura_y_oculta_el_modelo() {
        let mut m = FirstPerson::default();
        let ctx = CameraCtx::at(Vec3::new(1.0, 2.0, 3.0), &NoCollider);
        let p = m.update(&ctx, 0.016);
        assert!((p.eye - Vec3::new(1.0, 3.6, 3.0)).length() < 1e-5);
        assert!(p.hide_target);
        assert!((p.forward() - (-Vec3::Z)).length() < 1e-5);
    }
    #[test]
    fn altura_por_proporcion_de_la_capsula() {
        let mut m = FirstPerson { eye_height: None, eye_ratio: 0.5, ..Default::default() };
        let mut ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        ctx.target_height = 2.0;
        assert!((m.update(&ctx, 0.016).eye.y - 1.0).abs() < 1e-5);
    }
    #[test]
    fn yaw_y_pitch_libres_con_limite() {
        let mut m = FirstPerson::default();
        let mut ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        ctx.aim_yaw = std::f32::consts::FRAC_PI_2; // mira a -X
        ctx.aim_pitch = 2.0;
        let p = m.update(&ctx, 0.016);
        assert!(p.forward().x < -0.05 && p.forward().y > 0.9 && p.forward().y < 0.9999);
    }
    #[test]
    fn balanceo_solo_al_andar_y_se_apaga() {
        let mut m = FirstPerson::default().with_bob(0.05, 0.03);
        let mut ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        let quieto = m.update(&ctx, 1.0 / 60.0).eye;
        assert!((quieto - Vec3::new(0.0, 1.6, 0.0)).length() < 1e-6);
        ctx.target_velocity = Vec3::new(0.0, 0.0, -4.0);
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for _ in 0..240 { let y = m.update(&ctx, 1.0 / 60.0).eye.y; lo = lo.min(y); hi = hi.max(y); }
        assert!(hi - lo > 0.03 && hi - lo <= 0.101, "{}", hi - lo);
        ctx.target_velocity = Vec3::ZERO;
        for _ in 0..240 { m.update(&ctx, 1.0 / 60.0); }
        assert!((m.update(&ctx, 1.0 / 60.0).eye - Vec3::new(0.0, 1.6, 0.0)).length() < 1e-3);
    }
    #[test]
    fn guardado_ida_y_vuelta() {
        let m = FirstPerson { eye_height: None, ..FirstPerson::default().with_bob(0.1, 0.2) };
        let t = m.save_text();
        let mut n = FirstPerson::default();
        n.load_text(&t).unwrap();
        assert_eq!(n.save_text(), t);
        assert!(n.eye_height.is_none());
    }
}
