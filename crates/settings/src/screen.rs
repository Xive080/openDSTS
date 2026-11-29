//! Pantallas de opciones sobre `ui::Screen`: [`OptionsScreen`] (todas las opciones del esquema, agrupadas) y
//! [`ControlsScreen`] (remapeo con captura de la siguiente pulsacion).
//!
//! Integracion: el juego guarda un [`SharedSettings`], empuja `OptionsScreen::new(...)` a la pila de pantallas y,
//! cada fotograma antes de actualizar la pila, llama a [`CaptureFeed::pump`] con su `input::Input` (solo hace falta
//! durante la captura). Los cambios se leen con `Settings::take_changes`. Los textos no llevan acentos para que se
//! vean igual con la fuente bitmap de reserva.

use crate::Settings;
use i18n::Translate;
use input::{Capture, CaptureState, Device, Input, Source, UiAction};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use ui::{GameCtx, Menu, MenuItem, Rect, Screen, Transition, Ui};

/// Opciones compartidas entre el juego y las pantallas.
pub type SharedSettings = Rc<RefCell<Settings>>;

/// Traductor compartido de las pantallas (claves `engine.*`; ver el crate `i18n`).
pub type Tr = Rc<dyn Translate>;

/// Traductor por defecto: el catalogo del motor en su idioma por defecto.
pub fn default_tr() -> Tr {
    Rc::new(i18n::Catalog::new())
}

fn tx(tr: &Tr, key: &str, args: &[(&str, &str)]) -> String {
    tr.text(key, args)
}

/// Texto de `key` si existe; si no, `fallback` (etiquetas propias del juego).
fn tx_or(tr: &Tr, key: &str, fallback: &str) -> String {
    if tr.has(key) { tr.text(key, &[]) } else { fallback.to_string() }
}

/// Etiqueta de una opcion del esquema.
pub fn opt_label(tr: &Tr, d: &crate::OptionDef) -> String {
    let k = format!("engine.opt.{}", d.key);
    if tr.has(&k) {
        return tr.text(&k, &[]);
    }
    if let Some(bus) = d.key.strip_prefix("audio.") {
        let bk = format!("engine.bus.{bus}");
        let name = if tr.has(&bk) { tr.text(&bk, &[]) } else { bus.to_string() };
        if tr.has("engine.opt.audio.bus") {
            return tr.text("engine.opt.audio.bus", &[("bus", &name)]);
        }
    }
    d.label.clone()
}

/// Lectura de un valor para la interfaz, traducida.
pub fn opt_value(tr: &Tr, d: &crate::OptionDef, v: &crate::Value) -> String {
    match v {
        crate::Value::Bool(b) => tr.text(if *b { "engine.yes" } else { "engine.no" }, &[]),
        crate::Value::Text(s) if matches!(d.kind, crate::Kind::Choice(_)) => {
            let k = format!("engine.choice.{}.{}", d.key, s);
            let lk = format!("engine.lang.{s}");
            if tr.has(&k) { tr.text(&k, &[]) } else if d.key == "game.language" && tr.has(&lk) { tr.text(&lk, &[]) } else { s.clone() }
        }
        _ => d.display(v),
    }
}

/// Puente de lo pulsado ahora entre el bucle del juego y la captura (las pantallas solo reciben `UiAction`).
#[derive(Clone, Default)]
pub struct CaptureFeed(Rc<RefCell<Vec<Source>>>);
impl CaptureFeed {
    pub fn new() -> CaptureFeed {
        Self::default()
    }
    /// Copia lo mantenido ahora en `input`.
    pub fn pump(&self, input: &Input) {
        *self.0.borrow_mut() = input.held_sources();
    }
    /// Fija lo mantenido (pruebas y otros backends).
    pub fn set(&self, held: &[Source]) {
        *self.0.borrow_mut() = held.to_vec();
    }
    pub fn get(&self) -> Vec<Source> {
        self.0.borrow().clone()
    }
}

/// Guarda si el texto cambio desde `initial`. `Ok` deja salir; `Err` lleva el mensaje.
fn save_if_changed(s: &SharedSettings, path: &Option<PathBuf>, initial: &str) -> Result<(), String> {
    let st = s.borrow();
    match path {
        Some(p) if st.to_text() != initial => st.save(p).map_err(|e| e.to_string()),
        _ => Ok(()),
    }
}

