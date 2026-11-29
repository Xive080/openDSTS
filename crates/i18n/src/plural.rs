//! Reglas de plural declaradas en el fichero (`@plural`).

#[derive(Clone, Debug, PartialEq)]
enum Term { All, Range { m: Option<u64>, lo: u64, hi: u64 } }

/// Lista ordenada de categorías con sus términos. Vacía = todo es `other`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluralRules { cats: Vec<(String, Vec<Term>)> }

impl PluralRules {
    pub fn parse(src: &str) -> Result<PluralRules, String> {
        let mut cats: Vec<(String, Vec<Term>)> = Vec::new();
        for part in src.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            let (name, rest) = part.split_once(':').ok_or_else(|| format!("falta ':' en '{part}'"))?;
            let name = name.trim();
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(format!("categoria invalida: '{name}'"));
            }
            if cats.iter().any(|(n, _)| n == name) { return Err(format!("categoria repetida: {name}")); }
            let mut terms = Vec::new();
            for t in rest.split(',').map(str::trim) {
                terms.push(parse_term(t)?);
            }
            cats.push((name.to_string(), terms));
        }
        Ok(PluralRules { cats })
    }
    /// Categoría para `n`; `other` si ninguna coincide.
    pub fn category(&self, n: u64) -> &str {
        for (name, terms) in &self.cats {
            if terms.iter().any(|t| matches(t, n)) { return name; }
        }
        "other"
    }
    pub fn categories(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.cats.iter().map(|(n, _)| n.as_str()).collect();
        if !v.contains(&"other") { v.push("other"); }
        v
    }
}

fn num(s: &str) -> Result<u64, String> { s.trim().parse::<u64>().map_err(|_| format!("numero invalido: '{s}'")) }

fn parse_term(t: &str) -> Result<Term, String> {
    if t == "*" { return Ok(Term::All); }
    let (m, body) = match t.strip_prefix('%') {
        Some(r) => {
            let (m, b) = r.split_once('=').ok_or_else(|| format!("falta '=' en '{t}'"))?;
            let m = num(m)?;
            if m == 0 { return Err("modulo 0".into()); }
            (Some(m), b)
        }
        None => (None, t),
    };
    let (lo, hi) = match body.split_once("..") {
        Some((a, b)) => (num(a)?, num(b)?),
        None => { let v = num(body)?; (v, v) }
    };
    if lo > hi { return Err(format!("rango invertido: '{t}'")); }
    Ok(Term::Range { m, lo, hi })
}

fn matches(t: &Term, n: u64) -> bool {
    match t {
        Term::All => true,
        Term::Range { m, lo, hi } => { let v = m.map_or(n, |m| n % m); v >= *lo && v <= *hi }
    }
}

impl PluralRules {
    pub fn is_empty(&self) -> bool { self.cats.is_empty() }
    pub fn to_text(&self) -> String {
        self.cats.iter().map(|(n, ts)| {
            let t: Vec<String> = ts.iter().map(|t| match t {
                Term::All => "*".to_string(),
                Term::Range { m, lo, hi } => {
                    let b = if lo == hi { lo.to_string() } else { format!("{lo}..{hi}") };
                    match m { Some(m) => format!("%{m}={b}"), None => b }
                }
            }).collect();
            format!("{n}: {}", t.join(", "))
        }).collect::<Vec<_>>().join(" ; ")
    }
}
