//! Dibujo de depuración en 3D: líneas, cajas, ejes, esferas, flechas y rejillas.
//!
//! [`DebugDraw`] solo acumula segmentos con color (CPU, sin GPU, fácil de probar). Para dibujarlos se convierten en
//! mallas sin iluminación: cada segmento es un prisma fino de cuatro caras (visible desde cualquier ángulo) y los
//! segmentos se agrupan por color en lotes de como mucho [`MAX_LINES_PER_BATCH`] líneas (las mallas usan índices u16).
//! [`Renderer::upload_debug`] sube los lotes como [`Model`] sin iluminación y el llamador los añade a la lista de
//! instancias con `xf: Some(Mat4::IDENTITY)`. El grosor está en unidades de mundo: para que se vea constante en pantalla,
//! usar [`pixel_thickness`]. También hay [`project`] para colocar etiquetas de texto en pantalla (crate `ui`).

use crate::assets::Assets;
use crate::proc::MeshBuilder;
use crate::{Blend, Model, ProcMaterial, Renderer};
use glam::{Mat4, Vec3, Vec4};

/// Segmentos por lote (16 vértices por segmento: 4 * 16 = 64000 < 65535).
pub const MAX_LINES_PER_BATCH: usize = 4000;

/// Un segmento con color RGBA.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub a: Vec3,
    pub b: Vec3,
    pub color: [f32; 4],
}

/// Lote de segmentos del mismo color convertido en malla.
pub struct Batch {
    pub color: [f32; 4],
    pub mesh: MeshBuilder,
}

pub const RED: [f32; 4] = [1.0, 0.2, 0.2, 1.0];
pub const GREEN: [f32; 4] = [0.2, 0.9, 0.3, 1.0];
pub const BLUE: [f32; 4] = [0.3, 0.45, 1.0, 1.0];
pub const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
pub const GRAY: [f32; 4] = [0.45, 0.45, 0.5, 1.0];
pub const YELLOW: [f32; 4] = [1.0, 0.9, 0.2, 1.0];

/// Acumulador de líneas de depuración.
#[derive(Debug, Clone, Default)]
pub struct DebugDraw {
    pub lines: Vec<Line>,
}

impl DebugDraw {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn clear(&mut self) {
        self.lines.clear();
    }
    pub fn len(&self) -> usize {
        self.lines.len()
    }
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Un segmento.
    pub fn line(&mut self, a: Vec3, b: Vec3, color: [f32; 4]) {
        self.lines.push(Line { a, b, color });
    }

    /// Caja alineada a los ejes: 12 aristas.
    pub fn aabb(&mut self, min: Vec3, max: Vec3, color: [f32; 4]) {
        let c = |i: usize| Vec3::new(if i & 1 == 0 { min.x } else { max.x }, if i & 2 == 0 { min.y } else { max.y }, if i & 4 == 0 { min.z } else { max.z });
        for i in 0..8usize {
            for bit in [1usize, 2, 4] {
                if i & bit == 0 {
                    self.line(c(i), c(i | bit), color);
                }
            }
        }
    }

    /// Ejes X (rojo), Y (verde), Z (azul) de `len` de largo desde `origin`.
    pub fn axes(&mut self, origin: Vec3, len: f32) {
        self.line(origin, origin + Vec3::X * len, RED);
        self.line(origin, origin + Vec3::Y * len, GREEN);
        self.line(origin, origin + Vec3::Z * len, BLUE);
    }

    /// Ejes de una transformación (columnas de `m`, con su escala).
    pub fn gizmo(&mut self, m: Mat4, len: f32) {
        let o = m.w_axis.truncate();
        self.line(o, o + m.x_axis.truncate().normalize_or_zero() * len, RED);
        self.line(o, o + m.y_axis.truncate().normalize_or_zero() * len, GREEN);
        self.line(o, o + m.z_axis.truncate().normalize_or_zero() * len, BLUE);
    }

    /// Circunferencia de `segs` lados en el plano perpendicular a `normal`.
    pub fn circle(&mut self, center: Vec3, normal: Vec3, radius: f32, segs: usize, color: [f32; 4]) {
        let n = normal.normalize_or_zero();
        if n == Vec3::ZERO || segs < 3 {
            return;
        }
        let (u, v) = basis(n);
        let pt = |k: usize| {
            let t = k as f32 / segs as f32 * std::f32::consts::TAU;
            center + (u * t.cos() + v * t.sin()) * radius
        };
        for k in 0..segs {
            self.line(pt(k), pt(k + 1), color);
        }
    }

    /// Esfera como tres circunferencias ortogonales.
    pub fn sphere(&mut self, center: Vec3, radius: f32, segs: usize, color: [f32; 4]) {
        for n in [Vec3::X, Vec3::Y, Vec3::Z] {
            self.circle(center, n, radius, segs, color);
        }
    }

