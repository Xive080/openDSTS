//! Geometría de la selección por clic del visor de mapas: rayo desde un píxel, formas de selección (esfera y caja
//! orientada), intersección rayo-forma y punto más cercano entre un rayo y una recta (para arrastrar gizmos).
//!
//! Todo es puro (sin GPU) y por tanto probable con pruebas unitarias.

use glam::{Quat, Vec3};
use render::Camera;

/// Rayo (origen, dirección unitaria) que sale de la cámara por el píxel `px` de una ventana de `size` píxeles.
/// Se desproyectan dos puntos con profundidad 0,2 y 0,8 (válidos con rango de profundidad 0..1 y -1..1).
pub fn pixel_ray(cam: &Camera, size: (u32, u32), px: (f32, f32)) -> (Vec3, Vec3) {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let inv = cam.view_proj(w / h).inverse();
    let (nx, ny) = (2.0 * px.0 / w - 1.0, 1.0 - 2.0 * px.1 / h);
    let a = inv.project_point3(Vec3::new(nx, ny, 0.2));
    let b = inv.project_point3(Vec3::new(nx, ny, 0.8));
    let d = (b - a).normalize_or_zero();
    (if d == Vec3::ZERO { cam.eye } else { a }, if d == Vec3::ZERO { (cam.target - cam.eye).normalize_or_zero() } else { d })
}

/// Tamaño en el mundo de un píxel a la distancia `dist` de la cámara.
pub fn pixel_size(cam: &Camera, dist: f32, height: u32) -> f32 {
    2.0 * dist.max(0.01) * (cam.fov_y * 0.5).tan() / height.max(1) as f32
}

/// Forma de selección de una entidad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Proxy {
    Sphere { c: Vec3, r: f32 },
    /// Caja orientada: centro, rotación y semi-extensiones locales.
    Obb { c: Vec3, rot: Quat, half: Vec3 },
}

impl Proxy {
    pub fn center(&self) -> Vec3 {
        match *self {
            Proxy::Sphere { c, .. } | Proxy::Obb { c, .. } => c,
        }
    }
    /// Radio de la esfera que la contiene (sirve para encuadrar).
    pub fn radius(&self) -> f32 {
        match *self {
            Proxy::Sphere { r, .. } => r,
            Proxy::Obb { half, .. } => half.length(),
        }
    }
    /// La misma forma engrosada `pad` metros (para que lo pequeño se pueda pinchar).
    pub fn inflate(&self, pad: f32) -> Proxy {
        match *self {
            Proxy::Sphere { c, r } => Proxy::Sphere { c, r: r + pad },
            Proxy::Obb { c, rot, half } => Proxy::Obb { c, rot, half: half + Vec3::splat(pad) },
        }
    }
    /// Distancia a lo largo del rayo del primer punto de la forma (`None` si no la toca o queda detrás).
    pub fn hit(&self, o: Vec3, d: Vec3) -> Option<f32> {
        match *self {
            Proxy::Sphere { c, r } => {
                let oc = o - c;
                let b = oc.dot(d);
                let disc = b * b - (oc.dot(oc) - r * r);
                if disc < 0.0 {
                    return None;
                }
                let s = disc.sqrt();
                let t = if -b - s >= 0.0 { -b - s } else { -b + s };
                (t >= 0.0).then_some(t)
            }
            Proxy::Obb { c, rot, half } => {
                let inv = rot.inverse();
                let (lo, ld) = (inv * (o - c), inv * d);
                let (mut t0, mut t1) = (0.0f32, f32::MAX);
                for k in 0..3 {
                    let (p, v, h) = (lo[k], ld[k], half[k]);
                    if v.abs() < 1e-9 {
                        if p.abs() > h {
                            return None;
                        }
                    } else {
                        let (a, b) = ((-h - p) / v, (h - p) / v);
                        t0 = t0.max(a.min(b));
                        t1 = t1.min(a.max(b));
                        if t0 > t1 {
                            return None;
                        }
                    }
                }
                Some(t0)
            }
        }
    }
    /// Las 12 aristas de una caja (vacío para una esfera, que se dibuja con `DebugDraw::sphere`).
    pub fn edges(&self) -> Vec<(Vec3, Vec3)> {
        let Proxy::Obb { c, rot, half } = *self else { return Vec::new() };
        let p: Vec<Vec3> = (0..8)
            .map(|i| c + rot * Vec3::new(if i & 1 == 0 { -half.x } else { half.x }, if i & 2 == 0 { -half.y } else { half.y }, if i & 4 == 0 { -half.z } else { half.z }))
            .collect();
        [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)].iter().map(|&(a, b)| (p[a], p[b])).collect()
    }
}

