//! Crate `viewer`: base común de los visores del motor (modelos, mapas y guiones de eventos).
//!
//! * [`cli`]: línea de órdenes (`viewer FICHERO [banderas]`; el modo sale de la extensión).
//! * [`camera`]: cámara orbital y libre, encuadre por AABB (funciones puras). Los visores usan además el crate `camera`
//!   (importado como `engine_camera`): zonas de cámara de los mapas (`map::cam`) y vistas de modelos (`model::cam`).
//! * [`input`]: entrada de un fotograma y guion `--script` (teclas, ratón, rueda, clic).
//! * [`panel`]: panel lateral de modo inmediato sobre el crate `ui` (pestañas, casillas, deslizadores, listas, botones).
//! * [`viewer`]: trait [`viewer::Viewer`] (cámara inicial, `camera_hint`, peticiones de cámara, recarga con renderizador),
//!   [`viewer::Frame`], registro por extensión y `--tab` por nombre o número.
//! * [`shell`]: estado común (cámara + panel + rejilla/ejes + inspector F3) y bucles headless y de ventana.
//! * [`model`], [`map`], [`events`]: visores concretos (`model` cuelga `model::pose`, `model::stats` y `model::synth`, ficheros `model_*.rs`).
//!
//! El dibujo de líneas/cajas/ejes/esferas/flechas/rejilla vive en `render::debug_draw`.

pub mod camera;
pub mod cli;
pub mod events;
pub mod input;
pub mod map;
pub mod model;
pub mod panel;
pub mod shell;
pub mod viewer;
