//! Renderiza una escena sintética sin ventana con cada modo de cámara, transiciones a mitad, efectos y una ruta,
//! y guarda PNG sueltos y una hoja de contacto.
//!
//! Uso: `cargo run -p camera --example modos -- [DIRECTORIO_SALIDA]` (por defecto `/tmp/camera_modos`).
//! Escena: suelo, un cuarto con pared trasera (la cámara en tercera persona choca con ella), cajas de colores,
//! un "jugador" (cilindro + cabeza) y un "NPC". Sin assets del juego.
use camera::effects::{Punch, Shake};
use camera::modes::{FirstPerson, FixedZone, Isometric, Orbit, RailCamera, Side, ThirdPerson};
use camera::{CameraCollider, CameraCtx, CameraMode, CameraPath, CameraPose, CameraRig, Curve, Interp, PathMode, TransitionSpec};
use camera::modes::fixed_zone::LookFollow;
use glam::{Mat4, Vec3};
use render::proc::MeshBuilder;
use render::{assets::Assets, png::encode_png, Env, Instance, Model, ProcMaterial, Renderer};

const W: u32 = 480;
const H: u32 = 270;

/// Cajas alineadas a los ejes que bloquean la cámara.
struct Boxes(Vec<(Vec3, Vec3)>);
impl CameraCollider for Boxes {
    fn raycast(&self, o: Vec3, d: Vec3, max: f32) -> Option<f32> {
        let mut best: Option<f32> = None;
        for (lo, hi) in &self.0 {
            let (mut t0, mut t1) = (0.0f32, max);
            let mut ok = true;
            for a in 0..3 {
                if d[a].abs() < 1e-8 {
                    if o[a] < lo[a] || o[a] > hi[a] { ok = false; break; }
                } else {
                    let (mut a0, mut a1) = ((lo[a] - o[a]) / d[a], (hi[a] - o[a]) / d[a]);
                    if a0 > a1 { std::mem::swap(&mut a0, &mut a1); }
                    t0 = t0.max(a0);
                    t1 = t1.min(a1);
                    if t0 > t1 { ok = false; break; }
                }
            }
            if ok && t0 > 0.0 { best = Some(best.map_or(t0, |b| b.min(t0))); }
        }
        best
    }
}

struct Scene {
    parts: Vec<(Model, Mat4)>,
    player: Model,
    head: Model,
    npc: Model,
}

fn mk(r: &mut Renderer, a: &mut Assets, b: MeshBuilder, color: [f32; 3]) -> Model {
    let strip = b.to_strip().unwrap();
    r.upload_mesh(a, b.verts.clone(), &strip, &ProcMaterial { color: [color[0], color[1], color[2], 1.0], ..Default::default() })
}

fn build(r: &mut Renderer) -> (Scene, Boxes) {
    let mut a = Assets::empty();
    let mut parts = Vec::new();
    let mut col = Vec::new();
    let mut add = |r: &mut Renderer, lo: Vec3, hi: Vec3, c: [f32; 3], solid: bool| {
        let s = hi - lo;
        let m = mk(r, &mut a, MeshBuilder::cuboid(s.x, s.y, s.z, 1.0), c);
        parts.push((m, Mat4::from_translation((lo + hi) * 0.5)));
        if solid { col.push((lo, hi)); }
    };
    add(r, Vec3::new(-40.0, -0.2, -40.0), Vec3::new(40.0, 0.0, 40.0), [0.35, 0.45, 0.3], false);
    add(r, Vec3::new(-8.0, 0.0, 3.0), Vec3::new(8.0, 3.5, 3.5), [0.75, 0.7, 0.6], true); // pared trasera
    add(r, Vec3::new(-8.0, 0.0, -12.0), Vec3::new(8.0, 3.5, -11.5), [0.6, 0.65, 0.8], true); // pared del fondo
    add(r, Vec3::new(-8.0, 0.0, -12.0), Vec3::new(-7.5, 3.5, 3.0), [0.8, 0.55, 0.55], true);
    add(r, Vec3::new(7.5, 0.0, -12.0), Vec3::new(8.0, 3.5, 3.0), [0.55, 0.75, 0.55], true);
    for (i, (x, z)) in [(-4.0, -4.0), (4.0, -6.0), (-3.0, -9.0), (5.0, -2.0)].into_iter().enumerate() {
        let h = 1.0 + i as f32 * 0.6;
        add(r, Vec3::new(x - 0.7, 0.0, z - 0.7), Vec3::new(x + 0.7, h, z + 0.7), [0.9 - 0.15 * i as f32, 0.45 + 0.1 * i as f32, 0.25 + 0.15 * i as f32], true);
    }
    let player = mk(r, &mut a, MeshBuilder::cylinder(0.35, 1.5, 16, 1.0), [0.9, 0.2, 0.2]);
    let head = mk(r, &mut a, MeshBuilder::cuboid(0.35, 0.3, 0.35, 1.0), [0.95, 0.85, 0.3]);
    let npc = mk(r, &mut a, MeshBuilder::cylinder(0.35, 1.6, 16, 1.0), [0.2, 0.3, 0.95]);
    (Scene { parts, player, head, npc }, Boxes(col))
}

