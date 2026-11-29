//! Clips de animación genéricos: pistas por junta con interpolación Step / Linear / CubicSpline (glTF).
use crate::pose::{quat_norm, slerp};
use crate::{compose, Anim, AnimError, Order, Pose};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interp {
    Step,
    Linear,
    /// Hermite de glTF: `values` guarda 3 entradas por clave `[tangente_entrada, valor, tangente_salida]`.
    Cubic,
}

/// Pista de N componentes (N=4 = cuaternión xyzw; N=3 = vector).
#[derive(Debug, Clone, PartialEq)]
pub struct Track<const N: usize> {
    pub interp: Interp,
    pub times: Vec<f32>,
    pub values: Vec<[f32; N]>,
}

impl<const N: usize> Track<N> {
    /// Valida: no vacía, tiempos finitos y estrictamente crecientes, valores finitos y longitud coherente.
    pub fn new(interp: Interp, times: Vec<f32>, values: Vec<[f32; N]>) -> Result<Self, AnimError> {
        if times.is_empty() {
            return Err(AnimError::new("pista sin claves"));
        }
        if times.iter().any(|t| !t.is_finite()) || times.windows(2).any(|w| w[1] <= w[0]) {
            return Err(AnimError::new("pista con tiempos no finitos o no crecientes"));
        }
        let want = if interp == Interp::Cubic { times.len() * 3 } else { times.len() };
        if values.len() != want {
            return Err(AnimError::new(format!("pista con {} valores, se esperaban {want}", values.len())));
        }
        if values.iter().any(|v| v.iter().any(|x| !x.is_finite())) {
            return Err(AnimError::new("pista con valores no finitos"));
        }
        Ok(Track { interp, times, values })
    }
    pub fn end_time(&self) -> f32 {
        self.times.last().copied().unwrap_or(0.0)
    }
    fn key(&self, i: usize) -> [f32; N] {
        self.values[if self.interp == Interp::Cubic { i * 3 + 1 } else { i }]
    }
    /// Valor en `t` (sujeto a los extremos).
    pub fn sample(&self, t: f32) -> [f32; N] {
        let n = self.times.len();
        if n == 1 || t <= self.times[0] || !t.is_finite() {
            return self.key(0);
        }
        if t >= self.times[n - 1] {
            return self.key(n - 1);
        }
        let i = self.times.partition_point(|&x| x <= t) - 1;
        let (t0, t1) = (self.times[i], self.times[i + 1]);
        let u = (t - t0) / (t1 - t0);
        let (a, b) = (self.key(i), self.key(i + 1));
        let r = match self.interp {
            Interp::Step => a,
            Interp::Linear if N == 4 => {
                let q = slerp([a[0], a[1], a[2], a[3]], [b[0], b[1], b[2], b[3]], u);
                std::array::from_fn(|k| q[k])
            }
            Interp::Linear => std::array::from_fn(|k| a[k] + (b[k] - a[k]) * u),
            Interp::Cubic => {
                let dt = t1 - t0;
                let (out0, in1) = (self.values[i * 3 + 2], self.values[(i + 1) * 3]);
                let (u2, u3) = (u * u, u * u * u);
                std::array::from_fn(|k| {
                    (2.0 * u3 - 3.0 * u2 + 1.0) * a[k] + (u3 - 2.0 * u2 + u) * dt * out0[k] + (-2.0 * u3 + 3.0 * u2) * b[k] + (u3 - u2) * dt * in1[k]
                })
            }
        };
        if N == 4 && self.interp == Interp::Cubic {
            let q = quat_norm([r[0], r[1], r[2], r[3]]);
            return std::array::from_fn(|k| q[k]);
        }
        r
    }
}

/// Canales de una junta (los ausentes conservan el reposo).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JointTrack {
    pub joint: usize,
    pub rot: Option<Track<4>>,
    pub trans: Option<Track<3>>,
    pub scale: Option<Track<3>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
    pub tracks: Vec<JointTrack>,
}

