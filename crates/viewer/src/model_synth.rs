//! Modelos glTF/OBJ sintéticos generados por código (sin ficheros ni datos de ningún juego).
//!
//! Sirven para las pruebas del visor de modelos y para producir muestras de captura: una columna con piel de dos huesos,
//! dos clips de animación, textura 8x8, un nodo de colisión `COL_box` y una caja rígida ([`skinned_column`]); una variante
//! más alta y densa para comparar A/B ([`skinned_column_v2`]); y un modelo con defectos a propósito ([`defective`]).
//! Todo se escribe a mano en JSON + binario GLB (sin dependencias), equivalente a `tools/make_gltf.py`.

/// CRC-32 (IEEE) para los trozos PNG.
fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// PNG RGBA de `w`x`h` con bloques deflate sin comprimir (suficiente para pruebas).
pub fn png_rgba(w: u32, h: u32, px: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0u8);
        for x in 0..w {
            raw.extend_from_slice(&px(x, y));
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        z.push(chunks.peek().is_none() as u8);
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |t: &[u8; 4], d: &[u8]| {
        out.extend_from_slice(&(d.len() as u32).to_be_bytes());
        let mut td = t.to_vec();
        td.extend_from_slice(d);
        out.extend_from_slice(&td);
        out.extend_from_slice(&crc32(&td).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

/// Constructor de buffer binario con vistas y accesores.
#[derive(Default)]
struct Bin {
    data: Vec<u8>,
    views: Vec<String>,
    accs: Vec<String>,
}

impl Bin {
    fn view(&mut self, raw: &[u8]) -> usize {
        while self.data.len() % 4 != 0 {
            self.data.push(0);
        }
        self.views.push(format!("{{\"buffer\":0,\"byteOffset\":{},\"byteLength\":{}}}", self.data.len(), raw.len()));
        self.data.extend_from_slice(raw);
        self.views.len() - 1
    }
    fn acc(&mut self, raw: &[u8], ctype: u32, count: usize, ty: &str, extra: &str) -> usize {
        let v = self.view(raw);
        self.accs.push(format!("{{\"bufferView\":{v},\"componentType\":{ctype},\"count\":{count},\"type\":\"{ty}\"{extra}}}"));
        self.accs.len() - 1
    }
    fn f32s(&mut self, d: &[f32], count: usize, ty: &str, extra: &str) -> usize {
        let raw: Vec<u8> = d.iter().flat_map(|x| x.to_le_bytes()).collect();
        self.acc(&raw, 5126, count, ty, extra)
    }
    fn positions(&mut self, p: &[[f32; 3]]) -> usize {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in p {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
        let flat: Vec<f32> = p.iter().flatten().copied().collect();
        self.f32s(&flat, p.len(), "VEC3", &format!(",\"min\":[{},{},{}],\"max\":[{},{},{}]", lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]))
    }
    fn vec3(&mut self, p: &[[f32; 3]]) -> usize {
        let flat: Vec<f32> = p.iter().flatten().copied().collect();
        self.f32s(&flat, p.len(), "VEC3", "")
    }
    fn vec2(&mut self, p: &[[f32; 2]]) -> usize {
        let flat: Vec<f32> = p.iter().flatten().copied().collect();
        self.f32s(&flat, p.len(), "VEC2", "")
    }
    fn vec4(&mut self, p: &[[f32; 4]]) -> usize {
        let flat: Vec<f32> = p.iter().flatten().copied().collect();
        self.f32s(&flat, p.len(), "VEC4", "")
    }
    fn scalars(&mut self, p: &[f32]) -> usize {
        let (lo, hi) = (p.iter().cloned().fold(f32::MAX, f32::min), p.iter().cloned().fold(f32::MIN, f32::max));
        self.f32s(p, p.len(), "SCALAR", &format!(",\"min\":[{lo}],\"max\":[{hi}]"))
    }
    fn joints(&mut self, j: &[[u16; 4]]) -> usize {
        let raw: Vec<u8> = j.iter().flatten().flat_map(|x| x.to_le_bytes()).collect();
        self.acc(&raw, 5123, j.len(), "VEC4", "")
    }
    fn indices(&mut self, i: &[u32]) -> usize {
        let raw: Vec<u8> = i.iter().flat_map(|x| x.to_le_bytes()).collect();
        self.acc(&raw, 5125, i.len(), "SCALAR", "")
    }
    fn mats(&mut self, m: &[[f32; 16]]) -> usize {
        let flat: Vec<f32> = m.iter().flatten().copied().collect();
        self.f32s(&flat, m.len(), "MAT4", "")
    }
}

fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
    let mut js = json.as_bytes().to_vec();
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let mut bn = bin.to_vec();
    while bn.len() % 4 != 0 {
        bn.push(0);
    }
    let total = 12 + 8 + js.len() + 8 + bn.len();
    let mut o = Vec::with_capacity(total);
    o.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    o.extend_from_slice(&2u32.to_le_bytes());
    o.extend_from_slice(&(total as u32).to_le_bytes());
    o.extend_from_slice(&(js.len() as u32).to_le_bytes());
    o.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    o.extend_from_slice(&js);
    o.extend_from_slice(&(bn.len() as u32).to_le_bytes());
    o.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    o.extend_from_slice(&bn);
    o
}

/// Caja de semiejes `h` con 24 vértices (normales planas, UV por cara).
fn box_geometry(h: [f32; 3]) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>) {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([0., 0., 1.], [[-1., -1., 1.], [1., -1., 1.], [1., 1., 1.], [-1., 1., 1.]]),
        ([0., 0., -1.], [[1., -1., -1.], [-1., -1., -1.], [-1., 1., -1.], [1., 1., -1.]]),
        ([1., 0., 0.], [[1., -1., 1.], [1., -1., -1.], [1., 1., -1.], [1., 1., 1.]]),
        ([-1., 0., 0.], [[-1., -1., -1.], [-1., -1., 1.], [-1., 1., 1.], [-1., 1., -1.]]),
        ([0., 1., 0.], [[-1., 1., 1.], [1., 1., 1.], [1., 1., -1.], [-1., 1., -1.]]),
        ([0., -1., 0.], [[-1., -1., -1.], [1., -1., -1.], [1., -1., 1.], [-1., -1., 1.]]),
    ];
    let (mut p, mut n, mut uv, mut idx) = (vec![], vec![], vec![], vec![]);
    for (nm, cs) in faces {
        let b = p.len() as u32;
        for (k, c) in cs.iter().enumerate() {
            p.push([c[0] * h[0], c[1] * h[1], c[2] * h[2]]);
            n.push(nm);
            uv.push([[0., 1.], [1., 1.], [1., 0.], [0., 0.]][k]);
        }
        idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    (p, n, uv, idx)
}

/// Parámetros de la columna con piel.
struct Column {
    rings: usize,
    height: f32,
    textured: bool,
}

fn column(c: Column) -> Vec<u8> {
    let mut b = Bin::default();
    // columna: anillos de 4 vértices; el peso del hueso 1 sube de 0 a 1 entre y=0.75 y y=1.25
    let (mut pos, mut nrm, mut uv, mut jt, mut wt, mut idx) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    for r in 0..c.rings {
        let y = c.height * r as f32 / (c.rings - 1) as f32;
        let w1 = ((y - 0.75) / 0.5).clamp(0.0, 1.0);
        for (k, (sx, sz)) in [(-1.0f32, -1.0f32), (1., -1.), (1., 1.), (-1., 1.)].into_iter().enumerate() {
            pos.push([sx * 0.25, y, sz * 0.25]);
            let l = 2.0f32.sqrt();
            nrm.push([sx / l, 0.0, sz / l]);
            uv.push([k as f32 / 4.0, y / c.height]);
            jt.push([0u16, 1, 0, 0]);
            wt.push([1.0 - w1, w1, 0.0, 0.0]);
        }
    }
    for r in 0..c.rings - 1 {
        for k in 0..4u32 {
            let (a, bb) = ((r * 4) as u32 + k, (r * 4) as u32 + (k + 1) % 4);
            let (c2, d) = (a + 4, bb + 4);
            idx.extend_from_slice(&[a, bb, d, a, d, c2]);
        }
    }
    let (ap, an, au, aj, aw, ai) = (b.positions(&pos), b.vec3(&nrm), b.vec2(&uv), b.joints(&jt), b.vec4(&wt), b.indices(&idx));
    let (bp, bn, bu, bi) = {
        let (p, n, u, i) = box_geometry([0.5, 0.5, 0.5]);
        (b.positions(&p), b.vec3(&n), b.vec2(&u), b.indices(&i))
    };
    let ibm = b.mats(&[[1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.], [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., -1., 0., 1.]]);
    // clips: Bend (J1 gira en Z, 2 s) y Twist (J0 gira en Y, 1 s)
    let s = (std::f32::consts::FRAC_PI_4 / 2.0).sin();
    let co = (std::f32::consts::FRAC_PI_4 / 2.0).cos();
    let t_bend = b.scalars(&[0.0, 1.0, 2.0]);
    let v_bend = b.vec4(&[[0., 0., 0., 1.], [0., 0., s, co], [0., 0., 0., 1.]]);
    let t_tw = b.scalars(&[0.0, 0.5, 1.0]);
    let (s2, c2) = ((std::f32::consts::FRAC_PI_2 / 2.0).sin(), (std::f32::consts::FRAC_PI_2 / 2.0).cos());
    let v_tw = b.vec4(&[[0., 0., 0., 1.], [0., s2, 0., c2], [0., 0., 0., 1.]]);
    let png = png_rgba(8, 8, |x, y| if (x / 2 + y / 2) % 2 == 0 { [235, 200, 150, 255] } else { [150, 90, 60, 255] });
    let img_view = b.view(&png);
    let tex = if c.textured { ",\"pbrMetallicRoughness\":{\"baseColorTexture\":{\"index\":0},\"baseColorFactor\":[1,1,1,1],\"metallicFactor\":0.0,\"roughnessFactor\":0.6}" } else { ",\"pbrMetallicRoughness\":{\"baseColorFactor\":[0.85,0.45,0.35,1],\"metallicFactor\":0.0,\"roughnessFactor\":0.5}" };
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0,1,3,4]}}],\
\"nodes\":[{{\"name\":\"Column\",\"mesh\":0,\"skin\":0}},{{\"name\":\"J0\",\"children\":[2]}},{{\"name\":\"J1\",\"translation\":[0,1,0]}},\
{{\"name\":\"COL_box\",\"mesh\":1,\"translation\":[1.5,0.5,0]}},{{\"name\":\"Prop\",\"mesh\":1,\"translation\":[-1.5,0.5,0]}}],\
\"meshes\":[{{\"name\":\"ColumnMesh\",\"primitives\":[{{\"attributes\":{{\"POSITION\":{ap},\"NORMAL\":{an},\"TEXCOORD_0\":{au},\"JOINTS_0\":{aj},\"WEIGHTS_0\":{aw}}},\"indices\":{ai},\"material\":0}}]}},\
{{\"name\":\"BoxMesh\",\"primitives\":[{{\"attributes\":{{\"POSITION\":{bp},\"NORMAL\":{bn},\"TEXCOORD_0\":{bu}}},\"indices\":{bi},\"material\":1}}]}}],\
\"materials\":[{{\"name\":\"Skin\"{tex}}},{{\"name\":\"PropBlue\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[0.3,0.5,0.9,1],\"metallicFactor\":0.2,\"roughnessFactor\":0.4}}}}],\
\"textures\":[{{\"source\":0}}],\"images\":[{{\"name\":\"checker\",\"bufferView\":{img_view},\"mimeType\":\"image/png\"}}],\
\"skins\":[{{\"name\":\"Rig\",\"joints\":[1,2],\"inverseBindMatrices\":{ibm},\"skeleton\":1}}],\
\"animations\":[{{\"name\":\"Bend\",\"samplers\":[{{\"input\":{t_bend},\"output\":{v_bend},\"interpolation\":\"LINEAR\"}}],\"channels\":[{{\"sampler\":0,\"target\":{{\"node\":2,\"path\":\"rotation\"}}}}]}},\
{{\"name\":\"Twist\",\"samplers\":[{{\"input\":{t_tw},\"output\":{v_tw},\"interpolation\":\"LINEAR\"}}],\"channels\":[{{\"sampler\":0,\"target\":{{\"node\":1,\"path\":\"rotation\"}}}}]}}],\
\"accessors\":[{accs}],\"bufferViews\":[{views}],\"buffers\":[{{\"byteLength\":{len}}}]}}",
        accs = b.accs.join(","),
        views = b.views.join(","),
        len = b.data.len()
    );
    glb(&json, &b.data)
}