struct Row {
    label: String,
    value: String,
    frac: Option<f32>,
    header: bool,
    /// Se ensenan flechas < > al seleccionarla.
    adjust: bool,
}

fn title_bar(ui: &mut Ui, title: &str) -> f32 {
    let mut st = ui.text_style();
    st.size *= 1.6;
    st.color = ui.theme.color("accent", [1.0, 0.82, 0.4, 1.0]);
    let (w, h) = ui.measure_text(title, &st, None);
    let sw = ui.screen_size().0;
    ui.text((sw - w) / 2.0, 60.0, title, &st, None);
    60.0 + h + 24.0
}

fn footer(ui: &mut Ui, hint: &str, msg: &str, y: f32) {
    let mut st = ui.text_style();
    st.color = ui.theme.color("text_dim", [0.6, 0.6, 0.65, 1.0]);
    let sw = ui.screen_size().0;
    let (w, _) = ui.measure_text(hint, &st, None);
    ui.text((sw - w) / 2.0, y, hint, &st, None);
    if !msg.is_empty() {
        st.color = ui.theme.color("accent", [1.0, 0.82, 0.4, 1.0]);
        let (w, _) = ui.measure_text(msg, &st, None);
        ui.text((sw - w) / 2.0, y + Menu::row_height(ui), msg, &st, None);
    }
}

/// Dibuja filas a dos columnas (etiqueta / valor con barra opcional) dentro de un panel.
fn draw_rows(ui: &mut Ui, r: Rect, rows: &[Row], menu: &Menu) {
    let pad = ui.theme.metric("padding", 12.0);
    let rh = Menu::row_height(ui);
    let accent = ui.theme.color("accent", [1.0, 0.82, 0.4, 1.0]);
    let dim = ui.theme.color("text_dim", [0.6, 0.6, 0.65, 1.0]);
    let text = ui.theme.color("text", [1.0; 4]);
    ui.panel(r);
    let inner = r.inset(pad);
    let mut st = ui.text_style();
    let shown = menu.rows.min(rows.len());
    let bar = if rows.len() > menu.rows { 10.0 } else { 0.0 };
    for k in 0..shown {
        let i = menu.scroll() + k;
        let Some(row) = rows.get(i) else { break };
        let y = inner.y + k as f32 * rh;
        let sel = i == menu.cursor() && !row.header;
        if sel {
            ui.rounded_rect(Rect::new(inner.x, y, inner.w - bar, rh), 6.0, [accent[0], accent[1], accent[2], 0.22], 0.0, [0.0; 4]);
            for j in 0..4 {
                let h = 16.0 - j as f32 * 4.0;
                ui.fill_rect(Rect::new(inner.x + 8.0 + j as f32 * 4.0, y + rh / 2.0 - h / 2.0, 4.0, h), accent);
            }
        }
        if row.header {
            st.color = dim;
            let (_, th) = ui.measure_text(&row.label, &st, None);
            ui.text(inner.x + 12.0, y + (rh - th) / 2.0, &row.label.to_uppercase(), &st, None);
            ui.fill_rect(Rect::new(inner.x + 12.0, y + rh - 3.0, inner.w - bar - 24.0, 1.0), [1.0, 1.0, 1.0, 0.12]);
            continue;
        }
        st.color = if sel { accent } else { text };
        let (_, th) = ui.measure_text(&row.label, &st, None);
        ui.text(inner.x + 34.0, y + (rh - th) / 2.0, &row.label, &st, None);
        let value = if sel && row.adjust { format!("< {} >", row.value) } else { row.value.clone() };
        let (vw, vh) = ui.measure_text(&value, &st, None);
        let vx = inner.x + inner.w - bar - 16.0 - vw;
        ui.text(vx, y + (rh - vh) / 2.0, &value, &st, None);
        if let Some(f) = row.frac {
            let (bw, bh) = (240.0, 10.0);
            let bx = vx - 24.0 - bw;
            let by = y + (rh - bh) / 2.0;
            ui.fill_rect(Rect::new(bx, by, bw, bh), [1.0, 1.0, 1.0, 0.14]);
            ui.fill_rect(Rect::new(bx, by, bw * f, bh), if sel { accent } else { text });
        }
    }
    if bar > 0.0 {
        let track = Rect::new(inner.x + inner.w - 6.0, inner.y, 4.0, shown as f32 * rh);
        ui.fill_rect(track, [1.0, 1.0, 1.0, 0.12]);
        let n = rows.len() as f32;
        let th = (track.h * menu.rows as f32 / n).max(12.0);
        let ty = track.y + (track.h - th) * (menu.scroll() as f32 / (n - menu.rows as f32).max(1.0));
        ui.fill_rect(Rect::new(track.x, ty, track.w, th), accent);
    }
}

