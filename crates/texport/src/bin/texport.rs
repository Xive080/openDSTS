//! Uso: texport <nombre|patrón*>... [--out DIR] [--mip N] [--all-prefix d07,grass,...] [--gamedata DIR]
//!      texport --list <patrón*>
//! Exporta texturas `images/<nombre>.img` a PNG RGBA8 (decodificación BC en GPU). SOLO USO PRIVADO LOCAL.
use texport::*;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let gd = render::require_gamedata(opt("--gamedata")).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) });
    let out = std::path::PathBuf::from(opt("--out").unwrap_or_else(|| DEFAULT_OUT.to_string()));
    let mip: usize = opt("--mip").map_or(0, |s| s.parse().expect("--mip N"));
    let mut game = Game::open(&gd).unwrap_or_else(|e| panic!("{gd}: {e}"));
    let all = game.texture_names();
    let flags = ["--out", "--mip", "--all-prefix", "--gamedata", "--list"];
    let mut pats: Vec<String> = Vec::new();
    let mut i = 0;
    while i < a.len() {
        if flags.contains(&a[i].as_str()) {
            i += if a[i] == "--list" { 1 } else { 2 };
        } else {
            pats.push(a[i].clone());
            i += 1;
        }
    }
    let prefixes: Vec<String> = opt("--all-prefix").map(|s| s.split(',').map(|x| x.to_lowercase()).collect()).unwrap_or_default();
    let mut names: Vec<String> = Vec::new();
    for p in &pats {
        let m: Vec<&String> = all.iter().filter(|n| glob(p, n)).collect();
        if m.is_empty() {
            eprintln!("aviso: '{p}' no casa con ninguna textura");
        }
        names.extend(m.into_iter().cloned());
    }
    for p in &prefixes {
        names.extend(all.iter().filter(|n| n.starts_with(p.as_str())).cloned());
    }
    names.sort();
    names.dedup();
    if a.iter().any(|x| x == "--list") {
        for n in &names {
            match game.read(&format!("images/{n}.img")) {
                Some(d) => {
                    let (f, w, h, m, nf) = describe(&d);
                    println!("{n}\t{f}{}\t{w}x{h}\t{m} mips", if nf == 6 { " cube" } else { "" });
                }
                None => println!("{n}\t(ilegible)"),
            }
        }
        eprintln!("{} texturas", names.len());
        return;
    }
    if names.is_empty() {
        eprintln!("uso: texport <nombre|patrón*>... [--out DIR] [--mip N] [--all-prefix a,b] | --list patrón");
        std::process::exit(2);
    }
    let gpu = Gpu::new().expect("wgpu");
    eprintln!("GPU: {} | {} texturas -> {}", gpu.adapter_name, names.len(), out.display());
    let (mut ok, mut fail, mut rows) = (0, 0, Vec::new());
    for n in &names {
        match export_texture(&gpu, &mut game, n, &out, mip) {
            Ok(r) => {
                ok += 1;
                for x in &r {
                    println!("{}\t{}\t{}\t{}", x.name, x.format, x.size, x.path);
                }
                rows.extend(r);
            }
            Err(e) => {
                fail += 1;
                eprintln!("FALLO {e}");
            }
        }
    }
    if mip == 0 {
        update_index(&out, &rows).expect("INDEX.tsv");
    }
    eprintln!("{ok} ok, {fail} fallos");
}
