//! `viewer --help` real: sale con 0 y menciona cada bandera registrada.
use std::process::Command;

#[test]
fn help_sale_con_cero_y_menciona_todas_las_banderas() {
    let out = Command::new(env!("CARGO_BIN_EXE_viewer")).arg("--help").output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let t = String::from_utf8_lossy(&out.stdout);
    for f in viewer::cli::FLAGS {
        assert!(t.contains(f), "falta {f}");
    }
    assert!(t.contains("--edit") && t.contains("':'") && t.contains("--script") && t.contains("ATAJOS"));
}
