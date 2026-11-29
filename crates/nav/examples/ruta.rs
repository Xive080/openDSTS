//! Bake de un `.dmap` sintetico, rutas, 30 agentes que se cruzan y capturas headless con `render::debug_draw`.
//!
//! Uso: `cargo run --release -p nav --example ruta -- [MAPA.dmap] [DIRECTORIO_SALIDA]`
//! (por defecto `examples/patio.dmap` y `/tmp/nav_ruta`). Escribe `patio.navmesh` y `ruta_00.png`... y muestra tiempos.
use glam::{Mat4, Vec3};
use nav::{bake_world, AgentParams, BakeParams, Crowd, NavGrid, PathOpts, Pathfinder};
use render::debug_draw::{DebugDraw, GREEN, RED, WHITE, YELLOW};
use render::proc::MeshBuilder;
use render::{assets::Assets, png::encode_png, Camera, Env, Instance, Model, ProcMaterial, Projection, Renderer};
use std::time::Instant;
use world::{Kind, Shape, World};

const W: u32 = 960;
const H: u32 = 540;

fn mk(r: &mut Renderer, b: MeshBuilder, color: [f32; 3]) -> Model {
    let strip = b.to_strip().unwrap();
    r.upload_mesh(&mut Assets::empty(), b.verts.clone(), &strip, &ProcMaterial { color: [color[0], color[1], color[2], 1.0], ..Default::default() })
}

fn solids(r: &mut Renderer, w: &World) -> Vec<(Model, Mat4)> {
    let mut out = vec![];
    for e in &w.entities {
        let (size, col) = match &e.kind {
            Kind::Custom { tag } if tag == "proc:box" => {
                let a: Vec<f32> = e.prop("args").unwrap_or("").split_whitespace().filter_map(|x| x.parse().ok()).collect();
                if a.len() < 3 {
                    continue;
                }
                (Vec3::new(a[0], a[1], a[2]), if a.len() >= 6 { [a[3], a[4], a[5]] } else { [0.6, 0.6, 0.6] })
            }
            Kind::Collider(Shape::Box(h)) => (Vec3::new(h.x, h.y, h.z) * 2.0, [0.5, 0.4, 0.7]),
            Kind::Collider(Shape::Sphere(rad)) => (Vec3::splat(*rad * 1.4), [0.4, 0.6, 0.7]),
            _ => continue,
        };
        let Some(m) = w.world_matrix(&e.name) else { continue };
        // proc:box tiene la base en el origen; los colliders estan centrados
        let down = if matches!(e.kind, Kind::Custom { .. }) { 0.0 } else { -size.y * 0.5 };
        out.push((mk(r, MeshBuilder::cuboid(size.x, size.y, size.z, 1.0), col), Mat4::from_cols_array(&m.0) * Mat4::from_translation(Vec3::new(0.0, down, 0.0))));
    }
    out
}

