//! `viewer --help` documenta todo. Uso: viewer FICHERO (.glb .gltf .obj .dmap .ev) [--headless] [--screenshot out.png] [--size AxB] [--script "..."] [--frames N]
//!   [--no-panel] [--no-grid] [--no-axes] [--ui-font f.ttf] [--ui-theme t.dtheme] [--gamedata DIR]
//! `--tab` acepta el nombre o el número (desde 0) de la pestaña; `--ui-font`/`--gamedata` inexistentes avisan por stderr y siguen.
//! Ventana: ratón (izq. gira/mira, der. desplaza), rueda (zoom / velocidad), WASD, Tab cambia de cámara, F encuadra, G rejilla, F3 inspector.
//! Sin ventana: --headless o --screenshot; el guion simula teclas y ratón (ver `viewer::input`).
use viewer::{cli::Cli, shell, viewer::default_registry};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{}", viewer::cli::HELP);
        return;
    }
    let cli = match Cli::parse(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let reg = default_registry();
    let res = if cli.is_headless() { shell::run_headless(&cli, &reg) } else { shell::run_window(&cli, &reg) };
    if let Err(e) = res {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
