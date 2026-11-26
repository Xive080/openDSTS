//! Uso: mats archivo.mvgl nombre.geom  -> materiales, texturas y mallas del modelo.
use geom::Geom;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut ar = mvgl::Archive::open(&a[1]).unwrap();
    let e = ar.find(&a[2]).expect("no está").clone();
    let d = ar.read(&e).unwrap();
    let g = Geom::parse(&d).unwrap();
    for (i, m) in g.materials.iter().enumerate() {
        println!("mat {i} {} tex={:?} params={}", m.name, m.textures.iter().map(|t| (t.slot, &t.name)).collect::<Vec<_>>(), m.params.len());
    }
    for (i, m) in g.meshes.iter().enumerate() {
        println!("mesh {i} mat={} stride={} v={} i={} pal={} attrs={:?}", m.material, m.stride, m.vcount, m.icount, m.palette_count, m.attrs.iter().map(|a| (a.semantic, a.comps, a.format, a.offset)).collect::<Vec<_>>());
    }
}
