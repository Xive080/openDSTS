//! A* sobre [`NavGrid`] con costes, ajuste de inicio/destino a lo navegable y suavizado de ruta.
//!
//! [`Pathfinder`] reutiliza sus buffers entre busquedas (marcas de generacion): no reserva ni limpia memoria por consulta,
//! pensado para decenas de consultas por fotograma. El resultado es determinista: el desempate del A* es por
//! (f, h, indice de celda). El suavizado ("string pulling") tira de la cuerda: desde cada punto salta al ultimo
//! de la ruta con linea de vision navegable.
use crate::error::PathError;
use crate::grid::NavGrid;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Opciones de busqueda.
#[derive(Clone, Copy, Debug)]
pub struct PathOpts {
    /// Radio (celdas) para ajustar inicio/destino no navegables a la celda navegable mas cercana.
    pub snap_cells: usize,
    /// Aplica el suavizado de ruta.
    pub smooth: bool,
    /// Si no hay camino, devuelve la ruta hasta la celda alcanzable mas cercana al destino (`Path::partial`).
    pub allow_partial: bool,
    /// Limite de nodos expandidos (0 = sin limite).
    pub max_expansions: usize,
}
impl Default for PathOpts {
    fn default() -> Self {
        PathOpts { snap_cells: 8, smooth: true, allow_partial: false, max_expansions: 0 }
    }
}

/// Ruta resultante: puntos (x, y, z) desde el inicio hasta el destino.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub points: Vec<[f32; 3]>,
    /// Coste acumulado del A* (antes de suavizar), en metros ponderados.
    pub cost: f32,
    /// Nodos expandidos por el A*.
    pub expanded: usize,
    /// La ruta no llega al destino pedido (solo con `allow_partial`).
    pub partial: bool,
}
impl Path {
    /// Longitud geometrica de la ruta.
    pub fn length(&self) -> f32 {
        self.points.windows(2).map(|w| dist3(w[0], w[1])).sum()
    }
}

#[inline]
fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

const NONE: u32 = u32::MAX;
const DIRS: [(i32, i32); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];

/// Buscador A* reutilizable.
#[derive(Default)]
pub struct Pathfinder {
    heap: BinaryHeap<Reverse<(u32, u32, u32)>>,
    g: Vec<f32>,
    parent: Vec<u32>,
    stamp: Vec<u32>,
    closed: Vec<u32>,
    gen: u32,
    cells: usize,
}

impl Pathfinder {
    pub fn new() -> Self {
        Self::default()
    }
    fn prepare(&mut self, n: usize) {
        if self.cells != n {
            self.g = vec![0.0; n];
            self.parent = vec![NONE; n];
            self.stamp = vec![0; n];
            self.closed = vec![0; n];
            self.gen = 0;
            self.cells = n;
        }
        self.gen = self.gen.wrapping_add(1);
        if self.gen == 0 {
            self.stamp.iter_mut().for_each(|s| *s = 0);
            self.closed.iter_mut().for_each(|s| *s = 0);
            self.gen = 1;
        }
        self.heap.clear();
    }

