//! Matrices 4x4 mínimas, almacenadas por columnas: `m[columna][fila]` (como glTF).

pub type Mat4 = [[f32; 4]; 4];

pub const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Producto `a * b` (aplica primero `b`).
pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut r = [[0.0; 4]; 4];
    for c in 0..4 {
        for row in 0..4 {
            r[c][row] = (0..4).map(|k| a[k][row] * b[c][k]).sum();
        }
    }
    r
}

pub fn transpose(m: &Mat4) -> Mat4 {
    let mut r = [[0.0; 4]; 4];
    for c in 0..4 {
        for row in 0..4 {
            r[row][c] = m[c][row];
        }
    }
    r
}

/// Matriz desde traslación, cuaternión (x,y,z,w) y escala.
pub fn from_trs(t: [f32; 3], q: [f32; 4], s: [f32; 3]) -> Mat4 {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let [x, y, z, w] = if n > 0.0 { [q[0] / n, q[1] / n, q[2] / n, q[3] / n] } else { [0.0, 0.0, 0.0, 1.0] };
    let c0 = [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w)];
    let c1 = [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w)];
    let c2 = [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y)];
    [
        [c0[0] * s[0], c0[1] * s[0], c0[2] * s[0], 0.0],
        [c1[0] * s[1], c1[1] * s[1], c1[2] * s[1], 0.0],
        [c2[0] * s[2], c2[1] * s[2], c2[2] * s[2], 0.0],
        [t[0], t[1], t[2], 1.0],
    ]
}

/// Transforma un punto (con traslación).
pub fn transform_point(m: &Mat4, p: [f32; 3]) -> [f32; 3] {
    let mut r = [0.0; 3];
    for (row, o) in r.iter_mut().enumerate() {
        *o = m[0][row] * p[0] + m[1][row] * p[1] + m[2][row] * p[2] + m[3][row];
    }
    r
}

/// Matriz 4x4 a partir de un bloque 3x3 `b[fila][col]` (sin traslación).
pub fn from_mat3(b: &[[f32; 3]; 3]) -> Mat4 {
    let mut m = IDENTITY;
    for r in 0..3 {
        for c in 0..3 {
            m[c][r] = b[r][c];
        }
    }
    m
}

pub fn det3(b: &[[f32; 3]; 3]) -> f32 {
    b[0][0] * (b[1][1] * b[2][2] - b[1][2] * b[2][1]) - b[0][1] * (b[1][0] * b[2][2] - b[1][2] * b[2][0])
        + b[0][2] * (b[1][0] * b[2][1] - b[1][1] * b[2][0])
}

/// Inversa 3x3 (None si es singular).
pub fn inv3(b: &[[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let d = det3(b);
    if d.abs() < 1e-12 {
        return None;
    }
    let i = 1.0 / d;
    Some([
        [(b[1][1] * b[2][2] - b[1][2] * b[2][1]) * i, (b[0][2] * b[2][1] - b[0][1] * b[2][2]) * i, (b[0][1] * b[1][2] - b[0][2] * b[1][1]) * i],
        [(b[1][2] * b[2][0] - b[1][0] * b[2][2]) * i, (b[0][0] * b[2][2] - b[0][2] * b[2][0]) * i, (b[0][2] * b[1][0] - b[0][0] * b[1][2]) * i],
        [(b[1][0] * b[2][1] - b[1][1] * b[2][0]) * i, (b[0][1] * b[2][0] - b[0][0] * b[2][1]) * i, (b[0][0] * b[1][1] - b[0][1] * b[1][0]) * i],
    ])
}

pub fn mul3v(b: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| b[r][0] * v[0] + b[r][1] * v[1] + b[r][2] * v[2])
}
