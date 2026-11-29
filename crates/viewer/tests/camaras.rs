//! Zonas de cámara del visor de mapas y selector de cámara del visor de modelos, con GPU y datos sintéticos.
//! Sin GPU se saltan con aviso. Las capturas van a `VIEWER_TEST_OUT` si está definida.
use render::Renderer;
use std::path::{Path, PathBuf};
use viewer::cli::Cli;
use viewer::map::MapViewer;
use viewer::model::synth;
use viewer::shell::{simulate, Shell};
use viewer::viewer::default_registry;

const MAPA: &str = "dmap 1\nname camaras\nsky 0.55 0.66 0.82\nsun 0.45 0.85 0.35 1.1\nambient 0.62 0.68 0.76 0.34 0.32 0.26\n
entity suelo custom proc:box\n  pos 0 -1 0\n  prop args 30 1 30 0.45 0.55 0.40\n
entity muro custom proc:box\n  pos 0 0 -6\n  prop args 10 4 0.6 0.6 0.5 0.4\n
entity cubo custom proc:box\n  pos -6 0 2\n  prop args 3 2 3 0.7 0.3 0.3\n
entity inicio spawn\n  pos 0 0 6\n
entity za trigger\n  pos -6 1.5 6\n  half 3 1.5 3\n  event e\n  prop camera pasillo\n  prop camera_mode fixed\n  prop camera_pos -6 5 14\n  prop camera_target -6 1 4\n  prop camera_blend 0.5\n  prop camera_priority 1\n
entity zb trigger\n  pos 7 1.5 4\n  half 3 1.5 3\n  event e\n  prop camera plaza\n  prop camera_mode isometric\n  prop camera_ortho 12\n
entity zc trigger\n  pos 0 1.5 -12\n  half 2 1.5 2\n  event e\n  prop camera tras_muro\n  prop camera_mode fixed\n  prop camera_pos 0 2 -6\n  prop camera_target 0 1 0\n";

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
    let d = std::env::temp_dir().join(format!("viewer_camtest_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn shot(r: &mut Renderer, file: &Path, extra: &str, name: &str) -> Vec<u8> {
    let mut a = vec![file.display().to_string(), "--size".into(), "480x270".into()];
    a.extend(extra.split_whitespace().map(String::from));
    let cli = Cli::parse(&a).unwrap();
    let mut sh = Shell::open(&cli, &default_registry(), r).unwrap();
    simulate(&cli, &mut sh);
    let size = cli.size;
    let img = sh.render(r, size, |r, i, e, c, x| r.render_scene_ex(i, e, c, size.0, size.1, x));
    if let Ok(o) = std::env::var("VIEWER_TEST_OUT") {
        std::fs::write(Path::new(&o).join(name), render::png::encode_png(size.0, size.1, &img)).unwrap();
    }
    img
}

fn diff(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count()
}

#[test]
fn la_capa_y_la_vista_previa_cambian_la_imagen_y_son_deterministas() {
    let Some(mut r) = gpu() else { return };
    let d = dir("mapa");
    let f = d.join("m.dmap");
    std::fs::write(&f, MAPA).unwrap();
    let sin = shot(&mut r, &f, "--no-panel --no-grid --no-axes", "cam_sin_capa.png");
    let con = shot(&mut r, &f, "--no-panel --no-grid --no-axes --show cameras --cam-zone pasillo", "cam_capa.png");
    assert!(diff(&sin, &con) > 200, "la capa de camaras dibuja algo");
    let v1 = shot(&mut r, &f, "--no-panel --no-grid --no-axes --cam-view pasillo --frames 90", "cam_vista.png");
    let v2 = shot(&mut r, &f, "--no-panel --no-grid --no-axes --cam-view pasillo --frames 90", "cam_vista2.png");
    assert_eq!(v1, v2, "determinista");
    assert!(diff(&sin, &v1) > 1000, "la vista previa cambia el encuadre");
    // Esc la cierra: se vuelve a la vista libre de antes
    let fin = shot(&mut r, &f, "--no-panel --no-grid --no-axes --cam-view pasillo --frames 90 --script escape@1.2", "cam_esc.png");
    assert_eq!(sin, fin, "tras Esc la cámara es la libre original");
    let iso = shot(&mut r, &f, "--no-panel --no-grid --no-axes --cam-view plaza --frames 120", "cam_iso.png");
    assert!(diff(&v1, &iso) > 1000);
}

#[test]
fn el_informe_incluye_las_zonas_y_el_aviso_de_pared() {
    let d = dir("informe");
    let f = d.join("m.dmap");
    std::fs::write(&f, MAPA).unwrap();
    // sin GPU no hay colisión: el aviso de pared necesita la geometría, así que solo se comprueba la sección de zonas
    let v = MapViewer::open_data(&f).unwrap();
    let t = v.report_text();
    assert!(t.contains("Zonas de camara: 3") && t.contains("pasillo") && t.contains("plaza"), "{t}");
    let Some(mut r) = gpu() else { return };
    let out = d.join("rep.txt");
    let cli = Cli::parse(&[f.display().to_string(), "--report".into(), out.display().to_string()]).unwrap();
    let _ = Shell::open(&cli, &default_registry(), &mut r).unwrap();
    let t = std::fs::read_to_string(&out).unwrap();
    assert!(t.contains("dentro de una pared") && t.contains("tras_muro"), "{t}");
    assert!(t.contains("Zonas de camara: 3"));
}

#[test]
fn el_visor_de_modelos_cambia_de_vista_y_de_proyeccion() {
    let Some(mut r) = gpu() else { return };
    let dir = {
        let d = std::env::temp_dir().join(format!("viewer_camtest_{}_modelos", std::process::id()));
        synth::write_samples(&d).unwrap();
        d
    };
    let col = dir.join("columna.glb");
    let base = "--no-panel --pause --clip Bend --time 0 --frames 90";
    let orb = shot(&mut r, &col, base, "mod_orbital.png");
    let fro = shot(&mut r, &col, &format!("{base} --cam-mode frontal"), "mod_frontal.png");
    let lat = shot(&mut r, &col, &format!("{base} --cam-mode lateral"), "mod_lateral.png");
    let iso = shot(&mut r, &col, &format!("{base} --cam-mode isometrico"), "mod_iso.png");
    let ort = shot(&mut r, &col, &format!("{base} --cam-mode isometrico --cam-ortho"), "mod_iso_ortho.png");
    let fro_o = shot(&mut r, &col, &format!("{base} --cam-mode frontal --cam-ortho 4"), "mod_frontal_ortho.png");
    for (n, a, b) in [("orbital/frontal", &orb, &fro), ("frontal/lateral", &fro, &lat), ("lateral/iso", &lat, &iso), ("iso/ortho", &iso, &ort), ("frontal/ortho", &fro, &fro_o)] {
        assert!(diff(a, b) > 500, "{n}: las vistas se distinguen");
    }
    assert!(Cli::parse(&[col.display().to_string(), "--cam-mode".into(), "zzz".into()]).is_ok());
}
