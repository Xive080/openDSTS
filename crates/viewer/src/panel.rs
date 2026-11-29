//! Panel lateral reutilizable (modo inmediato) sobre el crate `ui`.
//!
//! Cada fotograma el visor llama a los widgets en orden y el panel los coloca en columna. Los widgets se numeran por orden
//! de llamada y [`PanelState::focus`] guarda cuál tiene el foco (borde de acento). Entrada:
//! * Teclado y mando: las [`UiAction`] (crate `input`, `UiNav`): Arriba/Abajo mueven el foco (dentro de una lista mueven la
//!   selección y solo al llegar al borde pasan al widget vecino); Izquierda/Derecha cambian pestaña, deslizador o casilla;
//!   Confirmar pulsa botones, casillas y listas.
//! * Ratón: un clic sobre un widget le da el foco y lo activa (en un deslizador fija el valor según la posición, también
//!   al arrastrar con el botón mantenido).
//!
//! * Desplazamiento: si el contenido es más alto que la ventana, la rueda sobre el panel ([`Panel::wheel`]) y el foco del
//!   teclado lo desplazan; se dibuja una barra a la derecha.
//! * Texto: con fuente bitmap (sin acentos) todo texto pasa por [`strip_accents`]; el título largo se recorta con puntos
//!   suspensivos en medio (conserva el final, donde está la extensión) para que ocupe una sola línea.
//!
//! Widgets: [`Panel::title`], [`Panel::label`], [`Panel::section`], [`Panel::separator`], [`Panel::tabs`], [`Panel::checkbox`],
//! [`Panel::slider`], [`Panel::button`], [`Panel::list`], [`Panel::text_field`]. La lógica de foco, edición y desplazamiento
//! no necesita GPU (se prueba con fuente bitmap).

use input::UiAction;
use ui::{Rect, TextStyle, Ui};

/// Estado persistente entre fotogramas.
#[derive(Debug, Clone, Default)]
pub struct PanelState {
    pub focus: usize,
    /// Número de widgets del último fotograma (para acotar el foco).
    pub count: usize,
    /// Desplazamiento vertical del contenido, en unidades de interfaz (0 = arriba).
    pub scroll: f32,
    /// Altura total del contenido del último fotograma (sin desplazar), en unidades de interfaz.
    pub content_h: f32,
    /// Campo de texto en edición, si lo hay.
    pub edit: Option<EditState>,
    prev_focus: usize,
}

impl PanelState {
    /// ¿Hay un campo de texto recogiendo el teclado?
    pub fn is_editing(&self) -> bool {
        self.edit.is_some()
    }
}

/// Edición en curso de un campo de texto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditState {
    /// Widget (por orden de llamada) que se edita.
    pub id: usize,
    /// Posición del cursor en caracteres.
    pub cursor: usize,
    /// Texto original (Esc lo restaura).
    pub backup: String,
}

/// Entrada de teclado para editar texto (las flechas e Intro llegan como [`UiAction`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEvent {
    Char(char),
    Backspace,
    Delete,
    Home,
    End,
    /// Cancela la edición y restaura el texto original.
    Escape,
}

/// Quita acentos y signos españoles de un texto para la fuente bitmap (que solo tiene ASCII).
pub fn strip_accents(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'Á' | 'À' | 'Ä' | 'Â' => 'A',
            'É' | 'È' | 'Ë' | 'Ê' => 'E',
            'Í' | 'Ì' | 'Ï' | 'Î' => 'I',
            'Ó' | 'Ò' | 'Ö' | 'Ô' => 'O',
            'Ú' | 'Ù' | 'Ü' | 'Û' => 'U',
            'ñ' => 'n',
            'Ñ' => 'N',
            'ç' => 'c',
            'Ç' => 'C',
            '¿' => '?',
            '¡' => '!',
            _ => c,
        })
        .collect()
}

/// Estado de una lista seleccionable (lo guarda el visor).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListState {
    pub selected: usize,
    pub scroll: usize,
}

/// Resultado de [`Panel::list`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListEvent {
    None,
    /// Cambió la selección.
    Moved,
    /// Se confirmó (Confirmar o clic) el elemento seleccionado.
    Activated,
}

/// Ratón para un fotograma, en píxeles de ventana.
#[derive(Debug, Clone, Copy, Default)]
pub struct PanelMouse {
    pub pos: (f32, f32),
    pub clicked: bool,
    pub held: bool,
}

pub const PANEL_WIDTH: f32 = 340.0;
const ROW: f32 = 30.0;
const TEXT: f32 = 20.0;
const PAD: f32 = 10.0;

/// Contexto de un fotograma de panel.
pub struct Panel<'a> {
    pub ui: &'a mut Ui,
    st: &'a mut PanelState,
    /// Rectángulo del panel en unidades de interfaz.
    pub rect: Rect,
    y: f32,
    id: usize,
    actions: Vec<UiAction>,
    mouse: (f32, f32),
    clicked: bool,
    held: bool,
    events: Vec<TextEvent>,
    /// (y, alto) de cada widget enfocable de este fotograma, para mantener visible el foco.
    slots: Vec<(f32, f32)>,
}

