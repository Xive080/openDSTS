//! Matemática de skinning: mundo de reposo/animado por la jerarquía del 60SE y paleta
//! `paleta[j] = M · W_anim_j · inv(W_rest_j)` (3x4 fila-mayor, vector columna).

use anim::Pose;
use glam::{Mat4, Quat, Vec3};

/// Matriz 3x4 fila-mayor: 12 floats (3 filas de 4).
pub type Mat3x4 = [f32; 12];

pub const IDENTITY_3X4: Mat3x4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.];

/// Matriz local T·R·S de una pose.
pub fn pose_matrix(p: &Pose) -> Mat4 {
    let q = Quat::from_xyzw(p.quat[0], p.quat[1], p.quat[2], p.quat[3]);
    let q = if q.length_squared() > 0.0 { q.normalize() } else { Quat::IDENTITY };
    Mat4::from_scale_rotation_translation(Vec3::from(p.scale), q, Vec3::from(p.trans))
}

/// Mundo acumulado de cada junta: W = W_padre · local. Un padre inválido o un ciclo se tratan como raíz.
pub fn world_matrices(poses: &[Pose], parents: &[Option<u16>]) -> Vec<Mat4> {
    let local: Vec<Mat4> = poses.iter().map(pose_matrix).collect();
    let mut world: Vec<Option<Mat4>> = vec![None; poses.len()];
    for i in 0..poses.len() {
        // Cadena de ancestros hasta uno ya resuelto (con tope de profundidad contra ciclos).
        let mut chain = vec![i];
        let mut cur = i;
        while world[cur].is_none() && chain.len() <= poses.len() {
            match parents.get(cur).copied().flatten() {
                Some(p) if (p as usize) < poses.len() && !chain.contains(&(p as usize)) => {
                    cur = p as usize;
                    chain.push(cur);
                }
                _ => break,
            }
        }
        for &j in chain.iter().rev() {
            if world[j].is_some() {
                continue;
            }
            let par = parents.get(j).copied().flatten().and_then(|p| world.get(p as usize).copied().flatten());
            world[j] = Some(par.map_or(local[j], |pw| pw * local[j]));
        }
    }
    world.into_iter().map(|w| w.unwrap_or(Mat4::IDENTITY)).collect()
}

/// Paleta por junta: M · W_anim_j · inv(W_rest_j).
pub fn joint_palette(m: Mat4, world_anim: &[Mat4], world_rest: &[Mat4]) -> Vec<Mat4> {
    world_anim.iter().zip(world_rest).map(|(a, r)| m * *a * r.inverse()).collect()
}

/// Convierte a 3x4 fila-mayor (las 3 primeras filas de la matriz).
pub fn to_3x4(m: &Mat4) -> Mat3x4 {
    let c = m.to_cols_array_2d(); // c[col][fila]
    let mut o = [0.0; 12];
    for r in 0..3 {
        for k in 0..4 {
            o[r * 4 + k] = c[k][r];
        }
    }
    o
}

/// Aplica una 3x4 a un punto.
pub fn transform_point(m: &Mat3x4, p: [f32; 3]) -> [f32; 3] {
    let row = |r: usize| m[r * 4] * p[0] + m[r * 4 + 1] * p[1] + m[r * 4 + 2] * p[2] + m[r * 4 + 3];
    [row(0), row(1), row(2)]
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pose(t: [f32; 3], q: [f32; 4]) -> Pose {
        Pose { quat: q, trans: t, scale: [1.0; 3] }
    }
    #[test]
    fn jerarquia_acumula() {
        // raíz trasladada +X 1; hija +Y 2 -> mundo hija = (1,2,0)
        let w = world_matrices(&[pose([1., 0., 0.], [0., 0., 0., 1.]), pose([0., 2., 0.], [0., 0., 0., 1.])], &[None, Some(0)]);
        assert!((w[1].transform_point3(Vec3::ZERO) - Vec3::new(1., 2., 0.)).length() < 1e-6);
    }
    #[test]
    fn rotacion_del_padre_afecta_hijo() {
        let s = std::f32::consts::FRAC_1_SQRT_2; // 90 grados en Z
        let w = world_matrices(&[pose([0.; 3], [0., 0., s, s]), pose([1., 0., 0.], [0., 0., 0., 1.])], &[None, Some(0)]);
        assert!((w[1].transform_point3(Vec3::ZERO) - Vec3::new(0., 1., 0.)).length() < 1e-5);
    }
    #[test]
    fn hijo_antes_que_padre_y_ciclos() {
        let ps = [pose([0., 1., 0.], [0., 0., 0., 1.]), pose([1., 0., 0.], [0., 0., 0., 1.])];
        let w = world_matrices(&ps, &[Some(1), None]);
        assert!((w[0].transform_point3(Vec3::ZERO) - Vec3::new(1., 1., 0.)).length() < 1e-6);
        let _ = world_matrices(&ps, &[Some(1), Some(0)]); // no debe colgarse
    }
    #[test]
    fn paleta_en_reposo_es_identidad() {
        let ps = [pose([1., 2., 3.], [0., 0., 0., 1.]), pose([0., 1., 0.], [0.0, 0.3826834, 0., 0.9238795])];
        let w = world_matrices(&ps, &[None, Some(0)]);
        for p in joint_palette(Mat4::IDENTITY, &w, &w) {
            assert!(p.abs_diff_eq(Mat4::IDENTITY, 1e-5));
        }
    }
    #[test]
    fn paleta_con_traslacion_animada_y_3x4() {
        let rest = [pose([0.; 3], [0., 0., 0., 1.])];
        let anim = [pose([5., 0., 0.], [0., 0., 0., 1.])];
        let p = joint_palette(Mat4::IDENTITY, &world_matrices(&anim, &[None]), &world_matrices(&rest, &[None]));
        let m = to_3x4(&p[0]);
        assert_eq!(transform_point(&m, [1., 2., 3.]), [6., 2., 3.]);
        assert_eq!(m[3], 5.0); // traslación en la 4ª columna de la fila 0
    }
}
