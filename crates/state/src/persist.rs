//! Extensión para que el juego guarde su propio estado: el trait `Persist` (a texto
//! y desde texto) y un registro de secciones por nombre.
//!
//! El motor no interpreta el texto de una sección; solo lo guarda en
//! `section NOMBRE ... endsection`. Secciones sin registrar se conservan al cargar.
use crate::save::SaveData;
use crate::{check_name, Result, StateError};
use std::cell::RefCell;
use std::rc::Rc;

/// Estado del juego que sabe pasar a texto y volver. El texto es libre (varias líneas).
pub trait Persist {
    /// Serializa el estado.
    fn save_text(&self) -> String;
    /// Restaura desde el texto; `Err(mensaje)` si no se entiende.
    fn load_text(&mut self, text: &str) -> std::result::Result<(), String>;
}

/// Registro de secciones por nombre. Se comparte con el juego mediante `Rc<RefCell<_>>`.
#[derive(Default)]
pub struct Registry {
    entries: Vec<(String, Rc<RefCell<dyn Persist>>)>,
}
impl Registry {
    pub fn new() -> Registry { Registry::default() }
    /// Registra una sección; nombre repetido o inválido es error.
    pub fn register(&mut self, name: &str, p: Rc<RefCell<dyn Persist>>) -> Result<()> {
        check_name(name)?;
        if self.entries.iter().any(|(n, _)| n == name) {
            return Err(StateError::Other(format!("sección ya registrada: {name}")));
        }
        self.entries.push((name.to_string(), p));
        Ok(())
    }
    pub fn names(&self) -> Vec<&str> { self.entries.iter().map(|(n, _)| n.as_str()).collect() }

    /// Vuelca todas las secciones registradas en `data` (sustituyendo las del mismo nombre).
    pub fn collect(&self, data: &mut SaveData) {
        for (n, p) in &self.entries {
            data.sections.insert(n.clone(), p.borrow().save_text());
        }
    }
    /// Restaura las secciones registradas que existan en `data`. Devuelve los errores
    /// `(nombre, mensaje)` de las que no cargaron; las demás se aplican igualmente.
    pub fn restore(&self, data: &SaveData) -> Vec<(String, String)> {
        let mut errs = Vec::new();
        for (n, p) in &self.entries {
            if let Some(t) = data.sections.get(n) {
                if let Err(e) = p.borrow_mut().load_text(t) { errs.push((n.clone(), e)); }
            }
        }
        errs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Quests { done: Vec<String> }
    impl Persist for Quests {
        fn save_text(&self) -> String { self.done.join("\n") }
        fn load_text(&mut self, t: &str) -> std::result::Result<(), String> {
            if t.contains('!') { return Err("carácter inesperado".into()); }
            self.done = if t.is_empty() { vec![] } else { t.split('\n').map(String::from).collect() };
            Ok(())
        }
    }
    #[test]
    fn collect_restore() {
        let q = Rc::new(RefCell::new(Quests { done: vec!["a".into(), "b c".into()] }));
        let mut r = Registry::new();
        r.register("quests", q.clone()).unwrap();
        assert!(r.register("quests", q.clone()).is_err());
        let mut d = SaveData::default();
        r.collect(&mut d);
        q.borrow_mut().done.clear();
        assert!(r.restore(&d).is_empty());
        assert_eq!(q.borrow().done, ["a", "b c"]);
        d.sections.insert("quests".into(), "x!".into());
        assert_eq!(r.restore(&d).len(), 1);
    }
}
