//! Controlador de personaje en tercera persona (cápsula cinemática) con paso fijo.
use crate::mesh::TriMesh;
use crate::shapes::{closest_point_triangle, Capsule};
use world::math::Vec3;

/// Parámetros del personaje (metros, segundos).
#[derive(Clone, Copy, Debug)]
pub struct ControllerParams {
    pub radius: f32,
    pub height: f32,
    /// Escalón máximo que sube solo.
    pub step_height: f32,
    pub gravity: f32,
    /// Coseno de la pendiente máxima caminable (0.707 = 45 grados).
    pub walkable_cos: f32,
    pub jump_speed: f32,
}
impl Default for ControllerParams {
    fn default() -> Self {
        ControllerParams { radius: 0.3, height: 1.8, step_height: 0.35, gravity: 9.81 * 2.0, walkable_cos: 0.707, jump_speed: 7.0 }
    }
}

/// Colchón de contacto: la cápsula se mantiene a `EPS` de las superficies.
const EPS: f32 = 0.002;

/// Estado del personaje; `pos` son los PIES.
#[derive(Clone, Debug)]
pub struct Controller {
    pub pos: Vec3,
    pub vel_y: f32,
    pub grounded: bool,
    pub ground_normal: Vec3,
    /// Pasos desde la última vez que pisó suelo (tolerancia para subir escalones).
    pub air_steps: u32,
    pub params: ControllerParams,
}

impl Controller {
    /// Paso fijo recomendado (60 Hz).
    pub const DT: f32 = 1.0 / 60.0;

    pub fn new(pos: Vec3, params: ControllerParams) -> Controller {
        Controller { pos, vel_y: 0.0, grounded: false, ground_normal: Vec3::Y, air_steps: 99, params }
    }
    pub fn capsule(&self) -> Capsule {
        Self::capsule_at(&self.params, self.pos)
    }
    fn capsule_at(p: &ControllerParams, feet: Vec3) -> Capsule {
        Capsule { a: feet + Vec3::Y * p.radius, b: feet + Vec3::Y * (p.height - p.radius), radius: p.radius }
    }

    /// ¿Hay solape real (más allá del colchón) en `p`?
    fn overlaps(&self, mesh: &TriMesh, p: Vec3) -> bool {
        let r = self.params.radius;
        let mut cand = vec![];
        mesh.query_aabb(&Self::capsule_at(&self.params, p).aabb(), &mut cand);
        Self::capsule_at(&self.params, p).spheres().iter().any(|&c| {
            cand.iter().any(|&i| {
                let t = mesh.triangle(i);
                (c - closest_point_triangle(c, t[0], t[1], t[2])).len() < r - 1e-4
            })
        })
    }

    /// Saca la cápsula de la geometría; devuelve (normal de suelo caminable, hubo techo).
    fn resolve(&self, mesh: &TriMesh, p: &mut Vec3, ground_cos: f32) -> (Option<Vec3>, bool) {
        let r = self.params.radius;
        let offs: Vec<Vec3> = Self::capsule_at(&self.params, Vec3::ZERO).spheres();
        let (mut ground, mut ceiling) = (None, false);
        let mut cand = vec![];
        // Se aplica solo el contacto MÁS PROFUNDO por iteración: así un borde diagonal
        // compartido entre dos triángulos coplanares no empuja en dirección oblicua.
        for _ in 0..16 {
            cand.clear();
            mesh.query_aabb(&Self::capsule_at(&self.params, *p).aabb().inflate(EPS * 2.0), &mut cand);
            let mut deepest: Option<(f32, Vec3)> = None;
            for &o in &offs {
                for &i in &cand {
                    let t = mesh.triangle(i);
                    let c = *p + o;
                    let q = closest_point_triangle(c, t[0], t[1], t[2]);
                    let d = c - q;
                    let dist = d.len();
                    let pen = r + EPS - dist;
                    if pen > 1e-5 && deepest.map_or(true, |b| pen > b.0) {
                        let n = if dist > 1e-6 { d * (1.0 / dist) } else { (t[1] - t[0]).cross(t[2] - t[0]).normalize() };
                        deepest = Some((pen, n));
                    }
                }
            }
            let Some((pen, n)) = deepest else { break };
            *p = *p + n * pen;
            if n.y >= ground_cos {
                ground = Some(n);
            } else if n.y < -0.5 {
                ceiling = true;
            }
        }
        (ground, ceiling)
    }

