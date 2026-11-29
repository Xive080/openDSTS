//! Pila de pantallas (menú principal, pausa, inventario, ranuras de guardado...).
//!
//! El juego añade las suyas implementando [`Screen`]. Solo la pantalla de arriba recibe las acciones; al dibujar
//! se pinta desde la última pantalla que no es superpuesta (`is_overlay() == false`) hacia arriba, de modo que
//! un menú de pausa semitransparente deja ver lo que hay debajo. Las pantallas se comunican con el juego por
//! `Transition::Emit(texto)` (p. ej. `"new_game"`, `"quit"`, `"loaded:2"`), que la pila devuelve en `update`.
//!
//! Incluye pantallas genéricas: [`MenuScreen`] (lista de entradas con acción), [`InventoryScreen`] (lee el
//! `state::Inventory`) y [`SlotsScreen`] (guardar/cargar con `state::Slots`).
use crate::draw::{Anchor, Rect, Ui};
use crate::menu::{Menu, MenuEvent, MenuItem};
use crate::tr::{lang_of, tr_or, Tr};
use input::UiAction;
use state::{Inventory, Meta, Migrator, Registry, SaveData, Slots, Store};
use std::collections::BTreeMap;

/// Dónde guarda el juego y con qué versión de contenido.
pub struct SaveEnv {
    pub slots: Slots,
    pub migrator: Migrator,
    /// Versión de contenido que se escribe en los guardados.
    pub version: u32,
    /// Número de ranuras que enseña la pantalla.
    pub count: u32,
}
impl SaveEnv {
    pub fn new(dir: impl Into<std::path::PathBuf>, version: u32, count: u32) -> SaveEnv {
        SaveEnv { slots: Slots::new(dir), migrator: Migrator::new(version), version, count }
    }
}

/// Lo que las pantallas pueden leer y modificar del juego.
pub struct GameCtx<'a> {
    pub store: &'a mut Store,
    pub inv: &'a mut Inventory,
    pub saves: Option<&'a SaveEnv>,
    /// Secciones extra del guardado (p. ej. el ejecutor de eventos).
    pub registry: Option<&'a Registry>,
    /// Fecha como texto libre y tiempo de juego, para los metadatos al guardar.
    pub date: String,
    pub playtime: f64,
}
impl<'a> GameCtx<'a> {
    pub fn new(store: &'a mut Store, inv: &'a mut Inventory) -> GameCtx<'a> {
        GameCtx { store, inv, saves: None, registry: None, date: String::new(), playtime: 0.0 }
    }
}

/// Qué hace la pila tras actualizar la pantalla de arriba.
pub enum Transition {
    None,
    Push(Box<dyn Screen>),
    Pop,
    Replace(Box<dyn Screen>),
    /// Vacía la pila.
    Clear,
    /// Mensaje para el juego (la pila lo devuelve en `update`).
    Emit(String),
}

/// Una pantalla de interfaz.
pub trait Screen {
    fn name(&self) -> &str;
    fn update(&mut self, ctx: &mut GameCtx, actions: &[UiAction], dt: f32) -> Transition;
    fn draw(&mut self, ui: &mut Ui, ctx: &GameCtx);
    /// `true` si deja ver la pantalla de debajo.
    fn is_overlay(&self) -> bool {
        false
    }
}

