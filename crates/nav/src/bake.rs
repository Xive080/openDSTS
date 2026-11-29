//! Bake: de solidos (cajas, esferas o mallas) a una [`NavGrid`].
//!
//! El nucleo solo conoce el trait [`Solids`]: intervalos verticales de material solido sobre una columna (x, z).
//! Cada celda toma como suelo la cara superior mas baja con altura libre suficiente (`agent_height`); sin suelo queda
//! bloqueada. Despues se bloquean las celdas a menos de `agent_radius` de un obstaculo (vacio o lado alto de un
//! desnivel mayor que `max_step`).
use crate::error::NavError;
use crate::grid::{NavGrid, BLOCKED};

/// Fuente de geometria solida.
pub trait Solids {
    /// Caja envolvente (min, max) de todo lo solido, si hay algo.
    fn bounds(&self) -> Option<([f32; 3], [f32; 3])>;
    /// Intervalos `(y_min, y_max)` de solido en la columna (x, z); se anaden a `out` (sin orden ni fusion previa).
    fn spans(&self, x: f32, z: f32, out: &mut Vec<(f32, f32)>);
}

/// Parametros del bake.
#[derive(Clone, Copy, Debug)]
pub struct BakeParams {
    /// Lado de celda (m).
    pub cell: f32,
    /// Altura libre que necesita el agente.
    pub agent_height: f32,
    /// Radio del agente: margen respecto a obstaculos.
    pub agent_radius: f32,
    /// Escalon maximo.
    pub max_step: f32,
    /// Margen anadido alrededor de la geometria cuando no se da `region`.
    pub pad: f32,
    /// Region (min x, min z, max x, max z); por defecto, los limites de los solidos mas `pad`.
    pub region: Option<[f32; 4]>,
    /// Las zonas navegables conectadas con menos de este area (m2) se descartan: son cimas de cajas, repisas y
    /// otras islas inalcanzables caminando. 0 = conservar todo.
    pub min_region_area: f32,
}
impl Default for BakeParams {
    fn default() -> Self {
        BakeParams { cell: 0.5, agent_height: 1.8, agent_radius: 0.35, max_step: 0.4, pad: 0.0, region: None, min_region_area: 6.0 }
    }
}

/// Hornea la rejilla.
pub fn bake(solids: &dyn Solids, p: &BakeParams) -> Result<NavGrid, NavError> {
    for (n, v) in [("cell", p.cell), ("agent_height", p.agent_height), ("agent_radius", p.agent_radius), ("max_step", p.max_step), ("pad", p.pad), ("min_region_area", p.min_region_area)] {
        if !v.is_finite() || v < 0.0 {
            return Err(NavError::Invalid(format!("parametro '{n}' no valido: {v}")));
        }
    }
    if p.cell < 0.01 {
        return Err(NavError::Invalid("cell debe ser >= 0.01".into()));
    }
    let region = match p.region {
        Some(r) => r,
        None => {
            let (lo, hi) = solids.bounds().ok_or_else(|| NavError::Invalid("no hay geometria solida que hornear".into()))?;
            [lo[0] - p.pad, lo[2] - p.pad, hi[0] + p.pad, hi[2] + p.pad]
        }
    };
    if !region.iter().all(|v| v.is_finite()) || region[2] <= region[0] || region[3] <= region[1] {
        return Err(NavError::Invalid("region vacia o no finita".into()));
    }
    let wf = ((region[2] - region[0]) / p.cell).ceil();
    let hf = ((region[3] - region[1]) / p.cell).ceil();
    if wf * hf > crate::grid::MAX_CELLS as f32 {
        return Err(NavError::Invalid(format!("la region daria {wf}x{hf} celdas (maximo {}); sube 'cell'", crate::grid::MAX_CELLS)));
    }
    let (w, h) = (wf as usize, hf as usize);
    let mut g = NavGrid::new(w, h, p.cell, [region[0], region[1]])?;
    g.max_step = p.max_step;
    let mut spans: Vec<(f32, f32)> = Vec::new();
    let mut void = vec![false; w * h];
    for j in 0..h {
        for i in 0..w {
            let c = g.center(i, j);
            spans.clear();
            solids.spans(c[0], c[1], &mut spans);
            spans.retain(|s| s.0.is_finite() && s.1.is_finite() && s.1 >= s.0);
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            // fusion
            let mut merged: Vec<(f32, f32)> = Vec::with_capacity(spans.len());
            for s in &spans {
                match merged.last_mut() {
                    Some(l) if s.0 <= l.1 + 1e-3 => l.1 = l.1.max(s.1),
                    _ => merged.push(*s),
                }
            }
            let mut floor = None;
            for (k, m) in merged.iter().enumerate() {
                let ceil = merged.get(k + 1).map_or(f32::INFINITY, |n| n.0);
                if ceil - m.1 >= p.agent_height {
                    floor = Some(m.1);
                    break;
                }
            }
            match floor {
                Some(y) => g.set_height(i, j, y),
                None => {
                    g.set_blocked(i, j, true);
                    void[j * w + i] = true;
                }
            }
        }
    }
    // obstaculos: vacio y lado alto de los desniveles
    let mut obstacle = void;
    {
        let (wt, ht) = g.raw();
        let (wt, ht) = (wt.to_vec(), ht.to_vec());
        for j in 0..h {
            for i in 0..w {
                let k = j * w + i;
                if wt[k] == BLOCKED {
                    continue;
                }
                'n: for dj in -1i32..=1 {
                    for di in -1i32..=1 {
                        let (ni, nj) = (i as i32 + di, j as i32 + dj);
                        if (di == 0 && dj == 0) || ni < 0 || nj < 0 || ni as usize >= w || nj as usize >= h {
                            continue;
                        }
                        let nk = nj as usize * w + ni as usize;
                        if wt[nk] != BLOCKED && ht[k] - ht[nk] > p.max_step {
                            obstacle[k] = true;
                            break 'n;
                        }
                    }
                }
            }
        }
    }
    let r = p.agent_radius / p.cell;
    let ri = r.ceil() as i32;
    let mut offs = Vec::new();
    for dj in -ri..=ri {
        for di in -ri..=ri {
            if ((di * di + dj * dj) as f32) <= r * r + 1e-4 {
                offs.push((di, dj));
            }
        }
    }
    let mut blocked_now = vec![false; w * h];
    for j in 0..h {
        for i in 0..w {
            if !obstacle[j * w + i] {
                continue;
            }
            for &(di, dj) in &offs {
                let (ni, nj) = (i as i32 + di, j as i32 + dj);
                if ni >= 0 && nj >= 0 && (ni as usize) < w && (nj as usize) < h {
                    blocked_now[nj as usize * w + ni as usize] = true;
                }
            }
        }
    }
    for j in 0..h {
        for i in 0..w {
            if blocked_now[j * w + i] {
                g.set_blocked(i, j, true);
            }
        }
    }
    prune_small_regions(&mut g, p.min_region_area);
    Ok(g)
}

