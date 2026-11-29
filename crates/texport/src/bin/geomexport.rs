//! Uso: geomexport <modelo.geom>... [--out DIR] [--tex DIR] [--gamedata DIR]
//! Escribe DIR/<modelo>.glb (mallas, materiales con nombres de textura, esqueleto/skin). Las texturas
//! referenciadas se exportan antes a --tex (por defecto ./out) si faltan y se enlazan
//! con URI relativa. SOLO USO PRIVADO LOCAL: no meter en el repo.
use std::path::{Path, PathBuf};
use texport::*;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let gd = render::require_gamedata(opt("--gamedata")).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) });
    let tex_dir = PathBuf::from(opt("--tex").unwrap_or_else(|| DEFAULT_OUT.to_string()));
    let out = PathBuf::from(opt("--out").unwrap_or_else(|| format!("{DEFAULT_OUT}/models")));
    let mut names = Vec::new();
    let mut i = 0;
    while i < a.len() {
        if ["--out", "--tex", "--gamedata"].contains(&a[i].as_str()) {
            i += 2;
        } else {
            names.push(a[i].clone());
            i += 1;
        }
    }
    if names.is_empty() {
        eprintln!("uso: geomexport <modelo.geom>... [--out DIR] [--tex DIR]");
        std::process::exit(2);
    }
    let mut game = Game::open(&gd).unwrap_or_else(|e| panic!("{gd}: {e}"));
    std::fs::create_dir_all(&out).unwrap();
    let mut gpu: Option<Gpu> = None;
    let mut rows = Vec::new();
    let rel = pathdiff(&tex_dir, &out);
    for n in names {
        let base = Path::new(&n).file_name().unwrap().to_string_lossy().to_string();
        let stem = base.trim_end_matches(".geom").to_string();
        let data = match game.read(&format!("{stem}.geom")).or_else(|| game.read(&n)) {
            Some(d) => d,
            None => {
                eprintln!("FALLO {n}: no existe en los .mvgl");
                continue;
            }
        };
        let g = match geom::Geom::parse(&data) {
            Some(g) => g,
            None => {
                eprintln!("FALLO {n}: .geom no interpretable");
                continue;
            }
        };
        // exportar texturas que falten
        let mut wanted: Vec<String> = g.materials.iter().flat_map(|m| m.textures.iter().map(|t| t.name.to_lowercase())).collect();
        wanted.sort();
        wanted.dedup();
        for t in &wanted {
            if tex_dir.join(format!("{t}.png")).exists() {
                continue;
            }
            let gp = gpu.get_or_insert_with(|| Gpu::new().expect("wgpu"));
            match export_texture(gp, &mut game, t, &tex_dir, 0) {
                Ok(r) => rows.extend(r),
                Err(e) => eprintln!("  textura sin exportar: {e}"),
            }
        }
        let uri = |t: &str| tex_dir.join(format!("{t}.png")).exists().then(|| format!("{rel}/{t}.png"));
        let (glb, rep) = glb::build(&g, &stem, &uri);
        let p = out.join(format!("{stem}.glb"));
        std::fs::write(&p, glb).unwrap();
        println!("{}: {} mallas, {} tris, {} juntas, texturas {:?}", p.display(), rep.meshes, rep.tris, rep.joints, rep.textures);
        let missing: Vec<_> = wanted.iter().filter(|t| !rep.textures.contains(t)).collect();
        if !missing.is_empty() {
            println!("  sin enlazar: {missing:?}");
        }
    }
    if !rows.is_empty() {
        update_index(&tex_dir, &rows).unwrap();
    }
}

/// URI relativa de `to` desde `from` (solo caso hermano/padre usado aquí: `from` dentro de `to` o viceversa).
fn pathdiff(to: &Path, from: &Path) -> String {
    if let Ok(r) = from.strip_prefix(to) {
        return vec![".."; r.components().count()].join("/");
    }
    to.display().to_string() // ruta absoluta
}
