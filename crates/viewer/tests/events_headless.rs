//! Capturas headless del visor de guiones con un guion SINTÉTICO generado aquí (sin ficheros de ningún juego).
//! Sin GPU las pruebas se saltan con un aviso. Las capturas van a `VIEWER_TEST_OUT` si está definida.
use render::Renderer;
use std::path::{Path, PathBuf};
use viewer::cli::Cli;
use viewer::shell::{simulate, Shell};
use viewer::viewer::default_registry;

const SRC: &str = "define var vida 3\ndefine var monedas 0\ndefine flag abierta false\n\
event inicio\n  when enter taller\n  say \"Ana\" \"Hola\"\n  choice \"Que?\" a=a b=b\n  label a\n  add var monedas 5\n  call tienda\n  end\n  label b\n  goto roto\n\
event tienda\n  when interact mostrador\n  if var monedas >= 5\n  say \"T\" \"Pase\"\n  zumbido x\n\
event huerfano\n  say \"\" \"nadie\"\n\
event espera\n  label q\n  goto q\n";

fn write_script() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("viewer_ev_headless_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("sintetico.ev");
    std::fs::write(&f, SRC).unwrap();
    f
}

fn gpu() -> Option<Renderer> {
    match Renderer::new() {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SALTADA: sin GPU ({e})");
            None
        }
    }
}

fn shot(r: &mut Renderer, name: &str, extra: &str) -> Vec<u8> {
    let f = write_script();
    let mut v = vec![f.display().to_string(), "--size".into(), "960x540".into()];
    v.extend(extra.split_whitespace().map(String::from));
    let cli = Cli::parse(&v).unwrap();
    let mut sh = Shell::open(&cli, &default_registry(), r).unwrap();
    simulate(&cli, &mut sh);
    let size = cli.size;
    let img = sh.render(r, size, |r, i, e, c, x| r.render_scene_ex(i, e, c, size.0, size.1, x));
    if let Ok(dir) = std::env::var("VIEWER_TEST_OUT") {
        std::fs::write(Path::new(&dir).join(name), render::png::encode_png(size.0, size.1, &img)).unwrap();
    }
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
    img
}

fn count(img: &[u8], pred: impl Fn(u8, u8, u8) -> bool) -> usize {
    img.chunks(4).filter(|p| pred(p[0], p[1], p[2])).count()
}

#[test]
fn las_cinco_pestanas_se_dibujan_y_son_distintas() {
    let Some(mut r) = gpu() else { return };
    let tabs = ["fuente", "grafo", "depurar", "estado", "disparos"];
    let imgs: Vec<Vec<u8>> = tabs.iter().map(|t| shot(&mut r, &format!("ev_{t}.png"), &format!("--tab {t} --trigger interact:mostrador"))).collect();
    for i in 0..imgs.len() {
        for j in i + 1..imgs.len() {
            assert_ne!(imgs[i], imgs[j], "{} y {} no deben ser iguales", tabs[i], tabs[j]);
        }
    }
    // el grafo pinta nodos fantasma en rojo (salto roto a `roto`) y un nodo naranja (bucle sin espera)
    let g = &imgs[1];
    assert!(count(g, |r, gg, b| r > 70 && gg < 40 && b < 40) > 300, "nodo fantasma rojo");
    assert!(count(g, |r, gg, b| r > 70 && gg > 30 && gg < 70 && b < 30) > 300, "nodo de bucle naranja");
}

#[test]
fn el_depurador_marca_el_puntero_y_el_teclado_avanza() {
    let Some(mut r) = gpu() else { return };
    let parado = shot(&mut r, "ev_dbg_parado.png", "--tab depurar --debug --steps 1 --break 8");
    // puntero verde en la zona principal
    assert!(count(&parado, |r, g, b| g > 120 && r < 90 && b < 110) > 500, "fila del puntero en verde");
    // con Espacio (paso) a los 0,1 s el puntero cambia de sitio
    let paso = shot(&mut r, "ev_dbg_paso.png", "--tab depurar --debug --steps 1 --break 8 --script space@0.1-0.2");
    assert_ne!(parado, paso, "Espacio debe avanzar el depurador");
}

#[test]
fn guion_con_error_de_lectura_no_aborta() {
    let Some(mut r) = gpu() else { return };
    let dir = std::env::temp_dir().join(format!("viewer_ev_bad_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("roto.ev");
    std::fs::write(&f, "event a\n  say\n  choice \"x\"\n  ???\n").unwrap();
    let cli = Cli::parse(&[f.display().to_string(), "--size".into(), "640x360".into()]).unwrap();
    let mut sh = Shell::open(&cli, &default_registry(), &mut r).unwrap();
    simulate(&cli, &mut sh);
    let img = sh.render(&mut r, cli.size, |r, i, e, c, x| r.render_scene_ex(i, e, c, cli.size.0, cli.size.1, x));
    assert!(img.len() == 640 * 360 * 4);
    let _ = std::fs::remove_dir_all(&dir);
}
