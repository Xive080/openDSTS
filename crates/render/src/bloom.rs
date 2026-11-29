//! Postproceso HDR: bloom (umbral suave + cadena de mips con filtrado dual) y composición con tonemap y gradación.
//!
//! La escena se dibuja en `Rgba16Float` (sin tonemap); aquí se extrae el brillo a media resolución, se baja por
//! `LEVELS` mips con 13 taps, se sube sumando con filtro de tienda 3x3 y se compone sobre la escena aplicando el
//! tonemap filmic y la gradación al `Rgba8UnormSrgb` final.

use wgpu::util::DeviceExt;

pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Niveles máximos de la cadena (el primero es media resolución).
pub const LEVELS: u32 = 6;

/// Parámetros de postproceso.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Post {
    pub bloom: bool,
    /// Mezcla del bloom sobre la escena (en unidades lineales HDR antes del tonemap).
    pub intensity: f32,
    /// Brillo (tras la exposición) por encima del cual empieza el bloom, y anchura de la rodilla suave.
    pub threshold: f32,
    pub knee: f32,
    /// Gradación en espacio de pantalla: 1 = neutra.
    pub saturation: f32,
    pub contrast: f32,
    pub tint: [f32; 3],
    /// Máscara de calidad (`lighting::Q_*`): 1 SSAO, 2 IBL del cielo, 4 sombras suaves, 8 tonemap filmic + gradación de la foto. 0 = aspecto clásico.
    pub quality: u32,
}

impl Default for Post {
    fn default() -> Self {
        Post { bloom: true, intensity: 0.30, threshold: 1.0, knee: 0.5, saturation: 1.0, contrast: 1.0, tint: [1.0; 3], quality: 0 }
    }
}

impl Post {
    /// Sin postproceso: camino LDR original (sin pasar por HDR).
    pub const OFF: Post = Post { bloom: false, intensity: 0.0, threshold: 1.0, knee: 0.5, saturation: 1.0, contrast: 1.0, tint: [1.0; 3], quality: 0 };

    /// ¿Hay gradación no neutra?
    pub fn graded(&self) -> bool {
        self.saturation != 1.0 || self.contrast != 1.0 || self.tint != [1.0; 3]
    }
    /// ¿Hace falta el camino HDR?
    pub fn needs_hdr(&self) -> bool {
        self.bloom || self.graded() || self.quality != 0
    }
    /// Banderas: `--no-bloom`, `--bloom x` (intensidad), `--bloom-threshold x`, `--bloom-knee x`, `--saturation x`,
    /// `--contrast x`, `--tint r,g,b`.
    pub fn apply_cli(&mut self, a: &[String]) {
        let val = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
        let num = |k: &str| val(k).and_then(|s| s.parse::<f32>().ok());
        if a.iter().any(|x| x == "--no-bloom") {
            self.bloom = false;
        }
        if let Some(v) = num("--bloom") {
            self.bloom = v > 0.0;
            self.intensity = v;
        }
        if let Some(v) = num("--bloom-threshold") {
            self.threshold = v;
        }
        if let Some(v) = num("--bloom-knee") {
            self.knee = v;
        }
        if let Some(v) = num("--saturation") {
            self.saturation = v;
        }
        if let Some(v) = num("--contrast") {
            self.contrast = v;
        }
        if let Some(v) = num("--quality") {
            self.quality = v.max(0.0) as u32;
        }
        if a.iter().any(|x| x == "--ssr") {
            self.quality |= crate::lighting::Q_SSR;
        }
        if a.iter().any(|x| x == "--taa") {
            self.quality |= crate::lighting::Q_TAA;
        }
        if let Some(t) = val("--tint") {
            let v: Vec<f32> = t.split(',').filter_map(|x| x.parse().ok()).collect();
            if v.len() == 3 {
                self.tint = [v[0], v[1], v[2]];
            }
        }
    }
}

