//! HUD: barras (vida, progreso), etiquetas y contadores enlazados a variables de `state::Store` o al inventario,
//! más notificaciones temporales.
//!
//! El HUD no lee el almacén en cada fotograma: guarda el último valor y lo actualiza con los cambios que
//! entrega `Store::drain_changes` / `Inventory::drain_changes` ([`Hud::observe`], o [`Hud::update`] que los vacía
//! él mismo). Con [`Hud::bind`] toma los valores actuales al empezar (o tras cargar una partida). Las barras se
//! mueven suavemente hacia su valor.
use crate::draw::{Anchor, Rect, Ui};
use state::{Change, Inventory, ItemChange, Store, Value};

/// Hasta dónde llega una barra.
#[derive(Clone, Debug, PartialEq)]
pub enum BarMax {
    Const(f64),
    /// Variable numérica del almacén.
    Var(String),
}

/// Tipo de elemento del HUD.
#[derive(Clone, Debug, PartialEq)]
pub enum HudKind {
    /// Barra de `var` (entera o decimal) sobre un máximo, con etiqueta opcional («Vida»).
    Bar { var: String, max: BarMax, fill: [f32; 4], label: String },
    /// Texto: `format` con `{}` sustituido por el valor de `var`.
    Label { var: String, format: String },
    /// Cantidad de un objeto del inventario con un prefijo («Monedas»).
    Counter { item: String, prefix: String },
}

/// Un elemento colocado en pantalla.
#[derive(Clone, Debug)]
pub struct HudElement {
    pub kind: HudKind,
    pub anchor: Anchor,
    pub margin: (f32, f32),
    pub size: (f32, f32),
    cur: f64,
    max: f64,
    shown: f64,
    text: String,
}

struct Notice {
    text: String,
    left: f32,
}

/// El HUD completo.
pub struct Hud {
    pub elements: Vec<HudElement>,
    notices: Vec<Notice>,
    /// Segundos que dura una notificación.
    pub notice_secs: f32,
    /// Máximo de notificaciones a la vez (las más antiguas se descartan).
    pub max_notices: usize,
    /// Si es `true`, cada objeto que sube en el inventario genera «+N id».
    pub announce_items: bool,
    pub visible: bool,
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Bool(b) => *b as i64 as f64,
        Value::Text(t) => t.parse().unwrap_or(0.0),
    }
}
fn show(v: &Value) -> String {
    match v {
        Value::Int(i) => i.to_string(),
        Value::Float(f) => format!("{f:.1}"),
        Value::Bool(b) => if *b { "sí".into() } else { "no".into() },
        Value::Text(t) => t.clone(),
    }
}

impl Default for Hud {
    fn default() -> Self {
        Hud { elements: Vec::new(), notices: Vec::new(), notice_secs: 3.0, max_notices: 4, announce_items: false, visible: true }
    }
}

impl Hud {
    pub fn new() -> Hud {
        Hud::default()
    }
    fn add(&mut self, kind: HudKind, anchor: Anchor, margin: (f32, f32), size: (f32, f32)) -> usize {
        self.elements.push(HudElement { kind, anchor, margin, size, cur: 0.0, max: 1.0, shown: 0.0, text: String::new() });
        self.elements.len() - 1
    }
    /// Barra de `var` con máximo fijo. Devuelve el índice del elemento.
    pub fn bar(&mut self, var: &str, max: f64, label: &str, fill: [f32; 4], anchor: Anchor, margin: (f32, f32), size: (f32, f32)) -> usize {
        let i = self.add(HudKind::Bar { var: var.into(), max: BarMax::Const(max), fill, label: label.into() }, anchor, margin, size);
        self.elements[i].max = max;
        i
    }
    /// Barra de `var` con el máximo en otra variable.
    pub fn bar_var(&mut self, var: &str, max_var: &str, label: &str, fill: [f32; 4], anchor: Anchor, margin: (f32, f32), size: (f32, f32)) -> usize {
        self.add(HudKind::Bar { var: var.into(), max: BarMax::Var(max_var.into()), fill, label: label.into() }, anchor, margin, size)
    }
    pub fn label(&mut self, var: &str, format: &str, anchor: Anchor, margin: (f32, f32)) -> usize {
        self.add(HudKind::Label { var: var.into(), format: format.into() }, anchor, margin, (0.0, 0.0))
    }
    pub fn counter(&mut self, item: &str, prefix: &str, anchor: Anchor, margin: (f32, f32)) -> usize {
        self.add(HudKind::Counter { item: item.into(), prefix: prefix.into() }, anchor, margin, (0.0, 0.0))
    }

