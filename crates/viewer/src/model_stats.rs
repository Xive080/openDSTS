//! Estadísticas y comprobaciones de un modelo glTF/OBJ cargado (solo CPU, sin GPU).
//!
//! [`Stats::compute`] recorre la escena una vez y devuelve recuentos (mallas, primitivas, triángulos, vértices,
//! materiales, texturas), una estimación de memoria (vértices a 48 bytes como en el renderizador, índices u32 y
//! texturas RGBA8 con cadena de mips), la influencia máxima de huesos por vértice y avisos de calidad:
//! UV fuera de [0,1], normales degeneradas o ausentes, triángulos degenerados, pesos de piel que no suman 1 y
//! más de 4 influencias.
//!
//! Limitación honesta: el cargador solo lee `JOINTS_0`/`WEIGHTS_0` (4 influencias por vértice), así que el aviso de
//! «más de 4 influencias» solo puede detectarse de forma indirecta: pesos que no suman 1 (probable `JOINTS_1` ignorado).

use gltf::Scene;

/// Bytes por vértice en GPU (posición, normal, UV, huesos y pesos; ver `render::vertex::Vertex`).
pub const VERTEX_BYTES: usize = 48;

/// Datos de una primitiva para la lista de mallas.
#[derive(Debug, Clone, PartialEq)]
pub struct PrimInfo {
    pub mesh: usize,
    pub prim: usize,
    pub name: String,
    pub vertices: usize,
    pub triangles: usize,
    pub material: Option<usize>,
    pub skinned: bool,
    pub has_tangents: bool,
    pub has_uv: bool,
}

/// Datos de una textura.
#[derive(Debug, Clone, PartialEq)]
pub struct TexInfo {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub srgb: bool,
    /// Bytes con la cadena de mips (RGBA8).
    pub bytes: usize,
}

/// Resultado del análisis.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    pub meshes: usize,
    pub primitives: Vec<PrimInfo>,
    pub nodes: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub materials: usize,
    pub textures: Vec<TexInfo>,
    pub geometry_bytes: usize,
    pub texture_bytes: usize,
    pub skins: usize,
    pub bones: usize,
    pub animations: usize,
    /// Máximo de pesos no nulos en un vértice.
    pub max_influence: usize,
    /// Vértices cuyos pesos no suman 1 (±0,01).
    pub bad_weight_sum: usize,
    /// Vértices con alguna UV fuera de [0,1] (mosaico: no siempre es un error).
    pub uv_outside: usize,
    pub normals_degenerate: usize,
    pub normals_missing: usize,
    pub triangles_degenerate: usize,
    pub collision_nodes: usize,
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub warnings: Vec<String>,
}

