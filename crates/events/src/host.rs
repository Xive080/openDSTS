//! Anfitrión de eventos: el trait que implementa el juego, el bombeo `drive` y un
//! anfitrión de pruebas.
//!
//! `EventHost` recibe las solicitudes del `Runner`. Cada método devuelve una [`Reply`]:
//! `Done`/`Choice` responden en el acto; `Later` deja la solicitud pendiente y el juego
//! responde más tarde con `Runner::answer(script, id, ...)` (p. ej. cuando el jugador
//! pulsa una tecla). Las esperas no pasan por el anfitrión: corren con `dt`.
use crate::runner::{Answer, Ctx, Request, Runner};
use crate::script::Script;
use std::collections::VecDeque;

/// Respuesta inmediata del anfitrión.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reply {
    Done,
    Choice(usize),
    /// Se responderá más tarde con `Runner::answer`.
    Later,
}
/// Lo que el juego implementa para mostrar diálogos y ejecutar sus comandos.
pub trait EventHost {
    fn say(&mut self, id: u64, who: &str, text: &str) -> Reply;
    fn choice(&mut self, id: u64, prompt: &str, options: &[String]) -> Reply;
    /// Comando propio del juego (`play`, `camera`...).
    fn command(&mut self, id: u64, name: &str, args: &[String]) -> Reply;
    /// Respuestas diferidas listas desde la última ronda (un anfitrión con interfaz las acumula cuando el jugador
    /// confirma). `drive` las entrega al ejecutor antes de avanzar. Por defecto no hay ninguna.
    fn poll_answers(&mut self) -> Vec<(u64, Answer)> {
        Vec::new()
    }
    fn begin(&mut self, _event: &str) {}
    fn end(&mut self, _event: &str) {}
    fn failed(&mut self, _event: &str, _line: usize, _msg: &str) {}
}

/// Un anfitrión en caja es un anfitrión (permite envolverlo, p. ej. con el de audio).
impl EventHost for Box<dyn EventHost> {
    fn say(&mut self, id: u64, who: &str, text: &str) -> Reply { (**self).say(id, who, text) }
    fn choice(&mut self, id: u64, prompt: &str, options: &[String]) -> Reply { (**self).choice(id, prompt, options) }
    fn command(&mut self, id: u64, name: &str, args: &[String]) -> Reply { (**self).command(id, name, args) }
    fn poll_answers(&mut self) -> Vec<(u64, Answer)> { (**self).poll_answers() }
    fn begin(&mut self, event: &str) { (**self).begin(event) }
    fn end(&mut self, event: &str) { (**self).end(event) }
    fn failed(&mut self, event: &str, line: usize, msg: &str) { (**self).failed(event, line, msg) }
}

/// Avanza `dt` y atiende las solicitudes contra `host`, repitiendo con `dt = 0` mientras
/// el anfitrión responda en el acto. Devuelve `Err` si una respuesta no es válida o el
/// anfitrión no deja de responder (más de 256 rondas).
pub fn drive(runner: &mut Runner, script: &Script, ctx: &mut Ctx, host: &mut dyn EventHost, dt: f64) -> Result<(), String> {
    let mut dt = dt;
    for (id, a) in host.poll_answers() {
        // Una respuesta caducada (el evento se abortó o se recargó el guion) se descarta sin más.
        let _ = runner.answer(script, id, a);
    }
    for _ in 0..256 {
        let reqs = runner.tick(dt, script, ctx);
        dt = 0.0;
        if reqs.is_empty() {
            return Ok(());
        }
        for r in reqs {
            let (id, reply) = match r {
                Request::Begin { event } => {
                    host.begin(&event);
                    continue;
                }
                Request::End { event } => {
                    host.end(&event);
                    continue;
                }
                Request::Failed { event, line, msg } => {
                    host.failed(&event, line, &msg);
                    continue;
                }
                Request::Say { id, who, text } => (id, host.say(id, &who, &text)),
                Request::Choice { id, prompt, options } => (id, host.choice(id, &prompt, &options)),
                Request::Command { id, name, args } => (id, host.command(id, &name, &args)),
            };
            match reply {
                Reply::Later => {}
                Reply::Done => runner.answer(script, id, Answer::Done)?,
                Reply::Choice(i) => runner.answer(script, id, Answer::Choice(i))?,
            }
        }
    }
    Err("el anfitrión no deja de generar solicitudes".into())
}

/// Anfitrión de pruebas: registra todo en `log` y responde según su configuración.
#[derive(Default)]
pub struct TestHost {
    /// Líneas `begin X`, `end X`, `say Quien: texto`, `choice Prompt [a|b]`, `cmd nombre arg arg`, `failed X@línea: msg`.
    pub log: Vec<String>,
    /// Respuestas de elección por orden; si se agotan, `Later`.
    pub choices: VecDeque<usize>,
    /// Si es `true`, los diálogos quedan pendientes (`Later`) y se anota su id en `pending`.
    pub manual_say: bool,
    /// Si es `true`, los comandos del juego quedan pendientes.
    pub manual_cmd: bool,
    /// Ids de solicitudes pendientes, en orden de llegada.
    pub pending: Vec<u64>,
}
impl TestHost {
    pub fn new() -> TestHost { TestHost::default() }
    fn hold(&mut self, id: u64) -> Reply {
        self.pending.push(id);
        Reply::Later
    }
}
impl EventHost for TestHost {
    fn say(&mut self, id: u64, who: &str, text: &str) -> Reply {
        self.log.push(format!("say {who}: {text}"));
        if self.manual_say { self.hold(id) } else { Reply::Done }
    }
    fn choice(&mut self, id: u64, prompt: &str, options: &[String]) -> Reply {
        self.log.push(format!("choice {prompt} [{}]", options.join("|")));
        match self.choices.pop_front() {
            Some(i) => Reply::Choice(i),
            None => self.hold(id),
        }
    }
    fn command(&mut self, id: u64, name: &str, args: &[String]) -> Reply {
        self.log.push(format!("cmd {name} {}", args.join(" ")).trim_end().to_string());
        if self.manual_cmd { self.hold(id) } else { Reply::Done }
    }
    fn begin(&mut self, e: &str) { self.log.push(format!("begin {e}")) }
    fn end(&mut self, e: &str) { self.log.push(format!("end {e}")) }
    fn failed(&mut self, e: &str, line: usize, msg: &str) { self.log.push(format!("failed {e}@{line}: {msg}")) }
}
