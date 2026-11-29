//! Pasada GPU de interfaz de usuario: cuadrados instanciados con un atlas RGBA dinámico.
//!
//! El crate `ui` (texto vectorial, maquetación, primitivas) genera una [`UiLayer`]: lista de [`UiQuad`] en
//! píxeles de pantalla y los píxeles del atlas con un número de revisión. Esta pasada solo sube el atlas cuando
//! la revisión cambia y dibuja todo en una llamada. Se codifica tras el postproceso y ANTES del overlay del
//! inspector (así el inspector siempre queda encima). Dos modos: textura del atlas (glifos, iconos, nueve-cortes)
//! y rectángulo redondeado con borde por campo de distancia. Colores en lineal con alfa recto.

use std::cell::RefCell;
use wgpu::util::DeviceExt;

/// Un cuadrado de interfaz. `params` = [radio, grosor de borde, modo (0 textura, 1 rectángulo SDF), 0].
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct UiQuad {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub color: [f32; 4],
    pub border: [f32; 4],
    pub params: [f32; 4],
}

/// Contenido de la capa de interfaz de un fotograma (datos prestados; la construye el crate `ui`).
#[derive(Clone, Copy)]
pub struct UiLayer<'a> {
    /// Píxeles RGBA8 (sRGB) del atlas, `atlas_size.0 * atlas_size.1 * 4` bytes.
    pub atlas: &'a [u8],
    pub atlas_size: (u32, u32),
    /// Sube cada vez que cambia el contenido del atlas.
    pub revision: u64,
    pub quads: &'a [UiQuad],
}

struct AtlasGpu {
    tex: wgpu::Texture,
    bind: wgpu::BindGroup,
    size: (u32, u32),
    revision: u64,
}

/// Recursos de GPU de la pasada de interfaz.
pub struct UiGpu {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    screen: wgpu::Buffer,
    sampler: wgpu::Sampler,
    atlas: RefCell<Option<AtlasGpu>>,
}

impl UiGpu {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("ui"), source: wgpu::ShaderSource::Wgsl(include_str!("ui.wgsl").into()) });
        let screen = device.create_buffer(&wgpu::BufferDescriptor { label: Some("ui pantalla"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let vis = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: vis, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ui"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<UiQuad>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &attrs }],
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
        Self { pipeline, bgl, screen, sampler, atlas: RefCell::new(None) }
    }

    fn sync_atlas(&self, device: &wgpu::Device, queue: &wgpu::Queue, layer: &UiLayer) {
        let (w, h) = layer.atlas_size;
        if w == 0 || h == 0 || layer.atlas.len() < (w * h * 4) as usize {
            return;
        }
        let mut slot = self.atlas.borrow_mut();
        let rebuild = slot.as_ref().map_or(true, |a| a.size != (w, h));
        if rebuild {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ui atlas"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = tex.create_view(&Default::default());
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.screen.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            });
            *slot = Some(AtlasGpu { tex, bind, size: (w, h), revision: u64::MAX });
        }
        let a = slot.as_mut().unwrap();
        if a.revision != layer.revision {
            queue.write_texture(
                a.tex.as_image_copy(),
                &layer.atlas[..(w * h * 4) as usize],
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            a.revision = layer.revision;
        }
    }

    /// Codifica la pasada sobre `target` (carga lo existente). No hace nada sin cuadrados.
    pub fn encode(&self, device: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, layer: &UiLayer, size: (u32, u32)) {
        if layer.quads.is_empty() {
            return;
        }
        self.sync_atlas(device, queue, layer);
        let slot = self.atlas.borrow();
        let Some(a) = slot.as_ref() else { return };
        queue.write_buffer(&self.screen, 0, bytemuck::bytes_of(&[size.0 as f32, size.1 as f32, 0.0f32, 0.0]));
        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("ui cuadrados"), contents: bytemuck::cast_slice(layer.quads), usage: wgpu::BufferUsages::VERTEX });
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ui"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &a.bind, &[]);
        pass.set_vertex_buffer(0, vb.slice(..));
        pass.draw(0..4, 0..layer.quads.len() as u32);
    }
}