impl Clip {
    /// Duración = último tiempo de todas las pistas.
    pub fn new(name: &str, tracks: Vec<JointTrack>) -> Clip {
        let mut d = 0.0f32;
        for t in &tracks {
            d = d.max(t.rot.as_ref().map_or(0.0, |x| x.end_time())).max(t.trans.as_ref().map_or(0.0, |x| x.end_time())).max(t.scale.as_ref().map_or(0.0, |x| x.end_time()));
        }
        Clip { name: name.to_string(), duration: d, tracks }
    }
    /// Sobrescribe en `out` (normalmente la pose de reposo) los canales del clip en `t` segundos.
    pub fn sample_into(&self, t: f32, out: &mut [Pose]) {
        for jt in &self.tracks {
            let Some(p) = out.get_mut(jt.joint) else { continue };
            if let Some(r) = &jt.rot {
                p.quat = quat_norm(r.sample(t));
            }
            if let Some(r) = &jt.trans {
                p.trans = r.sample(t);
            }
            if let Some(r) = &jt.scale {
                p.scale = r.sample(t);
            }
        }
    }
    /// Pose de una sola junta en `t` (reposo `rest` donde el clip no tiene canal).
    pub fn sample_joint(&self, joint: usize, t: f32, rest: &Pose) -> Pose {
        let mut p = *rest;
        for jt in self.tracks.iter().filter(|x| x.joint == joint) {
            if let Some(r) = &jt.rot {
                p.quat = quat_norm(r.sample(t));
            }
            if let Some(r) = &jt.trans {
                p.trans = r.sample(t);
            }
            if let Some(r) = &jt.scale {
                p.scale = r.sample(t);
            }
        }
        p
    }
    /// Pose completa en `t` a partir de `rest`.
    pub fn sample(&self, t: f32, rest: &[Pose]) -> Vec<Pose> {
        let mut o = rest.to_vec();
        self.sample_into(t, &mut o);
        o
    }

