//! Superposición 2D de depuración: texto bitmap y rectángulos en píxeles de pantalla.
//!
//! Se dibuja en una pasada propia DESPUÉS del postproceso (sobre la imagen final, sin tonemap ni TAA), por lo que
//! sale igual en la ventana y en `--screenshot`. La API es deliberadamente mínima para que un futuro crate de UI
//! la reutilice: [`Overlay::draw_rect`], [`Overlay::draw_text`], [`Overlay::text_width`] y [`Overlay::clear`].
//!
//! Coordenadas: píxeles con el origen arriba a la izquierda; colores `[r, g, b, a]` sRGB en 0..1 (alfa recto).
//! La fuente es una tabla 5x7 incrustada (ASCII imprimible 0x20..=0x7E; el resto se dibuja como `?`) y se sube
//! a un atlas de 128x48 al crear la pasada; no hay ficheros externos. Cada glifo y cada rectángulo es una
//! instancia de un cuadrado (una sola llamada de dibujo por fotograma).

use wgpu::util::DeviceExt;

/// Columnas de cada glifo 5x7 (bit 0 = fila superior) para ASCII 0x20..=0x7E.
pub const FONT_5X7: [[u8; 5]; 95] = [
    [0x00, 0x00, 0x00, 0x00, 0x00], [0x00, 0x00, 0x5F, 0x00, 0x00], [0x00, 0x07, 0x00, 0x07, 0x00], [0x14, 0x7F, 0x14, 0x7F, 0x14],
    [0x24, 0x2A, 0x7F, 0x2A, 0x12], [0x23, 0x13, 0x08, 0x64, 0x62], [0x36, 0x49, 0x55, 0x22, 0x50], [0x00, 0x05, 0x03, 0x00, 0x00],
    [0x00, 0x1C, 0x22, 0x41, 0x00], [0x00, 0x41, 0x22, 0x1C, 0x00], [0x14, 0x08, 0x3E, 0x08, 0x14], [0x08, 0x08, 0x3E, 0x08, 0x08],
    [0x00, 0x50, 0x30, 0x00, 0x00], [0x08, 0x08, 0x08, 0x08, 0x08], [0x00, 0x60, 0x60, 0x00, 0x00], [0x20, 0x10, 0x08, 0x04, 0x02],
    [0x3E, 0x51, 0x49, 0x45, 0x3E], [0x00, 0x42, 0x7F, 0x40, 0x00], [0x42, 0x61, 0x51, 0x49, 0x46], [0x21, 0x41, 0x45, 0x4B, 0x31],
    [0x18, 0x14, 0x12, 0x7F, 0x10], [0x27, 0x45, 0x45, 0x45, 0x39], [0x3C, 0x4A, 0x49, 0x49, 0x30], [0x01, 0x71, 0x09, 0x05, 0x03],
    [0x36, 0x49, 0x49, 0x49, 0x36], [0x06, 0x49, 0x49, 0x29, 0x1E], [0x00, 0x36, 0x36, 0x00, 0x00], [0x00, 0x56, 0x36, 0x00, 0x00],
    [0x08, 0x14, 0x22, 0x41, 0x00], [0x14, 0x14, 0x14, 0x14, 0x14], [0x00, 0x41, 0x22, 0x14, 0x08], [0x02, 0x01, 0x51, 0x09, 0x06],
    [0x32, 0x49, 0x79, 0x41, 0x3E], [0x7E, 0x11, 0x11, 0x11, 0x7E], [0x7F, 0x49, 0x49, 0x49, 0x36], [0x3E, 0x41, 0x41, 0x41, 0x22],
    [0x7F, 0x41, 0x41, 0x22, 0x1C], [0x7F, 0x49, 0x49, 0x49, 0x41], [0x7F, 0x09, 0x09, 0x09, 0x01], [0x3E, 0x41, 0x49, 0x49, 0x7A],
    [0x7F, 0x08, 0x08, 0x08, 0x7F], [0x00, 0x41, 0x7F, 0x41, 0x00], [0x20, 0x40, 0x41, 0x3F, 0x01], [0x7F, 0x08, 0x14, 0x22, 0x41],
    [0x7F, 0x40, 0x40, 0x40, 0x40], [0x7F, 0x02, 0x0C, 0x02, 0x7F], [0x7F, 0x04, 0x08, 0x10, 0x7F], [0x3E, 0x41, 0x41, 0x41, 0x3E],
    [0x7F, 0x09, 0x09, 0x09, 0x06], [0x3E, 0x41, 0x51, 0x21, 0x5E], [0x7F, 0x09, 0x19, 0x29, 0x46], [0x46, 0x49, 0x49, 0x49, 0x31],
    [0x01, 0x01, 0x7F, 0x01, 0x01], [0x3F, 0x40, 0x40, 0x40, 0x3F], [0x1F, 0x20, 0x40, 0x20, 0x1F], [0x3F, 0x40, 0x38, 0x40, 0x3F],
    [0x63, 0x14, 0x08, 0x14, 0x63], [0x07, 0x08, 0x70, 0x08, 0x07], [0x61, 0x51, 0x49, 0x45, 0x43], [0x00, 0x7F, 0x41, 0x41, 0x00],
    [0x02, 0x04, 0x08, 0x10, 0x20], [0x00, 0x41, 0x41, 0x7F, 0x00], [0x04, 0x02, 0x01, 0x02, 0x04], [0x40, 0x40, 0x40, 0x40, 0x40],
    [0x00, 0x01, 0x02, 0x04, 0x00], [0x20, 0x54, 0x54, 0x54, 0x78], [0x7F, 0x48, 0x44, 0x44, 0x38], [0x38, 0x44, 0x44, 0x44, 0x20],
    [0x38, 0x44, 0x44, 0x48, 0x7F], [0x38, 0x54, 0x54, 0x54, 0x18], [0x08, 0x7E, 0x09, 0x01, 0x02], [0x0C, 0x52, 0x52, 0x52, 0x3E],
    [0x7F, 0x08, 0x04, 0x04, 0x78], [0x00, 0x44, 0x7D, 0x40, 0x00], [0x20, 0x40, 0x44, 0x3D, 0x00], [0x7F, 0x10, 0x28, 0x44, 0x00],
    [0x00, 0x41, 0x7F, 0x40, 0x00], [0x7C, 0x04, 0x18, 0x04, 0x78], [0x7C, 0x08, 0x04, 0x04, 0x78], [0x38, 0x44, 0x44, 0x44, 0x38],
    [0x7C, 0x14, 0x14, 0x14, 0x08], [0x08, 0x14, 0x14, 0x18, 0x7C], [0x7C, 0x08, 0x04, 0x04, 0x08], [0x48, 0x54, 0x54, 0x54, 0x20],
    [0x04, 0x3F, 0x44, 0x40, 0x20], [0x3C, 0x40, 0x40, 0x20, 0x7C], [0x1C, 0x20, 0x40, 0x20, 0x1C], [0x3C, 0x40, 0x30, 0x40, 0x3C],
    [0x44, 0x28, 0x10, 0x28, 0x44], [0x0C, 0x50, 0x50, 0x50, 0x3C], [0x44, 0x64, 0x54, 0x4C, 0x44], [0x00, 0x08, 0x36, 0x41, 0x00],
    [0x00, 0x00, 0x7F, 0x00, 0x00], [0x00, 0x41, 0x36, 0x08, 0x00], [0x08, 0x04, 0x08, 0x10, 0x08],
];

