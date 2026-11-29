//! Selector de cámara del visor de modelos: orbital (la libre del shell), frontal, lateral e isométrica, con o sin
//! proyección ortográfica. Usa los modos del crate `camera` dentro de un `CameraRig` para que el cambio sea una
//! transición suave y no un salto.
//!
//! * Orbital: no hay cámara propia; manda la del shell (ratón, rueda, Tab, F).
//! * Frontal: mira hacia -Z desde +Z; lateral: mira hacia -X desde +X; ambas con el modo `Side` (plano fijo, sin zona muerta).
//! * Isométrica: modo `Isometric` (elevación 35,26 grados, yaw 45).
//! * Ortográfica: el alto visible se ajusta a la esfera del modelo (con holgura), así que el modelo queda entero, salvo
//!   que se fije con `--cam-ortho ALTO`.
//! * Las vistas fijas ignoran el ratón; volver a «Orbital» devuelve la cámara libre tal como estaba.

use engine_camera::{CameraCtx, CameraMode, CameraRig, FixedZone, Isometric, NoCollider, Side, SideProjection, TransitionSpec};
use glam::Vec3;
use render::Camera;

/// Duración (s) de la transición entre vistas.
const BLEND: f32 = 0.5;
/// FOV vertical (rad) de las vistas en perspectiva.
const FOV: f32 = 40.0 * std::f32::consts::PI / 180.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Orbital,
    Frontal,
    Lateral,
    Isometric,
}

impl ViewMode {
    pub const ALL: [ViewMode; 4] = [ViewMode::Orbital, ViewMode::Frontal, ViewMode::Lateral, ViewMode::Isometric];
    /// Nombres cortos para las pestañas del panel.
    pub const LABELS: [&'static str; 4] = ["Orbital", "Frontal", "Lateral", "Isom."];
    /// Acepta español e inglés, sin distinguir mayúsculas ni acentos.
    pub fn parse(s: &str) -> Option<ViewMode> {
        Some(match s.trim().to_lowercase().as_str() {
            "orbital" | "orbit" => ViewMode::Orbital,
            "frontal" | "front" | "frente" => ViewMode::Frontal,
            "lateral" | "side" => ViewMode::Lateral,
            "isometrico" | "isométrico" | "isometric" | "iso" => ViewMode::Isometric,
            _ => return None,
        })
    }
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }
}

/// Modo de `camera` para encuadrar una esfera (`center`, `radius`). `None` para la orbital (no tiene).
pub fn build(mode: ViewMode, center: Vec3, radius: f32, ortho: bool, height: Option<f32>) -> Option<Box<dyn CameraMode>> {
    let r = radius.max(1e-3);
    let fit_h = height.filter(|h| *h > 0.0).unwrap_or(r * 2.2);
    let dist = r / (FOV * 0.5).sin() * 1.05;
    Some(match mode {
        ViewMode::Orbital => return None,
        ViewMode::Frontal | ViewMode::Lateral => {
            let mut s = Side::new();
            s.depth_dir = if mode == ViewMode::Frontal { -Vec3::Z } else { -Vec3::X };
            s.plane_point = center;
            s.focus_height = 0.0;
            s.dead_zone = (0.0, 0.0);
            s.lag = 0.0;
            s.near = (r * 0.01).max(1e-3);
            s.far = dist * 4.0 + r * 4.0;
            s.distance = if ortho { r * 4.0 } else { dist };
            s.projection = if ortho { SideProjection::Orthographic { height: fit_h } } else { SideProjection::Perspective { fov_y: FOV } };
            Box::new(s)
        }
        ViewMode::Isometric => {
            let mut i = Isometric::new();
            i.focus_height = 0.0;
            i.follow_lag = 0.0;
            i.distance = if ortho { r * 4.0 } else { dist };
            i.ortho_height = ortho.then_some(fit_h);
            i.fov_y = FOV;
            i.near = (r * 0.01).max(1e-3);
            i.far = dist * 4.0 + r * 4.0;
            Box::new(i)
        }
    })
}