/// La pila.
#[derive(Default)]
pub struct ScreenStack {
    screens: Vec<Box<dyn Screen>>,
}
impl ScreenStack {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(&mut self, s: Box<dyn Screen>) {
        self.screens.push(s);
    }
    pub fn pop(&mut self) -> Option<Box<dyn Screen>> {
        self.screens.pop()
    }
    pub fn clear(&mut self) {
        self.screens.clear();
    }
    pub fn len(&self) -> usize {
        self.screens.len()
    }
    pub fn is_empty(&self) -> bool {
        self.screens.is_empty()
    }
    /// Nombre de la pantalla de arriba.
    pub fn top_name(&self) -> Option<&str> {
        self.screens.last().map(|s| s.name())
    }
    /// Nombres de abajo arriba.
    pub fn names(&self) -> Vec<&str> {
        self.screens.iter().map(|s| s.name()).collect()
    }
    /// Actualiza la pantalla de arriba y aplica su transición. Devuelve los mensajes `Emit` del fotograma.
    pub fn update(&mut self, ctx: &mut GameCtx, actions: &[UiAction], dt: f32) -> Vec<String> {
        let mut out = Vec::new();
        let Some(top) = self.screens.last_mut() else { return out };
        match top.update(ctx, actions, dt) {
            Transition::None => {}
            Transition::Push(s) => self.screens.push(s),
            Transition::Pop => {
                self.screens.pop();
            }
            Transition::Replace(s) => {
                self.screens.pop();
                self.screens.push(s);
            }
            Transition::Clear => self.screens.clear(),
            Transition::Emit(m) => out.push(m),
        }
        out
    }
    /// Dibuja desde la última pantalla opaca hacia arriba.
    pub fn draw(&mut self, ui: &mut Ui, ctx: &GameCtx) {
        let first = self.screens.iter().rposition(|s| !s.is_overlay()).unwrap_or(0);
        for s in self.screens.iter_mut().skip(first) {
            s.draw(ui, ctx);
        }
    }
}

fn title_bar(ui: &mut Ui, title: &str) -> f32 {
    let mut st = ui.text_style();
    st.size *= 1.6;
    st.color = ui.theme.color("accent", [1.0, 0.82, 0.4, 1.0]);
    let (w, h) = ui.measure_text(title, &st, None);
    let sw = ui.screen_size().0;
    ui.text((sw - w) / 2.0, 70.0, title, &st, None);
    70.0 + h + 24.0
}

type Action = Box<dyn FnMut(&mut GameCtx) -> Transition>;

