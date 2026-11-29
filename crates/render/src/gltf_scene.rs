//! Puente `gltf::Scene` -> modelos renderizables (PBR metálico-rugoso de glTF sobre el pipeline existente).
//!
//! * Cada `Mesh` de glTF es un [`Model`] (una `DrawMesh` por primitiva, lista de triángulos u32).
//! * Cada nodo con malla es una instancia ([`GltfInstance`]) con su matriz de mundo; la jerarquía ya viene acumulada.
//! * Texturas: RGBA8 con mips generados en CPU; sRGB para color base y emisivo, lineal para normal y metal-rugosidad.
//! * Material: color base x factor, `metallicRoughness` (G = rugosidad, B = metal; no se mezcla con el `_RM` del juego),
//!   emisivo (el factor ya incluye `KHR_materials_emissive_strength`), alpha Opaque/Mask/Blend.
//!   La oclusión (`occlusion_tex`) y los colores de vértice no se aplican todavía.
//! * Sin culling: todo se dibuja a doble cara (el shader orienta la normal hacia el observador); `double_sided` no cambia nada.
//! * Los nodos `COL_*` (colisión) se omiten al dibujar con [`GltfOptions::default`].
//! * Ejes: se usa el espacio glTF tal cual (Y arriba, mano derecha, metros), que coincide con la cámara del render
//!   (`Camera` mira con Y arriba). Equivale a `AxisConvention::identity()`.
//! * Piel (skin): las primitivas con `JOINTS_0`/`WEIGHTS_0` (y una piel de <= 256 juntas) se suben como mallas con huesos;
//!   su nodo no aporta transformación (según la especificación) y se dibujan con `xf: None`, así que la matriz raíz va dentro
//!   de la paleta. Hay que llamar a [`GltfModel::pose`] (o [`pose_models`]) para escribir la paleta; sin ello se ve la malla en
//!   espacio de modelo sin raíz. Las mallas sin piel siguen siendo transformaciones rígidas por nodo ([`pose_instances`]).

use crate::vertex::Vertex;
use crate::{Blend, Idx, Model, Renderer};
use glam::{Mat4, Vec3};
use gltf::{AlphaMode, Scene};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

/// Opciones de carga.
#[derive(Debug, Clone, Copy)]
pub struct GltfOptions {
    /// Omitir los nodos cuyo nombre empieza por `COL_` (geometría de colisión).
    pub hide_collision: bool,
}
impl Default for GltfOptions {
    fn default() -> Self {
        GltfOptions { hide_collision: true }
    }
}

/// Un nodo con malla: qué modelo dibujar y dónde (matriz de mundo desde la raíz del glTF).
#[derive(Debug, Clone)]
pub struct GltfInstance {
    pub node: usize,
    pub name: String,
    pub mesh: usize,
    pub xf: Mat4,
    /// Piel de la malla si se dibuja con huesos (entonces `xf` no se usa al dibujar).
    pub skin: Option<usize>,
}

/// Malla con huesos: índice de malla, de piel y AABB de reposo (espacio de modelo) para las sombras.
#[derive(Debug, Clone)]
pub struct SkinnedMesh {
    pub mesh: usize,
    pub skin: usize,
    pub bind_aabb: Option<(Vec3, Vec3)>,
}

/// Escena glTF subida a la GPU.
pub struct GltfModel {
    /// Un modelo por `Mesh` de glTF (mismo índice que `Scene::meshes`).
    pub meshes: Vec<Model>,
    pub instances: Vec<GltfInstance>,
    pub textures_ok: usize,
    pub skinned: Vec<SkinnedMesh>,
}

impl GltfModel {
    /// Instancias para `Renderer::render_scene`, con `root` aplicado encima de la matriz de cada nodo.
    pub fn render_instances(&self, root: Mat4) -> Vec<crate::Instance<'_>> {
        self.instances.iter().map(|i| crate::Instance { model: &self.meshes[i.mesh], xf: if i.skin.is_some() { None } else { Some(root * i.xf) } }).collect()
    }
    /// AABB de mundo de todas las instancias (con `root` aplicado).
    pub fn bounds(&self, root: Mat4) -> Option<(Vec3, Vec3)> {
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for i in &self.instances {
            let m = root * i.xf;
            for d in &self.meshes[i.mesh].draws {
                for v in &d.vertices {
                    let p = m.transform_point3(Vec3::from(v.pos));
                    if p.is_finite() {
                        lo = lo.min(p);
                        hi = hi.max(p);
                    }
                }
            }
        }
        (lo.x <= hi.x).then_some((lo, hi))
    }
}

