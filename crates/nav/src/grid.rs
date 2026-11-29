//! Rejilla navegable en el plano XZ con altura por celda y coste por celda.
//!
//! Cada celda guarda un peso (`0..=9` = coste extra, multiplicador `1 + peso`; [`BLOCKED`] = intransitable) y la altura Y
//! de su superficie. Dos celdas vecinas solo se comunican si la diferencia de altura es <= `max_step`.
use crate::error::NavError;

/// Peso de una celda intransitable.
pub const BLOCKED: u8 = 255;
/// Maximo de celdas (evita reservas absurdas con archivos corruptos).
pub const MAX_CELLS: usize = 16_000_000;

/// Rejilla de navegacion.
#[derive(Clone, Debug, PartialEq)]
pub struct NavGrid {
    pub name: String,
    origin: [f32; 2],
    cell: f32,
    w: usize,
    h: usize,
    /// Desnivel maximo entre celdas vecinas conectadas.
    pub max_step: f32,
    weight: Vec<u8>,
    height: Vec<f32>,
}

impl NavGrid {
    /// Rejilla `w x h` de celdas de lado `cell` con la esquina minima en `origin` (x, z), todo navegable a altura 0.
    pub fn new(w: usize, h: usize, cell: f32, origin: [f32; 2]) -> Result<NavGrid, NavError> {
        if w == 0 || h == 0 {
            return Err(NavError::Invalid("la rejilla necesita al menos 1x1 celdas".into()));
        }
        if w.checked_mul(h).map_or(true, |n| n > MAX_CELLS) {
            return Err(NavError::Invalid(format!("rejilla {w}x{h} supera el maximo de {MAX_CELLS} celdas")));
        }
        if !(cell.is_finite() && cell > 1e-4) {
            return Err(NavError::Invalid(format!("tamano de celda {cell} no valido")));
        }
        if !origin.iter().all(|v| v.is_finite()) {
            return Err(NavError::Invalid("origen no finito".into()));
        }
        Ok(NavGrid { name: String::new(), origin, cell, w, h, max_step: 0.4, weight: vec![0; w * h], height: vec![0.0; w * h] })
    }
    pub fn width(&self) -> usize {
        self.w
    }
    pub fn height_cells(&self) -> usize {
        self.h
    }
    pub fn cell_size(&self) -> f32 {
        self.cell
    }
    pub fn origin(&self) -> [f32; 2] {
        self.origin
    }
    /// Extension en mundo: (min x, min z, max x, max z).
    pub fn extent(&self) -> [f32; 4] {
        [self.origin[0], self.origin[1], self.origin[0] + self.w as f32 * self.cell, self.origin[1] + self.h as f32 * self.cell]
    }
    #[inline]
    pub fn idx(&self, i: usize, j: usize) -> usize {
        j * self.w + i
    }
    pub fn weight(&self, i: usize, j: usize) -> u8 {
        self.weight[self.idx(i, j)]
    }
    pub fn height_at_cell(&self, i: usize, j: usize) -> f32 {
        self.height[self.idx(i, j)]
    }
    #[inline]
    pub fn walkable(&self, i: usize, j: usize) -> bool {
        i < self.w && j < self.h && self.weight[j * self.w + i] != BLOCKED
    }
    pub fn set_blocked(&mut self, i: usize, j: usize, blocked: bool) {
        if i < self.w && j < self.h {
            let k = self.idx(i, j);
            self.weight[k] = if blocked { BLOCKED } else { 0 };
        }
    }
    /// Coste extra `0..=9` (se recorta); no desbloquea nada si la celda esta bloqueada.
    pub fn set_weight(&mut self, i: usize, j: usize, extra: u8) {
        if i < self.w && j < self.h {
            let k = self.idx(i, j);
            if self.weight[k] != BLOCKED {
                self.weight[k] = extra.min(9);
            }
        }
    }
    /// Altura de la superficie; ignora valores no finitos.
    pub fn set_height(&mut self, i: usize, j: usize, y: f32) {
        if i < self.w && j < self.h && y.is_finite() {
            let k = self.idx(i, j);
            self.height[k] = y;
        }
    }
    /// Multiplicador de coste de una celda (`1 + peso`).
    #[inline]
    pub fn cost_mult(&self, i: usize, j: usize) -> f32 {
        let w = self.weight[j * self.w + i];
        if w == BLOCKED {
            f32::INFINITY
        } else {
            1.0 + w as f32
        }
    }
    pub(crate) fn raw(&self) -> (&[u8], &[f32]) {
        (&self.weight, &self.height)
    }
    /// Celda que contiene (x, z); `None` fuera de la rejilla o con coordenadas no finitas.
    pub fn cell_at(&self, x: f32, z: f32) -> Option<(usize, usize)> {
        if !(x.is_finite() && z.is_finite()) {
            return None;
        }
        let fx = ((x - self.origin[0]) / self.cell).floor();
        let fz = ((z - self.origin[1]) / self.cell).floor();
        if fx < 0.0 || fz < 0.0 || fx >= self.w as f32 || fz >= self.h as f32 {
            return None;
        }
        Some((fx as usize, fz as usize))
    }
    /// Centro de una celda en mundo (x, z).
    pub fn center(&self, i: usize, j: usize) -> [f32; 2] {
        [self.origin[0] + (i as f32 + 0.5) * self.cell, self.origin[1] + (j as f32 + 0.5) * self.cell]
    }
    /// Punto 3D en el centro de la celda, sobre su superficie.
    pub fn center3(&self, i: usize, j: usize) -> [f32; 3] {
        let c = self.center(i, j);
        [c[0], self.height_at_cell(i, j), c[1]]
    }
    /// Altura del suelo en (x, z) si esta sobre una celda navegable.
    pub fn ground_at(&self, x: f32, z: f32) -> Option<f32> {
        let (i, j) = self.cell_at(x, z)?;
        self.walkable(i, j).then(|| self.height_at_cell(i, j))
    }
    /// Si (x, z) esta sobre una celda navegable.
    pub fn is_walkable_at(&self, x: f32, z: f32) -> bool {
        self.ground_at(x, z).is_some()
    }
    /// Celda navegable mas cercana a (x, z) dentro de `max_cells` anillos. El punto puede estar fuera de la rejilla.
    pub fn nearest_cell(&self, x: f32, z: f32, max_cells: usize) -> Option<(usize, usize)> {
        if !(x.is_finite() && z.is_finite()) {
            return None;
        }
        let fi = ((x - self.origin[0]) / self.cell).floor();
        let fj = ((z - self.origin[1]) / self.cell).floor();
        if fi.abs() > 1e9 || fj.abs() > 1e9 {
            return None;
        }
        let (ci, cj) = (fi as i64, fj as i64);
        let mut best: Option<((usize, usize), f32)> = None;
        let mut extra = 0;
        for r in 0..=(max_cells as i64) {
            for dj in -r..=r {
                let edge_row = dj == -r || dj == r;
                let mut di = -r;
                while di <= r {
                    let (i, j) = (ci + di, cj + dj);
                    if i >= 0 && j >= 0 && (i as usize) < self.w && (j as usize) < self.h && self.walkable(i as usize, j as usize) {
                        let c = self.center(i as usize, j as usize);
                        let d = (c[0] - x).powi(2) + (c[1] - z).powi(2);
                        if best.map_or(true, |(_, bd)| d < bd) {
                            best = Some(((i as usize, j as usize), d));
                        }
                    }
                    // en filas interiores solo los extremos del anillo
                    di += if edge_row || di == r { 1 } else { 2 * r.max(1) };
                }
            }
            if best.is_some() {
                // el anillo siguiente aun puede traer una celda mas cercana (diagonales): uno mas
                extra += 1;
                if extra > 1 {
                    break;
                }
            }
        }
        best.map(|(c, _)| c)
    }
    /// Punto navegable mas cercano a `p` (clavado dentro del cuadrado de la celda, con la altura de la celda).
    pub fn nearest_point(&self, p: [f32; 3], max_cells: usize) -> Option<[f32; 3]> {
        let (i, j) = self.nearest_cell(p[0], p[2], max_cells)?;
        let c = self.center(i, j);
        let hc = self.cell * 0.5;
        // pequeno margen interior para que cell_at devuelva la misma celda
        let m = hc * 0.999;
        let x = p[0].clamp(c[0] - m, c[0] + m);
        let z = p[2].clamp(c[1] - m, c[1] + m);
        Some([x, self.height_at_cell(i, j), z])
    }
    /// Si el paso entre dos celdas vecinas (8 direcciones) es transitable (altura y esquinas en diagonal).
    pub fn can_step(&self, a: (usize, usize), b: (usize, usize)) -> bool {
        if !self.walkable(a.0, a.1) || !self.walkable(b.0, b.1) {
            return false;
        }
        if (self.height_at_cell(a.0, a.1) - self.height_at_cell(b.0, b.1)).abs() > self.max_step {
            return false;
        }
        if a.0 != b.0 && a.1 != b.1 {
            // diagonal: ambas ortogonales deben ser transitables y conectadas
            let c1 = (b.0, a.1);
            let c2 = (a.0, b.1);
            return self.walkable_step(a, c1) && self.walkable_step(a, c2);
        }
        true
    }
    fn walkable_step(&self, a: (usize, usize), b: (usize, usize)) -> bool {
        self.walkable(b.0, b.1) && (self.height_at_cell(a.0, a.1) - self.height_at_cell(b.0, b.1)).abs() <= self.max_step
    }
    /// Linea de vision navegable entre dos puntos (x, z): recorre todas las celdas cruzadas (DDA) y exige que cada
    /// paso sea transitable, incluidas las dos celdas laterales al cruzar una esquina exacta.
    pub fn line_of_sight(&self, a: [f32; 2], b: [f32; 2]) -> bool {
        let (Some(mut cur), Some(end)) = (self.cell_at(a[0], a[1]), self.cell_at(b[0], b[1])) else { return false };
        if !self.walkable(cur.0, cur.1) || !self.walkable(end.0, end.1) {
            return false;
        }
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let step_i: i64 = if dx > 0.0 { 1 } else { -1 };
        let step_j: i64 = if dz > 0.0 { 1 } else { -1 };
        let inv_x = if dx.abs() > 1e-12 { 1.0 / dx.abs() } else { f32::INFINITY };
        let inv_z = if dz.abs() > 1e-12 { 1.0 / dz.abs() } else { f32::INFINITY };
        let next_x = |i: usize| self.origin[0] + (i as f32 + if step_i > 0 { 1.0 } else { 0.0 }) * self.cell;
        let next_z = |j: usize| self.origin[1] + (j as f32 + if step_j > 0 { 1.0 } else { 0.0 }) * self.cell;
        let mut tx = if dx.abs() > 1e-12 { (next_x(cur.0) - a[0]).abs() * inv_x } else { f32::INFINITY };
        let mut tz = if dz.abs() > 1e-12 { (next_z(cur.1) - a[1]).abs() * inv_z } else { f32::INFINITY };
        let dtx = self.cell * inv_x;
        let dtz = self.cell * inv_z;
        let max_iter = self.w + self.h + 4;
        for _ in 0..max_iter {
            if cur == end {
                return true;
            }
            let prev = cur;
            if (tx - tz).abs() < 1e-6 && tx.is_finite() {
                let ni = cur.0 as i64 + step_i;
                let nj = cur.1 as i64 + step_j;
                if ni < 0 || nj < 0 || ni as usize >= self.w || nj as usize >= self.h {
                    return false;
                }
                cur = (ni as usize, nj as usize);
                tx += dtx;
                tz += dtz;
            } else if tx < tz {
                let ni = cur.0 as i64 + step_i;
                if ni < 0 || ni as usize >= self.w {
                    return false;
                }
                cur.0 = ni as usize;
                tx += dtx;
            } else {
                let nj = cur.1 as i64 + step_j;
                if nj < 0 || nj as usize >= self.h {
                    return false;
                }
                cur.1 = nj as usize;
                tz += dtz;
            }
            if !self.can_step(prev, cur) {
                return false;
            }
        }
        cur == end
    }
    /// Numero de celdas navegables.
    pub fn walkable_count(&self) -> usize {
        self.weight.iter().filter(|w| **w != BLOCKED).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(w: usize, h: usize) -> NavGrid {
        NavGrid::new(w, h, 1.0, [0.0, 0.0]).unwrap()
    }

    #[test]
    fn rechaza_parametros_invalidos() {
        assert!(NavGrid::new(0, 5, 1.0, [0.0; 2]).is_err());
        assert!(NavGrid::new(5, 5, 0.0, [0.0; 2]).is_err());
        assert!(NavGrid::new(5, 5, f32::NAN, [0.0; 2]).is_err());
        assert!(NavGrid::new(5, 5, 1.0, [f32::INFINITY, 0.0]).is_err());
        assert!(NavGrid::new(100_000, 100_000, 1.0, [0.0; 2]).is_err());
        assert!(NavGrid::new(usize::MAX, 2, 1.0, [0.0; 2]).is_err());
    }
    #[test]
    fn cell_at_y_centro() {
        let g = NavGrid::new(4, 3, 0.5, [-1.0, 2.0]).unwrap();
        assert_eq!(g.cell_at(-0.9, 2.1), Some((0, 0)));
        assert_eq!(g.cell_at(0.9, 3.4), Some((3, 2)));
        assert_eq!(g.cell_at(1.0, 3.0), None);
        assert_eq!(g.cell_at(-1.01, 2.0), None);
        assert_eq!(g.cell_at(f32::NAN, 0.0), None);
        assert_eq!(g.center(1, 1), [-0.25, 2.75]);
    }
    #[test]
    fn bloqueo_peso_y_altura() {
        let mut g = open(3, 3);
        g.set_blocked(1, 1, true);
        assert!(!g.walkable(1, 1));
        g.set_weight(1, 1, 5);
        assert!(!g.walkable(1, 1), "set_weight no desbloquea");
        g.set_weight(0, 0, 200);
        assert_eq!(g.weight(0, 0), 9);
        assert_eq!(g.cost_mult(0, 0), 10.0);
        g.set_height(2, 2, f32::NAN);
        assert_eq!(g.height_at_cell(2, 2), 0.0);
        g.set_blocked(9, 9, true); // fuera: sin panico
        assert!(!g.walkable(9, 9));
    }
    #[test]
    fn nearest_cell_sale_de_un_bloque() {
        let mut g = open(9, 9);
        for j in 3..6 {
            for i in 3..6 {
                g.set_blocked(i, j, true);
            }
        }
        let c = g.nearest_cell(4.5, 4.5, 6).unwrap();
        assert!(g.walkable(c.0, c.1));
        assert_eq!(g.nearest_cell(4.5, 4.5, 0), None, "radio 0 no encuentra");
        // fuera de la rejilla
        let c = g.nearest_cell(-3.0, 0.5, 8).unwrap();
        assert_eq!(c, (0, 0));
        assert_eq!(g.nearest_cell(f32::NAN, 0.0, 5), None);
        assert_eq!(g.nearest_cell(1e30, 0.0, 5), None);
    }
    #[test]
    fn nearest_cell_elige_la_mas_cercana_exacta() {
        let mut g = open(11, 11);
        for j in 0..11 {
            for i in 0..11 {
                g.set_blocked(i, j, true);
            }
        }
        g.set_blocked(8, 5, false);
        g.set_blocked(2, 2, false);
        let c = g.nearest_cell(5.5, 5.5, 10).unwrap();
        assert_eq!(c, (8, 5));
    }
    #[test]
    fn nearest_point_cae_dentro_de_celda_navegable() {
        let mut g = open(5, 5);
        g.set_blocked(2, 2, true);
        g.set_height(1, 2, 0.3);
        let p = g.nearest_point([2.4, 5.0, 2.5], 3).unwrap();
        assert!(g.is_walkable_at(p[0], p[2]));
        assert!(g.nearest_point([f32::NAN, 0.0, 0.0], 3).is_none());
    }
    #[test]
    fn los_libre_y_bloqueada() {
        let mut g = open(10, 10);
        assert!(g.line_of_sight([0.5, 0.5], [9.5, 9.5]));
        assert!(g.line_of_sight([0.5, 0.5], [9.5, 0.5]));
        assert!(g.line_of_sight([9.5, 9.5], [0.5, 0.5]));
        g.set_blocked(5, 5, true);
        assert!(!g.line_of_sight([0.5, 0.5], [9.5, 9.5]));
        assert!(g.line_of_sight([0.5, 0.5], [9.5, 0.5]));
        assert!(!g.line_of_sight([0.5, 0.5], [-1.0, 0.5]), "destino fuera");
        assert!(!g.line_of_sight([f32::NAN, 0.5], [1.0, 0.5]));
    }
    #[test]
    fn los_no_cruza_esquinas_en_diagonal() {
        let mut g = open(4, 4);
        g.set_blocked(1, 0, true);
        g.set_blocked(0, 1, true);
        assert!(!g.line_of_sight([0.5, 0.5], [1.5, 1.5]));
        assert!(!g.can_step((0, 0), (1, 1)));
    }
    #[test]
    fn los_respeta_desnivel() {
        let mut g = open(6, 1);
        g.set_height(3, 0, 1.0);
        assert!(!g.line_of_sight([0.5, 0.5], [5.5, 0.5]));
        g.set_height(3, 0, 0.3);
        assert!(g.line_of_sight([0.5, 0.5], [5.5, 0.5]));
    }
    #[test]
    fn los_misma_celda() {
        let g = open(3, 3);
        assert!(g.line_of_sight([1.1, 1.1], [1.9, 1.4]));
    }
}