/// Avance horizontal de un glifo en píxeles (5 de glifo + 1 de separación).
pub const ADVANCE: u32 = 6;
/// Avance vertical de una línea en píxeles (7 de glifo + 2 de interlineado).
pub const LINE_HEIGHT: u32 = 9;
/// Alto del glifo en píxeles.
pub const GLYPH_H: u32 = 7;

const CELL: u32 = 8;
const ATLAS_W: u32 = 16 * CELL;
const ATLAS_H: u32 = 6 * CELL;
/// Celda del atlas totalmente opaca (sirve para los rectángulos).
const WHITE_CELL: u32 = 95;

/// Un cuadrado dibujado: rectángulo en píxeles, rectángulo de textura y color lineal.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Quad {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub color: [f32; 4],
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Índice del glifo de `c` en [`FONT_5X7`]; lo que no es ASCII imprimible usa `?`.
pub fn glyph_index(c: char) -> usize {
    let u = c as u32;
    if (0x20..=0x7E).contains(&u) { (u - 0x20) as usize } else { (b'?' - 0x20) as usize }
}

/// Lista de dibujo de un fotograma. Se rellena con `draw_*` y se pasa a `Extras::overlay`.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    quads: Vec<Quad>,
    /// Ampliación entera del texto (1 = glifos de 5x7 px). Afecta a `draw_text` y `text_width` siguientes.
    pub scale: u32,
}

