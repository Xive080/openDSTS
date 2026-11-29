//! Uso: render_blend [salida.png] [--size AxB] [--graph archivo.animgraph]
//! Captura headless de la mezcla de animación del crate `anim` con un muñeco sintético (sin datos de juego).
//! Fila de arriba: blend 1D por el parámetro `speed` (0, 0.5, 1, 1.5, 2 = idle..walk..run).
//! Fila de abajo: crossfade a medias de la máquina de estados, capa de saludo con máscara (brazo derecho),
//! capa aditiva de inclinación y blend 2D.
use anim::{Animator, Clip, Graph, Interp, JointTrack, Pose, Skeleton, Track};
use glam::{Mat4, Vec3};
use gltf::{math, Mesh, Node, Primitive, Scene, Skin, Trs};
use render::{png::encode_png, Camera, Env, Extras, FrameOpts, Renderer};

const ID: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const JOINTS: [(&str, Option<usize>, [f32; 3]); 15] = [
    ("hips", None, [0.0, 0.95, 0.0]),
    ("spine", Some(0), [0.0, 0.2, 0.0]),
    ("head", Some(1), [0.0, 0.55, 0.0]),
    ("shL", Some(1), [-0.24, 0.4, 0.0]),
    ("elL", Some(3), [0.0, -0.3, 0.0]),
    ("haL", Some(4), [0.0, -0.28, 0.0]),
    ("shR", Some(1), [0.24, 0.4, 0.0]),
    ("elR", Some(6), [0.0, -0.3, 0.0]),
    ("haR", Some(7), [0.0, -0.28, 0.0]),
    ("thL", Some(0), [-0.11, -0.05, 0.0]),
    ("knL", Some(9), [0.0, -0.42, 0.0]),
    ("ftL", Some(10), [0.0, -0.42, 0.0]),
    ("thR", Some(0), [0.11, -0.05, 0.0]),
    ("knR", Some(12), [0.0, -0.42, 0.0]),
    ("ftR", Some(13), [0.0, -0.42, 0.0]),
];

fn skeleton() -> Skeleton {
    Skeleton::new(
        JOINTS.iter().map(|j| j.0.to_string()).collect(),
        JOINTS.iter().map(|j| j.1).collect(),
        JOINTS.iter().map(|j| Pose { trans: j.2, ..Pose::IDENTITY }).collect(),
    )
    .unwrap()
}

fn rot(axis: usize, ang: f32) -> [f32; 4] {
    let mut q = [0.0, 0.0, 0.0, (ang / 2.0).cos()];
    q[axis] = (ang / 2.0).sin();
    q
}

/// Clip cíclico: cada (junta, eje, amplitud, fase, desplazamiento) oscila `amp·sin(2π(t/dur + fase)) + off`.
fn cyc(name: &str, dur: f32, osc: &[(usize, usize, f32, f32, f32)]) -> Clip {
    let n = 12;
    let times: Vec<f32> = (0..=n).map(|k| dur * k as f32 / n as f32).collect();
    let tracks = osc
        .iter()
        .map(|&(j, ax, amp, ph, off)| {
            let vals = (0..=n).map(|k| rot(ax, amp * (std::f32::consts::TAU * (k as f32 / n as f32 + ph)).sin() + off)).collect();
            JointTrack { joint: j, rot: Some(Track::<4>::new(Interp::Linear, times.clone(), vals).unwrap()), ..Default::default() }
        })
        .collect();
    Clip::new(name, tracks)
}

