//! Matemática de poses para mezcla: lerp/slerp, mezcla ponderada, capas con máscara y aditivas.
use crate::{quat_mul, Pose, Quat, Vec3};

pub fn quat_dot(a: Quat, b: Quat) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}
pub fn quat_conj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}
/// Normaliza; un cuaternión nulo o no finito pasa a identidad.
pub fn quat_norm(q: Quat) -> Quat {
    let n = quat_dot(q, q).sqrt();
    if n > 1e-12 && n.is_finite() { q.map(|x| x / n) } else { [0.0, 0.0, 0.0, 1.0] }
}
/// Inversa de un cuaternión unitario (la conjugada, normalizada por seguridad).
pub fn quat_inv(q: Quat) -> Quat {
    quat_norm(quat_conj(q))
}
/// Interpolación esférica por el camino corto.
pub fn slerp(a: Quat, mut b: Quat, t: f32) -> Quat {
    let mut d = quat_dot(a, b);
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
    quat_norm(std::array::from_fn(|i| a[i] * wa + b[i] * wb))
}
pub fn lerp3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// Mezcla de dos poses: `w` = 0 da `a`, 1 da `b`.
pub fn lerp_pose(a: &Pose, b: &Pose, w: f32) -> Pose {
    Pose { quat: slerp(a.quat, b.quat, w), trans: lerp3(a.trans, b.trans, w), scale: lerp3(a.scale, b.scale, w) }
}

/// Mezcla ponderada de N esqueletos (los pesos se normalizan; sin peso positivo devuelve el primero). Los
/// cuaterniones se acumulan alineados al primero con mayor peso (nlerp ponderado).
pub fn blend_many(items: &[(f32, &[Pose])]) -> Vec<Pose> {
    let n = items.iter().map(|i| i.1.len()).min().unwrap_or(0);
    let total: f32 = items.iter().map(|i| i.0.max(0.0)).sum();
    if items.is_empty() {
        return vec![];
    }
    if !(total > 1e-9) {
        return items[0].1[..n].to_vec();
    }
    let mut out = Vec::with_capacity(n);
    for j in 0..n {
        let pivot = items.iter().filter(|i| i.0 > 0.0).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(items[0].1[j].quat, |i| i.1[j].quat);
        let (mut q, mut t, mut s) = ([0.0f32; 4], [0.0f32; 3], [0.0f32; 3]);
        for (w, p) in items {
            let w = w.max(0.0) / total;
            let pj = &p[j];
            let sign = if quat_dot(pivot, pj.quat) < 0.0 { -1.0 } else { 1.0 };
            for k in 0..4 {
                q[k] += pj.quat[k] * w * sign;
            }
            for k in 0..3 {
                t[k] += pj.trans[k] * w;
                s[k] += pj.scale[k] * w;
            }
        }
        out.push(Pose { quat: quat_norm(q), trans: t, scale: s });
    }
    out
}

/// Capa de reemplazo: `base = lerp(base, layer, weight * mask[j])`. `mask` None = todos los huesos a 1.
pub fn apply_override(base: &mut [Pose], layer: &[Pose], weight: f32, mask: Option<&[f32]>) {
    for (j, (b, l)) in base.iter_mut().zip(layer).enumerate() {
        let w = (weight * mask.map_or(1.0, |m| m.get(j).copied().unwrap_or(0.0))).clamp(0.0, 1.0);
        if w > 0.0 {
            *b = lerp_pose(b, l, w);
        }
    }
}

