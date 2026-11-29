//! Geometría posada en CPU para las vistas de depuración del visor de modelos.
//!
//! [`posed`] aplica la pose (nodos + piel) a las primitivas de una escena glTF y devuelve posiciones, normales y tangentes en
//! mundo, igual que hace la GPU: las mallas con piel ignoran la matriz de su nodo (la raíz va dentro de la paleta) y las
//! rígidas usan la matriz de mundo de su nodo. Con esos datos se calculan la caja y esfera envolventes, las aristas del modo
//! alambre y las líneas de normales/tangentes. Sin GPU: se prueba con escenas sintéticas.

use glam::{Mat4, Vec3};
use gltf::Scene;
use std::collections::HashSet;

/// Una primitiva posada.
#[derive(Debug, Clone)]
pub struct PosedPrim {
    pub node: usize,
    pub mesh: usize,
    pub prim: usize,
    pub pos: Vec<Vec3>,
    pub nrm: Vec<Vec3>,
    /// Vacío si la primitiva no trae tangentes.
    pub tan: Vec<Vec3>,
}

fn m4(m: &gltf::Mat4) -> Mat4 {
    Mat4::from_cols_array_2d(m)
}

/// Nodo (o piel) que mueve una malla: la del primer nodo que la instancia con ese `node`.
/// `root` se aplica encima; `world` son las matrices de mundo de los nodos en la pose (ver `Scene::pose_world`).
/// `keep(nombre_del_nodo)` filtra los nodos que se incluyen (p. ej. ocultar `COL_*`).
pub fn posed(scene: &Scene, world: &[gltf::Mat4], root: Mat4, mut keep: impl FnMut(&str) -> bool) -> Vec<PosedPrim> {
    let palettes: Vec<Vec<Mat4>> = scene.skins.iter().map(|s| scene.skin_palette(s, world, None).iter().map(|m| root * m4(m)).collect()).collect();
    let mut out = Vec::new();
    for (ni, node) in scene.nodes.iter().enumerate() {
        let Some(mi) = node.mesh else { continue };
        let Some(mesh) = scene.meshes.get(mi) else { continue };
        if !keep(&node.name) {
            continue;
        }
        let rigid = root * world.get(ni).map_or(m4(&node.world), m4);
        for (pi, p) in mesh.primitives.iter().enumerate() {
            let n = p.positions.len();
            let pal = node.skin.and_then(|s| palettes.get(s)).filter(|pal| !pal.is_empty() && p.joints.len() == n && p.weights.len() == n);
            let (mut pos, mut nrm, mut tan) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::new());
            let has_t = p.tangents.len() == n && n > 0;
            for i in 0..n {
                // mezcla lineal de matrices = mezcla lineal de resultados (son afines)
                let m = match pal {
                    Some(pal) => {
                        let (j, w) = (p.joints[i], p.weights[i]);
                        let sum: f32 = w.iter().sum();
                        let k = if sum > 1e-6 { 1.0 / sum } else { 0.0 };
                        (0..4).filter(|&c| w[c] > 0.0).filter_map(|c| pal.get(j[c] as usize).map(|m| *m * (w[c] * k))).fold(Mat4::ZERO, |a, b| a + b)
                    }
                    None => rigid,
                };
                let (m_p, m_d) = (move |v: Vec3| m.transform_point3(v), move |v: Vec3| m.transform_vector3(v));
                pos.push(m_p(Vec3::from(p.positions[i])));
                nrm.push(p.normals.get(i).map_or(Vec3::ZERO, |nv| m_d(Vec3::from(*nv)).normalize_or_zero()));
                if has_t {
                    let t = p.tangents[i];
                    tan.push(m_d(Vec3::new(t[0], t[1], t[2])).normalize_or_zero());
                }
            }
            out.push(PosedPrim { node: ni, mesh: mi, prim: pi, pos, nrm, tan });
        }
    }
    out
}

/// AABB de todas las posiciones finitas.
pub fn aabb(prims: &[PosedPrim]) -> Option<(Vec3, Vec3)> {
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in prims.iter().flat_map(|p| p.pos.iter()) {
        if p.is_finite() {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
    }
    (lo.x <= hi.x).then_some((lo, hi))
}

/// Aristas únicas de los triángulos (sin repetir las compartidas), como pares de puntos, hasta `max` aristas.
pub fn edges(scene: &Scene, prims: &[PosedPrim], max: usize) -> Vec<(Vec3, Vec3)> {
    let mut out = Vec::new();
    for pp in prims {
        let Some(p) = scene.meshes.get(pp.mesh).and_then(|m| m.primitives.get(pp.prim)) else { continue };
        let mut seen: HashSet<(u32, u32)> = HashSet::new();
        for t in p.indices.chunks_exact(3) {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let key = (a.min(b), a.max(b));
                if out.len() < max && seen.insert(key) {
                    if let (Some(&x), Some(&y)) = (pp.pos.get(a as usize), pp.pos.get(b as usize)) {
                        out.push((x, y));
                    }
                }
            }
        }
    }
    out
}

