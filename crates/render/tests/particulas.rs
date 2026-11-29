//! Billboards de partículas en GPU (headless): profundidad, orden estable, cámaras perspectiva/ortográfica, aditivo,
//! determinismo y entradas inválidas.
use glam::{Mat4, Vec3};
use render::{proc::MeshBuilder, Assets, Camera, Env, Instance, Model, ParticleBatch, ParticleBlend, ParticleSprite, ProcMaterial, Projection, Renderer};

const W: u32 = 96;
const H: u32 = 96;

fn sprite(pos: [f32; 3], size: f32, color: [f32; 4]) -> ParticleSprite {
    ParticleSprite { pos, size, rot: 0.0, color, uv: [0.0, 0.0, 1.0, 1.0], vel: [0.0; 3], stretch: 0.0 }
}
fn batch(blend: ParticleBlend, sprites: Vec<ParticleSprite>) -> ParticleBatch {
    ParticleBatch { blend, texture: None, sprites }
}
fn cam(ortho: bool) -> Camera {
    let mut c = Camera { eye: Vec3::new(0.0, 1.0, 6.0), target: Vec3::new(0.0, 1.0, 0.0), near: 0.1, far: 50.0, fov_y: 0.8, projection: Projection::Perspective, roll: 0.0 };
    if ortho {
        c.projection = Projection::Orthographic { height: 4.0 };
    }
    c
}
fn px(img: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * W + x) * 4) as usize;
    [img[i], img[i + 1], img[i + 2]]
}
fn box_model(r: &mut Renderer) -> Model {
    let mb = MeshBuilder::cuboid(2.0, 2.0, 2.0, 1.0);
    let strip = mb.to_strip().unwrap();
    r.upload_mesh(&mut Assets::empty(), mb.verts, &strip, &ProcMaterial { color: [0.5, 0.5, 0.5, 1.0], ..Default::default() })
}
fn draw(r: &Renderer, with_box: Option<&Model>, ortho: bool) -> Vec<u8> {
    let insts: Vec<Instance> = with_box.iter().map(|m| Instance { model: m, xf: Some(Mat4::IDENTITY) }).collect();
    r.render_scene(&insts, &Env::default(), &cam(ortho), W, H)
}
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

#[test]
fn profundidad_delante_y_detras() {
    let mut r = Renderer::new().expect("wgpu");
    let m = box_model(&mut r);
    let base = draw(&r, Some(&m), false);
    r.set_particles(vec![batch(ParticleBlend::Alpha, vec![sprite([0.0, 1.0, 2.5], 1.2, RED)])]);
    let delante = draw(&r, Some(&m), false);
    let c = px(&delante, W / 2, H / 2);
    assert!(c[0] > 200 && c[1] < 60 && c[2] < 60, "delante de la caja debe verse rojo: {c:?}");
    r.set_particles(vec![batch(ParticleBlend::Alpha, vec![sprite([0.0, 1.0, -2.5], 1.2, RED)])]);
    let detras = draw(&r, Some(&m), false);
    assert_eq!(px(&detras, W / 2, H / 2), px(&base, W / 2, H / 2), "detrás de la caja no se ve");
    r.clear_particles();
    assert!(draw(&r, Some(&m), false) == base, "clear_particles restaura la imagen");
}

#[test]
fn disco_suave_sin_textura() {
    let r = Renderer::new().expect("wgpu");
    let vacio = draw(&r, None, false);
    r.set_particles(vec![batch(ParticleBlend::Alpha, vec![sprite([0.0, 1.0, 0.0], 2.0, RED)])]);
    let img = draw(&r, None, false);
    let (c, b) = (px(&img, W / 2, H / 2), px(&vacio, W / 2, H / 2));
    assert!(c[0] > b[0] + 30 && c[1] < b[1], "el centro del disco es rojo y el fondo no: {c:?} vs {b:?}");
    // fuera del disco (esquina) no cambia; en el borde interior el rojo cae suavemente
    assert_eq!(px(&img, 2, 2), px(&vacio, 2, 2));
    let medio = px(&img, W / 2 + 14, H / 2);
    assert!(medio[1] > c[1] || medio[0] < c[0], "el alfa baja hacia el borde");
}

#[test]
fn orden_alfa_estable_ante_cualquier_orden_de_entrada() {
    let r = Renderer::new().expect("wgpu");
    let lejos = sprite([0.0, 1.0, -1.0], 1.6, RED);
    let cerca = sprite([0.1, 1.0, 1.0], 1.6, [0.0, 0.0, 1.0, 0.7]);
    r.set_particles(vec![batch(ParticleBlend::Alpha, vec![lejos, cerca])]);
    let a = draw(&r, None, false);
    r.set_particles(vec![batch(ParticleBlend::Alpha, vec![cerca, lejos])]);
    let b = draw(&r, None, false);
    assert!(a == b, "el resultado no depende del orden de entrada");
    // y el de delante (azul) domina donde ambos se solapan
    let c = px(&a, W / 2 + 2, H / 2);
    assert!(c[2] > c[0], "azul por delante: {c:?}");
    for _ in 0..3 {
        assert!(draw(&r, None, false) == a, "varios renders por proceso, mismos bytes");
    }
}

