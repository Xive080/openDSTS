//! Seguidor de ruta determinista: velocidad maxima, aceleracion limitada y llegada suave.
use crate::grid::NavGrid;

/// Parametros de un agente.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AgentParams {
    /// Radio de cuerpo (para evitacion entre agentes).
    pub radius: f32,
    /// Velocidad maxima (m/s).
    pub max_speed: f32,
    /// Aceleracion maxima (m/s^2); tambien fija la frenada de llegada.
    pub accel: f32,
    /// Distancia al destino final en la que se considera llegado.
    pub stop_dist: f32,
    /// Distancia a un punto intermedio para pasar al siguiente.
    pub waypoint_tol: f32,
}
impl Default for AgentParams {
    fn default() -> Self {
        AgentParams { radius: 0.35, max_speed: 3.0, accel: 12.0, stop_dist: 0.05, waypoint_tol: 0.25 }
    }
}
impl AgentParams {
    /// Sustituye valores invalidos (no finitos, negativos, cero) por los de por defecto.
    pub fn sanitized(self) -> AgentParams {
        let d = AgentParams::default();
        let ok = |v: f32, def: f32| if v.is_finite() && v > 1e-6 { v } else { def };
        AgentParams { radius: ok(self.radius, d.radius), max_speed: ok(self.max_speed, d.max_speed), accel: ok(self.accel, d.accel), stop_dist: ok(self.stop_dist, d.stop_dist), waypoint_tol: ok(self.waypoint_tol, d.waypoint_tol) }
    }
}

/// Estado del agente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    /// Sin ruta.
    Idle,
    /// Siguiendo una ruta.
    Moving,
    /// Llego al final de la ultima ruta.
    Arrived,
    /// Lleva demasiado tiempo sin avanzar (bloqueado por otros agentes o geometria): conviene recalcular la ruta.
    Blocked,
}

/// Segundos sin avanzar antes de pasar a `Blocked`.
pub const BLOCKED_AFTER: f32 = 1.5;

/// Agente que sigue una ruta sobre una [`NavGrid`].
#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    pub pos: [f32; 3],
    /// Velocidad en el plano (x, z).
    pub vel: [f32; 2],
    pub params: AgentParams,
    pub state: AgentState,
    path: Vec<[f32; 3]>,
    next: usize,
    stuck: f32,
    near: f32,
}

impl Agent {
    pub fn new(pos: [f32; 3], params: AgentParams) -> Agent {
        let pos = if pos.iter().all(|v| v.is_finite()) { pos } else { [0.0; 3] };
        Agent { pos, vel: [0.0; 2], params: params.sanitized(), state: AgentState::Idle, path: vec![], next: 0, stuck: 0.0, near: 0.0 }
    }
    /// Ruta actual (puntos pendientes e ya recorridos).
    pub fn path(&self) -> &[[f32; 3]] {
        &self.path
    }
    /// Indice del siguiente punto objetivo.
    pub fn next_index(&self) -> usize {
        self.next
    }
    /// Destino final de la ruta actual.
    pub fn goal(&self) -> Option<[f32; 3]> {
        self.path.last().copied()
    }
    /// Empieza a seguir una ruta (ignora puntos no finitos; ruta vacia = parar).
    pub fn set_path(&mut self, points: &[[f32; 3]]) {
        let old = self.goal();
        self.path = points.iter().copied().filter(|p| p.iter().all(|v| v.is_finite())).collect();
        // un recalculo hacia el mismo destino conserva el tiempo cerca de el
        let same = matches!((old, self.goal()), (Some(a), Some(b)) if (a[0] - b[0]).abs() < 0.01 && (a[2] - b[2]).abs() < 0.01);
        // el primer punto suele ser la posicion actual
        self.next = if self.path.len() > 1 { 1 } else { 0 };
        self.stuck = 0.0;
        if !same {
            self.near = 0.0;
        }
        self.state = if self.path.is_empty() { AgentState::Idle } else { AgentState::Moving };
    }
    /// Cancela la ruta (conserva la inercia; frena en los siguientes pasos).
    pub fn stop(&mut self) {
        self.path.clear();
        self.next = 0;
        self.state = AgentState::Idle;
    }
    pub fn speed(&self) -> f32 {
        (self.vel[0] * self.vel[0] + self.vel[1] * self.vel[1]).sqrt()
    }

