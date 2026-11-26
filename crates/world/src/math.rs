//! Tipos matemáticos mínimos (f32, mano derecha, +Y arriba). Reutilizable por otros crates.
use std::ops::{Add, Mul, Neg, Sub};

/// Vector 3D.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 0.0 };
    pub const ONE: Vec3 = Vec3 { x: 1.0, y: 1.0, z: 1.0 };
    pub const Y: Vec3 = Vec3 { x: 0.0, y: 1.0, z: 0.0 };
    pub const fn new(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3 { x, y, z }
    }
    pub fn dot(self, o: Vec3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: Vec3) -> Vec3 {
        Vec3::new(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    pub fn len_sq(self) -> f32 {
        self.dot(self)
    }
    pub fn len(self) -> f32 {
        self.len_sq().sqrt()
    }
    /// Normaliza; devuelve cero si la longitud es ~0.
    pub fn normalize(self) -> Vec3 {
        let l = self.len();
        if l > 1e-12 { self * (1.0 / l) } else { Vec3::ZERO }
    }
    pub fn lerp(self, o: Vec3, t: f32) -> Vec3 {
        self + (o - self) * t
    }
    pub fn min(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }
    pub fn max(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
    pub fn mul_comp(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x * o.x, self.y * o.y, self.z * o.z)
    }
    pub fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
    /// Componente por índice 0..3.
    pub fn axis(self, i: usize) -> f32 {
        [self.x, self.y, self.z][i]
    }
}
impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<f32> for Vec3 {
    type Output = Vec3;
    fn mul(self, s: f32) -> Vec3 {
        Vec3::new(self.x * s, self.y * s, self.z * s)
    }
}
impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        Vec3::new(-self.x, -self.y, -self.z)
    }
}

/// Cuaternión (x, y, z, w).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Self {
        Quat::IDENTITY
    }
}

impl Quat {
    pub const IDENTITY: Quat = Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Quat {
        Quat { x, y, z, w }
    }
    /// Rotación de `angle` radianes alrededor de `axis` (se normaliza).
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Quat {
        let a = axis.normalize();
        let (s, c) = (angle * 0.5).sin_cos();
        Quat::new(a.x * s, a.y * s, a.z * s, c)
    }
    /// Euler en radianes: primero roll (Z), luego pitch (X), luego yaw (Y).
    pub fn from_euler(yaw: f32, pitch: f32, roll: f32) -> Quat {
        Quat::from_axis_angle(Vec3::Y, yaw)
            * Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), pitch)
            * Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), roll)
    }
    pub fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt()
    }
    pub fn normalize(self) -> Quat {
        let l = self.len();
        if l > 1e-12 { Quat::new(self.x / l, self.y / l, self.z / l, self.w / l) } else { Quat::IDENTITY }
    }
    pub fn conjugate(self) -> Quat {
        Quat::new(-self.x, -self.y, -self.z, self.w)
    }
    /// Rota un vector.
    pub fn rotate(self, v: Vec3) -> Vec3 {
        let u = Vec3::new(self.x, self.y, self.z);
        let t = u.cross(v) * 2.0;
        v + t * self.w + u.cross(t)
    }
}
impl Mul for Quat {
    type Output = Quat;
    fn mul(self, o: Quat) -> Quat {
        Quat::new(
            self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
            self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
        )
    }
}

/// Matriz 4x4 columna-mayor: `m[col*4 + fila]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4(pub [f32; 16]);

