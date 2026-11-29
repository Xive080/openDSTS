//! `UiHost`: el anfitrión de eventos (`events::EventHost`) que muestra `say` con la [`DialogBox`] y `choice` con un
//! [`Menu`], y reanuda al ejecutor con las respuestas del jugador.
//!
//! Se crea un par: [`UiHost`] (se entrega al ejecutor, p. ej. como `Box<dyn EventHost>`) y [`UiHostHandle`] (la
//! conserva la aplicación para alimentarlo con las acciones de interfaz, dibujarlo y saber si bloquea el
//! juego). Ambos comparten el estado; `say` y `choice` devuelven `Reply::Later` y la respuesta llega por
//! `EventHost::poll_answers`, que `events::drive` consulta antes de avanzar.
//!
//! Los comandos propios del juego (`play`, `camera`...) se delegan en un [`GameCommands`] si lo hay; si no, se
//! anotan en [`UiHostHandle::unhandled`] y se dan por hechos. Un comando que el juego deja `Later` se cierra con
//! [`UiHostHandle::complete`].
use crate::dialog::{DialogBox, DialogEvent};
use crate::draw::{Anchor, Rect, Ui};
use crate::menu::{Menu, MenuEvent};
use events::{Answer, EventHost, Reply};
use input::UiAction;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Lo que el juego implementa para ejecutar los comandos de evento que no son del motor.
pub trait GameCommands {
    fn command(&mut self, id: u64, name: &str, args: &[String]) -> Reply;
}

enum Pending {
    Say(u64),
    Choice(u64),
}

#[derive(Default)]
struct Shared {
    dialog: DialogBox,
    menu: Option<Menu>,
    pending: Option<Pending>,
    answers: Vec<(u64, Answer)>,
    portraits: BTreeMap<String, String>,
    unhandled: Vec<String>,
    errors: Vec<String>,
    game: Option<Box<dyn GameCommands>>,
}

/// La mitad que recibe las solicitudes del ejecutor.
pub struct UiHost {
    sh: Rc<RefCell<Shared>>,
}

/// La mitad que usa la aplicación en cada fotograma.
#[derive(Clone)]
pub struct UiHostHandle {
    sh: Rc<RefCell<Shared>>,
}

impl UiHost {
    pub fn new() -> (UiHost, UiHostHandle) {
        let sh = Rc::new(RefCell::new(Shared::default()));
        (UiHost { sh: sh.clone() }, UiHostHandle { sh })
    }
}

impl EventHost for UiHost {
    fn say(&mut self, id: u64, who: &str, text: &str) -> Reply {
        let mut s = self.sh.borrow_mut();
        let portrait = s.portraits.get(who).cloned();
        s.dialog.open(who, text, portrait.as_deref());
        s.menu = None;
        s.pending = Some(Pending::Say(id));
        Reply::Later
    }
    fn choice(&mut self, id: u64, prompt: &str, options: &[String]) -> Reply {
        let mut s = self.sh.borrow_mut();
        if prompt.is_empty() {
            s.dialog.close();
        } else {
            s.dialog.open("", prompt, None);
            s.dialog.advance = false;
        }
        s.menu = Some(Menu::new(options.iter().cloned(), 6));
        s.pending = Some(Pending::Choice(id));
        Reply::Later
    }
    fn command(&mut self, id: u64, name: &str, args: &[String]) -> Reply {
        let mut s = self.sh.borrow_mut();
        match s.game.as_mut() {
            Some(g) => g.command(id, name, args),
            None => {
                s.unhandled.push(format!("{name} {}", args.join(" ")).trim_end().to_string());
                Reply::Done
            }
        }
    }
    fn poll_answers(&mut self) -> Vec<(u64, Answer)> {
        std::mem::take(&mut self.sh.borrow_mut().answers)
    }
    fn failed(&mut self, event: &str, line: usize, msg: &str) {
        let mut s = self.sh.borrow_mut();
        s.errors.push(format!("{event} (línea {line}): {msg}"));
        // un evento abortado no deja la interfaz colgada
        s.dialog.close();
        s.menu = None;
        s.pending = None;
    }
}

