//! Lógica de juego sin ventana ni GPU (para probarla en tests y en modo headless) y guiones de entrada.
pub mod cam_glue;
pub mod game;
pub mod interact;
pub mod script;
#[cfg(feature = "events")]
pub mod events_glue;
#[cfg(feature = "events")]
pub mod ui_glue;
#[cfg(feature = "audio")]
pub mod audio_glue;
pub mod fx_glue;
#[cfg(all(feature = "settings", feature = "events"))]
pub mod options_glue;