    /// Un paso de simulación. `move_vel`: velocidad deseada horizontal (se ignora Y).
    pub fn step(&mut self, mesh: &TriMesh, dt: f32, move_vel: Vec3, jump: bool) {
        let delta = Vec3::new(move_vel.x, 0.0, move_vel.z) * dt;
        let start = self.pos;
        let mut p1 = start + delta;
        self.resolve(mesh, &mut p1, self.params.walkable_cos);
        let want = delta.len();
        if want > 1e-6 {
            let dir = delta * (1.0 / want);
            let prog1 = (p1 - start).dot(dir);
            if self.air_steps <= 6 && prog1 < want * 0.9 {
                // Intento de subir escalón: elevar, avanzar, bajar.
                let sh = self.params.step_height;
                let mut p2 = start + Vec3::Y * sh + delta;
                self.resolve(mesh, &mut p2, self.params.walkable_cos);
                // Bajada puramente vertical hasta apoyar (sin empuje horizontal que anule el avance).
                let mut dropped = 0.0;
                while dropped < sh && !self.overlaps(mesh, p2 - Vec3::Y * 0.005) {
                    p2.y -= 0.005;
                    dropped += 0.005;
                }
                let g = (dropped < sh - 0.005).then_some(());
                let prog2 = (p2 - start).dot(dir);
                if g.is_some() && p2.y > start.y + 0.005 && prog2 > prog1 + want * 0.25 && p2.y - start.y <= sh + 4.0 * EPS {
                    p1 = p2;
                }
            }
        }
        self.pos = p1;

        if jump && self.air_steps <= 2 {
            self.vel_y = self.params.jump_speed;
            self.grounded = false;
        }
        self.vel_y -= self.params.gravity * dt;
        let mut p = self.pos;
        p.y += self.vel_y * dt;
        let (g, ceil) = self.resolve(mesh, &mut p, self.params.walkable_cos);
        self.pos = p;
        if ceil && self.vel_y > 0.0 {
            self.vel_y = 0.0;
        }
        self.grounded = g.is_some() && self.vel_y <= 0.0;
        self.air_steps = if self.grounded { 0 } else { self.air_steps.saturating_add(1) };
        if let (true, Some(n)) = (self.grounded, g) {
            self.vel_y = 0.0;
            self.ground_normal = n;
        }
    }

    /// Avanza `frame_dt` con paso fijo usando un acumulador del llamador; devuelve pasos dados.
    pub fn advance(&mut self, mesh: &TriMesh, acc: &mut f32, frame_dt: f32, move_vel: Vec3, jump: bool) -> u32 {
        *acc += frame_dt.min(0.25);
        let (mut n, mut j) = (0, jump);
        while *acc >= Self::DT {
            self.step(mesh, Self::DT, move_vel, j);
            j = false;
            *acc -= Self::DT;
            n += 1;
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::push_box;
    use crate::shapes::Aabb;

    fn escena(boxes: &[Aabb]) -> TriMesh {
        let (mut p, mut i) = (vec![], vec![]);
        push_box(&mut p, &mut i, &Aabb::new(Vec3::new(-30.0, -1.0, -30.0), Vec3::new(30.0, 0.0, 30.0)));
        for b in boxes {
            push_box(&mut p, &mut i, b);
        }
        TriMesh::new(&p, &i)
    }
    fn correr(c: &mut Controller, m: &TriMesh, secs: f32, v: Vec3) {
        for _ in 0..(secs / Controller::DT) as usize {
            c.step(m, Controller::DT, v, false);
        }
    }

    #[test]
    fn cae_y_se_detiene() {
        let m = escena(&[]);
        let mut c = Controller::new(Vec3::new(0.0, 3.0, 0.0), ControllerParams::default());
        correr(&mut c, &m, 0.2, Vec3::ZERO);
        assert!(!c.grounded && c.pos.y < 3.0);
        correr(&mut c, &m, 2.0, Vec3::ZERO);
        assert!(c.grounded && c.pos.y.abs() < 0.01 && c.vel_y == 0.0, "{:?}", c);
    }

    #[test]
    fn desliza_por_pared() {
        let m = escena(&[Aabb::new(Vec3::new(2.0, 0.0, -10.0), Vec3::new(3.0, 3.0, 10.0))]);
        let mut c = Controller::new(Vec3::new(0.0, 0.5, 0.0), ControllerParams::default());
        correr(&mut c, &m, 1.5, Vec3::new(4.0, 0.0, 2.0));
        assert!(c.pos.x <= 2.0 - 0.3 + 0.01 && c.pos.x > 1.5, "x={}", c.pos.x);
        assert!(c.pos.z > 2.5, "z={}", c.pos.z); // siguió avanzando a lo largo de la pared
    }

    #[test]
    fn sube_escalon_de_02_y_no_de_1() {
        let alto = |h: f32| {
            let m = escena(&[Aabb::new(Vec3::new(2.0, 0.0, -10.0), Vec3::new(6.0, h, 10.0))]);
            let mut c = Controller::new(Vec3::new(0.0, 0.0, 0.0), ControllerParams::default());
            correr(&mut c, &m, 0.3, Vec3::ZERO);
            correr(&mut c, &m, 1.5, Vec3::new(3.0, 0.0, 0.0));
            c
        };
        let a = alto(0.2);
        assert!(a.pos.x > 2.5 && (a.pos.y - 0.2).abs() < 0.01 && a.grounded, "{:?}", a);
        let b = alto(1.0);
        assert!(b.pos.x < 1.75 && b.pos.y.abs() < 0.01, "{:?}", b);
    }

    #[test]
    fn paso_fijo_acumulador() {
        let m = escena(&[]);
        let mut c = Controller::new(Vec3::new(0.0, 1.0, 0.0), ControllerParams::default());
        let mut acc = 0.0;
        assert_eq!(c.advance(&m, &mut acc, 0.055, Vec3::ZERO, false), 3);
    }
}