fn mat4(m: &[[f32; 4]; 4]) -> Mat4 {
    Mat4::from_cols_array_2d(m)
}

/// ¿Es un nodo de colisión por convención de nombre (`COL_*`)?
pub fn is_collision_name(name: &str) -> bool {
    name.starts_with("COL_") || name.starts_with("col_")
}

/// Triángulos en mundo (posiciones, índices) de los nodos con malla que cumplan `pick(nombre)`; `root` se aplica encima.
pub fn world_triangles(scene: &Scene, root: Mat4, mut pick: impl FnMut(&str) -> bool) -> (Vec<[f32; 3]>, Vec<u32>) {
    let (mut pos, mut idx) = (Vec::new(), Vec::new());
    for n in &scene.nodes {
        let Some(mi) = n.mesh else { continue };
        if !pick(&n.name) {
            continue;
        }
        let m = root * mat4(&n.world);
        for p in &scene.meshes[mi].primitives {
            let base = pos.len() as u32;
            pos.extend(p.positions.iter().map(|&v| m.transform_point3(Vec3::from(v)).to_array()));
            idx.extend(p.indices.iter().map(|i| base + i));
        }
    }
    (pos, idx)
}

/// Tangentes (xyz + signo de la bitangente) por UV. La bitangente `cross(N, T) * w` apunta hacia V decreciente
/// (la "arriba" de la imagen en glTF, convención OpenGL de los mapas de normales). Los vértices sin UV válidas
/// reciben una tangente arbitraria perpendicular a la normal.
pub fn generate_tangents(pos: &[[f32; 3]], nrm: &[[f32; 3]], uv: &[[f32; 2]], idx: &[u32]) -> Vec<[f32; 4]> {
    let n = pos.len();
    let (mut tan, mut bit) = (vec![Vec3::ZERO; n], vec![Vec3::ZERO; n]);
    for t in idx.chunks_exact(3) {
        let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
        if a >= n || b >= n || c >= n {
            continue;
        }
        let (p0, p1, p2) = (Vec3::from(pos[a]), Vec3::from(pos[b]), Vec3::from(pos[c]));
        let (e1, e2) = (p1 - p0, p2 - p0);
        let (du1, dv1) = (uv[b][0] - uv[a][0], uv[b][1] - uv[a][1]);
        let (du2, dv2) = (uv[c][0] - uv[a][0], uv[c][1] - uv[a][1]);
        let det = du1 * dv2 - du2 * dv1;
        if det.abs() < 1e-12 {
            continue;
        }
        let r = 1.0 / det;
        let tdir = (e1 * dv2 - e2 * dv1) * r;
        // dP/dv apunta hacia abajo en la imagen; la bitangente OpenGL es su opuesta.
        let bdir = -((e2 * du1 - e1 * du2) * r);
        for &i in &[a, b, c] {
            tan[i] += tdir;
            bit[i] += bdir;
        }
    }
    (0..n)
        .map(|i| {
            let nv = Vec3::from(nrm[i]);
            let mut t = tan[i] - nv * nv.dot(tan[i]);
            if t.length_squared() < 1e-16 {
                // sin UV útiles: cualquier perpendicular
                let helper = if nv.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
                t = helper - nv * nv.dot(helper);
            }
            let t = t.normalize_or_zero();
            let w = if nv.cross(t).dot(bit[i]) < 0.0 { -1.0 } else { 1.0 };
            [t.x, t.y, t.z, w]
        })
        .collect()
}

