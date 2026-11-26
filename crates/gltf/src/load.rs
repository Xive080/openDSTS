//! Análisis de glTF/GLB a [`Scene`].
use crate::math::{self, Mat4};
use crate::*;
use base64::Engine;
use serde_json::Value;
use std::path::Path;

fn inv(msg: impl Into<String>) -> Error {
    Error::Invalid(msg.into())
}

struct Doc<'a> {
    j: Value,
    buffers: Vec<Vec<u8>>,
    base: Option<&'a Path>,
}

fn f32s<const N: usize>(v: Option<&Value>, def: [f32; N]) -> [f32; N] {
    let mut r = def;
    if let Some(a) = v.and_then(|v| v.as_array()) {
        if a.len() == N {
            for (o, x) in r.iter_mut().zip(a) {
                *o = x.as_f64().unwrap_or(0.0) as f32;
            }
        }
    }
    r
}
fn idx(v: Option<&Value>) -> Option<usize> {
    v.and_then(|v| v.as_u64()).map(|x| x as usize)
}
fn name_of(v: &Value) -> String {
    v.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Doc<'_> {
    fn arr(&self, key: &str) -> &[Value] {
        self.j.get(key).and_then(|v| v.as_array()).map(|v| v.as_slice()).unwrap_or(&[])
    }

    fn uri_bytes(&self, uri: &str) -> Result<Vec<u8>> {
        if let Some(rest) = uri.strip_prefix("data:") {
            let (_, data) = rest.split_once(";base64,").ok_or_else(|| inv("data-URI sin base64"))?;
            return base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|e| inv(format!("base64: {e}")));
        }
        let base = self.base.ok_or_else(|| inv(format!("URI externa sin directorio base: {uri}")))?;
        Ok(std::fs::read(base.join(percent_decode(uri)))?)
    }

    /// Bytes de un bufferView: (datos, stride explícito).
    fn view(&self, i: usize) -> Result<(&[u8], Option<usize>)> {
        let v = self.arr("bufferViews").get(i).ok_or_else(|| inv(format!("bufferView {i}")))?;
        let b = idx(v.get("buffer")).ok_or_else(|| inv("bufferView sin buffer"))?;
        let buf = self.buffers.get(b).ok_or_else(|| inv(format!("buffer {b}")))?;
        let off = idx(v.get("byteOffset")).unwrap_or(0);
        let len = idx(v.get("byteLength")).ok_or_else(|| inv("bufferView sin byteLength"))?;
        let data = buf.get(off..off + len).ok_or_else(|| inv("bufferView fuera del buffer"))?;
        Ok((data, idx(v.get("byteStride")).filter(|s| *s > 0)))
    }

    /// Lee un accessor como f64 plano. Devuelve (valores, componentes, cuenta).
    /// Los enteros normalizados se convierten a 0..1 / -1..1.
    fn accessor(&self, i: usize) -> Result<(Vec<f64>, usize, usize)> {
        let a = self.arr("accessors").get(i).ok_or_else(|| inv(format!("accessor {i}")))?;
        if a.get("sparse").is_some() {
            return Err(Error::Unsupported("accessor sparse".into()));
        }
        let count = idx(a.get("count")).ok_or_else(|| inv("accessor sin count"))?;
        let ncomp = match a.get("type").and_then(|t| t.as_str()).unwrap_or("") {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" | "MAT2" => 4,
            "MAT3" => 9,
            "MAT4" => 16,
            t => return Err(inv(format!("tipo de accessor {t}"))),
        };
        let ct = idx(a.get("componentType")).unwrap_or(0);
        let csize = match ct {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Err(inv(format!("componentType {ct}"))),
        };
        let norm = a.get("normalized").and_then(|n| n.as_bool()).unwrap_or(false);
        let Some(bv) = idx(a.get("bufferView")) else {
            return Ok((vec![0.0; count * ncomp], ncomp, count));
        };
        let (data, stride) = self.view(bv)?;
        let aoff = idx(a.get("byteOffset")).unwrap_or(0);
        let elem = ncomp * csize;
        let stride = stride.unwrap_or(elem);
        let mut out = Vec::with_capacity(count * ncomp);
        for e in 0..count {
            for c in 0..ncomp {
                let o = aoff + e * stride + c * csize;
                let b = data.get(o..o + csize).ok_or_else(|| inv("accessor fuera del bufferView"))?;
                let v = match ct {
                    5120 => {
                        let x = b[0] as i8 as f64;
                        if norm { (x / 127.0).max(-1.0) } else { x }
                    }
                    5121 => {
                        let x = b[0] as f64;
                        if norm { x / 255.0 } else { x }
                    }
                    5122 => {
                        let x = i16::from_le_bytes([b[0], b[1]]) as f64;
                        if norm { (x / 32767.0).max(-1.0) } else { x }
                    }
                    5123 => {
                        let x = u16::from_le_bytes([b[0], b[1]]) as f64;
                        if norm { x / 65535.0 } else { x }
                    }
                    5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
                    _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
                };
                out.push(v);
            }
        }
        Ok((out, ncomp, count))
    }

    fn vecn<const N: usize>(&self, i: usize) -> Result<Vec<[f32; N]>> {
        let (v, n, _) = self.accessor(i)?;
        if n != N {
            return Err(inv(format!("accessor {i}: se esperaban {N} componentes y hay {n}")));
        }
        Ok(v.chunks_exact(N).map(|c| std::array::from_fn(|k| c[k] as f32)).collect())
    }

    fn primitive(&self, p: &Value) -> Result<Option<Primitive>> {
        let mode = idx(p.get("mode")).unwrap_or(4);
        if mode < 4 {
            return Ok(None); // puntos / líneas: se ignoran
        }
        let at = p.get("attributes").ok_or_else(|| inv("primitiva sin attributes"))?;
        let get = |k: &str| idx(at.get(k));
        let mut pr = Primitive {
            positions: self.vecn::<3>(get("POSITION").ok_or_else(|| inv("falta POSITION"))?)?,
            material: idx(p.get("material")),
            ..Default::default()
        };
        let n = pr.positions.len();
        if let Some(a) = get("NORMAL") {
            pr.normals = self.vecn::<3>(a)?;
        }
        if let Some(a) = get("TANGENT") {
            pr.tangents = self.vecn::<4>(a)?;
        }
        if let Some(a) = get("TEXCOORD_0") {
            pr.uv0 = self.vecn::<2>(a)?;
        }
        if let Some(a) = get("COLOR_0") {
            let (v, nc, _) = self.accessor(a)?;
            pr.colors = v.chunks_exact(nc).map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, if nc == 4 { c[3] as f32 } else { 1.0 }]).collect();
        }
        if let (Some(j), Some(w)) = (get("JOINTS_0"), get("WEIGHTS_0")) {
            let (jv, _, _) = self.accessor(j)?;
            pr.joints = jv.chunks_exact(4).map(|c| [c[0] as u16, c[1] as u16, c[2] as u16, c[3] as u16]).collect();
            pr.weights = self.vecn::<4>(w)?;
        }
        for (what, len) in [("normales", pr.normals.len()), ("tangentes", pr.tangents.len()), ("uv0", pr.uv0.len()), ("colores", pr.colors.len()), ("joints", pr.joints.len()), ("weights", pr.weights.len())] {
            if len != 0 && len != n {
                return Err(inv(format!("{what}: {len} elementos, posiciones: {n}")));
            }
        }
        let raw: Vec<u32> = match idx(p.get("indices")) {
            Some(a) => self.accessor(a)?.0.into_iter().map(|x| x as u32).collect(),
            None => (0..n as u32).collect(),
        };
        if raw.iter().any(|&i| i as usize >= n) {
            return Err(inv("índice fuera de rango"));
        }
        pr.indices = match mode {
            4 => raw.chunks_exact(3).flatten().copied().collect(),
            5 => (0..raw.len().saturating_sub(2))
                .flat_map(|i| if i % 2 == 0 { [raw[i], raw[i + 1], raw[i + 2]] } else { [raw[i + 1], raw[i], raw[i + 2]] })
                .collect(),
            6 => (1..raw.len().saturating_sub(1)).flat_map(|i| [raw[0], raw[i], raw[i + 1]]).collect(),
            m => return Err(inv(format!("mode {m}"))),
        };
        if pr.normals.is_empty() {
            pr.normals = smooth_normals(&pr.positions, &pr.indices);
        }
        Ok(Some(pr))
    }

    fn image(&self, v: &Value) -> Result<Image> {
        let bytes = if let Some(u) = v.get("uri").and_then(|u| u.as_str()) {
            self.uri_bytes(u)?
        } else if let Some(bv) = idx(v.get("bufferView")) {
            self.view(bv)?.0.to_vec()
        } else {
            return Err(inv("imagen sin uri ni bufferView"));
        };
        let img = image::load_from_memory(&bytes).map_err(|e| Error::Image(e.to_string()))?.to_rgba8();
        Ok(Image { name: name_of(v), width: img.width(), height: img.height(), rgba8: img.into_raw(), srgb: false })
    }
}