fn overlay(g: &NavGrid, c: &Crowd, show_paths: bool) -> DebugDraw {
    let mut d = DebugDraw::new();
    for j in 0..g.height_cells() {
        for i in 0..g.width() {
            let p = g.center3(i, j);
            if !g.walkable(i, j) {
                d.cross(Vec3::new(p[0], 0.08, p[2]), 0.14, RED);
            } else if g.weight(i, j) > 0 {
                d.cross(Vec3::new(p[0], p[1] + 0.08, p[2]), 0.14, YELLOW);
            }
        }
    }
    if show_paths {
        for a in &c.agents {
            let pts = a.path();
            for k in a.next_index().saturating_sub(1)..pts.len().saturating_sub(1) {
                d.line(Vec3::from(pts[k]) + Vec3::Y * 0.1, Vec3::from(pts[k + 1]) + Vec3::Y * 0.1, GREEN);
            }
            if let Some(g) = a.goal() {
                d.cross(Vec3::from(g) + Vec3::Y * 0.1, 0.3, WHITE);
            }
        }
    }
    d
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let src = match args.first() {
        Some(p) => std::fs::read_to_string(p).unwrap_or_else(|e| {
            eprintln!("no puedo leer {p}: {e}");
            std::process::exit(1)
        }),
        None => include_str!("patio.dmap").to_string(),
    };
    let out_dir = args.get(1).cloned().unwrap_or_else(|| "/tmp/nav_ruta".into());
    std::fs::create_dir_all(&out_dir).unwrap();
    let world = World::parse(&src).unwrap_or_else(|e| {
        eprintln!("mapa invalido: {e}");
        std::process::exit(1)
    });
    let t = Instant::now();
    let grid = bake_world(&world, &BakeParams { cell: 0.5, agent_radius: 0.4, ..Default::default() }).unwrap_or_else(|e| {
        eprintln!("bake: {e}");
        std::process::exit(1)
    });
    println!("bake: {}x{} celdas, {} navegables, {:.1} ms", grid.width(), grid.height_cells(), grid.walkable_count(), t.elapsed().as_secs_f64() * 1e3);
    let text = grid.to_text();
    let file = format!("{out_dir}/patio.navmesh");
    std::fs::write(&file, &text).unwrap();
    assert_eq!(NavGrid::from_text(&text).unwrap(), grid, "ida y vuelta del formato");
    println!("guardado {file} ({} bytes)", text.len());

    // 30 agentes: oeste->este y este->oeste, por el hueco del muro
    let e = grid.extent();
    let (x0, x1, zc) = (e[0] + 3.0, e[2] - 3.0, (e[1] + e[3]) * 0.5);
    let mut pf = Pathfinder::new();
    let mut crowd = Crowd::new();
    let opts = PathOpts { allow_partial: true, ..Default::default() };
    for k in 0..30usize {
        let z = zc - 9.0 + (k / 2) as f32 * 1.2;
        let west = k % 2 == 0;
        let (sx, gx) = if west { (x0, x1) } else { (x1, x0) };
        let start = grid.nearest_point([sx, 0.0, z], 12).expect("sin suelo cerca");
        let i = crowd.add(start, AgentParams { max_speed: 2.5 + (k % 3) as f32 * 0.3, ..Default::default() });
        if let Err(e) = crowd.move_to(i, [gx, 0.0, zc + 9.0 - (k / 2) as f32 * 1.2], &mut pf, &grid, &opts) {
            println!("agente {k}: {e}");
        }
    }
    // tiempos
    let t = Instant::now();
    let n = 2000;
    let mut exp = 0;
    for k in 0..n {
        let z = zc - 10.0 + (k % 20) as f32;
        if let Ok(p) = pf.find(&grid, [x0, 0.0, z], [x1, 0.0, zc + 8.0 - (k % 7) as f32], &opts) {
            exp += p.expanded;
        }
    }
    println!("{n} rutas: {:.1} us/ruta ({} nodos/ruta)", t.elapsed().as_secs_f64() * 1e6 / n as f64, exp / n);
    let t = Instant::now();
    let mut probe = Crowd::new();
    probe.agents = crowd.agents.clone();
    for _ in 0..600 {
        probe.update(1.0 / 60.0, &grid);
    }
    println!("30 agentes: {:.1} us/paso", t.elapsed().as_secs_f64() * 1e6 / 600.0);

    let mut r = Renderer::new().expect("wgpu");
    println!("GPU: {}", r.adapter_name);
    let parts = solids(&mut r, &world);
    let body = mk(&mut r, MeshBuilder::cylinder(0.35, 1.5, 14, 1.0), [0.9, 0.3, 0.25]);
    let body2 = mk(&mut r, MeshBuilder::cylinder(0.35, 1.5, 14, 1.0), [0.25, 0.4, 0.95]);
    let cam = Camera { eye: Vec3::new(0.0, 33.0, 22.0), target: Vec3::new(0.0, 0.0, 0.0), near: 0.5, far: 200.0, fov_y: 45f32.to_radians(), projection: Projection::Perspective, roll: 0.0 };
    let shot = |r: &mut Renderer, c: &Crowd, paths: bool, frame: usize| {
        let dd = overlay(&grid, c, paths);
        let dbg = r.upload_debug(&dd, render::debug_draw::pixel_thickness(2.5, (cam.eye - cam.target).length(), cam.fov_y, H));
        let mut insts: Vec<Instance> = parts.iter().map(|(m, x)| Instance { model: m, xf: Some(*x) }).collect();
        for (k, a) in c.agents.iter().enumerate() {
            insts.push(Instance { model: if k % 2 == 0 { &body } else { &body2 }, xf: Some(Mat4::from_translation(Vec3::from(a.pos))) });
        }
        for m in &dbg {
            insts.push(Instance { model: m, xf: Some(Mat4::IDENTITY) });
        }
        let rgba = r.render_scene(&insts, &Env::default(), &cam, W, H);
        let f = format!("{out_dir}/ruta_{frame:02}.png");
        std::fs::write(&f, encode_png(W, H, &rgba)).unwrap();
        println!("captura {f}");
    };
    shot(&mut r, &crowd, true, 0);
    for (frame, steps) in [(1usize, 180), (2, 180), (3, 1440)] {
        for _ in 0..steps {
            crowd.update(1.0 / 60.0, &grid);
        }
        shot(&mut r, &crowd, frame < 3, frame);
    }
    let arrived = crowd.agents.iter().filter(|a| a.state == nav::AgentState::Arrived).count();
    let blocked = crowd.agents.iter().filter(|a| a.state == nav::AgentState::Blocked).count();
    println!("llegados: {arrived}/{} (bloqueados: {blocked})", crowd.agents.len());
}
