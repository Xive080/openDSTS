//! Presentación en una ventana (superficie wgpu): la escena se dibuja fuera de pantalla (`Rgba8UnormSrgb`) y se
//! copia con un triángulo a pantalla completa al formato que tenga la superficie (suele ser `Bgra8UnormSrgb`).

use crate::{Camera, Env, Extras, Instance, Renderer};

/// Pipeline de copia a un formato de superficie concreto.
pub struct Presenter {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

const BLIT: &str = "
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
struct O { @builtin(position) p: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> O {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: O;
    o.p = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}
@fragment fn fs(o: O) -> @location(0) vec4<f32> { return textureSample(src, samp, o.uv); }
";

impl Renderer {
    /// Crea el pipeline de copia para superficies de formato `format` (debe ser sRGB para no alterar los colores).
    pub fn make_presenter(&self, format: wgpu::TextureFormat) -> Presenter {
        let d = &self.device;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("blit"), source: wgpu::ShaderSource::Wgsl(BLIT.into()) });
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: crate::tex_ty(), count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("presentar"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(format.into())] }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        Presenter { pipeline, bgl, sampler }
    }

    /// Configura la superficie al tamaño dado (Fifo = vsync). Devuelve el formato elegido (sRGB si hay).
    pub fn configure_surface(&self, surface: &wgpu::Surface, w: u32, h: u32) -> wgpu::SurfaceConfiguration {
        let caps = surface.get_capabilities(&self.adapter);
        let format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
        // ENGINE_PRESENT=fifo|mailbox|immediate|relaxed (diagnostico; si el modo no existe se usa Fifo)
        let want = match std::env::var("ENGINE_PRESENT").ok().as_deref() {
            Some("mailbox") => wgpu::PresentMode::Mailbox,
            Some("immediate") => wgpu::PresentMode::Immediate,
            Some("relaxed") => wgpu::PresentMode::FifoRelaxed,
            _ => wgpu::PresentMode::Fifo,
        };
        let present_mode = if caps.present_modes.contains(&want) { want } else { wgpu::PresentMode::Fifo };
        let cfg = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: w.max(1),
            height: h.max(1),
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(&self.device, &cfg);
        cfg
    }

    /// Dibuja la escena y la presenta en la superficie. Devuelve `false` si hay que reconfigurar (superficie perdida/desactualizada).
    pub fn render_to_surface(&self, surface: &wgpu::Surface, p: &Presenter, insts: &[Instance], env: &Env, cam: &Camera, w: u32, h: u32, ex: &Extras) -> bool {
        let frame = match surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Timeout) => return true,
            Err(_) => return false,
        };
        self.taa_live.set(true);
        let (mut enc, resolve) = self.encode_scene(insts, env, cam, w, h, ex);
        self.taa_live.set(false);
        let src = resolve.create_view(&Default::default());
        let view = frame.texture.create_view(&Default::default());
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &p.bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&src) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&p.sampler) }],
        });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("presentar"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                ..Default::default()
            });
            pass.set_pipeline(&p.pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
        frame.present();
        true
    }
}
