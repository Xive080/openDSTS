//! Escritor GLB (glTF 2.0 binario) de un `.geom` del juego: mallas (tiras -> listas), materiales con
//! nombres de textura, esqueleto y skin. SOLO USO PRIVADO LOCAL (Blender).

use geom::{Geom, SLOT_COLOR, SLOT_EMISSIVE, SLOT_NORMAL, SLOT_PBR_MASK};
use glam::{Mat4, Quat, Vec3};
use render::vertex::{decode_vertices, is_skinned};
use serde_json::{json, Value};
use std::collections::BTreeMap;

struct Bin {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Bin {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while self.data.len() % 4 != 0 {
            self.data.push(0);
        }
        let mut v = json!({"buffer": 0, "byteOffset": self.data.len(), "byteLength": bytes.len()});
        if let Some(t) = target {
            v["target"] = t.into();
        }
        self.data.extend_from_slice(bytes);
        self.views.push(v);
        self.views.len() - 1
    }
    fn acc(&mut self, bytes: &[u8], target: Option<u32>, ctype: u32, count: usize, ty: &str, minmax: Option<([f32; 3], [f32; 3])>) -> usize {
        let bv = self.view(bytes, target);
        let mut a = json!({"bufferView": bv, "componentType": ctype, "count": count, "type": ty});
        if let Some((lo, hi)) = minmax {
            a["min"] = json!(lo);
            a["max"] = json!(hi);
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }
}

fn f32s(v: impl Iterator<Item = f32>) -> Vec<u8> {
    v.flat_map(|x| x.to_le_bytes()).collect()
}

/// Tira con reinicio 0xFFFF -> lista de triángulos (descarta degenerados; la paridad se reinicia en cada tira).
pub fn strip_to_list(idx: &[u16]) -> Vec<u32> {
    let mut out = Vec::new();
    let mut run: Vec<u16> = Vec::new();
    let flush = |run: &mut Vec<u16>, out: &mut Vec<u32>| {
        for i in 2..run.len() {
            let (a, b, c) = (run[i - 2], run[i - 1], run[i]);
            if a == b || b == c || a == c {
                continue;
            }
            if i % 2 == 0 {
                out.extend([a as u32, b as u32, c as u32]);
            } else {
                out.extend([b as u32, a as u32, c as u32]);
            }
        }
        run.clear();
    };
    for &i in idx {
        if i == 0xffff {
            flush(&mut run, &mut out);
        } else {
            run.push(i);
        }
    }
    flush(&mut run, &mut out);
    out
}

pub struct Report {
    pub meshes: usize,
    pub tris: usize,
    pub joints: usize,
    /// Texturas referenciadas (nombre en minúsculas) que se enlazaron.
    pub textures: Vec<String>,
}

/// Construye el GLB. `tex_uri(nombre)` devuelve la URI relativa del PNG, o `None` si no se debe enlazar.
pub fn build(g: &Geom, name: &str, tex_uri: &dyn Fn(&str) -> Option<String>) -> (Vec<u8>, Report) {
    let mut bin = Bin { data: Vec::new(), views: vec![], accessors: vec![] };
    let nj = g.joints.len();
    let mut nodes: Vec<Value> = Vec::new();
    let mut root_nodes: Vec<usize> = Vec::new();
    let mut children: Vec<Vec<usize>> = vec![vec![]; nj];
    // mundo de reposo (padre antes que hijo no está garantizado: resolver con recursión acotada)
    let local: Vec<Mat4> = g
        .joints
        .iter()
        .map(|j| {
            let q = Quat::from_xyzw(j.quat_xyzw[0], j.quat_xyzw[1], j.quat_xyzw[2], j.quat_xyzw[3]);
            let q = if q.length_squared() > 0.0 { q.normalize() } else { Quat::IDENTITY };
            Mat4::from_scale_rotation_translation(Vec3::from(j.scale), q, Vec3::from(j.trans))
        })
        .collect();
    let mut world: Vec<Option<Mat4>> = vec![None; nj];
    fn resolve(i: usize, g: &Geom, local: &[Mat4], world: &mut Vec<Option<Mat4>>, depth: usize) -> Mat4 {
        if let Some(w) = world[i] {
            return w;
        }
        let w = match g.joints[i].parent {
            Some(p) if (p as usize) < local.len() && p as usize != i && depth < local.len() => resolve(p as usize, g, local, world, depth + 1) * local[i],
            _ => local[i],
        };
        world[i] = Some(w);
        w
    }
    for i in 0..nj {
        resolve(i, g, &local, &mut world, 0);
    }
    for (i, j) in g.joints.iter().enumerate() {
        match j.parent {
            Some(p) if (p as usize) < nj && p as usize != i => children[p as usize].push(i),
            _ => root_nodes.push(i),
        }
    }
    for (i, j) in g.joints.iter().enumerate() {
        let mut n = json!({"name": format!("j{i}_{:08x}", j.hash), "translation": j.trans, "rotation": j.quat_xyzw, "scale": j.scale});
        if !children[i].is_empty() {
            n["children"] = json!(children[i]);
        }
        nodes.push(n);
    }
    let skin = (nj > 0).then(|| {
        let ibm: Vec<u8> = world.iter().flat_map(|w| f32s(w.unwrap().inverse().to_cols_array().into_iter())).collect();
        let a = bin.acc(&ibm, None, 5126, nj, "MAT4", None);
        json!({"inverseBindMatrices": a, "joints": (0..nj).collect::<Vec<_>>(), "skeleton": root_nodes[0], "name": format!("{name}_skel")})
    });

    // materiales
    let mut images: Vec<Value> = Vec::new();
    let mut textures: Vec<Value> = Vec::new();
    let mut tex_idx: BTreeMap<String, usize> = BTreeMap::new();
    let mut linked: Vec<String> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    for (mi, m) in g.materials.iter().enumerate() {
        let mut tex = |slot: u16| -> Option<Value> {
            let n = g.texture(mi as u32, slot)?.to_lowercase();
            let ti = match tex_idx.get(&n) {
                Some(&t) => t,
                None => {
                    let uri = tex_uri(&n)?;
                    images.push(json!({"uri": uri, "name": n}));
                    textures.push(json!({"source": images.len() - 1, "name": n}));
                    linked.push(n.clone());
                    tex_idx.insert(n.clone(), textures.len() - 1);
                    textures.len() - 1
                }
            };
            Some(json!({"index": ti}))
        };
        let mut color = [1.0f32; 4];
        let (mut test, mut blend) = (false, false);
        for p in &m.params {
            match (p.id, p.kind) {
                (0x19, _) if p.values.iter().all(|x| x.is_finite()) => color = p.values,
                (0x7c, 100) if p.raw[0] == 1 => test = true,
                (0x7d, 100) if p.raw[0] == 0x302 && (p.raw[1] == 0x303 || p.raw[1] == 1) => blend = true,
                _ => {}
            }
        }
        let mut pbr = json!({"baseColorFactor": color, "metallicFactor": 0.0, "roughnessFactor": 1.0});
        if let Some(t) = tex(SLOT_COLOR) {
            pbr["baseColorTexture"] = t;
        }
        if let Some(t) = tex(SLOT_PBR_MASK) {
            pbr["metallicRoughnessTexture"] = t; // canales G/B como glTF, según docs del motor
            pbr["metallicFactor"] = 1.0.into();
        }
        let mut mat = json!({"name": m.name, "pbrMetallicRoughness": pbr, "doubleSided": true});
        if let Some(t) = tex(SLOT_NORMAL) {
            mat["normalTexture"] = t;
        }
        if let Some(t) = tex(SLOT_EMISSIVE) {
            mat["emissiveTexture"] = t;
            mat["emissiveFactor"] = json!([1.0, 1.0, 1.0]);
        }
        if blend {
            mat["alphaMode"] = "BLEND".into();
        } else if test {
            mat["alphaMode"] = "MASK".into();
            mat["alphaCutoff"] = 0.5.into();
        }
        materials.push(mat);
    }

    // mallas
    let mut meshes: Vec<Value> = Vec::new();
    let mut tris_total = 0;
    for (mi, m) in g.meshes.iter().enumerate() {
        let verts = decode_vertices(g, m);
        let mut idx = strip_to_list(&g.indices(m));
        idx.retain(|&i| (i as usize) < verts.len());
        idx.truncate(idx.len() / 3 * 3);
        if verts.is_empty() || idx.is_empty() {
            continue;
        }
        // orientación: las caras deben ser antihorarias vistas desde fuera (normal de vértice)
        let (mut agree, mut total) = (0i64, 0i64);
        for t in idx.chunks(3) {
            let p = |k: usize| Vec3::from(verts[t[k] as usize].pos);
            let fnorm = (p(1) - p(0)).cross(p(2) - p(0));
            let vn: Vec3 = (0..3).map(|k| Vec3::from(verts[t[k] as usize].normal)).sum();
            if vn.length_squared() > 0.0 && fnorm.length_squared() > 0.0 {
                total += 1;
                agree += (fnorm.dot(vn) > 0.0) as i64;
            }
        }
        if total > 0 && agree * 2 < total {
            for t in idx.chunks_mut(3) {
                t.swap(1, 2);
            }
        }
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in &verts {
            for k in 0..3 {
                lo[k] = lo[k].min(v.pos[k]);
                hi[k] = hi[k].max(v.pos[k]);
            }
        }
        let n = verts.len();
        let mut attrs = json!({});
        attrs["POSITION"] = bin.acc(&f32s(verts.iter().flat_map(|v| v.pos)), Some(34962), 5126, n, "VEC3", Some((lo, hi))).into();
        if m.attrs.iter().any(|a| a.semantic == 2) {
            attrs["NORMAL"] = bin.acc(&f32s(verts.iter().flat_map(|v| v.normal)), Some(34962), 5126, n, "VEC3", None).into();
        }
        if m.attrs.iter().any(|a| a.semantic == 5) {
            attrs["TEXCOORD_0"] = bin.acc(&f32s(verts.iter().flat_map(|v| v.uv)), Some(34962), 5126, n, "VEC2", None).into();
        }
        let use_skin = nj > 0 && !m.palette.is_empty();
        if use_skin {
            let skinned = is_skinned(m);
            let pal = |b: u8| m.palette.get(b as usize).copied().unwrap_or(m.palette[0]).min(nj as u32 - 1) as u16;
            let mut jb = Vec::new();
            let mut wv = Vec::new();
            for v in &verts {
                if skinned {
                    for k in 0..4 {
                        jb.extend(if v.weights[k] > 0.0 { pal(v.bones[k]) } else { 0 }.to_le_bytes());
                    }
                    wv.extend(v.weights);
                } else {
                    jb.extend(pal(0).to_le_bytes());
                    jb.extend([0u8; 6]);
                    wv.extend([1.0, 0.0, 0.0, 0.0]);
                }
            }
            attrs["JOINTS_0"] = bin.acc(&jb, Some(34962), 5123, n, "VEC4", None).into();
            attrs["WEIGHTS_0"] = bin.acc(&f32s(wv.into_iter()), Some(34962), 5126, n, "VEC4", None).into();
        }
        let ib: Vec<u8> = idx.iter().flat_map(|i| i.to_le_bytes()).collect();
        let ia = bin.acc(&ib, Some(34963), 5125, idx.len(), "SCALAR", None);
        let mut prim = json!({"attributes": attrs, "indices": ia, "mode": 4});
        if (m.material as usize) < materials.len() {
            prim["material"] = m.material.into();
        }
        tris_total += idx.len() / 3;
        let mname = g.materials.get(m.material as usize).map_or("mesh", |x| x.name.as_str());
        meshes.push(json!({"name": format!("m{mi}_{mname}"), "primitives": [prim], "_skin": use_skin}));
    }
    let mut scene_nodes = root_nodes.clone();
    for (k, mesh) in meshes.iter_mut().enumerate() {
        let use_skin = mesh["_skin"].as_bool().unwrap_or(false);
        mesh.as_object_mut().unwrap().remove("_skin");
        let mut n = json!({"name": mesh["name"], "mesh": k});
        if use_skin && skin.is_some() {
            n["skin"] = 0.into();
        }
        nodes.push(n);
        scene_nodes.push(nodes.len() - 1);
    }
    let mut doc = json!({
        "asset": {"version": "2.0", "generator": "texport/geomexport (uso privado local)"},
        "scene": 0, "scenes": [{"name": name, "nodes": scene_nodes}],
        "nodes": nodes, "meshes": meshes, "materials": materials,
        "buffers": [{"byteLength": bin.data.len()}], "bufferViews": bin.views, "accessors": bin.accessors,
    });
    if let Some(s) = skin {
        doc["skins"] = json!([s]);
    }
    if !images.is_empty() {
        doc["images"] = images.into();
        doc["textures"] = textures.into();
    }
    // contenedor GLB
    let mut js = serde_json::to_vec(&doc).unwrap();
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let mut b = bin.data;
    while b.len() % 4 != 0 {
        b.push(0);
    }
    let total = 12 + 8 + js.len() + 8 + b.len();
    let mut out = Vec::with_capacity(total);
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((js.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(&js);
    out.extend((b.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(&b);
    (out, Report { meshes: doc["meshes"].as_array().unwrap().len(), tris: tris_total, joints: nj, textures: linked })
}