impl<'a> Panel<'a> {
    /// Empieza el panel pegado al borde izquierdo de la pantalla y a toda su altura. `mouse.pos` en píxeles.
    pub fn begin(ui: &'a mut Ui, st: &'a mut PanelState, actions: &[UiAction], mouse: PanelMouse) -> Panel<'a> {
        let (_, h) = ui.screen_size();
        let rect = Rect::new(0.0, 0.0, PANEL_WIDTH, h);
        let s = ui.scale();
        ui.panel(rect);
        st.scroll = st.scroll.clamp(0.0, (st.content_h + PAD - h).max(0.0));
        let y = PAD - st.scroll;
        Panel { ui, st, rect, y, id: 0, actions: actions.to_vec(), mouse: (mouse.pos.0 / s, mouse.pos.1 / s), clicked: mouse.clicked, held: mouse.held, events: Vec::new(), slots: Vec::new() }
    }

    /// Desplaza el panel con la rueda (`w` pasos; positivo sube el contenido a ver lo de arriba). Llamar antes de los widgets.
    pub fn wheel(&mut self, w: f32) {
        if w == 0.0 {
            return;
        }
        let max = (self.st.content_h + PAD - self.rect.h).max(0.0);
        let new = (self.st.scroll - w * 40.0).clamp(0.0, max);
        self.y += self.st.scroll - new;
        self.st.scroll = new;
    }

    /// Texto tecleado y teclas de edición del fotograma (los recoge el campo de texto en edición). Antes de los widgets.
    pub fn text_events(&mut self, ev: Vec<TextEvent>) {
        self.events = ev;
    }

    /// Texto tal como se puede dibujar: sin acentos si no hay fuente vectorial.
    fn plain(&self, s: &str) -> String {
        if self.ui.fonts.has_vector() {
            s.to_string()
        } else {
            strip_accents(s)
        }
    }

    /// Recorta `s` a `max_w` con «...» en medio, conservando el final (donde suele estar la extensión).
    fn elide(&mut self, s: &str, st: &TextStyle, max_w: f32) -> String {
        let s = self.plain(s);
        if self.ui.measure_text(&s, st, None).0 <= max_w {
            return s;
        }
        let c: Vec<char> = s.chars().collect();
        let mut tail = (c.len() / 3).min(10);
        loop {
            for head in (0..=c.len().saturating_sub(tail)).rev() {
                let cand: String = c[..head].iter().chain(['.', '.', '.'].iter()).chain(c[c.len() - tail..].iter()).collect();
                if head + tail < c.len() && self.ui.measure_text(&cand, st, None).0 <= max_w {
                    return cand;
                }
            }
            if tail == 0 {
                return "...".to_string();
            }
            tail -= 1;
        }
    }

    /// Ancho del panel en píxeles físicos (para saber si el cursor está encima).
    pub fn width_px(ui: &Ui) -> f32 {
        PANEL_WIDTH * ui.scale()
    }

    fn style(&self) -> TextStyle {
        TextStyle { size: TEXT, ..self.ui.text_style() }
    }
    fn colors(&self) -> ([f32; 4], [f32; 4], [f32; 4]) {
        (self.ui.theme.color("text", [1.0; 4]), self.ui.theme.color("text_dim", [0.6, 0.6, 0.65, 1.0]), self.ui.theme.color("accent", [1.0, 0.82, 0.4, 1.0]))
    }
    fn next_rect(&mut self, h: f32) -> Rect {
        let r = Rect::new(PAD, self.y, self.rect.w - 2.0 * PAD, h);
        self.y += h + 4.0;
        r
    }
    fn text_at(&mut self, r: Rect, s: &str, color: [f32; 4]) {
        let mut st = self.style();
        st.color = color;
        let s = self.plain(s);
        let (_, th) = self.ui.measure_text(&s, &st, None);
        self.ui.text(r.x + 8.0, r.y + (r.h - th) / 2.0, &s, &st, Some(r.w - 16.0));
    }
    /// Reserva un widget enfocable. Devuelve (id, tiene el foco, clic dentro de su rectángulo).
    fn slot(&mut self, r: Rect) -> (usize, bool, bool) {
        let id = self.id;
        self.id += 1;
        self.slots.push((r.y, r.h));
        let hit = self.clicked && r.contains(self.mouse.0, self.mouse.1);
        if hit {
            self.st.focus = id;
        }
        let focused = self.st.focus == id;
        if focused {
            let (_, _, accent) = self.colors();
            self.ui.rounded_rect(r, 6.0, [accent[0], accent[1], accent[2], 0.14], 2.0, accent);
        }
        (id, focused, hit)
    }
    fn take(&mut self, a: UiAction) -> bool {
        match self.actions.iter().position(|x| *x == a) {
            Some(i) => {
                self.actions.remove(i);
                true
            }
            None => false,
        }
    }

    // ---- widgets sin foco
    pub fn title(&mut self, s: &str) {
        let r = self.next_rect(ROW + 4.0);
        let (text, _, accent) = self.colors();
        let _ = text;
        let mut st = self.style();
        st.size = TEXT + 4.0;
        st.color = accent;
        let s = self.elide(s, &st, r.w - 16.0);
        let (_, th) = self.ui.measure_text(&s, &st, None);
        self.ui.text(r.x + 8.0, r.y + (r.h - th) / 2.0, &s, &st, None);
    }
    pub fn label(&mut self, s: &str) {
        let r = self.next_rect(ROW);
        let (text, _, _) = self.colors();
        self.text_at(r, s, text);
    }
    pub fn dim_label(&mut self, s: &str) {
        let r = self.next_rect(ROW);
        let (_, dim, _) = self.colors();
        self.text_at(r, s, dim);
    }
    pub fn section(&mut self, s: &str) {
        self.y += 6.0;
        let r = self.next_rect(ROW - 4.0);
        let (_, dim, accent) = self.colors();
        self.text_at(r, &s.to_uppercase(), dim);
        self.ui.fill_rect(Rect::new(r.x, r.y + r.h, r.w, 1.5), [accent[0], accent[1], accent[2], 0.6]);
        self.y += 4.0;
    }
    pub fn separator(&mut self) {
        self.y += 8.0;
    }

    // ---- widgets con foco
    /// Fila de pestañas; Izquierda/Derecha (con el foco) o clic cambian `sel`. Devuelve si cambió.
    pub fn tabs(&mut self, names: &[&str], sel: &mut usize) -> bool {
        let r = self.next_rect(ROW + 2.0);
        let (id, focused, _) = self.slot(r);
        let (text, dim, accent) = self.colors();
        let n = names.len().max(1);
        let w = r.w / n as f32;
        let before = *sel;
        for (i, name) in names.iter().enumerate() {
            let cell = Rect::new(r.x + i as f32 * w, r.y, w, r.h);
            if self.clicked && cell.contains(self.mouse.0, self.mouse.1) {
                *sel = i;
                self.st.focus = id;
            }
            let on = i == *sel;
            self.ui.rounded_rect(cell.inset(2.0), 5.0, if on { [accent[0], accent[1], accent[2], 0.30] } else { [1.0, 1.0, 1.0, 0.05] }, 0.0, [0.0; 4]);
            let mut st = self.style();
            st.size = TEXT - 2.0;
            st.color = if on { text } else { dim };
            let name = self.plain(name);
            let (tw, th) = self.ui.measure_text(&name, &st, None);
            self.ui.text(cell.x + (cell.w - tw) / 2.0, cell.y + (cell.h - th) / 2.0, &name, &st, None);
        }
        if focused && !names.is_empty() {
            if self.take(UiAction::Left) {
                *sel = (*sel + names.len() - 1) % names.len();
            }
            if self.take(UiAction::Right) {
                *sel = (*sel + 1) % names.len();
            }
        }
        *sel = (*sel).min(names.len().saturating_sub(1));
        *sel != before
    }

    /// Casilla; Confirmar, Izquierda/Derecha o clic la invierten. Devuelve si cambió.
    pub fn checkbox(&mut self, label: &str, value: &mut bool) -> bool {
        let r = self.next_rect(ROW);
        let (_, focused, hit) = self.slot(r);
        let (text, _, accent) = self.colors();
        let mut flip = hit;
        if focused {
            flip |= self.take(UiAction::Confirm) | self.take(UiAction::Left) | self.take(UiAction::Right);
        }
        if flip {
            *value = !*value;
        }
        let b = Rect::new(r.x + 8.0, r.y + (r.h - 18.0) / 2.0, 18.0, 18.0);
        self.ui.rounded_rect(b, 3.0, [0.0, 0.0, 0.0, 0.35], 2.0, text);
        if *value {
            self.ui.fill_rect(b.inset(4.0), accent);
        }
        let tr = Rect::new(r.x + 30.0, r.y, r.w - 30.0, r.h);
        self.text_at(tr, label, text);
        flip
    }

    /// Deslizador `min..=max`; Izquierda/Derecha mueven 5% del rango, el ratón fija el valor. Devuelve si cambió.
    pub fn slider(&mut self, label: &str, value: &mut f32, min: f32, max: f32) -> bool {
        let r = self.next_rect(ROW + 8.0);
        let (_, focused, hit) = self.slot(r);
        let (text, _, accent) = self.colors();
        let before = *value;
        let track = Rect::new(r.x + 10.0, r.y + r.h - 12.0, r.w - 20.0, 6.0);
        let dragging = self.held && Rect::new(track.x - 6.0, r.y, track.w + 12.0, r.h).contains(self.mouse.0, self.mouse.1) && (self.st.focus == self.id - 1);
        if hit || dragging {
            let t = ((self.mouse.0 - track.x) / track.w).clamp(0.0, 1.0);
            *value = min + (max - min) * t;
        }
        if focused {
            let step = (max - min) * 0.05;
            if self.take(UiAction::Left) {
                *value -= step;
            }
            if self.take(UiAction::Right) {
                *value += step;
            }
        }
        *value = value.clamp(min.min(max), max.max(min));
        let t = if max > min { (*value - min) / (max - min) } else { 0.0 };
        let top = Rect::new(r.x, r.y, r.w, r.h - 12.0);
        self.text_at(top, &format!("{label}: {:.2}", *value), text);
        self.ui.rounded_rect(track, 3.0, [1.0, 1.0, 1.0, 0.18], 0.0, [0.0; 4]);
        self.ui.rounded_rect(Rect::new(track.x, track.y, track.w * t, track.h), 3.0, accent, 0.0, [0.0; 4]);
        self.ui.rounded_rect(Rect::new(track.x + track.w * t - 5.0, track.y - 4.0, 10.0, 14.0), 3.0, text, 0.0, [0.0; 4]);
        (*value - before).abs() > f32::EPSILON
    }

    /// Botón; Confirmar o clic lo pulsan.
    pub fn button(&mut self, label: &str) -> bool {
        let r = self.next_rect(ROW + 2.0);
        let (_, focused, hit) = self.slot(r);
        let (text, _, _) = self.colors();
        let pressed = hit || (focused && self.take(UiAction::Confirm));
        self.ui.rounded_rect(r.inset(2.0), 6.0, [1.0, 1.0, 1.0, if pressed { 0.25 } else { 0.08 }], 0.0, [0.0; 4]);
        let mut st = self.style();
        st.color = text;
        let label = self.plain(label);
        let (tw, th) = self.ui.measure_text(&label, &st, None);
        self.ui.text(r.x + (r.w - tw) / 2.0, r.y + (r.h - th) / 2.0, &label, &st, None);
        pressed
    }

    /// Lista seleccionable con `rows` filas visibles y desplazamiento. Arriba/Abajo mueven la selección y, en el primer o
    /// último elemento, pasan el foco al widget vecino; Confirmar o clic en la fila seleccionada devuelve `Activated`.
    pub fn list(&mut self, items: &[String], st: &mut ListState, rows: usize) -> ListEvent {
        let rows = rows.max(1);
        let r = self.next_rect(rows as f32 * ROW + 6.0);
        let (_, focused, hit) = self.slot(r);
        let (text, dim, accent) = self.colors();
        let mut ev = ListEvent::None;
        if !items.is_empty() {
            st.selected = st.selected.min(items.len() - 1);
            if focused {
                if self.actions.contains(&UiAction::Down) && st.selected + 1 < items.len() {
                    self.take(UiAction::Down);
                    st.selected += 1;
                    ev = ListEvent::Moved;
                }
                if self.actions.contains(&UiAction::Up) && st.selected > 0 {
                    self.take(UiAction::Up);
                    st.selected -= 1;
                    ev = ListEvent::Moved;
                }
                if self.take(UiAction::Confirm) {
                    ev = ListEvent::Activated;
                }
            }
            if hit {
                let row = ((self.mouse.1 - r.y - 3.0) / ROW).floor();
                if row >= 0.0 {
                    let i = st.scroll + row as usize;
                    if i < items.len() {
                        ev = if i == st.selected { ListEvent::Activated } else { ListEvent::Moved };
                        st.selected = i;
                    }
                }
            }
            if st.selected < st.scroll {
                st.scroll = st.selected;
            }
            if st.selected >= st.scroll + rows {
                st.scroll = st.selected + 1 - rows;
            }
            st.scroll = st.scroll.min(items.len().saturating_sub(rows));
        }
        for row in 0..rows {
            let i = st.scroll + row;
            let Some(it) = items.get(i) else { break };
            let cell = Rect::new(r.x + 2.0, r.y + 3.0 + row as f32 * ROW, r.w - 12.0, ROW);
            let on = i == st.selected;
            if on {
                self.ui.rounded_rect(cell, 5.0, [accent[0], accent[1], accent[2], 0.28], 0.0, [0.0; 4]);
            }
            self.text_at(cell, it, if on { accent } else if focused { text } else { dim });
        }
        if items.len() > rows {
            let track = Rect::new(r.x + r.w - 6.0, r.y + 3.0, 4.0, rows as f32 * ROW);
            self.ui.fill_rect(track, [1.0, 1.0, 1.0, 0.12]);
            let n = items.len() as f32;
            let th = (track.h * rows as f32 / n).max(12.0);
            let ty = track.y + (track.h - th) * st.scroll as f32 / (n - rows as f32).max(1.0);
            self.ui.fill_rect(Rect::new(track.x, ty, track.w, th), accent);
        }
        ev
    }

    /// Campo de texto con etiqueta. Intro o clic empiezan la edición; mientras dura, el campo recoge los caracteres, Borrar,
    /// Suprimir, Inicio/Fin ([`Panel::text_events`]) y las flechas Izquierda/Derecha; Intro termina (el texto queda),
    /// Esc lo cancela (restaura el original) y salir del foco (Arriba/Abajo o clic fuera) también termina.
    /// Devuelve `true` si `value` cambió en este fotograma.
    pub fn text_field(&mut self, label: &str, value: &mut String) -> bool {
        self.dim_label(label);
        let r = self.next_rect(ROW + 2.0);
        let (id, focused, hit) = self.slot(r);
        let (text, dim, accent) = self.colors();
        let before = value.clone();
        let mut editing = matches!(&self.st.edit, Some(e) if e.id == id);
        if editing && !focused {
            self.st.edit = None;
            editing = false;
        }
        if editing && self.take(UiAction::Confirm) {
            self.st.edit = None;
            editing = false;
        } else if !editing && (hit || (focused && self.take(UiAction::Confirm))) && self.st.edit.is_none() {
            self.st.edit = Some(EditState { id, cursor: value.chars().count(), backup: value.clone() });
            editing = true;
        }
        if editing {
            let events = std::mem::take(&mut self.events);
            let (mut left, mut right) = (0, 0);
            while self.take(UiAction::Left) {
                left += 1;
            }
            while self.take(UiAction::Right) {
                right += 1;
            }
            let e = self.st.edit.as_mut().expect("editando");
            let mut chars: Vec<char> = value.chars().collect();
            e.cursor = (e.cursor + right).saturating_sub(left).min(chars.len());
            for ev in events {
                match ev {
                    TextEvent::Char(c) if !c.is_control() => {
                        chars.insert(e.cursor, c);
                        e.cursor += 1;
                    }
                    TextEvent::Char(_) => {}
                    TextEvent::Backspace if e.cursor > 0 => {
                        e.cursor -= 1;
                        chars.remove(e.cursor);
                    }
                    TextEvent::Delete if e.cursor < chars.len() => {
                        chars.remove(e.cursor);
                    }
                    TextEvent::Home => e.cursor = 0,
                    TextEvent::End => e.cursor = chars.len(),
                    TextEvent::Escape => {
                        chars = e.backup.chars().collect();
                        e.cursor = chars.len();
                        self.st.edit = None;
                        editing = false;
                        break;
                    }
                    _ => {}
                }
            }
            *value = chars.into_iter().collect();
        }
        // dibujo: caja, y el trozo de texto que cabe alrededor del cursor
        self.ui.rounded_rect(r.inset(2.0), 6.0, [0.0, 0.0, 0.0, 0.35], 2.0, if editing { accent } else { [1.0, 1.0, 1.0, 0.22] });
        let st = TextStyle { color: if editing { text } else { dim }, ..self.style() };
        let shown: Vec<char> = self.plain(value).chars().collect();
        let cursor = if editing { self.st.edit.as_ref().map_or(0, |e| e.cursor).min(shown.len()) } else { shown.len() };
        let max_w = r.w - 24.0;
        let w_of = |ui: &mut Ui, a: usize, b: usize| ui.measure_text(&shown[a..b].iter().collect::<String>(), &st, None).0;
        let mut start = 0;
        while start < cursor && w_of(self.ui, start, cursor) > max_w - 4.0 {
            start += 1;
        }
        let mut end = shown.len();
        while end > cursor && w_of(self.ui, start, end) > max_w {
            end -= 1;
        }
        let part: String = shown[start..end].iter().collect();
        let (_, th) = self.ui.measure_text(if part.is_empty() { "A" } else { &part }, &st, None);
        let ty = r.y + (r.h - th) / 2.0;
        self.ui.text(r.x + 12.0, ty, &part, &st, None);
        if editing {
            let cx = r.x + 12.0 + w_of(self.ui, start, cursor);
            self.ui.fill_rect(Rect::new(cx, ty, 2.0, th), accent);
        }
        *value != before
    }

    /// Cierra el panel: las flechas Arriba/Abajo que ningún widget consumió mueven el foco.
    pub fn end(mut self) {
        let n = self.id;
        if n > 0 {
            for a in std::mem::take(&mut self.actions) {
                match a {
                    UiAction::Down => self.st.focus = (self.st.focus + 1) % n,
                    UiAction::Up => self.st.focus = (self.st.focus + n - 1) % n,
                    _ => {}
                }
            }
            self.st.focus = self.st.focus.min(n - 1);
        } else {
            self.st.focus = 0;
        }
        self.st.count = n;
        // desplazamiento: mantener visible el widget con el foco cuando cambia, y barra
        let h = self.rect.h;
        let content = self.y + self.st.scroll;
        self.st.content_h = content;
        let max = (content + PAD - h).max(0.0);
        if self.st.focus != self.st.prev_focus {
            if let Some(&(y, sh)) = self.slots.get(self.st.focus) {
                if y < PAD {
                    self.st.scroll -= PAD - y;
                } else if y + sh > h - PAD {
                    self.st.scroll += y + sh - (h - PAD);
                }
            }
        }
        self.st.prev_focus = self.st.focus;
        self.st.scroll = self.st.scroll.clamp(0.0, max);
        if max > 0.0 {
            let (_, _, accent) = self.colors();
            let track = Rect::new(self.rect.w - 6.0, 4.0, 3.0, h - 8.0);
            self.ui.fill_rect(track, [1.0, 1.0, 1.0, 0.10]);
            let total = content + PAD;
            let th = (track.h * h / total).max(14.0);
            self.ui.fill_rect(Rect::new(track.x, track.y + (track.h - th) * self.st.scroll / max, track.w, th), accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui::{FontSet, Theme};

    fn mk() -> (Ui, PanelState) {
        let mut u = Ui::new(FontSet::new(), Theme::builtin());
        u.begin_frame(1280, 720);
        (u, PanelState::default())
    }
    fn items(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("item {i}")).collect()
    }

    #[test]
    fn el_foco_baja_sube_y_da_la_vuelta() {
        let (mut u, mut st) = mk();
        let (mut a, mut b) = (false, false);
        for (acts, want) in [(vec![], 0), (vec![UiAction::Down], 1), (vec![UiAction::Down], 0), (vec![UiAction::Up], 1)] {
            u.begin_frame(1280, 720);
            let mut p = Panel::begin(&mut u, &mut st, &acts, PanelMouse::default());
            p.checkbox("a", &mut a);
            p.checkbox("b", &mut b);
            p.end();
            assert_eq!(st.focus, want);
            assert_eq!(st.count, 2);
        }
    }
    #[test]
    fn la_casilla_se_invierte_con_confirmar_solo_con_el_foco() {
        let (mut u, mut st) = mk();
        let (mut a, mut b) = (false, false);
        let mut p = Panel::begin(&mut u, &mut st, &[UiAction::Confirm], PanelMouse::default());
        assert!(p.checkbox("a", &mut a));
        assert!(!p.checkbox("b", &mut b), "Confirmar ya se consumió");
        p.end();
        assert!(a && !b);
    }
    #[test]
    fn deslizador_con_teclado_y_con_raton() {
        let (mut u, mut st) = mk();
        let mut v = 0.5f32;
        let mut p = Panel::begin(&mut u, &mut st, &[UiAction::Right], PanelMouse::default());
        assert!(p.slider("x", &mut v, 0.0, 1.0));
        p.end();
        assert!((v - 0.55).abs() < 1e-5);
        // límites
        v = 1.0;
        u.begin_frame(1280, 720);
        let mut p = Panel::begin(&mut u, &mut st, &[UiAction::Right], PanelMouse::default());
        assert!(!p.slider("x", &mut v, 0.0, 1.0));
        p.end();
        assert_eq!(v, 1.0);
        // clic al 75% de la pista
        u.begin_frame(1280, 720);
        let s = u.scale();
        let mut p = Panel::begin(&mut u, &mut st, &[], PanelMouse { pos: ((PAD + 10.0 + (PANEL_WIDTH - 40.0) * 0.75) * s, (PAD + 30.0) * s), clicked: true, held: true });
        assert!(p.slider("x", &mut v, 0.0, 1.0));
        p.end();
        assert!((v - 0.75).abs() < 0.01, "{v}");
    }
    #[test]
    fn clic_en_un_widget_le_da_el_foco_y_lo_activa() {
        let (mut u, mut st) = mk();
        let (mut a, mut b) = (false, false);
        let s = u.scale();
        // segunda casilla: y = PAD + (ROW+4) .. +ROW
        let m = PanelMouse { pos: (40.0 * s, (PAD + ROW + 4.0 + 10.0) * s), clicked: true, held: true };
        let mut p = Panel::begin(&mut u, &mut st, &[], m);
        p.checkbox("a", &mut a);
        p.checkbox("b", &mut b);
        p.end();
        assert!(!a && b);
        assert_eq!(st.focus, 1);
    }
    #[test]
    fn lista_navega_dentro_y_pasa_el_foco_en_los_bordes() {
        let (mut u, mut st) = mk();
        let it = items(3);
        let mut ls = ListState::default();
        let mut c = false;
        // Abajo x2 dentro de la lista (foco 0): selecciona 1 y 2
        for want in [1, 2] {
            u.begin_frame(1280, 720);
            let mut p = Panel::begin(&mut u, &mut st, &[UiAction::Down], PanelMouse::default());
            assert_eq!(p.list(&it, &mut ls, 5), ListEvent::Moved);
            p.checkbox("c", &mut c);
            p.end();
            assert_eq!((ls.selected, st.focus), (want, 0));
        }
        // en el último: Abajo pasa el foco a la casilla
        u.begin_frame(1280, 720);
        let mut p = Panel::begin(&mut u, &mut st, &[UiAction::Down], PanelMouse::default());
        assert_eq!(p.list(&it, &mut ls, 5), ListEvent::None);
        p.checkbox("c", &mut c);
        p.end();
        assert_eq!((ls.selected, st.focus), (2, 1));
    }
    #[test]
    fn lista_activa_y_desplaza() {
        let (mut u, mut st) = mk();
        let it = items(10);
        let mut ls = ListState { selected: 8, scroll: 0 };
        let mut p = Panel::begin(&mut u, &mut st, &[UiAction::Confirm], PanelMouse::default());
        assert_eq!(p.list(&it, &mut ls, 4), ListEvent::Activated);
        p.end();
        assert_eq!(ls.scroll, 5, "la selección 8 queda en la última fila visible");
        // clic en la primera fila visible
        u.begin_frame(1280, 720);
        let s = u.scale();
        let mut p = Panel::begin(&mut u, &mut st, &[], PanelMouse { pos: (50.0 * s, (PAD + 3.0 + 5.0) * s), clicked: true, held: true });
        assert_eq!(p.list(&it, &mut ls, 4), ListEvent::Moved);
        p.end();
        assert_eq!(ls.selected, 5);
    }
    #[test]
    fn pestanas_cambian_con_izquierda_derecha_y_clic() {
        let (mut u, mut st) = mk();
        let mut sel = 0usize;
        let names = ["A", "B", "C"];
        let mut p = Panel::begin(&mut u, &mut st, &[UiAction::Left], PanelMouse::default());
        assert!(p.tabs(&names, &mut sel));
        p.end();
        assert_eq!(sel, 2, "da la vuelta");
        u.begin_frame(1280, 720);
        let s = u.scale();
        let w = (PANEL_WIDTH - 2.0 * PAD) / 3.0;
        let mut p = Panel::begin(&mut u, &mut st, &[], PanelMouse { pos: ((PAD + w * 0.5) * s, (PAD + 5.0) * s), clicked: true, held: false });
        assert!(p.tabs(&names, &mut sel));
        p.end();
        assert_eq!(sel, 0);
    }
    #[test]
    fn boton_y_panel_vacio() {
        let (mut u, mut st) = mk();
        let mut p = Panel::begin(&mut u, &mut st, &[UiAction::Confirm], PanelMouse::default());
        assert!(p.button("ok"));
        p.end();
        let mut p = Panel::begin(&mut u, &mut st, &[UiAction::Down], PanelMouse::default());
        p.label("solo texto");
        p.end();
        assert_eq!(st.count, 0);
        assert!(u.quad_count() > 0);
    }

    // ---- título largo, acentos, desplazamiento y campo de texto

    #[test]
    fn titulo_largo_se_recorta_a_una_linea_conservando_la_extension() {
        let (mut u, mut st) = mk();
        let p = Panel::begin(&mut u, &mut st, &[], PanelMouse::default());
        let mut p = p;
        let ts = TextStyle { size: TEXT + 4.0, ..p.ui.text_style() };
        let max_w = PANEL_WIDTH - 2.0 * PAD - 16.0;
        let largo = "model - un_nombre_de_fichero_larguisimo_que_no_cabe_en_el_panel_lateral_v12_final.glb";
        let e = p.elide(largo, &ts, max_w);
        assert!(e.ends_with(".glb") && e.contains("..."), "{e}");
        assert!(p.ui.measure_text(&e, &ts, None).0 <= max_w, "{e}");
        assert!(p.ui.measure_text(largo, &ts, None).0 > max_w, "el original no cabía");
        assert_eq!(p.elide("corto.glb", &ts, max_w), "corto.glb");
        // el título ocupa una sola fila: el siguiente widget queda donde si el título fuera corto
        let y0 = p.y;
        p.title(largo);
        let y1 = p.y;
        p.title("x");
        assert!((p.y - y1 - (y1 - y0)).abs() < 1e-4);
    }
    #[test]
    fn sin_fuente_vectorial_los_acentos_se_quitan() {
        assert_eq!(strip_accents("¿Cámara órbita? Ñandú ¡sí!"), "?Camara orbita? Nandu !si!");
        let (mut u, mut st) = mk();
        assert!(!u.fonts.has_vector());
        let p = Panel::begin(&mut u, &mut st, &[], PanelMouse::default());
        assert_eq!(p.plain("niebla y colisión"), "niebla y colision");
    }
    fn many(p: &mut Panel, n: usize) {
        for i in 0..n {
            p.button(&format!("boton {i}"));
        }
    }
    #[test]
    fn el_panel_se_desplaza_con_la_rueda_y_se_acota() {
        let (mut u, mut st) = mk();
        // 60 botones (36 u cada uno) en 1080 u de alto (referencia del tema): no caben
        let mut p = Panel::begin(&mut u, &mut st, &[], PanelMouse::default());
        many(&mut p, 60);
        p.end();
        assert!(st.content_h > 1080.0 && st.scroll == 0.0, "{}", st.content_h);
        let max = st.content_h + PAD - 1080.0;
        u.begin_frame(1280, 720);
        let mut p = Panel::begin(&mut u, &mut st, &[], PanelMouse::default());
        p.wheel(-3.0);
        many(&mut p, 60);
        p.end();
        assert!((st.scroll - 120.0).abs() < 1e-3, "{}", st.scroll);
        // el primer botón se subió 120 u
        u.begin_frame(1280, 720);
        let mut p = Panel::begin(&mut u, &mut st, &[], PanelMouse::default());
        assert!((p.y - (PAD - 120.0)).abs() < 1e-3);
        p.wheel(-1000.0);
        assert!((p.st.scroll - max).abs() < 1e-3, "acotado al final");
        p.wheel(1000.0);
        assert_eq!(p.st.scroll, 0.0, "acotado al principio");
        // si el contenido cabe no hay desplazamiento
        st.content_h = 100.0;
        let mut p2 = Panel::begin(&mut u, &mut st, &[], PanelMouse::default());
        p2.wheel(-5.0);
        assert_eq!(p2.st.scroll, 0.0);
    }
    #[test]
    fn el_foco_del_teclado_mantiene_visible_el_widget() {
        let (mut u, mut st) = mk();
        for _ in 0..50 {
            u.begin_frame(1280, 720);
            let mut p = Panel::begin(&mut u, &mut st, &[UiAction::Down], PanelMouse::default());
            many(&mut p, 60);
            p.end();
        }
        assert!(st.scroll > 0.0, "bajó con el foco");
        // el widget enfocado queda dentro de la pantalla
        let y = PAD + st.focus as f32 * 36.0 - st.scroll;
        assert!(y >= 0.0 && y + 32.0 <= 1080.0, "foco {} y {y} scroll {}", st.focus, st.scroll);
    }
    fn field(u: &mut Ui, st: &mut PanelState, acts: &[UiAction], ev: Vec<TextEvent>, v: &mut String) -> bool {
        u.begin_frame(1280, 720);
        let mut p = Panel::begin(u, st, acts, PanelMouse::default());
        p.text_events(ev);
        let c = p.text_field("nombre", v);
        p.end();
        c
    }
    fn typed(s: &str) -> Vec<TextEvent> {
        s.chars().map(TextEvent::Char).collect()
    }
    #[test]
    fn campo_de_texto_edita_borra_mueve_y_confirma() {
        let (mut u, mut st) = mk();
        let mut v = String::from("ab");
        // sin editar, el texto tecleado se ignora
        assert!(!field(&mut u, &mut st, &[], typed("zz"), &mut v));
        assert_eq!(v, "ab");
        // Intro empieza a editar (cursor al final)
        assert!(!field(&mut u, &mut st, &[UiAction::Confirm], vec![], &mut v));
        assert!(st.is_editing());
        assert!(field(&mut u, &mut st, &[], typed("cd"), &mut v));
        assert_eq!(v, "abcd");
        // Izquierda x2 y teclear en medio
        assert!(field(&mut u, &mut st, &[UiAction::Left, UiAction::Left], typed("X"), &mut v));
        assert_eq!(v, "abXcd");
        assert_eq!(st.edit.as_ref().unwrap().cursor, 3);
        // Borrar, Suprimir, Inicio, Fin
        assert!(field(&mut u, &mut st, &[], vec![TextEvent::Backspace], &mut v));
        assert_eq!(v, "abcd");
        assert!(field(&mut u, &mut st, &[], vec![TextEvent::Delete], &mut v));
        assert_eq!(v, "abd");
        field(&mut u, &mut st, &[], vec![TextEvent::Home, TextEvent::Char('>')], &mut v);
        assert_eq!(v, ">abd");
        field(&mut u, &mut st, &[], vec![TextEvent::End, TextEvent::Char('!'), TextEvent::Char('\n')], &mut v);
        assert_eq!(v, ">abd!", "los caracteres de control no entran");
        // Borrar al principio no hace nada
        field(&mut u, &mut st, &[], vec![TextEvent::Home, TextEvent::Backspace], &mut v);
        assert_eq!(v, ">abd!");
        // Intro termina y deja el texto; después no se edita
        assert!(!field(&mut u, &mut st, &[UiAction::Confirm], vec![], &mut v));
        assert!(!st.is_editing());
        assert!(!field(&mut u, &mut st, &[], typed("no"), &mut v));
        assert_eq!(v, ">abd!");
    }
    #[test]
    fn campo_de_texto_escape_restaura_y_salir_del_foco_termina() {
        let (mut u, mut st) = mk();
        let mut v = String::from("hola");
        field(&mut u, &mut st, &[UiAction::Confirm], typed(" mundo"), &mut v);
        assert_eq!(v, "hola mundo");
        assert!(field(&mut u, &mut st, &[], vec![TextEvent::Escape], &mut v), "restaurar cuenta como cambio");
        assert_eq!(v, "hola");
        assert!(!st.is_editing());
        // salir del foco con Arriba/Abajo termina la edición y conserva lo escrito
        let mut other = false;
        for acts in [vec![UiAction::Confirm], vec![]] {
            u.begin_frame(1280, 720);
            let mut p = Panel::begin(&mut u, &mut st, &acts, PanelMouse::default());
            p.text_events(typed("!"));
            p.text_field("nombre", &mut v);
            p.checkbox("c", &mut other);
            p.end();
        }
        assert_eq!(v, "hola!!");
        u.begin_frame(1280, 720);
        let mut p = Panel::begin(&mut u, &mut st, &[UiAction::Down], PanelMouse::default());
        p.text_field("nombre", &mut v);
        p.checkbox("c", &mut other);
        p.end();
        u.begin_frame(1280, 720);
        let mut p = Panel::begin(&mut u, &mut st, &[], PanelMouse::default());
        p.text_events(typed("?"));
        p.text_field("nombre", &mut v);
        p.checkbox("c", &mut other);
        p.end();
        assert!(!st.is_editing());
        assert_eq!(v, "hola!!");
    }
    #[test]
    fn campo_de_texto_con_clic_y_texto_largo() {
        let (mut u, mut st) = mk();
        let mut v = "x".repeat(80);
        let s = u.scale();
        u.begin_frame(1280, 720);
        // el campo es el widget 0: su caja empieza tras la etiqueta (PAD + ROW + 4)
        let m = PanelMouse { pos: (60.0 * s, (PAD + ROW + 4.0 + 10.0) * s), clicked: true, held: true };
        let mut p = Panel::begin(&mut u, &mut st, &[], m);
        p.text_field("largo", &mut v);
        p.end();
        assert!(st.is_editing(), "un clic empieza la edición");
        assert_eq!(st.edit.as_ref().unwrap().cursor, 80);
        assert!(u.quad_count() > 0);
    }
}