/// Segmentos de normales (`tangents = false`) o tangentes (`true`) de largo `len`, tomando como mucho `max` vértices
/// repartidos de forma uniforme.
pub fn vectors(prims: &[PosedPrim], tangents: bool, len: f32, max: usize) -> Vec<(Vec3, Vec3)> {
    let total: usize = prims.iter().map(|p| p.pos.len()).sum();
    let stride = (total / max.max(1)).max(1);
    let mut out = Vec::new();
    let mut k = 0usize;
    for pp in prims {
        let v = if tangents { &pp.tan } else { &pp.nrm };
        for (i, p) in pp.pos.iter().enumerate() {
            if k % stride == 0 {
                if let Some(d) = v.get(i).filter(|d| d.length_squared() > 1e-8) {
                    out.push((*p, *p + *d * len));
                }
            }
            k += 1;
        }
    }
    out
}

/// Posiciones de mundo de las juntas de una piel y pares (hijo, padre) entre juntas.
pub fn skeleton(scene: &Scene, skin: usize, world: &[gltf::Mat4], root: Mat4) -> (Vec<(usize, Vec3)>, Vec<(Vec3, Vec3)>) {
    let Some(sk) = scene.skins.get(skin) else { return (Vec::new(), Vec::new()) };
    let at = |n: usize| root.transform_point3(Vec3::new(world[n][3][0], world[n][3][1], world[n][3][2]));
    let set: HashSet<usize> = sk.joints.iter().copied().collect();
    let joints: Vec<(usize, Vec3)> = sk.joints.iter().filter(|&&j| j < world.len()).map(|&j| (j, at(j))).collect();
    let bones = joints.iter().filter_map(|&(j, p)| scene.nodes[j].parent.filter(|q| set.contains(q) && *q < world.len()).map(|q| (at(q), p))).collect();
    (joints, bones)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::synth as model_synth;

    fn scene() -> Scene {
        gltf::Gltf::from_slice(&model_synth::skinned_column(), None).unwrap()
    }

    #[test]
    fn reposo_y_animacion_cambian_la_caja() {
        let sc = scene();
        let rest = aabb(&posed(&sc, &sc.pose_world(None, 0.0), Mat4::IDENTITY, |n| n == "Column")).unwrap();
        assert!((rest.1.y - 2.0).abs() < 1e-4 && rest.0.y.abs() < 1e-4, "{rest:?}");
        // a 1 s el hueso 1 está girado 45 grados: la parte alta se inclina y la caja se ensancha en X
        let bent = aabb(&posed(&sc, &sc.pose_world(sc.animations.first(), 1.0), Mat4::IDENTITY, |n| n == "Column")).unwrap();
        assert!(bent.1.x > rest.1.x + 0.3 || bent.0.x < rest.0.x - 0.3, "rest {rest:?} bent {bent:?}");
        assert!(bent.1.y < rest.1.y, "la columna se acorta al doblarse");
    }
    #[test]
    fn filtro_de_colision() {
        let sc = scene();
        let w = sc.pose_world(None, 0.0);
        let all = posed(&sc, &w, Mat4::IDENTITY, |_| true);
        let nocol = posed(&sc, &w, Mat4::IDENTITY, |n| !n.starts_with("COL_"));
        assert_eq!(all.len(), nocol.len() + 1);
    }
    #[test]
    fn aristas_normales_y_esqueleto() {
        let sc = scene();
        let w = sc.pose_world(None, 0.0);
        let p = posed(&sc, &w, Mat4::IDENTITY, |_| true);
        let e = edges(&sc, &p, 100_000);
        let tris: usize = sc.meshes.iter().map(|m| m.primitives.iter().map(|p| p.indices.len() / 3).sum::<usize>()).sum();
        assert!(!e.is_empty() && e.len() <= tris * 3 && e.len() >= tris);
        assert_eq!(edges(&sc, &p, 5).len(), 5);
        let v = vectors(&p, false, 0.1, 10);
        assert!(!v.is_empty() && v.len() <= 12);
        assert!(v.iter().all(|(a, b)| ((*b - *a).length() - 0.1).abs() < 1e-4));
        assert!(vectors(&p, true, 0.1, 10).is_empty(), "sin tangentes");
        let (j, b) = skeleton(&sc, 0, &w, Mat4::IDENTITY);
        assert_eq!(j.len(), 2);
        assert_eq!(b.len(), 1);
        assert!((b[0].1 - b[0].0).length() - 1.0 < 1e-4);
    }
    #[test]
    fn raiz_se_aplica() {
        let sc = scene();
        let w = sc.pose_world(None, 0.0);
        let a = aabb(&posed(&sc, &w, Mat4::IDENTITY, |_| true)).unwrap();
        let b = aabb(&posed(&sc, &w, Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0)), |_| true)).unwrap();
        assert!((b.0.x - a.0.x - 5.0).abs() < 1e-4);
    }
}