fn list_rect(ui: &Ui, top: f32, menu: &Menu) -> Rect {
    let sw = ui.screen_size().0;
    let (w, h) = menu.size(ui, 1100.0f32.min(sw - 80.0));
    Rect::new((sw - w) / 2.0, top, w, h)
}

// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Entry {
    Header(String),
    Opt(String),
    Controls,
    Reset,
}

/// Pantalla de opciones: una fila por opcion del esquema (agrupadas), mas `Controles` y `Restaurar`.
/// Izquierda/derecha cambian el valor; confirmar alterna booleanos y rota listas; cancelar guarda (si hay ruta) y vuelve.
pub struct OptionsScreen {
    settings: SharedSettings,
    path: Option<PathBuf>,
    feed: CaptureFeed,
    tr: Tr,
    entries: Vec<Entry>,
    menu: Menu,
    initial: String,
    save_failed: bool,
    pub message: String,
}

impl OptionsScreen {
    /// `path`: donde guardar al salir (si cambio algo). `feed`: se pasa a la pantalla de controles.
    pub fn new(settings: SharedSettings, path: Option<PathBuf>, feed: CaptureFeed) -> OptionsScreen {
        Self::with_tr(settings, path, feed, default_tr())
    }
    /// Como `new`, con el traductor del juego (sus claves `engine.*` mandan sobre las del motor).
    pub fn with_tr(settings: SharedSettings, path: Option<PathBuf>, feed: CaptureFeed, tr: Tr) -> OptionsScreen {
        let mut entries = Vec::new();
        {
            let st = settings.borrow();
            let mut groups: Vec<&str> = Vec::new();
            for d in st.schema().defs() {
                if !groups.contains(&d.group.as_str()) {
                    groups.push(&d.group);
                }
            }
            for g in groups {
                entries.push(Entry::Header(g.to_string()));
                entries.extend(st.schema().defs().iter().filter(|d| d.group == g).map(|d| Entry::Opt(d.key.clone())));
            }
        }
        entries.push(Entry::Header("\u{0}general".into()));
        entries.push(Entry::Controls);
        entries.push(Entry::Reset);
        let items = entries.iter().map(|e| MenuItem { label: String::new(), enabled: !matches!(e, Entry::Header(_)) }).collect();
        let mut menu = Menu::new(Vec::<String>::new(), 12);
        menu.set_items(items);
        let initial = settings.borrow().to_text();
        OptionsScreen { settings, path, feed, tr, entries, menu, initial, save_failed: false, message: String::new() }
    }

    pub fn menu(&self) -> &Menu {
        &self.menu
    }

    /// Todos los textos visibles de la pantalla (titulo, pie, filas con su valor), para pruebas y accesibilidad.
    pub fn texts(&self) -> Vec<String> {
        let mut v = vec![tx(&self.tr, "engine.options.title", &[]), tx(&self.tr, "engine.options.hint", &[])];
        for r in self.rows() {
            v.push(r.label);
            if !r.value.is_empty() {
                v.push(r.value);
            }
        }
        v
    }

    fn group_label(&self, g: &str) -> String {
        if g == "\u{0}general" {
            return tx(&self.tr, "engine.options.group.general", &[]);
        }
        tx_or(&self.tr, &format!("engine.group.{}", g.to_lowercase()), g)
    }

