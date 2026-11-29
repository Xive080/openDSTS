//! Uso: render_gltf <archivo.glb|.gltf> [salida.png] [--yaw g] [--pitch g] [--size AxB] [--show-col] [--target x,y,z --dist m]
//!   Etapas de iluminación: [--flat] [--only-pbr] [--no-pbr] [--no-light] [--no-ibl] [--no-shadow] [--no-fog] [--no-sky] [--no-tonemap] [--exposure x]
//!   Luces y postproceso: [--night] [--no-lights] [--lamp x,y,z,int,radio]... [--spot ...] [--no-bloom] [--bloom x] [--saturation x] [--contrast x] [--tint r,g,b]
//! Carga un glTF (p. ej. exportado de Blender; ver docs/BLENDER.md), lo dibuja con el PBR del motor y guarda un PNG.
use render::{png::encode_png, Camera, Env, Extras, FrameOpts, Renderer};
use glam::Mat4;

fn opt(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let path = a.first().expect("uso: render_gltf archivo.glb [salida.png] [--yaw g] [--pitch g]");
    let out = a.get(1).filter(|x| !x.starts_with("--")).cloned().unwrap_or_else(|| format!("{path}.png"));
    let yaw: f32 = opt(&a, "--yaw").map_or(30.0, |s| s.parse().unwrap());
    let pitch: f32 = opt(&a, "--pitch").map_or(25.0, |s| s.parse().unwrap());
    let (w, h) = opt(&a, "--size").map_or((1280, 720), |s| {
        let (x, y) = s.split_once('x').expect("--size AxB");
        (x.parse().unwrap(), y.parse().unwrap())
    });
    let scene = gltf::Gltf::load(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut r = Renderer::new().expect("wgpu");
    r.lighting.apply_cli(&a);
    println!("GPU: {}", r.adapter_name);
    let opts = render::gltf_scene::GltfOptions { hide_collision: !a.iter().any(|x| x == "--show-col") };
    let model = r.load_gltf(&scene, opts);
    println!("{} mallas, {} instancias, {} usos de textura", model.meshes.len(), model.instances.len(), model.textures_ok);
    let (lo, hi) = model.bounds(Mat4::IDENTITY).expect("el glTF no tiene geometría dibujable");
    println!("AABB {lo:?} .. {hi:?}");
    let mut cam = Camera::frame(lo, hi, yaw.to_radians(), pitch.to_radians());
    cam.far = cam.far.max((hi - lo).length() * 3.0);
    if let (Some(t), Some(d)) = (opt(&a, "--target"), opt(&a, "--dist")) {
        let v: Vec<f32> = t.split(',').map(|x| x.parse().unwrap()).collect();
        let target = glam::Vec3::new(v[0], v[1], v[2]);
        let (yaw, pitch, d) = (yaw.to_radians(), pitch.to_radians(), d.parse::<f32>().unwrap());
        cam.eye = target + glam::Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos()) * d;
        cam.target = target;
        cam.near = 0.1;
        cam.far = d * 20.0 + 100.0;
    }
    let mut env = Env { clear: [0.42, 0.55, 0.72], lighting: r.lighting, ..Env::default() };
    let opts = FrameOpts::from_cli(&a);
    if opts.night {
        env.night();
    }
    env.lighting.apply_cli(&a);
    let lights = opts.collect(&[], (hi - lo).length() * 0.5, |_, _| lo.y);
    let img = r.render_scene_ex(&model.render_instances(Mat4::IDENTITY), &env, &cam, w, h, &Extras { lights: &lights, post: opts.post, tiles: opts.tiles, overlay: None, ui: None });
    std::fs::write(&out, encode_png(w, h, &img)).unwrap();
    println!("escrito {out}");
}
