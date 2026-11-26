//! Conversión del espacio glTF (Y arriba, mano derecha, metros) al del motor.
use crate::math::{self, Mat4};
use crate::Scene;

/// Cambio de ejes configurable. Por defecto es la identidad (sin cambios).
///
/// `basis[fila][col]` se aplica como `v' = scale * basis * v` a posiciones y
/// traslaciones; normales/tangentes usan solo `basis`. Debe ser una matriz de
/// permutación con signos (det ±1); si det < 0 (cambio de mano) se invierte el
/// winding y el signo `w` de las tangentes. Las matrices se conjugan:
/// `W' = C W C⁻¹`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisConvention {
    pub basis: [[f32; 3]; 3],
    /// Escala uniforme de unidades (p. ej. 100.0 para centímetros).
    pub scale: f32,
    /// Invierte V de las UV (`v' = 1 - v`), para APIs con origen UV abajo.
    pub flip_v: bool,
    /// Transpone las matrices de salida (por columnas -> por filas, `m[fila][col]`).
    pub transpose_matrices: bool,
}

impl Default for AxisConvention {
    fn default() -> Self {
        Self::identity()
    }
}

impl AxisConvention {
    pub fn identity() -> Self {
        AxisConvention { basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], scale: 1.0, flip_v: false, transpose_matrices: false }
    }
    /// Y arriba -> Z arriba, mano derecha: (x,y,z) -> (x,-z,y).
    pub fn z_up_right_handed() -> Self {
        AxisConvention { basis: [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], ..Self::identity() }
    }
    /// Mano izquierda invirtiendo Z: (x,y,z) -> (x,y,-z), conserva Y arriba.
    pub fn y_up_left_handed() -> Self {
        AxisConvention { basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]], ..Self::identity() }
    }
    fn det(&self) -> f32 {
        math::det3(&self.basis)
    }
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 { [v[0] / l, v[1] / l, v[2] / l] } else { v }
}

/// Convierte la escena al espacio del motor (nueva copia). Con la convención
/// identidad el resultado es igual a la entrada.
pub fn to_engine_space(scene: &Scene, c: &AxisConvention) -> Scene {
    let mut s = scene.clone();
    let det = c.det();
    let flip = det < 0.0;
    let sc = c.scale;
    let mut cm = c.basis;
    cm.iter_mut().flatten().for_each(|x| *x *= sc);
    let c4 = math::from_mat3(&cm);
    let c4i = math::inv3(&cm).map(|i| math::from_mat3(&i)).unwrap_or(math::IDENTITY);
    let conj = |m: &Mat4| math::mul(&math::mul(&c4, m), &c4i);
    let pos = |p: [f32; 3]| math::mul3v(&cm, p);
    let dir = |n: [f32; 3]| normalize(math::mul3v(&c.basis, n));
    // Escala por ejes: permutación de |basis|.
    let abs_scale = |v: [f32; 3]| {
        let b = c.basis;
        [0, 1, 2].map(|r| (0..3).map(|k| b[r][k].abs() * v[k]).sum::<f32>())
    };
    // Cuaternión: parte vectorial es pseudovector (factor extra det).
    let rot = |q: [f32; 4]| {
        let v = math::mul3v(&c.basis, [q[0], q[1], q[2]]);
        [v[0] * det, v[1] * det, v[2] * det, q[3]]
    };

    for m in &mut s.meshes {
        for p in &mut m.primitives {
            p.positions.iter_mut().for_each(|v| *v = pos(*v));
            p.normals.iter_mut().for_each(|v| *v = dir(*v));
            for t in &mut p.tangents {
                let d = dir([t[0], t[1], t[2]]);
                *t = [d[0], d[1], d[2], if flip { -t[3] } else { t[3] }];
            }
            if c.flip_v {
                p.uv0.iter_mut().for_each(|uv| uv[1] = 1.0 - uv[1]);
            }
            if flip {
                p.indices.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
            }
        }
    }
    for n in &mut s.nodes {
        n.local = conj(&n.local);
        n.world = conj(&n.world);
        if let Some(t) = &mut n.trs {
            t.t = pos(t.t);
            t.r = rot(t.r);
            t.s = abs_scale(t.s);
        }
    }
    for sk in &mut s.skins {
        sk.inverse_bind.iter_mut().for_each(|m| *m = conj(m));
    }
    for a in &mut s.animations {
        for ch in &mut a.channels {
            for v in &mut ch.values {
                *v = match ch.path {
                    crate::ChannelPath::Translation => {
                        let p = pos([v[0], v[1], v[2]]);
                        [p[0], p[1], p[2], 0.0]
                    }
                    crate::ChannelPath::Rotation => rot(*v),
                    crate::ChannelPath::Scale => {
                        let p = abs_scale([v[0], v[1], v[2]]);
                        [p[0], p[1], p[2], 0.0]
                    }
                };
            }
        }
    }
    if c.transpose_matrices {
        for n in &mut s.nodes {
            n.local = math::transpose(&n.local);
            n.world = math::transpose(&n.world);
        }
        for sk in &mut s.skins {
            sk.inverse_bind.iter_mut().for_each(|m| *m = math::transpose(m));
        }
        s.matrices_transposed = !s.matrices_transposed;
    }
    s
}
