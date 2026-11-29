//! Opciones del jugador (features `settings` + `events`): carga `settings 1`, aplica remapeo de controles, volumen e
//! idioma, y muestra la pantalla de opciones sobre la interfaz.
//!
//! - `--settings fichero`: ruta del fichero de opciones (`settings 1`). Si falta se usan los valores por defecto y se
//!   crea al salir de la pantalla de opciones con cambios. Un fichero roto se aparta como `.bad` (ver `settings`).
//! - F10 abre/cierra la pantalla de opciones (la ventana). Mientras está abierta el juego queda bloqueado.
//! - Volumen por bus (`audio.<bus>`), idioma (`game.language`) y controles se aplican en cuanto cambian.
use input::{Input, UiAction};
use settings::screen::{default_tr, CaptureFeed, OptionsScreen, SharedSettings, Tr};
use settings::{Schema, Settings};
use state::{Inventory, Store};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use ui::{GameCtx, ScreenStack, Ui};

/// Buses de audio que ofrece la pantalla (los del motor de audio).
pub const BUSES: [&str; 5] = ["master", "music", "effects", "voices", "ambient"];

pub struct OptionsGlue {
    pub settings: SharedSettings,
    pub path: PathBuf,
    feed: CaptureFeed,
    tr: Tr,
    lang: Rc<dyn Fn() -> String>,
    stack: ScreenStack,
    store: Store,
    inv: Inventory,
}

impl OptionsGlue {
    /// Carga (o crea por defecto) las opciones de `path`. `languages`: idiomas ofrecidos. Devuelve los avisos de carga.
    /// `tr`: traductor compartido (normalmente el `I18n` de la sesion, asi cambiar de idioma cambia la pantalla);
    /// sin el se usa el catalogo del motor en su idioma por defecto.
    pub fn load(path: &str, languages: &[&str], tr: Option<Tr>) -> (OptionsGlue, Vec<String>) {
        let schema = Schema::standard(&BUSES, &[], languages);
        let (st, warns) = Settings::load_or_default(std::path::Path::new(path), schema, input::ActionMap::standard(), 1, &[]);
        let settings: SharedSettings = Rc::new(RefCell::new(st));
        (OptionsGlue { settings, path: PathBuf::from(path), feed: CaptureFeed::new(), tr: tr.unwrap_or_else(default_tr), lang: Rc::new(String::new), stack: ScreenStack::new(), store: Store::new(), inv: Inventory::new() }, warns)
    }
    /// Sonda del idioma activo (p. ej. `I18n::active`): las pantallas genericas de `ui` rehacen sus textos al cambiar.
    pub fn with_lang(mut self, f: Rc<dyn Fn() -> String>) -> OptionsGlue {
        self.lang = f;
        self
    }
    /// Traductor para las pantallas genericas de `ui` (`engine.ui.*`), sobre el mismo catalogo que las opciones.
    pub fn ui_tr(&self) -> ui::Tr {
        Rc::new(UiTr { tr: self.tr.clone(), lang: self.lang.clone() })
    }
    /// Abre una pantalla generica de `ui` (`main`, `pause`, `inventory`, `save`, `load`) para ensenarla (`--ui-screen`).
    /// Devuelve `false` si el nombre no existe.
    pub fn open_demo(&mut self, name: &str) -> bool {
        let tr = Some(self.ui_tr());
        let s: Box<dyn ui::Screen> = match name {
            "main" => Box::new(ui::main_menu_tr("DEMO", tr)),
            "pause" => Box::new(ui::pause_menu_tr(tr)),
            "inventory" => Box::new(ui::InventoryScreen::new().with_tr(tr)),
            "save" => Box::new(ui::SlotsScreen::new(ui::SlotMode::Save).with_tr(tr)),
            "load" => Box::new(ui::SlotsScreen::new(ui::SlotMode::Load).with_tr(tr)),
            _ => return false,
        };
        self.stack.clear();
        self.stack.push(s);
        true
    }
    pub fn is_open(&self) -> bool {
        !self.stack.is_empty()
    }
    pub fn toggle(&mut self) {
        if self.is_open() {
            self.stack.clear();
        } else {
            self.stack.push(Box::new(OptionsScreen::with_tr(self.settings.clone(), Some(self.path.clone()), self.feed.clone(), self.tr.clone())));
        }
    }
    /// Perfil de teclado actual volcado a los enlaces de teclas del juego.
    pub fn apply_controls(&self, b: &mut input::Bindings) {
        self.settings.borrow().keymap().apply_to(b);
    }
    /// Un fotograma. Devuelve las claves de opciones que cambiaron (`audio.master`, `game.language`, `controls`...).
    pub fn update(&mut self, inp: &Input, actions: &[UiAction], dt: f32) -> Vec<String> {
        if self.is_open() {
            self.feed.pump(inp);
            let mut ctx = GameCtx::new(&mut self.store, &mut self.inv);
            self.stack.update(&mut ctx, actions, dt);
        }
        self.settings.borrow_mut().take_changes()
    }
    pub fn draw(&mut self, ui: &mut Ui) {
        if self.is_open() {
            let ctx = GameCtx::new(&mut self.store, &mut self.inv);
            self.stack.draw(ui, &ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn carga_por_defecto_abre_y_cierra() {
        let p = std::env::temp_dir().join(format!("optglue_{}.settings", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let (mut g, warns) = OptionsGlue::load(p.to_str().unwrap(), &["es", "en"], None);
        assert!(warns.is_empty(), "{warns:?}");
        assert!(!g.is_open());
        g.toggle();
        assert!(g.is_open());
        let inp = Input::new();
        assert!(g.update(&inp, &[], 0.016).is_empty());
        g.settings.borrow_mut().adjust("audio.music", -1);
        assert_eq!(g.update(&inp, &[], 0.016), vec!["audio.music".to_string()]);
        let mut b = input::Bindings::default();
        g.apply_controls(&mut b);
        assert!(b.forward.contains(&input::Key::W));
        g.toggle();
        assert!(!g.is_open());
    }
    #[test]
    fn fichero_roto_da_defecto_con_aviso() {
        let p = std::env::temp_dir().join(format!("optglue_bad_{}.settings", std::process::id()));
        std::fs::write(&p, "esto no es un fichero\n").unwrap();
        let (g, warns) = OptionsGlue::load(p.to_str().unwrap(), &[], None);
        assert!(!warns.is_empty());
        assert!(g.settings.borrow().is_default());
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_file(p.with_extension("settings.bad"));
    }
}

/// Adaptador de un `Translate` (catalogo del motor o `I18n` de la sesion) al trait minimo de `ui`.
pub struct UiTr {
    pub tr: Tr,
    pub lang: Rc<dyn Fn() -> String>,
}
impl ui::UiText for UiTr {
    fn get(&self, key: &str, args: &[(&str, &str)]) -> Option<String> {
        self.tr.has(key).then(|| self.tr.text(key, args))
    }
    fn lang(&self) -> String {
        (self.lang)()
    }
}