impl UiHostHandle {
    /// Delega los comandos del juego en `g`.
    pub fn set_game(&self, g: Box<dyn GameCommands>) {
        self.sh.borrow_mut().game = Some(g);
    }
    /// Retrato (imagen del atlas) que se enseña cuando habla `who`.
    pub fn set_portrait(&self, who: &str, sprite: &str) {
        self.sh.borrow_mut().portraits.insert(who.into(), sprite.into());
    }
    /// ¿Hay un diálogo o una elección en pantalla? El juego debe bloquear movimiento e interacción.
    pub fn active(&self) -> bool {
        let s = self.sh.borrow();
        s.pending.is_some()
    }
    /// Cierra el comando `id` que el juego dejó pendiente.
    pub fn complete(&self, id: u64) {
        self.sh.borrow_mut().answers.push((id, Answer::Done));
    }
    /// Comandos del juego recibidos sin nadie que los ejecute (se vacía).
    pub fn unhandled(&self) -> Vec<String> {
        std::mem::take(&mut self.sh.borrow_mut().unhandled)
    }
    /// Eventos que fallaron (se vacía).
    pub fn take_errors(&self) -> Vec<String> {
        std::mem::take(&mut self.sh.borrow_mut().errors)
    }
    /// Texto del diálogo en pantalla, si hay.
    pub fn dialog_text(&self) -> Option<String> {
        let s = self.sh.borrow();
        s.dialog.is_open().then(|| s.dialog.text.clone())
    }
    /// Cursor del menú de elección, si hay.
    pub fn menu_cursor(&self) -> Option<usize> {
        self.sh.borrow().menu.as_ref().map(|m| m.cursor())
    }

    /// Avanza `dt` con las acciones de interfaz de este fotograma. Las respuestas se entregan al ejecutor en
    /// la siguiente llamada a `events::drive`.
    pub fn update(&self, actions: &[UiAction], dt: f32) {
        let mut s = self.sh.borrow_mut();
        match s.pending {
            None => {}
            Some(Pending::Say(id)) => {
                if s.dialog.update(dt, actions) == DialogEvent::Finished {
                    s.pending = None;
                    s.answers.push((id, Answer::Done));
                }
            }
            Some(Pending::Choice(id)) => {
                // La pregunta termina de escribirse antes de dejar elegir: la pulsación que la acelera no elige.
                let ready_before = !s.dialog.is_open() || s.dialog.is_complete();
                s.dialog.update(dt, actions);
                if !ready_before {
                    return;
                }
                let ev = s.menu.as_mut().map_or(MenuEvent::None, |m| m.handle_all(actions));
                if let MenuEvent::Selected(i) = ev {
                    s.pending = None;
                    s.menu = None;
                    s.dialog.close();
                    s.answers.push((id, Answer::Choice(i)));
                }
            }
        }
    }

    /// Dibuja el diálogo y, si hay, el menú de elección sobre la caja (a la derecha).
    pub fn draw(&self, ui: &mut Ui) {
        let s = self.sh.borrow();
        s.dialog.draw(ui);
        if let Some(m) = &s.menu {
            if s.dialog.is_open() && !s.dialog.is_complete() {
                return;
            }
            let (sw, _) = ui.screen_size();
            let (w, h) = m.size(ui, 520.0);
            let dlg = if s.dialog.is_open() { DialogBox::rect(ui) } else { ui.anchor(Anchor::Bottom, (0.0, 0.0), (0.0, 40.0)) };
            let r = Rect::new((dlg.x + dlg.w - w).max(0.0).min(sw - w), dlg.y - h - 16.0, w, h);
            m.draw(ui, r);
        }
    }
}
