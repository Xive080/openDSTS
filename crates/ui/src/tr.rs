//! Traductor opcional de las pantallas genéricas (claves `engine.ui.*`).
//!
//! `ui` no depende de `i18n` (evita ciclos): define este trait mínimo y el glue de la aplicación lo implementa
//! sobre el catálogo. Sin traductor, o si falta la clave, se usa el texto de respaldo (castellano) de cada pantalla.
use std::rc::Rc;

/// Fuente de textos por clave.
pub trait UiText {
    /// Texto de `key` con variables `{nombre}` ya sustituidas, o `None` si no existe.
    fn get(&self, key: &str, args: &[(&str, &str)]) -> Option<String>;
    /// Identificador del idioma activo; las pantallas rehacen sus textos cuando cambia.
    fn lang(&self) -> String {
        String::new()
    }
}

/// Traductor compartido, opcional en cada pantalla.
pub type Tr = Rc<dyn UiText>;

/// Texto de `key` o, si no hay traductor o falta la clave, `fallback` con las mismas variables aplicadas.
pub fn tr_or(tr: &Option<Tr>, key: &str, fallback: &str, args: &[(&str, &str)]) -> String {
    if let Some(t) = tr {
        if let Some(s) = t.get(key, args) {
            return s;
        }
    }
    let mut s = fallback.to_string();
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

pub(crate) fn lang_of(tr: &Option<Tr>) -> String {
    tr.as_ref().map(|t| t.lang()).unwrap_or_default()
}
