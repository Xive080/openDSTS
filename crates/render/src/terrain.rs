//! Terreno procedural: heightmap con ruido de valor, estanque, meseta, camino y manchas de tierra.
//! Todo es función pura de (x, z); `build` genera la malla con pesos de mezcla (tierra, arena, tinte).

use crate::vertex::Vertex;
use glam::Vec3;

fn hash(x: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (z as u32).wrapping_mul(0x85EB_CA6B) ^ seed.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Ruido de valor suave en [0,1].
pub fn noise(x: f32, z: f32, seed: u32) -> f32 {
    let (xi, zi) = (x.floor(), z.floor());
    let (fx, fz) = (x - xi, z - zi);
    let (sx, sz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
    let (xi, zi) = (xi as i32, zi as i32);
    let a = hash(xi, zi, seed);
    let b = hash(xi + 1, zi, seed);
    let c = hash(xi, zi + 1, seed);
    let d = hash(xi + 1, zi + 1, seed);
    (a + (b - a) * sx) + ((c + (d - c) * sx) - (a + (b - a) * sx)) * sz
}

/// Ruido fractal (4 octavas) en [0,1].
pub fn fbm(x: f32, z: f32, seed: u32) -> f32 {
    let (mut amp, mut f, mut sum, mut norm) = (1.0, 1.0, 0.0, 0.0);
    for o in 0..4 {
        sum += amp * noise(x * f, z * f, seed.wrapping_add(o * 101));
        norm += amp;
        amp *= 0.5;
        f *= 2.0;
    }
    sum / norm
}

/// Interpolación suave de Hermite (como GLSL, admite bordes invertidos).
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Distancia de un punto a una polilínea 2D (X,Z).
pub fn dist_polyline(p: [f32; 2], pts: &[[f32; 2]]) -> f32 {
    if pts.is_empty() {
        return f32::MAX;
    }
    if pts.len() == 1 {
        return ((p[0] - pts[0][0]).powi(2) + (p[1] - pts[0][1]).powi(2)).sqrt();
    }
    pts.windows(2)
        .map(|s| {
            let (a, b) = (s[0], s[1]);
            let ab = [b[0] - a[0], b[1] - a[1]];
            let l2 = (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-9);
            let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0);
            let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
            ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()
        })
        .fold(f32::MAX, f32::min)
}

/// Estanque elíptico.
#[derive(Debug, Clone, Copy)]
pub struct Pond {
    pub cx: f32,
    pub cz: f32,
    pub rx: f32,
    pub rz: f32,
    pub depth: f32,
    pub level: f32,
}

/// Meseta rectangular elevada (acantilado detrás) con talud de ancho `edge`.
#[derive(Debug, Clone, Copy)]
pub struct Plateau {
    pub x0: f32,
    pub z0: f32,
    pub x1: f32,
    pub z1: f32,
    pub h: f32,
    pub edge: f32,
}

#[derive(Debug, Clone)]
pub struct Terrain {
    pub half: f32,
    pub res: usize,
    pub seed: u32,
    pub amp: f32,
    /// Metros por repetición de la textura de hierba.
    pub tile: f32,
    pub pond: Option<Pond>,
    pub plateaus: Vec<Plateau>,
    pub path: Vec<[f32; 2]>,
    pub path_width: f32,
    /// Manchas de tierra (x, z, radio).
    pub patches: Vec<[f32; 3]>,
}

impl Terrain {
    pub fn new(half: f32, res: usize, seed: u32, amp: f32, tile: f32) -> Self {
        Terrain { half, res: res.clamp(2, 250), seed, amp, tile, pond: None, plateaus: vec![], path: vec![], path_width: 2.0, patches: vec![] }
    }

    /// Radio normalizado respecto al estanque (con borde irregular); 1 = orilla del agua.
    fn pond_r(&self, p: &Pond, x: f32, z: f32) -> f32 {
        let r = (((x - p.cx) / p.rx).powi(2) + ((z - p.cz) / p.rz).powi(2)).sqrt();
        r + (noise(x * 0.35, z * 0.35, self.seed + 7) - 0.5) * 0.35
    }

    /// Altura del terreno en (x, z).
    pub fn height(&self, x: f32, z: f32) -> f32 {
        let mut h = (fbm(x * 0.08, z * 0.08, self.seed) - 0.5) * 2.0 * self.amp;
        for pl in &self.plateaus {
            let dx = (pl.x0 - x).max(0.0).max(x - pl.x1);
            let dz = (pl.z0 - z).max(0.0).max(z - pl.z1);
            let d = (dx * dx + dz * dz).sqrt();
            let rough = 0.6 + 0.8 * noise(x * 0.25, z * 0.25, self.seed + 3);
            h += pl.h * (1.0 - smoothstep(0.0, pl.edge * rough, d));
        }
        if let Some(p) = &self.pond {
            let r = self.pond_r(p, x, z);
            let k = smoothstep(0.45, 1.15, r);
            h = h * k + (p.level - p.depth) * (1.0 - k);
        }
        h
    }

    /// Mezcla de materiales (tierra, arena) en [0,1].
    pub fn splat(&self, x: f32, z: f32) -> (f32, f32) {
        let wob = (noise(x * 0.4, z * 0.4, self.seed + 11) - 0.5) * self.path_width * 0.8;
        let mut dirt = 0.0f32;
        if !self.path.is_empty() {
            let d = dist_polyline([x, z], &self.path) + wob;
            dirt = 1.0 - smoothstep(self.path_width * 0.45, self.path_width * 0.6, d);
        }
        for p in &self.patches {
            let d = ((x - p[0]).powi(2) + (z - p[1]).powi(2)).sqrt() + wob;
            dirt = dirt.max(1.0 - smoothstep(p[2] * 0.6, p[2], d));
        }
        let mut sand = 0.0;
        if let Some(p) = &self.pond {
            sand = 1.0 - smoothstep(1.0, 1.3, self.pond_r(p, x, z));
        }
        (dirt, sand)
    }

    /// Normal por diferencias finitas.
    pub fn normal(&self, x: f32, z: f32) -> Vec3 {
        let e = 0.25;
        let (hx0, hx1) = (self.height(x - e, z), self.height(x + e, z));
        let (hz0, hz1) = (self.height(x, z - e), self.height(x, z + e));
        Vec3::new(hx0 - hx1, 2.0 * e, hz0 - hz1).normalize()
    }

    /// ¿Hay agua (o orilla anegada) en (x, z)?
    pub fn is_wet(&self, x: f32, z: f32) -> bool {
        self.pond.is_some_and(|p| self.height(x, z) < p.level + 0.05 && self.pond_r(&p, x, z) < 1.2)
    }

    /// Malla del terreno (tira con reinicio). Pesos del vértice: (tierra, arena, tinte, roca por pendiente).
    pub fn build(&self) -> (Vec<Vertex>, Vec<u16>) {
        let n = self.res;
        let step = 2.0 * self.half / n as f32;
        let mut verts = Vec::with_capacity((n + 1) * (n + 1));
        for r in 0..=n {
            for c in 0..=n {
                let (x, z) = (-self.half + c as f32 * step, -self.half + r as f32 * step);
                let (dirt, sand) = self.splat(x, z);
                let rock = smoothstep(0.86, 0.62, self.normal(x, z).y);
                let tint = 0.78 + 0.34 * fbm(x * 0.05 + 40.0, z * 0.05, self.seed + 5);
                verts.push(Vertex {
                    pos: [x, self.height(x, z), z],
                    normal: self.normal(x, z).to_array(),
                    uv: [x / self.tile, z / self.tile],
                    bones: [0; 4],
                    weights: [dirt, sand, tint, rock],
                });
            }
        }
        let mut idx = Vec::with_capacity(n * (2 * (n + 1) + 1));
        for r in 0..n {
            for c in 0..=n {
                idx.push((r * (n + 1) + c) as u16);
                idx.push(((r + 1) * (n + 1) + c) as u16);
            }
            idx.push(0xFFFF);
        }
        (verts, idx)
    }

    /// Disco elíptico del agua a `level` (lista de triángulos convertida a tira).
    pub fn water_mesh(&self) -> Option<(Vec<Vertex>, Vec<u16>)> {
        let p = self.pond?;
        let seg = 48;
        let mk = |x: f32, z: f32| Vertex { pos: [x, p.level, z], normal: [0.0, 1.0, 0.0], uv: [x / 6.0, z / 6.0], bones: [0; 4], weights: [1.0, 0.0, 0.0, 0.0] };
        let mut verts = vec![mk(p.cx, p.cz)];
        for k in 0..seg {
            let a = std::f32::consts::TAU * k as f32 / seg as f32;
            verts.push(mk(p.cx + a.cos() * p.rx * 1.25, p.cz + a.sin() * p.rz * 1.25));
        }
        let tris: Vec<[u32; 3]> = (0..seg).map(|k| [0, 1 + k as u32, 1 + ((k + 1) % seg) as u32]).collect();
        let strip = crate::proc::triangles_to_strip(&tris, verts.len()).ok()?;
        Some((verts, strip))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_bounded_and_deterministic() {
        for i in 0..200 {
            let (x, z) = (i as f32 * 0.37, i as f32 * 0.91);
            let v = fbm(x, z, 5);
            assert!((0.0..=1.0).contains(&v));
            assert_eq!(v, fbm(x, z, 5));
        }
    }

    #[test]
    fn polyline_distance() {
        let pts = [[0.0, 0.0], [10.0, 0.0]];
        assert!((dist_polyline([5.0, 3.0], &pts) - 3.0).abs() < 1e-5);
        assert!((dist_polyline([-4.0, 3.0], &pts) - 5.0).abs() < 1e-5);
    }

    #[test]
    fn pond_is_lower_than_water_level_inside() {
        let mut t = Terrain::new(30.0, 40, 1, 0.3, 3.0);
        t.pond = Some(Pond { cx: 0.0, cz: 0.0, rx: 6.0, rz: 5.0, depth: 1.0, level: -0.2 });
        assert!(t.height(0.0, 0.0) < -0.2);
        assert!(t.is_wet(0.0, 0.0));
        assert!(!t.is_wet(25.0, 25.0));
    }

    #[test]
    fn build_fits_u16_and_has_restarts() {
        let t = Terrain::new(10.0, 250, 2, 0.2, 3.0);
        let (v, i) = t.build();
        assert_eq!(v.len(), 251 * 251);
        assert_eq!(i.iter().filter(|&&x| x == 0xFFFF).count(), 250);
        assert!(i.iter().all(|&x| x == 0xFFFF || (x as usize) < v.len()));
    }

    #[test]
    fn path_makes_dirt() {
        let mut t = Terrain::new(30.0, 40, 1, 0.0, 3.0);
        t.path = vec![[-20.0, 0.0], [20.0, 0.0]];
        t.path_width = 4.0;
        assert!(t.splat(0.0, 0.0).0 > 0.9);
        assert!(t.splat(0.0, 15.0).0 < 0.01);
    }
}
