//! Cámara lateral 2.5D: plano de juego fijo, sigue al objetivo en X/Y del plano con zona muerta y
//! suavizado; perspectiva u ortográfica.
use crate::kv::{Reader, Writer};
use crate::math::*;
use crate::{CameraCtx, CameraMode, CameraPose};
use glam::Vec3;

/// Proyección de la cámara lateral.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SideProjection {
    Perspective { fov_y: f32 },
    Orthographic { height: f32 },
}

#[derive(Clone, Debug)]
pub struct Side {
    /// Dirección de la cámara hacia la escena (horizontal). Por defecto -Z: la derecha de pantalla es +X.
    pub depth_dir: Vec3,
    /// Un punto del plano de juego; solo importa su profundidad (componente sobre `depth_dir`).
    pub plane_point: Vec3,
    /// Distancia de la cámara al plano (m).
    pub distance: f32,
    pub projection: SideProjection,
    /// Semi-ancho y semi-alto de la zona muerta (m): el objetivo se mueve dentro sin arrastrar la cámara.
    pub dead_zone: (f32, f32),
    /// Altura sobre los pies del punto seguido (m).
    pub focus_height: f32,
    /// Constante de tiempo del seguimiento (s).
    pub lag: f32,
    /// Límites del centro `(min_u, min_y, max_u, max_y)` (u = coordenada a lo largo de la derecha de pantalla).
    pub bounds: Option<(f32, f32, f32, f32)>,
    pub near: f32,
    pub far: f32,
    center: (f32, f32),
    started: bool,
}
impl Default for Side {
    fn default() -> Self {
        Side {
            depth_dir: -Vec3::Z, plane_point: Vec3::ZERO, distance: 12.0, projection: SideProjection::Perspective { fov_y: 45f32.to_radians() },
            dead_zone: (1.0, 0.5), focus_height: 1.0, lag: 0.2, bounds: None, near: 0.1, far: 300.0, center: (0.0, 0.0), started: false,
        }
    }
}
impl Side {
    pub fn new() -> Side { Side::default() }
    pub fn orthographic(mut self, height: f32) -> Self { self.projection = SideProjection::Orthographic { height }; self }
    /// Centro actual de la vista `(u, y)`.
    pub fn center(&self) -> (f32, f32) { self.center }
    fn right(&self) -> Vec3 {
        let d = Vec3::new(self.depth_dir.x, 0.0, self.depth_dir.z).normalize_or(-Vec3::Z);
        d.cross(Vec3::Y).normalize()
    }
    fn depth(&self) -> Vec3 { Vec3::new(self.depth_dir.x, 0.0, self.depth_dir.z).normalize_or(-Vec3::Z) }
    /// Centro deseado `(u, y)` con zona muerta respecto al centro actual.
    fn goal(&self, ctx: &CameraCtx) -> (f32, f32) {
        let f = ctx.target_pos + Vec3::Y * self.focus_height;
        let (u, y) = (f.dot(self.right()), f.y);
        let g = |c: f32, t: f32, dz: f32| if t - c > dz { t - dz } else if c - t > dz { t + dz } else { c };
        let (mut gu, mut gy) = (g(self.center.0, u, self.dead_zone.0), g(self.center.1, y, self.dead_zone.1));
        if let Some((a, b, c, d)) = self.bounds {
            gu = gu.clamp(a, c.max(a));
            gy = gy.clamp(b, d.max(b));
        }
        (gu, gy)
    }
}
impl CameraMode for Side {
    fn snap(&mut self, ctx: &CameraCtx) {
        let f = ctx.target_pos + Vec3::Y * self.focus_height;
        self.center = (f.dot(self.right()), f.y);
        if let Some((a, b, c, d)) = self.bounds {
            self.center = (self.center.0.clamp(a, c.max(a)), self.center.1.clamp(b, d.max(b)));
        }
        self.started = true;
    }
    fn update(&mut self, ctx: &CameraCtx, dt: f32) -> CameraPose {
        if !self.started { self.snap(ctx); }
        let (gu, gy) = self.goal(ctx);
        self.center = (damp_f(self.center.0, gu, dt, self.lag), damp_f(self.center.1, gy, dt, self.lag));
        let (r, d) = (self.right(), self.depth());
        let focus = d * self.plane_point.dot(d) + r * self.center.0 + Vec3::Y * self.center.1;
        let eye = focus - d * self.distance;
        let (fov_y, ortho_height) = match self.projection {
            SideProjection::Perspective { fov_y } => (fov_y, None),
            SideProjection::Orthographic { height } => (45f32.to_radians(), Some(height)),
        };
        CameraPose { eye, target: focus, up: Vec3::Y, fov_y, ortho_height, near: self.near, far: self.far.max(self.distance * 2.0), hide_target: false }
    }
    fn kind(&self) -> &'static str { "side" }
    fn save_text(&self) -> String {
        let mut w = Writer::new();
        w.v3("depth_dir", self.depth_dir).v3("plane_point", self.plane_point).f("distance", self.distance);
        match self.projection {
            SideProjection::Perspective { fov_y } => { w.s("projection", "perspective").f("fov_y", fov_y); }
            SideProjection::Orthographic { height } => { w.s("projection", "ortho").f("ortho_height", height); }
        }
        w.f("dead_x", self.dead_zone.0).f("dead_y", self.dead_zone.1).f("focus_height", self.focus_height).f("lag", self.lag).f("near", self.near).f("far", self.far);
        if let Some((a, b, c, d)) = self.bounds { w.s("bounds", &format!("{a:?} {b:?} {c:?} {d:?}")); }
        w.f("center_u", self.center.0).f("center_y", self.center.1);
        w.finish()
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        let r = Reader::new(text);
        r.set_v3("depth_dir", &mut self.depth_dir)?; r.set_v3("plane_point", &mut self.plane_point)?; r.set_f("distance", &mut self.distance)?;
        match r.raw("projection") {
            Some("perspective") => { let mut f = 45f32.to_radians(); r.set_f("fov_y", &mut f)?; self.projection = SideProjection::Perspective { fov_y: f }; }
            Some("ortho") => { let mut h = 10.0; r.set_f("ortho_height", &mut h)?; self.projection = SideProjection::Orthographic { height: h }; }
            Some(o) => return Err(format!("projection desconocida: `{o}`")),
            None => {}
        }
        r.set_f("dead_x", &mut self.dead_zone.0)?; r.set_f("dead_y", &mut self.dead_zone.1)?; r.set_f("focus_height", &mut self.focus_height)?;
        r.set_f("lag", &mut self.lag)?; r.set_f("near", &mut self.near)?; r.set_f("far", &mut self.far)?;
        self.bounds = match r.raw("bounds") {
            Some(v) => {
                let n: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                if n.len() != 4 { return Err(format!("bounds inválido: `{v}`")); }
                Some((n[0], n[1], n[2], n[3]))
            }
            None => None,
        };
        r.set_f("center_u", &mut self.center.0)?; r.set_f("center_y", &mut self.center.1)?;
        self.started = r.raw("center_u").is_some();
        Ok(())
    }
    crate::mode_boilerplate!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoCollider;
    fn at(x: f32, y: f32) -> CameraCtx<'static> { CameraCtx::at(Vec3::new(x, y, 3.0), &NoCollider) }
    #[test]
    fn plano_fijo_y_posicion_esperada() {
        let mut s = Side { lag: 0.0, ..Default::default() };
        let p = s.update(&at(2.0, 0.0), 0.016);
        // el foco es (2, 1, plano z=0); la cámara está `distance` detrás, en +Z
        assert!((p.target - Vec3::new(2.0, 1.0, 0.0)).length() < 1e-4, "{:?}", p.target);
        assert!((p.eye - Vec3::new(2.0, 1.0, 12.0)).length() < 1e-4);
        // el objetivo se mueve en profundidad y la cámara no
        let mut q = at(2.0, 0.0);
        q.target_pos.z = -40.0;
        assert!((s.update(&q, 0.016).eye.z - 12.0).abs() < 1e-4);
    }
    #[test]
    fn zona_muerta_no_arrastra_y_luego_si() {
        let mut s = Side { lag: 0.0, dead_zone: (2.0, 1.0), ..Default::default() };
        s.update(&at(0.0, 0.0), 0.016);
        let c0 = s.center();
        s.update(&at(1.5, 0.3), 0.016);
        assert_eq!(s.center(), c0, "dentro de la zona muerta");
        s.update(&at(5.0, 0.0), 0.016);
        assert!((s.center().0 - 3.0).abs() < 1e-4, "el objetivo queda en el borde: {:?}", s.center());
    }
    #[test]
    fn suavizado_converge_y_limites() {
        let mut s = Side { lag: 0.3, dead_zone: (0.0, 0.0), bounds: Some((-5.0, 0.0, 5.0, 10.0)), ..Default::default() };
        s.update(&at(0.0, 0.0), 0.016);
        let a = s.update(&at(20.0, 0.0), 1.0 / 60.0).eye.x;
        assert!(a > 0.0 && a < 1.0);
        for _ in 0..600 { s.update(&at(20.0, 0.0), 1.0 / 60.0); }
        assert!((s.center().0 - 5.0).abs() < 1e-2, "limitado por bounds: {:?}", s.center());
    }
    #[test]
    fn ortografica_y_guardado() {
        let s = Side::default().orthographic(8.0);
        let mut s2 = s.clone();
        assert_eq!(s2.update(&at(0.0, 0.0), 0.016).ortho_height, Some(8.0));
        let mut n = Side::default();
        n.load_text(&s2.save_text()).unwrap();
        assert_eq!(n.save_text(), s2.save_text());
        assert_eq!(n.projection, SideProjection::Orthographic { height: 8.0 });
    }
}
