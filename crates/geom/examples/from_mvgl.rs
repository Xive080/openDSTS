//! Uso: from_mvgl archivo.mvgl [nombre.geom]  -> lista .geom o las analiza y valida índices.
use geom::Geom;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut ar = mvgl::Archive::open(&a[1]).unwrap();
    let geoms: Vec<_> = ar.entries.iter().filter(|e| e.ext == "geom").cloned().collect();
    println!("{} entradas, {} .geom", ar.entries.len(), geoms.len());
    let (mut ok, mut bad, mut nm, mut nj) = (0, 0, 0, 0);
    for e in geoms.iter().filter(|e| a.get(2).map_or(true, |n| &e.name == n)) {
        let d = match ar.read(e) { Ok(d) => d, Err(_) => { bad += 1; continue } };
        match Geom::parse(&d) {
            Some(g) if !g.meshes.is_empty() => {
                let good = g.meshes.iter().all(|m| { let i = g.indices(m); i.iter().all(|&x| (x as u32) < m.vcount) });
                if good { ok += 1 } else { bad += 1 }
                nm += g.meshes.len(); nj += g.joints.len();
            }
            _ => bad += 1,
        }
    }
    println!("geoms OK={ok} fallos/sin mallas={bad} mallas={nm} juntas={nj}");
}