impl Mat4 {
    pub const IDENTITY: Mat4 =
        Mat4([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);

    /// Traslación · Rotación · Escala.
    pub fn from_trs(t: Vec3, r: Quat, s: Vec3) -> Mat4 {
        let r = r.normalize();
        let (x, y, z, w) = (r.x, r.y, r.z, r.w);
        let c0 = Vec3::new(1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w)) * s.x;
        let c1 = Vec3::new(2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w)) * s.y;
        let c2 = Vec3::new(2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y)) * s.z;
        Mat4([c0.x, c0.y, c0.z, 0.0, c1.x, c1.y, c1.z, 0.0, c2.x, c2.y, c2.z, 0.0, t.x, t.y, t.z, 1.0])
    }
    pub fn at(&self, col: usize, row: usize) -> f32 {
        self.0[col * 4 + row]
    }
    /// Transforma un punto (w=1).
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        let m = &self.0;
        Vec3::new(
            m[0] * p.x + m[4] * p.y + m[8] * p.z + m[12],
            m[1] * p.x + m[5] * p.y + m[9] * p.z + m[13],
            m[2] * p.x + m[6] * p.y + m[10] * p.z + m[14],
        )
    }
    /// Transforma una dirección (w=0).
    pub fn transform_dir(&self, p: Vec3) -> Vec3 {
        let m = &self.0;
        Vec3::new(
            m[0] * p.x + m[4] * p.y + m[8] * p.z,
            m[1] * p.x + m[5] * p.y + m[9] * p.z,
            m[2] * p.x + m[6] * p.y + m[10] * p.z,
        )
    }
    /// Inversa de una matriz afín (última fila 0,0,0,1). `None` si es singular.
    pub fn inverse_affine(&self) -> Option<Mat4> {
        let m = &self.0;
        let (a, b, c) = (Vec3::new(m[0], m[1], m[2]), Vec3::new(m[4], m[5], m[6]), Vec3::new(m[8], m[9], m[10]));
        let det = a.dot(b.cross(c));
        if det.abs() < 1e-20 {
            return None;
        }
        let id = 1.0 / det;
        // Filas de la inversa = productos cruzados de columnas / det.
        let r0 = b.cross(c) * id;
        let r1 = c.cross(a) * id;
        let r2 = a.cross(b) * id;
        let t = Vec3::new(m[12], m[13], m[14]);
        let it = Vec3::new(-r0.dot(t), -r1.dot(t), -r2.dot(t));
        Some(Mat4([r0.x, r1.x, r2.x, 0.0, r0.y, r1.y, r2.y, 0.0, r0.z, r1.z, r2.z, 0.0, it.x, it.y, it.z, 1.0]))
    }
}
impl Mul for Mat4 {
    type Output = Mat4;
    fn mul(self, o: Mat4) -> Mat4 {
        let mut r = [0.0f32; 16];
        for c in 0..4 {
            for row in 0..4 {
                r[c * 4 + row] = (0..4).map(|k| self.0[k * 4 + row] * o.0[c * 4 + k]).sum();
            }
        }
        Mat4(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn near(a: Vec3, b: Vec3) -> bool {
        (a - b).len() < 1e-4
    }
    #[test]
    fn quat_rotate_y90() {
        let q = Quat::from_axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_2);
        assert!(near(q.rotate(Vec3::new(1.0, 0.0, 0.0)), Vec3::new(0.0, 0.0, -1.0)));
    }
    #[test]
    fn trs_matches_quat_and_inverse() {
        let q = Quat::from_euler(0.7, 0.3, -0.4);
        let (t, s) = (Vec3::new(1.0, 2.0, 3.0), Vec3::new(2.0, 0.5, 3.0));
        let m = Mat4::from_trs(t, q, s);
        let p = Vec3::new(0.3, -1.0, 2.0);
        assert!(near(m.transform_point(p), q.rotate(p.mul_comp(s)) + t));
        let inv = m.inverse_affine().unwrap();
        assert!(near(inv.transform_point(m.transform_point(p)), p));
        let i = m * inv;
        for k in 0..16 {
            assert!((i.0[k] - Mat4::IDENTITY.0[k]).abs() < 1e-4);
        }
    }
    #[test]
    fn mul_composes() {
        let a = Mat4::from_trs(Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE);
        let b = Mat4::from_trs(Vec3::ZERO, Quat::from_axis_angle(Vec3::Y, 1.0), Vec3::new(2.0, 2.0, 2.0));
        let p = Vec3::new(0.0, 1.0, 1.0);
        assert!(near((a * b).transform_point(p), a.transform_point(b.transform_point(p))));
    }
}
