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
//! Widgets: [`Panel::title`], [`Panel::label`], [`Panel::section`], [`Panel::separator`], [`Panel::tabs`], [`Panel::checkbox`],
//! [`Panel::slider`], [`Panel::button`], [`Panel::list`]. La lógica de foco no necesita GPU (se prueba con fuente bitmap).

use input::UiAction;
use ui::{Rect, TextStyle, Ui};

/// Estado persistente entre fotogramas.
#[derive(Debug, Clone, Default)]
pub struct PanelState {
    pub focus: usize,
    /// Número de widgets del último fotograma (para acotar el foco).
    pub count: usize,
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
}

impl<'a> Panel<'a> {
    /// Empieza el panel pegado al borde izquierdo de la pantalla y a toda su altura. `mouse.pos` en píxeles.
    pub fn begin(ui: &'a mut Ui, st: &'a mut PanelState, actions: &[UiAction], mouse: PanelMouse) -> Panel<'a> {
        let (_, h) = ui.screen_size();
        let rect = Rect::new(0.0, 0.0, PANEL_WIDTH, h);
        let s = ui.scale();
        ui.panel(rect);
        Panel { ui, st, rect, y: PAD, id: 0, actions: actions.to_vec(), mouse: (mouse.pos.0 / s, mouse.pos.1 / s), clicked: mouse.clicked, held: mouse.held }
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
        let (_, th) = self.ui.measure_text(s, &st, None);
        self.ui.text(r.x + 8.0, r.y + (r.h - th) / 2.0, s, &st, Some(r.w - 16.0));
    }
    /// Reserva un widget enfocable. Devuelve (id, tiene el foco, clic dentro de su rectángulo).
    fn slot(&mut self, r: Rect) -> (usize, bool, bool) {
        let id = self.id;
        self.id += 1;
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
        let (_, th) = self.ui.measure_text(s, &st, None);
        self.ui.text(r.x + 8.0, r.y + (r.h - th) / 2.0, s, &st, Some(r.w - 16.0));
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
            let (tw, th) = self.ui.measure_text(name, &st, None);
            self.ui.text(cell.x + (cell.w - tw) / 2.0, cell.y + (cell.h - th) / 2.0, name, &st, None);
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
        let (tw, th) = self.ui.measure_text(label, &st, None);
        self.ui.text(r.x + (r.w - tw) / 2.0, r.y + (r.h - th) / 2.0, label, &st, None);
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
}
