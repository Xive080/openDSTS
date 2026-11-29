//! Pesos de mezcla por parámetro: 1D (interpolación entre las dos claves vecinas) y 2D (bandas de gradiente).

/// Pesos (índice, peso) para `p` sobre claves ascendentes; fuera de rango se sujeta al extremo.
pub fn weights_1d(keys: &[f32], p: f32) -> Vec<(usize, f32)> {
    let n = keys.len();
    if n == 0 {
        return vec![];
    }
    if n == 1 || !(p > keys[0]) {
        return vec![(0, 1.0)];
    }
    if p >= keys[n - 1] {
        return vec![(n - 1, 1.0)];
    }
    let i = keys.partition_point(|&k| k <= p) - 1;
    let u = (p - keys[i]) / (keys[i + 1] - keys[i]);
    vec![(i, 1.0 - u), (i + 1, u)]
}

/// Pesos para un punto 2D por bandas de gradiente (Johansen): w_i = min_j clamp(1 - (p-pi)·(pj-pi)/|pj-pi|², 0, 1),
/// normalizados. Sobre un punto de muestra pesa 1 solo ese punto. Devuelve un peso por punto (suman 1).
pub fn weights_2d(points: &[[f32; 2]], p: [f32; 2]) -> Vec<f32> {
    let n = points.len();
    if n == 0 {
        return vec![];
    }
    let mut w = vec![1.0f32; n];
    for i in 0..n {
        let pi = points[i];
        let v = [p[0] - pi[0], p[1] - pi[1]];
        for j in 0..n {
            if i == j {
                continue;
            }
            let d = [points[j][0] - pi[0], points[j][1] - pi[1]];
            let dd = d[0] * d[0] + d[1] * d[1];
            if dd < 1e-12 {
                continue; // puntos coincidentes: el primero gana por orden, el resto queda sin peso abajo
            }
            let h = (1.0 - (v[0] * d[0] + v[1] * d[1]) / dd).clamp(0.0, 1.0);
            w[i] = w[i].min(h);
        }
    }
    // duplicados exactos: solo el primero conserva peso
    for i in 0..n {
        if points[..i].iter().any(|q| (q[0] - points[i][0]).abs() < 1e-6 && (q[1] - points[i][1]).abs() < 1e-6) {
            w[i] = 0.0;
        }
    }
    let s: f32 = w.iter().sum();
    if s > 1e-9 && s.is_finite() {
        return w.iter().map(|x| x / s).collect();
    }
    // sin cobertura (no debería ocurrir): el más cercano
    let near = (0..n).min_by(|&a, &b| dist2(points[a], p).total_cmp(&dist2(points[b], p))).unwrap_or(0);
    (0..n).map(|i| if i == near { 1.0 } else { 0.0 }).collect()
}

fn dist2(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uno_d() {
        let k = [0.0, 1.0, 3.0];
        assert_eq!(weights_1d(&k, -1.0), vec![(0, 1.0)]);
        assert_eq!(weights_1d(&k, 0.0), vec![(0, 1.0)]);
        assert_eq!(weights_1d(&k, 9.0), vec![(2, 1.0)]);
        let w = weights_1d(&k, 2.0);
        assert_eq!(w[0].0, 1);
        assert!((w[0].1 - 0.5).abs() < 1e-6 && (w[1].1 - 0.5).abs() < 1e-6);
        assert_eq!(weights_1d(&[5.0], 1.0), vec![(0, 1.0)]);
        assert!(weights_1d(&[], 1.0).is_empty());
        assert_eq!(weights_1d(&k, f32::NAN)[0].0, 0);
    }
    #[test]
    fn dos_d_en_muestra_y_suma_uno() {
        let pts = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];
        let w = weights_2d(&pts, [1.0, 0.0]);
        assert!((w[1] - 1.0).abs() < 1e-5, "{w:?}");
        for p in [[0.3, 0.2], [-0.7, 0.4], [0.0, 0.0], [5.0, 5.0]] {
            let w = weights_2d(&pts, p);
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5 && w.iter().all(|x| *x >= 0.0), "{p:?} {w:?}");
        }
        let c = weights_2d(&pts, [0.0, 0.0]);
        assert!((c[0] - 1.0).abs() < 1e-5);
    }
    #[test]
    fn dos_d_entre_dos_puntos_es_lineal() {
        let w = weights_2d(&[[0.0, 0.0], [2.0, 0.0]], [0.5, 0.0]);
        assert!((w[0] - 0.75).abs() < 1e-5 && (w[1] - 0.25).abs() < 1e-5, "{w:?}");
    }
    #[test]
    fn dos_d_duplicados_y_vacio() {
        let w = weights_2d(&[[1.0, 1.0], [1.0, 1.0]], [1.0, 1.0]);
        assert_eq!(w, vec![1.0, 0.0]);
        assert!(weights_2d(&[], [0.0; 2]).is_empty());
        let w = weights_2d(&[[0.0; 2]], [3.0, 3.0]);
        assert_eq!(w, vec![1.0]);
    }
}
