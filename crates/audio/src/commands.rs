//! Comandos de audio para los guiones de eventos (`events`): el motor los reconoce y el resto de comandos de juego se
//! reenvía al anfitrión original.
//!
//! Comandos (todos responden en el acto):
//! - `play SONIDO [BUS] [VOLUMEN]`: efecto de un disparo (bus `effects` si no se indica).
//! - `music ID [FUNDIDO]`: música en bucle sobre el bus `music` con crossfade (segundos).
//! - `stop_music [FUNDIDO]`: detiene la música.
//! - `volume BUS N [FUNDIDO]`: volumen del bus (0..1 o más) con fundido opcional.
//!
//! [`AudioCommands`] ejecuta un comando sobre un `Rc<RefCell<AudioEngine>>` y devuelve `None` si no es de audio.
//! [`AudioHost`] envuelve cualquier `EventHost` (`say`, `choice` y el resto pasan tal cual). Los errores (sonido o bus
//! desconocido, argumentos mal escritos) no detienen el guion: se acumulan y se leen con `take_errors`.
use crate::engine::{AudioEngine, PlayOpts};
use events::{Answer, EventHost, Reply};
use std::cell::RefCell;
use std::rc::Rc;

/// Nombres de los comandos de audio.
pub const COMMANDS: [&str; 4] = ["play", "music", "stop_music", "volume"];

fn num(s: &str, what: &str) -> Result<f32, String> {
    s.parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{what} no es un número: '{s}'"))
}

/// Ejecutor de los comandos de audio sobre un motor compartido.
#[derive(Clone)]
pub struct AudioCommands {
    engine: Rc<RefCell<AudioEngine>>,
    errors: Rc<RefCell<Vec<String>>>,
}

impl AudioCommands {
    /// Crea el ejecutor.
    pub fn new(engine: Rc<RefCell<AudioEngine>>) -> Self {
        AudioCommands { engine, errors: Rc::new(RefCell::new(Vec::new())) }
    }
    /// ¿Es `name` un comando de audio?
    pub fn handles(name: &str) -> bool {
        COMMANDS.contains(&name)
    }
    /// Errores acumulados desde la última llamada (se vacía).
    pub fn take_errors(&self) -> Vec<String> {
        std::mem::take(&mut self.errors.borrow_mut())
    }
    /// Ejecuta `name args`. `None` si no es un comando de audio; `Some(())` si lo era (aunque haya fallado: el error
    /// queda en `take_errors`).
    pub fn run(&self, name: &str, args: &[String]) -> Option<()> {
        if !Self::handles(name) {
            return None;
        }
        if let Err(e) = self.exec(name, args) {
            self.errors.borrow_mut().push(format!("{name} {}: {e}", args.join(" ")));
        }
        Some(())
    }
    fn exec(&self, name: &str, a: &[String]) -> Result<(), String> {
        let mut e = self.engine.borrow_mut();
        match (name, a.len()) {
            ("play", 1..=3) => {
                let mut o = PlayOpts::default();
                if let Some(b) = a.get(1) {
                    o.bus = Some(b.clone());
                }
                if let Some(v) = a.get(2) {
                    o.volume = num(v, "el volumen")?.max(0.0);
                }
                e.try_play(&a[0], &o).map(|_| ()).map_err(|x| x.to_string())
            }
            ("music", 1..=2) => {
                let fade = a.get(1).map_or(Ok(0.0), |s| num(s, "el fundido"))?.max(0.0);
                e.play_music(&a[0], fade).map(|_| ()).map_err(|x| x.to_string())
            }
            ("stop_music", 0..=1) => {
                let fade = a.first().map_or(Ok(0.0), |s| num(s, "el fundido"))?.max(0.0);
                e.stop_music(fade);
                Ok(())
            }
            ("volume", 2..=3) => {
                let v = num(&a[1], "el volumen")?.max(0.0);
                let fade = a.get(2).map_or(Ok(0.0), |s| num(s, "el fundido"))?.max(0.0);
                let ok = if fade > 0.0 { e.fade_bus(&a[0], v, fade) } else { e.set_bus_volume(&a[0], v) };
                if ok { Ok(()) } else { Err(format!("bus '{}' inexistente", a[0])) }
            }
            _ => Err("número de argumentos no válido (play SONIDO [BUS] [VOL] | music ID [FUNDIDO] | stop_music [FUNDIDO] | volume BUS N [FUNDIDO])".into()),
        }
    }
}