/// Pantalla de lista de entradas con acción (menú principal, pausa...).
pub struct MenuScreen {
    name: String,
    title: String,
    menu: Menu,
    actions: Vec<Action>,
    overlay: bool,
    cancel: Option<Option<String>>,
    width: f32,
    tr: Option<Tr>,
    /// (clave, respaldo) del título y de cada entrada; `None` = texto fijo del juego.
    title_key: Option<(String, String)>,
    keys: Vec<Option<(String, String)>>,
}
impl MenuScreen {
    pub fn new(name: &str, title: &str) -> MenuScreen {
        MenuScreen { name: name.into(), title: title.into(), menu: Menu::new(Vec::<String>::new(), 8), actions: Vec::new(), overlay: false, cancel: None, width: 520.0, tr: None, title_key: None, keys: Vec::new() }
    }
    /// Añade una entrada habilitada.
    pub fn item(mut self, label: &str, f: impl FnMut(&mut GameCtx) -> Transition + 'static) -> MenuScreen {
        self.menu.items.push(MenuItem { label: label.into(), enabled: true });
        self.keys.push(None);
        self.actions.push(Box::new(f));
        self.menu.set_cursor(self.menu.cursor());
        self
    }
    /// Añade una entrada deshabilitada.
    pub fn disabled(mut self, label: &str) -> MenuScreen {
        self.menu.items.push(MenuItem { label: label.into(), enabled: false });
        self.keys.push(None);
        self.actions.push(Box::new(|_| Transition::None));
        self
    }
    /// Traductor de la pantalla (las entradas y el título con clave se rehacen al cambiar de idioma).
    pub fn with_tr(mut self, tr: Option<Tr>) -> MenuScreen {
        self.tr = tr;
        self.relabel();
        self
    }
    /// Título por clave, con `fallback` si no hay traductor o falta la clave.
    pub fn title_key(mut self, key: &str, fallback: &str) -> MenuScreen {
        self.title_key = Some((key.into(), fallback.into()));
        self.relabel();
        self
    }
    /// Como [`MenuScreen::item`] pero con el texto por clave (`fallback` si no hay traductor o falta la clave).
    pub fn item_key(mut self, key: &str, fallback: &str, f: impl FnMut(&mut GameCtx) -> Transition + 'static) -> MenuScreen {
        self = self.item(fallback, f);
        *self.keys.last_mut().unwrap() = Some((key.into(), fallback.into()));
        self.relabel();
        self
    }
    fn relabel(&mut self) {
        if let Some((k, f)) = &self.title_key {
            self.title = tr_or(&self.tr, k, f, &[]);
        }
        for (i, k) in self.keys.iter().enumerate() {
            if let Some((k, f)) = k {
                self.menu.items[i].label = tr_or(&self.tr, k, f, &[]);
            }
        }
    }
    /// Deja ver la pantalla de debajo (pausa).
    pub fn overlay(mut self, yes: bool) -> MenuScreen {
        self.overlay = yes;
        self
    }
    /// Cancelar cierra la pantalla (por defecto no hace nada, que es lo normal en un menú principal).
    pub fn cancel_pops(mut self) -> MenuScreen {
        self.cancel = Some(None);
        self
    }
    /// Cancelar emite este mensaje para el juego.
    pub fn cancel_emits(mut self, msg: &str) -> MenuScreen {
        self.cancel = Some(Some(msg.to_string()));
        self
    }
    pub fn menu(&self) -> &Menu {
        &self.menu
    }
    /// Título actual (ya traducido).
    pub fn title(&self) -> &str {
        &self.title
    }
    /// Si el cursor quedó en una entrada deshabilitada (todas las anteriores lo estaban), busca la primera habilitada.
    fn settle(&mut self) {
        if let Some(i) = self.menu.items.iter().position(|i| i.enabled) {
            if !self.menu.items.get(self.menu.cursor()).is_some_and(|i| i.enabled) {
                self.menu.set_cursor(i);
            }
        }
    }
}
impl Screen for MenuScreen {
    fn name(&self) -> &str {
        &self.name
    }
    fn update(&mut self, ctx: &mut GameCtx, actions: &[UiAction], _dt: f32) -> Transition {
        self.relabel();
        self.settle();
        match self.menu.handle_all(actions) {
            MenuEvent::Selected(i) => (self.actions[i])(ctx),
            MenuEvent::Cancelled => match &self.cancel {
                Some(None) => Transition::Pop,
                Some(Some(m)) => Transition::Emit(m.clone()),
                None => Transition::None,
            },
            _ => Transition::None,
        }
    }
    fn draw(&mut self, ui: &mut Ui, _ctx: &GameCtx) {
        self.relabel();
        if self.overlay {
            let r = ui.screen_rect();
            ui.fill_rect(r, [0.0, 0.0, 0.0, 0.45]);
        }
        let top = title_bar(ui, &self.title);
        let (w, h) = self.menu.size(ui, self.width);
        let sw = ui.screen_size().0;
        self.menu.draw(ui, Rect::new((sw - w) / 2.0, top, w, h));
    }
    fn is_overlay(&self) -> bool {
        self.overlay
    }
}

/// Menú principal genérico: «Nueva partida» (`Emit("new_game")`), «Cargar» (abre las ranuras) y «Salir» (`Emit("quit")`).
pub fn main_menu(title: &str) -> MenuScreen {
    main_menu_tr(title, None)
}

/// Como [`main_menu`] con traductor opcional (claves `engine.ui.main.*`).
pub fn main_menu_tr(title: &str, tr: Option<Tr>) -> MenuScreen {
    let t = tr.clone();
    MenuScreen::new("main_menu", title)
        .with_tr(tr)
        .item_key("engine.ui.main.new_game", "Nueva partida", |_| Transition::Emit("new_game".into()))
        .item_key("engine.ui.main.load", "Cargar partida", move |_| Transition::Push(Box::new(SlotsScreen::new(SlotMode::Load).with_tr(t.clone()))))
        .item_key("engine.ui.main.quit", "Salir", |_| Transition::Emit("quit".into()))
}

