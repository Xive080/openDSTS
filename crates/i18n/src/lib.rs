//! Localización agnóstica del motor. Solo `std`.
//!
//! Formato de texto `strings 1` (un fichero por idioma, normalmente `es.strings`):
//! ```text
//! strings 1
//! @lang es
//! @name Español
//! @fallback en
//! @font ui_latin
//! @plural one: 1 ; other: *
//! # comentario
//! menu.start = Empezar
//! dialog.hello = Hola, {name}.\nBienvenido.
//! item.count[one] = {n} objeto
//! item.count[other] = {n} objetos
//! intro = """
//! Texto multilinea literal.
//! """
//! ```
//! * Una línea `clave = texto` admite escapes `\n \t \\ \"`. El bloque `"""` es literal.
//! * `{var}` se interpola; `{{` y `}}` son llaves literales. En plurales `{n}` es la cuenta.
//! * `@plural`: categorías separadas por `;`, cada una `cat: términos`; términos separados
//!   por `,`: `N`, `A..B`, `*` (todo), con prefijo opcional `%M=` (n módulo M). Gana la
//!   primera categoría que coincide. Sin `@plural` solo existe `other`. El motor no
//!   incrusta reglas de ningún idioma.
//! * `@font` es solo una pista que el juego usa para elegir fuente (ver [`Catalog::font_hint`]).
//!
//! Fuentes por idioma: el motor no trae fuentes; cada juego aporta las suyas. Cada idioma
//! declara `@font NOMBRE` (etiqueta propia del juego) y, al cambiar de idioma, el juego lee
//! `Catalog::font_hint()` / `I18n::font_hint()` y carga la fuente registrada con ese nombre
//! (p. ej. una con acentos o CJK). Si `check` marca claves, no comprueba glifos: eso lo
//! verifica el juego contra su fuente.
//!
//! Uso desde otras capas sin acoplarlas: dependan del trait [`Translate`].
pub mod check;
pub mod format;
pub mod plural;
pub mod table;
pub mod watch;

pub use check::{check, Issue, IssueKind, Report};
pub use plural::PluralRules;
pub use table::{StringsError, Table};
pub use watch::I18n;

use std::collections::HashMap;

/// Idioma por defecto del catalogo del motor.
pub const DEFAULT_LANG: &str = "es";
const ENGINE_ES: &str = include_str!("../engine/es.strings");
const ENGINE_EN: &str = include_str!("../engine/en.strings");

/// Interfaz mínima para que `events`, `ui` u otros pidan textos sin depender del crate.
pub trait Translate {
    /// Texto de `key` con variables; si falta devuelve `[key]`.
    fn text(&self, key: &str, args: &[(&str, &str)]) -> String;
    /// Texto plural de `key` para la cuenta `n`.
    fn plural(&self, key: &str, n: u64, args: &[(&str, &str)]) -> String;
    /// ¿Existe la clave en la cadena de respaldo activa?
    fn has(&self, key: &str) -> bool;
    /// Si `s` empieza por `$` es una clave (`$$` escapa un `$` literal; un `$` solo es literal); si no, se devuelve igual.
    /// Permite que `say who $intro.hello` use clave y `say who Hola` siga valiendo.
    fn resolve(&self, s: &str) -> String {
        if let Some(r) = s.strip_prefix("$$") {
            format!("${r}")
        } else if s == "$" {
            // un `$` solo es literal
            "$".to_string()
        } else if let Some(k) = s.strip_prefix('$') {
            self.text(k, &[])
        } else {
            s.to_string()
        }
    }
}

/// Conjunto de idiomas, idioma activo y respaldo.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    tables: HashMap<String, Table>,
    engine: HashMap<String, Table>,
    active: String,
    default_fallback: Option<String>,
}

impl Catalog {
    /// Catalogo vacio de juego, con el catalogo por defecto del motor (claves `engine.*`, `es` y `en`) de respaldo.
    pub fn new() -> Catalog {
        let mut c = Catalog::default();
        for src in [ENGINE_ES, ENGINE_EN] {
            let t = Table::parse(src).expect("catalogo del motor valido");
            c.engine.insert(t.lang.clone(), t);
        }
        c
    }
    /// Tabla del motor de un idioma (`es`, `en`).
    pub fn engine_table(&self, lang: &str) -> Option<&Table> { self.engine.get(lang) }