/// Columna con piel de 2 huesos, 2 clips (`Bend` 2 s, `Twist` 1 s), textura 8x8, `COL_box` y una caja rígida `Prop`.
pub fn skinned_column() -> Vec<u8> {
    column(Column { rings: 9, height: 2.0, textured: true })
}

/// Variante para comparar A/B: más alta (2,5 m), más densa (17 anillos) y sin textura.
pub fn skinned_column_v2() -> Vec<u8> {
    column(Column { rings: 17, height: 2.5, textured: false })
}

/// Modelo con defectos a propósito: UV fuera de [0,1], normal nula, triángulo degenerado y pesos que no suman 1.
pub fn defective() -> Vec<u8> {
    let mut b = Bin::default();
    let pos = [[0., 0., 0.], [1., 0., 0.], [2., 0., 0.], [0., 1., 0.]];
    let nrm = [[0., 0., 0.], [0., 0., 1.], [0., 0., 1.], [0., 0., 1.]];
    let uv = [[0., 0.], [2.0, 0.5], [0.5, 0.5], [0., 1.]];
    let jt = [[0u16; 4]; 4];
    let wt = [[0.5, 0., 0., 0.], [1., 0., 0., 0.], [1., 0., 0., 0.], [1., 0., 0., 0.]];
    let (ap, an, au, aj, aw, ai) = (b.positions(&pos), b.vec3(&nrm), b.vec2(&uv), b.joints(&jt), b.vec4(&wt), b.indices(&[0, 1, 3, 0, 1, 2]));
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"Roto\",\"mesh\":0}}],\
\"meshes\":[{{\"name\":\"Roto\",\"primitives\":[{{\"attributes\":{{\"POSITION\":{ap},\"NORMAL\":{an},\"TEXCOORD_0\":{au},\"JOINTS_0\":{aj},\"WEIGHTS_0\":{aw}}},\"indices\":{ai}}}]}}],\
\"accessors\":[{accs}],\"bufferViews\":[{views}],\"buffers\":[{{\"byteLength\":{len}}}]}}",
        accs = b.accs.join(","),
        views = b.views.join(","),
        len = b.data.len()
    );
    glb(&json, &b.data)
}

