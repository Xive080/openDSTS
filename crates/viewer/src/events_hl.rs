//! Resaltado de sintaxis simple de una línea de guion `.ev`: palabras clave, cadenas, variables, números, etiquetas,
//! operadores, comentarios y comandos del juego. Es puro (sin GPU ni `ui`): devuelve trozos `(Kind, &str)` que
//! concatenados reproducen la línea exacta, y [`color`] da el color de cada clase.

/// Clase de un trozo de línea.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Space,
    Comment,
    Keyword,
    Str,
    Var,
    Number,
    Label,
    Event,
    Game,
    Op,
    Plain,
}

const KEYWORDS: [&str; 14] = ["define", "event", "when", "if", "say", "choice", "set", "add", "give", "take", "wait", "label", "goto", "call"];
const EXTRA_KW: [&str; 11] = ["end", "else", "y", "o", "no", "item", "var", "flag", "trigger", "interact", "enter"];
const OPS: [&str; 7] = ["==", "!=", "<", ">", "<=", ">=", "="];

/// Color RGBA de una clase (paleta pensada para fondo oscuro).
pub fn color(k: Kind) -> [f32; 4] {
    match k {
        Kind::Space | Kind::Plain => [0.86, 0.87, 0.9, 1.0],
        Kind::Comment => [0.45, 0.5, 0.55, 1.0],
        Kind::Keyword => [0.45, 0.72, 1.0, 1.0],
        Kind::Str => [0.6, 0.88, 0.55, 1.0],
        Kind::Var => [1.0, 0.8, 0.45, 1.0],
        Kind::Number => [0.9, 0.62, 0.9, 1.0],
        Kind::Label => [0.45, 0.9, 0.85, 1.0],
        Kind::Event => [1.0, 0.86, 0.35, 1.0],
        Kind::Game => [1.0, 0.58, 0.5, 1.0],
        Kind::Op => [0.75, 0.75, 0.8, 1.0],
    }
}

enum Raw<'a> {
    Space(&'a str),
    Comment(&'a str),
    Str(&'a str),
    Word(&'a str),
}

fn split(line: &str) -> Vec<Raw<'_>> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let s = i;
        match b[i] {
            b' ' | b'\t' => {
                while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
                    i += 1;
                }
                out.push(Raw::Space(&line[s..i]));
            }
            b'#' => {
                i = b.len();
                out.push(Raw::Comment(&line[s..]));
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        i += 1;
                    }
                    i += 1;
                }
                i = (i + 1).min(b.len());
                out.push(Raw::Str(&line[s..i]));
            }
            _ => {
                while i < b.len() && !matches!(b[i], b' ' | b'\t' | b'"') {
                    i += 1;
                }
                out.push(Raw::Word(&line[s..i]));
            }
        }
    }
    out
}

/// Parte la línea en trozos clasificados; la concatenación de los trozos es la línea original.
pub fn highlight(line: &str) -> Vec<(Kind, &str)> {
    let mut out = Vec::new();
    let mut n = 0usize; // índice de palabra (las cadenas también cuentan)
    let mut head = "";
    let mut after_else = false;
    for r in split(line) {
        match r {
            Raw::Space(s) => out.push((Kind::Space, s)),
            Raw::Comment(s) => out.push((Kind::Comment, s)),
            Raw::Str(s) => {
                n += 1;
                out.push((Kind::Str, s));
            }
            Raw::Word(w) => {
                let k = if n == 0 {
                    head = w;
                    if KEYWORDS.contains(&w) || w == "end" { Kind::Keyword } else { Kind::Game }
                } else {
                    classify(head, n, w, &mut after_else)
                };
                n += 1;
                out.push((k, w));
            }
        }
    }
    out
}

fn classify(head: &str, n: usize, w: &str, after_else: &mut bool) -> Kind {
    if std::mem::take(after_else) {
        return Kind::Label;
    }
    if w == "else" {
        *after_else = true;
        return Kind::Keyword;
    }
    if OPS.contains(&w) {
        return Kind::Op;
    }
    if w == "true" || w == "false" || w.parse::<f64>().is_ok() {
        return Kind::Number;
    }
    if w.starts_with('=') || (head == "choice" && w.contains('=')) {
        return Kind::Label;
    }
    if w == "if" || (EXTRA_KW.contains(&w) && !matches!((head, n), ("event" | "label" | "goto" | "call", 1))) {
        return Kind::Keyword;
    }
    match (head, n) {
        ("event", 1) => Kind::Event,
        ("label", 1) | ("goto", 1) => Kind::Label,
        ("call", 1) => Kind::Event,
        ("when", 1) => Kind::Keyword,
        ("when", _) => Kind::Label,
        ("define" | "set" | "add" | "if" | "give" | "take" | "goto" | "call" | "wait", _) => Kind::Var,
        ("end", _) => Kind::Var,
        ("say", _) => Kind::Str,
        _ => Kind::Plain,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(l: &str) -> Vec<(Kind, String)> {
        highlight(l).into_iter().filter(|(k, _)| *k != Kind::Space).map(|(k, s)| (k, s.to_string())).collect()
    }

    #[test]
    fn la_concatenacion_reproduce_la_linea() {
        for l in ["", "  say \"Ana\" \"Hola # no es comentario\"  # si", "\tgoto fin if flags.x == true", "choice \"¿?\" si=a no=b", "\"sin cerrar", "a\\\"b"] {
            let s: String = highlight(l).iter().map(|(_, t)| *t).collect();
            assert_eq!(s, l);
        }
    }
    #[test]
    fn clases_basicas() {
        let k = kinds("  say \"Ana\" \"Hola\"  # nota");
        assert_eq!(k[0].0, Kind::Keyword);
        assert_eq!(k[1].0, Kind::Str);
        assert_eq!(k.last().unwrap().0, Kind::Comment);
        let k = kinds("set vida 5");
        assert_eq!([k[0].0, k[1].0, k[2].0], [Kind::Keyword, Kind::Var, Kind::Number]);
        let k = kinds("goto fin if vida >= 3");
        assert_eq!(k.iter().map(|x| x.0).collect::<Vec<_>>(), vec![Kind::Keyword, Kind::Label, Kind::Keyword, Kind::Var, Kind::Op, Kind::Number]);
        let k = kinds("marca_juego salida");
        assert_eq!(k[0].0, Kind::Game);
        let k = kinds("event saludo");
        assert_eq!(k[1].0, Kind::Event);
        let k = kinds("choice \"Que?\" tomar=tomar mirar=mirar");
        assert_eq!([k[1].0, k[2].0, k[3].0], [Kind::Str, Kind::Label, Kind::Label]);
        let k = kinds("take llave 1 else sin_llave");
        assert_eq!(k.last().unwrap().0, Kind::Label);
    }
    #[test]
    fn el_comentario_dentro_de_cadena_es_cadena() {
        let k = kinds("say \"a # b\"");
        assert_eq!(k.len(), 2);
        assert_eq!(k[1].0, Kind::Str);
    }
}
