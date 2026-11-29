//! Una tabla de un idioma y su parser `strings 1`.
use crate::{format, plural::PluralRules};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub struct StringsError { pub line: usize, pub msg: String }
impl fmt::Display for StringsError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.line == 0 { write!(f, "{}", self.msg) } else { write!(f, "linea {}: {}", self.line, self.msg) }
    }
}
impl std::error::Error for StringsError {}
fn err<T>(line: usize, m: impl Into<String>) -> Result<T, StringsError> { Err(StringsError { line, msg: m.into() }) }

/// Formas de una clave: `""` = plana, o la categoría de plural.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry { pub forms: BTreeMap<String, String>, pub line: usize }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub lang: String,
    pub name: Option<String>,
    pub fallback: Option<String>,
    pub font: Option<String>,
    pub rules: PluralRules,
    pub entries: BTreeMap<String, Entry>,
}

pub fn valid_key(k: &str) -> bool {
    !k.is_empty() && k.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn unescape(s: &str, line: usize) -> Result<String, StringsError> {
    let mut o = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' { o.push(c); continue; }
        match it.next() {
            Some('n') => o.push('\n'),
            Some('t') => o.push('\t'),
            Some('\\') => o.push('\\'),
            Some('"') => o.push('"'),
            Some(x) => return err(line, format!("escape desconocido: \\{x}")),
            None => return err(line, "'\\' al final de linea"),
        }
    }
    Ok(o)
}

impl Table {
    pub fn parse(src: &str) -> Result<Table, StringsError> {
        let src = src.strip_prefix('\u{feff}').unwrap_or(src);
        let mut lines = src.lines().enumerate().map(|(i, l)| (i + 1, l.trim_end_matches('\r'))).peekable();
        // Cabecera: primera linea no vacia ni comentario.
        let mut header = false;
        while let Some(&(n, l)) = lines.peek() {
            let t = l.trim();
            if t.is_empty() || t.starts_with('#') { lines.next(); continue; }
            match t.strip_prefix("strings") {
                Some(v) if v.trim() == "1" => { header = true; lines.next(); }
                Some(v) => return err(n, format!("version no soportada: '{}'", v.trim())),
                None => return err(n, "falta la cabecera 'strings 1'"),
            }
            break;
        }
        if !header { return err(0, "fichero vacio: falta la cabecera 'strings 1'"); }
        let mut t = Table::default();
        let mut have_lang = false;
        while let Some((n, l)) = lines.next() {
            let s = l.trim();
            if s.is_empty() || s.starts_with('#') { continue; }
            if let Some(d) = s.strip_prefix('@') {
                let (k, v) = d.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((d, ""));
                if v.is_empty() { return err(n, format!("@{k} sin valor")); }
                match k {
                    "lang" => {
                        if !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { return err(n, format!("codigo de idioma invalido: '{v}'")); }
                        t.lang = v.to_string(); have_lang = true;
                    }
                    "name" => t.name = Some(v.to_string()),
                    "fallback" => t.fallback = Some(v.to_string()),
                    "font" => t.font = Some(v.to_string()),
                    "plural" => t.rules = PluralRules::parse(v).map_err(|m| StringsError { line: n, msg: m })?,
                    _ => return err(n, format!("directiva desconocida: @{k}")),
                }
                continue;
            }
            let (lhs, rhs) = match s.split_once('=') { Some(p) => p, None => return err(n, "se esperaba 'clave = texto'") };
            let lhs = lhs.trim();
            let (key, form) = match lhs.strip_suffix(']').and_then(|x| x.split_once('[')) {
                Some((k, f)) => (k.trim(), f.trim()),
                None => (lhs, ""),
            };
            if !valid_key(key) { return err(n, format!("clave invalida: '{key}'")); }
            if lhs.contains('[') && (form.is_empty() || !form.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
                return err(n, format!("forma de plural invalida en '{lhs}'"));
            }
            let rhs = rhs.trim();
            let text = if rhs == "\"\"\"" {
                let mut buf: Vec<&str> = Vec::new();
                let mut closed = false;
                for (_, bl) in lines.by_ref() {
                    if bl.trim() == "\"\"\"" { closed = true; break; }
                    buf.push(bl);
                }
                if !closed { return err(n, "bloque \"\"\" sin cerrar"); }
                buf.join("\n")
            } else {
                unescape(rhs, n)?
            };
            if let Err(m) = format::placeholders(&text) { return err(n, format!("en '{lhs}': {m}")); }
            let e = t.entries.entry(key.to_string()).or_insert_with(|| Entry { forms: BTreeMap::new(), line: n });
            if e.forms.insert(form.to_string(), text).is_some() { return err(n, format!("clave repetida: '{lhs}'")); }
        }
        if !have_lang { return err(0, "falta la directiva @lang"); }
        for (k, e) in &t.entries {
            if e.forms.contains_key("") && e.forms.len() > 1 { return err(e.line, format!("'{k}' mezcla forma plana y plurales")); }
            if !e.forms.contains_key("") && !e.forms.contains_key("other") {
                return err(e.line, format!("'{k}' tiene plurales pero no la forma [other]"));
            }
            for f in e.forms.keys().filter(|f| !f.is_empty()) {
                if !t.rules.categories().contains(&f.as_str()) {
                    return err(e.line, format!("'{k}[{f}]': categoria no declarada en @plural"));
                }
            }
        }
        Ok(t)
    }

    /// Serializa de forma canónica (ida y vuelta).
    pub fn to_text(&self) -> String {
        let esc = |s: &str| s.replace('\\', "\\\\").replace('\n', "\\n").replace('\t', "\\t").replace('"', "\\\"");
        let mut o = format!("strings 1\n@lang {}\n", self.lang);
        if let Some(v) = &self.name { o += &format!("@name {v}\n"); }
        if let Some(v) = &self.fallback { o += &format!("@fallback {v}\n"); }
        if let Some(v) = &self.font { o += &format!("@font {v}\n"); }
        if !self.rules.is_empty() { o += &format!("@plural {}\n", self.rules.to_text()); }
        for (k, e) in &self.entries {
            for (f, v) in &e.forms {
                let lhs = if f.is_empty() { k.clone() } else { format!("{k}[{f}]") };
                o += &format!("{lhs} = {}\n", esc(v));
            }
        }
        o
    }
}
