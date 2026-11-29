//! Uso: render_model <nombre.geom> [salida.png] [--yaw grados] [--pitch grados] [--trim %] [--outlines] [--gamedata dir]
//!   Etapas de iluminación (todas activas por defecto): [--flat] [--only-pbr] [--no-pbr] [--no-light] [--no-ibl] [--no-shadow] [--no-fog] [--no-sky] [--no-tonemap] [--exposure x]
//! Dibuja el modelo con sus texturas de color a 1280x720 (sin ventana) y guarda un PNG.
use render::{assets::Assets, bounds, robust_bounds, png::encode_png, Camera, Renderer};

fn opt(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let name = a.first().expect("uso: render_model nombre.geom [salida.png] [--yaw g] [--pitch g]");
    let out = a.get(1).filter(|x| !x.starts_with("--")).cloned().unwrap_or_else(|| format!("{name}.png"));
    let yaw: f32 = opt(&a, "--yaw").map_or(30.0, |s| s.parse().unwrap());
    let pitch: f32 = opt(&a, "--pitch").map_or(15.0, |s| s.parse().unwrap());
    let mut assets = Assets::open_gamedata(render::require_gamedata(opt(&a, "--gamedata")).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) })).expect("gamedata");
    let data = assets.read(name).unwrap_or_else(|| panic!("{name} no está en los .mvgl"));
    let g = geom::Geom::parse(&data).expect("geom inválido");
    let mut r = Renderer::new().expect("wgpu");
    r.outlines = a.iter().any(|x| x == "--outlines");
    r.lighting.apply_cli(&a);
    println!("GPU: {}", r.adapter_name);
    let model = r.load_model(&g, &mut assets);
    println!("{} mallas dibujables, {} texturas cargadas, sin textura: {:?}", model.draws.len(), model.textures_ok, model.textures_missing);
    let (lo, hi) = bounds(&model, |_, v| v.pos);
    println!("AABB {lo:?} .. {hi:?}");
    // Encuadre robusto (ignora cielos y objetos lejanos); el plano lejano abarca todo el AABB.
    let trim: f32 = opt(&a, "--trim").map_or(2.0, |s| s.parse().unwrap());
    let (rlo, rhi) = robust_bounds(&model, |_, v| v.pos, trim);
    let mut cam = Camera::frame(rlo, rhi, yaw.to_radians(), pitch.to_radians());
    cam.far = cam.far.max((hi - lo).length() * 1.5);
    println!("encuadre (recorte {trim}%): {rlo:?} .. {rhi:?}");
    let img = r.render(&model, &cam, 1280, 720);
    std::fs::write(&out, encode_png(1280, 720, &img)).unwrap();
    println!("escrito {out}");
}