    fn rows(&self) -> Vec<Row> {
        let st = self.settings.borrow();
        self.entries
            .iter()
            .map(|e| match e {
                Entry::Header(h) => Row { label: self.group_label(h), value: String::new(), frac: None, header: true, adjust: false },
                Entry::Opt(k) => {
                    let d = st.schema().get(k).expect("clave del esquema");
                    let v = st.get(k).cloned().unwrap_or_else(|| d.default.clone());
                    Row { label: opt_label(&self.tr, d), value: opt_value(&self.tr, d, &v), frac: d.fraction(&v), header: false, adjust: true }
                }
                Entry::Controls => Row { label: tx(&self.tr, "engine.options.controls", &[]), value: String::new(), frac: None, header: false, adjust: false },
                Entry::Reset => Row { label: tx(&self.tr, "engine.options.reset", &[]), value: String::new(), frac: None, header: false, adjust: false },
            })
            .collect()
    }
}

impl Screen for OptionsScreen {
    fn name(&self) -> &str {
        "options"
    }
    fn update(&mut self, _ctx: &mut GameCtx, actions: &[UiAction], _dt: f32) -> Transition {
        for &a in actions {
            let cur = self.entries.get(self.menu.cursor()).cloned();
            match a {
                UiAction::Up | UiAction::Down => {
                    self.menu.handle(a);
                    self.message.clear();
                }
                UiAction::Left | UiAction::Right => {
                    if let Some(Entry::Opt(k)) = cur {
                        self.settings.borrow_mut().adjust(&k, if a == UiAction::Left { -1 } else { 1 });
                    }
                }
                UiAction::Confirm => match cur {
                    Some(Entry::Opt(k)) => {
                        let mut st = self.settings.borrow_mut();
                        // confirmar alterna booleanos y rota listas; los numericos solo con izquierda/derecha
                        if matches!(st.schema().get(&k).map(|d| &d.kind), Some(crate::Kind::Bool | crate::Kind::Choice(_))) {
                            st.adjust(&k, 1);
                        }
                    }
                    Some(Entry::Controls) => return Transition::Push(Box::new(ControlsScreen::with_tr(self.settings.clone(), self.path.clone(), self.feed.clone(), self.tr.clone()))),
                    Some(Entry::Reset) => {
                        self.settings.borrow_mut().reset_all();
                        self.message = tx(&self.tr, "engine.options.reset_done", &[]);
                    }
                    _ => {}
                },
                UiAction::Cancel => match save_if_changed(&self.settings, &self.path, &self.initial) {
                    Ok(()) => return Transition::Pop,
                    Err(e) if self.save_failed => {
                        let _ = e;
                        return Transition::Pop;
                    }
                    Err(e) => {
                        self.save_failed = true;
                        self.message = tx(&self.tr, "engine.options.save_failed", &[("err", &e)]);
                    }
                },
            }
        }
        Transition::None
    }
    fn draw(&mut self, ui: &mut Ui, _ctx: &GameCtx) {
        let r = ui.screen_rect();
        ui.fill_rect(r, [0.0, 0.0, 0.0, 0.7]);
        let top = title_bar(ui, &tx(&self.tr, "engine.options.title", &[]));
        let rows = self.rows();
        let rect = list_rect(ui, top, &self.menu);
        draw_rows(ui, rect, &rows, &self.menu);
        footer(ui, &tx(&self.tr, "engine.options.hint", &[]), &self.message, rect.y + rect.h + 20.0);
    }
    fn is_overlay(&self) -> bool {
        true
    }
}

// ---------------------------------------------------------------------------------------------------------------

enum Mode {
    Browse,
    Capture { cap: Capture, add: bool },
    Conflict { action: String, source: Source, conflicts: Vec<String>, add: bool },
}

/// Pantalla de remapeo. Fila de perfil (teclado/mando), una fila por accion y `Restaurar este perfil`.
/// Sobre una accion: confirmar = cambiar (sustituye), derecha = anadir, izquierda = restaurar esa accion.
/// Si la fuente ya la usa otra accion del mismo contexto se pide confirmacion para reasignarla.
pub struct ControlsScreen {
    settings: SharedSettings,
    path: Option<PathBuf>,
    feed: CaptureFeed,
    tr: Tr,
    device: Device,
    menu: Menu,
    mode: Mode,
    initial: String,
    save_failed: bool,
    pub message: String,
}

