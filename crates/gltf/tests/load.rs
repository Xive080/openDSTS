//! Pruebas: fixtures generados por script Python (si existen) y fixtures embebidos.
use base64::Engine;
use gltf::*;
use std::path::PathBuf;

fn dir() -> PathBuf {
    std::env::var("GLTF_TEST_DIR").map(PathBuf::from).unwrap_or_else(|_| "/home/deck/.claude/jobs/05277c64/tmp/gltf".into())
}
fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}
fn nearv(a: &[f32], b: &[f32]) -> bool {
    a.iter().zip(b).all(|(x, y)| near(*x, *y))
}

// ---------- fixtures de archivo (python) ----------
#[test]
fn cubo_glb() {
    let p = dir().join("cube.glb");
    if !p.exists() {
        eprintln!("omitido: falta {p:?} (ejecutar make_gltf.py)");
        return;
    }
    let s = Gltf::load(p).unwrap();
    let pr = &s.meshes[0].primitives[0];
    assert_eq!(pr.positions.len(), 24);
    assert_eq!(pr.indices.len(), 36);
    assert_eq!(pr.normals[0], [0.0, 0.0, 1.0]);
    assert_eq!(pr.positions[0], [-0.5, -0.5, 0.5]);
    assert_eq!(pr.uv0[2], [1.0, 0.0]);
    let m = &s.materials[0];
    assert_eq!((m.metallic, m.roughness, m.alpha_mode, m.double_sided), (0.25, 0.75, AlphaMode::Mask, true));
    assert!(near(m.alpha_cutoff, 0.3));
    assert_eq!(m.base_color_tex, Some(0));
    let im = &s.images[0];
    assert_eq!((im.width, im.height, im.srgb), (2, 2, true));
    assert_eq!(&im.rgba8[0..4], &[255, 0, 0, 255]);
    assert_eq!(&im.rgba8[12..16], &[255, 255, 255, 128]);
    assert_eq!(s.nodes[0].extras.as_ref().unwrap()["kind"], "prop");
}

#[test]
fn plano_emisivo_gltf_externo() {
    let p = dir().join("plane.gltf");
    if !p.exists() {
        return;
    }
    let s = Gltf::load(p).unwrap();
    let m = &s.materials[0];
    assert!(nearv(&m.emissive_factor, &[4.0, 2.0, 0.0])); // 4x emissive_strength
    assert_eq!(m.base_color_factor, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(s.meshes[0].primitives[0].indices, vec![0, 2, 1, 0, 3, 2]);
}

#[test]
fn jerarquia_glb() {
    let p = dir().join("hier.glb");
    if !p.exists() {
        return;
    }
    let s = Gltf::load(p).unwrap();
    assert_eq!(s.roots, vec![0]);
    assert_eq!(s.nodes[1].parent, Some(0));
    assert_eq!(s.nodes[1].name, "Spawn_Player");
    // hijo (1,0,0): escala 2 -> (2,0,0); rot Y +90°: x -> -z => (0,0,-2); + (0,1,0)
    let w = s.nodes[1].world[3];
    assert!(nearv(&w[..3], &[0.0, 1.0, -2.0]), "{w:?}");
    // sin normales en el archivo: se generan (triángulo en plano XY, CCW => +Z)
    assert!(nearv(&s.meshes[0].primitives[0].normals[0], &[0.0, 0.0, 1.0]));
    assert_eq!(s.nodes[1].extras.as_ref().unwrap()["team"], 1);
}

// ---------- fixtures embebidos ----------
fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
    let mut j = json.as_bytes().to_vec();
    while j.len() % 4 != 0 {
        j.push(b' ');
    }
    let mut b = bin.to_vec();
    while b.len() % 4 != 0 {
        b.push(0);
    }
    let mut o = b"glTF".to_vec();
    o.extend(2u32.to_le_bytes());
    o.extend(((12 + 8 + j.len() + 8 + b.len()) as u32).to_le_bytes());
    o.extend((j.len() as u32).to_le_bytes());
    o.extend(0x4E4F534Au32.to_le_bytes());
    o.extend(&j);
    o.extend((b.len() as u32).to_le_bytes());
    o.extend(0x004E4942u32.to_le_bytes());
    o.extend(&b);
    o
}
fn fl(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Triángulo con vértices intercalados (stride 16: pos f32x3 + 4 bytes), color u8 normalizado en otro view.
fn triangulo_entrelazado() -> Vec<u8> {
    let mut bin = Vec::new();
    for (p, pad) in [([0.0f32, 0.0, 0.0], 1u8), ([1.0, 0.0, 0.0], 2), ([0.0, 2.0, 0.0], 3)] {
        bin.extend(fl(&p));
        bin.extend([pad; 4]);
    }
    let col_off = bin.len();
    bin.extend([255u8, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0]); // RGBA8 normalizado
    let idx_off = bin.len();
    bin.extend([0u8, 0, 1, 0, 2, 0]);
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"COLOR_0":1}},"indices":2}}]}}],
        "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48,"byteStride":16}},
          {{"buffer":0,"byteOffset":{col_off},"byteLength":12}},{{"buffer":0,"byteOffset":{idx_off},"byteLength":6}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
          {{"bufferView":1,"componentType":5121,"normalized":true,"count":3,"type":"VEC4"}},
          {{"bufferView":2,"componentType":5123,"count":3,"type":"SCALAR"}}],
        "buffers":[{{"byteLength":{}}}]}}"#,
        bin.len()
    );
    glb(&json, &bin)
}

