//! Contexto que el juego entrega a la cámara cada fotograma y el trait de colisión de cámara.
use glam::Vec3;

/// Trazado de rayos contra la geometría del mundo, para que la cámara no atraviese paredes.
/// El motor lo implementa sobre `collide`; aquí solo se define la interfaz.
pub trait CameraCollider {
    /// Distancia (>= 0) del primer impacto del rayo `origin + dir * t`, `t` en `[0, max]`; `dir` unitaria.
    fn raycast(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<f32>;
}
/// Colisionador vacío: nunca hay impacto.
pub struct NoCollider;
impl CameraCollider for NoCollider {
    fn raycast(&self, _o: Vec3, _d: Vec3, _m: f32) -> Option<f32> { None }
}

/// Estado del objetivo (normalmente el jugador) y entradas de apuntado en este fotograma.
#[derive(Clone, Copy)]
pub struct CameraCtx<'a> {
    /// Posición de los pies del objetivo.
    pub target_pos: Vec3,
    /// Hacia dónde mira el objetivo (horizontal, no necesariamente unitario).
    pub target_forward: Vec3,
    /// Velocidad del objetivo (m/s).
    pub target_velocity: Vec3,
    /// Altura de la cápsula del objetivo (m).
    pub target_height: f32,
    /// Apuntado deseado de la cámara (rad): lo integra el juego con el ratón/mando.
    pub aim_yaw: f32,
    pub aim_pitch: f32,
    /// Tiempo de juego acumulado (s), para efectos periódicos.
    pub time: f32,
    pub collider: &'a dyn CameraCollider,
}
impl<'a> CameraCtx<'a> {
    /// Contexto mínimo: objetivo quieto en `pos`, mirando a -Z, 1.8 m de alto, sin colisión.
    pub fn at(pos: Vec3, collider: &'a dyn CameraCollider) -> CameraCtx<'a> {
        CameraCtx { target_pos: pos, target_forward: -Vec3::Z, target_velocity: Vec3::ZERO, target_height: 1.8, aim_yaw: 0.0, aim_pitch: 0.0, time: 0.0, collider }
    }
    /// Velocidad horizontal (m/s).
    pub fn speed(&self) -> f32 { Vec3::new(self.target_velocity.x, 0.0, self.target_velocity.z).length() }
}
