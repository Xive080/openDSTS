//! Colisión de modelos instanciados: un BVH por modelo (en espacio local), compartido por
//! todas las instancias; cada instancia solo guarda su transformada y su AABB de mundo.
use crate::mesh::{Hit, TriMesh, TriSource};
use crate::shapes::{Aabb, Ray};
use world::math::Vec3;

/// Matriz 4x4 por columnas `m[columna][fila]` (convención glTF/gltf crate).
pub type Mat4 = [[f32; 4]; 4];

fn apply(m: &Mat4, p: Vec3) -> Vec3 {
    Vec3::new(
        m[0][0] * p.x + m[1][0] * p.y + m[2][0] * p.z + m[3][0],
        m[0][1] * p.x + m[1][1] * p.y + m[2][1] * p.z + m[3][1],
        m[0][2] * p.x + m[1][2] * p.y + m[2][2] * p.z + m[3][2],
    )
}
fn apply_dir(m: &Mat4, p: Vec3) -> Vec3 {
    Vec3::new(
        m[0][0] * p.x + m[1][0] * p.y + m[2][0] * p.z,
        m[0][1] * p.x + m[1][1] * p.y + m[2][1] * p.z,
        m[0][2] * p.x + m[1][2] * p.y + m[2][2] * p.z,
    )
}
fn inverse_affine(m: &Mat4) -> Option<Mat4> {
    let a = [[m[0][0], m[1][0], m[2][0]], [m[0][1], m[1][1], m[2][1]], [m[0][2], m[1][2], m[2][2]]];
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if det.abs() < 1e-12 {
        return None;
    }
    let i = 1.0 / det;
    let r = [
        [(a[1][1] * a[2][2] - a[1][2] * a[2][1]) * i, (a[0][2] * a[2][1] - a[0][1] * a[2][2]) * i, (a[0][1] * a[1][2] - a[0][2] * a[1][1]) * i],
        [(a[1][2] * a[2][0] - a[1][0] * a[2][2]) * i, (a[0][0] * a[2][2] - a[0][2] * a[2][0]) * i, (a[0][2] * a[1][0] - a[0][0] * a[1][2]) * i],
        [(a[1][0] * a[2][1] - a[1][1] * a[2][0]) * i, (a[0][1] * a[2][0] - a[0][0] * a[2][1]) * i, (a[0][0] * a[1][1] - a[0][1] * a[1][0]) * i],
    ];
    let t = [m[3][0], m[3][1], m[3][2]];
    let tt: [f32; 3] = std::array::from_fn(|k| -(r[k][0] * t[0] + r[k][1] * t[1] + r[k][2] * t[2]));
    Some([
        [r[0][0], r[1][0], r[2][0], 0.0],
        [r[0][1], r[1][1], r[2][1], 0.0],
        [r[0][2], r[1][2], r[2][2], 0.0],
        [tt[0], tt[1], tt[2], 1.0],
    ])
}

struct Instance {
    model: usize,
    to_world: Mat4,
    to_local: Mat4,
    aabb: Aabb,
    id: u32,
}

/// Impacto con la instancia a la que pertenece.
#[derive(Clone, Copy, Debug)]
pub struct InstanceHit {
    pub hit: Hit,
    /// Identificador dado por el usuario en `add_instance`.
    pub id: u32,
}

#[derive(Default)]
pub struct InstancedColliders {
    models: Vec<TriMesh>,
    instances: Vec<Instance>,
}