/// Vista elegida y su `CameraRig`.
#[derive(Default)]
pub struct ModelCam {
    pub mode: ViewMode,
    pub ortho: bool,
    /// Alto visible (m) de la ortográfica; `None` = el que encuadra el modelo.
    pub ortho_height: Option<f32>,
    rig: Option<CameraRig>,
    /// Lo último que se aplicó al rig (para rehacerlo solo si cambia).
    applied: Option<(ViewMode, bool)>,
}

impl ModelCam {
    /// Sincroniza el rig con `mode`/`ortho` y lo avanza `dt`. `from` es la cámara actual del shell (punto de partida de la transición).
    pub fn update(&mut self, dt: f32, bounds: Option<(Vec3, Vec3)>, from: Option<&Camera>) {
        let Some((lo, hi)) = bounds else { return };
        let (center, radius) = ((lo + hi) * 0.5, ((hi - lo).length() * 0.5).max(1e-3));
        let ctx = CameraCtx::at(center, &NoCollider);
        if self.applied != Some((self.mode, self.ortho)) {
            let prev = self.applied.replace((self.mode, self.ortho));
            match build(self.mode, center, radius, self.ortho, self.ortho_height) {
                None => self.rig = None,
                Some(m) => match (&mut self.rig, prev) {
                    (Some(rig), _) => rig.request(m, TransitionSpec::smooth(BLEND)),
                    (None, _) => {
                        // arranca desde donde mira el shell
                        let c = from.copied().unwrap_or_else(|| Camera::frame(lo, hi, 0.6, 0.4));
                        let mut start = FixedZone::new(c.eye, c.target, c.fov_y);
                        start.near = c.near;
                        start.far = c.far;
                        let mut rig = CameraRig::new(Box::new(start));
                        rig.update(&ctx, 0.0);
                        rig.request(m, TransitionSpec::smooth(BLEND));
                        self.rig = Some(rig);
                    }
                },
            }
        }
        if let Some(rig) = &mut self.rig {
            rig.update(&ctx, dt);
        }
    }

    /// Cámara que debe usar el shell (`None` en orbital o si aún no hay rig).
    pub fn camera(&self) -> Option<Camera> {
        (self.mode != ViewMode::Orbital).then(|| self.rig.as_ref().map(CameraRig::render_camera)).flatten()
    }

