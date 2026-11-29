//! CUBICSPLINE de glTF: carga con tangentes y muestreo Hermite.
use gltf::*;

fn fl(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}
fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
    let mut j = json.as_bytes().to_vec();
    while j.len() % 4 != 0 {
        j.push(b' ');
    }
    let mut o = b"glTF".to_vec();
    o.extend(2u32.to_le_bytes());
    o.extend(((12 + 8 + j.len() + 8 + bin.len()) as u32).to_le_bytes());
    o.extend((j.len() as u32).to_le_bytes());
    o.extend(0x4E4F534Au32.to_le_bytes());
    o.extend(&j);
    o.extend((bin.len() as u32).to_le_bytes());
    o.extend(0x004E4942u32.to_le_bytes());
    o.extend(bin);
    o
}

fn cubic(output_count: usize) -> Vec<u8> {
    let mut bin = fl(&[0.0, 1.0]); // tiempos
    // [in, valor, out] por clave, traslacion X: 0 -> 1 con tangentes nulas
    let mut vals = [0.0f32; 18];
    vals[12] = 1.0; // valor de la clave 1
    bin.extend(fl(&vals[..output_count * 3]));
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"n"}}],
        "animations":[{{"samplers":[{{"input":0,"output":1,"interpolation":"CUBICSPLINE"}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}]}}],
        "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":8}},{{"buffer":0,"byteOffset":8,"byteLength":{}}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":2,"type":"SCALAR"}},{{"bufferView":1,"componentType":5126,"count":{output_count},"type":"VEC3"}}],
        "buffers":[{{"byteLength":{}}}]}}"#,
        output_count * 12,
        bin.len()
    );
    glb(&json, &bin)
}

#[test]
fn cubicspline_conserva_tangentes_y_muestrea_hermite() {
    let s = Gltf::from_slice(&cubic(6), None).unwrap();
    let c = &s.animations[0].channels[0];
    assert_eq!(c.interpolation, Interpolation::CubicSpline);
    assert_eq!(c.values.len(), 6);
    assert_eq!(c.sample(0.0).unwrap()[0], 0.0);
    assert_eq!(c.sample(1.0).unwrap()[0], 1.0);
    assert!((c.sample(0.5).unwrap()[0] - 0.5).abs() < 1e-6); // tangentes nulas = smoothstep
    assert!(c.sample(0.25).unwrap()[0] < 0.25);
}

#[test]
fn cubicspline_con_cuenta_equivocada_da_error() {
    assert!(Gltf::from_slice(&cubic(2), None).is_err());
}