/// Bloquea las regiones conectadas (8 vecinos, con `can_step`) de area menor que `min_area` m2.
pub fn prune_small_regions(g: &mut NavGrid, min_area: f32) {
    if min_area <= 0.0 {
        return;
    }
    let (w, h) = (g.width(), g.height_cells());
    let min_cells = (min_area / (g.cell_size() * g.cell_size())).ceil() as usize;
    let mut seen = vec![false; w * h];
    let mut stack = Vec::new();
    let mut region = Vec::new();
    for j in 0..h {
        for i in 0..w {
            if seen[j * w + i] || !g.walkable(i, j) {
                continue;
            }
            region.clear();
            stack.push((i, j));
            seen[j * w + i] = true;
            while let Some((ci, cj)) = stack.pop() {
                region.push((ci, cj));
                for dj in -1i32..=1 {
                    for di in -1i32..=1 {
                        let (ni, nj) = (ci as i32 + di, cj as i32 + dj);
                        if (di == 0 && dj == 0) || ni < 0 || nj < 0 || ni as usize >= w || nj as usize >= h {
                            continue;
                        }
                        let (ni, nj) = (ni as usize, nj as usize);
                        if !seen[nj * w + ni] && g.can_step((ci, cj), (ni, nj)) {
                            seen[nj * w + ni] = true;
                            stack.push((ni, nj));
                        }
                    }
                }
            }
            if region.len() < min_cells {
                for &(ri, rj) in &region {
                    g.set_blocked(ri, rj, true);
                }
            }
        }
    }
}

/// Solidos descritos como cajas orientadas y esferas en espacio mundo (para pruebas y para adaptadores).
#[derive(Clone, Debug, Default)]
pub struct ShapeSolids {
    pub shapes: Vec<Shape>,
}

/// Forma solida.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// Caja: matriz mundo->local afin (columnas, 16 valores) y semiextensiones locales. Ver [`Shape::obb`].
    Obb { inv: [f32; 16], half: [f32; 3], lo: [f32; 3], hi: [f32; 3] },
    Sphere { c: [f32; 3], r: f32 },
}