    /// Flecha de `from` a `to` con cabeza de cuatro aletas (largo de la cabeza: 20% del segmento, como mucho `head_max`).
    pub fn arrow(&mut self, from: Vec3, to: Vec3, color: [f32; 4]) {
        self.line(from, to, color);
        let d = to - from;
        let len = d.length();
        if len < 1e-6 {
            return;
        }
        let dir = d / len;
        let head = (len * 0.2).min(len);
        let (u, v) = basis(dir);
        let base = to - dir * head;
        let r = head * 0.4;
        for w in [u, -u, v, -v] {
            self.line(to, base + w * r, color);
        }
    }

    /// Rejilla en el plano XZ a altura `y`, de `half` metros a cada lado del centro, cada `step`. Las líneas que pasan por
    /// el origen salen con `axis_x`/`axis_z` (línea sobre X en rojo apagado, sobre Z en azul apagado).
    pub fn grid(&mut self, center: Vec3, half: f32, step: f32, color: [f32; 4]) {
        if step <= 0.0 || half <= 0.0 {
            return;
        }
        let n = (half / step).floor() as i32;
        let cx = (center.x / step).round() * step;
        let cz = (center.z / step).round() * step;
        for i in -n..=n {
            let o = i as f32 * step;
            let (x, z) = (cx + o, cz + o);
            let cz_c = if x.abs() < step * 0.5 { BLUE.map(|c| c * 0.7) } else { color };
            let cx_c = if z.abs() < step * 0.5 { RED.map(|c| c * 0.7) } else { color };
            self.line(Vec3::new(x, center.y, cz - n as f32 * step), Vec3::new(x, center.y, cz + n as f32 * step), cz_c);
            self.line(Vec3::new(cx - n as f32 * step, center.y, z), Vec3::new(cx + n as f32 * step, center.y, z), cx_c);
        }
    }

    /// Cruz de tres ejes cortos centrada en `p` (marcas de puntos).
    pub fn cross(&mut self, p: Vec3, size: f32, color: [f32; 4]) {
        for a in [Vec3::X, Vec3::Y, Vec3::Z] {
            self.line(p - a * size, p + a * size, color);
        }
    }

    /// Convierte los segmentos en lotes de malla (prismas de `thickness` metros de lado), agrupados por color.
    pub fn batches(&self, thickness: f32) -> Vec<Batch> {
        let mut out: Vec<(Batch, usize)> = Vec::new();
        let h = thickness.max(1e-5) * 0.5;
        for l in &self.lines {
            let d = l.b - l.a;
            let len = d.length();
            if !(len > 1e-9) || !len.is_finite() {
                continue;
            }
            let (u, v) = basis(d / len);
            let (u, v) = (u * h, v * h);
            let ring = |p: Vec3| [p + u + v, p - u + v, p - u - v, p + u - v];
            let (ra, rb) = (ring(l.a), ring(l.b));
            let key = l.color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u32);
            let idx = out.iter().position(|(b, n)| *n < MAX_LINES_PER_BATCH && b.color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u32) == key);
            let i = idx.unwrap_or_else(|| {
                out.push((Batch { color: l.color, mesh: MeshBuilder::new() }, 0));
                out.len() - 1
            });
            let (b, n) = &mut out[i];
            *n += 1;
            let uv = [[0.0; 2]; 4];
            for k in 0..4 {
                let k2 = (k + 1) % 4;
                b.mesh.quad([ra[k], ra[k2], rb[k2], rb[k]], uv);
            }
        }
        out.into_iter().map(|(b, _)| b).collect()
    }
}

/// Base ortonormal (u, v) perpendicular a `n` (unitario).
pub fn basis(n: Vec3) -> (Vec3, Vec3) {
    let helper = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let u = n.cross(helper).normalize_or_zero();
    (u, n.cross(u).normalize_or_zero())
}

/// Grosor en metros para que una línea mida ~`px` píxeles a la distancia `dist` con campo de visión vertical `fov_y` y `h` píxeles de alto.
pub fn pixel_thickness(px: f32, dist: f32, fov_y: f32, h: u32) -> f32 {
    px * 2.0 * dist.max(1e-3) * (fov_y * 0.5).tan() / h.max(1) as f32
}

/// Proyecta un punto de mundo a píxeles de pantalla (origen arriba a la izquierda). `None` si queda detrás de la cámara.
pub fn project(view_proj: &Mat4, p: Vec3, w: u32, h: u32) -> Option<[f32; 2]> {
    let c = *view_proj * Vec4::new(p.x, p.y, p.z, 1.0);
    if c.w <= 1e-6 {
        return None;
    }
    let (x, y) = (c.x / c.w, c.y / c.w);
    Some([(x * 0.5 + 0.5) * w as f32, (1.0 - (y * 0.5 + 0.5)) * h as f32])
}

