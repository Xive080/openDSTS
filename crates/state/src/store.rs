//! Almacén de variables tipadas (bool, int, float, texto) con espacios de nombres,
//! valores por defecto y detección de cambios.
//!
//! Los nombres usan puntos (`flags.x`, `inv.item`). El tipo de una variable queda
//! fijado por su valor por defecto o por la primera asignación. Cada cambio real
//! se anota en una cola que otros sistemas vacían con `drain_changes`.
use crate::{check_name, Result, StateError};
use std::collections::BTreeMap;

/// Valor de una variable.
#[derive(Clone, Debug)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}
impl Value {
    /// Nombre del tipo (`bool`, `int`, `float`, `text`).
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Text(_) => "text",
        }
    }
}
/// Igualdad por valor; los `f64` se comparan por bits (así NaN == NaN y no hay cambios espurios).
impl PartialEq for Value {
    fn eq(&self, o: &Value) -> bool {
        match (self, o) {
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a.to_bits() == b.to_bits(),
            (Value::Text(a), Value::Text(b)) => a == b,
            _ => false,
        }
    }
}
impl From<bool> for Value { fn from(v: bool) -> Self { Value::Bool(v) } }
impl From<i64> for Value { fn from(v: i64) -> Self { Value::Int(v) } }
impl From<f64> for Value { fn from(v: f64) -> Self { Value::Float(v) } }
impl From<&str> for Value { fn from(v: &str) -> Self { Value::Text(v.to_string()) } }
impl From<String> for Value { fn from(v: String) -> Self { Value::Text(v) } }

/// Un cambio de valor efectivo (con el valor por defecto como base si no había asignado).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub key: String,
    /// Valor efectivo anterior (`None` si no existía ni tenía defecto).
    pub old: Option<Value>,
    /// Valor efectivo nuevo (`None` si se borró sin defecto).
    pub new: Option<Value>,
}

/// Almacén de variables.
#[derive(Clone, Debug, Default)]
pub struct Store {
    values: BTreeMap<String, Value>,
    defaults: BTreeMap<String, Value>,
    changes: Vec<Change>,
    revision: u64,
}

impl Store {
    pub fn new() -> Store { Store::default() }

    /// Declara el valor por defecto (y fija el tipo). No genera cambio. Si ya hay un
    /// valor asignado de otro tipo, es un error.
    pub fn define(&mut self, key: &str, default: impl Into<Value>) -> Result<()> {
        check_name(key)?;
        let d = default.into();
        if let Some(v) = self.values.get(key) {
            if v.type_name() != d.type_name() {
                return Err(StateError::TypeMismatch { key: key.into(), expected: v.type_name(), found: d.type_name() });
            }
        }
        self.defaults.insert(key.to_string(), d);
        Ok(())
    }

