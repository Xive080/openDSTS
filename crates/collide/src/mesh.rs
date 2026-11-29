//! Malla triangular estática con BVH.
use crate::shapes::{closest_point_triangle, Aabb, Ray};
use world::math::Vec3;

/// Impacto de rayo/barrido.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    /// Distancia a lo largo de la dirección.
    pub t: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub tri: usize,
}

struct Node {
    aabb: Aabb,
    /// Hoja: (inicio, cuenta) en `order`; interno: cuenta = 0 e `a` = hijo izquierdo, hijo derecho = `b`.
    a: u32,
    /// Hijo derecho (solo nodos internos).
    b: u32,
    count: u32,
}

/// Malla estática: triángulos + BVH (partición por mediana).
pub struct TriMesh {
    tris: Vec<[Vec3; 3]>,
    order: Vec<u32>,
    nodes: Vec<Node>,
}

const LEAF: usize = 4;

/// Añade una caja (12 triángulos) a listas de posiciones/índices; útil para colliders `box`.
pub fn push_box(positions: &mut Vec<Vec3>, indices: &mut Vec<u32>, b: &Aabb) {
    let base = positions.len() as u32;
    for i in 0..8u32 {
        positions.push(Vec3::new(
            if i & 1 == 0 { b.min.x } else { b.max.x },
            if i & 2 == 0 { b.min.y } else { b.max.y },
            if i & 4 == 0 { b.min.z } else { b.max.z },
        ));
    }
    const F: [[u32; 4]; 6] = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    for f in F {
        indices.extend([f[0], f[1], f[2], f[0], f[2], f[3]].map(|i| base + i));
    }
}

/// Fuente de triángulos consultable por AABB y por rayo (malla única o mundo con instancias).
pub trait TriSource {
    /// Añade a `out` los triángulos (en mundo) cuyo AABB solapa `b`.
    fn tris_in(&self, b: &Aabb, out: &mut Vec<[Vec3; 3]>);
    fn raycast(&self, ray: &Ray, max_t: f32) -> Option<Hit>;
}

impl TriSource for TriMesh {
    fn tris_in(&self, b: &Aabb, out: &mut Vec<[Vec3; 3]>) {
        let mut c = vec![];
        self.query_aabb(b, &mut c);
        out.extend(c.into_iter().map(|i| self.tris[i]));
    }
    fn raycast(&self, ray: &Ray, max_t: f32) -> Option<Hit> {
        TriMesh::raycast(self, ray, max_t)
    }
}