/// Normales suaves por acumulación de normales de cara (si el archivo no las trae).
fn smooth_normals(p: &[[f32; 3]], ind: &[u32]) -> Vec<[f32; 3]> {
    let mut n = vec![[0.0f32; 3]; p.len()];
    for t in ind.chunks_exact(3) {
        let [a, b, c] = [p[t[0] as usize], p[t[1] as usize], p[t[2] as usize]];
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let f = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for &i in t {
            for k in 0..3 {
                n[i as usize][k] += f[k];
            }
        }
    }
    for v in &mut n {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        *v = if l > 0.0 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 1.0, 0.0] };
    }
    n
}

pub(crate) fn parse(bytes: &[u8], base: Option<&Path>) -> Result<Scene> {
    let (json_bytes, mut bin): (&[u8], Option<Vec<u8>>) = if bytes.starts_with(b"glTF") {
        let u32at = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(|| inv("GLB truncado"));
        if u32at(4)? != 2 {
            return Err(Error::Unsupported("versión GLB distinta de 2".into()));
        }
        let total = u32at(8)?.min(bytes.len());
        let (mut o, mut json, mut bin) = (12, None, None);
        while o + 8 <= total {
            let len = u32at(o)?;
            let ty = u32at(o + 4)?;
            let data = bytes.get(o + 8..o + 8 + len).ok_or_else(|| inv("chunk GLB truncado"))?;
            match ty {
                0x4E4F534A => json = Some(data),
                0x004E4942 if bin.is_none() => bin = Some(data.to_vec()),
                _ => {}
            }
            o += 8 + ((len + 3) & !3);
        }
        (json.ok_or_else(|| inv("GLB sin chunk JSON"))?, bin)
    } else {
        (bytes, None)
    };
    let j: Value = serde_json::from_slice(json_bytes)?;
    let mut doc = Doc { j, buffers: Vec::new(), base };
    let mut buffers = Vec::new();
    for b in doc.arr("buffers") {
        buffers.push(match b.get("uri").and_then(|u| u.as_str()) {
            Some(u) => doc.uri_bytes(u)?,
            None => bin.take().ok_or_else(|| inv("buffer sin uri y sin chunk BIN"))?,
        });
    }
    doc.buffers = buffers;

    // Materiales
    let tex_img = |t: Option<&Value>| -> Option<usize> {
        let i = idx(t?.get("index"))?;
        idx(doc.arr("textures").get(i)?.get("source"))
    };
    let mut materials = Vec::new();
    for m in doc.arr("materials") {
        let pbr = m.get("pbrMetallicRoughness");
        let g = |k: &str| pbr.and_then(|p| p.get(k));
        let strength = m.pointer("/extensions/KHR_materials_emissive_strength/emissiveStrength").and_then(|s| s.as_f64()).unwrap_or(1.0) as f32;
        let mut emi = f32s(m.get("emissiveFactor"), [0.0; 3]);
        emi.iter_mut().for_each(|e| *e *= strength);
        materials.push(Material {
            name: name_of(m),
            base_color_factor: f32s(g("baseColorFactor"), [1.0; 4]),
            base_color_tex: tex_img(g("baseColorTexture")),
            metallic: g("metallicFactor").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
            roughness: g("roughnessFactor").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
            metallic_roughness_tex: tex_img(g("metallicRoughnessTexture")),
            normal_tex: tex_img(m.get("normalTexture")),
            normal_scale: m.pointer("/normalTexture/scale").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
            occlusion_tex: tex_img(m.get("occlusionTexture")),
            emissive_factor: emi,
            emissive_tex: tex_img(m.get("emissiveTexture")),
            alpha_mode: match m.get("alphaMode").and_then(|v| v.as_str()) {
                Some("MASK") => AlphaMode::Mask,
                Some("BLEND") => AlphaMode::Blend,
                _ => AlphaMode::Opaque,
            },
            alpha_cutoff: m.get("alphaCutoff").and_then(|v| v.as_f64()).unwrap_or(0.5) as f32,
            double_sided: m.get("doubleSided").and_then(|v| v.as_bool()).unwrap_or(false),
        });
    }
    let mut images = doc.arr("images").iter().map(|v| doc.image(v)).collect::<Result<Vec<_>>>()?;
    for m in &materials {
        for t in [m.base_color_tex, m.emissive_tex].into_iter().flatten() {
            if let Some(im) = images.get_mut(t) {
                im.srgb = true;
            }
        }
    }
    for m in &materials {
        for t in [m.base_color_tex, m.emissive_tex, m.metallic_roughness_tex, m.normal_tex, m.occlusion_tex].into_iter().flatten() {
            if t >= images.len() {
                return Err(inv(format!("material {}: imagen {t} inexistente", m.name)));
            }
        }
    }

    // Mallas
    let mut meshes = Vec::new();
    for m in doc.arr("meshes") {
        let mut mesh = Mesh { name: name_of(m), primitives: Vec::new() };
        for p in m.get("primitives").and_then(|p| p.as_array()).into_iter().flatten() {
            if let Some(pr) = doc.primitive(p)? {
                if pr.material.is_some_and(|i| i >= materials.len()) {
                    return Err(inv("material de primitiva inexistente"));
                }
                mesh.primitives.push(pr);
            }
        }
        meshes.push(mesh);
    }

    // Nodos
    let jn = doc.arr("nodes");
    let mut nodes: Vec<Node> = jn
        .iter()
        .map(|n| {
            let (trs, local) = match n.get("matrix") {
                Some(_) => {
                    let f = f32s::<16>(n.get("matrix"), [0.0; 16]);
                    (None, std::array::from_fn(|c| std::array::from_fn(|r| f[c * 4 + r])))
                }
                None => {
                    let t = Trs { t: f32s(n.get("translation"), [0.0; 3]), r: f32s(n.get("rotation"), [0.0, 0.0, 0.0, 1.0]), s: f32s(n.get("scale"), [1.0; 3]) };
                    (Some(t), math::from_trs(t.t, t.r, t.s))
                }
            };
            Node {
                name: name_of(n),
                parent: None,
                children: n.get("children").and_then(|c| c.as_array()).map(|c| c.iter().filter_map(|x| idx(Some(x))).collect()).unwrap_or_default(),
                mesh: idx(n.get("mesh")),
                skin: idx(n.get("skin")),
                trs,
                local,
                world: math::IDENTITY,
                extras: n.get("extras").cloned(),
            }
        })
        .collect();
    let n_nodes = nodes.len();
    for i in 0..n_nodes {
        for c in nodes[i].children.clone() {
            if c >= n_nodes || nodes[c].parent.is_some() {
                return Err(inv("jerarquía de nodos inválida"));
            }
            nodes[c].parent = Some(i);
        }
    }
    let scene_roots: Vec<usize> = {
        let si = idx(doc.j.get("scene")).unwrap_or(0);
        match doc.arr("scenes").get(si).and_then(|s| s.get("nodes")).and_then(|n| n.as_array()) {
            Some(a) => a.iter().filter_map(|x| idx(Some(x))).collect(),
            None => (0..n_nodes).filter(|&i| nodes[i].parent.is_none()).collect(),
        }
    };
    // Acumula a mundo (recorrido desde raíces parentless; protege contra ciclos con límite)
    let mut done = vec![false; n_nodes];
    let mut stack: Vec<usize> = (0..n_nodes).filter(|&i| nodes[i].parent.is_none()).collect();
    while let Some(i) = stack.pop() {
        done[i] = true;
        nodes[i].world = match nodes[i].parent {
            Some(p) => math::mul(&nodes[p].world, &nodes[i].local),
            None => nodes[i].local,
        };
        stack.extend(nodes[i].children.iter().copied());
    }
    if done.iter().any(|d| !d) {
        return Err(inv("ciclo en la jerarquía de nodos"));
    }
    if nodes.iter().any(|n| n.mesh.is_some_and(|m| m >= meshes.len())) {
        return Err(inv("nodo con mesh inexistente"));
    }

    // Skins
    let mut skins = Vec::new();
    for s in doc.arr("skins") {
        let joints: Vec<usize> = s.get("joints").and_then(|j| j.as_array()).map(|a| a.iter().filter_map(|x| idx(Some(x))).collect()).unwrap_or_default();
        let inverse_bind = match idx(s.get("inverseBindMatrices")) {
            Some(a) => doc.vecn::<16>(a)?.into_iter().map(|f| std::array::from_fn(|c| std::array::from_fn(|r| f[c * 4 + r]))).collect::<Vec<Mat4>>(),
            None => vec![math::IDENTITY; joints.len()],
        };
        if inverse_bind.len() < joints.len() || joints.iter().any(|&j| j >= n_nodes) {
            return Err(inv("skin inválido"));
        }
        skins.push(Skin { name: name_of(s), joints, inverse_bind, skeleton: idx(s.get("skeleton")) });
    }

    // Animaciones (translation/rotation/scale; los canales `weights` se ignoran)
    let mut animations = Vec::new();
    for a in doc.arr("animations") {
        let samplers = a.get("samplers").and_then(|s| s.as_array()).map(|s| s.as_slice()).unwrap_or(&[]);
        let mut anim = Animation { name: name_of(a), ..Default::default() };
        for c in a.get("channels").and_then(|c| c.as_array()).into_iter().flatten() {
            let path = match c.pointer("/target/path").and_then(|p| p.as_str()) {
                Some("translation") => ChannelPath::Translation,
                Some("rotation") => ChannelPath::Rotation,
                Some("scale") => ChannelPath::Scale,
                _ => continue,
            };
            let node = idx(c.pointer("/target/node")).ok_or_else(|| inv("canal sin nodo"))?;
            let s = samplers.get(idx(c.get("sampler")).unwrap_or(usize::MAX)).ok_or_else(|| inv("sampler inexistente"))?;
            let interp = s.get("interpolation").and_then(|i| i.as_str()).unwrap_or("LINEAR");
            let times: Vec<f32> = doc.accessor(idx(s.get("input")).ok_or_else(|| inv("sampler sin input"))?)?.0.into_iter().map(|x| x as f32).collect();
            let (raw, nc, cnt) = doc.accessor(idx(s.get("output")).ok_or_else(|| inv("sampler sin output"))?)?;
            let want = if path == ChannelPath::Rotation { 4 } else { 3 };
            if nc != want {
                return Err(inv("componentes de salida de animación"));
            }
            let cubic = interp == "CUBICSPLINE";
            // CUBICSPLINE: se conserva solo el valor (tangentes descartadas) y se interpola lineal.
            if cnt != if cubic { times.len() * 3 } else { times.len() } {
                return Err(inv("input/output de animación con distinta cuenta"));
            }
            let values: Vec<[f32; 4]> = (0..times.len())
                .map(|i| {
                    let e = if cubic { i * 3 + 1 } else { i };
                    std::array::from_fn(|k| if k < want { raw[e * want + k] as f32 } else { 0.0 })
                })
                .collect();
            if node >= n_nodes {
                return Err(inv("canal con nodo inexistente"));
            }
            anim.duration = times.iter().copied().fold(anim.duration, f32::max);
            anim.channels.push(Channel { node, path, interpolation: if interp == "STEP" { Interpolation::Step } else { Interpolation::Linear }, times, values });
        }
        animations.push(anim);
    }

    Ok(Scene { nodes, roots: scene_roots, meshes, materials, images, skins, animations, matrices_transposed: false })
}