    /// Valor efectivo: el asignado o, si no, el defecto.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key).or_else(|| self.defaults.get(key))
    }
    pub fn get_bool(&self, key: &str) -> Option<bool> { if let Some(Value::Bool(b)) = self.get(key) { Some(*b) } else { None } }
    pub fn get_int(&self, key: &str) -> Option<i64> { if let Some(Value::Int(b)) = self.get(key) { Some(*b) } else { None } }
    pub fn get_float(&self, key: &str) -> Option<f64> { if let Some(Value::Float(b)) = self.get(key) { Some(*b) } else { None } }
    pub fn get_text(&self, key: &str) -> Option<&str> { if let Some(Value::Text(b)) = self.get(key) { Some(b) } else { None } }
    /// Si la variable tiene valor asignado explícitamente (no solo defecto).
    pub fn is_set(&self, key: &str) -> bool { self.values.contains_key(key) }

    /// Asigna. Devuelve `true` si el valor efectivo cambió (y lo anota en la cola).
    pub fn set(&mut self, key: &str, v: impl Into<Value>) -> Result<bool> {
        check_name(key)?;
        let v = v.into();
        let fixed = self.get(key).map(|o| o.type_name());
        if let Some(t) = fixed {
            if t != v.type_name() {
                return Err(StateError::TypeMismatch { key: key.into(), expected: t, found: v.type_name() });
            }
        }
        let old = self.get(key).cloned();
        let changed = old.as_ref() != Some(&v);
        self.values.insert(key.to_string(), v.clone());
        if changed {
            self.push(key, old, Some(v));
        }
        Ok(changed)
    }
    pub fn set_bool(&mut self, key: &str, v: bool) -> Result<bool> { self.set(key, v) }
    pub fn set_int(&mut self, key: &str, v: i64) -> Result<bool> { self.set(key, v) }
    pub fn set_float(&mut self, key: &str, v: f64) -> Result<bool> { self.set(key, v) }
    pub fn set_text(&mut self, key: &str, v: &str) -> Result<bool> { self.set(key, v) }

    /// Suma `delta` a un entero (0 si no existía, saturando) y devuelve el nuevo valor.
    pub fn add_int(&mut self, key: &str, delta: i64) -> Result<i64> {
        let cur = match self.get(key) {
            None => 0,
            Some(Value::Int(i)) => *i,
            Some(o) => return Err(StateError::TypeMismatch { key: key.into(), expected: o.type_name(), found: "int" }),
        };
        let n = cur.saturating_add(delta);
        self.set(key, n)?;
        Ok(n)
    }

    /// Quita el valor asignado (vuelve al defecto). `true` si había algo asignado.
    pub fn reset(&mut self, key: &str) -> bool {
        let old = self.get(key).cloned();
        if self.values.remove(key).is_none() { return false; }
        let new = self.get(key).cloned();
        if old != new { self.push(key, old, new); }
        true
    }

    fn push(&mut self, key: &str, old: Option<Value>, new: Option<Value>) {
        self.revision += 1;
        self.changes.push(Change { key: key.to_string(), old, new });
    }

    /// Contador que sube con cada cambio (para comprobar "¿cambió algo?" sin vaciar la cola).
    pub fn revision(&self) -> u64 { self.revision }
    pub fn has_changes(&self) -> bool { !self.changes.is_empty() }
    /// Vacía y devuelve todos los cambios pendientes, en orden.
    pub fn drain_changes(&mut self) -> Vec<Change> { std::mem::take(&mut self.changes) }
    /// Vacía solo los cambios cuyo nombre empieza por `prefix` (p. ej. `"flags."`); el resto queda.
    pub fn drain_changes_prefix(&mut self, prefix: &str) -> Vec<Change> {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.changes).into_iter().partition(|c| c.key.starts_with(prefix));
        self.changes = rest;
        mine
    }

    /// Variables con valor asignado, por orden de nombre (lo que se guarda).
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> { self.values.iter().map(|(k, v)| (k.as_str(), v)) }
    /// Variables efectivas (asignadas o con defecto) bajo un prefijo, por orden de nombre.
    pub fn iter_prefix(&self, prefix: &str) -> Vec<(&str, &Value)> {
        let mut m: BTreeMap<&str, &Value> = self.defaults.iter().filter(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.as_str(), v)).collect();
        for (k, v) in self.values.iter().filter(|(k, _)| k.starts_with(prefix)) { m.insert(k, v); }
        m.into_iter().collect()
    }

    /// Reemplaza los valores asignados por `vars` (la carga). Los cambios resultantes
    /// se anotan como cualquier otra asignación para que los sistemas reaccionen.
    /// Variables sin defecto y de tipo distinto al de su defecto dan error sin tocar nada.
    pub fn load_values(&mut self, vars: &BTreeMap<String, Value>) -> Result<()> {
        for (k, v) in vars {
            check_name(k)?;
            if let Some(d) = self.defaults.get(k) {
                if d.type_name() != v.type_name() {
                    return Err(StateError::TypeMismatch { key: k.clone(), expected: d.type_name(), found: v.type_name() });
                }
            }
        }
        let olds: Vec<String> = self.values.keys().filter(|k| !vars.contains_key(*k)).cloned().collect();
        for k in olds { self.reset(&k); }
        for (k, v) in vars { self.set(k, v.clone())?; }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_and_types() {
        let mut s = Store::new();
        s.define("flags.intro", false).unwrap();
        assert_eq!(s.get_bool("flags.intro"), Some(false));
        assert!(!s.is_set("flags.intro"));
        assert!(s.set("flags.intro", 3i64).is_err());
        assert!(s.set("mal nombre", 1i64).is_err());
        assert!(s.set("a..b", 1i64).is_err());
    }
    #[test]
    fn change_detection() {
        let mut s = Store::new();
        s.define("flags.x", false).unwrap();
        assert!(!s.set("flags.x", false).unwrap(), "igual al defecto: no hay cambio");
        assert!(s.set("flags.x", true).unwrap());
        assert!(!s.set("flags.x", true).unwrap());
        s.set("n", 1i64).unwrap();
        assert_eq!(s.add_int("n", 4).unwrap(), 5);
        let r = s.revision();
        let all = s.drain_changes();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0], Change { key: "flags.x".into(), old: Some(Value::Bool(false)), new: Some(Value::Bool(true)) });
        assert_eq!(all[1].old, None);
        assert!(!s.has_changes());
        s.reset("flags.x");
        let c = s.drain_changes();
        assert_eq!(c[0].new, Some(Value::Bool(false)));
        assert!(s.revision() > r);
        s.set("flags.a", true).unwrap();
        s.set("inv.b", 2i64).unwrap();
        let f = s.drain_changes_prefix("flags.");
        assert_eq!(f.len(), 1);
        assert_eq!(s.drain_changes().len(), 1);
    }
    #[test]
    fn nan_is_not_a_change() {
        let mut s = Store::new();
        assert!(s.set("f", f64::NAN).unwrap());
        assert!(!s.set("f", f64::NAN).unwrap());
    }
    #[test]
    fn prefix_listing() {
        let mut s = Store::new();
        s.define("flags.b", 1i64).unwrap();
        s.set("flags.a", true).unwrap();
        s.set("otro", true).unwrap();
        let l: Vec<&str> = s.iter_prefix("flags.").iter().map(|(k, _)| *k).collect();
        assert_eq!(l, ["flags.a", "flags.b"]);
    }
}
