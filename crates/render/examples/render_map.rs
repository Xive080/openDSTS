//! Uso: render_map <mapa.dmap> [salida.png] [--cam yaw,pitch,dist,fov,tx,ty,tz] [--yaw g] [--pitch g] [--dist m] [--fov g] [--size AxB] [--gamedata dir]
//!   Etapas de iluminación: [--flat] [--only-pbr] [--no-pbr] [--no-light] [--no-ibl] [--no-shadow] [--no-fog] [--no-sky] [--no-tonemap] [--exposure x]
//!   Luces y postproceso: [--night] [--no-lights] [--no-tiles] [--lights N] [--lamp x,y,z,int,radio] [--no-bloom] [--bloom x] [--bloom-threshold x] [--saturation x] [--contrast x] [--tint r,g,b]
//! Carga un .dmap completo (glTF, modelos del juego, primitivas `proc:*`, terreno) y lo renderiza a PNG. Ver `render::map`.
use render::{assets::Assets, map, png::encode_png, Extras, FrameOpts, Renderer};

fn opt(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let path = a.first().expect("uso: render_map mapa.dmap [salida.png] [--cam ...]");
    let out = a.get(1).filter(|x| !x.starts_with("--")).cloned().unwrap_or_else(|| "mapa.png".into());
    let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let world = world::World::parse(&src).unwrap_or_else(|e| panic!("{path}: {e}"));
    let (w, h) = opt(&a, "--size").map_or((1280, 720), |s| {
        let (x, y) = s.split_once('x').expect("--size AxB");
        (x.parse().unwrap(), y.parse().unwrap())
    });
    let mut assets = Assets::open_gamedata(render::require_gamedata(opt(&a, "--gamedata")).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) })).expect("gamedata");
    let mut r = Renderer::new().expect("wgpu");
    println!("GPU: {}", r.adapter_name);
    let base = std::path::Path::new(path).parent().unwrap_or(std::path::Path::new("."));
    let mut map = map::load_map(&mut r, &mut assets, &world, base);
    let a = map.args_with_look(&a);
    let opts = FrameOpts::from_cli(&a);
    if opts.night {
        map.env.night();
    }
    map.env.lighting.apply_cli(&a);
    for m in &map.warnings {
        println!("AVISO: {m}");
    }
    let f = |k: &str, d: f32| opt(&a, k).map_or(d, |s| s.parse().unwrap());
    if let Some(c) = opt(&a, "--cam") {
        let v: Vec<f32> = c.split(',').map(|x| x.parse().expect("--cam yaw,pitch,dist,fov,tx,ty,tz")).collect();
        assert_eq!(v.len(), 7, "--cam yaw,pitch,dist,fov,tx,ty,tz");
        map.camera = render::scene::CamDesc { yaw: v[0], pitch: v[1], dist: v[2], fov: v[3], target: glam::Vec3::new(v[4], v[5], v[6]) };
    }
    map.camera.yaw = f("--yaw", map.camera.yaw);
    map.camera.pitch = f("--pitch", map.camera.pitch);
    map.camera.dist = f("--dist", map.camera.dist);
    map.camera.fov = f("--fov", map.camera.fov);
    println!("{} instancias, {} modelos, {} triángulos de colisión, {} spawns, {} triggers", map.instances.len(), map.models.len(), map.col_indices.len() / 3, map.spawns.len(), map.triggers.len());
    let lights = opts.collect(&map.lights, 40.0, |x, z| map.ground(x, z));
    println!("{} luces, bloom {}", lights.len(), if opts.post.bloom { format!("{:.2}", opts.post.intensity) } else { "off".into() });
    r.anim_time.set(opt(&a, "--time").map_or(0.0, |s| s.parse().unwrap()));
    let img = r.render_scene_ex(&map.render_instances(), &map.env, &map.camera(), w, h, &Extras { lights: &lights, post: opts.post, tiles: opts.tiles, overlay: None, ui: None });
    std::fs::write(&out, encode_png(w, h, &img)).unwrap();
    println!("escrito {out}");
}
