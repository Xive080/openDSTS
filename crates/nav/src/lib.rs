//! Navegacion agnostica de juego.
//!
//! * [`NavGrid`]: rejilla en el plano XZ con altura y coste por celda; consultas de punto navegable mas cercano y linea de vision.
//! * [`Pathfinder`]: A* con costes, ajuste de extremos, ruta parcial opcional y suavizado ("string pulling").
//! * [`Agent`]: seguidor de ruta determinista (velocidad, aceleracion, llegada); [`Crowd`]: grupo con evitacion.
//! * Formato de texto `navmesh 1` ([`NavGrid::to_text`] / [`NavGrid::from_text`]).
//! * Bake: trait [`Solids`] (sin dependencias); con la feature `world` (por defecto) desde `.dmap` ([`bake_dmap`]);
//!   con `collide`, desde una `collide::TriMesh`.
pub mod agent;
pub mod bake;
pub mod crowd;
pub mod error;
pub mod format;
pub mod grid;
pub mod path;
#[cfg(feature = "collide")]
pub mod collide_adapter;
#[cfg(feature = "world")]
pub mod world_bake;

pub use agent::{Agent, AgentParams, AgentState};
pub use bake::{bake, BakeParams, Shape, ShapeSolids, Solids};
pub use crowd::{AvoidParams, Crowd};
pub use error::{NavError, PathError};
pub use grid::{NavGrid, BLOCKED};
pub use path::{smooth, Path, PathOpts, Pathfinder};
#[cfg(feature = "world")]
pub use world_bake::{bake_dmap, bake_world, world_solids};
