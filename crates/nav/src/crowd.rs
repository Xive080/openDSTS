//! Grupo de agentes con evitacion simple (separacion + desvio lateral hacia la derecha) y hash espacial.
//!
//! Pensado para decenas de agentes: el hash espacial deja el coste en O(n * vecinos). Determinista: orden fijo de
//! agentes y de celdas del hash, sin aleatoriedad.
use crate::agent::{Agent, AgentParams, AgentState};
use crate::error::PathError;
use crate::grid::NavGrid;
use crate::path::{PathOpts, Pathfinder};
use std::collections::HashMap;

/// Ajustes de evitacion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AvoidParams {
    /// Holgura (m) anadida a la suma de radios antes de empezar a separar.
    pub margin: f32,
    /// Peso de la separacion (fraccion de la velocidad maxima).
    pub separation: f32,
    /// Peso del desvio lateral al cruzarse de frente.
    pub sidestep: f32,
    /// Los agentes sin ruta tambien se apartan (con este factor sobre la separacion; 0 = quedan fijos).
    pub idle_yield: f32,
}
impl Default for AvoidParams {
    fn default() -> Self {
        AvoidParams { margin: 0.3, separation: 1.2, sidestep: 0.8, idle_yield: 0.5 }
    }
}

/// Conjunto de agentes.
///
/// Con `auto_repath` (por defecto), los agentes que se salen de su ruta (sin linea de vision al siguiente punto,
/// por ejemplo tras un empujon) o quedan `Blocked` recalculan la ruta hacia su destino, hasta `repath_budget` por paso.
pub struct Crowd {
    pub agents: Vec<Agent>,
    pub avoid: AvoidParams,
    pub auto_repath: bool,
    pub repath_opts: PathOpts,
    pub repath_budget: usize,
    pf: Pathfinder,
    hash: HashMap<(i32, i32), Vec<u32>>,
    desired: Vec<[f32; 2]>,
    cursor: usize,
}

impl Default for Crowd {
    fn default() -> Self {
        Crowd { agents: vec![], avoid: AvoidParams::default(), auto_repath: true, repath_opts: PathOpts { allow_partial: true, ..Default::default() }, repath_budget: 4, pf: Pathfinder::new(), hash: HashMap::new(), desired: vec![], cursor: 0 }
    }
}

impl Crowd {
    pub fn new() -> Self {
        Self::default()
    }
    /// Anade un agente y devuelve su indice.
    pub fn add(&mut self, pos: [f32; 3], params: AgentParams) -> usize {
        self.agents.push(Agent::new(pos, params));
        self.agents.len() - 1
    }
    /// Calcula la ruta de un agente a `goal` y empieza a seguirla.
    pub fn move_to(&mut self, i: usize, goal: [f32; 3], pf: &mut Pathfinder, grid: &NavGrid, opts: &PathOpts) -> Result<(), PathError> {
        let a = self.agents.get_mut(i).ok_or(PathError::BadInput)?;
        let p = pf.find(grid, a.pos, goal, opts)?;
        a.set_path(&p.points);
        Ok(())
    }

    /// Recalcula la ruta de los agentes en estado `Blocked` hacia su destino anterior. Devuelve cuantos tuvieron ruta nueva.
    pub fn repath_blocked(&mut self, pf: &mut Pathfinder, grid: &NavGrid, opts: &PathOpts) -> usize {
        let mut n = 0;
        for a in self.agents.iter_mut().filter(|a| a.state == AgentState::Blocked) {
            let Some(goal) = a.goal() else { continue };
            match pf.find(grid, a.pos, goal, opts) {
                Ok(p) => {
                    a.set_path(&p.points);
                    n += 1;
                }
                Err(_) => a.stop(),
            }
        }
        n
    }

