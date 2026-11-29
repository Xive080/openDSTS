//! Audio posicional 3D con funciones puras: atenuacion por distancia (lineal, inversa,
//! exponencial), panoramica estereo segun el oyente, filtro paso bajo por distancia y
//! efecto Doppler opcional. Sistema de coordenadas: +Y arriba; el oyente mira a `forward`.
//!
//! Panoramica: -1 = izquierda, 0 = centro, 1 = derecha.

/// Modelo de atenuacion por distancia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistanceModel {
    /// Sin atenuacion.
    None,
    /// Cae linealmente de `min` a `max`.
    Linear,
    /// `min / (min + rolloff * (d - min))`.
    Inverse,
    /// `(d / min) ^ -rolloff`.
    Exponential,
}

/// Parametros de distancia de una fuente 3D.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DistanceParams {
    /// Modelo.
    pub model: DistanceModel,
    /// Distancia hasta la que no hay atenuacion.
    pub min: f32,
    /// Distancia maxima (la atenuacion se detiene; en Linear llega a 0).
    pub max: f32,
    /// Factor de caida.
    pub rolloff: f32,
    /// Corte del paso bajo (Hz) cerca (`min`).
    pub lowpass_near_hz: f32,
    /// Corte del paso bajo (Hz) lejos (`max`).
    pub lowpass_far_hz: f32,
}
impl Default for DistanceParams {
    fn default() -> Self {
        DistanceParams { model: DistanceModel::Inverse, min: 1.0, max: 50.0, rolloff: 1.0, lowpass_near_hz: 22000.0, lowpass_far_hz: 2500.0 }
    }
}

/// Oyente: posicion, orientacion y velocidad (para Doppler).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    /// Posicion.
    pub position: [f32; 3],
    /// Hacia donde mira.
    pub forward: [f32; 3],
    /// Arriba.
    pub up: [f32; 3],
    /// Velocidad.
    pub velocity: [f32; 3],
}
impl Default for Listener {
    fn default() -> Self {
        Listener { position: [0.0; 3], forward: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0], velocity: [0.0; 3] }
    }
}

/// Resultado del calculo para una fuente.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialResult {
    /// Ganancia 0..1.
    pub gain: f32,
    /// Panoramica -1..1.
    pub pan: f32,
    /// Corte del paso bajo en Hz.
    pub cutoff_hz: f32,
    /// Factor de tono por Doppler (1 = sin cambio).
    pub pitch_factor: f32,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// Ganancia por distancia segun el modelo.
pub fn attenuation(p: &DistanceParams, dist: f32) -> f32 {
    let min = p.min.max(1e-6);
    let max = p.max.max(min);
    let d = dist.clamp(min, max);
    let g = match p.model {
        DistanceModel::None => 1.0,
        DistanceModel::Linear => {
            if max <= min {
                1.0
            } else {
                1.0 - p.rolloff * (d - min) / (max - min)
            }
        }
        DistanceModel::Inverse => min / (min + p.rolloff * (d - min)),
        DistanceModel::Exponential => (d / min).powf(-p.rolloff),
    };
    g.clamp(0.0, 1.0)
}

/// Panoramica de una fuente respecto al oyente (proyeccion sobre su eje derecho).
pub fn pan(l: &Listener, src: [f32; 3]) -> f32 {
    let f = l.forward;
    let right = cross(f, l.up);
    let rl = len(right);
    let d = sub(src, l.position);
    let dl = len(d);
    if rl < 1e-9 || dl < 1e-6 {
        return 0.0;
    }
    (dot(d, right) / (rl * dl)).clamp(-1.0, 1.0)
}

/// Ganancias (izquierda, derecha) de la ley de panoramica lineal: el centro es 1.0 en ambos.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    (1.0 - p.max(0.0), 1.0 + p.min(0.0))
}

