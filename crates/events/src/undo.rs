//! Pila de deshacer/rehacer a nivel de texto, independiente del editor gráfico.
//!
//! Guarda el texto actual y, por cada cambio, un parche mínimo (posición en bytes, fragmento
//! viejo y fragmento nuevo, calculado por prefijo y sufijo comunes). Deshacer y rehacer
//! reconstruyen el texto **byte a byte**. Una edición nueva descarta la cola de rehacer.
use crate::edit::Edit;

#[derive(Clone, Debug)]
struct Patch {
    pos: usize,
    old: String,
    new: String,
    label: String,
}

/// Historial de un texto.
#[derive(Clone, Debug)]
pub struct UndoStack {
    text: String,
    undo: Vec<Patch>,
    redo: Vec<Patch>,
    limit: usize,
}

impl UndoStack {
    /// Historial vacío sobre `text` (hasta 1000 pasos de deshacer).
    pub fn new(text: impl Into<String>) -> UndoStack { UndoStack { text: text.into(), undo: vec![], redo: vec![], limit: 1000 } }
    /// Cambia el máximo de pasos que se recuerdan (los más antiguos se olvidan).
    pub fn with_limit(mut self, limit: usize) -> UndoStack {
        self.limit = limit.max(1);
        self.undo.drain(..self.undo.len().saturating_sub(self.limit));
        self
    }
    /// Texto actual.
    pub fn text(&self) -> &str { &self.text }
    pub fn can_undo(&self) -> bool { !self.undo.is_empty() }
    pub fn can_redo(&self) -> bool { !self.redo.is_empty() }
    /// Etiqueta del paso que desharía `undo`.
    pub fn undo_label(&self) -> Option<&str> { self.undo.last().map(|p| p.label.as_str()) }
    /// Etiqueta del paso que rehará `redo`.
    pub fn redo_label(&self) -> Option<&str> { self.redo.last().map(|p| p.label.as_str()) }
    pub fn undo_len(&self) -> usize { self.undo.len() }
    pub fn redo_len(&self) -> usize { self.redo.len() }

    /// Registra el texto nuevo. Devuelve `false` (sin registrar nada) si es igual al actual.
    pub fn set(&mut self, new_text: impl Into<String>, label: &str) -> bool {
        let new_text: String = new_text.into();
        if new_text == self.text {
            return false;
        }
        let (a, b) = (&self.text, &new_text);
        let max = a.len().min(b.len());
        let mut p = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count().min(max);
        while !(a.is_char_boundary(p) && b.is_char_boundary(p)) {
            p -= 1;
        }
        let rest = max - p;
        let mut s = a.bytes().rev().zip(b.bytes().rev()).take_while(|(x, y)| x == y).count().min(rest);
        while !(a.is_char_boundary(a.len() - s) && b.is_char_boundary(b.len() - s)) {
            s -= 1;
        }
        self.undo.push(Patch { pos: p, old: a[p..a.len() - s].to_string(), new: b[p..b.len() - s].to_string(), label: label.to_string() });
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.text = new_text;
        true
    }
    /// Registra el resultado de una edición.
    pub fn apply(&mut self, e: &Edit, label: &str) -> bool { self.set(e.nuevo_texto.clone(), label) }
    /// Deshace el último paso. `false` si no hay nada que deshacer.
    pub fn undo(&mut self) -> bool {
        let Some(p) = self.undo.pop() else { return false };
        self.text.replace_range(p.pos..p.pos + p.new.len(), &p.old);
        self.redo.push(p);
        true
    }
    /// Rehace el último paso deshecho. `false` si no hay nada que rehacer.
    pub fn redo(&mut self) -> bool {
        let Some(p) = self.redo.pop() else { return false };
        self.text.replace_range(p.pos..p.pos + p.old.len(), &p.new);
        self.undo.push(p);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deshacer_y_rehacer_exactos() {
        let mut u = UndoStack::new("héllo\nmundo ñ\n");
        assert!(u.set("héllo\nmundo ñ\nmás ñ\n", "a"));
        assert!(u.set("hólo\nmundo ñ\nmás ñ\n", "b"));
        assert!(!u.set("hólo\nmundo ñ\nmás ñ\n", "igual"));
        assert_eq!(u.undo_label(), Some("b"));
        assert!(u.undo() && u.undo() && !u.undo());
        assert_eq!(u.text(), "héllo\nmundo ñ\n");
        assert!(u.redo() && u.redo() && !u.redo());
        assert_eq!(u.text(), "hólo\nmundo ñ\nmás ñ\n");
        u.undo();
        u.set("otro", "c");
        assert!(!u.can_redo());
    }
    #[test]
    fn limite() {
        let mut u = UndoStack::new("").with_limit(2);
        for i in 1..=5 {
            u.set("x".repeat(i), "p");
        }
        assert_eq!(u.undo_len(), 2);
    }
}