impl InstancedColliders {
    pub fn new() -> Self {
        Self::default()
    }
    /// Registra un modelo (BVH construido una sola vez). Devuelve su índice.
    pub fn add_model(&mut self, positions: &[Vec3], indices: &[u32]) -> usize {
        self.models.push(TriMesh::new(positions, indices));
        self.models.len() - 1
    }
    /// Añade una instancia; None si la matriz es singular o el modelo no existe/está vacío.
    pub fn add_instance(&mut self, model: usize, to_world: Mat4, id: u32) -> Option<usize> {
        let m = self.models.get(model).filter(|m| !m.is_empty())?;
        let to_local = inverse_affine(&to_world)?;
        let b = m.bounds();
        let mut aabb = Aabb::EMPTY;
        for i in 0..8 {
            let c = Vec3::new(
                if i & 1 == 0 { b.min.x } else { b.max.x },
                if i & 2 == 0 { b.min.y } else { b.max.y },
                if i & 4 == 0 { b.min.z } else { b.max.z },
            );
            aabb = aabb.grow(apply(&to_world, c));
        }
        self.instances.push(Instance { model, to_world, to_local, aabb, id });
        Some(self.instances.len() - 1)
    }
    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }
    /// Primer impacto del rayo (mundo) entre todas las instancias. `t` se mide en unidades de `ray.dir`.
    pub fn raycast(&self, ray: &Ray, max_t: f32) -> Option<InstanceHit> {
        let mut best: Option<InstanceHit> = None;
        for inst in &self.instances {
            let limit = best.map_or(max_t, |b| b.hit.t);
            if !matches!(ray.aabb(&inst.aabb), Some(t) if t <= limit) {
                continue;
            }
            // Dirección sin normalizar: t local == t de mundo aunque haya escala.
            let local = Ray { origin: apply(&inst.to_local, ray.origin), dir: apply_dir(&inst.to_local, ray.dir) };
            if let Some(h) = self.models[inst.model].raycast(&local, limit) {
                // normal con la transpuesta de la inversa
                let nt = Vec3::new(
                    inst.to_local[0][0] * h.normal.x + inst.to_local[0][1] * h.normal.y + inst.to_local[0][2] * h.normal.z,
                    inst.to_local[1][0] * h.normal.x + inst.to_local[1][1] * h.normal.y + inst.to_local[1][2] * h.normal.z,
                    inst.to_local[2][0] * h.normal.x + inst.to_local[2][1] * h.normal.y + inst.to_local[2][2] * h.normal.z,
                );
                best = Some(InstanceHit { hit: Hit { t: h.t, point: apply(&inst.to_world, h.point), normal: nt.normalize(), tri: h.tri }, id: inst.id });
            }
        }
        best
    }
    /// Ids de instancias cuyo AABB de mundo solapa `b`.
    pub fn query_aabb(&self, b: &Aabb) -> Vec<u32> {
        self.instances.iter().filter(|i| i.aabb.overlaps(*b)).map(|i| i.id).collect()
    }
    /// Punto más cercano de cualquier instancia a `p` dentro de `max_dist` (aprox. exacta con escala uniforme).
    pub fn closest_point(&self, p: Vec3, max_dist: f32) -> Option<(Vec3, u32)> {
        let mut best: Option<(f32, Vec3, u32)> = None;
        for inst in &self.instances {
            if !inst.aabb.inflate(max_dist).contains(p) {
                continue;
            }
            let lp = apply(&inst.to_local, p);
            let s = apply_dir(&inst.to_world, Vec3::new(1.0, 0.0, 0.0)).len().max(1e-6);
            if let Some((q, _)) = self.models[inst.model].closest_point(lp, max_dist / s) {
                let w = apply(&inst.to_world, q);
                let d = (w - p).len();
                if d <= max_dist && best.map_or(true, |b| d < b.0) {
                    best = Some((d, w, inst.id));
                }
            }
        }
        best.map(|b| (b.1, b.2))
    }
}

impl InstancedColliders {
    /// Triángulos (en mundo) de todas las instancias cuyo AABB solapa `b`. Cada instancia consulta el BVH
    /// de su modelo con `b` pasado a espacio local (AABB conservador) y transforma los resultados.
    pub fn triangles_in(&self, b: &Aabb, out: &mut Vec<[Vec3; 3]>) {
        let mut cand = vec![];
        for inst in &self.instances {
            if !inst.aabb.overlaps(*b) {
                continue;
            }
            let mut lb = Aabb::EMPTY;
            for i in 0..8 {
                let c = Vec3::new(
                    if i & 1 == 0 { b.min.x } else { b.max.x },
                    if i & 2 == 0 { b.min.y } else { b.max.y },
                    if i & 4 == 0 { b.min.z } else { b.max.z },
                );
                lb = lb.grow(apply(&inst.to_local, c));
            }
            cand.clear();
            let m = &self.models[inst.model];
            m.query_aabb(&lb, &mut cand);
            out.extend(cand.iter().map(|&i| {
                let t = m.triangle(i);
                [apply(&inst.to_world, t[0]), apply(&inst.to_world, t[1]), apply(&inst.to_world, t[2])]
            }));
        }
    }
}

/// Mundo de colisión: geometría estática (una malla) + modelos instanciados con BVH compartido.
pub struct CollisionWorld {
    pub statics: TriMesh,
    pub instanced: InstancedColliders,
}

impl CollisionWorld {
    pub fn new(statics: TriMesh, instanced: InstancedColliders) -> Self {
        Self { statics, instanced }
    }
    /// Triángulos de la malla estática (sin contar los de modelos instanciados).
    pub fn static_len(&self) -> usize {
        self.statics.len()
    }
}