    /// Añade (o reemplaza) un idioma ya parseado. El primero pasa a ser el activo.
    pub fn insert(&mut self, t: Table) {
        if self.active.is_empty() {
            self.active = t.lang.clone();
        }
        self.tables.insert(t.lang.clone(), t);
    }
    /// Parsea texto `strings 1` y lo añade; devuelve el código de idioma.
    pub fn load_str(&mut self, src: &str) -> Result<String, StringsError> {
        let t = Table::parse(src)?;
        let l = t.lang.clone();
        self.insert(t);
        Ok(l)
    }
    /// Idiomas ofrecidos: los del juego; si no aporta ninguno, los del motor.
    pub fn languages(&self) -> Vec<&str> {
        let src = if self.tables.is_empty() { &self.engine } else { &self.tables };
        let mut v: Vec<&str> = src.keys().map(|s| s.as_str()).collect();
        v.sort();
        v
    }
    pub fn table(&self, lang: &str) -> Option<&Table> { self.tables.get(lang) }
    /// Idioma activo (`es` si nadie eligio otro).
    pub fn active(&self) -> &str { if self.active.is_empty() { DEFAULT_LANG } else { &self.active } }
    /// Cambia el idioma activo; error si no está cargado.
    pub fn set_language(&mut self, lang: &str) -> Result<(), String> {
        if !self.languages().contains(&lang) {
            return Err(format!("idioma no cargado: {lang}"));
        }
        self.active = lang.to_string();
        Ok(())
    }
    /// Idioma de último recurso si ninguno de la cadena tiene la clave.
    pub fn set_default_fallback(&mut self, lang: Option<&str>) { self.default_fallback = lang.map(|s| s.to_string()); }

    /// Cadena de búsqueda: activo, sus `@fallback` encadenados (sin ciclos), y el de último recurso.
    pub fn chain(&self) -> Vec<&Table> {
        let mut out: Vec<&Table> = Vec::new();
        let mut cur = self.tables.get(&self.active);
        while let Some(t) = cur {
            if out.iter().any(|o| o.lang == t.lang) { break; }
            out.push(t);
            cur = t.fallback.as_ref().and_then(|f| self.tables.get(f));
        }
        if let Some(d) = self.default_fallback.as_ref().and_then(|d| self.tables.get(d)) {
            if !out.iter().any(|o| o.lang == d.lang) { out.push(d); }
        }
        // respaldo del motor: idioma activo y por ultimo el por defecto; solo cubre claves que el juego no define
        for l in [self.active(), DEFAULT_LANG] {
            if let Some(e) = self.engine.get(l) {
                if !out.iter().any(|o| std::ptr::eq(*o, e)) { out.push(e); }
            }
        }
        out
    }
    /// Pista de fuente del idioma activo (`@font`), para que el juego elija la suya.
    pub fn font_hint(&self) -> Option<&str> {
        self.tables.get(&self.active).and_then(|t| t.font.as_deref())
    }
    /// Texto crudo (sin interpolar) de la forma plana de la clave.
    pub fn raw(&self, key: &str) -> Option<&str> {
        self.chain().into_iter().find_map(|t| t.entries.get(key).and_then(|e| e.forms.get("")).map(|s| s.as_str()))
    }
}

impl Translate for Catalog {
    fn text(&self, key: &str, args: &[(&str, &str)]) -> String {
        match self.raw(key) {
            Some(s) => format::interpolate(s, args),
            None => format!("[{key}]"),
        }
    }
    fn plural(&self, key: &str, n: u64, args: &[(&str, &str)]) -> String {
        let nstr = n.to_string();
        let mut all: Vec<(&str, &str)> = vec![("n", nstr.as_str())];
        all.extend_from_slice(args);
        for t in self.chain() {
            if let Some(e) = t.entries.get(key) {
                let cat = t.rules.category(n);
                let s = e.forms.get(cat).or_else(|| e.forms.get("other")).or_else(|| e.forms.get(""));
                if let Some(s) = s { return format::interpolate(s, &all); }
            }
        }
        format!("[{key}]")
    }
    fn has(&self, key: &str) -> bool { self.chain().iter().any(|t| t.entries.contains_key(key)) }
}