/// Corte del paso bajo segun distancia (interpolacion lineal de `near` a `far`).
pub fn lowpass_cutoff(p: &DistanceParams, dist: f32) -> f32 {
    let min = p.min.max(1e-6);
    let max = p.max.max(min);
    let t = if max > min { ((dist - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
    p.lowpass_near_hz + (p.lowpass_far_hz - p.lowpass_near_hz) * t
}

/// Coeficiente de un filtro de un polo para un corte; 1.0 = sin filtrar.
pub fn lowpass_coeff(cutoff_hz: f32, sample_rate: u32) -> f32 {
    let sr = sample_rate as f32;
    if cutoff_hz >= 0.45 * sr {
        1.0
    } else {
        1.0 - (-std::f32::consts::TAU * cutoff_hz.max(1.0) / sr).exp()
    }
}

/// Factor de tono por Doppler. `speed_of_sound` en unidades/s; `scale` multiplica el efecto.
pub fn doppler(l: &Listener, src: [f32; 3], src_vel: [f32; 3], speed_of_sound: f32, scale: f32) -> f32 {
    let d = sub(src, l.position);
    let dl = len(d);
    if dl < 1e-6 || scale <= 0.0 {
        return 1.0;
    }
    let u = [d[0] / dl, d[1] / dl, d[2] / dl];
    let c = speed_of_sound.max(1.0);
    let lim = c * 0.95;
    // vr: el oyente se acerca a la fuente; vs: la fuente se aleja del oyente.
    let vr = (dot(l.velocity, u) * scale).clamp(-lim, lim);
    let vs = (dot(src_vel, u) * scale).clamp(-lim, lim);
    (c + vr) / (c + vs)
}

/// Calculo completo para una fuente puntual.
pub fn compute(l: &Listener, p: &DistanceParams, src: [f32; 3], src_vel: [f32; 3], doppler_scale: f32) -> SpatialResult {
    let dist = len(sub(src, l.position));
    SpatialResult {
        gain: attenuation(p, dist),
        pan: pan(l, src),
        cutoff_hz: lowpass_cutoff(p, dist),
        pitch_factor: doppler(l, src, src_vel, 343.0, doppler_scale),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(model: DistanceModel) -> DistanceParams {
        DistanceParams { model, min: 1.0, max: 11.0, rolloff: 1.0, ..Default::default() }
    }
    #[test]
    fn attenuation_models() {
        assert_eq!(attenuation(&p(DistanceModel::Linear), 0.5), 1.0);
        assert!((attenuation(&p(DistanceModel::Linear), 6.0) - 0.5).abs() < 1e-6);
        assert_eq!(attenuation(&p(DistanceModel::Linear), 99.0), 0.0);
        assert!((attenuation(&p(DistanceModel::Inverse), 3.0) - 1.0 / 3.0).abs() < 1e-6);
        assert!((attenuation(&p(DistanceModel::Exponential), 4.0) - 0.25).abs() < 1e-6);
        assert_eq!(attenuation(&p(DistanceModel::None), 9.0), 1.0);
    }
    #[test]
    fn pan_left_right_center() {
        let l = Listener::default();
        assert!((pan(&l, [5.0, 0.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!((pan(&l, [-5.0, 0.0, 0.0]) + 1.0).abs() < 1e-6);
        assert!(pan(&l, [0.0, 0.0, -5.0]).abs() < 1e-6);
        assert_eq!(pan_gains(0.0), (1.0, 1.0));
        assert_eq!(pan_gains(1.0), (0.0, 1.0));
        assert_eq!(pan_gains(-0.5), (1.0, 0.5));
        // Girado 90 grados a la izquierda (mira a -X): lo que esta en -Z queda a la derecha.
        let l2 = Listener { forward: [-1.0, 0.0, 0.0], ..Default::default() };
        assert!((pan(&l2, [0.0, 0.0, -5.0]) - 1.0).abs() < 1e-6);
    }
    #[test]
    fn lowpass_goes_down_with_distance() {
        let q = DistanceParams::default();
        assert_eq!(lowpass_cutoff(&q, 1.0), q.lowpass_near_hz);
        assert_eq!(lowpass_cutoff(&q, 500.0), q.lowpass_far_hz);
        assert_eq!(lowpass_coeff(30000.0, 48000), 1.0);
        assert!(lowpass_coeff(500.0, 48000) < 0.1);
    }
    #[test]
    fn doppler_approach_raises_pitch() {
        let l = Listener::default();
        assert!(doppler(&l, [0.0, 0.0, -10.0], [0.0, 0.0, 30.0], 343.0, 1.0) > 1.0);
        assert!(doppler(&l, [0.0, 0.0, -10.0], [0.0, 0.0, -30.0], 343.0, 1.0) < 1.0);
        assert_eq!(doppler(&l, [0.0, 0.0, -10.0], [0.0; 3], 343.0, 1.0), 1.0);
        assert_eq!(doppler(&l, [0.0, 0.0, -10.0], [0.0, 0.0, 30.0], 343.0, 0.0), 1.0);
    }
}