const NPC_POS: Vec3 = Vec3::new(4.0, 0.0, -9.0);

/// `hide_wall` omite la pared trasera (índice 1) para las vistas laterales, que se colocan detrás de ella.
fn draw(r: &Renderer, sc: &Scene, pose: &CameraPose, player: Vec3, hide_wall: bool) -> Vec<u8> {
    let mut insts: Vec<Instance> = sc.parts.iter().enumerate().filter(|(i, _)| !(hide_wall && *i == 1)).map(|(_, (m, x))| Instance { model: m, xf: Some(*x) }).collect();
    if !pose.hide_target {
        insts.push(Instance { model: &sc.player, xf: Some(Mat4::from_translation(player)) });
        insts.push(Instance { model: &sc.head, xf: Some(Mat4::from_translation(player + Vec3::new(0.0, 1.65, -0.25))) });
    }
    insts.push(Instance { model: &sc.npc, xf: Some(Mat4::from_translation(NPC_POS)) });
    r.render_scene(&insts, &Env::default(), &pose.to_render(), W, H)
}

struct Out {
    dir: std::path::PathBuf,
    tiles: Vec<(String, Vec<u8>)>,
}
impl Out {
    fn save(&mut self, name: &str, rgba: Vec<u8>) {
        std::fs::write(self.dir.join(format!("{:02}_{name}.png", self.tiles.len())), encode_png(W, H, &rgba)).unwrap();
        self.tiles.push((name.to_string(), rgba));
    }
}