/// Distancia de un punto a un rayo (con `d` unitaria; por delante del origen).
pub fn ray_point_dist(o: Vec3, d: Vec3, p: Vec3) -> f32 {
    let t = (p - o).dot(d).max(0.0);
    (o + d * t - p).length()
}

/// Parámetro `s` del punto de la recta `p0 + a·s` (con `a` unitaria) más cercano al rayo `o + d·t`.
/// `None` si el rayo es casi paralelo a la recta.
pub fn ray_line_param(o: Vec3, d: Vec3, p0: Vec3, a: Vec3) -> Option<f32> {
    let w = o - p0;
    let b = d.dot(a);
    let denom = 1.0 - b * b;
    if denom < 1e-6 {
        return None;
    }
    Some((a.dot(w) - b * d.dot(w)) / denom)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Camera {
        Camera { eye: Vec3::new(0.0, 0.0, 10.0), target: Vec3::ZERO, near: 0.1, far: 100.0, fov_y: 60f32.to_radians(), projection: Default::default(), roll: 0.0 }
    }

    #[test]
    fn el_rayo_del_centro_mira_al_objetivo() {
        let (o, d) = pixel_ray(&cam(), (800, 600), (400.0, 300.0));
        assert!((d - Vec3::new(0.0, 0.0, -1.0)).length() < 1e-3, "{d:?}");
        assert!(o.z < 10.0 && o.z > 0.0);
        // un píxel a la derecha del centro desvía el rayo hacia +X
        let (_, d2) = pixel_ray(&cam(), (800, 600), (600.0, 300.0));
        assert!(d2.x > 0.05);
    }

    #[test]
    fn esfera_y_caja() {
        let (o, d) = (Vec3::new(0.0, 0.0, 10.0), Vec3::new(0.0, 0.0, -1.0));
        let t = Proxy::Sphere { c: Vec3::ZERO, r: 1.0 }.hit(o, d).unwrap();
        assert!((t - 9.0).abs() < 1e-4);
        assert!(Proxy::Sphere { c: Vec3::new(3.0, 0.0, 0.0), r: 1.0 }.hit(o, d).is_none());
        assert!(Proxy::Sphere { c: Vec3::new(0.0, 0.0, 20.0), r: 1.0 }.hit(o, d).is_none(), "detras");
        let b = Proxy::Obb { c: Vec3::ZERO, rot: Quat::from_rotation_y(0.7), half: Vec3::new(1.0, 1.0, 1.0) };
        assert!(b.hit(o, d).unwrap() < 9.5);
        let largo = Proxy::Obb { c: Vec3::ZERO, rot: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), half: Vec3::new(5.0, 1.0, 0.5) };
        assert!(largo.hit(Vec3::new(3.0, 0.0, 10.0), d).is_none(), "girada 90 grados: ya no alcanza x=3");
        assert!(largo.hit(Vec3::new(0.0, 0.0, 10.0), d).is_some());
        assert_eq!(b.edges().len(), 12);
        assert!(b.inflate(1.0).hit(Vec3::new(2.4, 0.0, 10.0), d).is_some());
    }

    #[test]
    fn punto_mas_cercano_a_una_recta() {
        // rayo desde (2,0,10) hacia -Z; recta del eje X por el origen: el punto mas cercano es x=2
        let s = ray_line_param(Vec3::new(2.0, 0.0, 10.0), Vec3::new(0.0, 0.0, -1.0), Vec3::ZERO, Vec3::X).unwrap();
        assert!((s - 2.0).abs() < 1e-4, "{s}");
        assert!(ray_line_param(Vec3::new(0.0, 1.0, 0.0), Vec3::X, Vec3::ZERO, Vec3::X).is_none());
        assert!((ray_point_dist(Vec3::ZERO, Vec3::Z, Vec3::new(3.0, 0.0, 5.0)) - 3.0).abs() < 1e-5);
    }
}
