//! Colisión y movimiento básicos. Usa `world::math::Vec3` (sin ciclos: `world` no depende de `collide`).
pub mod controller;
pub mod heightmap;
pub mod instances;
pub mod mesh;
pub mod shapes;

pub use controller::{Controller, ControllerParams};
pub use heightmap::Heightmap;
pub use instances::{CollisionWorld, InstanceHit, InstancedColliders};
pub use mesh::{Hit, TriMesh, TriSource};
pub use shapes::{Aabb, Capsule, Ray, Sphere};
pub use world::math::Vec3;
