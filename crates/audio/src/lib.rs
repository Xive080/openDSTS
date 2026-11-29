//! Motor de audio agnostico de juego, en Rust puro y testeable sin dispositivo de sonido.
//!
//! Capas: `bus` (jerarquia de volumenes y fundidos), `source` (muestras y streaming con
//! bucle), `wav` (decodificador/escritor WAV), `spatial` (audio 3D, funciones puras),
//! `mixer` (voces y render por bloques a f32 estereo), `engine` (API de alto nivel por
//! ids de texto), `backend` (Null y WavFile), `ring` (cola entre hilos para un dispositivo), `device` (cpal, feature `device`),
//! `commands` (comandos de eventos de audio) y `save` (estado guardable con `state::Persist`).
//!
//! Todo el render es determinista: mismo estado y mismas ordenes dan los mismos bytes.
pub mod backend;
pub mod bus;
pub mod commands;
#[cfg(feature = "device")]
pub mod device;
pub mod engine;
pub mod mixer;
#[cfg(feature = "ogg")]
pub mod ogg;
pub mod ring;
pub mod save;
pub mod source;
pub mod spatial;
pub mod wav;

pub use backend::{pump, AudioBackend, NullBackend, WavFileBackend, WavFormat};
pub use commands::{AudioCommands, AudioHost};
pub use ring::RingQueue;
pub use bus::{BusId, Buses, Ramp, MASTER};
pub use engine::{AudioEngine, PlayOpts};
pub use mixer::{Mixer, VoiceHandle};
pub use save::AudioSave;
pub use source::{LoopPoints, MemorySource, Sound, SoundData, Source, StreamFactory};
pub use spatial::{DistanceModel, DistanceParams, Listener, SpatialResult};

/// Error del crate.
#[derive(Debug)]
pub enum AudioError {
    /// Fallo de entrada/salida.
    Io(std::io::Error),
    /// Formato de archivo no valido o no soportado.
    Format(String),
    /// Id de sonido o bus desconocido o repetido.
    Id(String),
}
impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AudioError::Io(e) => write!(f, "audio: error de E/S: {e}"),
            AudioError::Format(s) => write!(f, "audio: formato: {s}"),
            AudioError::Id(s) => write!(f, "audio: id: {s}"),
        }
    }
}
impl std::error::Error for AudioError {}
impl From<std::io::Error> for AudioError {
    fn from(e: std::io::Error) -> Self {
        AudioError::Io(e)
    }
}
/// Resultado del crate.
pub type Result<T> = std::result::Result<T, AudioError>;
