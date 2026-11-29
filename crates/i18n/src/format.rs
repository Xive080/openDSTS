//! Interpolación `{var}` y extracción de marcadores.

/// Sustituye `{var}`; `{{`/`}}` dan llaves literales; una variable desconocida se deja como `{var}`.
pub fn interpolate(s: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(s.len());
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '{' if c.get(i + 1) == Some(&'{') => { out.push('{'); i += 2; }
            '}' if c.get(i + 1) == Some(&'}') => { out.push('}'); i += 2; }
            '{' => match c[i + 1..].iter().position(|&x| x == '}') {
                Some(p) => {
                    let name: String = c[i + 1..i + 1 + p].iter().collect();
                    match args.iter().rev().find(|(k, _)| *k == name) {
                        Some((_, v)) => out.push_str(v),
                        None => { out.push('{'); out.push_str(&name); out.push('}'); }
                    }
                    i += p + 2;
                }
                None => { out.push('{'); i += 1; }
            },
            ch => { out.push(ch); i += 1; }
        }
    }
    out
}

/// Nombres de variable usados, en orden y sin repetir. `Err` si las llaves no cuadran.
pub fn placeholders(s: &str) -> Result<Vec<String>, String> {
    let c: Vec<char> = s.chars().collect();
    let mut v: Vec<String> = Vec::new();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '{' if c.get(i + 1) == Some(&'{') => i += 2,
            '}' if c.get(i + 1) == Some(&'}') => i += 2,
            '}' => return Err("'}' sin abrir".into()),
            '{' => {
                let p = c[i + 1..].iter().position(|&x| x == '}').ok_or("'{' sin cerrar")?;
                let name: String = c[i + 1..i + 1 + p].iter().collect();
                if name.is_empty() || !name.chars().all(|ch| ch.is_alphanumeric() || ch == '_') {
                    return Err(format!("nombre de variable invalido: {{{name}}}"));
                }
                if !v.contains(&name) { v.push(name); }
                i += p + 2;
            }
            _ => i += 1,
        }
    }
    Ok(v)
}
