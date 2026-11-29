//! El guion de la zona de ejemplo (docs/guia-arte-mapas.md) se parsea y pasa el validador sin errores.
use events::validate::{validate, ValidateOpts};
use events::Script;

#[test]
fn guion_de_la_zona_de_ejemplo_valida() {
    let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../world/examples/maps/zona_ejemplo.ev");
    let src = std::fs::read_to_string(p).unwrap();
    let sc = Script::parse(&src).expect("parsea");
    assert!(sc.events.iter().any(|e| e.name == "entrada"));
    let issues = validate(&sc, &ValidateOpts::default());
    assert!(issues.is_empty(), "{issues:?}");
}