fn settle(rig: &mut CameraRig, ctx: &CameraCtx, secs: f32) {
    for _ in 0..(secs * 60.0) as usize { rig.update(ctx, 1.0 / 60.0); }
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "/tmp/camera_modos".into());
    std::fs::create_dir_all(&dir).unwrap();
    let mut r = Renderer::new().expect("wgpu");
    println!("GPU: {}", r.adapter_name);
    let (sc, boxes) = build(&mut r);
    let mut out = Out { dir: dir.into(), tiles: Vec::new() };
    let mut ctx = CameraCtx::at(Vec3::new(0.0, 0.0, 0.0), &boxes);
    ctx.aim_pitch = -0.15;
    let pl = ctx.target_pos;
    let rigof = |m: Box<dyn CameraMode>| CameraRig::new(m);

    // --- un cuadro por modo
    let mut rig = rigof(Box::new(ThirdPerson::default()));
    settle(&mut rig, &ctx, 2.0);
    out.save("tercera_persona_con_pared_detras", draw(&r, &sc, rig.pose(), pl, false));

    let mut c2 = ctx;
    c2.target_pos = Vec3::new(0.0, 0.0, -4.0);
    let mut rig = rigof(Box::new(ThirdPerson::default().with_shoulder(0.8)));
    settle(&mut rig, &c2, 2.0);
    out.save("tercera_persona_hombro_derecho", draw(&r, &sc, rig.pose(), c2.target_pos, false));

    let mut rig = rigof(Box::new(FirstPerson::default()));
    settle(&mut rig, &ctx, 1.0);
    out.save("primera_persona_sin_modelo", draw(&r, &sc, rig.pose(), pl, false));

    let zona = FixedZone::new(Vec3::new(-6.0, 3.0, 1.5), Vec3::new(0.0, 1.0, -6.0), 60f32.to_radians()).following(LookFollow::default());
    let mut c3 = ctx;
    c3.target_pos = Vec3::new(3.0, 0.0, -3.0);
    let mut rig = rigof(Box::new(zona));
    settle(&mut rig, &c3, 2.0);
    out.save("zona_fija_siguiendo_con_la_mirada", draw(&r, &sc, rig.pose(), c3.target_pos, false));

    let mut c4 = ctx;
    c4.target_pos = Vec3::new(2.0, 0.0, -6.0);
    let mut rig = rigof(Box::new(RailCamera::new(vec![Vec3::new(-6.5, 2.5, 2.0), Vec3::new(6.5, 2.5, 2.0)], 60f32.to_radians())));
    settle(&mut rig, &c4, 2.0);
    out.save("carril", draw(&r, &sc, rig.pose(), c4.target_pos, false));

    let mut side = Side::default();
    side.distance = 14.0;
    side.plane_point = Vec3::new(0.0, 0.0, -3.0);
    let mut rig = rigof(Box::new(side.clone()));
    let mut c5 = ctx;
    c5.target_pos = Vec3::new(-2.0, 0.0, -3.0);
    settle(&mut rig, &c5, 2.0);
    out.save("lateral_perspectiva", draw(&r, &sc, rig.pose(), c5.target_pos, true));

    let mut rig = rigof(Box::new(side.orthographic(7.0)));
    settle(&mut rig, &c5, 2.0);
    out.save("lateral_ortografica", draw(&r, &sc, rig.pose(), c5.target_pos, true));

    let mut rig = rigof(Box::new(Isometric::default()));
    settle(&mut rig, &c5, 2.0);
    out.save("isometrica_ortografica", draw(&r, &sc, rig.pose(), c5.target_pos, false));

    let mut iso = Isometric::default();
    iso.ortho_height = None;
    iso.distance = 20.0;
    iso.rotate_step(2);
    let mut rig = rigof(Box::new(iso));
    settle(&mut rig, &c5, 2.0);
    out.save("tactica_perspectiva_girada_90", draw(&r, &sc, rig.pose(), c5.target_pos, false));

    let mut orb = Orbit::new(Vec3::new(0.0, 1.0, -4.0), 22.0);
    orb.orbit(0.9, -0.5);
    let mut rig = rigof(Box::new(orb));
    settle(&mut rig, &ctx, 0.5);
    out.save("orbita_libre", draw(&r, &sc, rig.pose(), pl, false));

    // --- transiciones a mitad (t = 0.5 s de 1.0 s, smoothstep + esférica)
    let mid = |from: Box<dyn CameraMode>, to: Box<dyn CameraMode>, c: &CameraCtx, interp: Interp| {
        let mut rig = CameraRig::new(from);
        settle(&mut rig, c, 1.5);
        rig.request(to, TransitionSpec::new(1.0, Curve::SmoothStep, interp));
        settle(&mut rig, c, 0.5);
        let p = *rig.pose();
        (p, rig.transition_progress())
    };
    let (p, pr) = mid(Box::new(ThirdPerson::default()), Box::new(Isometric::default()), &c5, Interp::Spherical);
    println!("transicion tercera->isometrica: progreso {pr:?}");
    out.save("transicion_tercera_a_isometrica_ortografica_mitad", draw(&r, &sc, &p, c5.target_pos, false));
    let (p, _) = mid(Box::new(ThirdPerson::default()), Box::new(FirstPerson::default()), &c3, Interp::Linear);
    out.save("transicion_tercera_a_primera_mitad", draw(&r, &sc, &p, c3.target_pos, false));
    let (p, _) = mid(Box::new(FixedZone::new(Vec3::new(-6.0, 3.0, 1.5), Vec3::new(0.0, 1.0, -6.0), 1.0)), Box::new(Side::default().orthographic(7.0)), &c5, Interp::Spherical);
    out.save("transicion_zona_a_lateral_ortografica_mitad", draw(&r, &sc, &p, c5.target_pos, true));
    let mut o2 = Orbit::new(Vec3::new(0.0, 1.0, -4.0), 16.0);
    o2.orbit(0.0, -0.3);
    let (p, _) = mid(Box::new(o2), Box::new(Orbit { yaw: 3.0, ..Orbit::new(Vec3::new(0.0, 1.0, -4.0), 16.0) }), &c5, Interp::Spherical);
    out.save("transicion_orbita_media_vuelta_esferica", draw(&r, &sc, &p, c5.target_pos, false));

    // --- efectos sobre tercera persona
    let mut c6 = ctx;
    c6.target_pos = Vec3::new(0.0, 0.0, -4.0);
    let base = || { let mut g = CameraRig::new(Box::new(ThirdPerson::default())); settle(&mut g, &c6, 1.5); g };
    let mut g = base();
    g.effects.add_shake(Shake::new(0.25, 14.0, 1.0));
    settle(&mut g, &c6, 0.13);
    out.save("efecto_temblor", draw(&r, &sc, g.pose(), c6.target_pos, false));
    let mut g = base();
    g.effects.set_roll(0.25, 0.05);
    settle(&mut g, &c6, 0.6);
    out.save("efecto_roll_0_25_rad", draw(&r, &sc, g.pose(), c6.target_pos, false));
    let mut g = base();
    g.effects.add_punch(Punch::new(-0.5, 0.05, 0.5));
    settle(&mut g, &c6, 0.05);
    out.save("efecto_golpe_de_fov_acercar", draw(&r, &sc, g.pose(), c6.target_pos, false));
    let mut g = base();
    g.effects.look_at(NPC_POS + Vec3::Y * 1.2, 0.3, 1.0);
    settle(&mut g, &c6, 0.6);
    out.save("efecto_mirar_al_npc", draw(&r, &sc, g.pose(), c6.target_pos, false));

    // --- ruta de cinemática (a mitad) con retorno por push/pop
    let ruta = CameraPath::parse("0 -7 2 2 0 1 -6 55\n2 -3 6 -2 3 1 -8 45 @arriba\n4 6 2 -6 4 1.2 -9 35").unwrap();
    let mut g = CameraRig::new(Box::new(ThirdPerson::default()));
    settle(&mut g, &c6, 1.0);
    g.push(Box::new(PathMode::new(ruta)), TransitionSpec::smooth(0.5));
    settle(&mut g, &c6, 2.5);
    let ev: Vec<String> = g.take_path_events().into_iter().map(|e| e.name).collect();
    println!("eventos de ruta hasta 2.5 s: {ev:?}");
    out.save("ruta_cinematica_a_los_2_5_s", draw(&r, &sc, g.pose(), c6.target_pos, false));
    g.pop(TransitionSpec::smooth(0.5));
    settle(&mut g, &c6, 1.5);
    out.save("vuelta_a_la_camara_de_juego_tras_pop", draw(&r, &sc, g.pose(), c6.target_pos, false));

    // --- hoja de contacto (3 columnas)
    let cols = 3usize;
    for (n, chunk) in out.tiles.chunks(cols * 4).enumerate() {
        let rows = chunk.len().div_ceil(cols);
        let (sw, sh) = (W as usize * cols, H as usize * rows);
        let mut sheet = vec![0u8; sw * sh * 4];
        for (i, (_, img)) in chunk.iter().enumerate() {
            let (cx, cy) = ((i % cols) * W as usize, (i / cols) * H as usize);
            for y in 0..H as usize {
                let dst = ((cy + y) * sw + cx) * 4;
                sheet[dst..dst + W as usize * 4].copy_from_slice(&img[y * W as usize * 4..(y + 1) * W as usize * 4]);
            }
        }
        let p = out.dir.join(format!("hoja_{n}.png"));
        std::fs::write(&p, encode_png(sw as u32, sh as u32, &sheet)).unwrap();
        println!("{} -> {}", chunk.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", "), p.display());
    }
}