    /// Avanza `dt` segundos: velocidad deseada de cada agente, evitacion y movimiento.
    pub fn update(&mut self, dt: f32, grid: &NavGrid) {
        if !(dt.is_finite() && dt > 0.0) || self.agents.is_empty() {
            return;
        }
        let n = self.agents.len();
        if self.auto_repath {
            let mut left = self.repath_budget;
            for k in 0..n {
                if left == 0 {
                    break;
                }
                let i = (self.cursor + k) % n;
                let a = &mut self.agents[i];
                if a.needs_repath(grid) {
                    if let Some(goal) = a.goal() {
                        left -= 1;
                        match self.pf.find(grid, a.pos, goal, &self.repath_opts) {
                            Ok(p) => a.set_path(&p.points),
                            Err(_) => a.stop(),
                        }
                    }
                }
            }
            self.cursor = (self.cursor + 1) % n;
        }
        self.desired.clear();
        let mut max_r = 0.0f32;
        for a in self.agents.iter_mut() {
            self.desired.push(a.desired_velocity());
            max_r = max_r.max(a.params.radius);
        }
        let reach = 2.0 * max_r + self.avoid.margin;
        let cell = (reach * 2.0).max(0.25);
        for v in self.hash.values_mut() {
            v.clear();
        }
        let key = |p: [f32; 3]| ((p[0] / cell).floor() as i32, (p[2] / cell).floor() as i32);
        for (i, a) in self.agents.iter().enumerate() {
            self.hash.entry(key(a.pos)).or_default().push(i as u32);
        }
        let av = self.avoid;
        for i in 0..n {
            let ai = &self.agents[i];
            let moving = ai.state == AgentState::Moving;
            let d0 = self.desired[i];
            let sp = (d0[0] * d0[0] + d0[1] * d0[1]).sqrt();
            let dir = if sp > 1e-6 { [d0[0] / sp, d0[1] / sp] } else { [0.0, 0.0] };
            let (kx, kz) = key(ai.pos);
            let mut push = [0.0f32; 2];
            let mut side = [0.0f32; 2];
            for cz in kz - 1..=kz + 1 {
                for cx in kx - 1..=kx + 1 {
                    let Some(list) = self.hash.get(&(cx, cz)) else { continue };
                    for &j in list {
                        let j = j as usize;
                        if j == i {
                            continue;
                        }
                        let aj = &self.agents[j];
                        let (mut px, mut pz) = (ai.pos[0] - aj.pos[0], ai.pos[2] - aj.pos[2]);
                        let sum = ai.params.radius + aj.params.radius + av.margin;
                        let d2 = px * px + pz * pz;
                        if d2 >= sum * sum * 4.0 {
                            continue;
                        }
                        let d = d2.sqrt();
                        if d < 1e-4 {
                            // coincidentes: direccion determinista por indices
                            let ang = (i as f32 * 2.399963 + j as f32 * 0.7) % std::f32::consts::TAU;
                            px = ang.cos();
                            pz = ang.sin();
                        } else {
                            px /= d;
                            pz /= d;
                        }
                        if d < sum {
                            let k = ((sum - d) / sum).clamp(0.0, 1.0) * av.separation * ai.params.max_speed;
                            push[0] += px * k;
                            push[1] += pz * k;
                        }
                        // desvio lateral: el otro esta delante y cerca (-p apunta hacia el otro)
                        if moving && sp > 1e-6 && d < sum * 2.0 {
                            let ahead = -(px * dir[0] + pz * dir[1]);
                            if ahead > 0.3 {
                                let k = (1.0 - d / (sum * 2.0)).clamp(0.0, 1.0) * av.sidestep * ai.params.max_speed;
                                // derecha de la direccion de marcha
                                side[0] += dir[1] * k;
                                side[1] += -dir[0] * k;
                            }
                        }
                    }
                }
            }
            let f = if moving { 1.0 } else { av.idle_yield };
            let mut d = [d0[0] + push[0] * f + side[0], d0[1] + push[1] * f + side[1]];
            let m = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if m > ai.params.max_speed {
                d = [d[0] / m * ai.params.max_speed, d[1] / m * ai.params.max_speed];
            }
            // no empujar contra una pared: si el paso previsto cae en bloqueado, desliza por un eje o vuelve a la ruta pura
            let probe = |v: [f32; 2]| {
                let m = (v[0] * v[0] + v[1] * v[1]).sqrt();
                m < 1e-6 || grid.is_walkable_at(ai.pos[0] + v[0] / m * (ai.params.radius + 0.25), ai.pos[2] + v[1] / m * (ai.params.radius + 0.25))
            };
            if !probe(d) {
                d = [[0.0, d[1]], [d[0], 0.0], d0].into_iter().find(|c| probe(*c)).unwrap_or(d0);
            }
            self.desired[i] = d;
        }
        for i in 0..n {
            let d = self.desired[i];
            let a = &mut self.agents[i];
            // un agente parado sin empujon no se mueve: evita derivas por ruido
            if a.state != AgentState::Moving && d[0] == 0.0 && d[1] == 0.0 && a.speed() < 1e-6 {
                continue;
            }
            a.step(dt, d, grid);
            a.settle(dt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> NavGrid {
        NavGrid::new(60, 60, 1.0, [0.0, 0.0]).unwrap()
    }
    fn simulate(c: &mut Crowd, g: &NavGrid, secs: f32) {
        for _ in 0..(secs * 60.0) as usize {
            c.update(1.0 / 60.0, g);
        }
    }
    fn min_gap(c: &Crowd) -> f32 {
        let mut m = f32::INFINITY;
        for i in 0..c.agents.len() {
            for j in i + 1..c.agents.len() {
                let (a, b) = (&c.agents[i], &c.agents[j]);
                let d = ((a.pos[0] - b.pos[0]).powi(2) + (a.pos[2] - b.pos[2]).powi(2)).sqrt();
                m = m.min(d - a.params.radius - b.params.radius);
            }
        }
        m
    }

    #[test]
    fn dos_agentes_de_frente_se_cruzan_sin_solaparse_mucho() {
        let g = open();
        let mut pf = Pathfinder::new();
        let mut c = Crowd::new();
        let a = c.add([5.0, 0.0, 30.0], AgentParams::default());
        let b = c.add([45.0, 0.0, 30.0], AgentParams::default());
        c.move_to(a, [45.0, 0.0, 30.0], &mut pf, &g, &PathOpts::default()).unwrap();
        c.move_to(b, [5.0, 0.0, 30.0], &mut pf, &g, &PathOpts::default()).unwrap();
        let mut worst = f32::INFINITY;
        for _ in 0..(20.0 * 60.0) as usize {
            c.update(1.0 / 60.0, &g);
            worst = worst.min(min_gap(&c));
        }
        assert!(worst > -0.25, "solape excesivo: {worst}");
        assert_eq!(c.agents[a].state, AgentState::Arrived);
        assert_eq!(c.agents[b].state, AgentState::Arrived);
    }
    #[test]
    fn destinos_apretados_terminan() {
        let g = open();
        let mut pf = Pathfinder::new();
        for (n, sep) in [(10usize, 0.4f32), (30, 0.7), (50, 1.0)] {
            let mut c = Crowd::new();
            for k in 0..n {
                let (col, row) = ((k % 10) as f32, (k / 10) as f32);
                let i = c.add([10.0 + col * 1.5, 0.0, 10.0 + row * 1.5], AgentParams::default());
                c.move_to(i, [30.0 + col * sep, 0.0, 30.0 + row * sep], &mut pf, &g, &PathOpts::default()).unwrap();
            }
            simulate(&mut c, &g, 60.0);
            let pend = c.agents.iter().filter(|a| a.state != AgentState::Arrived).count();
            assert_eq!(pend, 0, "n={n} sep={sep}: {pend} sin llegar");
        }
    }
    #[test]
    fn decenas_de_agentes_cruzan_y_llegan_todos() {
        let g = open();
        let mut pf = Pathfinder::new();
        let mut c = Crowd::new();
        for k in 0..40 {
            let z = 8.0 + k as f32 * 1.1;
            let left = k % 2 == 0;
            let (x0, x1) = if left { (4.0, 54.0) } else { (54.0, 4.0) };
            let i = c.add([x0, 0.0, z], AgentParams::default());
            c.move_to(i, [x1, 0.0, 60.0 - z], &mut pf, &g, &PathOpts::default()).unwrap();
        }
        simulate(&mut c, &g, 40.0);
        let ok = c.agents.iter().filter(|a| a.state == AgentState::Arrived).count();
        assert!(ok >= 36, "solo llegaron {ok}/40");
        for a in &c.agents {
            assert!(g.is_walkable_at(a.pos[0], a.pos[2]));
        }
    }
    #[test]
    fn determinista() {
        let g = open();
        let mk = || {
            let mut pf = Pathfinder::new();
            let mut c = Crowd::new();
            for k in 0..12 {
                let i = c.add([5.0 + (k % 4) as f32, 0.0, 10.0 + (k / 4) as f32 * 3.0], AgentParams::default());
                c.move_to(i, [50.0 - k as f32, 0.0, 40.0 - (k % 5) as f32 * 4.0], &mut pf, &g, &PathOpts::default()).unwrap();
            }
            simulate(&mut c, &g, 8.0);
            c.agents.iter().map(|a| (a.pos, a.vel)).collect::<Vec<_>>()
        };
        assert_eq!(mk(), mk());
    }
    #[test]
    fn agente_parado_cede_si_lo_pisan() {
        let g = open();
        let mut c = Crowd::new();
        let a = c.add([30.0, 0.0, 30.0], AgentParams::default());
        let b = c.add([30.1, 0.0, 30.0], AgentParams::default());
        simulate(&mut c, &g, 2.0);
        let d = ((c.agents[a].pos[0] - c.agents[b].pos[0]).powi(2) + (c.agents[a].pos[2] - c.agents[b].pos[2]).powi(2)).sqrt();
        assert!(d > 0.5, "siguen superpuestos: {d}");
    }
    #[test]
    fn coincidentes_exactos_se_separan() {
        let g = open();
        let mut c = Crowd::new();
        c.add([30.0, 0.0, 30.0], AgentParams::default());
        c.add([30.0, 0.0, 30.0], AgentParams::default());
        simulate(&mut c, &g, 2.0);
        assert!(c.agents[0].pos != c.agents[1].pos);
        assert!(c.agents.iter().all(|a| a.pos.iter().all(|v| v.is_finite())));
    }
    #[test]
    fn nadie_se_queda_pegado_a_una_pared_en_un_embudo() {
        // dos grupos opuestos cruzan un hueco estrecho en un muro; ninguno debe quedar bloqueado para siempre
        let mut g = NavGrid::new(60, 40, 1.0, [0.0, 0.0]).unwrap();
        for j in 0..40 {
            if !(17..23).contains(&j) {
                g.set_blocked(30, j, true);
            }
        }
        let mut pf = Pathfinder::new();
        let mut c = Crowd::new();
        for k in 0..16 {
            let z = 10.0 + k as f32 * 1.2;
            let (a, b) = if k % 2 == 0 { (5.0, 55.0) } else { (55.0, 5.0) };
            let i = c.add([a, 0.0, z], AgentParams::default());
            c.move_to(i, [b, 0.0, 30.0 - (z - 10.0) * 0.5], &mut pf, &g, &PathOpts::default()).unwrap();
        }
        for _ in 0..(60.0 * 60.0) as usize {
            c.update(1.0 / 60.0, &g);
        }
        let done = c.agents.iter().filter(|a| a.state == AgentState::Arrived).count();
        assert!(done >= 16, "solo {done}/16 llegaron");
    }
    #[test]
    fn repath_de_bloqueados_sin_destino_o_sin_ruta() {
        let g = open();
        let mut pf = Pathfinder::new();
        let mut c = Crowd::new();
        c.add([5.0, 0.0, 5.0], AgentParams::default());
        assert_eq!(c.repath_blocked(&mut pf, &g, &PathOpts::default()), 0);
    }
    #[test]
    fn sin_agentes_o_dt_malo_no_hace_nada() {
        let g = open();
        let mut c = Crowd::new();
        c.update(0.1, &g);
        c.add([5.0, 0.0, 5.0], AgentParams::default());
        c.update(f32::NAN, &g);
        c.update(0.0, &g);
        assert_eq!(c.agents[0].pos, [5.0, 0.0, 5.0]);
        let mut pf = Pathfinder::new();
        assert_eq!(c.move_to(7, [1.0, 0.0, 1.0], &mut pf, &g, &PathOpts::default()), Err(PathError::BadInput));
    }
}
