//! Visor de mapas en headless con mapas sintéticos (el de ejemplo del repo y uno generado aquí). Sin assets externos.
//! Sin GPU las pruebas se saltan con un aviso. Las capturas van a `VIEWER_TEST_OUT` si está definida.
use render::Renderer;
use std::path::{Path, PathBuf};
use viewer::cli::Cli;
use viewer::shell::{simulate, Shell};
use viewer::viewer::default_registry;

const GEN: &str = "dmap 1\nname generado\nsky 0.55 0.66 0.82\nsun 0.45 0.85 0.35 1.1\nambient 0.62 0.68 0.76 0.34 0.32 0.26\n
entity suelo_n custom proc:box\n  pos 0 -1 -7\n  prop args 24 1 10 0.45 0.55 0.40\n
entity suelo_s custom proc:box\n  pos 0 -1 7\n  prop args 24 1 10 0.45 0.55 0.40\n
entity suelo_o custom proc:box\n  pos -7 -1 0\n  prop args 10 1 4 0.5 0.5 0.42\n
entity suelo_e custom proc:box\n  pos 7 -1 0\n  prop args 10 1 4 0.5 0.5 0.42\n
entity fantasma model modelos/no_existe.glb\n  pos -4 0 -4\n
entity inicio spawn\n  pos -8 0 8\n
entity en_el_hueco spawn\n  pos 0 0 0\n
entity zona trigger\n  pos 6 1 4\n  half 1.5 1 1.5\n  event abrir_puerta\n
entity zona_rota trigger\n  pos -6 1 -1\n  half 1 1 1\n
entity farol light point\n  pos -6 3 6\n  color 1 0.8 0.5\n  intensity 6\n  radius 9\n";

fn gpu() -> Option<Renderer> {
    match Renderer::new() {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SALTADA: sin GPU ({e})");
            None
        }
    }
}

fn gen_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("viewer_maptest_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("generado.dmap"), GEN).unwrap();
    d
}

fn cli(file: &Path, extra: &str) -> Cli {
    let mut v = vec![file.display().to_string()];
    v.extend(extra.split_whitespace().map(String::from));
    Cli::parse(&v).unwrap()
}

fn shot(r: &mut Renderer, c: &Cli, name: &str) -> Vec<u8> {
    let mut sh = Shell::open(c, &default_registry(), r).unwrap();
    simulate(c, &mut sh);
    let size = c.size;
    let img = sh.render(r, size, |r, i, e, cam, x| r.render_scene_ex(i, e, cam, size.0, size.1, x));
    if let Ok(dir) = std::env::var("VIEWER_TEST_OUT") {
        std::fs::write(Path::new(&dir).join(name), render::png::encode_png(size.0, size.1, &img)).unwrap();
    }
    img
}

fn diff_px(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count()
}

const CAM: &str = "pan@0.1=0,95;space@0.1-1.3;w@1.3-1.6";

#[test]
fn capas_de_colision_luces_y_triggers_cambian_la_imagen_y_el_informe_se_escribe() {
    let Some(mut r) = gpu() else { return };
    let d = gen_dir("capas");
    let f = d.join("generado.dmap");
    let rep = d.join("informe.txt");
    let base = format!("--size 640x400 --no-panel --no-grid --script {CAM}");
    let sin = shot(&mut r, &cli(&f, &base), "mapa_sin_capas.png");
    let con = shot(&mut r, &cli(&f, &format!("{base} --show collision,lights,triggers,spawns --report {}", rep.display())), "mapa_con_capas.png");
    assert!(diff_px(&sin, &con) > 1500, "las capas deben dibujar algo ({})", diff_px(&sin, &con));
    let first = &sin[0..4];
    assert!(sin.chunks(4).filter(|p| *p != first).count() > 2000, "la escena no esta vacia");
    let t = std::fs::read_to_string(&rep).unwrap();
    assert!(t.contains("[ERROR] fantasma: ruta glTF inexistente"), "{t}");
    assert!(t.contains("[AVISO] zona_rota: trigger sin evento"), "{t}");
    assert!(t.contains("[AVISO] en_el_hueco: spawn fuera del suelo"), "{t}");
}

#[test]
fn jugador_y_huecos_dibujan_la_capsula_y_el_hueco() {
    let Some(mut r) = gpu() else { return };
    let d = gen_dir("jugador");
    let f = d.join("generado.dmap");
    let base = format!("--size 640x400 --no-grid --script {CAM};right@0.2-1");
    let a = shot(&mut r, &cli(&f, &format!("{base} --tab jugador")), "mapa_sin_jugador.png");
    let b = shot(&mut r, &cli(&f, &format!("{base} --tab jugador --player inicio --find-gaps 1")), "mapa_jugador_huecos.png");
    assert!(diff_px(&a, &b) > 800, "capsula y hueco visibles ({})", diff_px(&a, &b));
}

#[test]
fn el_mapa_de_ejemplo_del_repo_carga_y_se_valida_sin_gamedata() {
    let Some(mut r) = gpu() else { return };
    let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("../world/examples/maps/prueba_gltf.dmap");
    let d = gen_dir("ejemplo");
    let rep = d.join("ejemplo.txt");
    let img = shot(&mut r, &cli(&f, &format!("--size 640x400 --hide fog --show collision,lights,triggers --report {}", rep.display())), "mapa_ejemplo.png");
    assert_eq!(img.len(), 640 * 400 * 4);
    let t = std::fs::read_to_string(&rep).unwrap();
    assert!(t.starts_with("Informe del mapa 'prueba_gltf': 0 errores"), "{t}");
}