fn clips() -> Vec<Clip> {
    let (th_l, th_r, kn_l, kn_r, sh_l, sh_r, sp, el_r, sh_r_z) = (9, 12, 10, 13, 3, 6, 1, 7, 6);
    let stride = |a: f32, arm: f32, lean: f32| {
        vec![
            (th_l, 0, a, 0.0, 0.0),
            (th_r, 0, a, 0.5, 0.0),
            (kn_l, 0, a * 0.8, 0.25, a * 0.8),
            (kn_r, 0, a * 0.8, 0.75, a * 0.8),
            (sh_l, 0, arm, 0.5, 0.0),
            (sh_r, 0, arm, 0.0, 0.0),
            (sp, 0, 0.0, 0.0, lean),
        ]
    };
    vec![
        cyc("idle", 2.0, &[(sp, 0, 0.03, 0.0, 0.0), (sh_l, 2, 0.04, 0.0, 0.08), (sh_r, 2, 0.04, 0.5, -0.08)]),
        cyc("walk", 1.0, &stride(0.55, 0.45, 0.05)),
        cyc("run", 0.6, &stride(0.95, 0.9, 0.3)),
        // saludo: brazo derecho levantado (giro en Z) y codo oscilando
        cyc("wave", 1.0, &[(sh_r_z, 2, 0.0, 0.0, 2.7), (el_r, 2, 0.5, 0.0, 0.4)]),
        // inclinación lateral para la capa aditiva
        cyc("sway", 1.0, &[(sp, 2, 0.0, 0.0, 0.35), (2, 2, 0.0, 0.0, -0.2)]),
    ]
}

fn figure_scene(sk: &Skeleton, color: [f32; 4]) -> Scene {
    let mut s = Scene::default();
    for (i, j) in JOINTS.iter().enumerate() {
        let local = math::from_trs(j.2, ID, [1.0; 3]);
        s.nodes.push(Node { name: sk.names[i].clone(), parent: j.1, children: vec![], mesh: None, skin: None, trs: Some(Trs { t: j.2, r: ID, s: [1.0; 3] }), local, world: local, extras: None });
    }
    // mundo de reposo
    let mut wr = vec![Vec3::ZERO; JOINTS.len()];
    for (i, j) in JOINTS.iter().enumerate() {
        wr[i] = j.1.map_or(Vec3::ZERO, |p| wr[p]) + Vec3::from(j.2);
    }
    let mut prim = Primitive { material: Some(0), ..Default::default() };
    let mut add_box = |c: Vec3, h: Vec3, joint: u16| {
        for (n, u, v) in [([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]), ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]), ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]), ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0])] {
            let base = prim.positions.len() as u32;
            let (n3, u3, v3) = (Vec3::from(n), Vec3::from(u), Vec3::from(v));
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let p = c + (n3 + u3 * a + v3 * b) * h;
                prim.positions.push(p.to_array());
                prim.normals.push(n);
                prim.joints.push([joint, 0, 0, 0]);
                prim.weights.push([1.0, 0.0, 0.0, 0.0]);
            }
            prim.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    };
    let hand = |i: usize| wr[i];
    add_box(wr[1] + Vec3::new(0.0, 0.25, 0.0), Vec3::new(0.2, 0.34, 0.1), 1); // torso
    add_box(wr[0] + Vec3::new(0.0, 0.02, 0.0), Vec3::new(0.2, 0.12, 0.1), 0); // pelvis
    add_box(wr[2] + Vec3::new(0.0, 0.12, 0.0), Vec3::new(0.12, 0.13, 0.12), 2); // cabeza
    for (sh, el, ha) in [(3, 4, 5), (6, 7, 8)] {
        add_box((wr[sh] + wr[el]) * 0.5, Vec3::new(0.05, 0.16, 0.05), sh as u16);
        add_box((wr[el] + wr[ha]) * 0.5, Vec3::new(0.045, 0.15, 0.045), el as u16);
        add_box(hand(ha) + Vec3::new(0.0, -0.05, 0.0), Vec3::new(0.05, 0.06, 0.04), ha as u16);
    }
    for (th, kn, ft) in [(9, 10, 11), (12, 13, 14)] {
        add_box((wr[th] + wr[kn]) * 0.5, Vec3::new(0.07, 0.22, 0.07), th as u16);
        add_box((wr[kn] + wr[ft]) * 0.5, Vec3::new(0.06, 0.22, 0.06), kn as u16);
        add_box(wr[ft] + Vec3::new(0.0, -0.04, 0.06), Vec3::new(0.06, 0.04, 0.12), ft as u16);
    }
    s.meshes.push(Mesh { name: "muneco".into(), primitives: vec![prim] });
    s.nodes.push(Node { name: "malla".into(), parent: None, children: vec![], mesh: Some(0), skin: Some(0), trs: None, local: math::IDENTITY, world: math::IDENTITY, extras: None });
    let ibm = wr.iter().map(|p| math::from_trs([-p.x, -p.y, -p.z], ID, [1.0; 3])).collect();
    s.skins.push(Skin { name: "piel".into(), joints: (0..JOINTS.len()).collect(), inverse_bind: ibm, skeleton: Some(0) });
    s.roots = vec![0, JOINTS.len()];
    s.materials.push(gltf::Material { base_color_factor: color, roughness: 0.6, double_sided: true, ..Default::default() });
    s
}

