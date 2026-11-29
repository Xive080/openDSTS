//! Pose final de la cámara y su paso a `render::Camera`.
use glam::{Mat3, Quat, Vec3};

/// Resultado de un modo (o de la mezcla de varios + efectos).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraPose {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    /// FOV vertical (rad); se ignora si `ortho_height` es `Some`.
    pub fov_y: f32,
    /// `Some(alto)` = proyección ortográfica con ese alto visible (m).
    pub ortho_height: Option<f32>,
    pub near: f32,
    pub far: f32,
    /// El juego debe ocultar el modelo del objetivo (primera persona).
    pub hide_target: bool,
}
impl Default for CameraPose {
    fn default() -> Self {
        CameraPose { eye: Vec3::new(0.0, 0.0, 5.0), target: Vec3::ZERO, up: Vec3::Y, fov_y: 55f32.to_radians(), ortho_height: None, near: 0.1, far: 300.0, hide_target: false }
    }
}
impl CameraPose {
    /// Dirección de mirada unitaria (`-Z` si ojo y objetivo coinciden).
    pub fn forward(&self) -> Vec3 {
        let f = (self.target - self.eye).normalize_or_zero();
        if f == Vec3::ZERO { -Vec3::Z } else { f }
    }
    /// Distancia ojo-objetivo.
    pub fn distance(&self) -> f32 { self.eye.distance(self.target) }
    /// Orientación de la cámara (mira a -Z local, Y local arriba).
    pub fn rotation(&self) -> Quat {
        let f = self.forward();
        let mut up = self.up.normalize_or_zero();
        if up == Vec3::ZERO || up.cross(f).length_squared() < 1e-8 { up = if f.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y }; }
        let r = f.cross(up).normalize();
        let u = r.cross(f);
        Quat::from_mat3(&Mat3::from_cols(r, u, -f))
    }
    /// Construye la pose desde una orientación y una distancia al objetivo.
    pub fn with_rotation(mut self, q: Quat, dist: f32) -> CameraPose {
        self.target = self.eye + q * -Vec3::Z * dist;
        self.up = q * Vec3::Y;
        self
    }
    /// Alabeo (rad) respecto a Y arriba alrededor del eje de mirada.
    pub fn roll(&self) -> f32 {
        let f = self.forward();
        if f.y.abs() > 0.999 { return 0.0; }
        let r0 = f.cross(Vec3::Y).normalize();
        let u0 = r0.cross(f);
        let up = self.up.normalize_or_zero();
        // `Quat::from_axis_angle(f, a) * Y = u0 cos a + r0 sin a`
        up.dot(r0).atan2(up.dot(u0))
    }
    /// Cámara de `render` equivalente.
    pub fn to_render(&self) -> render::Camera {
        let (projection, fov_y) = match self.ortho_height {
            Some(h) => (render::Projection::Orthographic { height: h }, self.fov_y),
            None => (render::Projection::Perspective, self.fov_y),
        };
        render::Camera { eye: self.eye, target: self.target, near: self.near, far: self.far, fov_y, projection, roll: self.roll() }
    }
    /// `true` si los campos relevantes son finitos (útil para tests y asserts).
    pub fn is_finite(&self) -> bool {
        self.eye.is_finite() && self.target.is_finite() && self.up.is_finite() && self.fov_y.is_finite() && self.ortho_height.map_or(true, f32::is_finite)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotacion_ida_y_vuelta() {
        let p = CameraPose { eye: Vec3::new(1.0, 2.0, 3.0), target: Vec3::new(-2.0, 1.0, -4.0), ..Default::default() };
        let q = p.rotation();
        let r = CameraPose { eye: p.eye, ..Default::default() }.with_rotation(q, p.distance());
        assert!((r.target - p.target).length() < 1e-4);
        assert!((r.up - Vec3::Y).length() < 0.5);
    }
    #[test]
    fn roll_coherente_con_render() {
        let mut p = CameraPose { eye: Vec3::new(0.0, 0.0, 5.0), target: Vec3::ZERO, ..Default::default() };
        assert!(p.roll().abs() < 1e-5);
        let q = Quat::from_axis_angle(p.forward(), 0.4);
        p.up = q * Vec3::Y;
        assert!((p.roll() - 0.4).abs() < 1e-4, "{}", p.roll());
        // la vista de render con ese roll es la misma que la de la pose
        let c = p.to_render();
        let a = c.view();
        let b = glam::Mat4::look_at_rh(p.eye, p.target, p.up);
        assert!(a.abs_diff_eq(b, 1e-4));
    }
}
