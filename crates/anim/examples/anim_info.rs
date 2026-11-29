//! Uso: anim_info <archivo.mvgl> <prefijo>: imprime pistas/frames/fps de las .anim cuyo nombre empieza por prefijo.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut ar = mvgl::Archive::open(&a[0]).expect("mvgl");
    let es: Vec<_> = ar.entries.iter().filter(|e| e.name.starts_with(a[1].as_str()) && e.name.ends_with(".anim")).cloned().collect();
    for e in es {
        let d = ar.read(&e).unwrap();
        match anim::Anim::parse(&d) { Some(n) => println!("{} pistas={} frames={} fps={}", e.name, n.tracks, n.frames, n.fps), None => println!("{} no parsea", e.name) }
    }
}
