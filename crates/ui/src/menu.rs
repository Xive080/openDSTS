//! Menú de opciones / lista navegable: arriba y abajo con salto de elementos deshabilitados, confirmar,
//! cancelar, desplazamiento cuando hay más elementos que filas y un cursor.
//!
//! La lógica ([`Menu::handle`]) es pura y no dibuja: recibe una [`UiAction`] (del crate `input`, con repetición
//! al mantener) y devuelve un [`MenuEvent`]. El dibujo ([`Menu::draw`]) usa el tema (`accent`, `text_dim`).
use crate::draw::{Rect, Ui};
use input::UiAction;

/// Un elemento de la lista.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub label: String,
    pub enabled: bool,
}

/// Resultado de procesar una acción.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    None,
    /// El cursor se movió.
    Moved,
    /// Se confirmó el elemento con ese índice.
    Selected(usize),
    /// Se confirmó un elemento deshabilitado (sin efecto; el juego puede sonar un «no»).
    Blocked(usize),
    Cancelled,
}

/// Lista navegable.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub items: Vec<MenuItem>,
    cursor: usize,
    scroll: usize,
    /// Filas visibles a la vez (mínimo 1).
    pub rows: usize,
    /// Pasar del último al primero (y al revés).
    pub wrap: bool,
}

