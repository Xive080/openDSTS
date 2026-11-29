//! Regresión: una escena de cubo con líneas de depuración COINCIDENTES con sus aristas (caja, rejilla, ejes) debe
//! dar los mismos bytes en cada render, dentro del mismo proceso y entre procesos.
//!
//! Causa original (medida): el orden de dibujo de los lotes opacos se fijaba ordenando por la dirección de memoria
//! del `Model`; al reconstruirse los modelos de depuración cada fotograma, las direcciones (y el orden) cambiaban,
//! y los empates de profundidad entre lotes de distinto color se resolvían de forma distinta (3 a 4 píxeles de borde).
//! Sin GPU/adaptador las pruebas se saltan con un aviso.
use glam::{Mat4, Vec3};
use render::debug_draw::{pixel_thickness, DebugDraw, GRAY, WHITE, YELLOW};
use render::proc::MeshBuilder;
use render::{Camera, Env, Instance, ProcMaterial, Renderer};

const W: u32 = 640;
const H: u32 = 360;

fn hash(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3))
}

/// Renderiza `n` veces; en cada una rehace los modelos de depuración y reparte basura para mover las direcciones.
fn renders(n: usize) -> Option<Vec<Vec<u8>>> {
    renders_orden(n, false)
}

/// Con `permutar`, cada render usa un orden distinto de la lista de instancias (cubo antes/después, lotes invertidos).
fn renders_orden(n: usize, permutar: bool) -> Option<Vec<Vec<u8>>> {
    let mut r = match Renderer::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SALTADA: sin GPU ({e})");
            return None;
        }
    };
    let b = MeshBuilder::cuboid(2.0, 2.0, 2.0, 1.0);
    let strip = b.to_strip().unwrap();
    let mat = ProcMaterial { color: [0.8, 0.45, 0.2, 1.0], ..Default::default() };
    let mut assets = render::assets::Assets::empty();
    let cube = r.upload_mesh(&mut assets, b.verts.clone(), &strip, &mat);
    let (lo, hi) = (Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0));
    let cam = Camera::frame(lo, hi, 0.6, 0.4);
    let thick = pixel_thickness(2.0, (cam.eye - (lo + hi) * 0.5).length(), cam.fov_y, H);
    let mut out = Vec::new();
    let mut junk: Vec<Vec<u8>> = Vec::new();
    for k in 0..n {
        let mut dd = DebugDraw::new();
        // misma rejilla (paso 0,5: sus líneas de x,z = ±1 coinciden con las aristas del cubo) y ejes que el visor
        dd.grid(Vec3::ZERO, 2.5, 0.5, GRAY);
        dd.axes(Vec3::ZERO, 1.5);
        dd.aabb(lo, hi, YELLOW); // aristas coincidentes con las del cubo
        dd.sphere(Vec3::new(0.0, 1.0, 0.0), 1.4, 24, WHITE);
        dd.arrow(Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 3.2, 0.0), render::debug_draw::GREEN);
        dd.line(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, -1.0), WHITE); // coplanar con la rejilla
        junk.push(vec![0u8; 64 + 40 * k]);
        if k % 2 == 1 {
            junk.remove(0);
        }
        let dbg = r.upload_debug(&dd, thick);
        let mut insts = vec![Instance { model: &cube, xf: Some(Mat4::IDENTITY) }];
        insts.extend(dbg.iter().map(|m| Instance { model: m, xf: Some(Mat4::IDENTITY) }));
        if permutar {
            if k % 2 == 1 {
                insts.reverse();
            }
            let len = insts.len();
            insts.rotate_left(k % len);
        }
        out.push(r.render_scene(&insts, &Env::default(), &cam, W, H));
    }
    Some(out)
}

#[test]
fn cubo_con_lineas_coincidentes_da_bytes_identicos_en_el_mismo_proceso() {
    let Some(v) = renders(24) else { return };
    assert!(v[0].chunks(4).any(|p| p != &v[0][0..4]), "la escena no puede estar vacía");
    for (i, img) in v.iter().enumerate().skip(1) {
        let d = img.iter().zip(&v[0]).filter(|(a, b)| a != b).count();
        assert_eq!(d, 0, "el render {i} difiere del primero en {d} bytes");
    }
}

/// El resultado no debe depender del orden en que se pasan las instancias (el orden de dibujo cambia, y con él
/// cualquier empate de profundidad no resuelto): las ayudas se acercan a la cámara por capas.
#[test]
fn el_orden_de_las_instancias_no_cambia_la_imagen() {
    let Some(v) = renders_orden(12, true) else { return };
    for (i, img) in v.iter().enumerate().skip(1) {
        let d = img.iter().zip(&v[0]).filter(|(a, b)| a != b).count();
        assert_eq!(d, 0, "con el orden {i} la imagen difiere en {d} bytes");
    }
}

/// Hijo del test de proceso cruzado: imprime el hash de 8 renders (todos deben coincidir entre sí).
#[test]
fn hijo_hash_de_render() {
    if std::env::var("RENDER_DET_CHILD").is_err() {
        return;
    }
    let Some(v) = renders(8) else { return };
    let hs: Vec<u64> = v.iter().map(|i| hash(i)).collect();
    assert!(hs.iter().all(|h| *h == hs[0]), "no determinista dentro del hijo: {hs:x?}");
    println!("RENDER_HASH {:016x}", hs[0]);
}

#[test]
fn cubo_con_lineas_coincidentes_da_el_mismo_hash_entre_procesos() {
    if std::env::var("RENDER_DET_CHILD").is_ok() {
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let mut hashes = Vec::new();
    for _ in 0..6 {
        let o = std::process::Command::new(&exe)
            .args(["hijo_hash_de_render", "--exact", "--nocapture", "--test-threads=1"])
            .env("RENDER_DET_CHILD", "1")
            .output()
            .unwrap();
        let txt = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "el hijo falló: {txt}");
        if txt.contains("SALTADA") {
            return;
        }
        let h = txt.split("RENDER_HASH ").nth(1).and_then(|t| t.get(..16)).expect("el hijo no imprimió hash").to_string();
        hashes.push(h);
    }
    assert!(hashes.iter().all(|h| *h == hashes[0]), "hashes distintos entre procesos: {hashes:?}");
}
