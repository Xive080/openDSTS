//! Partículas CPU deterministas, agnósticas de juego. Sin dependencia del renderizador: produce [`Sprite`]s agrupados en
//! [`SpriteBatch`]es que `render` dibuja como billboards.
//!
//! - [`Library`]: efectos del formato de texto `particles 1` (ver `def.rs`).
//! - [`ParticleSystem`]: instancias con [`Handle`] (lanzar, seguir una transformación, parar, matar).
//! - [`ParticleHost`]: trait mínimo para que el juego no dependa del sistema concreto.
pub mod def;
pub mod rng;
pub mod sim;

pub use def::{check, Blend, Curve, EffectDef, FrameMode, Library, Range, Shape, Space, HEADER};
pub use sim::{Handle, ParticleHost, ParticleSystem, Sprite, SpriteBatch, MAX_DT, MAX_INSTANCES, MAX_PARTICLES};