impl Overlay {
    pub fn new() -> Self {
        Self { quads: Vec::new(), scale: 1 }
    }
    /// Vacía la lista (para reutilizar la asignación en el fotograma siguiente).
    pub fn clear(&mut self) {
        self.quads.clear();
    }
    pub fn is_empty(&self) -> bool {
        self.quads.is_empty()
    }
    pub fn quads(&self) -> &[Quad] {
        &self.quads
    }
    fn s(&self) -> u32 {
        self.scale.max(1)
    }
    fn cell_uv(idx: u32) -> [f32; 4] {
        let (cx, cy) = ((idx % 16 * CELL) as f32, (idx / 16 * CELL) as f32);
        [cx / ATLAS_W as f32, cy / ATLAS_H as f32, (cx + ADVANCE as f32) / ATLAS_W as f32, (cy + CELL as f32) / ATLAS_H as f32]
    }
    /// Rectángulo relleno de `w`x`h` px con la esquina superior izquierda en (`x`, `y`).
    pub fn draw_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        let c = (WHITE_CELL % 16 * CELL + CELL / 2) as f32 / ATLAS_W as f32;
        let r = (WHITE_CELL / 16 * CELL + CELL / 2) as f32 / ATLAS_H as f32;
        self.quads.push(Quad { rect: [x, y, w, h], uv: [c, r, c, r], color: lin(color) });
    }
    /// Texto con la esquina superior izquierda en (`x`, `y`); `\n` baja una línea. Los espacios no generan cuadrados.
    pub fn draw_text(&mut self, x: f32, y: f32, color: [f32; 4], text: &str) {
        let s = self.s() as f32;
        let (mut cx, mut cy) = (x, y);
        let col = lin(color);
        for ch in text.chars() {
            match ch {
                '\n' => {
                    cx = x;
                    cy += LINE_HEIGHT as f32 * s;
                }
                ' ' => cx += ADVANCE as f32 * s,
                _ => {
                    // el atlas guarda glifos de 5 columnas + 1 de separacion en celdas de 8x8; se dibuja la celda de 6x8
                    self.quads.push(Quad { rect: [cx, cy, ADVANCE as f32 * s, CELL as f32 * s], uv: Self::cell_uv(glyph_index(ch) as u32), color: col });
                    cx += ADVANCE as f32 * s;
                }
            }
        }
    }
    /// Ancho en píxeles de la línea más larga de `text` con la escala actual (sin la separación final).
    pub fn text_width(&self, text: &str) -> u32 {
        let n = text.split('\n').map(|l| l.chars().count() as u32).max().unwrap_or(0);
        if n == 0 { 0 } else { (n * ADVANCE - 1) * self.s() }
    }
    /// Alto en píxeles de `text` (número de líneas) con la escala actual.
    pub fn text_height(&self, text: &str) -> u32 {
        let n = text.split('\n').count() as u32;
        ((n - 1) * LINE_HEIGHT + GLYPH_H) * self.s()
    }
}

