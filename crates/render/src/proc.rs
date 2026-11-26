//! Geometría procedural: constructor de mallas (cajas, techos a dos aguas, arcos, cilindros) y paso a tiras con reinicio.

use crate::vertex::Vertex;
use glam::{Mat4, Vec3};

/// Acumula vértices y triángulos; las normales de cada cara salen del plano.
#[derive(Default, Clone)]
pub struct MeshBuilder {
    pub verts: Vec<Vertex>,
    pub tris: Vec<[u32; 3]>,
}

fn vert(p: Vec3, n: Vec3, uv: [f32; 2]) -> Vertex {
    Vertex { pos: p.to_array(), normal: n.to_array(), uv, bones: [0; 4], weights: [1.0, 0.0, 0.0, 0.0] }
}

impl MeshBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cuadrilátero p0..p3 (en orden de contorno) con normal de cara y UV dadas.
    pub fn quad(&mut self, p: [Vec3; 4], uv: [[f32; 2]; 4]) {
        let n = (p[1] - p[0]).cross(p[3] - p[0]).normalize_or_zero();
        let base = self.verts.len() as u32;
        for k in 0..4 {
            self.verts.push(vert(p[k], n, uv[k]));
        }
        self.tris.push([base, base + 1, base + 2]);
        self.tris.push([base, base + 2, base + 3]);
    }

    /// Como `quad`, pero invierte el contorno si la normal apunta hacia `inside` (punto interior).
    pub fn quad_out(&mut self, p: [Vec3; 4], uv: [[f32; 2]; 4], inside: Vec3) {
        let n = (p[1] - p[0]).cross(p[3] - p[0]);
        let c = (p[0] + p[1] + p[2] + p[3]) * 0.25;
        if n.dot(c - inside) < 0.0 {
            self.quad([p[0], p[3], p[2], p[1]], [uv[0], uv[3], uv[2], uv[1]]);
        } else {
            self.quad(p, uv);
        }
    }

    /// Triángulo con normal de cara.
    pub fn tri(&mut self, p: [Vec3; 3], uv: [[f32; 2]; 3]) {
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        let base = self.verts.len() as u32;
        for k in 0..3 {
            self.verts.push(vert(p[k], n, uv[k]));
        }
        self.tris.push([base, base + 1, base + 2]);
    }

    /// Caja centrada en X/Z con la base en y=0; `tile` = metros por repetición de textura.
    pub fn cuboid(sx: f32, sy: f32, sz: f32, tile: f32) -> Self {
        let mut b = Self::new();
        let (x, z) = (sx / 2.0, sz / 2.0);
        let v = |i: usize| -> Vec3 {
            Vec3::new(if i & 1 == 0 { -x } else { x }, if i & 2 == 0 { 0.0 } else { sy }, if i & 4 == 0 { -z } else { z })
        };
        let t = |a: f32, c: f32| [a / tile, c / tile];
        let mid = Vec3::new(0.0, sy / 2.0, 0.0);
        // caras (+x, -x, +y, -y, +z, -z), contorno antihorario visto desde fuera
        b.quad_out([v(1), v(5), v(7), v(3)], [t(0., 0.), t(sz, 0.), t(sz, sy), t(0., sy)], mid);
        b.quad_out([v(4), v(0), v(2), v(6)], [t(0., 0.), t(sz, 0.), t(sz, sy), t(0., sy)], mid);
        b.quad_out([v(2), v(3), v(7), v(6)], [t(0., 0.), t(sx, 0.), t(sx, sz), t(0., sz)], mid);
        b.quad_out([v(0), v(4), v(5), v(1)], [t(0., 0.), t(sx, 0.), t(sx, sz), t(0., sz)], mid);
        b.quad_out([v(5), v(4), v(6), v(7)], [t(0., 0.), t(sx, 0.), t(sx, sy), t(0., sy)], mid);
        b.quad_out([v(0), v(1), v(3), v(2)], [t(0., 0.), t(sx, 0.), t(sx, sy), t(0., sy)], mid);
        b
    }

    /// Techo a dos aguas: cumbrera a lo largo de X (longitud `w`), pendiente en Z (`d`), base en y=0,
    /// con `overhang` de alero. Incluye frontones triangulares. Grosor fino omitido (superficie doble cara).
    pub fn gable_roof(w: f32, d: f32, rise: f32, overhang: f32, tile: f32) -> Self {
        let mut b = Self::new();
        let (x, z) = (w / 2.0 + overhang, d / 2.0 + overhang);
        let slope = (z * z + rise * rise).sqrt();
        let t = |a: f32, c: f32| [a / tile, c / tile];
        let (e0, e1) = (Vec3::new(-x, 0.0, -z), Vec3::new(x, 0.0, -z));
        let (r0, r1) = (Vec3::new(-x, rise, 0.0), Vec3::new(x, rise, 0.0));
        let (f0, f1) = (Vec3::new(-x, 0.0, z), Vec3::new(x, 0.0, z));
        b.quad([e1, e0, r0, r1], [t(0., 0.), t(2. * x, 0.), t(2. * x, slope), t(0., slope)]);
        b.quad([f0, f1, r1, r0], [t(0., 0.), t(2. * x, 0.), t(2. * x, slope), t(0., slope)]);
        let g = Vec3::new(0.0, -0.001, 0.0);
        // frontones (cierran el prisma por debajo del alero)
        let (xw0, xw1) = (-w / 2.0, w / 2.0);
        let hw = d / 2.0;
        let rr = rise * hw / z;
        for xx in [xw0, xw1] {
            b.tri([Vec3::new(xx, 0.0, -hw) + g, Vec3::new(xx, 0.0, hw) + g, Vec3::new(xx, rr, 0.0)], [t(0., 0.), t(d, 0.), t(d / 2., rr)]);
        }
        b
    }

    /// Semicilindro (arco) con eje a lo largo de Z: ancho `w`, altura `h`, longitud `len`; con tapas.
    pub fn arch(w: f32, h: f32, len: f32, tile: f32) -> Self {
        let mut b = Self::new();
        let n = 18;
        let (rx, ry) = (w / 2.0, h);
        let pt = |k: usize, zz: f32| {
            let a = std::f32::consts::PI * k as f32 / n as f32;
            Vec3::new(a.cos() * rx, a.sin() * ry, zz)
        };
        let arc = std::f32::consts::PI * rx.max(ry);
        for k in 0..n {
            let (a0, a1) = (pt(k, 0.0), pt(k + 1, 0.0));
            let (b0, b1) = (pt(k, len), pt(k + 1, len));
            let (u0, u1) = (arc * k as f32 / n as f32 / tile, arc * (k + 1) as f32 / n as f32 / tile);
            let base = b.verts.len() as u32;
            let nrm = |p: Vec3| Vec3::new(p.x / (rx * rx), p.y / (ry * ry), 0.0).normalize_or_zero();
            for (p, uv) in [(a0, [u0, 0.0]), (a1, [u1, 0.0]), (b1, [u1, len / tile]), (b0, [u0, len / tile])] {
                b.verts.push(vert(p, nrm(p), uv));
            }
            b.tris.push([base, base + 1, base + 2]);
            b.tris.push([base, base + 2, base + 3]);
        }
        for (zz, nz) in [(0.0, -1.0f32), (len, 1.0)] {
            let c = Vec3::new(0.0, 0.0, zz);
            for k in 0..n {
                let (p0, p1) = (pt(k, zz), pt(k + 1, zz));
                let tri = if nz > 0.0 { [c, p0, p1] } else { [c, p1, p0] };
                b.tri(tri, tri.map(|p| [p.x / tile, p.y / tile]));
            }
        }
        b
    }

    /// Cilindro vertical (base en y=0) con tapa superior.
    pub fn cylinder(radius: f32, height: f32, segs: usize, tile: f32) -> Self {
        let mut b = Self::new();
        let pt = |k: usize, y: f32| {
            let a = std::f32::consts::TAU * k as f32 / segs as f32;
            Vec3::new(a.cos() * radius, y, a.sin() * radius)
        };
        let circ = std::f32::consts::TAU * radius;
        for k in 0..segs {
            let base = b.verts.len() as u32;
            let (u0, u1) = (circ * k as f32 / segs as f32 / tile, circ * (k + 1) as f32 / segs as f32 / tile);
            for (p, u, y) in [(pt(k, 0.0), u0, 0.0), (pt(k + 1, 0.0), u1, 0.0), (pt(k + 1, height), u1, height), (pt(k, height), u0, height)] {
                let n = Vec3::new(p.x, 0.0, p.z).normalize_or_zero();
                b.verts.push(vert(p, n, [u, y / tile]));
            }
            b.tris.push([base, base + 1, base + 2]);
            b.tris.push([base, base + 2, base + 3]);
            let c = Vec3::new(0.0, height, 0.0);
            b.tri([c, pt(k + 1, height), pt(k, height)], [[0.0, 0.0], [0.1, 0.0], [0.0, 0.1]]);
        }
        b
    }

    /// Aplica una transformación afín a posiciones y normales (escala no uniforme aproximada).
    pub fn transform(mut self, m: Mat4) -> Self {
        let nm = glam::Mat3::from_mat4(m).inverse().transpose();
        for v in &mut self.verts {
            v.pos = m.transform_point3(Vec3::from(v.pos)).to_array();
            v.normal = (nm * Vec3::from(v.normal)).normalize_or_zero().to_array();
        }
        self
    }

    /// Triángulos -> una tira con reinicio 0xFFFF (3 índices + reinicio por triángulo).
    pub fn to_strip(&self) -> Result<Vec<u16>, String> {
        triangles_to_strip(&self.tris, self.verts.len())
    }
}