    /// Busca una ruta de `start` a `goal` (x, y, z; la Y solo sirve de referencia, la altura sale de la rejilla).
    pub fn find(&mut self, grid: &NavGrid, start: [f32; 3], goal: [f32; 3], opts: &PathOpts) -> Result<Path, PathError> {
        if !(start.iter().chain(goal.iter()).all(|v| v.is_finite())) {
            return Err(PathError::BadInput);
        }
        let s_cell = grid.nearest_cell(start[0], start[2], opts.snap_cells).ok_or(PathError::NoStart)?;
        let g_cell = grid.nearest_cell(goal[0], goal[2], opts.snap_cells).ok_or(PathError::NoGoal)?;
        // puntos exactos si estan sobre navegable; si no, ajustados
        let s_pt = if grid.is_walkable_at(start[0], start[2]) { [start[0], grid.ground_at(start[0], start[2]).unwrap_or(0.0), start[2]] } else { grid.nearest_point(start, opts.snap_cells).ok_or(PathError::NoStart)? };
        let g_pt = if grid.is_walkable_at(goal[0], goal[2]) { [goal[0], grid.ground_at(goal[0], goal[2]).unwrap_or(0.0), goal[2]] } else { grid.nearest_point(goal, opts.snap_cells).ok_or(PathError::NoGoal)? };

        if s_cell == g_cell {
            return Ok(Path { points: vec![s_pt, g_pt], cost: dist3(s_pt, g_pt), expanded: 0, partial: false });
        }
        let w = grid.width();
        let n = w * grid.height_cells();
        self.prepare(n);
        let (weights, heights) = grid.raw();
        let cell = grid.cell_size();
        let si = s_cell.1 * w + s_cell.0;
        let gi = g_cell.1 * w + g_cell.0;
        let heur = |i: usize| -> f32 {
            let (ci, cj) = ((i % w) as f32, (i / w) as f32);
            let dx = (ci - g_cell.0 as f32).abs();
            let dz = (cj - g_cell.1 as f32).abs();
            (dx.max(dz) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dz)) * cell
        };
        let key = |f: f32| f.max(0.0).to_bits();
        self.g[si] = 0.0;
        self.parent[si] = NONE;
        self.stamp[si] = self.gen;
        self.heap.push(Reverse((key(heur(si)), key(heur(si)), si as u32)));
        let mut expanded = 0usize;
        let mut best = (heur(si), si);
        let mut reached = false;
        let mut aborted = false;
        while let Some(Reverse((_, _, cur))) = self.heap.pop() {
            let cur = cur as usize;
            if self.closed[cur] == self.gen {
                continue;
            }
            self.closed[cur] = self.gen;
            if cur == gi {
                reached = true;
                break;
            }
            expanded += 1;
            if opts.max_expansions > 0 && expanded > opts.max_expansions {
                aborted = true;
                break;
            }
            let (ci, cj) = ((cur % w) as i32, (cur / w) as i32);
            let h_cur = heights[cur];
            let m_cur = 1.0 + weights[cur] as f32;
            for (k, (dx, dz)) in DIRS.iter().enumerate() {
                let (ni, nj) = (ci + dx, cj + dz);
                if ni < 0 || nj < 0 || ni as usize >= w || nj as usize >= grid.height_cells() {
                    continue;
                }
                let nx = nj as usize * w + ni as usize;
                if weights[nx] == crate::grid::BLOCKED || self.closed[nx] == self.gen {
                    continue;
                }
                if (heights[nx] - h_cur).abs() > grid.max_step {
                    continue;
                }
                if k >= 4 && !grid.can_step((ci as usize, cj as usize), (ni as usize, nj as usize)) {
                    continue;
                }
                let horiz = if k < 4 { cell } else { cell * std::f32::consts::SQRT_2 };
                let dy = heights[nx] - h_cur;
                let step = (horiz * horiz + dy * dy).sqrt() * (m_cur + 1.0 + weights[nx] as f32) * 0.5;
                let ng = self.g[cur] + step;
                if self.stamp[nx] != self.gen || ng < self.g[nx] {
                    self.g[nx] = ng;
                    self.parent[nx] = cur as u32;
                    self.stamp[nx] = self.gen;
                    let h = heur(nx);
                    if h < best.0 {
                        best = (h, nx);
                    }
                    self.heap.push(Reverse((key(ng + h), key(h), nx as u32)));
                }
            }
        }
        let (end, partial) = if reached {
            (gi, false)
        } else if opts.allow_partial && best.1 != si {
            (best.1, true)
        } else if aborted {
            return Err(PathError::TooFar);
        } else {
            return Err(PathError::NoPath);
        };
        let cost = self.g[end];
        let mut chain = Vec::new();
        let mut c = end;
        while c != NONE as usize {
            chain.push(c);
            c = self.parent[c] as usize;
        }
        chain.reverse();
        let mut pts: Vec<[f32; 3]> = chain.iter().map(|&i| grid.center3(i % w, i / w)).collect();
        pts[0] = s_pt;
        if !partial {
            *pts.last_mut().unwrap() = g_pt;
        }
        if opts.smooth {
            pts = smooth(grid, &pts);
        }
        Ok(Path { points: pts, cost, expanded, partial })
    }
}

