//! Lista las entradas de un .mvgl: list <archivo.mvgl> [subcadena]
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let ar = mvgl::Archive::open(&a[0]).expect("mvgl");
    for e in &ar.entries {
        if a.get(1).map_or(true, |s| e.name.contains(s.as_str())) {
            println!("{}\t{}", e.name, e.full_size);
        }
    }
}