fn lin(c: [f32; 4]) -> [f32; 4] {
    [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), c[3]]
}

/// Genera los píxeles RGBA8 del atlas (128x48): blanco con alfa = cobertura del glifo.
pub fn build_atlas() -> Vec<u8> {
    let mut px = vec![255u8; (ATLAS_W * ATLAS_H * 4) as usize];
    for i in 0..ATLAS_W * ATLAS_H {
        px[(i * 4 + 3) as usize] = 0;
    }
    for (i, cols) in FONT_5X7.iter().enumerate() {
        let (ox, oy) = (i as u32 % 16 * CELL, i as u32 / 16 * CELL);
        for (x, col) in cols.iter().enumerate() {
            for y in 0..GLYPH_H {
                if col >> y & 1 != 0 {
                    px[(((oy + y) * ATLAS_W + ox + x as u32) * 4 + 3) as usize] = 255;
                }
            }
        }
    }
    let (ox, oy) = (WHITE_CELL % 16 * CELL, WHITE_CELL / 16 * CELL);
    for y in 0..CELL {
        for x in 0..CELL {
            px[(((oy + y) * ATLAS_W + ox + x) * 4 + 3) as usize] = 255;
        }
    }
    px
}

/// Recursos de GPU de la pasada (pipeline, atlas y uniforme del tamaño de pantalla).
pub struct OverlayGpu {
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    screen: wgpu::Buffer,
}