    /// Lee los valores actuales (al empezar o tras cargar una partida). Las barras saltan sin animar.
    pub fn bind(&mut self, store: &Store, inv: &Inventory) {
        for e in &mut self.elements {
            match &e.kind {
                HudKind::Bar { var, max, .. } => {
                    e.cur = store.get(var).map_or(0.0, num);
                    e.max = match max {
                        BarMax::Const(m) => *m,
                        BarMax::Var(v) => store.get(v).map_or(1.0, num),
                    };
                    e.shown = e.cur;
                }
                HudKind::Label { var, format } => e.text = format.replace("{}", &store.get(var).map_or(String::new(), show)),
                HudKind::Counter { item, prefix } => {
                    e.cur = inv.count(item) as f64;
                    e.text = format!("{prefix} {}", inv.count(item));
                }
            }
        }
    }

    /// Aplica cambios ya extraídos del almacén y del inventario.
    pub fn observe(&mut self, changes: &[Change], items: &[ItemChange]) {
        for c in changes {
            for e in &mut self.elements {
                match &e.kind {
                    HudKind::Bar { var, max, .. } => {
                        if &c.key == var {
                            e.cur = c.new.as_ref().map_or(0.0, num);
                        }
                        if let BarMax::Var(v) = max {
                            if &c.key == v {
                                e.max = c.new.as_ref().map_or(1.0, num);
                            }
                        }
                    }
                    HudKind::Label { var, format } => {
                        if &c.key == var {
                            e.text = format.replace("{}", &c.new.as_ref().map_or(String::new(), show));
                        }
                    }
                    HudKind::Counter { .. } => {}
                }
            }
        }
        for c in items {
            for e in &mut self.elements {
                if let HudKind::Counter { item, prefix } = &e.kind {
                    if &c.id == item {
                        e.cur = c.new as f64;
                        e.text = format!("{prefix} {}", c.new);
                    }
                }
            }
            if self.announce_items && c.new > c.old {
                self.notify(&format!("+{} {}", c.new - c.old, c.id));
            }
        }
    }

    /// Vacía las colas de cambios de `store` e `inv`, las aplica y avanza `dt` (animación y notificaciones).
    /// No usar si otro sistema (los eventos) necesita esos cambios: entonces llamar a `observe` con una copia.
    pub fn update(&mut self, store: &mut Store, inv: &mut Inventory, dt: f32) {
        let (c, i) = (store.drain_changes(), inv.drain_changes());
        self.observe(&c, &i);
        self.tick(dt);
    }
    /// Avanza `dt`: las barras se acercan a su valor y caducan las notificaciones.
    pub fn tick(&mut self, dt: f32) {
        let k = 1.0 - (-12.0 * dt.max(0.0) as f64).exp();
        for e in &mut self.elements {
            if matches!(e.kind, HudKind::Bar { .. }) {
                e.shown += (e.cur - e.shown) * k;
                if (e.cur - e.shown).abs() < 1e-3 * e.max.abs().max(1.0) {
                    e.shown = e.cur;
                }
            }
        }
        for n in &mut self.notices {
            n.left -= dt;
        }
        self.notices.retain(|n| n.left > 0.0);
    }
    /// Añade una notificación temporal.
    pub fn notify(&mut self, text: &str) {
        self.notices.push(Notice { text: text.into(), left: self.notice_secs });
        while self.notices.len() > self.max_notices {
            self.notices.remove(0);
        }
    }
    /// Textos de las notificaciones activas, de la más antigua a la más nueva.
    pub fn notices(&self) -> Vec<&str> {
        self.notices.iter().map(|n| n.text.as_str()).collect()
    }
    /// Valor actual y máximo de una barra (para pruebas).
    pub fn bar_value(&self, i: usize) -> Option<(f64, f64)> {
        self.elements.get(i).filter(|e| matches!(e.kind, HudKind::Bar { .. })).map(|e| (e.cur, e.max))
    }
    /// Fracción dibujada de una barra, entre 0 y 1.
    pub fn bar_shown(&self, i: usize) -> Option<f64> {
        self.elements.get(i).filter(|e| matches!(e.kind, HudKind::Bar { .. })).map(|e| if e.max > 0.0 { (e.shown / e.max).clamp(0.0, 1.0) } else { 0.0 })
    }
    /// Texto de una etiqueta o contador.
    pub fn text(&self, i: usize) -> Option<&str> {
        self.elements.get(i).filter(|e| !matches!(e.kind, HudKind::Bar { .. })).map(|e| e.text.as_str())
    }