/// Menú de pausa genérico: reanudar (cancelar también), inventario, guardar, cargar y salir.
pub fn pause_menu() -> MenuScreen {
    pause_menu_tr(None)
}

/// Como [`pause_menu`] con traductor opcional (claves `engine.ui.pause.*`).
pub fn pause_menu_tr(tr: Option<Tr>) -> MenuScreen {
    let (t1, t2, t3) = (tr.clone(), tr.clone(), tr.clone());
    MenuScreen::new("pause", "Pausa")
        .with_tr(tr)
        .title_key("engine.ui.pause.title", "Pausa")
        .overlay(true)
        .cancel_pops()
        .item_key("engine.ui.pause.resume", "Reanudar", |_| Transition::Pop)
        .item_key("engine.ui.pause.inventory", "Inventario", move |_| Transition::Push(Box::new(InventoryScreen::new().with_tr(t1.clone()))))
        .item_key("engine.ui.pause.save", "Guardar partida", move |_| Transition::Push(Box::new(SlotsScreen::new(SlotMode::Save).with_tr(t2.clone()))))
        .item_key("engine.ui.pause.load", "Cargar partida", move |_| Transition::Push(Box::new(SlotsScreen::new(SlotMode::Load).with_tr(t3.clone()))))
        .item_key("engine.ui.pause.quit", "Salir", |_| Transition::Emit("quit".into()))
}

/// Pantalla de inventario: una fila por id con su cantidad (y límite si lo hay). Confirmar emite `item:ID`.
pub struct InventoryScreen {
    menu: Menu,
    ids: Vec<String>,
    /// Nombre visible por id (el juego lo rellena; si falta se muestra el id).
    pub names: BTreeMap<String, String>,
    tr: Option<Tr>,
}
impl InventoryScreen {
    pub fn new() -> InventoryScreen {
        InventoryScreen { menu: Menu::new(Vec::<String>::new(), 10), ids: Vec::new(), names: BTreeMap::new(), tr: None }
    }
    /// Traductor (claves `engine.ui.inventory.*`).
    pub fn with_tr(mut self, tr: Option<Tr>) -> InventoryScreen {
        self.tr = tr;
        self
    }
    pub fn with_names(mut self, names: BTreeMap<String, String>) -> InventoryScreen {
        self.names = names;
        self
    }
    fn refresh(&mut self, inv: &Inventory) {
        self.ids = inv.iter().map(|(k, _)| k.to_string()).collect();
        let items = self
            .ids
            .iter()
            .map(|id| {
                let n = inv.count(id);
                let name = self.names.get(id).unwrap_or(id);
                let ns = n.to_string();
                let label = match inv.limit(id) {
                    Some(l) => tr_or(&self.tr, "engine.ui.inventory.entry_limit", "{name}   x{n} / {limit}", &[("name", name), ("n", &ns), ("limit", &l.to_string())]),
                    None => tr_or(&self.tr, "engine.ui.inventory.entry", "{name}   x{n}", &[("name", name), ("n", &ns)]),
                };
                MenuItem { label, enabled: true }
            })
            .collect();
        self.menu.set_items(items);
    }
}
impl Default for InventoryScreen {
    fn default() -> Self {
        Self::new()
    }
}
impl Screen for InventoryScreen {
    fn name(&self) -> &str {
        "inventory"
    }
    fn update(&mut self, ctx: &mut GameCtx, actions: &[UiAction], _dt: f32) -> Transition {
        self.refresh(ctx.inv);
        match self.menu.handle_all(actions) {
            MenuEvent::Selected(i) => Transition::Emit(format!("item:{}", self.ids[i])),
            MenuEvent::Cancelled => Transition::Pop,
            _ => Transition::None,
        }
    }
    fn draw(&mut self, ui: &mut Ui, ctx: &GameCtx) {
        self.refresh(ctx.inv);
        let r = ui.screen_rect();
        ui.fill_rect(r, [0.0, 0.0, 0.0, 0.6]);
        let title = tr_or(&self.tr, "engine.ui.inventory.title", "Inventario", &[]);
        let top = title_bar(ui, &title);
        let sw = ui.screen_size().0;
        if self.ids.is_empty() {
            let mut st = ui.text_style();
            st.color = ui.theme.color("text_dim", [0.6; 4]);
            let empty = tr_or(&self.tr, "engine.ui.inventory.empty", "Vacío", &[]);
            let (w, _) = ui.measure_text(&empty, &st, None);
            ui.text((sw - w) / 2.0, top + 20.0, &empty, &st, None);
        } else {
            let (w, h) = self.menu.size(ui, 640.0);
            self.menu.draw(ui, Rect::new((sw - w) / 2.0, top, w, h));
        }
    }
    fn is_overlay(&self) -> bool {
        true
    }
}

