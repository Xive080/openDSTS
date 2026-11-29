//! Generador pseudoaleatorio SplitMix64: pequeño, rápido y reproducible entre plataformas.
use glam::Vec3;

#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let mut r = Rng(seed ^ 0x9E37_79B9_7F4A_7C15);
        r.next_u64();
        r
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Número en `[0, 1)`.
    pub fn f(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u32 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
    /// Dirección uniforme sobre la esfera unidad.
    pub fn unit(&mut self) -> Vec3 {
        let z = self.range(-1.0, 1.0);
        let t = self.range(0.0, std::f32::consts::TAU);
        let r = (1.0 - z * z).max(0.0).sqrt();
        Vec3::new(r * t.cos(), z, r * t.sin())
    }
    /// Punto uniforme dentro de la esfera unidad.
    pub fn in_sphere(&mut self) -> Vec3 {
        self.unit() * self.f().cbrt()
    }
    /// Punto uniforme en el disco unidad (plano XY: devuelve (x, y)).
    pub fn in_disc(&mut self) -> (f32, f32) {
        let r = self.f().sqrt();
        let t = self.range(0.0, std::f32::consts::TAU);
        (r * t.cos(), r * t.sin())
    }
    pub fn below(&mut self, n: u32) -> u32 {
        if n == 0 { 0 } else { (self.next_u64() % n as u64) as u32 }
    }
}

/// Base ortonormal `(u, v)` perpendicular a `axis` (unitario).
pub fn basis(axis: Vec3) -> (Vec3, Vec3) {
    let a = if axis.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let u = axis.cross(a).normalize_or_zero();
    (u, axis.cross(u))
}

/// Dirección uniforme dentro del cono de semiángulo `angle` (rad) alrededor de `axis`.
pub fn in_cone(rng: &mut Rng, axis: Vec3, angle: f32) -> Vec3 {
    if angle <= 0.0 {
        return axis;
    }
    let cos_t = rng.range(angle.min(std::f32::consts::PI).cos(), 1.0);
    let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
    let p = rng.range(0.0, std::f32::consts::TAU);
    let (u, v) = basis(axis);
    (axis * cos_t + (u * p.cos() + v * p.sin()) * sin_t).normalize_or_zero()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn determinista() {
        let (mut a, mut b) = (Rng::new(7), Rng::new(7));
        for _ in 0..100 { assert_eq!(a.next_u64(), b.next_u64()); }
        assert_ne!(Rng::new(1).next_u64(), Rng::new(2).next_u64());
    }
    #[test]
    fn rangos() {
        let mut r = Rng::new(3);
        for _ in 0..1000 {
            let x = r.f();
            assert!((0.0..1.0).contains(&x));
            assert!(r.in_sphere().length() <= 1.0001);
            assert!((r.unit().length() - 1.0).abs() < 1e-4);
            let (x, y) = r.in_disc();
            assert!(x * x + y * y <= 1.0001);
            assert!(r.below(5) < 5);
        }
        assert_eq!(r.below(0), 0);
    }
    #[test]
    fn cono() {
        let mut r = Rng::new(9);
        let axis = Vec3::new(0.0, 1.0, 0.0);
        for _ in 0..500 {
            let d = in_cone(&mut r, axis, 0.5);
            assert!((d.length() - 1.0).abs() < 1e-4);
            assert!(d.dot(axis) >= 0.5f32.cos() - 1e-4);
        }
        assert_eq!(in_cone(&mut r, axis, 0.0), axis);
    }
    #[test]
    fn base_ortonormal() {
        for a in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::new(1.0, 1.0, 1.0).normalize()] {
            let (u, v) = basis(a);
            assert!(u.dot(a).abs() < 1e-5 && v.dot(a).abs() < 1e-5 && u.dot(v).abs() < 1e-5);
        }
    }
}
