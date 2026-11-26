use geom::Geom;
fn main() {
    let path = std::env::args().nth(1).expect("uso: dump archivo.geom");
    let d = std::fs::read(&path).unwrap();
    let g = Geom::parse(&d).expect("geom inválido");
    println!("{} mallas, {} juntas", g.meshes.len(), g.joints.len());
    for (i, m) in g.meshes.iter().enumerate() {
        let idx = g.indices(m);
        let mx = idx.iter().copied().max().unwrap_or(0);
        let ok = (mx as u32) < m.vcount && !idx.is_empty();
        println!("[{i}] hash={:08x} mat={} stride={} v={} i={} pal={} maxidx={} {}", m.hash, m.material, m.stride, m.vcount, m.icount, m.palette_count, mx, if ok { "OK" } else { "FALLA" });
    }
}