fn ground() -> Scene {
    let mut s = Scene::default();
    let p = vec![[-10.0, 0.0, -5.0], [10.0, 0.0, -5.0], [10.0, 0.0, 4.0], [-10.0, 0.0, 4.0]];
    s.meshes.push(Mesh { name: "suelo".into(), primitives: vec![Primitive { positions: p, normals: vec![[0.0, 1.0, 0.0]; 4], indices: vec![0, 2, 1, 0, 3, 2], material: Some(0), ..Default::default() }] });
    s.nodes.push(Node { name: "suelo".into(), parent: None, children: vec![], mesh: Some(0), skin: None, trs: None, local: math::IDENTITY, world: math::IDENTITY, extras: None });
    s.roots = vec![0];
    s.materials.push(gltf::Material { base_color_factor: [0.55, 0.57, 0.6, 1.0], roughness: 0.9, ..Default::default() });
    s
}

const GRAPH: &str = "animgraph 1
param speed float 0
param wave bool false
param dx float 0
param dy float 0
layer base
  default idle
  state idle clip idle loop
  state move blend1d speed loop
    at 0 idle
    at 1 walk
    at 2 run
  state strafe blend2d dx dy
    at 0 0 idle
    at 1 0 walk
    at 0 1 run
  transition idle move dur 1.0 when speed > 0.1
layer wave weight 1 mask shR+
  state w clip wave loop
layer lean additive first weight 1 mask spine+
  state l clip sway loop
";