/// Anfitrión que atiende los comandos de audio y delega todo lo demás en `inner`.
pub struct AudioHost<H: EventHost> {
    pub inner: H,
    pub audio: AudioCommands,
}
impl<H: EventHost> AudioHost<H> {
    /// Envuelve `inner`.
    pub fn new(inner: H, engine: Rc<RefCell<AudioEngine>>) -> Self {
        AudioHost { inner, audio: AudioCommands::new(engine) }
    }
}
impl<H: EventHost> AudioHost<H> {
    /// Envuelve `inner` con un ejecutor ya creado (comparte con quien lo creó la lista de errores).
    pub fn with_commands(inner: H, audio: AudioCommands) -> Self {
        AudioHost { inner, audio }
    }
}
impl<H: EventHost> EventHost for AudioHost<H> {
    fn say(&mut self, id: u64, who: &str, text: &str) -> Reply {
        self.inner.say(id, who, text)
    }
    fn choice(&mut self, id: u64, prompt: &str, options: &[String]) -> Reply {
        self.inner.choice(id, prompt, options)
    }
    fn command(&mut self, id: u64, name: &str, args: &[String]) -> Reply {
        match self.audio.run(name, args) {
            Some(()) => Reply::Done,
            None => self.inner.command(id, name, args),
        }
    }
    fn poll_answers(&mut self) -> Vec<(u64, Answer)> {
        self.inner.poll_answers()
    }
    fn begin(&mut self, event: &str) {
        self.inner.begin(event)
    }
    fn end(&mut self, event: &str) {
        self.inner.end(event)
    }
    fn failed(&mut self, event: &str, line: usize, msg: &str) {
        self.inner.failed(event, line, msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Sound;
    use events::TestHost;

    fn engine() -> Rc<RefCell<AudioEngine>> {
        let mut e = AudioEngine::new(1000, 8);
        e.register_sound("tono", Sound::constant(0.5, 100, 1000));
        e.register_sound("tema", Sound::constant(1.0, 100, 1000));
        Rc::new(RefCell::new(e))
    }
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn comandos_ejecutan_y_el_resto_se_delega() {
        let e = engine();
        let mut h = AudioHost::new(TestHost::new(), e.clone());
        assert_eq!(h.command(1, "play", &s(&["tono"])), Reply::Done);
        assert_eq!(e.borrow().mixer().voice_count(), 1);
        h.command(2, "music", &s(&["tema", "0"]));
        assert_eq!(e.borrow().current_music(), Some("tema"));
        h.command(3, "volume", &s(&["music", "0.25"]));
        assert_eq!(e.borrow().bus_volume("music"), Some(0.25));
        h.command(4, "stop_music", &[]);
        assert_eq!(e.borrow().current_music(), None);
        h.command(5, "camera", &s(&["x"]));
        assert_eq!(h.inner.log, vec!["cmd camera x"]);
        assert!(h.audio.take_errors().is_empty());
    }

    #[test]
    fn errores_se_acumulan_sin_detener() {
        let e = engine();
        let c = AudioCommands::new(e);
        assert_eq!(c.run("play", &s(&["nada"])), Some(()));
        assert_eq!(c.run("volume", &s(&["nobus", "1"])), Some(()));
        assert_eq!(c.run("volume", &s(&["music", "x"])), Some(()));
        assert_eq!(c.run("music", &[]), Some(()));
        assert_eq!(c.run("otro", &[]), None);
        assert_eq!(c.take_errors().len(), 4);
        assert!(c.take_errors().is_empty());
    }
}