impl Shape {
    /// Caja alineada a los ejes con centro y semiextensiones.
    pub fn aabb(c: [f32; 3], half: [f32; 3]) -> Shape {
        let mut inv = [0.0f32; 16];
        inv[0] = 1.0;
        inv[5] = 1.0;
        inv[10] = 1.0;
        inv[15] = 1.0;
        inv[12] = -c[0];
        inv[13] = -c[1];
        inv[14] = -c[2];
        Shape::Obb { inv, half, lo: [c[0] - half[0], c[1] - half[1], c[2] - half[2]], hi: [c[0] + half[0], c[1] + half[1], c[2] + half[2]] }
    }
    /// Caja orientada: `inv` es la matriz mundo->local por columnas; `lo`/`hi` su caja envolvente en mundo.
    pub fn obb(inv: [f32; 16], half: [f32; 3], lo: [f32; 3], hi: [f32; 3]) -> Shape {
        Shape::Obb { inv, half, lo, hi }
    }
    /// Intervalo vertical (min, max) que la forma ocupa en la columna (x, z).
    pub fn span(&self, x: f32, z: f32) -> Option<(f32, f32)> {
        match *self {
            Shape::Sphere { c, r } => {
                let d2 = (x - c[0]).powi(2) + (z - c[2]).powi(2);
                let h2 = r * r - d2;
                (h2 > 0.0).then(|| (c[1] - h2.sqrt(), c[1] + h2.sqrt()))
            }
            Shape::Obb { inv, half, lo, hi } => {
                if x < lo[0] || x > hi[0] || z < lo[2] || z > hi[2] {
                    return None;
                }
                // local(y) = p0 + y * d, con p0 = inv * (x, 0, z) y d = columna Y de inv
                let m = |r: usize, c: usize| inv[c * 4 + r];
                let (mut t0, mut t1) = (lo[1], hi[1]);
                for a in 0..3 {
                    let p0 = m(a, 0) * x + m(a, 2) * z + m(a, 3);
                    let d = m(a, 1);
                    if d.abs() < 1e-9 {
                        if p0.abs() > half[a] {
                            return None;
                        }
                    } else {
                        let (mut u0, mut u1) = ((-half[a] - p0) / d, (half[a] - p0) / d);
                        if u0 > u1 {
                            std::mem::swap(&mut u0, &mut u1);
                        }
                        t0 = t0.max(u0);
                        t1 = t1.min(u1);
                        if t0 > t1 {
                            return None;
                        }
                    }
                }
                (t1 > t0).then_some((t0, t1))
            }
        }
    }
    fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        match *self {
            Shape::Obb { lo, hi, .. } => (lo, hi),
            Shape::Sphere { c, r } => ([c[0] - r, c[1] - r, c[2] - r], [c[0] + r, c[1] + r, c[2] + r]),
        }
    }
}