    /// Si conviene recalcular la ruta: esta `Blocked`, o (en marcha) ya no hay linea de vision navegable hasta el
    /// siguiente punto, por ejemplo tras un empujon de otros agentes.
    pub fn needs_repath(&self, grid: &NavGrid) -> bool {
        match self.state {
            AgentState::Blocked => true,
            AgentState::Moving => {
                let t = self.path[self.next];
                !grid.line_of_sight([self.pos[0], self.pos[2]], [t[0], t[2]])
            }
            _ => false,
        }
    }
    /// Llegada tolerante: cerca del destino final (3 radios) la tolerancia crece 0.25 m por segundo, de modo que
    /// agentes con destinos apretados (que se empujan entre si) acaban parandose en vez de oscilar.
    pub(crate) fn settle(&mut self, dt: f32) {
        if self.state != AgentState::Moving || self.path.is_empty() || self.next != self.path.len() - 1 {
            return;
        }
        let t = self.path[self.next];
        let d = ((t[0] - self.pos[0]).powi(2) + (t[2] - self.pos[2]).powi(2)).sqrt();
        if d > 3.0 * self.params.radius {
            return;
        }
        self.near += dt;
        if d <= self.params.stop_dist + 0.25 * self.near {
            self.vel = [0.0; 2];
            self.state = AgentState::Arrived;
            self.stuck = 0.0;
        }
    }
    /// Velocidad deseada hacia la ruta (avanza de punto intermedio y frena al llegar al final).
    pub fn desired_velocity(&mut self) -> [f32; 2] {
        if self.state != AgentState::Moving {
            return [0.0; 2];
        }
        let last = self.path.len() - 1;
        while self.next < last {
            let t = self.path[self.next];
            let d = ((t[0] - self.pos[0]).powi(2) + (t[2] - self.pos[2]).powi(2)).sqrt();
            if d <= self.params.waypoint_tol {
                self.next += 1;
            } else {
                break;
            }
        }
        let t = self.path[self.next];
        let (dx, dz) = (t[0] - self.pos[0], t[2] - self.pos[2]);
        let d = (dx * dx + dz * dz).sqrt();
        if d < 1e-6 {
            return [0.0; 2];
        }
        let mut speed = self.params.max_speed;
        if self.next == last {
            // frenada cinematica: v = sqrt(2 a d)
            speed = speed.min((2.0 * self.params.accel * d).sqrt());
        }
        [dx / d * speed, dz / d * speed]
    }

    /// Integra un paso con la velocidad deseada `desired` (la evitacion ya aplicada). Respeta la rejilla: si el destino
    /// del paso no es transitable desliza por un eje o se detiene.
    pub fn step(&mut self, dt: f32, desired: [f32; 2], grid: &NavGrid) {
        if !(dt.is_finite() && dt > 0.0) {
            return;
        }
        let a = self.params.accel * dt;
        let (mut dvx, mut dvz) = (desired[0] - self.vel[0], desired[1] - self.vel[1]);
        let dv = (dvx * dvx + dvz * dvz).sqrt();
        if dv > a {
            dvx *= a / dv;
            dvz *= a / dv;
        }
        self.vel[0] += dvx;
        self.vel[1] += dvz;
        let sp = self.speed();
        if sp > self.params.max_speed {
            let k = self.params.max_speed / sp;
            self.vel[0] *= k;
            self.vel[1] *= k;
        }
        // llegada: si el paso alcanza o sobrepasa el final, se coloca en el
        if self.state == AgentState::Moving && self.next == self.path.len() - 1 {
            let t = self.path[self.next];
            let (dx, dz) = (t[0] - self.pos[0], t[2] - self.pos[2]);
            let d = (dx * dx + dz * dz).sqrt();
            if d <= self.params.stop_dist || (self.speed() * dt >= d && self.speed() < self.params.max_speed * 0.6) {
                if grid.is_walkable_at(t[0], t[2]) || d <= self.params.stop_dist {
                    self.pos = [t[0], grid.ground_at(t[0], t[2]).unwrap_or(t[1]), t[2]];
                }
                self.vel = [0.0; 2];
                self.state = AgentState::Arrived;
                self.stuck = 0.0;
                return;
            }
        }
        let before = self.pos;
        let (nx, nz) = (self.pos[0] + self.vel[0] * dt, self.pos[2] + self.vel[1] * dt);
        if self.try_move(nx, nz, grid) {
        } else if self.try_move(nx, self.pos[2], grid) {
            self.vel[1] = 0.0;
        } else if self.try_move(self.pos[0], nz, grid) {
            self.vel[0] = 0.0;
        } else {
            self.vel = [0.0; 2];
        }
        // deteccion de bloqueo
        if self.state == AgentState::Moving {
            let want = (desired[0] * desired[0] + desired[1] * desired[1]).sqrt();
            let moved = ((self.pos[0] - before[0]).powi(2) + (self.pos[2] - before[2]).powi(2)).sqrt() / dt;
            if want > 0.3 * self.params.max_speed && moved < 0.1 * self.params.max_speed {
                self.stuck += dt;
                if self.stuck >= BLOCKED_AFTER {
                    self.state = AgentState::Blocked;
                }
            } else {
                self.stuck = 0.0;
            }
        }
    }

