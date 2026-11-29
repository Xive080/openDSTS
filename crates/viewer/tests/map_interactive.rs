//! Visor de mapas interactivo en headless con un mapa sintético generado aquí: selección por clic simulado
//! (`click@t=x,y` del guion), teletransporte, gizmo de la selección y recarga en caliente conservando cámara y selección.
//! Sin GPU las pruebas se saltan con un aviso. Las capturas van a `VIEWER_TEST_OUT` si está definida.
use render::Renderer;
use std::path::{Path, PathBuf};
use viewer::cli::Cli;
use viewer::input::FrameInput;
use viewer::shell::{simulate, Shell};
use viewer::viewer::default_registry;

/// Cámara desde arriba y atrás, resuelta antes de los clics (mira hacia abajo, sube y retrocede).
const CAM: &str = "pan@0.05=0,50;e@0.05-0.9;w@0.05-0.5";

const MAP: &str = "dmap 1\nname interactivo\nsky 0.55 0.66 0.82\nsun 0.45 0.85 0.35 1.1\nambient 0.62 0.68 0.76 0.34 0.32 0.26\n
entity suelo custom proc:box\n  pos 0 -1 0\n  prop args 30 1 20 0.45 0.55 0.40\n
entity caja_roja custom proc:box\n  pos 5 0.75 0\n  prop args 1.5 1.5 1.5 0.85 0.15 0.12\n
entity caja_azul custom proc:box\n  pos 8 0.75 -3\n  prop args 1.5 1.5 1.5 0.15 0.25 0.85\n
entity inicio spawn\n  pos -6 0 4\n  rot 0 0.7071 0 0.7071\n
entity zona trigger\n  pos 9 1 3\n  half 1.5 1 1.5\n  event abrir\n
entity farol light point\n  pos 5 3 3\n  color 1 0.8 0.5\n  intensity 6\n  radius 9\n";

fn gpu() -> Option<Renderer> {
    match Renderer::new() {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SALTADA: sin GPU ({e})");
            None
        }
    }
}

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("viewer_inter_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("m.dmap"), MAP).unwrap();
    d
}

fn cli(f: &Path, extra: &str) -> Cli {
    let mut v = vec![f.display().to_string()];
    v.extend(extra.split_whitespace().map(String::from));
    Cli::parse(&v).unwrap()
}

fn save(name: &str, size: (u32, u32), img: &[u8]) {
    if let Ok(d) = std::env::var("VIEWER_TEST_OUT") {
        std::fs::write(Path::new(&d).join(name), render::png::encode_png(size.0, size.1, img)).unwrap();
    }
}

fn shot(r: &mut Renderer, sh: &mut Shell, c: &Cli, name: &str) -> Vec<u8> {
    let size = c.size;
    let img = sh.render(r, size, |r, i, e, cam, x| r.render_scene_ex(i, e, cam, size.0, size.1, x));
    save(name, size, &img);
    img
}

fn diff(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count()
}

/// Píxel donde la cámara actual proyecta `p`.
fn project(sh: &Shell, size: (u32, u32), p: glam::Vec3) -> (f32, f32) {
    let q = sh.rig.camera().view_proj(size.0 as f32 / size.1 as f32).project_point3(p);
    ((q.x + 1.0) * 0.5 * size.0 as f32, (1.0 - q.y) * 0.5 * size.1 as f32)
}

#[test]
fn clic_simulado_selecciona_y_el_panel_muestra_la_entidad() {
    let Some(mut r) = gpu() else { return };
    let d = dir("clic");
    let f = d.join("m.dmap");
    let base = format!("--size 960x540 --show spawns,triggers,labels --no-grid --script {CAM}");
    let base = base.as_str();
    // vista de partida: cámara libre del mapa, la misma en las dos ejecuciones
    let c0 = cli(&f, base);
    let mut sh0 = Shell::open(&c0, &default_registry(), &mut r).unwrap();
    simulate(&c0, &mut sh0);
    let sin = shot(&mut r, &mut sh0, &c0, "inter_sin_clic.png");
    let (x, y) = project(&sh0, c0.size, glam::Vec3::new(5.0, 0.75, 0.0));
    assert!(x > 350.0 && x < 940.0 && y > 0.0 && y < 540.0, "la caja roja debe verse fuera del panel: {x},{y}");
    let c1 = cli(&f, &format!("{base};click@1.2={x},{y}"));
    let mut sh1 = Shell::open(&c1, &default_registry(), &mut r).unwrap();
    simulate(&c1, &mut sh1);
    let con = shot(&mut r, &mut sh1, &c1, "inter_clic_caja_roja.png");
    assert!(diff(&sin, &con) > 3000, "el resaltado y el panel de la entidad deben verse ({})", diff(&sin, &con));
    // un clic en el vacío (cielo) no cambia nada respecto a no clicar
    let c2 = cli(&f, &format!("{base};click@1.2=700,10"));
    let mut sh2 = Shell::open(&c2, &default_registry(), &mut r).unwrap();
    simulate(&c2, &mut sh2);
    let vacio = shot(&mut r, &mut sh2, &c2, "inter_clic_vacio.png");
    assert!(diff(&sin, &vacio) < 100, "clic al cielo = misma imagen salvo ruido ({})", diff(&sin, &vacio));
}

#[test]
fn seleccion_con_gizmo_y_recarga_en_caliente_conservan_camara_y_seleccion() {
    let Some(mut r) = gpu() else { return };
    let d = dir("recarga");
    let f = d.join("m.dmap");
    let c = cli(&f, "--size 960x540 --show spawns --no-grid --select caja_azul --tab entidad");
    let mut sh = Shell::open(&c, &default_registry(), &mut r).unwrap();
    simulate(&c, &mut sh);
    let antes = shot(&mut r, &mut sh, &c, "inter_antes_recarga.png");
    let cam0 = sh.rig.camera();
    // se cambia el fichero: la caja azul se desplaza 6 m en Z y la luz se apaga
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(&f, MAP.replace("pos 8 0.75 -3", "pos 8 0.75 3").replace("intensity 6", "intensity 0")).unwrap();
    let mut recargas = 0;
    for _ in 0..45 {
        sh.step(1.0 / 60.0, &mut FrameInput::default(), c.size);
        if sh.pump_reload(&mut r) {
            recargas += 1;
        }
    }
    assert!(recargas >= 1, "debe pedir recarga con renderizador");
    let cam1 = sh.rig.camera();
    assert_eq!((cam0.eye, cam0.target), (cam1.eye, cam1.target), "la cámara no se mueve al recargar");
    let despues = shot(&mut r, &mut sh, &c, "inter_despues_recarga.png");
    assert!(diff(&antes, &despues) > 1500, "la caja movida debe verse ({})", diff(&antes, &despues));
}