impl ControlsScreen {
    pub fn new(settings: SharedSettings, path: Option<PathBuf>, feed: CaptureFeed) -> ControlsScreen {
        Self::with_tr(settings, path, feed, default_tr())
    }
    pub fn with_tr(settings: SharedSettings, path: Option<PathBuf>, feed: CaptureFeed, tr: Tr) -> ControlsScreen {
        let n = settings.borrow().keymap().defs().len() + 2;
        let mut menu = Menu::new((0..n).map(|_| String::new()), 12);
        menu.wrap = true;
        let initial = settings.borrow().to_text();
        ControlsScreen { settings, path, feed, tr, device: Device::Keyboard, menu, mode: Mode::Browse, initial, save_failed: false, message: String::new() }
    }

    pub fn device(&self) -> Device {
        self.device
    }
    pub fn is_capturing(&self) -> bool {
        matches!(self.mode, Mode::Capture { .. })
    }
    pub fn is_confirming(&self) -> bool {
        matches!(self.mode, Mode::Conflict { .. })
    }
    pub fn menu(&self) -> &Menu {
        &self.menu
    }

    /// Todos los textos visibles de la pantalla en su estado actual.
    pub fn texts(&self) -> Vec<String> {
        let mut v = vec![tx(&self.tr, "engine.controls.title", &[]), tx(&self.tr, "engine.controls.hint_browse", &[])];
        for r in self.rows() {
            v.push(r.label);
            if !r.value.is_empty() {
                v.push(r.value);
            }
        }
        v
    }

    fn action_at(&self, i: usize) -> Option<String> {
        let st = self.settings.borrow();
        i.checked_sub(1).and_then(|k| st.keymap().defs().get(k)).map(|d| d.id.clone())
    }
    fn toggle_device(&mut self) {
        self.device = if self.device == Device::Keyboard { Device::Gamepad } else { Device::Keyboard };
        self.message.clear();
    }
    fn label_of(&self, id: &str) -> String {
        let fallback = self.settings.borrow().keymap().defs().iter().find(|d| d.id == id).map(|d| d.label.clone()).unwrap_or_else(|| id.to_string());
        tx_or(&self.tr, &format!("engine.action.{id}"), &fallback)
    }
    fn begin(&mut self, id: String, add: bool) {
        self.message.clear();
        self.mode = Mode::Capture { cap: Capture::begin(&id, self.device, &self.feed.get()), add };
    }
    fn apply(&mut self, id: &str, src: Source, add: bool) {
        let mut st = self.settings.borrow_mut();
        let dev = self.device;
        let r = if add { st.keymap_mut().bind_replace(dev, id, src) } else { st.keymap_mut().rebind(dev, id, src) };
        drop(st);
        self.message = match r {
            Ok(quitadas) if quitadas.is_empty() => tx(&self.tr, "engine.controls.assigned", &[("src", &src.label()), ("action", &self.label_of(id))]),
            Ok(quitadas) => tx(&self.tr, "engine.controls.reassigned", &[("src", &src.label()), ("from", &quitadas.iter().map(|q| self.label_of(q)).collect::<Vec<_>>().join(", "))]),
            Err(e) => tx(&self.tr, "engine.controls.assign_failed", &[("err", &e.to_string())]),
        };
    }

    fn rows(&self) -> Vec<Row> {
        let st = self.settings.borrow();
        let tr = &self.tr;
        let mut rows = vec![Row { label: tx(tr, "engine.controls.profile", &[]), value: tx(tr, if self.device == Device::Keyboard { "engine.controls.keyboard" } else { "engine.controls.gamepad" }, &[]), frac: None, header: false, adjust: true }];
        for (k, d) in st.keymap().defs().iter().enumerate() {
            let capturing_here = matches!(self.mode, Mode::Capture { .. }) && self.menu.cursor() == k + 1;
            let value = if capturing_here {
                tx(tr, if self.device == Device::Keyboard { "engine.controls.press_key" } else { "engine.controls.press_button" }, &[])
            } else {
                let s = st.keymap().sources(self.device, &d.id);
                if s.is_empty() {
                    tx(tr, "engine.controls.unassigned", &[])
                } else {
                    s.iter().map(|x| x.label()).collect::<Vec<_>>().join(" / ")
                }
            };
            rows.push(Row { label: self.label_of(&d.id), value, frac: None, header: false, adjust: !capturing_here });
        }
        rows.push(Row { label: tx(tr, "engine.controls.reset_profile", &[]), value: String::new(), frac: None, header: false, adjust: false });
        rows
    }
}

