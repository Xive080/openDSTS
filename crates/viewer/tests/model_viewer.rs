//! Visor de modelos de extremo a extremo con GPU: carga muestras sintéticas, captura sin ventana y compara.
//! Si no hay GPU se salta con aviso. Las capturas van a `VIEWER_TEST_OUT` si está definida.
use render::Renderer;
use std::path::{Path, PathBuf};
use viewer::cli::Cli;
use viewer::model::synth;
use viewer::shell::{simulate, Shell};
use viewer::viewer::default_registry;

fn samples() -> PathBuf {
    let d = std::env::temp_dir().join(format!("viewer_model_samples_{}", std::process::id()));
    synth::write_samples(&d).unwrap();
    d
}

fn shot(r: &mut Renderer, file: &Path, extra: &str) -> Result<Vec<u8>, String> {
    let mut a = vec![file.display().to_string(), "--size".into(), "480x270".into()];
    a.extend(extra.split_whitespace().map(String::from));
    let cli = Cli::parse(&a)?;
    let mut sh = Shell::open(&cli, &default_registry(), r)?;
    simulate(&cli, &mut sh);
    let size = cli.size;
    Ok(sh.render(r, size, |r, i, e, c, x| r.render_scene_ex(i, e, c, size.0, size.1, x)))
}

fn diff(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count()
}

#[test]
fn el_visor_dibuja_anima_y_depura() {
    let Ok(mut r) = Renderer::new() else {
        eprintln!("SALTADA: sin GPU");
        return;
    };
    let dir = samples();
    let col = dir.join("columna.glb");
    let base = shot(&mut r, &col, "--no-panel --pause --clip Bend --time 0").unwrap();
    let again = shot(&mut r, &col, "--no-panel --pause --clip Bend --time 0").unwrap();
    assert_eq!(base, again, "determinista");
    let bent = shot(&mut r, &col, "--no-panel --pause --clip Bend --time 1").unwrap();
    assert!(diff(&base, &bent) > 300, "la animación cambia la imagen ({})", diff(&base, &bent));
    let skel = shot(&mut r, &col, "--no-panel --pause --clip Bend --time 0 --debug skeleton,aabb").unwrap();
    assert!(diff(&base, &skel) > 50);
    let hidden = shot(&mut r, &col, "--no-panel --pause --debug hide-solid").unwrap();
    assert!(diff(&base, &hidden) > 1000, "ocultar lo sólido");
    let col_only = shot(&mut r, &col, "--no-panel --pause --col only").unwrap();
    assert!(diff(&base, &col_only) > 500);
    let ab = shot(&mut r, &col, &format!("--no-panel --pause --compare {}", dir.join("columna_v2.glb").display())).unwrap();
    assert!(diff(&base, &ab) > 1000);
    for l in ["motor", "estudio", "neutra"] {
        shot(&mut r, &col, &format!("--pause --light {l}")).unwrap();
    }
    shot(&mut r, &dir.join("piramide.obj"), "--no-panel").unwrap();
    shot(&mut r, &dir.join("roto.glb"), "--no-panel --debug normals,wire").unwrap();
    assert!(shot(&mut r, &col, "--clip Nada").is_err());
    assert!(shot(&mut r, &dir.join("no_existe.glb"), "").is_err());
    let _ = std::fs::remove_dir_all(dir);
}
