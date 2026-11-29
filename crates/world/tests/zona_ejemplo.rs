//! La zona de ejemplo (docs/guia-arte-mapas.md) se parsea, su zona de camara es valida y sus ficheros existen.
use world::camera_zone::{camera_zones, ZoneMode};
use world::World;

#[test]
fn zona_ejemplo_valida() {
    let base = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/maps/");
    let src = std::fs::read_to_string(format!("{base}zona_ejemplo.dmap")).unwrap();
    let w = World::parse(&src).unwrap();
    // la forma canonica es estable (ida y vuelta)
    assert_eq!(World::parse(&w.to_string()).unwrap(), w);
    assert_eq!((w.by_kind("spawn").count(), w.by_kind("light").count(), w.by_kind("trigger").count()), (1, 2, 1));
    let (z, warns) = camera_zones(&w);
    assert!(warns.is_empty(), "{warns:?}");
    assert_eq!((z.len(), z[0].mode, z[0].priority), (1, ZoneMode::Fixed, 1));
    // el trigger enlaza con el evento del .ev
    let ev = std::fs::read_to_string(format!("{base}zona_ejemplo.ev")).unwrap();
    assert!(ev.contains("when trigger entrar_sala"));
    for f in ["sala_ejemplo.gltf"] {
        assert!(std::path::Path::new(&format!("{base}../models/{f}")).exists(), "falta {f}");
    }
}