/// Suavizado: desde cada punto salta al ultimo con linea de vision navegable (la altura de cada punto se conserva).
pub fn smooth(grid: &NavGrid, pts: &[[f32; 3]]) -> Vec<[f32; 3]> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut out = vec![pts[0]];
    let mut i = 0;
    while i + 1 < pts.len() {
        let mut j = pts.len() - 1;
        while j > i + 1 && !grid.line_of_sight([pts[i][0], pts[i][2]], [pts[j][0], pts[j][2]]) {
            j -= 1;
        }
        out.push(pts[j]);
        i = j;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(w: usize, h: usize) -> NavGrid {
        NavGrid::new(w, h, 1.0, [0.0, 0.0]).unwrap()
    }
    fn wall(g: &mut NavGrid, x: usize, gap: std::ops::Range<usize>) {
        for j in 0..g.height_cells() {
            if !gap.contains(&j) {
                g.set_blocked(x, j, true);
            }
        }
    }

    #[test]
    fn linea_recta_en_abierto() {
        let g = open(20, 20);
        let p = Pathfinder::new().find(&g, [0.5, 0.0, 0.5], [18.5, 0.0, 12.5], &PathOpts::default()).unwrap();
        assert_eq!(p.points.len(), 2, "suavizada a un segmento");
        assert_eq!(p.points[0], [0.5, 0.0, 0.5]);
        assert_eq!(p.points[1], [18.5, 0.0, 12.5]);
        assert!(!p.partial);
    }
    #[test]
    fn sin_suavizar_sigue_celdas() {
        let g = open(10, 10);
        let o = PathOpts { smooth: false, ..Default::default() };
        let p = Pathfinder::new().find(&g, [0.5, 0.0, 0.5], [9.5, 0.0, 9.5], &o).unwrap();
        assert_eq!(p.points.len(), 10);
        assert!((p.cost - 9.0 * std::f32::consts::SQRT_2).abs() < 1e-3);
    }
    #[test]
    fn rodea_pared_por_el_hueco() {
        let mut g = open(20, 20);
        wall(&mut g, 10, 15..17);
        let p = Pathfinder::new().find(&g, [2.5, 0.0, 2.5], [17.5, 0.0, 2.5], &PathOpts::default()).unwrap();
        assert!(p.points.len() >= 3);
        assert!(p.points.iter().any(|q| q[2] > 13.0), "pasa por el hueco");
        for w in p.points.windows(2) {
            assert!(g.line_of_sight([w[0][0], w[0][2]], [w[1][0], w[1][2]]), "cada tramo es visible");
        }
        assert!(p.length() > 15.0);
    }
    #[test]
    fn sin_camino_si_esta_cerrado() {
        let mut g = open(20, 20);
        wall(&mut g, 10, 0..0);
        let e = Pathfinder::new().find(&g, [2.5, 0.0, 2.5], [17.5, 0.0, 2.5], &PathOpts::default()).unwrap_err();
        assert_eq!(e, PathError::NoPath);
    }
    #[test]
    fn ruta_parcial_llega_lo_mas_cerca() {
        let mut g = open(20, 20);
        wall(&mut g, 10, 0..0);
        let o = PathOpts { allow_partial: true, ..Default::default() };
        let p = Pathfinder::new().find(&g, [2.5, 0.0, 2.5], [17.5, 0.0, 2.5], &o).unwrap();
        assert!(p.partial);
        let last = p.points.last().unwrap();
        assert!(last[0] > 8.0 && last[0] < 10.0, "termina junto a la pared: {last:?}");
    }
    #[test]
    fn destino_bloqueado_se_ajusta() {
        let mut g = open(10, 10);
        g.set_blocked(5, 5, true);
        let p = Pathfinder::new().find(&g, [0.5, 0.0, 0.5], [5.5, 0.0, 5.5], &PathOpts::default()).unwrap();
        let e = p.points.last().unwrap();
        assert!(g.is_walkable_at(e[0], e[2]));
        assert!((e[0] - 5.5).abs() <= 1.0 && (e[2] - 5.5).abs() <= 1.0);
    }
    #[test]
    fn fuera_de_la_rejilla_y_entradas_malas() {
        let g = open(10, 10);
        let mut pf = Pathfinder::new();
        assert_eq!(pf.find(&g, [f32::NAN, 0.0, 0.0], [1.0, 0.0, 1.0], &PathOpts::default()).unwrap_err(), PathError::BadInput);
        assert_eq!(pf.find(&g, [-500.0, 0.0, 0.0], [1.0, 0.0, 1.0], &PathOpts::default()).unwrap_err(), PathError::NoStart);
        assert_eq!(pf.find(&g, [1.0, 0.0, 1.0], [500.0, 0.0, 0.0], &PathOpts::default()).unwrap_err(), PathError::NoGoal);
        // fuera pero cerca: se ajusta
        let p = pf.find(&g, [-1.0, 0.0, 1.5], [5.5, 0.0, 5.5], &PathOpts::default()).unwrap();
        assert!(g.is_walkable_at(p.points[0][0], p.points[0][2]));
    }
    #[test]
    fn misma_celda() {
        let g = open(5, 5);
        let p = Pathfinder::new().find(&g, [1.1, 0.0, 1.1], [1.8, 0.0, 1.4], &PathOpts::default()).unwrap();
        assert_eq!(p.points.len(), 2);
        assert_eq!(p.expanded, 0);
    }
    #[test]
    fn los_costes_desvian_la_ruta() {
        // franja cara en medio: con un pasillo barato al lado la ruta lo prefiere
        let mut g = open(21, 11);
        for j in 0..9 {
            g.set_weight(10, j, 9);
        }
        let o = PathOpts { smooth: false, ..Default::default() };
        let p = Pathfinder::new().find(&g, [2.5, 0.0, 2.5], [18.5, 0.0, 2.5], &o).unwrap();
        assert!(p.points.iter().any(|q| q[2] > 9.0), "usa el pasillo barato");
        let mut g2 = open(21, 11);
        for j in 0..9 {
            g2.set_weight(10, j, 0);
        }
        let p2 = Pathfinder::new().find(&g2, [2.5, 0.0, 2.5], [18.5, 0.0, 2.5], &o).unwrap();
        assert!(p2.points.iter().all(|q| q[2] < 4.0));
    }
    #[test]
    fn desnivel_corta_conexion() {
        let mut g = open(10, 3);
        for j in 0..3 {
            g.set_height(5, j, 1.0);
        }
        let e = Pathfinder::new().find(&g, [0.5, 0.0, 1.5], [9.5, 0.0, 1.5], &PathOpts::default()).unwrap_err();
        assert_eq!(e, PathError::NoPath);
        for j in 0..3 {
            g.set_height(5, j, 0.3);
        }
        assert!(Pathfinder::new().find(&g, [0.5, 0.0, 1.5], [9.5, 0.0, 1.5], &PathOpts::default()).is_ok());
    }
    #[test]
    fn no_corta_esquinas_en_diagonal() {
        let mut g = open(3, 3);
        g.set_blocked(1, 0, true);
        g.set_blocked(0, 1, true);
        let r = Pathfinder::new().find(&g, [0.5, 0.0, 0.5], [2.5, 0.0, 2.5], &PathOpts { snap_cells: 0, ..Default::default() });
        assert_eq!(r.unwrap_err(), PathError::NoPath);
    }
    #[test]
    fn limite_de_expansiones() {
        let g = open(100, 100);
        let o = PathOpts { max_expansions: 10, smooth: false, ..Default::default() };
        let e = Pathfinder::new().find(&g, [0.5, 0.0, 0.5], [99.5, 0.0, 3.5], &o);
        // en abierto el A* va recto y puede llegar; si no, TooFar. Nunca panico.
        assert!(matches!(e, Ok(_) | Err(PathError::TooFar)));
        let mut g = open(100, 100);
        wall(&mut g, 50, 0..0);
        let e = Pathfinder::new().find(&g, [0.5, 0.0, 0.5], [99.5, 0.0, 3.5], &PathOpts { max_expansions: 50, ..Default::default() });
        assert_eq!(e.unwrap_err(), PathError::TooFar);
    }
    #[test]
    fn determinista_y_reutilizable() {
        let mut g = open(40, 40);
        wall(&mut g, 20, 30..32);
        wall(&mut g, 10, 5..7);
        let mut pf = Pathfinder::new();
        let a = pf.find(&g, [1.5, 0.0, 1.5], [38.5, 0.0, 2.5], &PathOpts::default()).unwrap();
        let b = pf.find(&g, [1.5, 0.0, 1.5], [38.5, 0.0, 2.5], &PathOpts::default()).unwrap();
        let c = Pathfinder::new().find(&g, [1.5, 0.0, 1.5], [38.5, 0.0, 2.5], &PathOpts::default()).unwrap();
        assert_eq!(a, b);
        assert_eq!(a, c);
        // otra rejilla de distinto tamano con el mismo buscador
        let g2 = open(7, 7);
        assert!(pf.find(&g2, [0.5, 0.0, 0.5], [6.5, 0.0, 6.5], &PathOpts::default()).is_ok());
    }
    #[test]
    fn el_a_estrella_es_optimo_frente_a_dijkstra_simple() {
        // con costes variados el coste de A* debe igualar al de una busqueda sin heuristica (Dijkstra por Bellman-Ford simple)
        let mut g = open(12, 12);
        for j in 0..12 {
            for i in 0..12 {
                if (i * 7 + j * 3) % 11 == 0 && (i, j) != (0, 0) && (i, j) != (11, 11) {
                    g.set_blocked(i, j, true);
                } else if (i + j) % 5 == 0 {
                    g.set_weight(i, j, 3);
                }
            }
        }
        let o = PathOpts { smooth: false, snap_cells: 0, ..Default::default() };
        let p = Pathfinder::new().find(&g, [0.5, 0.0, 0.5], [11.5, 0.0, 11.5], &o);
        let Ok(p) = p else { return };
        let mut d = vec![f32::INFINITY; 144];
        d[0] = 0.0;
        for _ in 0..300 {
            for j in 0..12usize {
                for i in 0..12usize {
                    if d[j * 12 + i].is_infinite() {
                        continue;
                    }
                    for (dx, dz) in DIRS {
                        let (ni, nj) = (i as i32 + dx, j as i32 + dz);
                        if ni < 0 || nj < 0 || ni >= 12 || nj >= 12 || !g.can_step((i, j), (ni as usize, nj as usize)) {
                            continue;
                        }
                        let hz = if dx != 0 && dz != 0 { std::f32::consts::SQRT_2 } else { 1.0 };
                        let c = hz * (g.cost_mult(i, j) + g.cost_mult(ni as usize, nj as usize)) * 0.5;
                        let k = nj as usize * 12 + ni as usize;
                        if d[j * 12 + i] + c < d[k] {
                            d[k] = d[j * 12 + i] + c;
                        }
                    }
                }
            }
        }
        assert!((p.cost - d[143]).abs() < 1e-2, "{} vs {}", p.cost, d[143]);
    }
    #[test]
    fn suavizado_nunca_atraviesa_bloqueo() {
        let mut g = open(30, 30);
        for k in 3..27 {
            g.set_blocked(k, 15, true);
        }
        let p = Pathfinder::new().find(&g, [15.5, 0.0, 2.5], [15.5, 0.0, 27.5], &PathOpts::default()).unwrap();
        for w in p.points.windows(2) {
            assert!(g.line_of_sight([w[0][0], w[0][2]], [w[1][0], w[1][2]]));
        }
        assert!(p.points.len() >= 3);
    }
}
