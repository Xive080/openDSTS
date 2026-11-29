//! Uso: render_particles [salida.png] [--ortho] [--fog] [--time s] [--size AxB] [--seed n] [--only humo|chispas|lluvia]
//! Humo (alfa con atlas procedural), chispas (aditivo alargado, disco suave) y lluvia (alfa alargada) con pilares delante
//! para comprobar la prueba de profundidad. Captura headless determinista.
use glam::{Mat4, Vec3};
use particles::{Library, ParticleSystem};
use render::{assets::Assets, png::encode_png, proc::MeshBuilder, Camera, Env, Instance, ParticleBatch, ParticleBlend, ParticleSprite, ProcMaterial, Projection, Renderer};

const FX: &str = "particles 1
effect humo
  shape sphere 0.12
  rate 22
  life 2.2 3.2
  speed 0.35 0.7
  dir 0 1 0
  spread 12
  gravity 0 0.25 0
  drag 0.4
  size 0.9 1.4
  size_curve 0:0.35 1:2.2
  color 0.5 0.5 0.53 0.9
  color_curve 0:1,1,1,0 0.15:1,1,1,1 1:0.8,0.8,0.8,0
  rot 0 360
  spin -25 25
  texture puff
  atlas 2 2 random
end
effect chispas
  shape cone 35 0.05
  burst 0 40
  duration 1.4
  loop 1
  life 0.5 1.1
  speed 3 6
  gravity 0 -9 0
  size 0.1 0.16
  color 3 1.7 0.45 1
  color_curve 0:1,1,1,1 0.7:1,0.8,0.5,1 1:0.6,0.2,0.1,0
  blend additive
  stretch 0.3
end
effect lluvia
  shape box 9 0.1 9
  rate 500
  life 0.75
  speed 8 9.5
  dir 0 -1 0
  spread 3
  size 0.05
  color 0.7 0.8 1 0.8
  stretch 0.8
  max 3000
end
effect brasas
  shape sphere 0.25
  rate 14
  life 1.5 2.5
  speed 0.1 0.3
  gravity 0 0.5 0
  size 0.3 0.5
  color 1.6 0.8 0.25 0.9
  color_curve 0:1,1,1,0 0.3:1,1,1,1 1:1,0.6,0.4,0
  blend additive
end
";

fn opt(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}

