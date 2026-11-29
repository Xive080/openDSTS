//! Efectos de pantalla sobre la escena HDR: SSR (`Q_SSR`, reflejos del agua en espacio de pantalla con espuma y
//! absorcion) y TAA (`Q_TAA`, jitter Halton + reproyeccion de camara + clamp de vecindad). Cada uno es una pasada de
//! pantalla completa que escribe una textura `Rgba16Float` y se activa por su bit de calidad.

use glam::Mat4;
use wgpu::util::DeviceExt;

/// Historial del TAA entre fotogramas.
pub(crate) struct TaaState {
    pub tex: wgpu::Texture,
    pub size: (u32, u32),
    pub prev_vp: Mat4,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FU {
    inv_vp: [[f32; 4]; 4],
    vp: [[f32; 4]; 4],
    prev_vp: [[f32; 4]; 4],
    eye: [f32; 4],
    size: [f32; 4],
    p: [f32; 4],
}

pub(crate) struct FxPipes {
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    ssr: wgpu::RenderPipeline,
    taa: wgpu::RenderPipeline,
}

/// Secuencia de baja discrepancia (base 2 y 3) para el jitter sub-pixel; `i >= 1`.
pub(crate) fn halton(mut i: u32, base: u32) -> f32 {
    let (mut f, mut r) = (1.0f32, 0.0f32);
    while i > 0 {
        f /= base as f32;
        r += f * (i % base) as f32;
        i /= base;
    }
    r
}

/// Desplazamiento de jitter en pixeles (-0.5..0.5) del fotograma `frame` (ciclo de 8).
pub(crate) fn jitter(frame: u32) -> (f32, f32) {
    let i = frame % 8 + 1;
    (halton(i, 2) - 0.5, halton(i, 3) - 0.5)
}

/// Aplica el jitter (pixeles) a una matriz vista-proyeccion.
pub(crate) fn jittered(vp: Mat4, (jx, jy): (f32, f32), w: u32, h: u32) -> Mat4 {
    Mat4::from_translation(glam::Vec3::new(2.0 * jx / w as f32, 2.0 * jy / h as f32, 0.0)) * vp
}

pub(crate) struct FxParams {
    pub vp: Mat4,
    pub prev_vp: Mat4,
    pub eye: glam::Vec3,
    pub size: (u32, u32),
    pub time: f32,
    pub history_valid: bool,
    pub ssr_strength: f32,
}

impl FxPipes {
    pub(crate) fn new(d: &wgpu::Device) -> Self {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("fx"), source: wgpu::ShaderSource::Wgsl(include_str!("fx.wgsl").into()) });
        let f = wgpu::ShaderStages::FRAGMENT;
        let nf_tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: f,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: f, ty: crate::uniform_ty(), count: None },
                nf_tex(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: f,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: true },
                    count: None,
                },
                nf_tex(3),
                wgpu::BindGroupLayoutEntry { binding: 4, visibility: f, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let mk = |entry: &str| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(entry), compilation_options: Default::default(), targets: &[Some(crate::bloom::HDR_FORMAT.into())] }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, address_mode_u: wgpu::AddressMode::ClampToEdge, address_mode_v: wgpu::AddressMode::ClampToEdge, ..Default::default() });
        FxPipes { ssr: mk("fs_ssr"), taa: mk("fs_taa"), bgl, sampler }
    }

    fn run(&self, d: &wgpu::Device, enc: &mut wgpu::CommandEncoder, taa: bool, src: &wgpu::TextureView, depth: &wgpu::TextureView, hist: &wgpu::TextureView, p: &FxParams) -> wgpu::Texture {
        let (w, h) = p.size;
        let out = d.create_texture(&wgpu::TextureDescriptor {
            label: Some(if taa { "taa" } else { "ssr" }),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: crate::bloom::HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let u = FU {
            inv_vp: p.vp.inverse().to_cols_array_2d(),
            vp: p.vp.to_cols_array_2d(),
            prev_vp: p.prev_vp.to_cols_array_2d(),
            eye: [p.eye.x, p.eye.y, p.eye.z, 0.0],
            size: [w as f32, h as f32, p.time, p.history_valid as u32 as f32],
            p: [p.ssr_strength, 60.0, 40.0, 0.9],
        };
        let ub = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::bytes_of(&u), usage: wgpu::BufferUsages::UNIFORM });
        let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: ub.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(depth) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(hist) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let ov = out.create_view(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(if taa { "taa" } else { "ssr" }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &ov, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                ..Default::default()
            });
            pass.set_pipeline(if taa { &self.taa } else { &self.ssr });
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
        out
    }

    /// SSR + espuma + absorcion sobre el agua marcada en el alfa de `src`.
    pub(crate) fn encode_ssr(&self, d: &wgpu::Device, enc: &mut wgpu::CommandEncoder, src: &wgpu::TextureView, depth: &wgpu::TextureView, p: &FxParams) -> wgpu::Texture {
        self.run(d, enc, false, src, depth, src, p)
    }

    /// Resolve temporal: mezcla `src` con el historial reproyectado y devuelve la textura resultante (el nuevo historial).
    pub(crate) fn encode_taa(&self, d: &wgpu::Device, enc: &mut wgpu::CommandEncoder, src: &wgpu::TextureView, depth: &wgpu::TextureView, hist: &wgpu::TextureView, p: &FxParams) -> wgpu::Texture {
        self.run(d, enc, true, src, depth, hist, p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn halton_en_rango_y_distinto() {
        let mut v = Vec::new();
        for f in 0..8 {
            let (x, y) = jitter(f);
            assert!((-0.5..0.5).contains(&x) && (-0.5..0.5).contains(&y));
            v.push((x.to_bits(), y.to_bits()));
        }
        v.sort();
        v.dedup();
        assert_eq!(v.len(), 8);
        assert_eq!(jitter(0), jitter(8));
    }
    #[test]
    fn jitter_desplaza_ndc() {
        let vp = Mat4::IDENTITY;
        let j = jittered(vp, (0.5, -0.5), 100, 100);
        let c = j * glam::Vec4::new(0.0, 0.0, 0.5, 1.0);
        assert!((c.x - 0.01).abs() < 1e-6 && (c.y + 0.01).abs() < 1e-6);
    }
}
