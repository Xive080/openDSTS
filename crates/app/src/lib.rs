//! Lógica de juego sin ventana ni GPU (para probarla en tests y en modo headless) y guiones de entrada.
pub mod game;
pub mod script;
#[cfg(feature = "events")]
pub mod events_glue;
