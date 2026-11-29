//! Estado de juego: personaje (cápsula de `collide`), cámara (un [`CamDirector`] con el `CameraRig`: tercera persona por
//! defecto, o primera, fija por zonas, lateral e isométrica) o cámara libre, triggers y respawn.
//! No toca la GPU: se prueba con mallas de colisión construidas en código.

use crate::cam_glue::{CamDirector, CamOpts, MeshCollider};
use camera::CameraCtx;
use collide::{CollisionWorld, Controller, ControllerParams, InstancedColliders, TriMesh};
use glam::{Mat4, Vec3};
use render::map::MapTrigger;
use std::cell::RefCell;
use std::rc::Rc;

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
    /// Apuntado de la cámara que mueve el ratón/mando: la dirección desde el objetivo hacia el ojo es
    /// (sin yaw cos p, sin p, cos yaw cos p). `cam_pitch` positivo = ojo por encima (mira hacia abajo).
    pub cam_yaw: f32,
    pub cam_pitch: f32,
    /// Cámara del juego (modos, zonas, rutas, efectos). Compartida con el anfitrión de comandos de los guiones.
    pub cam: Rc<RefCell<CamDirector>>,
    pub free: bool,
    free_eye: Vec3,
    acc: f32,
    triggers: Vec<MapTrigger>,
    inside: Vec<bool>,
    pub time: f32,
    cam_vel: Vec3,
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
            cam: Rc::new(RefCell::new(CamDirector::new(CamOpts::default(), spawn))),
            free: false,
            free_eye: Vec3::ZERO,
            acc: 0.0,
            triggers,
            inside: vec![false; n],
            time: 0.0,
            cam_vel: Vec3::ZERO,
        }
        .with_first_camera_frame()
    }

    /// Sustituye la cámara del juego (opciones de línea de órdenes, zonas del mapa) y la coloca sin transición.
    pub fn set_camera(&mut self, d: Rc<RefCell<CamDirector>>) {
        self.cam = d;
        let _ = self.with_first_camera_frame_ref();
    }
    fn with_first_camera_frame(mut self) -> Game {
        self.with_first_camera_frame_ref();
        self
    }
    fn with_first_camera_frame_ref(&mut self) {
        let col = MeshCollider(&self.mesh);
        let ctx = self.camera_ctx(&col);
        let body = self.pos() + Vec3::Y * 0.9;
        self.cam.borrow_mut().update(&ctx, 0.0, body);
    }
    fn camera_ctx<'a>(&self, col: &'a MeshCollider<'a>) -> CameraCtx<'a> {
        CameraCtx {
            target_pos: self.pos(),
            target_forward: Vec3::new(self.heading.sin(), 0.0, self.heading.cos()),
            target_velocity: self.cam_vel,
            target_height: self.ctrl.params.height,
            aim_yaw: self.cam_yaw,
            aim_pitch: -self.cam_pitch,
            time: self.time,
            collider: col,
        }
    }
    /// ¿Hay que ocultar el modelo del jugador (y su sombra)? Lo pide la cámara (primera persona) si el juego lo permite.
    pub fn hide_player(&self) -> bool {
        self.cam.borrow().hide_target()
    }
    /// Yaw con el que se interpreta el movimiento: el apuntado en tercera/primera persona y órbita; en las demás
    /// cámaras, la dirección horizontal de la propia cámara.
    fn move_yaw(&self) -> f32 {
        let d = self.cam.borrow();
        match d.kind() {
            "third_person" | "first_person" | "orbit" => self.cam_yaw,
            _ => {
                let f = d.pose.forward();
                if f.x.abs() + f.z.abs() > 0.05 { (-f.x).atan2(-f.z) } else { self.cam_yaw }
            }
        }
    }

    /// Posición de los pies.
    pub fn pos(&self) -> Vec3 {
        gv(self.ctrl.pos)
    }

    /// Gira la cámara (radianes). Con la cámara orbital, arrastrar el ratón a la derecha gira a la derecha.
    pub fn look(&mut self, dyaw: f32, dpitch: f32) {
        self.cam_yaw -= dyaw;
        // primera persona mira hasta casi la vertical; las demás conservan los límites orbitales de siempre
        let (lo, hi) = if self.cam.borrow().kind() == "first_person" { (-85f32, 85f32) } else { (-12f32, 80f32) };
        self.cam_pitch = (self.cam_pitch + dpitch).clamp(lo.to_radians(), hi.to_radians());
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
        let p = self.cam.borrow().pose;
        (p.eye, p.target)
    }

    /// Cámara de render: la del rig (con sus efectos) o, con F7, la libre.
    pub fn camera(&self) -> render::Camera {
        if self.free {
            let (eye, target) = self.camera_eye_target();
            return render::Camera { eye, target, near: 0.1, far: 300.0, fov_y: 55f32.to_radians(), projection: Default::default(), roll: 0.0 };
        }
        self.cam.borrow().pose.to_render()
    }

    /// Matriz de modelo del personaje (pies en el origen del modelo).
    pub fn player_xf(&self) -> Mat4 {
        Mat4::from_rotation_translation(glam::Quat::from_rotation_y(self.heading), self.pos())
    }

    /// Avanza `dt` segundos (paso fijo interno de 60 Hz). Devuelve los eventos de triggers recién disparados.
    pub fn update(&mut self, dt: f32, inp: &Input) -> Vec<String> {
        self.time += dt;
        let my = self.move_yaw();
        let (fwd, right) = (Vec3::new(-my.sin(), 0.0, -my.cos()), Vec3::new(my.cos(), 0.0, -my.sin()));
        let before = self.pos();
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
        if dt > 0.0 {
            self.cam_vel = (self.pos() - before) / dt;
        }
        {
            let col = MeshCollider(&self.mesh);
            let ctx = self.camera_ctx(&col);
            self.cam.borrow_mut().update(&ctx, dt, body);
        }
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
        let mut g = Game::new(suelo_y_cajas(&[pared]), vec![], Vec3::new(0.0, 0.0, 0.0), 0.0);
        // distancia del ojo al pivote (los pies + 1.4 m), que es lo que la colisión acorta
        let dist = |g: &Game| (g.camera_eye_target().0 - (g.pos() + Vec3::Y * 1.4)).length();
        assert!(dist(&g) <= 5.0 + 1e-3);
        correr(&mut g, 0.5, Input::default());
        assert!(dist(&g) < 3.5, "{}", dist(&g));
        assert!(dist(&g) >= 0.4 - 1e-3);
    }

    #[test]
    fn camara_por_defecto_conserva_distancia_fov_y_altura() {
        let mut g = Game::new(suelo_y_cajas(&[]), vec![], Vec3::new(0.0, 0.0, 0.0), 0.0);
        correr(&mut g, 0.5, Input::default());
        let c = g.camera();
        assert!(((c.eye - (g.pos() + Vec3::Y * 1.4)).length() - 5.0).abs() < 1e-3);
        assert!((c.fov_y - 55f32.to_radians()).abs() < 1e-6 && !c.is_ortho());
        // 18 grados de elevación, detrás del personaje (que mira a +Z => cámara en -Z)
        let d = (c.eye - (g.pos() + Vec3::Y * 1.4)).normalize();
        assert!((d.y - 18f32.to_radians().sin()).abs() < 1e-3 && d.z < -0.9, "{d:?}");
    }

    #[test]
    fn primera_persona_oculta_al_jugador_y_la_tercera_no() {
        for (kind, hide_self, want) in [("first", true, true), ("first", false, false), ("third", true, false)] {
            let mut g = Game::new(suelo_y_cajas(&[]), vec![], Vec3::new(0.0, 0.0, 0.0), 0.0);
            g.set_camera(Rc::new(RefCell::new(CamDirector::new(CamOpts { kind: kind.into(), hide_self, ..Default::default() }, g.pos()))));
            correr(&mut g, 0.3, Input::default());
            assert_eq!(g.hide_player(), want, "{kind} hide_self={hide_self}");
        }
        // en primera persona el ojo está en la cabeza del personaje
        let mut g = Game::new(suelo_y_cajas(&[]), vec![], Vec3::new(0.0, 0.0, 0.0), 0.0);
        g.set_camera(Rc::new(RefCell::new(CamDirector::new(CamOpts { kind: "first".into(), ..Default::default() }, g.pos()))));
        correr(&mut g, 0.3, Input::default());
        assert!((g.camera().eye - (g.pos() + Vec3::Y * 1.6)).length() < 0.05, "{:?}", g.camera().eye);
    }

    #[test]
    fn camara_lateral_mueve_al_personaje_segun_la_pantalla() {
        // cámara lateral (mira a -Z, derecha de pantalla = +X): "derecha" desplaza hacia +X
        let mut g = Game::new(suelo_y_cajas(&[]), vec![], Vec3::new(0.0, 0.0, 0.0), 0.0);
        g.set_camera(Rc::new(RefCell::new(CamDirector::new(CamOpts { kind: "side".into(), ..Default::default() }, g.pos()))));
        correr(&mut g, 0.3, Input::default());
        let x0 = g.pos().x;
        correr(&mut g, 1.0, Input { right: 1.0, ..Default::default() });
        assert!(g.pos().x > x0 + 4.0 && g.pos().z.abs() < 0.5, "{:?}", g.pos());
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
