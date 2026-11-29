//! Interfaz del juego sobre el crate `ui` (solo con la feature `events`): diálogos y elecciones de los eventos,
//! HUD y notificaciones.
//!
//! `UiGlue` posee el `ui::Ui` (fuentes, atlas, tema), la navegación de interfaz (`input::UiNav`, con repetición al
//! mantener), el HUD y el asa del `UiHost` que usa el ejecutor de eventos. Cada fotograma `update` convierte la
//! entrada en acciones de interfaz y devuelve si la interfaz bloquea el juego (hay un diálogo o una elección:
//! no se mueve ni se interactúa); `build` rellena la capa que se pasa a `Extras::ui`.
//!
//! Banderas (detrás del mapa): `--ui-theme tema.dtheme`, `--ui-font fuente.ttf` (el motor no incluye ninguna;
//! sin ella el texto usa la fuente bitmap incrustada) y `--hud VAR=MAX` (barra enlazada a una variable del guion).
use events::EventHost;
use input::{Input, UiNav};
use state::{Change, Inventory, ItemChange, Store};
use std::cell::RefCell;
use std::rc::Rc;
use ui::{Anchor, Hud, Theme, Ui, UiHost, UiHostHandle};

/// Interfaz de la sesión.
pub struct UiGlue {
    pub ui: Ui,
    pub host: UiHostHandle,
    pub nav: UiNav,
    pub hud: Rc<RefCell<Hud>>,
    /// Acciones de interfaz del último fotograma (para sonidos de interfaz).
    pub last_actions: Vec<input::UiAction>,
}

fn opt(args: &[String], k: &str) -> Option<String> {
    args.iter().position(|x| x == k).and_then(|i| args.get(i + 1)).cloned()
}

impl UiGlue {
    /// Crea la interfaz con las banderas de `args`. Devuelve también el anfitrión para el ejecutor de eventos.
    pub fn new(args: &[String]) -> (UiGlue, Box<dyn EventHost>) {
        let theme = match opt(args, "--ui-theme") {
            Some(p) => Theme::load(&p).unwrap_or_else(|e| {
                println!("AVISO: --ui-theme: {e}; se usa el tema por defecto");
                Theme::builtin()
            }),
            None => Theme::builtin(),
        };
        let (mut ui, warns) = Ui::from_theme(theme);
        for w in warns {
            println!("AVISO: fuente del tema: {w}");
        }
        if let Some(f) = opt(args, "--ui-font") {
            if let Err(e) = ui.fonts.load(&f) {
                println!("AVISO: --ui-font {f}: {e}");
            }
        }
        let mut hud = Hud::new();
        hud.announce_items = true;
        if let Some(spec) = opt(args, "--hud") {
            match spec.split_once('=').and_then(|(v, m)| Some((v, m.parse::<f64>().ok()?))) {
                Some((var, max)) => {
                    hud.bar(var, max, var, [0.80, 0.25, 0.25, 1.0], Anchor::TopLeft, (24.0, 24.0), (380.0, 40.0));
                }
                None => println!("AVISO: --hud espera VAR=MAX"),
            }
        }
        let (host, handle) = UiHost::new();
        (UiGlue { ui, host: handle, nav: UiNav::new(), hud: Rc::new(RefCell::new(hud)), last_actions: Vec::new() }, Box::new(host))
    }

    /// Toma los valores actuales para el HUD (al empezar o tras cargar).
    pub fn bind(&self, store: &Store, inv: &Inventory) {
        self.hud.borrow_mut().bind(store, inv);
    }
    /// Observador de cambios para `EventGlue::observer`.
    pub fn observer(&self) -> Box<dyn FnMut(&[Change], &[ItemChange])> {
        let hud = self.hud.clone();
        Box::new(move |c, i| hud.borrow_mut().observe(c, i))
    }

    /// Un fotograma: acciones de interfaz desde `input`, avance del HUD y avisos del anfitrión.
    /// Devuelve `true` si la interfaz bloquea el juego durante este fotograma.
    pub fn update(&mut self, input: &Input, dt: f32) -> bool {
        let actions = self.nav.update(input, dt);
        let blocked = self.host.active();
        self.host.update(&actions, dt);
        self.last_actions = actions;
        self.hud.borrow_mut().tick(dt);
        for c in self.host.unhandled() {
            println!("[evento] comando del juego sin implementar: {c}");
        }
        for e in self.host.take_errors() {
            println!("[evento] FALLO {e}");
        }
        blocked
    }

    /// Reconstruye la capa de interfaz para una pantalla de `w` x `h` píxeles.
    pub fn build(&mut self, w: u32, h: u32) {
        self.ui.begin_frame(w, h);
        self.host.draw(&mut self.ui);
        self.hud.borrow().draw(&mut self.ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events_glue::EventGlue;
    use input::Key;

    const GUION: &str = "define var vida 50\nevent curar\n  when trigger botiquin\n  say \"Ana\" \"Te curo.\"\n  choice \"Cuanto?\" poco=a mucho=b\n  label a\n  add var vida 10\n  end\n  label b\n  add var vida 40\n";

    #[test]
    fn evento_con_interfaz_bloquea_elige_y_actualiza_el_hud() {
        let p = std::env::temp_dir().join(format!("uiglue_{}.ev", std::process::id()));
        std::fs::write(&p, GUION).unwrap();
        let args: Vec<String> = ["--hud", "vida=100"].iter().map(|s| s.to_string()).collect();
        let (mut gui, host) = UiGlue::new(&args);
        let mut g = EventGlue::open_with(p.to_str().unwrap(), "m.dmap", host).unwrap();
        gui.bind(&g.store, &g.inv);
        g.observer = Some(gui.observer());
        assert_eq!(gui.hud.borrow().bar_value(0), Some((50.0, 100.0)));

        let mut inp = Input::new();
        let mut frame = |gui: &mut UiGlue, g: &mut EventGlue, key: Option<Key>| -> bool {
            if let Some(k) = key {
                inp.set_key(k, true);
            }
            let blocked = gui.update(&inp, 0.05);
            g.tick(0.05);
            if let Some(k) = key {
                inp.set_key(k, false);
                // un fotograma con la tecla suelta: sin él la siguiente pulsación no sería un flanco
                gui.update(&inp, 0.0);
            }
            blocked
        };
        assert!(!frame(&mut gui, &mut g, None), "sin evento no bloquea");
        g.on_trigger("botiquin");
        frame(&mut gui, &mut g, None);
        assert!(frame(&mut gui, &mut g, None), "con el diálogo abierto bloquea");
        frame(&mut gui, &mut g, Some(Key::Enter)); // acelera
        frame(&mut gui, &mut g, Some(Key::Enter)); // cierra: llega la pregunta
        for _ in 0..60 {
            frame(&mut gui, &mut g, None); // termina de escribirse
        }
        frame(&mut gui, &mut g, Some(Key::Down)); // segunda opción
        frame(&mut gui, &mut g, Some(Key::Enter));
        frame(&mut gui, &mut g, None);
        frame(&mut gui, &mut g, None);
        assert_eq!(g.store.get_int("vida"), Some(90));
        assert_eq!(gui.hud.borrow().bar_value(0), Some((90.0, 100.0)), "el HUD vio el cambio");
        assert!(!frame(&mut gui, &mut g, None), "terminado el evento ya no bloquea");
        gui.build(1280, 720);
        assert!(gui.ui.quad_count() > 0, "el HUD se dibuja");
        std::fs::remove_file(&p).ok();
    }
}
