//! Utilidades matemáticas puras: amortiguación independiente de la tasa de fotogramas, ángulos,
//! curvas y ruido determinista.
use glam::Vec3;
use std::f32::consts::{PI, TAU};

/// Factor de amortiguación exponencial para una constante de tiempo `tau` (s): `1 - e^(-dt/tau)`.
/// Con `tau <= 0` devuelve 1 (sin retardo). Es independiente de la tasa de fotogramas.
pub fn damp(dt: f32, tau: f32) -> f32 {
    if tau <= 1e-6 { 1.0 } else { 1.0 - (-dt.max(0.0) / tau).exp() }
}
/// Acerca `cur` a `target` con constante de tiempo `tau`.
pub fn damp_f(cur: f32, target: f32, dt: f32, tau: f32) -> f32 {
    cur + (target - cur) * damp(dt, tau)
}
/// Como [`damp_f`] para vectores.
pub fn damp_v(cur: Vec3, target: Vec3, dt: f32, tau: f32) -> Vec3 {
    cur + (target - cur) * damp(dt, tau)
}
/// Como [`damp_f`] para ángulos (camino corto).
pub fn damp_angle(cur: f32, target: f32, dt: f32, tau: f32) -> f32 {
    cur + wrap_angle(target - cur) * damp(dt, tau)
}
/// Envuelve un ángulo a `(-PI, PI]`.
pub fn wrap_angle(a: f32) -> f32 {
    let mut r = (a + PI).rem_euclid(TAU) - PI;
    if r <= -PI { r += TAU; }
    r
}
/// `smoothstep` clásico en `[0,1]`.
pub fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Dirección de mirada para (yaw, pitch).
pub fn dir_from_yaw_pitch(yaw: f32, pitch: f32) -> Vec3 {
    Vec3::new(-yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos())
}
/// Inversa de [`dir_from_yaw_pitch`] (la dirección no necesita estar normalizada).
pub fn yaw_pitch_from_dir(d: Vec3) -> (f32, f32) {
    let d = d.normalize_or_zero();
    ((-d.x).atan2(-d.z), d.y.clamp(-1.0, 1.0).asin())
}
/// Ruido de valor determinista en `[-1, 1]` para el entero `i` y la semilla `seed`.
pub fn hash_noise(i: i32, seed: u32) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9E37_79B1) ^ seed.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x as f32 / u32::MAX as f32) * 2.0 - 1.0
}
/// Ruido suave (interpolación coseno entre valores de rejilla) en `[-1, 1]`; `t` en unidades de rejilla.
pub fn smooth_noise(t: f32, seed: u32) -> f32 {
    let i = t.floor();
    let f = t - i;
    let u = (1.0 - (f * PI).cos()) * 0.5;
    let (a, b) = (hash_noise(i as i32, seed), hash_noise(i as i32 + 1, seed));
    a + (b - a) * u
}
/// Punto más cercano a `p` de la poligonal `pts` (con al menos 1 punto). Devuelve `(punto, parámetro)`
/// donde el parámetro es `índice_segmento + fracción`.
pub fn closest_on_polyline(pts: &[Vec3], p: Vec3) -> (Vec3, f32) {
    if pts.len() == 1 { return (pts[0], 0.0); }
    let mut best = (pts[0], 0.0, f32::MAX);
    for i in 0..pts.len() - 1 {
        let (a, b) = (pts[i], pts[i + 1]);
        let ab = b - a;
        let l2 = ab.length_squared();
        let u = if l2 > 1e-12 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
        let q = a + ab * u;
        let d = q.distance_squared(p);
        if d < best.2 { best = (q, i as f32 + u, d); }
    }
    (best.0, best.1)
}
/// Punto de la poligonal en el parámetro `s` (índice_segmento + fracción).
pub fn point_on_polyline(pts: &[Vec3], s: f32) -> Vec3 {
    if pts.len() == 1 { return pts[0]; }
    let s = s.clamp(0.0, (pts.len() - 1) as f32);
    let i = (s.floor() as usize).min(pts.len() - 2);
    pts[i].lerp(pts[i + 1], s - i as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn damp_independiente_de_la_tasa() {
        let (mut a, mut b) = (0.0, 0.0);
        for _ in 0..60 { a = damp_f(a, 1.0, 1.0 / 60.0, 0.3); }
        for _ in 0..30 { b = damp_f(b, 1.0, 1.0 / 30.0, 0.3); }
        assert!((a - b).abs() < 1e-5, "{a} {b}");
        assert_eq!(damp(0.1, 0.0), 1.0);
    }
    #[test]
    fn angulos() {
        assert!((wrap_angle(3.0 * PI) - PI).abs() < 1e-5);
        assert!(wrap_angle(damp_angle(3.0, -3.0, 1.0, 0.0) + 3.0).abs() < 1e-5);
        assert!(damp_angle(3.0, -3.0, 0.1, 1.0) > 3.0, "toma el camino corto (cruza PI)");
        let (y, p) = yaw_pitch_from_dir(dir_from_yaw_pitch(0.7, 0.3));
        assert!((y - 0.7).abs() < 1e-5 && (p - 0.3).abs() < 1e-5);
    }
    #[test]
    fn ruido_determinista_y_acotado() {
        assert_eq!(smooth_noise(3.3, 7), smooth_noise(3.3, 7));
        for k in 0..200 { assert!(smooth_noise(k as f32 * 0.37, 1).abs() <= 1.0); }
    }
    #[test]
    fn poligonal() {
        let pts = [Vec3::ZERO, Vec3::X * 10.0, Vec3::new(10.0, 0.0, 10.0)];
        let (q, s) = closest_on_polyline(&pts, Vec3::new(4.0, 3.0, 1.0));
        assert!((q - Vec3::new(4.0, 0.0, 0.0)).length() < 1e-5 && (s - 0.4).abs() < 1e-5);
        assert!((point_on_polyline(&pts, 1.5) - Vec3::new(10.0, 0.0, 5.0)).length() < 1e-5);
    }
}