    /// Dibuja todos los elementos y las notificaciones (arriba a la derecha, apiladas).
    pub fn draw(&self, ui: &mut Ui) {
        if !self.visible {
            return;
        }
        let st = ui.text_style();
        let radius = ui.theme.metric("radius", 8.0);
        for e in &self.elements {
            match &e.kind {
                HudKind::Bar { label, fill, .. } => {
                    let r = ui.anchor(e.anchor, e.size, e.margin);
                    let back = ui.theme.color("panel", [0.1, 0.1, 0.15, 0.9]);
                    let border = ui.theme.color("panel_border", [0.5, 0.7, 1.0, 1.0]);
                    ui.rounded_rect(r, radius.min(r.h / 2.0), back, 2.0, border);
                    let inner = r.inset(3.0);
                    let w = (inner.w as f64 * if e.max > 0.0 { (e.shown / e.max).clamp(0.0, 1.0) } else { 0.0 }) as f32;
                    if w > 1.0 {
                        ui.rounded_rect(Rect::new(inner.x, inner.y, w, inner.h), (radius - 2.0).min(inner.h / 2.0).max(0.0), *fill, 0.0, [0.0; 4]);
                    }
                    let mut ls = st;
                    ls.size = (r.h * 0.62).clamp(10.0, st.size);
                    let t = if label.is_empty() { format!("{:.0} / {:.0}", e.cur, e.max) } else { format!("{label}  {:.0} / {:.0}", e.cur, e.max) };
                    let (tw, th) = ui.measure_text(&t, &ls, None);
                    ui.text(r.x + (r.w - tw) / 2.0, r.y + (r.h - th) / 2.0, &t, &ls, None);
                }
                HudKind::Label { .. } | HudKind::Counter { .. } => {
                    let (tw, th) = ui.measure_text(&e.text, &st, None);
                    let r = ui.anchor(e.anchor, (tw, th), e.margin);
                    ui.text(r.x, r.y, &e.text, &st, None);
                }
            }
        }
        let mut y = 24.0;
        for n in self.notices.iter().rev() {
            let (tw, th) = ui.measure_text(&n.text, &st, None);
            let r = ui.anchor(Anchor::TopRight, (tw + 32.0, th + 16.0), (24.0, y));
            let a = (n.left / 0.5).clamp(0.0, 1.0);
            let mut bg = ui.theme.color("panel", [0.1, 0.1, 0.15, 0.9]);
            bg[3] *= a;
            ui.rounded_rect(r, radius, bg, 0.0, [0.0; 4]);
            let mut ts = st;
            ts.color[3] *= a;
            ui.text(r.x + 16.0, r.y + 8.0, &n.text, &ts, None);
            y += th + 24.0;
        }
    }
}