impl Renderer {
    /// Sube los segmentos como mallas sin iluminación (uno por lote de color). Solo costoso si hay muchas líneas;
    /// pensado para reconstruirse cada fotograma en los visores.
    pub fn upload_debug(&mut self, dd: &DebugDraw, thickness: f32) -> Vec<Model> {
        let mut assets = Assets::empty();
        let mut out = Vec::new();
        for (layer, b) in dd.batches(thickness).into_iter().enumerate() {
            let Ok(strip) = b.mesh.to_strip() else { continue };
            let mat = ProcMaterial { color: b.color, blend: Blend::Opaque, ..Default::default() };
            out.push(self.upload_mesh_layer(&mut assets, b.mesh.verts.clone(), &strip, &mat, true, layer as u32));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aabb_tiene_12_aristas_de_largo_correcto() {
        let mut d = DebugDraw::new();
        d.aabb(Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0), WHITE);
        assert_eq!(d.len(), 12);
        let total: f32 = d.lines.iter().map(|l| (l.b - l.a).length()).sum();
        assert!((total - 4.0 * (1.0 + 2.0 + 3.0)).abs() < 1e-4);
    }
    #[test]
    fn ejes_con_colores_y_direcciones() {
        let mut d = DebugDraw::new();
        d.axes(Vec3::ONE, 2.0);
        assert_eq!(d.len(), 3);
        assert_eq!((d.lines[0].b - d.lines[0].a), Vec3::X * 2.0);
        assert_eq!(d.lines[1].color, GREEN);
        assert_eq!(d.lines[2].color, BLUE);
    }
    #[test]
    fn esfera_y_circulo_cierran_y_tienen_el_radio() {
        let mut d = DebugDraw::new();
        d.circle(Vec3::new(1.0, 0.0, 0.0), Vec3::Y, 2.0, 16, WHITE);
        assert_eq!(d.len(), 16);
        for l in &d.lines {
            assert!(((l.a - Vec3::new(1.0, 0.0, 0.0)).length() - 2.0).abs() < 1e-4);
            assert!(l.a.y.abs() < 1e-5);
        }
        assert!((d.lines[15].b - d.lines[0].a).length() < 1e-4);
        let mut s = DebugDraw::new();
        s.sphere(Vec3::ZERO, 1.0, 12, WHITE);
        assert_eq!(s.len(), 36);
    }
    #[test]
    fn flecha_tiene_cuerpo_y_cuatro_aletas_en_la_punta() {
        let mut d = DebugDraw::new();
        d.arrow(Vec3::ZERO, Vec3::new(0.0, 0.0, 5.0), RED);
        assert_eq!(d.len(), 5);
        assert!(d.lines[1..].iter().all(|l| l.a == Vec3::new(0.0, 0.0, 5.0)));
        // arrow degenerada no entra en pánico
        d.arrow(Vec3::ONE, Vec3::ONE, RED);
    }
    #[test]
    fn rejilla_cuenta_y_marca_los_ejes() {
        let mut d = DebugDraw::new();
        d.grid(Vec3::ZERO, 2.0, 1.0, GRAY);
        assert_eq!(d.len(), 2 * 5);
        assert_eq!(d.lines.iter().filter(|l| l.color == GRAY).count(), 8);
        let mut v = DebugDraw::new();
        v.grid(Vec3::ZERO, 1.0, 0.0, GRAY);
        assert!(v.is_empty());
    }
    #[test]
    fn lotes_por_color_y_limite() {
        let mut d = DebugDraw::new();
        d.line(Vec3::ZERO, Vec3::X, RED);
        d.line(Vec3::ZERO, Vec3::Y, GREEN);
        d.line(Vec3::ZERO, Vec3::Z, RED);
        d.line(Vec3::ONE, Vec3::ONE, RED); // degenerada: se omite
        let b = d.batches(0.05);
        assert_eq!(b.len(), 2);
        let red = b.iter().find(|b| b.color == RED).unwrap();
        assert_eq!(red.mesh.verts.len(), 2 * 16);
        assert_eq!(red.mesh.tris.len(), 2 * 8);
        let mut big = DebugDraw::new();
        for _ in 0..MAX_LINES_PER_BATCH + 1 {
            big.line(Vec3::ZERO, Vec3::X, WHITE);
        }
        let b = big.batches(0.01);
        assert_eq!(b.len(), 2);
        assert!(b.iter().all(|b| b.mesh.to_strip().is_ok()));
    }
    #[test]
    fn proyeccion_centro_y_detras() {
        let vp = Mat4::perspective_rh(1.0, 1.0, 0.1, 100.0) * Mat4::look_at_rh(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let p = project(&vp, Vec3::ZERO, 200, 100).unwrap();
        assert!((p[0] - 100.0).abs() < 1e-3 && (p[1] - 50.0).abs() < 1e-3);
        assert!(project(&vp, Vec3::new(0.0, 0.0, 10.0), 200, 100).is_none());
        let up = project(&vp, Vec3::new(0.0, 1.0, 0.0), 200, 100).unwrap();
        assert!(up[1] < 50.0, "arriba en mundo = menor y en pantalla");
    }
    #[test]
    fn grosor_en_pixeles() {
        let t = pixel_thickness(2.0, 10.0, 1.0, 1000);
        assert!(t > 0.0 && t < 0.1);
        assert!((pixel_thickness(4.0, 10.0, 1.0, 1000) - 2.0 * t).abs() < 1e-6);
    }
}
