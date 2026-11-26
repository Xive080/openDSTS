//! Uso: world_info mapa.dmap [--canon]  — resumen del mapa, o forma canónica por stdout.
use world::World;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else {
        eprintln!("uso: world_info mapa.dmap [--canon]");
        std::process::exit(2);
    };
    let src = std::fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("{path}: {e}");
        std::process::exit(1)
    });
    let w = match World::parse(&src) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(1)
        }
    };
    if args.iter().any(|a| a == "--canon") {
        print!("{w}");
        return;
    }
    println!("mapa '{}': {} entidades", w.name, w.entities.len());
    for tag in ["model", "light", "spawn", "trigger", "collider", "custom"] {
        let n = w.by_kind(tag).count();
        if n > 0 {
            println!("  {tag}: {n}");
        }
    }
    if let Some(s) = w.by_kind("spawn").next() {
        println!("  primer spawn: {} en {:?}", s.name, s.pos);
    }
    println!("  fog: {:?}\n  sun: {:?}", w.env.fog, w.env.sun);
}
