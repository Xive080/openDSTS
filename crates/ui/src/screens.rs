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
}
impl MenuScreen {
    pub fn new(name: &str, title: &str) -> MenuScreen {
        MenuScreen { name: name.into(), title: title.into(), menu: Menu::new(Vec::<String>::new(), 8), actions: Vec::new(), overlay: false, cancel: None, width: 520.0 }
    }
    /// Añade una entrada habilitada.
    pub fn item(mut self, label: &str, f: impl FnMut(&mut GameCtx) -> Transition + 'static) -> MenuScreen {
        self.menu.items.push(MenuItem { label: label.into(), enabled: true });
        self.actions.push(Box::new(f));
        self.menu.set_cursor(self.menu.cursor());
        self
    }
    /// Añade una entrada deshabilitada.
    pub fn disabled(mut self, label: &str) -> MenuScreen {
        self.menu.items.push(MenuItem { label: label.into(), enabled: false });
        self.actions.push(Box::new(|_| Transition::None));
        self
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
    MenuScreen::new("main_menu", title)
        .item("Nueva partida", |_| Transition::Emit("new_game".into()))
        .item("Cargar partida", |_| Transition::Push(Box::new(SlotsScreen::new(SlotMode::Load))))
        .item("Salir", |_| Transition::Emit("quit".into()))
}

/// Menú de pausa genérico: reanudar (cancelar también), inventario, guardar, cargar y salir.
pub fn pause_menu() -> MenuScreen {
    MenuScreen::new("pause", "Pausa")
        .overlay(true)
        .cancel_pops()
        .item("Reanudar", |_| Transition::Pop)
        .item("Inventario", |_| Transition::Push(Box::new(InventoryScreen::new())))
        .item("Guardar partida", |_| Transition::Push(Box::new(SlotsScreen::new(SlotMode::Save))))
        .item("Cargar partida", |_| Transition::Push(Box::new(SlotsScreen::new(SlotMode::Load))))
        .item("Salir", |_| Transition::Emit("quit".into()))
}

/// Pantalla de inventario: una fila por id con su cantidad (y límite si lo hay). Confirmar emite `item:ID`.
pub struct InventoryScreen {
    menu: Menu,
    ids: Vec<String>,
    /// Nombre visible por id (el juego lo rellena; si falta se muestra el id).
    pub names: BTreeMap<String, String>,
}
impl InventoryScreen {
    pub fn new() -> InventoryScreen {
        InventoryScreen { menu: Menu::new(Vec::<String>::new(), 10), ids: Vec::new(), names: BTreeMap::new() }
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
                let label = match inv.limit(id) {
                    Some(l) => format!("{name}   x{n} / {l}"),
                    None => format!("{name}   x{n}"),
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
        let top = title_bar(ui, "Inventario");
        let sw = ui.screen_size().0;
        if self.ids.is_empty() {
            let mut st = ui.text_style();
            st.color = ui.theme.color("text_dim", [0.6; 4]);
            let (w, _) = ui.measure_text("Vacío", &st, None);
            ui.text((sw - w) / 2.0, top + 20.0, "Vacío", &st, None);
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
}
impl SlotsScreen {
    pub fn new(mode: SlotMode) -> SlotsScreen {
        SlotsScreen { mode, menu: Menu::new(Vec::<String>::new(), 8), message: String::new(), dirty: true }
    }
    pub fn mode(&self) -> SlotMode {
        self.mode
    }
    pub fn menu(&self) -> &Menu {
        &self.menu
    }
    fn refresh(&mut self, ctx: &GameCtx) {
        let Some(env) = ctx.saves else {
            self.menu.set_items(vec![]);
            return;
        };
        let infos: BTreeMap<u32, state::Result<Meta>> = env.slots.list().into_iter().map(|i| (i.slot, i.meta)).collect();
        let items = (1..=env.count)
            .map(|n| match infos.get(&n) {
                None => MenuItem { label: format!("Ranura {n}   (vacía)"), enabled: self.mode == SlotMode::Save },
                Some(Ok(m)) => MenuItem { label: format!("Ranura {n}   {}   {}   {}", m.date, hms(m.playtime), m.note).trim_end().to_string(), enabled: true },
                Some(Err(_)) => MenuItem { label: format!("Ranura {n}   (dañada)"), enabled: self.mode == SlotMode::Save },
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
            Ok(()) => format!("Guardado en la ranura {slot}"),
            Err(e) => format!("No se pudo guardar: {e}"),
        };
        self.dirty = true;
    }
    fn do_load(&mut self, ctx: &mut GameCtx, slot: u32) -> Transition {
        let Some(env) = ctx.saves else { return Transition::None };
        let r = env.slots.load(slot, &env.migrator).and_then(|d| {
            d.apply(ctx.store, ctx.inv)?;
            if let Some(reg) = ctx.registry {
                if let Some((n, e)) = reg.restore(&d).into_iter().next() {
                    return Err(state::StateError::Other(format!("sección '{n}': {e}")));
                }
            }
            Ok(())
        });
        match r {
            Ok(()) => {
                self.message = format!("Cargada la ranura {slot}");
                Transition::Emit(format!("loaded:{slot}"))
            }
            Err(e) => {
                self.message = format!("No se pudo cargar: {e}");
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
        if self.dirty || self.menu.is_empty() {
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
        if self.dirty || self.menu.is_empty() {
            self.refresh(ctx);
        }
        let r = ui.screen_rect();
        ui.fill_rect(r, [0.0, 0.0, 0.0, 0.6]);
        let top = title_bar(ui, if self.mode == SlotMode::Save { "Guardar partida" } else { "Cargar partida" });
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