/// Atlas 2x2 de nubes: cada celda es una mancha con borde ruidoso (determinista).
fn puff_atlas() -> (Vec<u8>, u32) {
    let (cell, n) = (64u32, 2u32);
    let s = cell * n;
    let mut px = vec![255u8; (s * s * 4) as usize];
    let hash = |x: i32, y: i32, k: i32| -> f32 {
        let mut h = (x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263) ^ k.wrapping_mul(1274126177)) as u32;
        h = (h ^ (h >> 13)).wrapping_mul(1274126177);
        ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
    };
    for y in 0..s {
        for x in 0..s {
            let (cx, cy) = ((x / cell) as i32, (y / cell) as i32);
            let k = cy * 2 + cx;
            let (u, v) = (((x % cell) as f32 + 0.5) / cell as f32 * 2.0 - 1.0, ((y % cell) as f32 + 0.5) / cell as f32 * 2.0 - 1.0);
            let ang = v.atan2(u);
            let r = (u * u + v * v).sqrt();
            let wob = 0.62 + 0.18 * (ang * (2.0 + k as f32) + k as f32).sin() + 0.1 * (ang * 5.0 + k as f32 * 2.0).cos();
            let n1 = hash((x / 4) as i32, (y / 4) as i32, k);
            let a = (1.0 - (r / wob).powf(2.2)).clamp(0.0, 1.0) * (0.75 + 0.25 * n1);
            let g = 215.0 + 40.0 * (1.0 - r.min(1.0));
            let i = ((y * s + x) * 4) as usize;
            px[i] = g as u8;
            px[i + 1] = g as u8;
            px[i + 2] = (g + 4.0).min(255.0) as u8;
            px[i + 3] = (a * 255.0) as u8;
        }
    }
    (px, s)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let out = a.first().filter(|x| !x.starts_with("--")).cloned().unwrap_or_else(|| "particulas.png".into());
    let (w, h) = opt(&a, "--size").map_or((1280, 720), |s| {
        let (x, y) = s.split_once('x').expect("--size AxB");
        (x.parse().unwrap(), y.parse().unwrap())
    });
    let secs: f32 = opt(&a, "--time").map_or(3.5, |s| s.parse().unwrap());
    let seed: u64 = opt(&a, "--seed").map_or(7, |s| s.parse().unwrap());
    let only = opt(&a, "--only");
    let fog = a.iter().any(|x| x == "--fog");
    let ortho = a.iter().any(|x| x == "--ortho");

    let mut r = Renderer::new().expect("wgpu");
    println!("GPU: {}", r.adapter_name);
    let mut assets = Assets::empty();

    // escena: suelo y pilares
    let mut models = Vec::new();
    let mut add = |r: &mut Renderer, mb: MeshBuilder, color: [f32; 4]| {
        let strip = mb.to_strip().unwrap();
        models.push(r.upload_mesh(&mut assets, mb.verts, &strip, &ProcMaterial { color, ..Default::default() }));
    };
    add(&mut r, MeshBuilder::cuboid(24.0, 0.2, 24.0, 4.0).transform(Mat4::from_translation(Vec3::new(0.0, -0.2, 0.0))), [0.30, 0.34, 0.28, 1.0]);
    add(&mut r, MeshBuilder::cuboid(0.6, 3.0, 0.6, 1.0).transform(Mat4::from_translation(Vec3::new(-1.2, 0.0, 1.6))), [0.62, 0.5, 0.4, 1.0]);
    add(&mut r, MeshBuilder::cuboid(0.6, 2.0, 0.6, 1.0).transform(Mat4::from_translation(Vec3::new(2.6, 0.0, 0.4))), [0.5, 0.55, 0.65, 1.0]);
    add(&mut r, MeshBuilder::cuboid(1.4, 0.5, 1.4, 1.0).transform(Mat4::from_translation(Vec3::new(0.0, 0.0, -0.2))), [0.35, 0.3, 0.3, 1.0]);
    let insts: Vec<Instance> = models.iter().map(|m| Instance { model: m, xf: Some(Mat4::IDENTITY) }).collect();

    // partículas
    let lib = Library::parse(FX).expect("efectos");
    let mut ps = ParticleSystem::new(lib, seed);
    let want = |n: &str| only.as_deref().is_none_or(|o| o == n);
    if want("humo") { ps.spawn_at("humo", Vec3::new(-0.4, 0.5, -0.2)).unwrap(); ps.spawn_at("brasas", Vec3::new(-0.4, 0.5, -0.2)).unwrap(); }
    if want("chispas") { ps.spawn_at("chispas", Vec3::new(1.2, 0.5, 0.8)).unwrap(); }
    if want("lluvia") { ps.spawn_at("lluvia", Vec3::new(0.0, 6.0, 0.0)).unwrap(); }
    let steps = (secs * 60.0).round() as usize;
    for _ in 0..steps {
        ps.update(1.0 / 60.0);
    }
    println!("{} particulas vivas en {} instancias", ps.particle_count(), ps.instance_count());

    let (px, ts) = puff_atlas();
    let puff = r.upload_particle_texture(&px, ts, ts).unwrap();
    let batches: Vec<ParticleBatch> = ps
        .batches()
        .into_iter()
        .map(|b| ParticleBatch {
            blend: if b.blend == particles::Blend::Additive { ParticleBlend::Additive } else { ParticleBlend::Alpha },
            texture: (b.texture.as_deref() == Some("puff")).then(|| puff.clone()),
            sprites: b.sprites.iter().map(|s| ParticleSprite { pos: s.pos, size: s.size, rot: s.rot, color: s.color, uv: s.uv, vel: s.vel, stretch: s.stretch }).collect(),
        })
        .collect();
    r.set_particles(batches);

    let target = Vec3::new(0.2, 1.4, 0.3);
    let mut cam = Camera { eye: Vec3::new(5.5, 3.2, 8.5), target, near: 0.1, far: 80.0, fov_y: 42f32.to_radians(), projection: Projection::Perspective, roll: 0.0 };
    if ortho {
        cam.eye = target + (cam.eye - target).normalize() * 30.0;
        cam.projection = Projection::Orthographic { height: 8.0 };
    }
    let mut env = Env { clear: [0.46, 0.58, 0.74], ..Env::default() };
    if fog {
        env.fog_color = [0.62, 0.66, 0.72];
        env.fog_start = 6.0;
        env.fog_end = 16.0;
    }
    let img = r.render_scene(&insts, &env, &cam, w, h);
    std::fs::write(&out, encode_png(w, h, &img)).unwrap();
    println!("escrito {out}");
}
