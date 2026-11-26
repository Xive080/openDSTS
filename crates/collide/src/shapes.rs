//! Primitivas y tests de rayo.
use world::math::Vec3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}
impl Aabb {
    pub const EMPTY: Aabb = Aabb { min: Vec3::new(f32::MAX, f32::MAX, f32::MAX), max: Vec3::new(f32::MIN, f32::MIN, f32::MIN) };
    pub fn new(min: Vec3, max: Vec3) -> Aabb {
        Aabb { min, max }
    }
    pub fn from_center_half(c: Vec3, h: Vec3) -> Aabb {
        Aabb { min: c - h, max: c + h }
    }
    pub fn union(self, o: Aabb) -> Aabb {
        Aabb { min: self.min.min(o.min), max: self.max.max(o.max) }
    }
    pub fn grow(self, p: Vec3) -> Aabb {
        Aabb { min: self.min.min(p), max: self.max.max(p) }
    }
    pub fn inflate(self, r: f32) -> Aabb {
        Aabb { min: self.min - Vec3::ONE * r, max: self.max + Vec3::ONE * r }
    }
    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    pub fn overlaps(self, o: Aabb) -> bool {
        self.min.x <= o.max.x && self.max.x >= o.min.x && self.min.y <= o.max.y && self.max.y >= o.min.y && self.min.z <= o.max.z && self.max.z >= o.min.z
    }
    pub fn contains(self, p: Vec3) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y && p.z >= self.min.z && p.z <= self.max.z
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    pub center: Vec3,
    pub radius: f32,
}
/// Cápsula: segmento a-b con radio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Capsule {
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
}
impl Capsule {
    pub fn aabb(&self) -> Aabb {
        Aabb { min: self.a.min(self.b), max: self.a.max(self.b) }.inflate(self.radius)
    }
    /// Esferas que cubren la cápsula (separación <= radio).
    pub fn spheres(&self) -> Vec<Vec3> {
        let len = (self.b - self.a).len();
        let n = ((len / self.radius).ceil() as usize).max(1);
        (0..=n).map(|i| self.a.lerp(self.b, i as f32 / n as f32)).collect()
    }
}

/// Rayo; `dir` debería estar normalizado para que `t` sea distancia.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}
impl Ray {
    pub fn at(&self, t: f32) -> Vec3 {
        self.origin + self.dir * t
    }
    /// Möller–Trumbore (doble cara). Devuelve `t >= 0`.
    pub fn triangle(&self, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
        let (e1, e2) = (b - a, c - a);
        let p = self.dir.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / det;
        let s = self.origin - a;
        let u = s.dot(p) * inv;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(e1);
        let v = self.dir.dot(q) * inv;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let t = e2.dot(q) * inv;
        (t >= 0.0).then_some(t)
    }
    /// Método de las losas. Devuelve la `t` de entrada (0 si el origen está dentro).
    pub fn aabb(&self, b: &Aabb) -> Option<f32> {
        let (mut t0, mut t1) = (0.0f32, f32::INFINITY);
        for i in 0..3 {
            let (o, d, lo, hi) = (self.origin.axis(i), self.dir.axis(i), b.min.axis(i), b.max.axis(i));
            if d.abs() < 1e-12 {
                if o < lo || o > hi {
                    return None;
                }
            } else {
                let (mut a, mut c) = ((lo - o) / d, (hi - o) / d);
                if a > c {
                    std::mem::swap(&mut a, &mut c);
                }
                t0 = t0.max(a);
                t1 = t1.min(c);
                if t0 > t1 {
                    return None;
                }
            }
        }
        Some(t0)
    }
    pub fn sphere(&self, s: &Sphere) -> Option<f32> {
        let m = self.origin - s.center;
        let b = m.dot(self.dir);
        let c = m.len_sq() - s.radius * s.radius;
        if c > 0.0 && b > 0.0 {
            return None;
        }
        let disc = b * b - self.dir.len_sq() * c;
        if disc < 0.0 {
            return None;
        }
        let t = (-b - disc.sqrt()) / self.dir.len_sq();
        Some(t.max(0.0))
    }
}

/// Punto más cercano de un triángulo a `p` (Ericson, Real-Time Collision Detection).
pub fn closest_point_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rayo_triangulo() {
        let (a, b, c) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 2.0));
        let r = Ray { origin: Vec3::new(0.5, 3.0, 0.5), dir: Vec3::new(0.0, -1.0, 0.0) };
        assert!((r.triangle(a, b, c).unwrap() - 3.0).abs() < 1e-5);
        let fuera = Ray { origin: Vec3::new(1.5, 3.0, 1.5), dir: Vec3::new(0.0, -1.0, 0.0) };
        assert!(fuera.triangle(a, b, c).is_none());
        let atras = Ray { origin: Vec3::new(0.5, 3.0, 0.5), dir: Vec3::Y };
        assert!(atras.triangle(a, b, c).is_none());
    }
    #[test]
    fn rayo_caja_y_esfera() {
        let bx = Aabb::new(Vec3::new(-1.0, -1.0, -1.0), Vec3::ONE);
        let r = Ray { origin: Vec3::new(-5.0, 0.0, 0.0), dir: Vec3::new(1.0, 0.0, 0.0) };
        assert!((r.aabb(&bx).unwrap() - 4.0).abs() < 1e-5);
        assert!(Ray { origin: Vec3::new(-5.0, 2.0, 0.0), dir: Vec3::new(1.0, 0.0, 0.0) }.aabb(&bx).is_none());
        let s = Sphere { center: Vec3::ZERO, radius: 1.0 };
        assert!((r.sphere(&s).unwrap() - 4.0).abs() < 1e-5);
    }
}