#[test]
fn ortografica_y_aditivo() {
    let mut r = Renderer::new().expect("wgpu");
    let vacio = draw(&r, None, true);
    r.set_particles(vec![batch(ParticleBlend::Additive, vec![sprite([0.0, 1.0, 1.0], 1.5, [0.5, 0.5, 0.0, 1.0])])]);
    let img = draw(&r, None, true);
    let (c, b) = (px(&img, W / 2, H / 2), px(&vacio, W / 2, H / 2));
    assert!(c[0] > b[0] && c[1] > b[1] && c[2] >= b[2].saturating_sub(2), "aditivo suma color: {c:?} vs {b:?}");
    assert!(c[0] > b[0] + 20);
    // la caja ortográfica tapa lo que queda detrás
    r.clear_particles();
    let m = box_model(&mut r);
    let base = draw(&r, Some(&m), true);
    r.set_particles(vec![batch(ParticleBlend::Alpha, vec![sprite([0.0, 1.0, -3.0], 1.0, RED)])]);
    assert!(draw(&r, Some(&m), true) == base);
}

#[test]
fn alargado_sigue_la_velocidad() {
    let r = Renderer::new().expect("wgpu");
    let vacio = draw(&r, None, false);
    let mut s = sprite([0.0, 1.0, 0.0], 0.1, [1.0, 1.0, 1.0, 1.0]);
    s.vel = [0.0, -2.0, 0.0];
    s.stretch = 3.0; // largo 0.1 * (1 + 6) = 0.7 m en vertical
    r.set_particles(vec![batch(ParticleBlend::Additive, vec![s])]);
    let img = draw(&r, None, false);
    let cambia = |x: u32, y: u32| px(&img, x, y) != px(&vacio, x, y);
    let (mut vert, mut hor) = (0, 0);
    for d in 0..40 {
        vert += cambia(W / 2, H / 2 + d - 20) as u32;
        hor += cambia(W / 2 + d - 20, H / 2) as u32;
    }
    assert!(vert > hor * 2, "el trazo es vertical: vert={vert} hor={hor}");
}

#[test]
fn entradas_invalidas_no_rompen() {
    let r = Renderer::new().expect("wgpu");
    let vacio = draw(&r, None, false);
    let mut malo = sprite([f32::NAN, 0.0, 0.0], 1.0, RED);
    malo.vel = [f32::INFINITY, 0.0, 0.0];
    r.set_particles(vec![batch(ParticleBlend::Alpha, vec![malo, sprite([0.0, 1.0, 0.0], f32::NAN, RED), sprite([0.0, 1.0, 0.0], -3.0, RED)]), batch(ParticleBlend::Additive, vec![])]);
    assert!(draw(&r, None, false) == vacio, "sprites no finitos o de tamaño <= 0 no dibujan nada");
    assert!(r.upload_particle_texture(&[0; 15], 2, 2).is_err());
    assert!(r.upload_particle_texture(&[], 0, 0).is_err());
    assert!(r.upload_particle_texture(&[255; 16], 2, 2).is_ok());
}

#[test]
fn textura_con_atlas() {
    let r = Renderer::new().expect("wgpu");
    // atlas 2x1: izquierda opaca verde, derecha transparente
    let mut tex = vec![0u8; 2 * 1 * 4];
    tex[..4].copy_from_slice(&[0, 255, 0, 255]);
    let t = r.upload_particle_texture(&tex, 2, 1).unwrap();
    let mk = |uv: [f32; 4]| {
        let mut s = sprite([0.0, 1.0, 0.0], 2.0, [1.0; 4]);
        s.uv = uv;
        ParticleBatch { blend: ParticleBlend::Alpha, texture: Some(t.clone()), sprites: vec![s] }
    };
    let vacio = draw(&r, None, false);
    r.set_particles(vec![mk([0.0, 0.0, 0.5, 1.0])]);
    let verde = draw(&r, None, false);
    let c = px(&verde, W / 2, H / 2);
    assert!(c[1] > 200 && c[0] < 60, "celda izquierda del atlas: {c:?}");
    r.set_particles(vec![mk([0.5, 0.0, 1.0, 1.0])]);
    assert_eq!(px(&draw(&r, None, false), W / 2, H / 2), px(&vacio, W / 2, H / 2), "celda derecha transparente");
}

#[test]
fn camino_hdr_con_bloom() {
    use render::{Extras, Post};
    let r = Renderer::new().expect("wgpu");
    let post = Post { bloom: true, intensity: 0.4, ..Post::OFF };
    let go = |r: &Renderer| r.render_scene_ex(&[], &Env::default(), &cam(false), W, H, &Extras { post, ..Extras::NONE });
    let vacio = go(&r);
    r.set_particles(vec![batch(ParticleBlend::Alpha, vec![sprite([0.0, 1.0, 0.0], 2.0, RED)])]);
    let img = go(&r);
    let (c, b) = (px(&img, W / 2, H / 2), px(&vacio, W / 2, H / 2));
    assert!(c[1] as i32 + 30 < b[1] as i32 && c[0] >= b[0], "también se dibuja en el camino HDR (rojo, con tonemap y bloom): {c:?} vs {b:?}");
    assert!(go(&r) == img, "determinista en HDR");
}