    /// ¿Sigue en transición?
    pub fn in_transition(&self) -> bool {
        self.rig.as_ref().is_some_and(CameraRig::in_transition)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mc: &mut ModelCam, b: (Vec3, Vec3), secs: f32) {
        for _ in 0..(secs * 60.0) as u32 {
            mc.update(1.0 / 60.0, Some(b), None);
        }
    }
    fn visible(c: &Camera, aspect: f32, pts: &[Vec3]) -> bool {
        let vp = c.view_proj(aspect);
        pts.iter().all(|p| {
            let q = vp * p.extend(1.0);
            q.w > 0.0 && (q.x / q.w).abs() <= 1.0 && (q.y / q.w).abs() <= 1.0 && (0.0..=1.0).contains(&(q.z / q.w))
        })
    }
    fn corners(lo: Vec3, hi: Vec3) -> Vec<Vec3> {
        (0..8).map(|i| Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z })).collect()
    }

    #[test]
    fn nombres_en_espanol_e_ingles() {
        assert_eq!(ViewMode::parse("Isometrico"), Some(ViewMode::Isometric));
        assert_eq!(ViewMode::parse("front"), Some(ViewMode::Frontal));
        assert_eq!(ViewMode::parse("lateral"), Some(ViewMode::Lateral));
        assert_eq!(ViewMode::parse("zzz"), None);
        assert_eq!(ViewMode::Isometric.index(), 3);
    }

    #[test]
    fn orbital_no_tiene_camara_propia() {
        let mut mc = ModelCam::default();
        run(&mut mc, (Vec3::splat(-1.0), Vec3::splat(1.0)), 0.2);
        assert!(mc.camera().is_none());
    }

    #[test]
    fn cada_vista_encuadra_el_modelo_entero_y_mira_donde_toca() {
        let b = (Vec3::new(-1.0, 0.0, -0.5), Vec3::new(1.0, 3.0, 0.5));
        for (mode, ortho, dir) in [
            (ViewMode::Frontal, false, -Vec3::Z),
            (ViewMode::Frontal, true, -Vec3::Z),
            (ViewMode::Lateral, true, -Vec3::X),
            (ViewMode::Lateral, false, -Vec3::X),
        ] {
            let mut mc = ModelCam { mode, ortho, ..Default::default() };
            run(&mut mc, b, 1.5);
            assert!(!mc.in_transition());
            let c = mc.camera().unwrap();
            assert_eq!(c.is_ortho(), ortho, "{mode:?}");
            let f = (c.target - c.eye).normalize();
            assert!(f.dot(dir) > 0.999, "{mode:?} mira {f:?}");
            for aspect in [1.0, 16.0 / 9.0] {
                assert!(visible(&c, aspect, &corners(b.0, b.1)), "{mode:?} ortho {ortho} aspect {aspect}");
            }
        }
        for ortho in [false, true] {
            let mut mc = ModelCam { mode: ViewMode::Isometric, ortho, ..Default::default() };
            run(&mut mc, b, 1.5);
            let c = mc.camera().unwrap();
            assert_eq!(c.is_ortho(), ortho);
            assert!((c.eye - c.target).y > 0.0, "isometrica mira hacia abajo");
            assert!(visible(&c, 16.0 / 9.0, &corners(b.0, b.1)), "isometrica ortho {ortho}");
        }
    }

    #[test]
    fn el_cambio_de_vista_es_una_transicion_continua() {
        let b = (Vec3::splat(-1.0), Vec3::splat(1.0));
        let from = Camera::frame(b.0, b.1, 0.6, 0.4);
        let mut mc = ModelCam { mode: ViewMode::Frontal, ..Default::default() };
        mc.update(0.0, Some(b), Some(&from));
        let c0 = mc.camera().unwrap();
        assert!((c0.eye - from.eye).length() < 1e-2, "la primera pose es la del shell");
        mc.update(1.0 / 60.0, Some(b), None);
        assert!(mc.in_transition());
        let c1 = mc.camera().unwrap();
        assert!((c1.eye - c0.eye).length() < 0.5, "sin saltos");
        // volver a orbital suelta la cámara
        mc.mode = ViewMode::Orbital;
        mc.update(1.0 / 60.0, Some(b), None);
        assert!(mc.camera().is_none());
    }

    #[test]
    fn alto_ortografico_fijado() {
        let b = (Vec3::splat(-1.0), Vec3::splat(1.0));
        let mut mc = ModelCam { mode: ViewMode::Frontal, ortho: true, ortho_height: Some(20.0), ..Default::default() };
        run(&mut mc, b, 1.5);
        let c = mc.camera().unwrap();
        // con 20 m de alto, un modelo de 2 m ocupa ~10 % de la altura de la pantalla
        let q = c.view_proj(1.0) * Vec3::new(0.0, 1.0, 0.0).extend(1.0);
        assert!((q.y / q.w - 0.1).abs() < 0.02, "{}", q.y / q.w);
    }

    #[test]
    fn de_perspectiva_a_ortografica_cambia_el_tipo_al_acabar() {
        let b = (Vec3::splat(-1.0), Vec3::splat(1.0));
        let mut mc = ModelCam { mode: ViewMode::Lateral, ..Default::default() };
        run(&mut mc, b, 1.0);
        assert!(!mc.camera().unwrap().is_ortho());
        mc.ortho = true;
        run(&mut mc, b, 1.0);
        assert!(mc.camera().unwrap().is_ortho());
    }
}
