//! Modos de cámara: el trait [`CameraMode`] y las implementaciones incluidas.
//!
//! Cada modo es una pequeña máquina de estado que, dado el [`CameraCtx`](crate::CameraCtx) y `dt`, produce una
//! [`CameraPose`](crate::CameraPose). Los modos guardan su configuración y su estado dinámico como texto
//! `clave valor` para el guardado de partida (ver `CameraRig`).
use crate::{CameraCtx, CameraPose};
use std::any::Any;

pub mod first_person;
pub mod fixed_zone;
pub mod isometric;
pub mod orbit;
pub mod side;
pub mod third_person;

pub use first_person::FirstPerson;
pub use fixed_zone::{FixedZone, RailCamera};
pub use isometric::Isometric;
pub use orbit::Orbit;
pub use side::{Side, SideProjection};
pub use third_person::ThirdPerson;

/// Un modo de cámara.
pub trait CameraMode: Any {
    /// Avanza `dt` segundos y devuelve la pose.
    fn update(&mut self, ctx: &CameraCtx, dt: f32) -> CameraPose;
    /// Coloca el estado suavizado en su posición ideal para `ctx` (sin lag): se usa al cortar o volver de una pila.
    fn snap(&mut self, _ctx: &CameraCtx) {}
    /// Identificador estable del tipo de modo (para guardar y restaurar).
    fn kind(&self) -> &'static str;
    /// Configuración y estado como texto `clave valor`.
    fn save_text(&self) -> String;
    /// Restaura desde `save_text`; claves ausentes conservan su valor.
    fn load_text(&mut self, text: &str) -> Result<(), String>;
    /// Copia en caja (para zonas registradas).
    fn clone_box(&self) -> Box<dyn CameraMode>;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Implementa `clone_box`, `as_any` y `as_any_mut` para un tipo `Clone`.
#[macro_export]
macro_rules! mode_boilerplate {
    () => {
        fn clone_box(&self) -> Box<dyn $crate::CameraMode> { Box::new(self.clone()) }
        fn as_any(&self) -> &dyn std::any::Any { self }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any { self }
    };
}

/// Crea un modo por defecto a partir de su `kind` (los incluidos en el crate).
pub fn builtin(kind: &str) -> Option<Box<dyn CameraMode>> {
    Some(match kind {
        "third_person" => Box::new(ThirdPerson::default()),
        "first_person" => Box::new(FirstPerson::default()),
        "fixed_zone" => Box::new(FixedZone::default()),
        "rail" => Box::new(RailCamera::default()),
        "side" => Box::new(Side::default()),
        "isometric" => Box::new(Isometric::default()),
        "orbit" => Box::new(Orbit::default()),
        "path" => Box::new(crate::path::PathMode::default()),
        _ => return None,
    })
}