/// Cadena de mips en CPU (filtro de caja 2x2). Con `srgb` promedia en espacio lineal. Devuelve (ancho, alto, datos) de cada nivel.
pub fn mip_chain(rgba: &[u8], w: u32, h: u32, srgb: bool) -> Vec<(u32, u32, Vec<u8>)> {
    let to_lin = |b: u8| -> f32 {
        let c = b as f32 / 255.0;
        if srgb {
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        } else {
            c
        }
    };
    let from_lin = |c: f32| -> u8 {
        let c = c.clamp(0.0, 1.0);
        let c = if srgb {
            if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
        } else {
            c
        };
        (c * 255.0 + 0.5) as u8
    };
    let mut out = vec![(w, h, rgba.to_vec())];
    while out.last().is_some_and(|l| l.0 > 1 || l.1 > 1) {
        let (pw, ph, prev) = out.last().unwrap();
        let (nw, nh) = ((pw / 2).max(1), (ph / 2).max(1));
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let (x0, y0) = ((x * 2).min(pw - 1), (y * 2).min(ph - 1));
                let (x1, y1) = ((x0 + 1).min(pw - 1), (y0 + 1).min(ph - 1));
                let px = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
                for c in 0..4 {
                    let at = |(px, py): (u32, u32)| prev[((py * pw + px) * 4) as usize + c];
                    let v = if c == 3 {
                        px.iter().map(|&p| at(p) as f32 / 255.0).sum::<f32>() / 4.0
                    } else {
                        px.iter().map(|&p| to_lin(at(p))).sum::<f32>() / 4.0
                    };
                    next[((y * nw + x) * 4) as usize + c] = if c == 3 { (v * 255.0 + 0.5) as u8 } else { from_lin(v) };
                }
            }
        }
        out.push((nw, nh, next));
    }
    out
}

impl Renderer {
    /// Sube RGBA8 con mips a la GPU. `None` si excede el límite de la GPU o los datos no coinciden.
    pub fn upload_rgba8(&self, name: &str, w: u32, h: u32, rgba: &[u8], srgb: bool) -> Option<wgpu::TextureView> {
        if w == 0 || h == 0 || rgba.len() != (w * h * 4) as usize || w.max(h) > self.device.limits().max_texture_dimension_2d {
            return None;
        }
        let chain = mip_chain(rgba, w, h, srgb);
        let data: Vec<u8> = chain.iter().flat_map(|m| m.2.iter().copied()).collect();
        let tex = self.device.create_texture_with_data(
            &self.queue,
            &wgpu::TextureDescriptor {
                label: Some(name),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: chain.len() as u32,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: if srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm },
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &data,
        );
        Some(tex.create_view(&Default::default()))
    }

