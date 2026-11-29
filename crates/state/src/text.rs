//! Utilidades de texto de línea: tokenizado con cadenas entre comillas y escapes.
//!
//! Una cadena se escribe `"..."` con escapes `\\`, `\"`, `\n`, `\t`, `\r`.
use crate::{Result, StateError};

/// Escapa y entrecomilla un texto.
pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Ficha de una línea: texto ya desescapado y si venía entrecomillado.
#[derive(Clone, Debug, PartialEq)]
pub struct Tok {
    pub text: String,
    pub quoted: bool,
}

/// Divide una línea en fichas; un `#` fuera de comillas inicia un comentario.
pub fn tokens(line: &str, ln: usize) -> Result<Vec<Tok>> {
    let err = |m: &str| StateError::Parse { line: ln, msg: m.to_string() };
    let mut out = Vec::new();
    let mut it = line.chars().peekable();
    while let Some(&c) = it.peek() {
        if c.is_whitespace() {
            it.next();
        } else if c == '#' {
            break;
        } else if c == '"' {
            it.next();
            let mut s = String::new();
            loop {
                match it.next() {
                    None => return Err(err("cadena sin cerrar")),
                    Some('"') => break,
                    Some('\\') => match it.next() {
                        Some('\\') => s.push('\\'),
                        Some('"') => s.push('"'),
                        Some('n') => s.push('\n'),
                        Some('t') => s.push('\t'),
                        Some('r') => s.push('\r'),
                        _ => return Err(err("escape no válido en cadena")),
                    },
                    Some(c) => s.push(c),
                }
            }
            out.push(Tok { text: s, quoted: true });
        } else {
            let mut s = String::new();
            while let Some(&c) = it.peek() {
                if c.is_whitespace() || c == '"' { break; }
                s.push(c);
                it.next();
            }
            out.push(Tok { text: s, quoted: false });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quote_roundtrip() {
        let s = "a \"b\" \\ c\nd\te # f";
        let t = tokens(&quote(s), 1).unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].text, s);
    }
    #[test]
    fn comment_and_errors() {
        assert_eq!(tokens("a b # c", 1).unwrap().len(), 2);
        assert!(tokens("\"abc", 3).is_err());
        assert!(tokens("\"a\\x\"", 1).is_err());
    }
}