    /// Hornea una `.anim` ('80AE', deltas sobre el reposo) a un clip con una clave por frame.
    pub fn from_anim(name: &str, a: &Anim, rest: &[Pose], order: Order) -> Result<Clip, AnimError> {
        if !(a.fps > 0.0 && a.fps.is_finite()) || a.frames == 0 || a.frames > 100_000 {
            return Err(AnimError::new("anim con fps o frames inválidos"));
        }
        let joints = a.tracks.min(rest.len());
        let times: Vec<f32> = (0..a.frames).map(|f| f as f32 / a.fps).collect();
        let mut tracks = Vec::with_capacity(joints);
        for j in 0..joints {
            let poses: Vec<Pose> = (0..a.frames)
                .map(|f| {
                    let (quat, trans, scale) = a.sample(j, f as f32);
                    compose(&rest[j], &Pose { quat, trans, scale }, order)
                })
                .collect();
            tracks.push(JointTrack {
                joint: j,
                rot: Some(Track::new(Interp::Linear, times.clone(), poses.iter().map(|p| p.quat).collect())?),
                trans: Some(Track::new(Interp::Linear, times.clone(), poses.iter().map(|p| p.trans).collect())?),
                scale: Some(Track::new(Interp::Linear, times.clone(), poses.iter().map(|p| p.scale).collect())?),
            });
        }
        Ok(Clip::new(name, tracks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t3(i: Interp, times: &[f32], v: &[[f32; 3]]) -> Track<3> {
        Track::new(i, times.to_vec(), v.to_vec()).unwrap()
    }
    #[test]
    fn lineal_step_y_extremos() {
        let l = t3(Interp::Linear, &[0.0, 2.0], &[[0.0; 3], [4.0, 0.0, 0.0]]);
        assert_eq!(l.sample(1.0)[0], 2.0);
        assert_eq!(l.sample(-5.0)[0], 0.0);
        assert_eq!(l.sample(9.0)[0], 4.0);
        assert_eq!(l.sample(f32::NAN)[0], 0.0);
        let s = t3(Interp::Step, &[0.0, 2.0], &[[0.0; 3], [4.0, 0.0, 0.0]]);
        assert_eq!(s.sample(1.9)[0], 0.0);
        assert_eq!(s.sample(2.0)[0], 4.0);
    }
    #[test]
    fn cubica_pasa_por_claves_y_usa_tangentes() {
        // claves 0 en t=0, 1 en t=1; tangentes nulas -> smoothstep (0.5 a mitad, sin overshoot)
        let z = [0.0; 3];
        let c = t3(Interp::Cubic, &[0.0, 1.0], &[z, z, z, z, [1.0, 0.0, 0.0], z]);
        assert!(c.sample(0.0)[0].abs() < 1e-6 && (c.sample(1.0)[0] - 1.0).abs() < 1e-6);
        assert!((c.sample(0.5)[0] - 0.5).abs() < 1e-6);
        assert!(c.sample(0.25)[0] < 0.25);
        // con tangente de salida positiva en la primera clave, adelanta respecto al caso nulo
        let c2 = t3(Interp::Cubic, &[0.0, 1.0], &[z, z, [4.0, 0.0, 0.0], z, [1.0, 0.0, 0.0], z]);
        assert!(c2.sample(0.25)[0] > c.sample(0.25)[0]);
    }
    #[test]
    fn cubica_cuaternion_unitario() {
        let id = [0.0, 0.0, 0.0, 1.0];
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let z = [0.0; 4];
        let c = Track::<4>::new(Interp::Cubic, vec![0.0, 1.0], vec![z, id, z, z, [0.0, 0.0, h, h], z]).unwrap();
        let q = c.sample(0.5);
        let n: f32 = q.iter().map(|x| x * x).sum();
        assert!((n - 1.0).abs() < 1e-5);
    }
    #[test]
    fn validacion() {
        assert!(Track::<3>::new(Interp::Linear, vec![], vec![]).is_err());
        assert!(Track::<3>::new(Interp::Linear, vec![0.0, 0.0], vec![[0.0; 3]; 2]).is_err());
        assert!(Track::<3>::new(Interp::Linear, vec![1.0, 0.5], vec![[0.0; 3]; 2]).is_err());
        assert!(Track::<3>::new(Interp::Linear, vec![0.0, f32::NAN], vec![[0.0; 3]; 2]).is_err());
        assert!(Track::<3>::new(Interp::Cubic, vec![0.0, 1.0], vec![[0.0; 3]; 2]).is_err());
        assert!(Track::<3>::new(Interp::Linear, vec![0.0], vec![[f32::INFINITY, 0.0, 0.0]]).is_err());
    }
    #[test]
    fn clip_duracion_y_muestreo() {
        let tr = JointTrack { joint: 1, trans: Some(t3(Interp::Linear, &[0.0, 3.0], &[[0.0; 3], [3.0, 0.0, 0.0]])), ..Default::default() };
        let oob = JointTrack { joint: 99, trans: Some(t3(Interp::Step, &[0.0], &[[1.0; 3]])), ..Default::default() };
        let c = Clip::new("x", vec![tr, oob]);
        assert_eq!(c.duration, 3.0);
        let p = c.sample(1.5, &[Pose::IDENTITY; 2]);
        assert_eq!(p[1].trans[0], 1.5);
        assert_eq!(p[0].trans, [0.0; 3]);
    }
    #[test]
    fn from_anim_rechaza_fps_cero() {
        let a = Anim { duration: 1.0, fps: 0.0, frames: 3, tracks: 1, exact: true, rot_const: vec![], trans_const: vec![], scale_const: vec![], rot_dyn: vec![], trans_dyn: vec![], scale_dyn: vec![], extra_slots: [0; 4] };
        assert!(Clip::from_anim("a", &a, &[Pose::IDENTITY], Order::RestDelta).is_err());
    }
    #[test]
    fn from_anim_hornea_deltas() {
        let a = Anim {
            duration: 1.0, fps: 2.0, frames: 3, tracks: 1, exact: true,
            rot_const: vec![], trans_const: vec![], scale_const: vec![],
            rot_dyn: vec![], trans_dyn: vec![(0, vec![(0, [0.0; 3]), (2, [2.0, 0.0, 0.0])])], scale_dyn: vec![], extra_slots: [0; 4],
        };
        let rest = [Pose { trans: [1.0, 0.0, 0.0], ..Pose::IDENTITY }];
        let c = Clip::from_anim("a", &a, &rest, Order::RestDelta).unwrap();
        assert_eq!(c.duration, 1.0);
        assert!((c.sample(0.5, &rest)[0].trans[0] - 2.0).abs() < 1e-6); // reposo 1 + delta 1 en frame 1
    }
}