    /// Sube todas las mallas de la escena y crea una instancia por nodo con malla.
    pub fn load_gltf(&mut self, scene: &Scene, opts: GltfOptions) -> GltfModel {
        let mut cache: HashMap<(usize, bool), Option<wgpu::TextureView>> = HashMap::new();
        let mut textures_ok = 0usize;
        let mut meshes = Vec::new();
        let mesh_skin = mesh_skins(scene);
        let mut skinned = Vec::new();
        for (mi, mesh) in scene.meshes.iter().enumerate() {
            let mut draws = Vec::new();
            let mut any_skin = false;
            for p in &mesh.primitives {
                if p.positions.is_empty() || p.indices.len() < 3 {
                    continue;
                }
                let n = p.positions.len();
                let is_skin = mesh_skin[mi].is_some() && p.joints.len() == n && p.weights.len() == n;
                let verts: Vec<Vertex> = (0..n)
                    .map(|i| {
                        let (bones, weights) = if is_skin { skin_vertex(p.joints[i], p.weights[i]) } else { ([0; 4], [1.0, 0.0, 0.0, 0.0]) };
                        Vertex {
                            pos: p.positions[i],
                            normal: p.normals.get(i).copied().unwrap_or([0.0; 3]),
                            uv: p.uv0.get(i).copied().unwrap_or([0.0; 2]),
                            bones,
                            weights,
                        }
                    })
                    .collect();
                any_skin |= is_skin;
                let mat = p.material.and_then(|m| scene.materials.get(m)).cloned().unwrap_or_default();
                let mut get = |this: &Self, idx: Option<usize>, srgb: bool| -> Option<wgpu::TextureView> {
                    let i = idx?;
                    let v = cache
                        .entry((i, srgb))
                        .or_insert_with(|| {
                            let im = scene.images.get(i)?;
                            this.upload_rgba8(&im.name, im.width, im.height, &im.rgba8, srgb)
                        })
                        .clone();
                    if v.is_some() {
                        textures_ok += 1;
                    }
                    v
                };
                let color = get(self, mat.base_color_tex, true).unwrap_or_else(|| self.white.clone());
                let mut ex = self.neutral_extra(Vec::new(), false);
                ex.gltf = true;
                // reflejo de entorno: cielo degradado (los metales no quedan negros)
                ex.tex[3] = self.sky_cube.clone();
                ex.has[2] = 1.0;
                ex.mr = [mat.roughness, mat.metallic, mat.normal_scale, { let nm = mat.name.to_lowercase(); if is_water_name(&nm) { 1.0 } else if nm.contains("copa") || nm.contains("hoja") || nm.contains("follaje") { 2.0 } else if nm.contains("claro_suelo") || nm.contains("claro_hierba") { 3.0 } else { 0.0 } }];
                // `_RM` glTF: siempre activo (textura blanca = solo factores)
                ex.tex[1] = get(self, mat.metallic_roughness_tex, false).unwrap_or_else(|| self.white.clone());
                ex.has[1] = 1.0;
                if let Some(t) = get(self, mat.normal_tex, false) {
                    ex.tex[0] = t;
                    ex.has[0] = 1.0;
                    ex.tangents = if p.tangents.len() == n { p.tangents.clone() } else { generate_tangents(&p.positions, &verts.iter().map(|v| v.normal).collect::<Vec<_>>(), &p.uv0_or_zero(n), &p.indices) };
                }
                // emisivo: el shader multiplica textura x color x intensidad y luego x4; se compensa con 1/4.
                if mat.emissive_factor.iter().any(|&x| x > 0.0) {
                    ex.tex[2] = get(self, mat.emissive_tex, true).unwrap_or_else(|| self.white.clone());
                    ex.has[3] = 1.0;
                    ex.emissive = [mat.emissive_factor[0] * 0.25, mat.emissive_factor[1] * 0.25, mat.emissive_factor[2] * 0.25, 0.0];
                    ex.pbr = [1.0, 1.0, 1.0, 0.0];
                }
                let blend = if mat.alpha_mode == AlphaMode::Blend { Blend::Alpha } else { Blend::Opaque };
                ex.casts_shadow = blend == Blend::Opaque;
                let cutoff = if mat.alpha_mode == AlphaMode::Mask { mat.alpha_cutoff.max(1e-3) } else { 0.0 };
                let t = [color, self.white.clone(), self.white.clone()];
                draws.push(self.make_draw(verts, Idx::List(&p.indices), mat.base_color_factor, [cutoff, 0.0, 0.0, 0.0], blend, &t, is_skin, Vec::new(), ex));
            }
            let caster_aabb = crate::caster_bounds(&draws);
            if let (true, Some(sk)) = (any_skin, mesh_skin[mi]) {
                skinned.push(SkinnedMesh { mesh: mi, skin: sk, bind_aabb: caster_aabb });
            }
            meshes.push(Model { draws, textures_ok: 0, textures_missing: Vec::new(), caster_aabb });
        }
        let instances = scene
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                let mesh = n.mesh?;
                if (opts.hide_collision && is_collision_name(&n.name)) || meshes[mesh].draws.is_empty() {
                    return None;
                }
                let skin = skinned.iter().any(|s| s.mesh == mesh).then_some(mesh_skin[mesh]).flatten();
                Some(GltfInstance { node: i, name: n.name.clone(), mesh, xf: mat4(&n.world), skin })
            })
            .collect();
        let mut gm = GltfModel { meshes, instances, textures_ok, skinned };
        gm.pose(self, scene, None, 0.0, Mat4::IDENTITY);
        gm
    }
}

