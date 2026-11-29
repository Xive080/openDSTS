//! Uso: render_anim <modelo.geom> <anim.anim> [frame] [salida.png] [--yaw g] [--pitch g] [--outlines] [--flat|--no-pbr|--no-light|--no-ibl|--no-shadow|--no-fog|--no-sky|--no-tonemap|--only-pbr] [--exposure x]
//! Posa el personaje con la paleta `M · W_anim · inv(W_rest)` (M = identidad: desconocida) y lo dibuja a 1280x720.
use glam::Mat4;
use render::skin::{joint_palette, to_3x4, world_matrices, Mat3x4, IDENTITY_3X4};
use render::{assets::Assets, bounds, png::encode_png, vertex, Camera, Renderer};

fn opt(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let pos: Vec<&String> = a.iter().enumerate().filter(|(i, x)| !x.starts_with("--") && (*i == 0 || !a[*i - 1].starts_with("--") || render::lighting::is_bool_flag(&a[*i - 1]))).map(|(_, x)| x).collect();
    let (gname, aname) = (pos.first().expect("uso: render_anim modelo.geom anim.anim [frame] [out.png]"), pos.get(1).expect("falta .anim"));
    let frame: f32 = pos.get(2).map_or(0.0, |s| s.parse().expect("frame"));
    let out = pos.get(3).cloned().cloned().unwrap_or_else(|| format!("{aname}.f{frame}.png"));
    let yaw: f32 = opt(&a, "--yaw").map_or(30.0, |s| s.parse().unwrap());
    let pitch: f32 = opt(&a, "--pitch").map_or(15.0, |s| s.parse().unwrap());
    let mut assets = Assets::open_gamedata(render::require_gamedata(opt(&a, "--gamedata")).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) })).expect("gamedata");
    let gdata = assets.read(gname).unwrap_or_else(|| panic!("{gname} no está"));
    let g = geom::Geom::parse(&gdata).expect("geom inválido");
    let adata = assets.read(aname).unwrap_or_else(|| panic!("{aname} no está"));
    let an = anim::Anim::parse(&adata).expect("anim inválida");
    println!("{} juntas, anim: {} pistas, {} frames, {} fps, exacta={}", g.joints.len(), an.tracks, an.frames, an.fps, an.exact);
    if an.tracks != g.joints.len() {
        println!("AVISO: pistas ({}) != juntas ({}); las pistas sobrantes se ignoran", an.tracks, g.joints.len());
    }

    // Reposo y pose animada en mundo; M desconocida = identidad.
    let rest: Vec<anim::Pose> = g.joints.iter().map(|j| anim::Pose { quat: j.quat_xyzw, trans: j.trans, scale: j.scale }).collect();
    let parents: Vec<Option<u16>> = g.joints.iter().map(|j| j.parent).collect();
    let posed: Vec<anim::Pose> = (0..rest.len())
        .map(|i| if i < an.tracks {
            let (q, t, s) = an.sample(i, frame);
            anim::compose(&rest[i], &anim::Pose { quat: q, trans: t, scale: s }, anim::Order::RestDelta)
        } else { rest[i] })
        .collect();
    let (w_rest, w_anim) = (world_matrices(&rest, &parents), world_matrices(&posed, &parents));
    let pal: Vec<Mat4> = joint_palette(Mat4::IDENTITY, &w_anim, &w_rest);

    let mut r = Renderer::new().expect("wgpu");
    r.outlines = a.iter().any(|x| x == "--outlines");
    r.lighting.apply_cli(&a);
    let model = r.load_model(&g, &mut assets);
    println!("{} mallas, {} texturas, sin textura: {:?}", model.draws.len(), model.textures_ok, model.textures_missing);
    // Paleta por malla: skinned -> entrada j = P[mesh.palette[j]]; rígida -> entrada 0 = P[palette[0]].
    let mesh_pal: Vec<Vec<Mat3x4>> = model.draws.iter().map(|d| {
        d.palette.iter().map(|&j| pal.get(j as usize).map_or(IDENTITY_3X4, to_3x4)).collect()
    }).collect();
    for (i, p) in mesh_pal.iter().enumerate() {
        if !p.is_empty() {
            r.set_palette(&model, i, p);
        }
    }
    let (lo, hi) = bounds(&model, |i, v: &vertex::Vertex| {
        let mut o = [0.0f32; 3];
        let m = &mesh_pal[i];
        for k in 0..4 {
            let w = v.weights[k];
            if w > 0.0 {
                let p = render::skin::transform_point(m.get(v.bones[k] as usize).unwrap_or(&IDENTITY_3X4), v.pos);
                for c in 0..3 { o[c] += w * p[c]; }
            }
        }
        o
    });
    println!("AABB posado {lo:?} .. {hi:?}");
    let cam = Camera::frame(lo, hi, yaw.to_radians(), pitch.to_radians());
    let img = r.render(&model, &cam, 1280, 720);
    std::fs::write(&out, encode_png(1280, 720, &img)).unwrap();
    println!("escrito {out}");
}
