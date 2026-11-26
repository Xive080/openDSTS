//! Terreno heightmap: altura bilineal, normal y rayo rápidos.
use crate::mesh::{Hit, TriMesh};
use crate::shapes::Ray;
use world::math::Vec3;

/// Rejilla regular `nx` x `nz` de alturas; la muestra (i,j) está en `origin + (i*cell, j*cell)`.
pub struct Heightmap {
    pub nx: usize,
    pub nz: usize,
    pub cell: f32,
    pub origin: (f32, f32),
    pub heights: Vec<f32>,
}

impl Heightmap {
    /// `heights.len()` debe ser `nx*nz` (fila a fila en X); nx,nz >= 2.
    pub fn new(nx: usize, nz: usize, cell: f32, origin: (f32, f32), heights: Vec<f32>) -> Option<Heightmap> {
        (nx >= 2 && nz >= 2 && heights.len() == nx * nz && cell > 0.0).then_some(Heightmap { nx, nz, cell, origin, heights })
    }
    fn h(&self, i: usize, j: usize) -> f32 {
        self.heights[j * self.nx + i]
    }
    /// Celda y fracciones; `None` fuera del terreno.
    fn locate(&self, x: f32, z: f32) -> Option<(usize, usize, f32, f32)> {
        let (u, v) = ((x - self.origin.0) / self.cell, (z - self.origin.1) / self.cell);
        if u < 0.0 || v < 0.0 || u > (self.nx - 1) as f32 || v > (self.nz - 1) as f32 {
            return None;
        }
        let (i, j) = ((u.floor() as usize).min(self.nx - 2), (v.floor() as usize).min(self.nz - 2));
        Some((i, j, u - i as f32, v - j as f32))
    }
    /// Altura bilineal en (x,z).
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        let (i, j, fx, fz) = self.locate(x, z)?;
        let (a, b, c, d) = (self.h(i, j), self.h(i + 1, j), self.h(i, j + 1), self.h(i + 1, j + 1));
        Some((a * (1.0 - fx) + b * fx) * (1.0 - fz) + (c * (1.0 - fx) + d * fx) * fz)
    }
    /// Normal unitaria de la superficie bilineal.
    pub fn normal_at(&self, x: f32, z: f32) -> Option<Vec3> {
        let (i, j, fx, fz) = self.locate(x, z)?;
        let (a, b, c, d) = (self.h(i, j), self.h(i + 1, j), self.h(i, j + 1), self.h(i + 1, j + 1));
        let dx = ((b - a) * (1.0 - fz) + (d - c) * fz) / self.cell;
        let dz = ((c - a) * (1.0 - fx) + (d - b) * fx) / self.cell;
        Some(Vec3::new(-dx, 1.0, -dz).normalize())
    }
    /// Rayo por marcha de pasos de media celda + bisección.
    pub fn raycast(&self, ray: &Ray, max_t: f32) -> Option<Hit> {
        let step = self.cell * 0.5;
        let f = |t: f32| {
            let p = ray.at(t);
            self.height_at(p.x, p.z).map(|h| p.y - h)
        };
        let mut prev: Option<(f32, f32)> = None;
        let mut t = 0.0;
        while t <= max_t + step {
            let tt = t.min(max_t);
            match f(tt) {
                Some(d) => {
                    if d <= 0.0 && prev.is_none() && tt == 0.0 {
                        return None; // origen bajo el suelo
                    }
                    if let Some((pt, pd)) = prev {
                        if pd > 0.0 && d <= 0.0 {
                            let (mut lo, mut hi) = (pt, tt);
                            for _ in 0..24 {
                                let m = 0.5 * (lo + hi);
                                if f(m).map_or(false, |v| v > 0.0) { lo = m } else { hi = m }
                            }
                            let p = ray.at(hi);
                            return Some(Hit { t: hi, point: p, normal: self.normal_at(p.x, p.z)?, tri: usize::MAX });
                        }
                    }
                    prev = Some((tt, d));
                }
                None => prev = None,
            }
            if tt >= max_t {
                break;
            }
            t += step;
        }
        None
    }
    /// Malla triangular equivalente (para el controlador y barridos).
    pub fn to_mesh(&self) -> TriMesh {
        let mut p = Vec::with_capacity(self.nx * self.nz);
        for j in 0..self.nz {
            for i in 0..self.nx {
                p.push(Vec3::new(self.origin.0 + i as f32 * self.cell, self.h(i, j), self.origin.1 + j as f32 * self.cell));
            }
        }
        let mut idx = vec![];
        for j in 0..self.nz - 1 {
            for i in 0..self.nx - 1 {
                let a = (j * self.nx + i) as u32;
                let (b, c) = (a + 1, a + self.nx as u32);
                idx.extend([a, c, b, b, c, c + 1]);
            }
        }
        TriMesh::new(&p, &idx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rampa() -> Heightmap {
        // h = 0.5 * x sobre x in 0..4
        let hs = (0..3).flat_map(|_| (0..5).map(|i| 0.5 * i as f32)).collect();
        Heightmap::new(5, 3, 1.0, (0.0, 0.0), hs).unwrap()
    }
    #[test]
    fn altura_normal_rayo() {
        let m = rampa();
        assert!((m.height_at(2.5, 1.0).unwrap() - 1.25).abs() < 1e-5);
        assert!(m.height_at(-1.0, 0.0).is_none());
        let n = m.normal_at(2.0, 1.0).unwrap();
        assert!((n - Vec3::new(-0.5, 1.0, 0.0).normalize()).len() < 1e-5);
        let h = m.raycast(&Ray { origin: Vec3::new(2.5, 5.0, 1.0), dir: Vec3::new(0.0, -1.0, 0.0) }, 20.0).unwrap();
        assert!((h.point.y - 1.25).abs() < 1e-3);
        let hm = m.to_mesh().raycast(&Ray { origin: Vec3::new(2.5, 5.0, 1.0), dir: Vec3::new(0.0, -1.0, 0.0) }, 20.0).unwrap();
        assert!((hm.point.y - 1.25).abs() < 1e-4);
    }
}
