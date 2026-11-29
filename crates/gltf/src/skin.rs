//! Muestreo de animaciones y paletas de piel (CPU). Trabaja en espacio glTF:
//! no usar con escenas pasadas por `to_engine_space` si `matrices_transposed` es true.
use crate::math::{self, Mat4};
use crate::{Animation, Channel, ChannelPath, Interpolation, Scene, Skin, Trs};

fn slerp(a: [f32; 4], mut b: [f32; 4], t: f32) -> [f32; 4] {
    let mut d: f32 = (0..4).map(|i| a[i] * b[i]).sum();
    if d < 0.0 {
        d = -d;
        b = b.map(|x| -x);
    }
    let (wa, wb) = if d > 0.9995 {
        (1.0 - t, t)
    } else {
        let th = d.clamp(-1.0, 1.0).acos();
        let s = th.sin();
        (((1.0 - t) * th).sin() / s, (t * th).sin() / s)
    };
    let r: [f32; 4] = std::array::from_fn(|i| a[i] * wa + b[i] * wb);
    let n = r.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 { r.map(|x| x / n) } else { [0.0, 0.0, 0.0, 1.0] }
}

impl Channel {
    /// Valor interpolado en `t` (se sujeta a los extremos). None si el canal está vacío.
    pub fn sample(&self, t: f32) -> Option<[f32; 4]> {
        let cubic = self.interpolation == Interpolation::CubicSpline;
        let n = if cubic { self.times.len().min(self.values.len() / 3) } else { self.times.len().min(self.values.len()) };
        let val = |i: usize| if cubic { self.values[i * 3 + 1] } else { self.values[i] };
        if n == 0 {
            return None;
        }
        if t <= self.times[0] || n == 1 {
            return Some(val(0));
        }
        if t >= self.times[n - 1] {
            return Some(val(n - 1));
        }
        let i = self.times[..n].partition_point(|&x| x <= t) - 1;
        let (t0, t1) = (self.times[i], self.times[i + 1]);
        let (a, b) = (val(i), val(i + 1));
        if self.interpolation == Interpolation::Step || t1 <= t0 {
            return Some(a);
        }
        let u = (t - t0) / (t1 - t0);
        if cubic {
            // Hermite de glTF: tangentes escaladas por el intervalo de tiempo
            let dt = t1 - t0;
            let (out0, in1) = (self.values[i * 3 + 2], self.values[(i + 1) * 3]);
            let (u2, u3) = (u * u, u * u * u);
            let r: [f32; 4] = std::array::from_fn(|k| {
                (2.0 * u3 - 3.0 * u2 + 1.0) * a[k] + (u3 - 2.0 * u2 + u) * dt * out0[k] + (-2.0 * u3 + 3.0 * u2) * b[k] + (u3 - u2) * dt * in1[k]
            });
            if self.path == ChannelPath::Rotation {
                let nn = r.iter().map(|x| x * x).sum::<f32>().sqrt();
                return Some(if nn > 0.0 { r.map(|x| x / nn) } else { [0.0, 0.0, 0.0, 1.0] });
            }
            return Some(r);
        }
        Some(match self.path {
            ChannelPath::Rotation => slerp(a, b, u),
            _ => std::array::from_fn(|k| a[k] + (b[k] - a[k]) * u),
        })
    }
}

impl Animation {
    /// Tiempo con bucle en [0, duration).
    pub fn wrap_time(&self, t: f32) -> f32 {
        if self.duration > 0.0 { t.rem_euclid(self.duration) } else { 0.0 }
    }
}

/// Inversa de una matriz afín (None si es singular).
pub fn inverse_affine(m: &Mat4) -> Option<Mat4> {
    let b = [[m[0][0], m[1][0], m[2][0]], [m[0][1], m[1][1], m[2][1]], [m[0][2], m[1][2], m[2][2]]];
    let i = math::inv3(&b)?;
    let t = math::mul3v(&i, [m[3][0], m[3][1], m[3][2]]);
    let mut r = math::from_mat3(&i);
    r[3] = [-t[0], -t[1], -t[2], 1.0];
    Some(r)
}

impl Scene {
    /// TRS local de cada nodo tras aplicar la animación en `t`. Los nodos con `matrix`
    /// y sin canales devuelven None (se usa su `local`).
    pub fn animated_trs(&self, anim: Option<&Animation>, t: f32) -> Vec<Option<Trs>> {
        let mut out: Vec<Option<Trs>> = self.nodes.iter().map(|n| n.trs).collect();
        let Some(a) = anim else { return out };
        for c in &a.channels {
            let Some(v) = c.sample(t) else { continue };
            let Some(slot) = out.get_mut(c.node) else { continue };
            let trs = slot.get_or_insert(Trs { t: [0.0; 3], r: [0.0, 0.0, 0.0, 1.0], s: [1.0; 3] });
            match c.path {
                ChannelPath::Translation => trs.t = [v[0], v[1], v[2]],
                ChannelPath::Rotation => trs.r = v,
                ChannelPath::Scale => trs.s = [v[0], v[1], v[2]],
            }
        }
        out
    }

    /// Matrices de mundo de todos los nodos con la animación `anim` en `t` (None = pose de reposo).
    pub fn pose_world(&self, anim: Option<&Animation>, t: f32) -> Vec<Mat4> {
        let trs = self.animated_trs(anim, t);
        let mut world: Vec<Option<Mat4>> = vec![None; self.nodes.len()];
        fn go(s: &Scene, trs: &[Option<Trs>], world: &mut Vec<Option<Mat4>>, i: usize) -> Mat4 {
            if let Some(w) = world[i] {
                return w;
            }
            let n = &s.nodes[i];
            let local = trs[i].map_or(n.local, |x| math::from_trs(x.t, x.r, x.s));
            let w = match n.parent {
                Some(p) if p != i => math::mul(&go(s, trs, world, p), &local),
                _ => local,
            };
            world[i] = Some(w);
            w
        }
        (0..self.nodes.len()).map(|i| go(self, &trs, &mut world, i)).collect()
    }

    /// Paleta de huesos `inverse(mesh_world) * joint_world * inverse_bind` para `skin`.
    /// `mesh_node`: nodo que instancia la malla (su inversa se aplica según la especificación);
    /// pasa None si el motor ya aplica la transformación del modelo aparte.
    pub fn skin_palette(&self, skin: &Skin, world: &[Mat4], mesh_node: Option<usize>) -> Vec<Mat4> {
        let inv = mesh_node.and_then(|n| world.get(n)).and_then(inverse_affine).unwrap_or(math::IDENTITY);
        skin.joints
            .iter()
            .zip(&skin.inverse_bind)
            .map(|(&j, ibm)| math::mul(&inv, &math::mul(&world[j], ibm)))
            .collect()
    }
}
