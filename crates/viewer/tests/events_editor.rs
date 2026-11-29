//! Capturas headless del editor de eventos sobre un guion SINTÉTICO (sin ficheros de ningún juego): nodo arrastrado con el
//! ratón simulado, arista creada arrastrando desde el puerto, edición de líneas y error de validación. Sin GPU se saltan.
//! Las capturas van a `VIEWER_TEST_OUT` si está definida.
use render::Renderer;
use std::path::{Path, PathBuf};
use viewer::cli::Cli;
use viewer::shell::{simulate, Shell};
use viewer::viewer::default_registry;

const SRC: &str = "# sintetico\ndefine var monedas 0\n\n# entrada\nevent inicio  # primero\n  when enter taller\n  say \"Ana\" \"Hola\"\n  choice \"Que?\" a=a b=b\n  label a\n  call tienda\n  end\n  label b\n  goto salida\nevent tienda\n  when interact mostrador\n  say \"T\" \"Pase\"\nevent salida\n  say \"\" \"Adios\"\nevent solo\n  say \"\" \"x\"\n";

fn gpu() -> Option<Renderer> {
    match Renderer::new() {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SALTADA: sin GPU ({e})");
            None
        }
    }
}

fn fresh(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("viewer_ev_editor_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("sintetico.ev");
    std::fs::write(&f, SRC).unwrap();
    f
}

fn shot(r: &mut Renderer, tag: &str, extra: &str) -> (Vec<u8>, PathBuf) {
    let f = fresh(tag);
    let mut v = vec![f.display().to_string(), "--size".into(), "1280x720".into()];
    // los argumentos con espacios van entre comillas simples en `extra`
    let mut cur = String::new();
    let mut q = false;
    for c in extra.chars() {
        match c {
            '\'' => q = !q,
            ' ' if !q => {
                if !cur.is_empty() {
                    v.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        v.push(cur);
    }
    let cli = Cli::parse(&v).unwrap();
    let mut sh = Shell::open(&cli, &default_registry(), r).unwrap();
    simulate(&cli, &mut sh);
    let size = cli.size;
    let img = sh.render(r, size, |r, i, e, c, x| r.render_scene_ex(i, e, c, size.0, size.1, x));
    if let Ok(dir) = std::env::var("VIEWER_TEST_OUT") {
        std::fs::write(Path::new(&dir).join(format!("edit_{tag}.png")), render::png::encode_png(size.0, size.1, &img)).unwrap();
    }
    (img, f)
}

fn red(img: &[u8]) -> usize {
    img.chunks(4).filter(|p| p[0] > 200 && p[1] < 120 && p[2] < 120).count()
}

#[test]
fn arrastrar_un_nodo_cambia_la_captura_y_crea_el_fichero_lateral() {
    let Some(mut r) = gpu() else { return };
    let (base, f0) = shot(&mut r, "base", "--tab grafo");
    let (drag, f1) = shot(&mut r, "arrastre", "--tab grafo --script click@0.3=600,395;drag@0.3=250,-150");
    assert_ne!(base, drag, "el nodo se movió");
    let lay = std::fs::read_to_string(format!("{}.layout", f1.display())).expect("fichero lateral");
    assert!(lay.contains("node solo "), "{lay}");
    assert_eq!(std::fs::read_to_string(&f1).unwrap(), SRC, "el .ev no se toca hasta guardar");
    assert!(!Path::new(&format!("{}.layout", f0.display())).exists());
    // arista nueva con el ratón: el .ev sigue igual en disco pero la captura cambia
    let (edge, _) = shot(&mut r, "arista", "--tab grafo --script click@0.3=711,391;drag@0.3=173,0");
    assert_ne!(base, edge);
}

#[test]
fn edicion_de_lineas_y_error_de_validacion() {
    let Some(mut r) = gpu() else { return };
    let (ok, _) = shot(&mut r, "lineas", "--tab editar --select inicio --cmd-sel 1");
    let (bad, _) = shot(&mut r, "error", "--tab editar --select inicio --cmd-sel 1 --cmd-text 'choice \"x\"'");
    assert_ne!(ok, bad);
    assert!(red(&bad) > red(&ok) + 40, "el mensaje de error se pinta en rojo: {} vs {}", red(&bad), red(&ok));
    // editar con --edit y guardar: el fichero cambia solo en la línea editada
    let (_, f) = shot(&mut r, "guardar", "--tab editar --edit 'cmd=:tienda:0:say \"T\" \"Nuevo\"|save'");
    let out = std::fs::read_to_string(&f).unwrap();
    let (a, b): (Vec<&str>, Vec<&str>) = (SRC.lines().collect(), out.lines().collect());
    assert_eq!(a.len(), b.len());
    let d: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(b[d[0]].contains("Nuevo"));
    assert!(Path::new(&format!("{}.bak", f.display())).exists());
}