impl TriMesh {
    /// Construye desde posiciones e índices (de tres en tres; los índices fuera de rango se ignoran).
    pub fn new(positions: &[Vec3], indices: &[u32]) -> TriMesh {
        let tris: Vec<[Vec3; 3]> = indices
            .chunks_exact(3)
            .filter(|c| c.iter().all(|&i| (i as usize) < positions.len()))
            .map(|c| [positions[c[0] as usize], positions[c[1] as usize], positions[c[2] as usize]])
            .collect();
        let mut m = TriMesh { order: (0..tris.len() as u32).collect(), tris, nodes: vec![] };
        if !m.tris.is_empty() {
            let n = m.tris.len();
            m.build(0, n);
        }
        m
    }
    pub fn len(&self) -> usize {
        self.tris.len()
    }
    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }
    pub fn triangle(&self, i: usize) -> [Vec3; 3] {
        self.tris[i]
    }
    pub fn bounds(&self) -> Aabb {
        self.nodes.first().map(|n| n.aabb).unwrap_or(Aabb::EMPTY)
    }
    fn tri_aabb(t: &[Vec3; 3]) -> Aabb {
        Aabb::EMPTY.grow(t[0]).grow(t[1]).grow(t[2])
    }
    fn build(&mut self, s: usize, e: usize) -> usize {
        let aabb = self.order[s..e].iter().fold(Aabb::EMPTY, |b, &i| b.union(Self::tri_aabb(&self.tris[i as usize])));
        let id = self.nodes.len();
        self.nodes.push(Node { aabb, a: s as u32, b: 0, count: (e - s) as u32 });
        if e - s <= LEAF {
            return id;
        }
        let ext = aabb.max - aabb.min;
        let axis = if ext.x >= ext.y && ext.x >= ext.z { 0 } else if ext.y >= ext.z { 1 } else { 2 };
        let tris = &self.tris;
        let key = |i: &u32| {
            let t = &tris[*i as usize];
            (t[0].axis(axis) + t[1].axis(axis) + t[2].axis(axis)) / 3.0
        };
        self.order[s..e].sort_by(|a, b| key(a).total_cmp(&key(b)));
        let mid = (s + e) / 2;
        let l = self.build(s, mid);
        let r = self.build(mid, e);
        self.nodes[id].a = l as u32;
        self.nodes[id].b = r as u32;
        self.nodes[id].count = 0;
        id
    }
    /// Índices de triángulos cuyo AABB solapa `b`.
    pub fn query_aabb(&self, b: &Aabb, out: &mut Vec<usize>) {
        if self.nodes.is_empty() {
            return;
        }
        let mut st = vec![0usize];
        while let Some(n) = st.pop() {
            let node = &self.nodes[n];
            if !node.aabb.overlaps(*b) {
                continue;
            }
            if node.count > 0 {
                for &i in &self.order[node.a as usize..(node.a + node.count) as usize] {
                    if Self::tri_aabb(&self.tris[i as usize]).overlaps(*b) {
                        out.push(i as usize);
                    }
                }
            } else {
                st.push(node.a as usize);
                st.push(node.b as usize);
            }
        }
    }
    /// Primer impacto del rayo dentro de `max_t`.
    pub fn raycast(&self, ray: &Ray, max_t: f32) -> Option<Hit> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best: Option<(f32, usize)> = None;
        let mut st = vec![0usize];
        while let Some(n) = st.pop() {
            let node = &self.nodes[n];
            let limit = best.map_or(max_t, |b| b.0);
            match ray.aabb(&node.aabb) {
                Some(t) if t <= limit => {}
                _ => continue,
            }
            if node.count > 0 {
                for &i in &self.order[node.a as usize..(node.a + node.count) as usize] {
                    let t = &self.tris[i as usize];
                    if let Some(d) = ray.triangle(t[0], t[1], t[2]) {
                        if d <= best.map_or(max_t, |b| b.0) {
                            best = Some((d, i as usize));
                        }
                    }
                }
            } else {
                st.push(node.a as usize);
                st.push(node.b as usize);
            }
        }
        best.map(|(t, i)| {
            let tr = &self.tris[i];
            let mut n = (tr[1] - tr[0]).cross(tr[2] - tr[0]).normalize();
            if n.dot(ray.dir) > 0.0 {
                n = -n;
            }
            Hit { t, point: ray.at(t), normal: n, tri: i }
        })
    }
    /// Punto más cercano de la malla a `p` dentro de `max_dist`: (punto, triángulo).
    pub fn closest_point(&self, p: Vec3, max_dist: f32) -> Option<(Vec3, usize)> {
        let mut c = vec![];
        self.query_aabb(&Aabb::from_center_half(p, Vec3::ONE * max_dist), &mut c);
        let mut best: Option<(f32, Vec3, usize)> = None;
        for i in c {
            let t = &self.tris[i];
            let q = closest_point_triangle(p, t[0], t[1], t[2]);
            let d = (q - p).len_sq();
            if d <= max_dist * max_dist && best.map_or(true, |b| d < b.0) {
                best = Some((d, q, i));
            }
        }
        best.map(|b| (b.1, b.2))
    }
    /// Barrido de una esfera (radio `r`) desde `from` en dirección `dir` (normalizada) hasta `max_t`.
    pub fn sphere_cast(&self, from: Vec3, r: f32, dir: Vec3, max_t: f32) -> Option<Hit> {
        self.sweep_spheres(&[from], r, dir, max_t)
    }
    /// Barrido de una cápsula (segmento a-b, radio `r`).
    pub fn capsule_sweep(&self, a: Vec3, b: Vec3, r: f32, dir: Vec3, max_t: f32) -> Option<Hit> {
        let cap = crate::shapes::Capsule { a, b, radius: r };
        self.sweep_spheres(&cap.spheres(), r, dir, max_t)
    }
    /// Avance conservador: avanza la distancia mínima a la malla hasta tocar (<= 64 iteraciones).
    pub fn sweep_spheres(&self, centers: &[Vec3], r: f32, dir: Vec3, max_t: f32) -> Option<Hit> {
        let mut bb = Aabb::EMPTY;
        for &c in centers {
            bb = bb.grow(c).grow(c + dir * max_t);
        }
        let mut cand = vec![];
        self.query_aabb(&bb.inflate(r + 0.01), &mut cand);
        if cand.is_empty() {
            return None;
        }
        let mut t = 0.0f32;
        for _ in 0..64 {
            let mut best: Option<(f32, Vec3, usize, Vec3)> = None;
            for &c in centers {
                let p = c + dir * t;
                for &i in &cand {
                    let tr = &self.tris[i];
                    let q = closest_point_triangle(p, tr[0], tr[1], tr[2]);
                    let d = (p - q).len();
                    if best.map_or(true, |b| d < b.0) {
                        best = Some((d, q, i, p));
                    }
                }
            }
            let (d, q, i, p) = best?;
            let gap = d - r;
            if gap < 1e-3 {
                let n = if d > 1e-6 { (p - q) * (1.0 / d) } else { Vec3::Y };
                return Some(Hit { t, point: q, normal: n, tri: i });
            }
            t += gap;
            if t > max_t {
                return None;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Suelo cuadrado de lado 2*h dividido en n x n celdas, a altura y.
    pub fn grid(n: usize, h: f32, y: f32) -> (Vec<Vec3>, Vec<u32>) {
        let mut p = vec![];
        for j in 0..=n {
            for i in 0..=n {
                p.push(Vec3::new(-h + 2.0 * h * i as f32 / n as f32, y, -h + 2.0 * h * j as f32 / n as f32));
            }
        }
        let mut idx = vec![];
        for j in 0..n {
            for i in 0..n {
                let a = (j * (n + 1) + i) as u32;
                let b = a + 1;
                let c = a + (n + 1) as u32;
                idx.extend([a, c, b, b, c, c + 1]);
            }
        }
        (p, idx)
    }

    #[test]
    fn raycast_bvh_coincide_con_fuerza_bruta() {
        let (p, i) = grid(20, 10.0, 0.0);
        let m = TriMesh::new(&p, &i);
        assert_eq!(m.len(), 800);
        for k in 0..50 {
            let o = Vec3::new(-9.0 + k as f32 * 0.37, 5.0, 8.0 - k as f32 * 0.31);
            let r = Ray { origin: o, dir: Vec3::new(0.0, -1.0, 0.0) };
            let h = m.raycast(&r, 100.0).unwrap();
            assert!((h.t - 5.0).abs() < 1e-4);
            assert!(h.normal.y > 0.99);
        }
        assert!(m.raycast(&Ray { origin: Vec3::new(50.0, 5.0, 0.0), dir: Vec3::new(0.0, -1.0, 0.0) }, 100.0).is_none());
        assert!(m.raycast(&Ray { origin: Vec3::new(0.0, 5.0, 0.0), dir: Vec3::new(0.0, -1.0, 0.0) }, 2.0).is_none());
    }

    #[test]
    fn sphere_y_capsule_sweep() {
        let (p, i) = grid(4, 10.0, 0.0);
        let m = TriMesh::new(&p, &i);
        let h = m.sphere_cast(Vec3::new(1.0, 5.0, 1.0), 0.5, Vec3::new(0.0, -1.0, 0.0), 10.0).unwrap();
        assert!((h.t - 4.5).abs() < 0.01, "{}", h.t);
        let h = m.capsule_sweep(Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 2.0, 0.0), 0.5, Vec3::new(0.0, -1.0, 0.0), 10.0).unwrap();
        assert!(h.t < 0.01);
        assert!(m.sphere_cast(Vec3::new(1.0, 5.0, 1.0), 0.5, Vec3::new(0.0, 1.0, 0.0), 10.0).is_none());
    }
}
