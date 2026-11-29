//! Estado de juego: personaje (cápsula de `collide`), cámara en tercera persona o libre, triggers y respawn.
//! No toca la GPU: se prueba con mallas de colisión construidas en código.

use collide::{CollisionWorld, Controller, ControllerParams, InstancedColliders, Ray, TriMesh, TriSource};
use glam::{Mat4, Vec3};
use render::map::MapTrigger;

/// Entrada de un fotograma. Ejes en [-1, 1].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Input {
    pub fwd: f32,
    pub right: f32,
    /// Solo cámara libre: subir/bajar.
    pub up: f32,
    pub jump: bool,
    /// Tecla o botón de acción mantenido (la pulsación se detecta fuera, con `interact::Edge`).
    pub interact: bool,
}

/// Velocidad de carrera del personaje (m/s) y de la cámara libre.
pub const RUN_SPEED: f32 = 5.5;
pub const FREE_SPEED: f32 = 12.0;
/// Por debajo de esta altura se vuelve al spawn (se cayó del mapa).
pub const VOID_Y: f32 = -60.0;

fn cv(v: Vec3) -> collide::Vec3 {
    collide::Vec3::new(v.x, v.y, v.z)
}
fn gv(v: collide::Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub struct Game {
    mesh: CollisionWorld,
    pub ctrl: Controller,
    spawn: Vec3,
    /// Orientación del personaje: el frente es (sin h, 0, cos h).
    pub heading: f32,
    /// Cámara orbital: dirección desde el objetivo hacia el ojo = (sin yaw cos p, sin p, cos yaw cos p).
    pub cam_yaw: f32,
    pub cam_pitch: f32,
    pub cam_dist: f32,
    /// Altura (m) sobre los pies a la que mira la cámara orbital.
    pub cam_height: f32,
    pub free: bool,
    free_eye: Vec3,
    acc: f32,
    triggers: Vec<MapTrigger>,
    inside: Vec<bool>,
    pub time: f32,
}

impl Game {
    /// `spawn`: posición y yaw (0 = mira a +Z). El personaje cae desde ahí hasta el suelo.
    pub fn new(mesh: TriMesh, triggers: Vec<MapTrigger>, spawn: Vec3, spawn_yaw: f32) -> Game {
        Self::with_world(CollisionWorld::new(mesh, InstancedColliders::new()), triggers, spawn, spawn_yaw)
    }
    /// Como `new`, con colisión estática + modelos instanciados (BVH compartido).
    pub fn with_world(mesh: CollisionWorld, triggers: Vec<MapTrigger>, spawn: Vec3, spawn_yaw: f32) -> Game {
        let n = triggers.len();
        Game {
            mesh,
            ctrl: Controller::new(cv(spawn), ControllerParams::default()),
            spawn,
            heading: spawn_yaw,
            // la cámara se coloca detrás del personaje
            cam_yaw: spawn_yaw + std::f32::consts::PI,
            cam_pitch: 18f32.to_radians(),
            cam_dist: 5.0,
            cam_height: 1.4,
            free: false,
            free_eye: Vec3::ZERO,
            acc: 0.0,
            triggers,
            inside: vec![false; n],
            time: 0.0,
        }
    }

    /// Posición de los pies.
    pub fn pos(&self) -> Vec3 {
        gv(self.ctrl.pos)
    }

    /// Gira la cámara (radianes). Con la cámara orbital, arrastrar el ratón a la derecha gira a la derecha.
    pub fn look(&mut self, dyaw: f32, dpitch: f32) {
        self.cam_yaw -= dyaw;
        self.cam_pitch = (self.cam_pitch + dpitch).clamp(-12f32.to_radians(), 80f32.to_radians());
    }

    fn orbit_dir(&self) -> Vec3 {
        let (y, p) = (self.cam_yaw, self.cam_pitch);
        Vec3::new(y.sin() * p.cos(), p.sin(), y.cos() * p.cos())
    }

    /// Alterna la cámara libre (F3); al activarla parte de la posición de la cámara actual.
    pub fn toggle_free(&mut self) {
        if !self.free {
            self.free_eye = self.camera_eye_target().0;
        }
        self.free = !self.free;
    }

    /// Ojo y objetivo de la cámara actual.
    pub fn camera_eye_target(&self) -> (Vec3, Vec3) {
        let d = self.orbit_dir();
        if self.free {
            return (self.free_eye, self.free_eye - d);
        }
        let target = self.pos() + Vec3::Y * self.cam_height;
        // acercar la cámara si hay geometría entre el personaje y el ojo
        let ray = Ray { origin: cv(target), dir: cv(d) };
        let dist = match self.mesh.raycast(&ray, self.cam_dist) {
            Some(h) => (h.t - 0.25).max(0.4),
            None => self.cam_dist,
        };
        (target + d * dist, target)
    }

    pub fn camera(&self) -> render::Camera {
        let (eye, target) = self.camera_eye_target();
        render::Camera { eye, target, near: 0.1, far: 300.0, fov_y: 55f32.to_radians() }
    }

    /// Matriz de modelo del personaje (pies en el origen del modelo).
    pub fn player_xf(&self) -> Mat4 {
        Mat4::from_rotation_translation(glam::Quat::from_rotation_y(self.heading), self.pos())
    }

    /// Avanza `dt` segundos (paso fijo interno de 60 Hz). Devuelve los eventos de triggers recién disparados.
    pub fn update(&mut self, dt: f32, inp: &Input) -> Vec<String> {
        self.time += dt;
        let (fwd, right) = (Vec3::new(-self.cam_yaw.sin(), 0.0, -self.cam_yaw.cos()), Vec3::new(self.cam_yaw.cos(), 0.0, -self.cam_yaw.sin()));
        if self.free {
            let d = -self.orbit_dir();
            let v = d * inp.fwd + right * inp.right + Vec3::Y * inp.up;
            self.free_eye += v.normalize_or_zero() * FREE_SPEED * dt * v.length().min(1.0);
            return vec![];
        }
        let wish = fwd * inp.fwd + right * inp.right;
        let vel = if wish.length_squared() > 1e-6 { wish.normalize() * RUN_SPEED } else { Vec3::ZERO };
        if vel != Vec3::ZERO {
            // girar el personaje hacia donde camina (suavizado)
            let target = vel.x.atan2(vel.z);
            let mut d = (target - self.heading + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            d *= (dt * 14.0).min(1.0);
            self.heading += d;
        }
        self.ctrl.advance(&self.mesh, &mut self.acc, dt, cv(vel), inp.jump);
        if self.ctrl.pos.y < VOID_Y {
            self.ctrl = Controller::new(cv(self.spawn), self.ctrl.params);
        }
        // triggers: dispara al entrar (flanco), se rearma al salir
        let body = self.pos() + Vec3::Y * 0.9;
        let mut ev = vec![];
        for (i, t) in self.triggers.iter().enumerate() {
            let now = t.contains(body);
            if now && !self.inside[i] {
                ev.push(t.event.clone());
            }
            self.inside[i] = now;
        }
        ev
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render::terrain::Terrain;

    fn tri_mesh(pos: &[[f32; 3]], idx: &[u32]) -> TriMesh {
        let p: Vec<collide::Vec3> = pos.iter().map(|v| collide::Vec3::new(v[0], v[1], v[2])).collect();
        TriMesh::new(&p, idx)
    }
    fn caja(lo: Vec3, hi: Vec3) -> (Vec<[f32; 3]>, Vec<u32>) {
        let c = (lo + hi) * 0.5;
        render::map::box_triangles((hi - lo) * 0.5, Mat4::from_translation(c))
    }
    fn suelo_y_cajas(cajas: &[(Vec3, Vec3)]) -> TriMesh {
        let (mut p, mut i) = caja(Vec3::new(-40.0, -1.0, -40.0), Vec3::new(40.0, 0.0, 40.0));
        for (lo, hi) in cajas {
            let (cp, ci) = caja(*lo, *hi);
            let base = p.len() as u32;
            p.extend(cp);
            i.extend(ci.into_iter().map(|x| x + base));
        }
        tri_mesh(&p, &i)
    }
    fn correr(g: &mut Game, secs: f32, inp: Input) -> Vec<String> {
        (0..(secs * 60.0) as usize).flat_map(|_| g.update(1.0 / 60.0, &inp)).collect()
    }
    const ADELANTE: Input = Input { fwd: 1.0, right: 0.0, up: 0.0, jump: false, interact: false };

    #[test]
    fn dos_instancias_del_mismo_modelo_sostienen_al_jugador() {
        // un modelo (caja de 1x0.5x1 de semiancho) compartido, dos instancias a distinta altura
        let (p, i) = caja(Vec3::new(-1.0, -0.5, -1.0), Vec3::new(1.0, 0.0, 1.0));
        let cp: Vec<collide::Vec3> = p.iter().map(|v| collide::Vec3::new(v[0], v[1], v[2])).collect();
        let xf = |t: Vec3| Mat4::from_translation(t).to_cols_array_2d();
        for (x, y) in [(0.0, 3.0), (30.0, 7.0)] {
            let mut inst2 = InstancedColliders::new();
            let m2 = inst2.add_model(&cp, &i);
            inst2.add_instance(m2, xf(Vec3::new(0.0, 3.0, 0.0)), 0).unwrap();
            inst2.add_instance(m2, xf(Vec3::new(30.0, 7.0, 0.0)), 1).unwrap();
            let mut g = Game::with_world(CollisionWorld::new(TriMesh::new(&[], &[]), inst2), vec![], Vec3::new(x, y + 1.5, 0.0), 0.0);
            correr(&mut g, 1.0, Input::default());
            assert!(g.ctrl.grounded && (g.pos().y - y).abs() < 0.05, "x={x} pos={:?}", g.pos());
        }
    }

    #[test]
    fn camina_hacia_delante_de_la_camara() {
        let mut g = Game::new(suelo_y_cajas(&[]), vec![], Vec3::new(0.0, 0.5, 0.0), 0.0);
        correr(&mut g, 0.5, Input::default());
        assert!(g.ctrl.grounded);
        // spawn_yaw 0 => el personaje mira a +Z y la cámara está detrás, así que "adelante" es +Z
        correr(&mut g, 2.0, ADELANTE);
        assert!(g.pos().z > 10.0 && g.pos().x.abs() < 0.1, "{:?}", g.pos());
        assert!((g.pos().y).abs() < 0.02);
    }

    #[test]
    fn choca_con_la_pared_y_no_la_atraviesa() {
        let pared = (Vec3::new(-10.0, 0.0, 6.0), Vec3::new(10.0, 4.0, 7.0));
        let mut g = Game::new(suelo_y_cajas(&[pared]), vec![], Vec3::new(0.0, 0.5, 0.0), 0.0);
        correr(&mut g, 3.0, ADELANTE);
        assert!(g.pos().z < 6.0 - 0.3 + 0.01 && g.pos().z > 5.0, "{:?}", g.pos());
    }

    #[test]
    fn salto_sube_y_vuelve() {
        let mut g = Game::new(suelo_y_cajas(&[]), vec![], Vec3::new(0.0, 0.5, 0.0), 0.0);
        correr(&mut g, 0.5, Input::default());
        let mut max_y = 0.0f32;
        for k in 0..90 {
            g.update(1.0 / 60.0, &Input { jump: k == 0, ..Default::default() });
            max_y = max_y.max(g.pos().y);
        }
        assert!(max_y > 0.5 && g.ctrl.grounded, "max {max_y}");
    }

    #[test]
    fn trigger_se_dispara_una_vez_al_entrar() {
        let t = MapTrigger { name: "z".into(), event: "entrada".into(), center: Vec3::new(0.0, 1.0, 4.0), half: Vec3::new(2.0, 1.5, 0.5), rot: glam::Quat::IDENTITY };
        let mut g = Game::new(suelo_y_cajas(&[]), vec![t], Vec3::new(0.0, 0.5, 0.0), 0.0);
        let ev = correr(&mut g, 2.0, ADELANTE);
        assert_eq!(ev, vec!["entrada".to_string()]);
    }

    #[test]
    fn sigue_el_relieve_del_terreno() {
        // terreno procedural del mapa claro (sin estanque ni meseta): la altura de los pies coincide con la del terreno
        let t = Terrain::new(46.0, 250, 7, 0.55, 3.5);
        let (v, idx) = t.build();
        let tris: Vec<u32> = render::proc::strip_to_tris(&idx).into_iter().flatten().collect();
        let pos: Vec<[f32; 3]> = v.iter().map(|x| x.pos).collect();
        let mut g = Game::new(tri_mesh(&pos, &tris), vec![], Vec3::new(-20.0, t.height(-20.0, -20.0) + 1.0, -20.0), 0.0);
        correr(&mut g, 0.5, Input::default());
        let mut maxerr = 0.0f32;
        for _ in 0..180 {
            g.update(1.0 / 60.0, &ADELANTE);
            let p = g.pos();
            maxerr = maxerr.max((p.y - t.height(p.x, p.z)).abs());
        }
        assert!(g.pos().z > -20.0 + 8.0, "{:?}", g.pos());
        assert!(maxerr < 0.15, "error de altura {maxerr}");
    }

    #[test]
    fn camara_se_acerca_si_hay_pared() {
        let pared = (Vec3::new(-10.0, 0.0, -3.0), Vec3::new(10.0, 6.0, -2.5));
        // personaje mirando a +Z; la cámara queda detrás (-Z) a 5 m, pero la pared está a ~3 m
        let g = Game::new(suelo_y_cajas(&[pared]), vec![], Vec3::new(0.0, 0.0, 0.0), 0.0);
        let (eye, target) = g.camera_eye_target();
        assert!((eye - target).length() <= 5.0 + 1e-3);
        let mut g = g;
        correr(&mut g, 0.5, Input::default());
        let (eye, target) = g.camera_eye_target();
        assert!((eye - target).length() < 3.5, "{}", (eye - target).length());
    }

    #[test]
    fn camara_libre_vuela_sin_mover_al_personaje() {
        let mut g = Game::new(suelo_y_cajas(&[]), vec![], Vec3::new(0.0, 0.5, 0.0), 0.0);
        correr(&mut g, 0.5, Input::default());
        let p0 = g.pos();
        g.toggle_free();
        let e0 = g.camera_eye_target().0;
        correr(&mut g, 1.0, ADELANTE);
        assert_eq!(g.pos(), p0);
        assert!((g.camera_eye_target().0 - e0).length() > 5.0);
    }
}