/// Pirámide en OBJ (texto) para probar la carga de `.obj`.
pub fn obj_pyramid() -> String {
    "o piramide\nv -1 0 -1\nv 1 0 -1\nv 1 0 1\nv -1 0 1\nv 0 1.5 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvt 0.5 0.5\n\
f 1/1 2/2 5/5\nf 2/2 3/3 5/5\nf 3/3 4/4 5/5\nf 4/4 1/1 5/5\nf 1/1 4/4 3/3 2/2\n"
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Con `ENGINE_VIEWER_SAMPLES=dir` deja las muestras en `dir` (para capturas a mano); sin ella solo comprueba la escritura.
    #[test]
    fn escribe_muestras() {
        let d = std::env::var("ENGINE_VIEWER_SAMPLES").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir().join(format!("viewer_synth_{}", std::process::id())));
        let files = write_samples(&d).unwrap();
        assert_eq!(files.len(), 4);
        assert!(files.iter().all(|f| std::fs::metadata(f).unwrap().len() > 100));
        if std::env::var("ENGINE_VIEWER_SAMPLES").is_err() {
            let _ = std::fs::remove_dir_all(d);
        }
    }
    #[test]
    fn crc_conocido() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
    #[test]
    fn los_glb_se_cargan() {
        for g in [skinned_column(), skinned_column_v2(), defective()] {
            let s = gltf::Gltf::from_slice(&g, None).unwrap();
            assert!(!s.meshes.is_empty());
        }
        let s = gltf::Gltf::from_slice(&skinned_column(), None).unwrap();
        assert_eq!((s.skins.len(), s.animations.len(), s.images.len()), (1, 2, 1));
        assert!((s.animations[0].duration - 2.0).abs() < 1e-6);
    }
}

/// Escribe las muestras sintéticas en `dir` (`columna.glb`, `columna_v2.glb`, `roto.glb`, `piramide.obj`) y devuelve sus rutas.
pub fn write_samples(dir: &std::path::Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let files: [(&str, Vec<u8>); 4] = [("columna.glb", skinned_column()), ("columna_v2.glb", skinned_column_v2()), ("roto.glb", defective()), ("piramide.obj", obj_pyramid().into_bytes())];
    let mut out = Vec::new();
    for (n, b) in files {
        let p = dir.join(n);
        std::fs::write(&p, b)?;
        out.push(p);
    }
    Ok(out)
}