    fn try_move(&mut self, x: f32, z: f32, grid: &NavGrid) -> bool {
        let Some(y) = grid.ground_at(x, z) else { return false };
        if let Some(cur_y) = grid.ground_at(self.pos[0], self.pos[2]) {
            if (y - cur_y).abs() > grid.max_step {
                return false;
            }
        }
        self.pos = [x, y, z];
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> NavGrid {
        NavGrid::new(40, 40, 1.0, [0.0, 0.0]).unwrap()
    }
    fn run(a: &mut Agent, g: &NavGrid, secs: f32) {
        for _ in 0..(secs * 60.0) as usize {
            let d = a.desired_velocity();
            a.step(1.0 / 60.0, d, g);
        }
    }

    #[test]
    fn llega_y_se_para_en_el_destino() {
        let g = open();
        let mut a = Agent::new([1.0, 0.0, 1.0], AgentParams::default());
        a.set_path(&[[1.0, 0.0, 1.0], [10.0, 0.0, 1.0], [10.0, 0.0, 8.0]]);
        assert_eq!(a.state, AgentState::Moving);
        run(&mut a, &g, 10.0);
        assert_eq!(a.state, AgentState::Arrived);
        assert_eq!(a.vel, [0.0, 0.0]);
        assert!((a.pos[0] - 10.0).abs() < 0.06 && (a.pos[2] - 8.0).abs() < 0.06, "{:?}", a.pos);
    }
    #[test]
    fn no_supera_la_velocidad_maxima_ni_la_aceleracion() {
        let g = open();
        let p = AgentParams { max_speed: 2.0, accel: 4.0, ..Default::default() };
        let mut a = Agent::new([1.0, 0.0, 1.0], p);
        a.set_path(&[[1.0, 0.0, 1.0], [30.0, 0.0, 1.0]]);
        let mut prev = 0.0f32;
        for _ in 0..600 {
            let d = a.desired_velocity();
            a.step(1.0 / 60.0, d, &g);
            assert!(a.speed() <= 2.0 + 1e-4);
            assert!(a.speed() - prev <= 4.0 / 60.0 + 1e-4, "salto de velocidad");
            prev = a.speed();
        }
    }
    #[test]
    fn frena_antes_de_llegar_sin_rebotar() {
        let g = open();
        let mut a = Agent::new([1.0, 0.0, 1.0], AgentParams::default());
        a.set_path(&[[1.0, 0.0, 1.0], [20.0, 0.0, 1.0]]);
        let mut max_x = 0.0f32;
        for _ in 0..900 {
            let d = a.desired_velocity();
            a.step(1.0 / 60.0, d, &g);
            max_x = max_x.max(a.pos[0]);
        }
        assert!(max_x <= 20.05, "paso del destino: {max_x}");
        assert_eq!(a.state, AgentState::Arrived);
    }
    #[test]
    fn determinista() {
        let g = open();
        let mk = || {
            let mut a = Agent::new([1.0, 0.0, 1.0], AgentParams::default());
            a.set_path(&[[1.0, 0.0, 1.0], [12.0, 0.0, 5.0], [3.0, 0.0, 20.0]]);
            run(&mut a, &g, 4.0);
            a
        };
        assert_eq!(mk(), mk());
    }
    #[test]
    fn no_entra_en_celdas_bloqueadas_y_se_marca_bloqueado() {
        let mut g = open();
        for j in 0..40 {
            g.set_blocked(10, j, true);
        }
        let mut a = Agent::new([5.0, 0.0, 5.0], AgentParams::default());
        a.set_path(&[[5.0, 0.0, 5.0], [20.0, 0.0, 5.0]]); // ruta ciega que atraviesa la pared
        run(&mut a, &g, 6.0);
        assert!(a.pos[0] < 10.0, "no atraviesa: {:?}", a.pos);
        assert_eq!(a.state, AgentState::Blocked);
    }
    #[test]
    fn entradas_invalidas_no_rompen() {
        let g = open();
        let mut a = Agent::new([f32::NAN, 0.0, 0.0], AgentParams { radius: -1.0, max_speed: f32::NAN, accel: 0.0, stop_dist: 0.0, waypoint_tol: -3.0 });
        assert_eq!(a.pos, [0.0; 3]);
        assert!(a.params.max_speed > 0.0 && a.params.accel > 0.0);
        a.set_path(&[[f32::NAN, 0.0, 0.0]]);
        assert_eq!(a.state, AgentState::Idle);
        a.set_path(&[]);
        assert_eq!(a.desired_velocity(), [0.0; 2]);
        a.step(f32::NAN, [1.0, 1.0], &g);
        a.step(-1.0, [1.0, 1.0], &g);
        assert_eq!(a.vel, [0.0; 2]);
    }
    #[test]
    fn sigue_la_altura_del_suelo() {
        let mut g = open();
        for j in 0..40 {
            for i in 10..40 {
                g.set_height(i, j, 0.3);
            }
        }
        let mut a = Agent::new([5.0, 0.0, 5.0], AgentParams::default());
        a.set_path(&[[5.0, 0.0, 5.0], [20.0, 0.3, 5.0]]);
        run(&mut a, &g, 8.0);
        assert!((a.pos[1] - 0.3).abs() < 1e-4);
    }
    #[test]
    fn stop_cancela() {
        let g = open();
        let mut a = Agent::new([5.0, 0.0, 5.0], AgentParams::default());
        a.set_path(&[[5.0, 0.0, 5.0], [20.0, 0.0, 5.0]]);
        run(&mut a, &g, 0.5);
        a.stop();
        run(&mut a, &g, 1.0);
        assert_eq!(a.state, AgentState::Idle);
    }
}