impl Solids for ShapeSolids {
    fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut it = self.shapes.iter().map(|s| s.bounds());
        let first = it.next()?;
        Some(it.fold(first, |(lo, hi), (l, h)| ([lo[0].min(l[0]), lo[1].min(l[1]), lo[2].min(l[2])], [hi[0].max(h[0]), hi[1].max(h[1]), hi[2].max(h[2])])))
    }
    fn spans(&self, x: f32, z: f32, out: &mut Vec<(f32, f32)>) {
        out.extend(self.shapes.iter().filter_map(|s| s.span(x, z)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor_room() -> ShapeSolids {
        let mut s = ShapeSolids::default();
        s.shapes.push(Shape::aabb([0.0, -0.5, 0.0], [10.0, 0.5, 10.0])); // suelo, cara superior y=0
        s.shapes.push(Shape::aabb([0.0, 1.5, 0.0], [0.5, 1.5, 5.0])); // pared 1 x 3 x 10
        s
    }
    #[test]
    fn bake_basico_pared_y_margen() {
        let g = bake(&floor_room(), &BakeParams { cell: 0.5, agent_radius: 0.5, ..Default::default() }).unwrap();
        assert!(g.is_walkable_at(-5.0, 0.0));
        assert!(!g.is_walkable_at(0.0, 0.0), "sobre la pared");
        assert!(!g.is_walkable_at(0.9, 0.0), "dentro del margen del radio");
        assert!(g.is_walkable_at(2.0, 0.0));
        assert!(g.is_walkable_at(0.0, 8.0), "pasa por el extremo");
        assert!(g.ground_at(-5.0, 0.0).unwrap().abs() < 1e-4);
    }
    #[test]
    fn escalon_bajo_si_alto_no() {
        let mut s = floor_room();
        s.shapes.push(Shape::aabb([5.0, 0.15, 5.0], [1.0, 0.15, 1.0])); // escalon de 0.3
        s.shapes.push(Shape::aabb([-5.0, 0.5, -5.0], [1.0, 0.5, 1.0])); // bloque de 1.0
        let g = bake(&s, &BakeParams { agent_radius: 0.1, ..Default::default() }).unwrap();
        assert!((g.ground_at(5.0, 5.0).unwrap() - 0.3).abs() < 1e-4);
        assert!(!g.is_walkable_at(-5.0, -5.0), "la cima del bloque es una isla y se descarta");
        assert!(!g.is_walkable_at(-4.25, -5.0), "borde alto bloqueado");
        assert!(g.is_walkable_at(-3.75, -5.0));
        let g2 = bake(&s, &BakeParams { agent_radius: 0.1, min_region_area: 0.0, ..Default::default() }).unwrap();
        assert!(g2.is_walkable_at(-5.0, -5.0), "sin poda la cima queda");
    }
    #[test]
    fn techo_bajo_bloquea_y_alto_no() {
        let mut s = ShapeSolids::default();
        s.shapes.push(Shape::aabb([0.0, -0.5, 0.0], [5.0, 0.5, 5.0]));
        s.shapes.push(Shape::aabb([-2.0, 1.5, 0.0], [1.0, 0.1, 1.0])); // techo a 1.4..1.6 -> libre 1.4 < 1.8
        s.shapes.push(Shape::aabb([2.0, 2.6, 0.0], [1.0, 0.1, 1.0])); // libre 2.5
        let g = bake(&s, &BakeParams { agent_radius: 0.0, ..Default::default() }).unwrap();
        assert!(!g.is_walkable_at(-2.0, 0.0));
        assert!(g.is_walkable_at(2.0, 0.0));
    }
    #[test]
    fn caja_rotada_45_grados() {
        // matriz mundo->local de una rotacion de 45 grados sobre Y y centro en el origen
        let (c, s) = (std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2);
        // local = Ry(-45) * p ; por columnas
        let inv = [c, 0.0, s, 0.0, 0.0, 1.0, 0.0, 0.0, -s, 0.0, c, 0.0, 0.0, 0.0, 0.0, 1.0];
        let r = (2.0f32).sqrt() * 2.0;
        let shape = Shape::obb(inv, [2.0, 1.0, 0.25], [-r, -1.0, -r], [r, 1.0, r]);
        assert!(shape.span(0.0, 0.0).is_some());
        // el eje largo (2 m) queda a lo largo de la diagonal x=z (o x=-z): un punto en una diagonal dentro y el de la otra fuera
        let a = shape.span(1.0, 1.0).is_some();
        let b = shape.span(1.0, -1.0).is_some();
        assert!(a != b, "solo una diagonal es larga: {a} {b}");
        assert!(shape.span(2.0, 0.0).is_none());
    }
    #[test]
    fn esfera_da_intervalo_circular() {
        let s = Shape::Sphere { c: [0.0, 1.0, 0.0], r: 1.0 };
        assert_eq!(s.span(0.0, 0.0), Some((0.0, 2.0)));
        assert!(s.span(1.0, 0.0).is_none());
    }
    #[test]
    fn rechaza_parametros_y_regiones() {
        let s = floor_room();
        assert!(bake(&s, &BakeParams { cell: 0.0, ..Default::default() }).is_err());
        assert!(bake(&s, &BakeParams { cell: f32::NAN, ..Default::default() }).is_err());
        assert!(bake(&s, &BakeParams { agent_radius: -1.0, ..Default::default() }).is_err());
        assert!(bake(&ShapeSolids::default(), &BakeParams::default()).is_err());
        assert!(bake(&s, &BakeParams { region: Some([1.0, 1.0, 1.0, 5.0]), ..Default::default() }).is_err());
        assert!(bake(&s, &BakeParams { region: Some([0.0, 0.0, 1e9, 1e9]), ..Default::default() }).is_err());
        assert!(bake(&s, &BakeParams { region: Some([f32::NAN, 0.0, 1.0, 1.0]), ..Default::default() }).is_err());
    }
    #[test]
    fn region_explicita_y_vacio_bloqueado() {
        let g = bake(&floor_room(), &BakeParams { region: Some([-15.0, -15.0, 15.0, 15.0]), agent_radius: 0.0, ..Default::default() }).unwrap();
        assert!(!g.is_walkable_at(-12.0, 0.0), "fuera del suelo = vacio");
        assert!(g.is_walkable_at(-5.0, 0.0));
    }
    #[test]
    fn bake_y_ruta_integrados() {
        use crate::path::{PathOpts, Pathfinder};
        let g = bake(&floor_room(), &BakeParams::default()).unwrap();
        let p = Pathfinder::new().find(&g, [-5.0, 0.0, 0.0], [5.0, 0.0, 0.0], &PathOpts::default()).unwrap();
        assert!(p.points.iter().any(|q| q[2].abs() > 5.0), "rodea la pared por el extremo");
    }
}