#[test]
fn stride_normalizado_indices_u16() {
    let s = Gltf::from_slice(&triangulo_entrelazado(), None).unwrap();
    let p = &s.meshes[0].primitives[0];
    assert_eq!(p.positions, vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.0]]);
    assert_eq!(p.indices, vec![0, 1, 2]);
    assert_eq!(p.colors[0], [1.0, 0.0, 0.0, 1.0]);
    assert!(near(p.colors[1][3], 128.0 / 255.0));
    assert_eq!(p.normals.len(), 3);
}

#[test]
fn gltf_data_uri_y_matriz() {
    let bin = fl(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bin);
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"nodes":[{{"matrix":[1,0,0,0, 0,1,0,0, 0,0,1,0, 5,6,7,1],"children":[1]}},{{"mesh":0,"scale":[2,2,2]}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"mode":6}}]}}],
        "bufferViews":[{{"buffer":0,"byteLength":36}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}}],
        "buffers":[{{"byteLength":36,"uri":"data:application/octet-stream;base64,{b64}"}}]}}"#
    );
    let s = Gltf::from_slice(json.as_bytes(), None).unwrap();
    assert_eq!(s.roots, vec![0]); // sin `scenes`: nodos sin padre
    assert_eq!(s.nodes[0].trs, None);
    assert_eq!(s.nodes[1].world[3], [5.0, 6.0, 7.0, 1.0]);
    assert_eq!(s.nodes[1].world[0][0], 2.0);
    assert_eq!(s.meshes[0].primitives[0].indices, vec![0, 1, 2]); // fan sin índices
}

#[test]
fn errores() {
    assert!(matches!(Gltf::from_slice(b"{ no json", None), Err(Error::Json(_))));
    let mut g = triangulo_entrelazado();
    g.truncate(g.len() - 20);
    assert!(Gltf::from_slice(&g, None).is_err());
}

/// Esqueleto de 2 juntas + animación de rotación y traslación con STEP.
fn skin_anim() -> Vec<u8> {
    let mut bin = Vec::new();
    bin.extend(fl(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0])); // 0: pos (36)
    bin.extend([0u8, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0]); // 36: joints u8 vec4 (12)
    bin.extend(fl(&[1.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0])); // 48: weights (48)
    let ibm: Vec<f32> = (0..2).flat_map(|i| [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., -(i as f32), 0., 1.]).collect();
    bin.extend(fl(&ibm)); // 96: (128)
    bin.extend(fl(&[0.0, 1.0])); // 224: tiempos
    let s = 0.5f32.sqrt();
    bin.extend(fl(&[0.0, 0.0, 0.0, 1.0, 0.0, s, 0.0, s])); // 232: rotaciones
    bin.extend(fl(&[0.0, 0.0, 0.0, 3.0, 0.0, 0.0])); // 264: traslaciones (24)
    let json = r#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0,2]}],
    "nodes":[{"name":"root","children":[1]},{"name":"hand","translation":[0,1,0]},{"mesh":0,"skin":0}],
    "meshes":[{"primitives":[{"attributes":{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}]}],
    "skins":[{"joints":[0,1],"inverseBindMatrices":3,"skeleton":0}],
    "animations":[{"name":"a","samplers":[{"input":4,"output":5},{"input":4,"output":6,"interpolation":"STEP"}],
      "channels":[{"sampler":0,"target":{"node":1,"path":"rotation"}},{"sampler":1,"target":{"node":0,"path":"translation"}}]}],
    "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":12},{"buffer":0,"byteOffset":48,"byteLength":48},
      {"buffer":0,"byteOffset":96,"byteLength":128},{"buffer":0,"byteOffset":224,"byteLength":8},{"buffer":0,"byteOffset":232,"byteLength":32},{"buffer":0,"byteOffset":264,"byteLength":24}],
    "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},{"bufferView":1,"componentType":5121,"count":3,"type":"VEC4"},
      {"bufferView":2,"componentType":5126,"count":3,"type":"VEC4"},{"bufferView":3,"componentType":5126,"count":2,"type":"MAT4"},
      {"bufferView":4,"componentType":5126,"count":2,"type":"SCALAR"},{"bufferView":5,"componentType":5126,"count":2,"type":"VEC4"},{"bufferView":6,"componentType":5126,"count":2,"type":"VEC3"}],
    "buffers":[{"byteLength":288}]}"#;
    glb(json, &bin)
}