/// Modo de la pantalla de ranuras.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotMode {
    Save,
    Load,
}

fn hms(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Pantalla de ranuras de guardado: lista las ranuras de `GameCtx::saves` y guarda o carga con confirmar.
/// Tras guardar muestra un mensaje; tras cargar emite `loaded:N` (el juego debe rehacer su mundo).
pub struct SlotsScreen {
    mode: SlotMode,
    menu: Menu,
    /// Último mensaje (éxito o error), visible bajo la lista.
    pub message: String,
    dirty: bool,
    tr: Option<Tr>,
    lang: String,
}
impl SlotsScreen {
    pub fn new(mode: SlotMode) -> SlotsScreen {
        SlotsScreen { mode, menu: Menu::new(Vec::<String>::new(), 8), message: String::new(), dirty: true, tr: None, lang: String::new() }
    }
    /// Traductor (claves `engine.ui.slots.*`). Si cambia el idioma las filas se rehacen; el último mensaje se queda en el idioma en que se produjo.
    pub fn with_tr(mut self, tr: Option<Tr>) -> SlotsScreen {
        self.lang = lang_of(&tr);
        self.tr = tr;
        self
    }
    pub fn mode(&self) -> SlotMode {
        self.mode
    }
    pub fn menu(&self) -> &Menu {
        &self.menu
    }
    fn refresh(&mut self, ctx: &GameCtx) {
        self.lang = lang_of(&self.tr);
        let Some(env) = ctx.saves else {
            self.menu.set_items(vec![]);
            return;
        };
        let infos: BTreeMap<u32, state::Result<Meta>> = env.slots.list().into_iter().map(|i| (i.slot, i.meta)).collect();
        let items = (1..=env.count)
            .map(|n| match infos.get(&n) {
                None => MenuItem { label: tr_or(&self.tr, "engine.ui.slots.empty", "Ranura {n}   (vacía)", &[("n", &n.to_string())]), enabled: self.mode == SlotMode::Save },
                Some(Ok(m)) => MenuItem { label: tr_or(&self.tr, "engine.ui.slots.info", "Ranura {n}   {date}   {time}   {note}", &[("n", &n.to_string()), ("date", &m.date), ("time", &hms(m.playtime)), ("note", &m.note)]).trim_end().to_string(), enabled: true },
                Some(Err(_)) => MenuItem { label: tr_or(&self.tr, "engine.ui.slots.broken", "Ranura {n}   (dañada)", &[("n", &n.to_string())]), enabled: self.mode == SlotMode::Save },
            })
            .collect();
        self.menu.set_items(items);
        self.dirty = false;
    }
    fn do_save(&mut self, ctx: &mut GameCtx, slot: u32) {
        let Some(env) = ctx.saves else { return };
        let meta = Meta { date: ctx.date.clone(), playtime: ctx.playtime, note: String::new() };
        let mut d = SaveData::capture(env.version, meta, ctx.store, ctx.inv);
        if let Some(r) = ctx.registry {
            r.collect(&mut d);
        }
        self.message = match env.slots.save(slot, &d) {
            Ok(()) => tr_or(&self.tr, "engine.ui.slots.saved", "Guardado en la ranura {slot}", &[("slot", &slot.to_string())]),
            Err(e) => tr_or(&self.tr, "engine.ui.slots.save_failed", "No se pudo guardar: {err}", &[("err", &e.to_string())]),
        };
        self.dirty = true;
    }
    fn do_load(&mut self, ctx: &mut GameCtx, slot: u32) -> Transition {
        let Some(env) = ctx.saves else { return Transition::None };
        let r = env.slots.load(slot, &env.migrator).and_then(|d| {
            d.apply(ctx.store, ctx.inv)?;
            if let Some(reg) = ctx.registry {
                if let Some((n, e)) = reg.restore(&d).into_iter().next() {
                    return Err(state::StateError::Other(tr_or(&self.tr, "engine.ui.slots.section_error", "sección '{name}': {err}", &[("name", &n), ("err", &e.to_string())])));
                }
            }
            Ok(())
        });
        match r {
            Ok(()) => {
                self.message = tr_or(&self.tr, "engine.ui.slots.loaded", "Cargada la ranura {slot}", &[("slot", &slot.to_string())]);
                Transition::Emit(format!("loaded:{slot}"))
            }
            Err(e) => {
                self.message = tr_or(&self.tr, "engine.ui.slots.load_failed", "No se pudo cargar: {err}", &[("err", &e.to_string())]);
                Transition::None
            }
        }
    }
}
impl Screen for SlotsScreen {
    fn name(&self) -> &str {
        match self.mode {
            SlotMode::Save => "slots_save",
            SlotMode::Load => "slots_load",
        }
    }
    fn update(&mut self, ctx: &mut GameCtx, actions: &[UiAction], _dt: f32) -> Transition {
        if self.dirty || self.menu.is_empty() || self.lang != lang_of(&self.tr) {
            self.refresh(ctx);
        }
        let ev = self.menu.handle_all(actions);
        match ev {
            MenuEvent::Cancelled => Transition::Pop,
            MenuEvent::Selected(i) => {
                let slot = i as u32 + 1;
                match self.mode {
                    SlotMode::Save => {
                        self.do_save(ctx, slot);
                        self.refresh(ctx);
                        Transition::None
                    }
                    SlotMode::Load => self.do_load(ctx, slot),
                }
            }
            _ => Transition::None,
        }
    }
    fn draw(&mut self, ui: &mut Ui, ctx: &GameCtx) {
        if self.dirty || self.menu.is_empty() || self.lang != lang_of(&self.tr) {
            self.refresh(ctx);
        }
        let r = ui.screen_rect();
        ui.fill_rect(r, [0.0, 0.0, 0.0, 0.6]);
        let title = if self.mode == SlotMode::Save { tr_or(&self.tr, "engine.ui.slots.save_title", "Guardar partida", &[]) } else { tr_or(&self.tr, "engine.ui.slots.load_title", "Cargar partida", &[]) };
        let top = title_bar(ui, &title);
        let sw = ui.screen_size().0;
        let (w, h) = self.menu.size(ui, (sw - 200.0).clamp(400.0, 1000.0));
        self.menu.draw(ui, Rect::new((sw - w) / 2.0, top, w, h));
        if !self.message.is_empty() {
            let st = ui.text_style();
            let a = ui.anchor(Anchor::Bottom, (w, 40.0), (0.0, 60.0));
            ui.text(a.x, a.y, &self.message, &st, Some(w));
        }
    }
    fn is_overlay(&self) -> bool {
        true
    }
}