impl OverlayGpu {
    /// `format`: formato de la textura destino (la imagen final).
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("overlay"), source: wgpu::ShaderSource::Wgsl(include_str!("overlay.wgsl").into()) });
        let atlas = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("overlay atlas"),
                size: wgpu::Extent3d { width: ATLAS_W, height: ATLAS_H, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &build_atlas(),
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Nearest, min_filter: wgpu::FilterMode::Nearest, ..Default::default() });
        let screen = device.create_buffer(&wgpu::BufferDescriptor { label: Some("overlay pantalla"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let vis = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: vis, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let view = atlas.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: screen.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("overlay"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Quad>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &attrs }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        Self { pipeline, bind, screen }
    }

    /// Codifica la pasada sobre `target` (carga el contenido existente). No hace nada si la lista está vacía.
    pub fn encode(&self, device: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, ov: &Overlay, size: (u32, u32)) {
        if ov.is_empty() {
            return;
        }
        queue.write_buffer(&self.screen, 0, bytemuck::bytes_of(&[size.0 as f32, size.1 as f32, 0.0f32, 0.0]));
        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("overlay cuadrados"), contents: bytemuck::cast_slice(ov.quads()), usage: wgpu::BufferUsages::VERTEX });
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("overlay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_vertex_buffer(0, vb.slice(..));
        pass.draw(0..4, 0..ov.quads().len() as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_fuente_cubre_el_ascii_imprimible() {
        assert_eq!(FONT_5X7.len(), 0x7E - 0x20 + 1);
        let mut vistos = std::collections::HashSet::new();
        for (i, g) in FONT_5X7.iter().enumerate() {
            let c = (0x20 + i as u8) as char;
            if c == ' ' {
                assert!(g.iter().all(|&b| b == 0));
            } else {
                assert!(g.iter().any(|&b| b != 0), "glifo vacio: {c:?}");
                assert!(vistos.insert(*g), "glifo repetido: {c:?}");
            }
            assert!(g.iter().all(|&b| b < 0x80), "fila fuera de 7 bits: {c:?}");
        }
        assert_eq!(glyph_index('A'), 0x41 - 0x20);
        assert_eq!(glyph_index('é'), glyph_index('?'));
    }

    #[test]
    fn el_atlas_marca_glifos_y_celda_blanca() {
        let a = build_atlas();
        assert_eq!(a.len(), (ATLAS_W * ATLAS_H * 4) as usize);
        let alfa = |x: u32, y: u32| a[((y * ATLAS_W + x) * 4 + 3) as usize];
        // 'I' (0x49): columna central completa
        let i = glyph_index('I') as u32;
        assert_eq!(alfa(i % 16 * CELL + 2, i / 16 * CELL + 3), 255);
        assert_eq!(alfa(i % 16 * CELL + 5, i / 16 * CELL), 0);
        let (bx, by) = (WHITE_CELL % 16 * CELL, WHITE_CELL / 16 * CELL);
        assert!((0..CELL).all(|k| alfa(bx + k, by + k) == 255));
    }

    #[test]
    fn el_ancho_del_texto_sale_de_la_rejilla() {
        let mut o = Overlay::new();
        assert_eq!(o.text_width(""), 0);
        assert_eq!(o.text_width("A"), 5);
        assert_eq!(o.text_width("ABC"), 17);
        assert_eq!(o.text_width("AB\nABCD"), 23);
        assert_eq!(o.text_height("A"), 7);
        assert_eq!(o.text_height("A\nB"), 16);
        o.scale = 2;
        assert_eq!(o.text_width("ABC"), 34);
        assert_eq!(o.text_height("A\nB"), 32);
    }

    #[test]
    fn draw_text_coloca_los_glifos_en_la_rejilla() {
        let mut o = Overlay::new();
        o.draw_text(10.0, 20.0, [1.0, 1.0, 1.0, 1.0], "A B\nC");
        let q = o.quads();
        assert_eq!(q.len(), 3); // el espacio no dibuja
        assert_eq!(q[0].rect[..2], [10.0, 20.0]);
        assert_eq!(q[1].rect[..2], [10.0 + 2.0 * ADVANCE as f32, 20.0]);
        assert_eq!(q[2].rect[..2], [10.0, 20.0 + LINE_HEIGHT as f32]);
        o.clear();
        assert!(o.is_empty());
        o.draw_rect(1.0, 2.0, 3.0, 4.0, [1.0, 0.0, 0.0, 0.5]);
        assert_eq!(o.quads()[0].rect, [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(o.quads()[0].color[3], 0.5);
        assert_eq!(o.quads()[0].color[0], 1.0);
    }

    /// Una captura con superposición solo cambia los píxeles de la zona dibujada (se omite sin GPU).
    #[test]
    fn la_captura_con_overlay_difiere_solo_en_su_zona() {
        use crate::{Camera, Env, Extras, Renderer};
        let Ok(r) = Renderer::new() else { return };
        let (w, h) = (192u32, 108u32);
        let cam = Camera { eye: glam::Vec3::new(0.0, 1.0, 5.0), target: glam::Vec3::ZERO, near: 0.1, far: 100.0, fov_y: 1.0, projection: Default::default(), roll: 0.0 };
        let env = Env::default();
        let base = r.render_scene_ex(&[], &env, &cam, w, h, &Extras::NONE);
        let mut ov = Overlay::new();
        ov.draw_rect(10.0, 12.0, 80.0, 30.0, [0.0, 0.0, 0.0, 1.0]);
        ov.draw_text(14.0, 16.0, [1.0, 1.0, 1.0, 1.0], "FPS 60\nabc xyz");
        let con = r.render_scene_ex(&[], &env, &cam, w, h, &Extras { overlay: Some(&ov), ..Extras::NONE });
        assert_eq!(base.len(), con.len());
        let (mut dentro, mut fuera) = (0, 0);
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                if base[i..i + 4] != con[i..i + 4] {
                    if (10..90).contains(&x) && (12..42).contains(&y) { dentro += 1 } else { fuera += 1 }
                }
            }
        }
        assert_eq!(fuera, 0, "pixeles cambiados fuera del panel");
        assert!(dentro > 1000, "el panel casi no cambia nada: {dentro}");
        // el texto blanco aparece sobre el fondo negro: hay pixeles casi blancos dentro del panel
        let blancos = (12..42).flat_map(|y| (10..90).map(move |x| (x, y))).filter(|&(x, y)| con[((y * w + x) * 4) as usize] > 240).count();
        assert!(blancos > 30, "no se ve texto: {blancos}");
    }
}
