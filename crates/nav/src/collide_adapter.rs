//! Adaptador opcional (feature `collide`): una [`collide::TriMesh`] como fuente de solidos para el bake.
//!
//! Cada columna se recorre con rayos hacia abajo; los impactos se emparejan (entrada por arriba, salida por abajo), asi que
//! la malla debe estar cerrada (como las cajas de `collide::mesh::push_box`).
use crate::bake::Solids;
use collide::{Ray, TriMesh, Vec3};

/// Malla cerrada como solido.
pub struct MeshSolids<'a>(pub &'a TriMesh);

const MAX_HITS: usize = 32;

impl Solids for MeshSolids<'_> {
    fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        if self.0.is_empty() {
            return None;
        }
        let b = self.0.bounds();
        Some(([b.min.x, b.min.y, b.min.z], [b.max.x, b.max.y, b.max.z]))
    }
    fn spans(&self, x: f32, z: f32, out: &mut Vec<(f32, f32)>) {
        let Some((_, hi)) = self.bounds() else { return };
        let top = hi[1] + 1.0;
        let mut y = top;
        let mut ys = Vec::new();
        for _ in 0..MAX_HITS {
            let ray = Ray { origin: Vec3::new(x, y, z), dir: Vec3::new(0.0, -1.0, 0.0) };
            match self.0.raycast(&ray, y - (self.bounds().unwrap().0[1] - 1.0)) {
                Some(h) => {
                    let hy = y - h.t;
                    ys.push(hy);
                    y = hy - 1e-3;
                }
                None => break,
            }
        }
        for pair in ys.chunks(2) {
            out.push((pair.get(1).copied().unwrap_or(f32::MIN / 4.0), pair[0]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bake::{bake, BakeParams};
    use collide::mesh::push_box;
    use collide::Aabb;

    #[test]
    fn bake_desde_trimesh() {
        let (mut p, mut i) = (vec![], vec![]);
        push_box(&mut p, &mut i, &Aabb::new(Vec3::new(-5.0, -1.0, -5.0), Vec3::new(5.0, 0.0, 5.0)));
        push_box(&mut p, &mut i, &Aabb::new(Vec3::new(-0.5, 0.0, -5.0), Vec3::new(0.5, 3.0, 2.0)));
        let m = TriMesh::new(&p, &i);
        let g = bake(&MeshSolids(&m), &BakeParams { agent_radius: 0.0, ..Default::default() }).unwrap();
        assert!(g.is_walkable_at(3.0, 0.0));
        assert!(!g.is_walkable_at(0.0, 0.0));
        assert!(g.is_walkable_at(0.0, 4.0));
    }
}