/// Lista de triángulos -> tira con reinicio 0xFFFF; error si hay más de 65535 vértices.
pub fn triangles_to_strip(tris: &[[u32; 3]], nverts: usize) -> Result<Vec<u16>, String> {
    if nverts > 0xFFFF {
        return Err(format!("{nverts} vértices: no caben en índices u16"));
    }
    let mut out = Vec::with_capacity(tris.len() * 4);
    for t in tris {
        out.extend(t.iter().map(|&i| i as u16));
        out.push(0xFFFF);
    }
    Ok(out)
}

/// Tira con reinicio 0xFFFF -> lista de triángulos (alterna el sentido en cada triángulo; descarta degenerados).
pub fn strip_to_tris(strip: &[u16]) -> Vec<[u32; 3]> {
    let mut out = Vec::new();
    for run in strip.split(|&i| i == 0xFFFF) {
        for (k, w) in run.windows(3).enumerate() {
            let t = if k % 2 == 0 { [w[0], w[1], w[2]] } else { [w[1], w[0], w[2]] };
            if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
                out.push(t.map(u32::from));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuboid_counts_and_normals() {
        let b = MeshBuilder::cuboid(2.0, 3.0, 4.0, 1.0);
        assert_eq!(b.verts.len(), 24);
        assert_eq!(b.tris.len(), 12);
        // la normal de cada cara apunta hacia fuera del centro de la caja
        let c = Vec3::new(0.0, 1.5, 0.0);
        for v in &b.verts {
            assert!((Vec3::from(v.pos) - c).dot(Vec3::from(v.normal)) > 0.0);
        }
    }

    #[test]
    fn strip_has_restarts() {
        let s = triangles_to_strip(&[[0, 1, 2], [2, 1, 3]], 4).unwrap();
        assert_eq!(s, vec![0, 1, 2, 0xFFFF, 2, 1, 3, 0xFFFF]);
        assert!(triangles_to_strip(&[], 70000).is_err());
    }

    #[test]
    fn strip_a_triangulos() {
        assert_eq!(strip_to_tris(&[0, 1, 2, 3, 0xFFFF, 4, 5, 6]), vec![[0, 1, 2], [2, 1, 3], [4, 5, 6]]);
        assert_eq!(strip_to_tris(&[0, 1, 1, 2]), vec![] as Vec<[u32; 3]>);
        let t = triangles_to_strip(&[[0, 1, 2], [2, 1, 3]], 4).unwrap();
        assert_eq!(strip_to_tris(&t), vec![[0, 1, 2], [2, 1, 3]]);
    }

    #[test]
    fn roof_is_above_base() {
        let r = MeshBuilder::gable_roof(4.0, 3.0, 1.0, 0.2, 1.0);
        assert!(r.verts.iter().all(|v| v.pos[1] >= -0.01 && v.pos[1] <= 1.01));
    }
}