impl Menu {
    pub fn new<S: Into<String>>(labels: impl IntoIterator<Item = S>, rows: usize) -> Menu {
        let items = labels.into_iter().map(|l| MenuItem { label: l.into(), enabled: true }).collect();
        let mut m = Menu { items, cursor: 0, scroll: 0, rows: rows.max(1), wrap: true };
        m.cursor = m.first_enabled().unwrap_or(0);
        m
    }
    /// Deshabilita/habilita un elemento. Si el cursor queda sobre uno deshabilitado salta al siguiente.
    pub fn set_enabled(&mut self, i: usize, enabled: bool) {
        if let Some(it) = self.items.get_mut(i) {
            it.enabled = enabled;
        }
        if !self.items.get(self.cursor).is_some_and(|it| it.enabled) {
            if let Some(n) = self.step(1).or_else(|| self.step(-1)) {
                self.cursor = n;
            }
        }
        self.fix_scroll();
    }
    /// Reemplaza los elementos conservando, si se puede, la posición del cursor.
    pub fn set_items(&mut self, items: Vec<MenuItem>) {
        self.items = items;
        self.cursor = self.cursor.min(self.items.len().saturating_sub(1));
        if !self.items.get(self.cursor).is_some_and(|it| it.enabled) {
            self.cursor = self.first_enabled().unwrap_or(0);
        }
        self.fix_scroll();
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn scroll(&self) -> usize {
        self.scroll
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn set_cursor(&mut self, i: usize) {
        if i < self.items.len() {
            self.cursor = i;
            self.fix_scroll();
        }
    }
    fn first_enabled(&self) -> Option<usize> {
        self.items.iter().position(|i| i.enabled)
    }
    /// Siguiente elemento habilitado desde el cursor en la dirección `dir` (+1/-1).
    fn step(&self, dir: i32) -> Option<usize> {
        let n = self.items.len() as i32;
        if n == 0 {
            return None;
        }
        let mut i = self.cursor as i32;
        for _ in 0..n {
            i += dir;
            if i < 0 || i >= n {
                if !self.wrap {
                    return None;
                }
                i = i.rem_euclid(n);
            }
            if self.items[i as usize].enabled && i as usize != self.cursor {
                return Some(i as usize);
            }
        }
        None
    }
    fn fix_scroll(&mut self) {
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.cursor >= self.scroll + self.rows {
            self.scroll = self.cursor + 1 - self.rows;
        }
        self.scroll = self.scroll.min(self.items.len().saturating_sub(self.rows));
    }

    /// Procesa una acción.
    pub fn handle(&mut self, a: UiAction) -> MenuEvent {
        match a {
            UiAction::Up | UiAction::Down => {
                match self.step(if a == UiAction::Up { -1 } else { 1 }) {
                    Some(n) => {
                        self.cursor = n;
                        self.fix_scroll();
                        MenuEvent::Moved
                    }
                    None => MenuEvent::None,
                }
            }
            UiAction::Confirm => match self.items.get(self.cursor) {
                Some(it) if it.enabled => MenuEvent::Selected(self.cursor),
                Some(_) => MenuEvent::Blocked(self.cursor),
                None => MenuEvent::None,
            },
            UiAction::Cancel => MenuEvent::Cancelled,
            UiAction::Left | UiAction::Right => MenuEvent::None,
        }
    }
    /// Procesa varias acciones y devuelve el último evento que no sea `None`.
    pub fn handle_all(&mut self, actions: &[UiAction]) -> MenuEvent {
        let mut out = MenuEvent::None;
        for &a in actions {
            let e = self.handle(a);
            if e != MenuEvent::None {
                out = e;
                if matches!(e, MenuEvent::Selected(_) | MenuEvent::Cancelled | MenuEvent::Blocked(_)) {
                    break;
                }
            }
        }
        out
    }

    /// Alto de una fila en unidades de interfaz.
    pub fn row_height(ui: &Ui) -> f32 {
        ui.theme.metric("font_px", 24.0) * 1.6
    }
    /// Tamaño que necesita el menú para `width` de ancho.
    pub fn size(&self, ui: &Ui, width: f32) -> (f32, f32) {
        let pad = ui.theme.metric("padding", 12.0);
        (width, self.rows.min(self.items.len().max(1)) as f32 * Self::row_height(ui) + pad * 2.0)
    }
    /// Dibuja el menú dentro de `r` (panel incluido).
    pub fn draw(&self, ui: &mut Ui, r: Rect) {
        let pad = ui.theme.metric("padding", 12.0);
        let rh = Self::row_height(ui);
        let accent = ui.theme.color("accent", [1.0, 0.82, 0.4, 1.0]);
        let dim = ui.theme.color("text_dim", [0.6, 0.6, 0.65, 1.0]);
        ui.panel(r);
        let inner = r.inset(pad);
        let mut style = ui.text_style();
        let shown = self.rows.min(self.items.len());
        let bar = if self.items.len() > self.rows { 10.0 } else { 0.0 };
        for row in 0..shown {
            let i = self.scroll + row;
            let Some(it) = self.items.get(i) else { break };
            let y = inner.y + row as f32 * rh;
            let sel = i == self.cursor;
            if sel {
                ui.rounded_rect(Rect::new(inner.x, y, inner.w - bar, rh), 6.0, [accent[0], accent[1], accent[2], 0.22], 0.0, [0.0; 4]);
                // cursor: triángulo hacia la derecha hecho de columnas
                for k in 0..4 {
                    let h = 16.0 - k as f32 * 4.0;
                    ui.fill_rect(Rect::new(inner.x + 8.0 + k as f32 * 4.0, y + rh / 2.0 - h / 2.0, 4.0, h), accent);
                }
            }
            style.color = if !it.enabled { dim } else if sel { accent } else { ui.theme.color("text", [1.0; 4]) };
            let (_, th) = ui.measure_text(&it.label, &style, None);
            ui.text(inner.x + 34.0, y + (rh - th) / 2.0, &it.label, &style, Some(inner.w - 34.0 - bar));
        }
        if bar > 0.0 {
            // barra de desplazamiento: pista y pulgar proporcionales
            let track = Rect::new(inner.x + inner.w - 6.0, inner.y, 4.0, shown as f32 * rh);
            ui.fill_rect(track, [1.0, 1.0, 1.0, 0.12]);
            let n = self.items.len() as f32;
            let th = (track.h * self.rows as f32 / n).max(12.0);
            let ty = track.y + (track.h - th) * (self.scroll as f32 / (n - self.rows as f32).max(1.0));
            ui.fill_rect(Rect::new(track.x, ty, track.w, th), accent);
        }
    }
}
