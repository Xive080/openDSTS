//! Sistema de cámaras agnóstico de juego.
//!
//! Piezas:
//! * [`CameraMode`]: trait de un modo de cámara (`update(ctx, dt) -> CameraPose`). Modos incluidos en [`modes`]:
//!   tercera persona, primera persona, zona fija (y carril), lateral 2.5D, isométrica/táctica y órbita libre.
//! * [`CameraRig`]: modo actual + modo siguiente con transiciones, cola de peticiones, cortes y pila push/pop,
//!   más [`Effects`] aditivos (temblor, golpe de FOV, balanceo, alabeo, mirar a un punto).
//! * [`CameraPath`]/[`PathPlayer`]: rutas de cinemática con Catmull-Rom, velocidad, pausa, bucle y eventos.
//! * Estado guardable: `CameraRig` implementa `state::Persist`.
//!
//! El crate no depende de colisión ni de ningún juego: la geometría entra por [`CameraCollider`] y el jugador
//! por [`CameraCtx`]. Convención: Y arriba; yaw 0 mira hacia -Z; yaw crece girando a la izquierda
//! (dirección de mirada = `(-sin yaw, 0, -cos yaw)`), pitch positivo mira hacia arriba.
pub mod ctx;
pub mod effects;
pub mod kv;
pub mod math;
pub mod modes;
pub mod path;
pub mod pose;
pub mod rig;

pub use ctx::{CameraCollider, CameraCtx, NoCollider};
pub use effects::{Effects, LookAt, Punch, Shake};
pub use modes::{CameraMode, FirstPerson, FixedZone, Isometric, Orbit, RailCamera, Side, SideProjection, ThirdPerson};
pub use path::{CameraPath, Key, PathEvent, PathMode, PathPlayer};
pub use pose::CameraPose;
pub use rig::{CameraRig, Curve, Interp, TransitionSpec};