impl TriSource for CollisionWorld {
    fn tris_in(&self, b: &Aabb, out: &mut Vec<[Vec3; 3]>) {
        self.statics.tris_in(b, out);
        self.instanced.triangles_in(b, out);
    }
    fn raycast(&self, ray: &Ray, max_t: f32) -> Option<Hit> {
        let a = self.statics.raycast(ray, max_t);
        let lim = a.map_or(max_t, |h| h.t);
        match self.instanced.raycast(ray, lim) {
            Some(i) if i.hit.t < lim || a.is_none() => Some(i.hit),
            _ => a,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn quad() -> (Vec<Vec3>, Vec<u32>) {
        (vec![Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 1.0), Vec3::new(-1.0, 0.0, 1.0)], vec![0, 2, 1, 0, 3, 2])
    }
    fn tr(t: [f32; 3], s: f32) -> Mat4 {
        [[s, 0.0, 0.0, 0.0], [0.0, s, 0.0, 0.0], [0.0, 0.0, s, 0.0], [t[0], t[1], t[2], 1.0]]
    }
    #[test]
    fn mundo_con_dos_instancias_del_mismo_modelo() {
        use crate::controller::{Controller, ControllerParams};
        let (p, i) = quad();
        let mut inst = InstancedColliders::new();
        let m = inst.add_model(&p, &i);
        inst.add_instance(m, tr([0.0, 0.0, 0.0], 5.0), 1).unwrap();
        inst.add_instance(m, tr([100.0, 2.0, 0.0], 5.0), 2).unwrap();
        assert_eq!(inst.models.len(), 1, "BVH compartido");
        let w = CollisionWorld::new(TriMesh::new(&[], &[]), inst);
        let mut out = vec![];
        w.tris_in(&Aabb::from_center_half(Vec3::new(100.0, 2.0, 0.0), Vec3::ONE), &mut out);
        assert_eq!(out.len(), 2);
        assert!(out.iter().flatten().all(|v| (v.y - 2.0).abs() < 1e-5 && v.x >= 95.0 - 1e-4));
        let r = Ray { origin: Vec3::new(100.0, 9.0, 0.0), dir: Vec3::new(0.0, -1.0, 0.0) };
        assert!((w.raycast(&r, 50.0).unwrap().t - 7.0).abs() < 1e-4);
        // el controlador aterriza sobre cada instancia a su altura
        for (x, y) in [(0.0, 0.0), (100.0, 2.0)] {
            let mut c = Controller::new(Vec3::new(x, y + 2.0, 0.0), ControllerParams::default());
            for _ in 0..120 {
                c.step(&w, Controller::DT, Vec3::ZERO, false);
            }
            assert!(c.grounded && (c.pos.y - y).abs() < 0.05, "x={x} y={}", c.pos.y);
        }
    }
    #[test]
    fn ray_a_instancias_con_escala() {
        let (p, i) = quad();
        let mut c = InstancedColliders::new();
        let m = c.add_model(&p, &i);
        c.add_instance(m, tr([0.0, 1.0, 0.0], 1.0), 7).unwrap();
        c.add_instance(m, tr([10.0, 3.0, 0.0], 2.0), 8).unwrap();
        let r = Ray { origin: Vec3::new(0.0, 5.0, 0.0), dir: Vec3::new(0.0, -1.0, 0.0) };
        let h = c.raycast(&r, 100.0).unwrap();
        assert_eq!(h.id, 7);
        assert!((h.hit.t - 4.0).abs() < 1e-4 && h.hit.normal.y.abs() > 0.99);
        let r = Ray { origin: Vec3::new(11.5, 5.0, 0.0), dir: Vec3::new(0.0, -1.0, 0.0) };
        let h = c.raycast(&r, 100.0).unwrap();
        assert_eq!(h.id, 8);
        assert!((h.hit.point.y - 3.0).abs() < 1e-4 && (h.hit.t - 2.0).abs() < 1e-4);
        assert!(c.raycast(&Ray { origin: Vec3::new(50.0, 5.0, 0.0), dir: Vec3::new(0.0, -1.0, 0.0) }, 100.0).is_none());
        assert_eq!(c.query_aabb(&Aabb::from_center_half(Vec3::new(10.0, 3.0, 0.0), Vec3::ONE)), vec![8]);
        assert!(c.add_instance(m, tr([0.0; 3], 0.0), 9).is_none());
    }
}