/// Número de niveles de la cadena para una imagen `w`x`h`.
pub fn levels_for(w: u32, h: u32) -> u32 {
    let half = (w.min(h) / 2).max(1);
    LEVELS.min(32 - half.leading_zeros())
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PU {
    a: [f32; 4],
    b: [f32; 4],
    tint: [f32; 4],
    texel: [f32; 4],
}

/// Pipelines del postproceso.
pub(crate) struct BloomPipes {
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    prefilter: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
}

impl BloomPipes {
    pub(crate) fn new(d: &wgpu::Device, out_format: wgpu::TextureFormat) -> Self {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("bloom"), source: wgpu::ShaderSource::Wgsl(include_str!("bloom.wgsl").into()) });
        let f = wgpu::ShaderStages::FRAGMENT;
        let tex = |binding| wgpu::BindGroupLayoutEntry { binding, visibility: f, ty: crate::tex_ty(), count: None };
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bloom"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: f, ty: crate::uniform_ty(), count: None },
                tex(1),
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: f, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                tex(3),
                tex(4),
            ],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let add = wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add }, alpha: wgpu::BlendComponent::OVER };
        let mk = |entry: &str, fmt: wgpu::TextureFormat, blend: Option<wgpu::BlendState>| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(entry), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: fmt, blend, write_mask: wgpu::ColorWrites::ALL })] }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        BloomPipes {
            prefilter: mk("fs_prefilter", HDR_FORMAT, None),
            down: mk("fs_down", HDR_FORMAT, None),
            up: mk("fs_up", HDR_FORMAT, Some(add)),
            composite: mk("fs_composite", out_format, None),
            bgl,
            sampler,
        }
    }

    /// Codifica bloom + composición: lee `scene` (HDR, `w`x`h`) y escribe en `out`. `dummy` es una textura negra
    /// que se usa como "bloom" cuando solo hay gradación.
    pub(crate) fn encode(&self, d: &wgpu::Device, enc: &mut wgpu::CommandEncoder, scene: &wgpu::TextureView, dummy: &wgpu::TextureView, out: &wgpu::TextureView, post: &Post, tone: bool, ao: Option<&wgpu::TextureView>, (w, h): (u32, u32)) {
        let uni = |src_size: (u32, u32), up_scale: f32| {
            let u = PU {
                a: [post.threshold, post.knee.max(1e-3), if post.bloom { post.intensity } else { 0.0 }, tone as u32 as f32],
                b: [post.saturation, post.contrast, up_scale, ao.is_some() as u32 as f32],
                tint: [post.tint[0], post.tint[1], post.tint[2], (post.quality & 8 != 0) as u32 as f32],
                texel: [1.0 / src_size.0 as f32, 1.0 / src_size.1 as f32, (post.quality & 2048 != 0) as u32 as f32, (post.quality & 8192 != 0) as u32 as f32],
            };
            d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::bytes_of(&u), usage: wgpu::BufferUsages::UNIFORM })
        };
        let bg = |u: &wgpu::Buffer, src: &wgpu::TextureView, scn: &wgpu::TextureView| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: u.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(scn) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(ao.unwrap_or(dummy)) },
                ],
            })
        };
        let pass = |enc: &mut wgpu::CommandEncoder, pipe: &wgpu::RenderPipeline, bg: &wgpu::BindGroup, target: &wgpu::TextureView, load: wgpu::LoadOp<wgpu::Color>| {
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bloom"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } })],
                ..Default::default()
            });
            p.set_pipeline(pipe);
            p.set_bind_group(0, bg, &[]);
            p.draw(0..3, 0..1);
        };
        let mut bloom_view: Option<wgpu::TextureView> = None;
        let n = levels_for(w, h);
        if post.bloom && post.intensity > 0.0 {
            let (w0, h0) = ((w / 2).max(1), (h / 2).max(1));
            let tex = d.create_texture(&wgpu::TextureDescriptor {
                label: Some("bloom"),
                size: wgpu::Extent3d { width: w0, height: h0, depth_or_array_layers: 1 },
                mip_level_count: n,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let mip = |l: u32| tex.create_view(&wgpu::TextureViewDescriptor { base_mip_level: l, mip_level_count: Some(1), ..Default::default() });
            let views: Vec<wgpu::TextureView> = (0..n).map(mip).collect();
            let size = |l: u32| ((w0 >> l).max(1), (h0 >> l).max(1));
            let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
            // extracción de brillo: escena (w x h) -> nivel 0
            let u = uni((w, h), 1.0);
            pass(enc, &self.prefilter, &bg(&u, scene, scene), &views[0], clear);
            for l in 1..n {
                let u = uni(size(l - 1), 1.0);
                pass(enc, &self.down, &bg(&u, &views[l as usize - 1], scene), &views[l as usize], clear);
            }
            // subida: cada nivel suma el inferior (mezcla aditiva sobre su propio contenido)
            for l in (0..n - 1).rev() {
                let u = uni(size(l + 1), 1.0);
                pass(enc, &self.up, &bg(&u, &views[l as usize + 1], scene), &views[l as usize], wgpu::LoadOp::Load);
            }
            bloom_view = Some(views.into_iter().next().unwrap());
        }
        let u = uni((w, h), 1.0);
        let src = bloom_view.as_ref().unwrap_or(dummy);
        pass(enc, &self.composite, &bg(&u, src, scene), out, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn niveles() {
        assert_eq!(levels_for(1280, 720), 6);
        assert_eq!(levels_for(64, 64), 6);
        assert_eq!(levels_for(16, 16), 4);
        assert_eq!(levels_for(2, 2), 1);
    }

    #[test]
    fn banderas() {
        let mut p = Post::default();
        assert!(p.bloom && p.needs_hdr());
        p.apply_cli(&["--no-bloom".into()]);
        assert!(!p.bloom && !p.needs_hdr());
        p.apply_cli(&["--bloom".into(), "0.8".into(), "--saturation".into(), "1.2".into(), "--tint".into(), "1,0.9,0.8".into()]);
        assert!(p.bloom && p.intensity == 0.8 && p.graded() && p.tint == [1.0, 0.9, 0.8]);
        assert!(!Post::OFF.needs_hdr());
    }
}