fn mip_bytes(w: u32, h: u32) -> usize {
    let (mut w, mut h, mut total) = (w.max(1), h.max(1), 0usize);
    loop {
        total += (w * h * 4) as usize;
        if w == 1 && h == 1 {
            return total;
        }
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
}

impl Stats {
    /// Analiza `scene`. La caja se calcula con la pose de reposo (matrices de mundo de los nodos con malla).
    pub fn compute(scene: &Scene) -> Stats {
        let mut s = Stats { meshes: scene.meshes.len(), nodes: scene.nodes.len(), materials: scene.materials.len(), skins: scene.skins.len(), animations: scene.animations.len(), ..Default::default() };
        s.bones = scene.skins.iter().map(|k| k.joints.len()).sum();
        s.collision_nodes = scene.nodes.iter().filter(|n| n.mesh.is_some() && render::gltf_scene::is_collision_name(&n.name)).count();
        let skinned_mesh: Vec<bool> = (0..scene.meshes.len()).map(|m| scene.nodes.iter().any(|n| n.mesh == Some(m) && n.skin.is_some())).collect();
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for (mi, mesh) in scene.meshes.iter().enumerate() {
            for (pi, p) in mesh.primitives.iter().enumerate() {
                let n = p.positions.len();
                s.vertices += n;
                s.triangles += p.indices.len() / 3;
                s.geometry_bytes += n * VERTEX_BYTES + p.indices.len() * 4 + p.tangents.len() * 16;
                s.primitives.push(PrimInfo {
                    mesh: mi,
                    prim: pi,
                    name: mesh.name.clone(),
                    vertices: n,
                    triangles: p.indices.len() / 3,
                    material: p.material,
                    skinned: skinned_mesh[mi] && p.joints.len() == n && p.weights.len() == n && n > 0,
                    has_tangents: p.tangents.len() == n && n > 0,
                    has_uv: p.uv0.len() == n && n > 0,
                });
                if p.normals.len() != n {
                    s.normals_missing += n;
                }
                for (i, nm) in p.normals.iter().enumerate().take(n) {
                    let l = (nm[0] * nm[0] + nm[1] * nm[1] + nm[2] * nm[2]).sqrt();
                    if !l.is_finite() || (l - 1.0).abs() > 0.1 {
                        s.normals_degenerate += 1;
                    }
                    let _ = i;
                }
                for uv in &p.uv0 {
                    if uv.iter().any(|&c| !(-1e-4..=1.0 + 1e-4).contains(&c)) {
                        s.uv_outside += 1;
                    }
                }
                for (j, w) in p.weights.iter().enumerate() {
                    let nz = w.iter().filter(|&&x| x > 1e-6).count();
                    s.max_influence = s.max_influence.max(nz);
                    let sum: f32 = w.iter().sum();
                    if (sum - 1.0).abs() > 0.01 {
                        s.bad_weight_sum += 1;
                    }
                    let _ = j;
                }
                for t in p.indices.chunks_exact(3) {
                    let g = |k: usize| p.positions.get(t[k] as usize).copied();
                    if let (Some(a), Some(b), Some(c)) = (g(0), g(1), g(2)) {
                        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                        let cr = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                        if cr.iter().map(|x| x * x).sum::<f32>() < 1e-16 {
                            s.triangles_degenerate += 1;
                        }
                    }
                }
            }
        }
        let world = scene.pose_world(None, 0.0);
        for (ni, n) in scene.nodes.iter().enumerate() {
            let Some(m) = n.mesh.and_then(|m| scene.meshes.get(m)) else { continue };
            for p in &m.primitives {
                for v in &p.positions {
                    let q = gltf::math::transform_point(&world[ni], *v);
                    for k in 0..3 {
                        lo[k] = lo[k].min(q[k]);
                        hi[k] = hi[k].max(q[k]);
                    }
                }
            }
        }
        if lo[0] <= hi[0] {
            s.min = lo;
            s.max = hi;
        }
        for im in &scene.images {
            let bytes = mip_bytes(im.width, im.height);
            s.texture_bytes += bytes;
            s.textures.push(TexInfo { name: im.name.clone(), width: im.width, height: im.height, srgb: im.srgb, bytes });
        }
        if s.max_influence > 4 {
            s.warnings.push(format!("{} influencias por vértice (máximo habitual: 4)", s.max_influence));
        }
        if s.bad_weight_sum > 0 {
            s.warnings.push(format!("{} vértices con pesos que no suman 1 (¿JOINTS_1 ignorado? solo se lee el juego 0)", s.bad_weight_sum));
        }
        if s.uv_outside > 0 {
            s.warnings.push(format!("{} vértices con UV fuera de [0,1]", s.uv_outside));
        }
        if s.normals_degenerate > 0 {
            s.warnings.push(format!("{} normales degeneradas (longitud != 1)", s.normals_degenerate));
        }
        if s.normals_missing > 0 {
            s.warnings.push(format!("{} vértices sin normal", s.normals_missing));
        }
        if s.triangles_degenerate > 0 {
            s.warnings.push(format!("{} triángulos degenerados", s.triangles_degenerate));
        }
        s
    }

    /// Memoria total estimada (geometría + texturas) en bytes.
    pub fn memory_bytes(&self) -> usize {
        self.geometry_bytes + self.texture_bytes
    }
    /// Tamaño de la caja.
    pub fn size(&self) -> [f32; 3] {
        [self.max[0] - self.min[0], self.max[1] - self.min[1], self.max[2] - self.min[2]]
    }
}

/// Formatea bytes como KiB/MiB.
pub fn fmt_bytes(b: usize) -> String {
    if b >= 1 << 20 {
        format!("{:.2} MiB", b as f32 / (1 << 20) as f32)
    } else {
        format!("{:.1} KiB", b as f32 / 1024.0)
    }
}

/// Diferencias entre dos análisis (B menos A) para la comparación A/B.
#[derive(Debug, Clone, PartialEq)]
pub struct StatsDiff {
    pub triangles: i64,
    pub vertices: i64,
    pub materials: i64,
    pub textures: i64,
    pub bones: i64,
    pub memory: i64,
    pub size: [f32; 3],
}

impl StatsDiff {
    pub fn between(a: &Stats, b: &Stats) -> StatsDiff {
        let d = |x: usize, y: usize| y as i64 - x as i64;
        let (sa, sb) = (a.size(), b.size());
        StatsDiff {
            triangles: d(a.triangles, b.triangles),
            vertices: d(a.vertices, b.vertices),
            materials: d(a.materials, b.materials),
            textures: d(a.textures.len(), b.textures.len()),
            bones: d(a.bones, b.bones),
            memory: d(a.memory_bytes(), b.memory_bytes()),
            size: [sb[0] - sa[0], sb[1] - sa[1], sb[2] - sa[2]],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::synth as model_synth;

    #[test]
    fn estadisticas_del_modelo_con_piel() {
        let sc = gltf::Gltf::from_slice(&model_synth::skinned_column(), None).unwrap();
        let s = Stats::compute(&sc);
        assert_eq!(s.skins, 1);
        assert_eq!(s.bones, 2);
        assert_eq!(s.animations, 2);
        assert_eq!(s.max_influence, 2);
        assert_eq!(s.bad_weight_sum, 0);
        assert_eq!(s.collision_nodes, 1);
        assert_eq!(s.textures.len(), 1);
        assert_eq!((s.textures[0].width, s.textures[0].height), (8, 8));
        assert_eq!(s.textures[0].bytes, (64 + 16 + 4 + 1) * 4);
        assert!(s.triangles > 0 && s.vertices > 0 && s.memory_bytes() > s.texture_bytes);
        assert!((s.size()[1] - 2.0).abs() < 1e-4, "{:?}", s.size());
    }
    #[test]
    fn avisos_de_calidad() {
        let sc = gltf::Gltf::from_slice(&model_synth::defective(), None).unwrap();
        let s = Stats::compute(&sc);
        assert!(s.uv_outside >= 1 && s.normals_degenerate >= 1 && s.triangles_degenerate >= 1 && s.bad_weight_sum >= 1);
        assert!(s.warnings.len() >= 4, "{:?}", s.warnings);
    }
    #[test]
    fn diferencia_ab() {
        let a = Stats::compute(&gltf::Gltf::from_slice(&model_synth::skinned_column(), None).unwrap());
        let b = Stats::compute(&gltf::Gltf::from_slice(&model_synth::defective(), None).unwrap());
        let d = StatsDiff::between(&a, &b);
        assert_eq!(d.triangles, b.triangles as i64 - a.triangles as i64);
        assert_eq!(StatsDiff::between(&a, &a).memory, 0);
    }
    #[test]
    fn mips() {
        assert_eq!(mip_bytes(1, 1), 4);
        assert_eq!(mip_bytes(4, 2), (8 + 2 + 1) * 4);
    }
}
