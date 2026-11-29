//! Estado de juego agnóstico del motor: variables tipadas con espacios de nombres,
//! inventario genérico, guardado/carga en slots y extensión `Persist` para que
//! cada juego guarde su propio estado.
//!
//! Solo usa `std`. El formato de guardado es texto de línea (`#` comenta), parecido
//! al `.dmap`: `SaveData::to_string()` es la forma canónica (ida y vuelta exacta)
//! y la carga es tolerante: lo desconocido se conserva, lo corrupto da `StateError`.
pub mod inventory;
pub mod persist;
pub mod save;
pub mod store;
pub mod text;

pub use inventory::{Inventory, ItemChange};
pub use persist::{Persist, Registry};
pub use save::{write_atomic, Meta, Migrator, SaveData, SlotInfo, Slots, FORMAT_VERSION};
pub use store::{Change, Store, Value};

use std::fmt;

/// Error de estado: nombres inválidos, tipos, formato de guardado o E/S.
#[derive(Clone, Debug, PartialEq)]
pub enum StateError {
    /// Nombre de variable/objeto/sección no válido.
    InvalidName(String),
    /// Se intentó asignar un tipo distinto al fijado para la variable.
    TypeMismatch { key: String, expected: &'static str, found: &'static str },
    /// Formato corrupto; `line` empieza en 1 (0 = sin línea).
    Parse { line: usize, msg: String },
    /// El guardado es de una versión posterior a la que conoce el juego.
    FutureVersion { found: u32, max: u32 },
    /// Falla una migración o falta un paso.
    Migration(String),
    /// Error de E/S (texto del error del sistema).
    Io(String),
    /// Otro error de uso (slot inexistente, sección que no carga...).
    Other(String),
}
impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            StateError::InvalidName(n) => write!(f, "nombre no válido: {n:?}"),
            StateError::TypeMismatch { key, expected, found } => write!(f, "{key}: se esperaba {expected} y llegó {found}"),
            StateError::Parse { line: 0, msg } => write!(f, "guardado corrupto: {msg}"),
            StateError::Parse { line, msg } => write!(f, "guardado corrupto, línea {line}: {msg}"),
            StateError::FutureVersion { found, max } => write!(f, "guardado de versión {found}, este juego solo entiende hasta la {max}"),
            StateError::Migration(m) => write!(f, "migración: {m}"),
            StateError::Io(m) => write!(f, "E/S: {m}"),
            StateError::Other(m) => write!(f, "{m}"),
        }
    }
}
impl std::error::Error for StateError {}
impl From<std::io::Error> for StateError {
    fn from(e: std::io::Error) -> Self { StateError::Io(e.to_string()) }
}
/// Resultado del crate.
pub type Result<T> = std::result::Result<T, StateError>;

/// Un nombre es válido si no está vacío, usa `[A-Za-z0-9_.:-]` y no empieza ni
/// acaba en `.` ni tiene `..` (así `flags.x` se divide limpio en espacios de nombres).
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
        && !s.starts_with('.')
        && !s.ends_with('.')
        && !s.contains("..")
}
pub(crate) fn check_name(s: &str) -> Result<()> {
    if valid_name(s) { Ok(()) } else { Err(StateError::InvalidName(s.to_string())) }
}