/// Piel usable por malla: la del primer nodo que la instancia, si cabe en la paleta.
fn mesh_skins(scene: &Scene) -> Vec<Option<usize>> {
    let mut out = vec![None; scene.meshes.len()];
    for n in &scene.nodes {
        if let (Some(m), Some(s)) = (n.mesh, n.skin) {
            if m < out.len() && out[m].is_none() && scene.skins.get(s).is_some_and(|k| !k.joints.is_empty() && k.joints.len() <= crate::MAX_PALETTE && k.joints.len() == k.inverse_bind.len()) {
                out[m] = Some(s);
            }
        }
    }
    out
}

/// Índices de hueso (u8) y pesos normalizados de un vértice; sin pesos válidos queda atado al hueso 0.
fn skin_vertex(j: [u16; 4], w: [f32; 4]) -> ([u8; 4], [f32; 4]) {
    let w = w.map(|x| if x.is_finite() && x > 0.0 { x } else { 0.0 });
    let sum: f32 = w.iter().sum();
    if sum <= 1e-6 {
        return ([j[0].min(255) as u8, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    }
    (j.map(|x| x.min(255) as u8), w.map(|x| x / sum))
}

/// Escribe las paletas de las mallas con piel: `models[base + sm.mesh]`, pose de `anim` en `t` y `root` aplicado encima
/// (se mete en la paleta porque estas mallas se dibujan sin matriz de instancia). Actualiza también el AABB de sombras.
/// `anim` None = pose de reposo. Trabaja en espacio glTF (escena sin `to_engine_space` transpuesto).
pub fn pose_models(r: &Renderer, scene: &Scene, models: &mut [Model], base: usize, skinned: &[SkinnedMesh], anim: Option<&gltf::Animation>, t: f32, root: Mat4) {
    if skinned.is_empty() || scene.matrices_transposed {
        return;
    }
    let world = scene.pose_world(anim, t);
    for sm in skinned {
        let (Some(skin), Some(model)) = (scene.skins.get(sm.skin), models.get_mut(base + sm.mesh)) else { continue };
        let mats: Vec<crate::Mat3x4> = scene.skin_palette(skin, &world, None).iter().map(|m| crate::skin::to_3x4(&(root * mat4(m)))).collect();
        for (i, d) in model.draws.iter().enumerate() {
            if d.skinned {
                r.set_palette(model, i, &mats);
            }
        }
        if let Some((lo, hi)) = sm.bind_aabb {
            // el esqueleto se mueve: caja de reposo ensanchada y llevada a mundo con la raíz
            let pad = ((hi - lo) * 0.5).max(Vec3::splat(0.5));
            let (mut a, mut b) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for c in crate::lighting::aabb_corners(lo - pad, hi + pad) {
                let q = root.transform_point3(c);
                a = a.min(q);
                b = b.max(q);
            }
            model.caster_aabb = Some((a, b));
        }
    }
}

/// Matrices de mundo (con `root`) de los nodos de malla rígidos (sin piel) bajo la animación `anim` en `t`.
pub fn pose_instances(scene: &Scene, instances: &[GltfInstance], anim: Option<&gltf::Animation>, t: f32, root: Mat4) -> Vec<Mat4> {
    let world = scene.pose_world(anim, t);
    instances.iter().map(|i| root * world.get(i.node).map_or(i.xf, mat4)).collect()
}

impl GltfModel {
    /// Pose de las mallas con piel de este modelo (ver [`pose_models`]).
    pub fn pose(&mut self, r: &Renderer, scene: &Scene, anim: Option<&gltf::Animation>, t: f32, root: Mat4) {
        let sk = std::mem::take(&mut self.skinned);
        pose_models(r, scene, &mut self.meshes, 0, &sk, anim, t, root);
        self.skinned = sk;
    }
}

trait UvOrZero {
    fn uv0_or_zero(&self, n: usize) -> Vec<[f32; 2]>;
}
impl UvOrZero for gltf::Primitive {
    fn uv0_or_zero(&self, n: usize) -> Vec<[f32; 2]> {
        if self.uv0.len() == n { self.uv0.clone() } else { vec![[0.0; 2]; n] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mips_cubren_hasta_1x1() {
        let img = vec![200u8; 5 * 3 * 4];
        let c = mip_chain(&img, 5, 3, false);
        let dims: Vec<_> = c.iter().map(|m| (m.0, m.1)).collect();
        assert_eq!(dims, vec![(5, 3), (2, 1), (1, 1)]);
        assert!(c.iter().all(|m| m.2.len() == (m.0 * m.1 * 4) as usize));
        assert!(c[2].2.iter().all(|&b| b == 200));
    }

    #[test]
    fn mips_srgb_promedian_en_lineal() {
        // negro y blanco -> gris lineal 0.5 = 188 en sRGB; en lineal puro sería 128
        let mut img = vec![0u8; 2 * 1 * 4];
        img[4..8].copy_from_slice(&[255, 255, 255, 255]);
        img[3] = 255;
        let s = mip_chain(&img, 2, 1, true);
        let l = mip_chain(&img, 2, 1, false);
        assert!((s[1].2[0] as i32 - 188).abs() <= 1, "{}", s[1].2[0]);
        assert_eq!(l[1].2[0], 128);
    }

    #[test]
    fn tangentes_siguen_u_y_v_hacia_arriba() {
        // Cuadrado en el plano XY mirando a +Z; u crece con +X, v (hacia abajo en la imagen) decrece con +Y.
        let pos = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        let nrm = [[0.0, 0.0, 1.0]; 4];
        let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        let t = generate_tangents(&pos, &nrm, &uv, &[0, 1, 2, 0, 2, 3]);
        for v in &t {
            assert!((v[0] - 1.0).abs() < 1e-5 && v[1].abs() < 1e-5 && v[3] == 1.0, "{v:?}");
        }
        // cross(N,T)*w = +Y = bitangente "arriba": coincide con -dP/dv.
        let b = Vec3::Z.cross(Vec3::new(t[0][0], t[0][1], t[0][2])) * t[0][3];
        assert!((b - Vec3::Y).length() < 1e-5);
    }

    #[test]
    fn tangente_sin_uv_es_perpendicular() {
        let t = generate_tangents(&[[0.0; 3]; 3], &[[0.0, 1.0, 0.0]; 3], &[[0.0; 2]; 3], &[0, 1, 2]);
        assert!(t[0][1].abs() < 1e-5 && (Vec3::new(t[0][0], t[0][1], t[0][2]).length() - 1.0).abs() < 1e-5);
    }

    /// Escena sintética: raíz (junta 0) -> junta 1 (a +1 en Y) que gira 90 grados en Z entre t=0 y t=1; un triángulo atado a la junta 1.
    fn escena_con_piel() -> Scene {
        use gltf::{math, Animation, Channel, ChannelPath, Interpolation, Mesh, Node, Primitive, Skin, Trs};
        let id = [0.0, 0.0, 0.0, 1.0];
        let node = |name: &str, parent: Option<usize>, t: [f32; 3], mesh: Option<usize>, skin: Option<usize>| {
            let local = math::from_trs(t, id, [1.0; 3]);
            Node { name: name.into(), parent, children: vec![], mesh, skin, trs: Some(Trs { t, r: id, s: [1.0; 3] }), local, world: local, extras: None }
        };
        let mut s = Scene::default();
        s.nodes = vec![node("raiz", None, [0.0; 3], None, None), node("codo", Some(0), [0.0, 1.0, 0.0], None, None), node("malla", None, [0.0; 3], Some(0), Some(0))];
        s.nodes[1].world = math::from_trs([0.0, 1.0, 0.0], id, [1.0; 3]);
        s.meshes.push(Mesh {
            name: "m".into(),
            primitives: vec![Primitive {
                positions: vec![[1.0, 1.0, 0.0], [2.0, 1.0, 0.0], [1.0, 2.0, 0.0]],
                indices: vec![0, 1, 2],
                joints: vec![[1, 0, 0, 0]; 3],
                weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
                ..Default::default()
            }],
        });
        s.skins.push(Skin { name: "piel".into(), joints: vec![0, 1], inverse_bind: vec![math::IDENTITY, math::from_trs([0.0, -1.0, 0.0], id, [1.0; 3])], skeleton: Some(0) });
        let h = std::f32::consts::FRAC_1_SQRT_2;
        s.animations.push(Animation {
            name: "doblar".into(),
            duration: 1.0,
            channels: vec![Channel { node: 1, path: ChannelPath::Rotation, interpolation: Interpolation::Linear, times: vec![0.0, 1.0], values: vec![id, [0.0, 0.0, h, h]] }],
        });
        s
    }

    #[test]
    fn piel_sintetica_paleta_y_vertices() {
        let s = escena_con_piel();
        assert_eq!(mesh_skins(&s), vec![Some(0)]);
        let (b, w) = skin_vertex([1, 0, 0, 0], [2.0, 0.0, 0.0, 0.0]);
        assert_eq!((b[0], w), (1, [1.0, 0.0, 0.0, 0.0]));
        assert_eq!(skin_vertex([3, 0, 0, 0], [0.0; 4]).1, [1.0, 0.0, 0.0, 0.0]);
        // en reposo la paleta es la identidad; a t=1 el punto (1,1,0) gira alrededor del codo (0,1,0) hasta (0,2,0)
        let pal = |t: f32| {
            let w = s.pose_world(s.animations.first(), t);
            s.skin_palette(&s.skins[0], &w, None)
        };
        let apply = |m: &gltf::Mat4, p: [f32; 3]| crate::skin::transform_point(&crate::skin::to_3x4(&mat4(m)), p);
        let p0 = apply(&pal(0.0)[1], [1.0, 1.0, 0.0]);
        let p1 = apply(&pal(1.0)[1], [1.0, 1.0, 0.0]);
        assert!(Vec3::from(p0).distance(Vec3::new(1.0, 1.0, 0.0)) < 1e-5, "{p0:?}");
        assert!(Vec3::from(p1).distance(Vec3::new(0.0, 2.0, 0.0)) < 1e-5, "{p1:?}");
    }

    #[test]
    fn piel_sintetica_en_gpu() {
        let Ok(mut r) = Renderer::new() else { return }; // sin GPU/adaptador: solo se prueba la parte de CPU
        let s = escena_con_piel();
        let mut g = r.load_gltf(&s, GltfOptions::default());
        assert_eq!(g.skinned.len(), 1);
        assert!(g.meshes[0].draws[0].skinned);
        assert_eq!(g.meshes[0].draws[0].vertices[0].bones[0], 1);
        assert_eq!(g.instances[0].skin, Some(0));
        // las mallas con piel se dibujan sin matriz de instancia: la raíz va en la paleta
        assert!(g.render_instances(Mat4::from_translation(Vec3::X)).iter().all(|i| i.xf.is_none()));
        g.pose(&r, &s, s.animations.first(), 1.0, Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)));
        let (lo, hi) = g.meshes[0].caster_aabb.unwrap();
        assert!(lo.x > 10.0 && hi.x < 13.0, "{lo:?} {hi:?}");
    }

    #[test]
    fn nombres_de_colision() {
        assert!(is_collision_name("COL_suelo") && !is_collision_name("Cube"));
    }

    #[test]
    fn triangulos_de_mundo_aplican_nodo() {
        use gltf::{Mesh, Node, Primitive};
        let mut s = Scene::default();
        s.meshes.push(Mesh { name: "m".into(), primitives: vec![Primitive { positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], indices: vec![0, 1, 2], ..Default::default() }] });
        let mut world = [[0.0f32; 4]; 4];
        for i in 0..4 {
            world[i][i] = 1.0;
        }
        world[3][0] = 5.0;
        s.nodes.push(Node { name: "COL_a".into(), parent: None, children: vec![], mesh: Some(0), skin: None, trs: None, local: world, world, extras: None });
        let (p, i) = world_triangles(&s, Mat4::IDENTITY, is_collision_name);
        assert_eq!((p.len(), i.len()), (3, 3));
        assert_eq!(p[0], [5.0, 0.0, 0.0]);
        assert!(world_triangles(&s, Mat4::IDENTITY, |n| !is_collision_name(n)).0.is_empty());
    }
}

/// ¿El nombre (en minusculas) de un material glTF designa agua? Convencion de nombres: `agua`, `water`, `lago`, `rio_`.
pub fn is_water_name(lower: &str) -> bool {
    lower.contains("agua") || lower.contains("water") || lower.contains("lago") || lower.starts_with("rio_")
}