#[test]
fn skin_y_animacion() {
    let s = Gltf::from_slice(&skin_anim(), None).unwrap();
    let p = &s.meshes[0].primitives[0];
    assert_eq!(p.joints[1], [0, 1, 0, 0]);
    assert!(nearv(&p.weights[1], &[0.5, 0.5, 0.0, 0.0]));
    let sk = &s.skins[0];
    assert_eq!(sk.joints, vec![0, 1]);
    assert_eq!(sk.inverse_bind[1][3], [0.0, -1.0, 0.0, 1.0]);
    let a = &s.animations[0];
    assert!(near(a.duration, 1.0));
    assert_eq!(a.channels[0].path, ChannelPath::Rotation);
    assert!(near(a.channels[0].values[1][3], 0.5f32.sqrt()));
    assert_eq!(a.channels[1].interpolation, Interpolation::Step);
    assert_eq!(a.channels[1].values[1][0], 3.0);
}

// ---------- convención de ejes ----------
#[test]
fn identidad_no_cambia() {
    let s = Gltf::from_slice(&skin_anim(), None).unwrap();
    let t = to_engine_space(&s, &AxisConvention::default());
    assert_eq!(t.nodes[1].world, s.nodes[1].world);
    assert_eq!(t.meshes[0].primitives[0].positions, s.meshes[0].primitives[0].positions);
}

#[test]
fn z_up_rota_posiciones_y_nodos() {
    let s = Gltf::from_slice(&skin_anim(), None).unwrap();
    let t = to_engine_space(&s, &AxisConvention::z_up_right_handed());
    // (0,1,0) -> (0,0,1)
    assert!(nearv(&t.nodes[1].world[3][..3], &[0.0, 0.0, 1.0]));
    assert!(nearv(&t.meshes[0].primitives[0].positions[2], &[0.0, 0.0, 1.0]));
    // rotación 90° en Y (eje Y -> eje Z) queda 90° en Z
    let r = t.animations[0].channels[0].values[1];
    assert!(nearv(&r, &[0.0, 0.0, 0.5f32.sqrt(), 0.5f32.sqrt()]), "{r:?}");
    // IBM conjugada: traslación (0,-1,0) -> (0,0,-1)
    assert!(nearv(&t.skins[0].inverse_bind[1][3][..3], &[0.0, 0.0, -1.0]));
}

#[test]
fn mano_izquierda_invierte_winding_y_escala() {
    let s = Gltf::from_slice(&triangulo_entrelazado(), None).unwrap();
    let c = AxisConvention { scale: 100.0, flip_v: true, transpose_matrices: true, ..AxisConvention::y_up_left_handed() };
    let t = to_engine_space(&s, &c);
    let p = &t.meshes[0].primitives[0];
    assert_eq!(p.indices, vec![0, 2, 1]);
    assert!(nearv(&p.positions[1], &[100.0, 0.0, 0.0]));
    assert!(nearv(&p.positions[2], &[0.0, 200.0, 0.0]));
    assert!(t.matrices_transposed);
    // generada +Z -> -Z con winding invertido
    assert!(nearv(&p.normals[0], &[0.0, 0.0, -1.0]));
}
