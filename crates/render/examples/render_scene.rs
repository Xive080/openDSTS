//! Uso: render_scene <escena.txt> [salida.png] [--yaw g] [--pitch g] [--dist m] [--fov g] [--size AxB] [--gamedata dir]
//!   Etapas de iluminación: [--flat] [--only-pbr] [--no-pbr] [--no-light] [--no-ibl] [--no-shadow] [--no-fog] [--no-sky] [--no-tonemap] [--exposure x]
//! Renderiza una escena (terreno procedural + modelos del juego + primitivas) a PNG. Ver `scenes/claro.txt`.
use glam::{Mat4, Quat, Vec3};
use render::proc::MeshBuilder;
use render::scene::{self, Item, PrimKind, Y};
use render::{assets::Assets, png::encode_png, Blend, Camera, Instance, Model, ProcMaterial, Renderer, DEFAULT_GAMEDATA};
use std::collections::HashMap;

fn opt(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let path = a.first().expect("uso: render_scene escena.txt [salida.png] [--yaw g] [--pitch g] [--dist m] [--fov g]");
    let out = a.get(1).filter(|x| !x.starts_with("--")).cloned().unwrap_or_else(|| "escena.png".into());
    let text = std::fs::read_to_string(path).expect("no se pudo leer la escena");
    let mut sc = scene::parse(&text).unwrap_or_else(|e| panic!("escena inválida: {e}"));
    let f = |k: &str, d: f32| opt(&a, k).map_or(d, |s| s.parse().unwrap());
    let (w, h) = opt(&a, "--size").map_or((1280, 720), |s| {
        let (x, y) = s.split_once('x').expect("--size AxB");
        (x.parse().unwrap(), y.parse().unwrap())
    });
    sc.camera.yaw = f("--yaw", sc.camera.yaw);
    sc.camera.pitch = f("--pitch", sc.camera.pitch);
    sc.camera.dist = f("--dist", sc.camera.dist);
    sc.camera.fov = f("--fov", sc.camera.fov);

    let mut assets = Assets::open_gamedata(opt(&a, "--gamedata").unwrap_or(DEFAULT_GAMEDATA.into())).expect("gamedata");
    let mut r = Renderer::new().expect("wgpu");
    r.skip_untextured = true;
    sc.env.lighting.apply_cli(&a);
    println!("GPU: {}", r.adapter_name);

    let mut models: Vec<Model> = Vec::new();
    let mut xfs: Vec<Mat4> = Vec::new();
    let ground = |x: f32, z: f32| sc.terrain.as_ref().map_or(0.0, |t| t.height(x, z));
    let yv = |y: Y, x: f32, z: f32| match y {
        Y::Ground => ground(x, z),
        Y::Abs(v) => v,
    };
    let place = |x: f32, y: f32, z: f32, rot: f32, s: f32| Mat4::from_scale_rotation_translation(Vec3::splat(s), Quat::from_rotation_y(rot.to_radians()), Vec3::new(x, y, z));

    // Terreno y agua.
    if let Some(t) = &sc.terrain {
        let (v, idx) = t.build();
        let mat = ProcMaterial { textures: sc.terrain_tex.clone().map(Some), terrain: true, ..Default::default() };
        models.push(r.upload_mesh(&mut assets, v, &idx, &mat));
        xfs.push(Mat4::IDENTITY);
        if let Some((v, idx)) = t.water_mesh() {
            let mat = ProcMaterial { color: [0.10, 0.30, 0.42, 0.78], blend: Blend::Alpha, ..Default::default() };
            models.push(r.upload_mesh(&mut assets, v, &idx, &mat));
            xfs.push(Mat4::IDENTITY);
        }
    }
    // Modelos del juego (cada .geom se sube una sola vez).
    let mut cache: HashMap<String, usize> = HashMap::new();
    let mut get = |name: &str, r: &mut Renderer, assets: &mut Assets, models: &mut Vec<Model>| -> Option<usize> {
        if let Some(&i) = cache.get(name) {
            return Some(i);
        }
        let data = assets.read(name)?;
        let g = geom::Geom::parse(&data)?;
        let m = r.load_model(&g, assets);
        if !m.textures_missing.is_empty() {
            println!("{name}: sin textura {:?}", m.textures_missing);
        }
        models.push(m);
        cache.insert(name.to_string(), models.len() - 1);
        Some(models.len() - 1)
    };
    let mut inst: Vec<(usize, Mat4)> = Vec::new();
    for it in &sc.items {
        match it {
            Item::Model { name, x, y, z, rot, scale } => match get(name, &mut r, &mut assets, &mut models) {
                Some(i) => inst.push((i, place(*x, yv(*y, *x, *z), *z, *rot, *scale))),
                None => println!("AVISO: {name} no existe en los .mvgl"),
            },
            Item::Scatter { name, .. } => {
                let pts = scene::expand_scatter(sc.terrain.as_ref(), &sc.keepouts, it);
                println!("scatter {name}: {} instancias", pts.len());
                if let Some(i) = get(name, &mut r, &mut assets, &mut models) {
                    for (x, z, rot, s) in pts {
                        inst.push((i, place(x, ground(x, z), z, rot, s)));
                    }
                }
            }
            Item::Prim { kind, tex, x, y, z, rot, dims, color } => {
                let d = |i: usize| dims[i];
                let mb = match kind {
                    PrimKind::Box => MeshBuilder::cuboid(d(0), d(1), d(2), 2.0),
                    PrimKind::Roof => MeshBuilder::gable_roof(d(0), d(1), d(2), d(3), 2.0),
                    PrimKind::Arch => MeshBuilder::arch(d(0), d(1), d(2), 2.0),
                    PrimKind::Cyl => MeshBuilder::cylinder(d(0), d(1), 20, 2.0),
                    PrimKind::Panel => MeshBuilder::cuboid(d(0), 0.06, d(1), 1.0).transform(Mat4::from_rotation_x(d(2).to_radians())),
                };
                let strip = mb.to_strip().expect("primitiva demasiado grande");
                let mat = ProcMaterial { textures: [Some(tex.clone()), None, None], color: [color[0], color[1], color[2], 1.0], ..Default::default() };
                let m = r.upload_mesh(&mut assets, mb.verts, &strip, &mat);
                if !m.textures_missing.is_empty() {
                    println!("AVISO: textura {tex} no encontrada");
                }
                models.push(m);
                inst.push((models.len() - 1, place(*x, yv(*y, *x, *z), *z, *rot, 1.0)));
            }
        }
    }
    let mut insts: Vec<Instance> = Vec::new();
    for (i, xf) in xfs.iter().enumerate() {
        insts.push(Instance { model: &models[i], xf: Some(*xf) });
    }
    for (i, xf) in &inst {
        insts.push(Instance { model: &models[*i], xf: Some(*xf) });
    }
    let c = sc.camera;
    let (yaw, pitch) = (c.yaw.to_radians(), c.pitch.to_radians());
    let dir = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
    let cam = Camera { eye: c.target + dir * c.dist, target: c.target, near: (c.dist * 0.02).max(0.1), far: c.dist * 6.0, fov_y: c.fov.to_radians() };
    println!("{} instancias, {} modelos", insts.len(), models.len());
    let img = r.render_scene(&insts, &sc.env, &cam, w, h);
    std::fs::write(&out, encode_png(w, h, &img)).unwrap();
    println!("escrito {out}");
}
