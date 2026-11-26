//! Uso: `cargo run -p gltf --example gltf_info -- archivo.glb`
use gltf::Gltf;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("uso: gltf_info archivo.glb|gltf");
        std::process::exit(2);
    };
    let s = match Gltf::load(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };
    println!("nodos: {}  mallas: {}  materiales: {}  imágenes: {}  skins: {}  animaciones: {}", s.nodes.len(), s.meshes.len(), s.materials.len(), s.images.len(), s.skins.len(), s.animations.len());
    fn walk(s: &gltf::Scene, i: usize, d: usize) {
        let n = &s.nodes[i];
        let w = n.world[3];
        println!("{}[{i}] '{}' mesh={:?} skin={:?} pos_mundo=({:.3},{:.3},{:.3}){}", "  ".repeat(d), n.name, n.mesh, n.skin, w[0], w[1], w[2], n.extras.as_ref().map(|e| format!(" extras={e}")).unwrap_or_default());
        for &c in &n.children {
            walk(s, c, d + 1);
        }
    }
    for &r in &s.roots {
        walk(&s, r, 0);
    }
    for (i, m) in s.meshes.iter().enumerate() {
        for (k, p) in m.primitives.iter().enumerate() {
            println!("malla {i} '{}' prim {k}: {} vértices, {} triángulos, normales={} tang={} uv0={} col={} skin={} mat={:?}", m.name, p.positions.len(), p.indices.len() / 3, !p.normals.is_empty(), !p.tangents.is_empty(), !p.uv0.is_empty(), !p.colors.is_empty(), !p.joints.is_empty(), p.material);
        }
    }
    for (i, m) in s.materials.iter().enumerate() {
        println!("material {i} '{}': color={:?} met={} rug={} emi={:?} alpha={:?} 2caras={} tex(base={:?} mr={:?} n={:?} emi={:?})", m.name, m.base_color_factor, m.metallic, m.roughness, m.emissive_factor, m.alpha_mode, m.double_sided, m.base_color_tex, m.metallic_roughness_tex, m.normal_tex, m.emissive_tex);
    }
    for (i, im) in s.images.iter().enumerate() {
        println!("imagen {i} '{}': {}x{} srgb={}", im.name, im.width, im.height, im.srgb);
    }
    for (i, a) in s.animations.iter().enumerate() {
        println!("animación {i} '{}': {} canales, {:.3}s", a.name, a.channels.len(), a.duration);
    }
}
