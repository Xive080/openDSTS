//! Eventos de juego agnósticos del motor: un lenguaje de texto de línea (`#` comenta,
//! parecido al `.dmap`), su parser con errores por línea, un validador y un ejecutor
//! que avanza por pasos sin bloquear el bucle.
//!
//! Piezas:
//! - [`script`]: el AST (`Script`, `Event`, `Cmd`), el parser y la forma canónica
//!   (`Display`), con ida y vuelta exacta tras normalizar.
//! - [`cond`]: condiciones (`==`, `!=`, `<`, `>`, `<=`, `>=`, `y`/`o`/`no`) sobre
//!   variables de `state::Store`, contadores de `state::Inventory` y literales.
//! - [`validate`]: saltos a eventos o etiquetas inexistentes, variables sin declarar,
//!   comandos de anfitrión desconocidos y bucles sin espera.
//! - [`runner`]: la máquina de estados (`Runner::tick(dt)` devuelve [`Request`]s al
//!   anfitrión; se reanuda con `Runner::answer`). Implementa `state::Persist`, así que
//!   se guarda y restaura en mitad de un evento.
//! - [`edit`]: edición de guiones sobre el texto (renombrar, mover, comandos, disparadores, aristas)
//!   cambiando solo las líneas afectadas, y [`undo`]: pila de deshacer/rehacer a nivel de texto.
//! - [`host`]: el trait `EventHost` que implementa el juego, `drive` (bombea solicitudes
//!   contra un anfitrión) y `TestHost` para pruebas.
//! - [`reload`]: vigila la fecha de modificación de un fichero y recarga el guion sin
//!   perder los eventos en curso cuando son compatibles.
//!
//! El crate no sabe nada de ningún juego concreto: los comandos propios del juego
//! (`play`, `camera`, `spawn`...) se parsean como `Cmd::Game` y el motor solo los
//! reenvía al anfitrión.
//!
//! Solo usa `std` y el crate `state`.
pub mod camera_cmds;
pub mod cond;
pub mod edit;
pub mod fx_cmds;
pub mod host;
pub mod reload;
pub mod runner;
pub mod script;
pub mod undo;
pub mod validate;

pub use cond::{Cond, Op, Operand};
pub use host::{drive, EventHost, Reply, TestHost};
pub use reload::{reload_if_changed, Reload, Watcher};
pub use runner::{Answer, Ctx, Request, Runner};
pub use script::{Cmd, Define, Event, Instr, Meta, Script, Span, When, WhenKind};
pub use edit::{Edit, EditError, EdgeKind, RefKind, Reference};
pub use undo::UndoStack;
pub use validate::{validate, has_errors, Issue, ValidateOpts};

use std::fmt;

/// Error de lectura del guion con número de línea (empieza en 1; 0 = sin línea).
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptError {
    pub line: usize,
    pub msg: String,
}
impl ScriptError {
    pub fn new(line: usize, msg: impl Into<String>) -> ScriptError { ScriptError { line, msg: msg.into() } }
}
impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.line == 0 { write!(f, "{}", self.msg) } else { write!(f, "línea {}: {}", self.line, self.msg) }
    }
}
impl std::error::Error for ScriptError {}
impl From<state::StateError> for ScriptError {
    fn from(e: state::StateError) -> Self {
        match e {
            state::StateError::Parse { line, msg } => ScriptError { line, msg },
            e => ScriptError { line: 0, msg: e.to_string() },
        }
    }
}
