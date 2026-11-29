//! Verificación de claves entre idiomas.
use crate::{format::placeholders, table::Table, Catalog};
use std::collections::BTreeSet;
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum IssueKind {
    /// La referencia tiene la clave y el idioma no.
    Missing,
    /// El idioma tiene una clave que la referencia no.
    Extra,
    /// Las variables `{x}` no coinciden con las de la referencia.
    Placeholders { expected: Vec<String>, found: Vec<String> },
    /// El idioma declara una categoría de plural que la clave no tiene (cae a `other`).
    PluralForm(String),
    /// `@fallback` apunta a un idioma no cargado.
    FallbackUnknown(String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Issue { pub lang: String, pub key: String, pub kind: IssueKind }
impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.kind {
            IssueKind::Missing => write!(f, "[{}] falta: {}", self.lang, self.key),
            IssueKind::Extra => write!(f, "[{}] sobra: {}", self.lang, self.key),
            IssueKind::Placeholders { expected, found } => write!(f, "[{}] {}: variables {:?}, se esperaban {:?}", self.lang, self.key, found, expected),
            IssueKind::PluralForm(c) => write!(f, "[{}] {}: falta la forma plural [{}]", self.lang, self.key, c),
            IssueKind::FallbackUnknown(l) => write!(f, "[{}] @fallback desconocido: {}", self.lang, l),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report { pub reference: String, pub issues: Vec<Issue> }
impl Report {
    pub fn is_clean(&self) -> bool { self.issues.is_empty() }
    pub fn count(&self, f: impl Fn(&IssueKind) -> bool) -> usize { self.issues.iter().filter(|i| f(&i.kind)).count() }
}

fn vars(t: &Table, key: &str) -> Vec<String> {
    let mut s: BTreeSet<String> = BTreeSet::new();
    if let Some(e) = t.entries.get(key) {
        for v in e.forms.values() { s.extend(placeholders(v).unwrap_or_default()); }
    }
    s.remove("n");
    s.into_iter().collect()
}

/// Compara todos los idiomas con `reference`. Error si la referencia no está cargada.
pub fn check(c: &Catalog, reference: &str) -> Result<Report, String> {
    let r = c.table(reference).ok_or_else(|| format!("idioma de referencia no cargado: {reference}"))?;
    let mut rep = Report { reference: reference.to_string(), issues: vec![] };
    for lang in c.languages() {
        let t = c.table(lang).unwrap();
        let mut push = |key: &str, kind| rep.issues.push(Issue { lang: lang.to_string(), key: key.to_string(), kind });
        if let Some(f) = &t.fallback { if c.table(f).is_none() { push("", IssueKind::FallbackUnknown(f.clone())); } }
        for (k, _e) in &t.entries {
            if lang == reference { continue; }
            if !r.entries.contains_key(k) { push(k, IssueKind::Extra); continue; }
            let (a, b) = (vars(r, k), vars(t, k));
            if a != b { push(k, IssueKind::Placeholders { expected: a, found: b }); }
        }
        if lang == reference { continue; }
        for k in r.entries.keys() { if !t.entries.contains_key(k) { push(k, IssueKind::Missing); } }
        for (k, e) in &t.entries {
            if e.forms.contains_key("") { continue; }
            for cat in t.rules.categories() {
                if !e.forms.contains_key(cat) { push(k, IssueKind::PluralForm(cat.to_string())); }
            }
        }
    }
    rep.issues.sort_by(|a, b| (&a.lang, &a.key).cmp(&(&b.lang, &b.key)));
    Ok(rep)
}