fn opt(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let out = a.first().filter(|x| !x.starts_with("--")).cloned().unwrap_or_else(|| "blend.png".into());
    let (w, h) = opt(&a, "--size").map_or((1600, 900), |s| {
        let (x, y) = s.split_once('x').expect("--size AxB");
        (x.parse().unwrap(), y.parse().unwrap())
    });
    let text = opt(&a, "--graph").map(|p| std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))).unwrap_or_else(|| GRAPH.to_string());
    let graph = Graph::parse(&text).unwrap_or_else(|e| panic!("{e}"));
    let sk = skeleton();
    let lib = clips();
    let mk = |g: &str| Animator::new(Graph::parse(g).unwrap(), sk.clone(), lib.clone()).unwrap();
    // el grafo base (sin capas extra) para la fila 1 y variantes para la fila 2
    let base_only = text.split("layer wave").next().unwrap().to_string();
    let mut figs: Vec<(Animator, [f32; 4], f32, f32)> = vec![];
    for (i, sp) in [0.0f32, 0.5, 1.0, 1.5, 2.0].iter().enumerate() {
        let mut an = mk(&base_only);
        an.force_state(0, "move").unwrap();
        an.set_float("speed", *sp).unwrap();
        an.update(0.0);
        an.update(0.2); // fase común
        let t = i as f32 / 4.0;
        figs.push((an, [0.9 - 0.5 * t, 0.45 + 0.2 * t, 0.3 + 0.5 * t, 1.0], -4.0 + i as f32 * 2.0, -1.6));
    }
    // fila 2: crossfade a medias, saludo enmascarado, aditiva, blend 2D
    let mut cf = mk(&base_only);
    cf.set_float("speed", 1.0).unwrap();
    cf.update(0.0);
    cf.update(0.55); // transición idle->move (1 s) al 55 %
    let mut wv = Animator::new(graph.clone(), sk.clone(), lib.clone()).unwrap();
    wv.force_state(0, "move").unwrap();
    wv.set_float("speed", 1.0).unwrap();
    wv.set_layer_weight("lean", 0.0).unwrap();
    wv.update(0.0);
    wv.update(0.3);
    let mut ad = Animator::new(graph.clone(), sk.clone(), lib.clone()).unwrap();
    ad.force_state(0, "idle").unwrap();
    ad.set_layer_weight("wave", 0.0).unwrap();
    ad.update(0.0);
    ad.update(0.3);
    let mut st = Animator::new(graph, sk.clone(), lib).unwrap();
    st.force_state(0, "strafe").unwrap();
    st.set_float("dx", 0.5).unwrap();
    st.set_float("dy", 0.5).unwrap();
    st.set_layer_weight("wave", 0.0).unwrap();
    st.set_layer_weight("lean", 0.0).unwrap();
    st.update(0.0);
    st.update(0.2);
    for (i, an) in [cf, wv, ad, st].into_iter().enumerate() {
        figs.push((an, [0.85, 0.75 - 0.1 * i as f32, 0.25 + 0.15 * i as f32, 1.0], -3.0 + i as f32 * 2.0, 0.9));
    }
    println!("{} figuras; fila 2: crossfade ({:?}->{:?}), saludo con máscara, aditiva, blend 2D", figs.len(), figs[5].0.state_name(0), figs[5].0.transitioning_to(0));

    let mut r = Renderer::new().expect("wgpu");
    let mut models = vec![];
    for (an, color, x, z) in &figs {
        let mut scene = figure_scene(&sk, *color);
        let rest = a.iter().any(|x| x == "--rest");
        for (j, p) in an.pose().iter().enumerate() {
            let p = if rest { &sk.rest[j] } else { p };
            scene.nodes[j].trs = Some(Trs { t: p.trans, r: p.quat, s: p.scale });
        }
        let mut m = r.load_gltf(&scene, render::gltf_scene::GltfOptions::default());
        m.pose(&r, &scene, None, 0.0, Mat4::from_translation(Vec3::new(*x, 0.0, *z)) * Mat4::from_rotation_y(65f32.to_radians()));
        models.push(m);
    }
    let gscene = ground();
    let gm = r.load_gltf(&gscene, render::gltf_scene::GltfOptions::default());
    let mut inst: Vec<render::Instance> = gm.render_instances(Mat4::IDENTITY);
    for m in &models {
        inst.extend(m.render_instances(Mat4::IDENTITY));
    }
    let eye = Vec3::new(0.0, 6.0, 9.5);
    let cam = Camera { eye, target: Vec3::new(0.0, 0.6, -0.4), near: 0.1, far: 60.0, fov_y: 36f32.to_radians(), projection: render::Projection::Perspective, roll: 0.0 };
    let mut env = Env { clear: [0.42, 0.55, 0.72], lighting: r.lighting, ..Env::default() };
    let opts = FrameOpts::from_cli(&[]);
    env.lighting.apply_cli(&["--no-fog".to_string()]);
    let lights = opts.collect(&[], 8.0, |_, _| 0.0);
    let img = r.render_scene_ex(&inst, &env, &cam, w, h, &Extras { lights: &lights, post: opts.post, tiles: opts.tiles, overlay: None, ui: None });
    std::fs::write(&out, encode_png(w, h, &img)).unwrap();
    println!("escrito {out}");
}
