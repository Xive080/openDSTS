//! Inventario/contadores genéricos: id de texto -> cantidad (entera, >= 0) con
//! límites opcionales por id y un límite por defecto, y cola de cambios.
//!
//! Un id sin cantidad no ocupa sitio (0 se borra), pero su límite se conserva.
use crate::{check_name, Result};
use std::collections::BTreeMap;

/// Cambio de cantidad de un id.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemChange {
    pub id: String,
    pub old: i64,
    pub new: i64,
}

/// Inventario.
#[derive(Clone, Debug, Default)]
pub struct Inventory {
    counts: BTreeMap<String, i64>,
    limits: BTreeMap<String, i64>,
    default_limit: Option<i64>,
    changes: Vec<ItemChange>,
}

impl Inventory {
    pub fn new() -> Inventory { Inventory::default() }

    /// Cantidad actual (0 si no hay).
    pub fn count(&self, id: &str) -> i64 { self.counts.get(id).copied().unwrap_or(0) }
    pub fn has(&self, id: &str, n: i64) -> bool { self.count(id) >= n }

    /// Límite efectivo de un id (propio, o el por defecto), si lo hay.
    pub fn limit(&self, id: &str) -> Option<i64> { self.limits.get(id).copied().or(self.default_limit) }
    /// Fija o quita el límite de un id (negativo cuenta como 0). Recorta lo que exceda.
    pub fn set_limit(&mut self, id: &str, limit: Option<i64>) -> Result<()> {
        check_name(id)?;
        match limit {
            Some(l) => { self.limits.insert(id.to_string(), l.max(0)); }
            None => { self.limits.remove(id); }
        }
        self.clamp(id);
        Ok(())
    }
    /// Límite para los ids sin límite propio.
    pub fn set_default_limit(&mut self, limit: Option<i64>) {
        self.default_limit = limit.map(|l| l.max(0));
        let ids: Vec<String> = self.counts.keys().cloned().collect();
        for id in ids { self.clamp(&id); }
    }
    pub fn default_limit(&self) -> Option<i64> { self.default_limit }

    fn clamp(&mut self, id: &str) {
        if let Some(l) = self.limit(id) {
            if self.count(id) > l { self.put(id, l); }
        }
    }
    fn put(&mut self, id: &str, n: i64) {
        let old = self.count(id);
        if old == n { return; }
        if n <= 0 { self.counts.remove(id); } else { self.counts.insert(id.to_string(), n); }
        self.changes.push(ItemChange { id: id.to_string(), old, new: n.max(0) });
    }

    /// Fija la cantidad (recortada a `0..=límite`). Devuelve la cantidad resultante.
    pub fn set(&mut self, id: &str, n: i64) -> Result<i64> {
        check_name(id)?;
        let mut n = n.max(0);
        if let Some(l) = self.limit(id) { n = n.min(l); }
        self.put(id, n);
        Ok(n)
    }
    /// Añade `n` (>= 0) respetando el límite; devuelve cuánto se añadió de verdad.
    pub fn add(&mut self, id: &str, n: i64) -> Result<i64> {
        check_name(id)?;
        let before = self.count(id);
        let mut target = before.saturating_add(n.max(0));
        if let Some(l) = self.limit(id) { target = target.min(l.max(before)); }
        self.put(id, target);
        Ok(target - before)
    }
    /// Quita `n` todo o nada: `false` (y sin cambios) si no hay suficiente.
    pub fn remove(&mut self, id: &str, n: i64) -> bool {
        let n = n.max(0);
        let c = self.count(id);
        if c < n { return false; }
        self.put(id, c - n);
        true
    }

    /// Ids con cantidad > 0, por orden.
    pub fn iter(&self) -> impl Iterator<Item = (&str, i64)> { self.counts.iter().map(|(k, v)| (k.as_str(), *v)) }
    /// Límites propios, por orden.
    pub fn limits(&self) -> impl Iterator<Item = (&str, i64)> { self.limits.iter().map(|(k, v)| (k.as_str(), *v)) }
    pub fn is_empty(&self) -> bool { self.counts.is_empty() }

    pub fn has_changes(&self) -> bool { !self.changes.is_empty() }
    pub fn drain_changes(&mut self) -> Vec<ItemChange> { std::mem::take(&mut self.changes) }

    /// Reemplaza contenido y límites (la carga). Los cambios se anotan.
    pub fn load(&mut self, counts: &BTreeMap<String, i64>, limits: &BTreeMap<String, i64>, default_limit: Option<i64>) -> Result<()> {
        for k in counts.keys().chain(limits.keys()) { check_name(k)?; }
        self.limits = limits.iter().map(|(k, v)| (k.clone(), (*v).max(0))).collect();
        self.default_limit = default_limit.map(|l| l.max(0));
        let stale: Vec<String> = self.counts.keys().filter(|k| !counts.contains_key(*k)).cloned().collect();
        for k in stale { self.put(&k, 0); }
        for (k, v) in counts { self.set(k, *v)?; }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits_and_all_or_nothing() {
        let mut i = Inventory::new();
        i.set_limit("potion", Some(5)).unwrap();
        assert_eq!(i.add("potion", 3).unwrap(), 3);
        assert_eq!(i.add("potion", 9).unwrap(), 2);
        assert_eq!(i.count("potion"), 5);
        assert!(!i.remove("potion", 6));
        assert_eq!(i.count("potion"), 5);
        assert!(i.remove("potion", 5));
        assert!(i.is_empty());
        assert_eq!(i.limit("potion"), Some(5), "el límite sobrevive a quedar a 0");
        i.set_default_limit(Some(2));
        assert_eq!(i.add("coin", 10).unwrap(), 2);
        i.set_limit("coin", Some(1)).unwrap();
        assert_eq!(i.count("coin"), 1);
        assert!(i.add("mal id", 1).is_err());
    }
    #[test]
    fn changes_queue() {
        let mut i = Inventory::new();
        i.add("a", 2).unwrap();
        i.add("a", 0).unwrap();
        i.remove("a", 1);
        let c = i.drain_changes();
        assert_eq!(c, vec![ItemChange { id: "a".into(), old: 0, new: 2 }, ItemChange { id: "a".into(), old: 2, new: 1 }]);
    }
}
