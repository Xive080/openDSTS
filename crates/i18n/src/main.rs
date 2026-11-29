//! `i18n-check DIR [--ref IDIOMA]`: carga los `*.strings` de DIR y compara con la referencia
//! (por defecto el primer idioma por orden alfabetico). Sale con 1 si hay problemas.
use i18n::{check, I18n};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.is_empty() || a.iter().any(|x| x == "--help" || x == "-h") {
        println!("uso: i18n-check DIR [--ref IDIOMA]");
        std::process::exit(if a.is_empty() { 2 } else { 0 });
    }
    let mut dir = None;
    let mut rf = None;
    let mut i = 0;
    while i < a.len() {
        if a[i] == "--ref" { rf = a.get(i + 1).cloned(); i += 1; } else { dir = Some(a[i].clone()); }
        i += 1;
    }
    let Some(dir) = dir else { eprintln!("falta DIR"); std::process::exit(2) };
    let x = I18n::new();
    if let Err(e) = x.load_dir(&dir) { eprintln!("error: {e}"); std::process::exit(2); }
    let langs = x.languages();
    let rf = rf.unwrap_or_else(|| langs[0].clone());
    match x.with(|c| check(c, &rf)) {
        Err(e) => { eprintln!("error: {e}"); std::process::exit(2); }
        Ok(r) if r.is_clean() => println!("ok: {} idiomas coherentes con {}", langs.len(), rf),
        Ok(r) => {
            for i in &r.issues { println!("{i}"); }
            println!("{} problemas (referencia {})", r.issues.len(), rf);
            std::process::exit(1);
        }
    }
}