impl Screen for ControlsScreen {
    fn name(&self) -> &str {
        "controls"
    }
    fn update(&mut self, _ctx: &mut GameCtx, actions: &[UiAction], _dt: f32) -> Transition {
        match std::mem::replace(&mut self.mode, Mode::Browse) {
            Mode::Capture { mut cap, add } => {
                let held = self.feed.get();
                let state = cap.update(&held, self.settings.borrow().keymap());
                match state {
                    CaptureState::Waiting => self.mode = Mode::Capture { cap, add },
                    CaptureState::Cancelled => self.message = tx(&self.tr, "engine.controls.cancelled", &[]),
                    CaptureState::Captured { source, conflicts } => {
                        if conflicts.is_empty() {
                            self.apply(&cap.action, source, add);
                        } else {
                            self.mode = Mode::Conflict { action: cap.action.clone(), source, conflicts, add };
                        }
                    }
                }
                return Transition::None;
            }
            Mode::Conflict { action, source, conflicts, add } => {
                for &a in actions {
                    match a {
                        UiAction::Confirm => {
                            self.apply(&action, source, add);
                            return Transition::None;
                        }
                        UiAction::Cancel => {
                            self.message = tx(&self.tr, "engine.controls.kept", &[]);
                            return Transition::None;
                        }
                        _ => {}
                    }
                }
                self.mode = Mode::Conflict { action, source, conflicts, add };
                return Transition::None;
            }
            Mode::Browse => {}
        }
        let last = self.menu.len() - 1;
        for &a in actions {
            let i = self.menu.cursor();
            match a {
                UiAction::Up | UiAction::Down => {
                    self.menu.handle(a);
                    self.message.clear();
                }
                UiAction::Left | UiAction::Right => {
                    if i == 0 {
                        self.toggle_device();
                    } else if let Some(id) = self.action_at(i) {
                        if a == UiAction::Left {
                            self.settings.borrow_mut().keymap_mut().reset(self.device, &id);
                            self.message = tx(&self.tr, "engine.controls.action_reset", &[("action", &self.label_of(&id))]);
                        } else {
                            self.begin(id, true);
                            return Transition::None;
                        }
                    }
                }
                UiAction::Confirm => {
                    if i == 0 {
                        self.toggle_device();
                    } else if i == last {
                        self.settings.borrow_mut().keymap_mut().reset_all(self.device);
                        self.message = tx(&self.tr, "engine.controls.profile_reset", &[]);
                    } else if let Some(id) = self.action_at(i) {
                        self.begin(id, false);
                        return Transition::None;
                    }
                }
                UiAction::Cancel => match save_if_changed(&self.settings, &self.path, &self.initial) {
                    Ok(()) => return Transition::Pop,
                    Err(_) if self.save_failed => return Transition::Pop,
                    Err(e) => {
                        self.save_failed = true;
                        self.message = tx(&self.tr, "engine.options.save_failed", &[("err", &e)]);
                    }
                },
            }
        }
        Transition::None
    }
    fn draw(&mut self, ui: &mut Ui, _ctx: &GameCtx) {
        let r = ui.screen_rect();
        ui.fill_rect(r, [0.0, 0.0, 0.0, 0.78]);
        let top = title_bar(ui, &tx(&self.tr, "engine.controls.title", &[]));
        let rows = self.rows();
        let rect = list_rect(ui, top, &self.menu);
        draw_rows(ui, rect, &rows, &self.menu);
        let (hint, msg) = match &self.mode {
            Mode::Browse => (tx(&self.tr, "engine.controls.hint_browse", &[]), self.message.clone()),
            Mode::Capture { .. } => (tx(&self.tr, "engine.controls.hint_capture", &[]), String::new()),
            Mode::Conflict { source, conflicts, .. } => {
                let usada = conflicts.iter().map(|c| self.label_of(c)).collect::<Vec<_>>().join(", ");
                (tx(&self.tr, "engine.controls.hint_conflict", &[]), tx(&self.tr, "engine.controls.conflict", &[("src", &source.label()), ("used", &usada)]))
            }
        };
        footer(ui, &hint, &msg, rect.y + rect.h + 20.0);
    }
    fn is_overlay(&self) -> bool {
        true
    }
}