/// Capa aditiva: suma a `base` la diferencia `cur - reference` (rotación por la derecha: `base · (inv(ref) · cur)`).
pub fn apply_additive(base: &mut [Pose], cur: &[Pose], reference: &[Pose], weight: f32, mask: Option<&[f32]>) {
    for (j, b) in base.iter_mut().enumerate() {
        let (Some(c), Some(r)) = (cur.get(j), reference.get(j)) else { continue };
        let w = (weight * mask.map_or(1.0, |m| m.get(j).copied().unwrap_or(0.0))).clamp(0.0, 1.0);
        if w <= 0.0 {
            continue;
        }
        let d = quat_mul(quat_inv(r.quat), c.quat);
        b.quat = quat_norm(quat_mul(b.quat, slerp([0.0, 0.0, 0.0, 1.0], d, w)));
        for k in 0..3 {
            b.trans[k] += (c.trans[k] - r.trans[k]) * w;
            let ratio = if r.scale[k].abs() > 1e-9 { c.scale[k] / r.scale[k] } else { 1.0 };
            b.scale[k] *= 1.0 + (ratio - 1.0) * w;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
    fn rz90() -> Pose {
        Pose { quat: [0.0, 0.0, H, H], ..Pose::IDENTITY }
    }
    fn close(a: Quat, b: Quat) -> bool {
        quat_dot(a, b).abs() > 1.0 - 1e-5
    }

    #[test]
    fn slerp_extremos_y_mitad() {
        let a = Pose::IDENTITY.quat;
        assert!(close(slerp(a, rz90().quat, 0.0), a));
        assert!(close(slerp(a, rz90().quat, 1.0), rz90().quat));
        let m = slerp(a, rz90().quat, 0.5);
        let c = (std::f32::consts::FRAC_PI_8).sin();
        assert!((m[2] - c).abs() < 1e-5, "{m:?}");
    }
    #[test]
    fn slerp_camino_corto() {
        let m = slerp([0.0, 0.0, 0.0, 1.0], [0.0, 0.0, -H, -H], 0.5); // -q = misma rotación
        assert!(m[3] > 0.9, "{m:?}");
    }
    #[test]
    fn quat_nulo_da_identidad() {
        assert_eq!(quat_norm([0.0; 4]), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(quat_norm([f32::NAN, 0.0, 0.0, 1.0]), [0.0, 0.0, 0.0, 1.0]);
    }
    #[test]
    fn blend_many_normaliza_pesos() {
        let a = vec![Pose::IDENTITY];
        let b = vec![Pose { trans: [2.0, 0.0, 0.0], ..Pose::IDENTITY }];
        let r = blend_many(&[(3.0, &a), (1.0, &b)]);
        assert!((r[0].trans[0] - 0.5).abs() < 1e-6);
        let r = blend_many(&[(0.0, &a), (0.0, &b)]);
        assert_eq!(r[0].trans, [0.0; 3]);
        assert!(blend_many(&[]).is_empty());
    }
    #[test]
    fn blend_many_alinea_signos() {
        let a = vec![Pose { quat: [0.0, 0.0, H, H], ..Pose::IDENTITY }];
        let b = vec![Pose { quat: [0.0, 0.0, -H, -H], ..Pose::IDENTITY }];
        let r = blend_many(&[(0.5, &a), (0.5, &b)]);
        assert!(close(r[0].quat, a[0].quat));
    }
    #[test]
    fn override_con_mascara() {
        let mut base = vec![Pose::IDENTITY; 2];
        let layer = vec![Pose { trans: [1.0, 0.0, 0.0], ..Pose::IDENTITY }; 2];
        apply_override(&mut base, &layer, 1.0, Some(&[1.0, 0.0]));
        assert_eq!(base[0].trans[0], 1.0);
        assert_eq!(base[1].trans[0], 0.0);
        apply_override(&mut base, &layer, 0.5, None);
        assert!((base[1].trans[0] - 0.5).abs() < 1e-6);
    }
    #[test]
    fn aditiva_suma_diferencia() {
        let mut base = vec![Pose { trans: [1.0, 0.0, 0.0], quat: rz90().quat, ..Pose::IDENTITY }];
        let reference = vec![Pose { trans: [0.0, 1.0, 0.0], ..Pose::IDENTITY }];
        let cur = vec![Pose { trans: [0.0, 3.0, 0.0], quat: rz90().quat, scale: [2.0; 3] }];
        apply_additive(&mut base, &cur, &reference, 1.0, None);
        assert_eq!(base[0].trans, [1.0, 2.0, 0.0]);
        assert!(close(base[0].quat, quat_mul(rz90().quat, rz90().quat)));
        assert_eq!(base[0].scale, [2.0; 3]);
        // peso 0 no cambia nada
        let before = base[0];
        apply_additive(&mut base, &cur, &reference, 0.0, None);
        assert_eq!(base[0], before);
    }
    #[test]
    fn aditiva_con_referencia_igual_es_neutra() {
        let mut base = vec![rz90()];
        let cur = vec![Pose { trans: [5.0, 0.0, 0.0], ..Pose::IDENTITY }];
        apply_additive(&mut base, &cur, &cur.clone(), 1.0, None);
        assert!(close(base[0].quat, rz90().quat));
        assert_eq!((base[0].trans, base[0].scale), ([0.0; 3], [1.0; 3]));
    }
}
