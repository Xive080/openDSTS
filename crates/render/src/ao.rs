//! SSAO a media resolución: pasada de oclusión + desenfoque con respeto a bordes. Se activa con el bit 1 de `Post::quality`.
//! La profundidad es la MSAA de la pasada principal (muestra 0). Resultado `R8Unorm` a media resolución que la composición
//! multiplica sobre la escena HDR.

use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

pub const AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg8Unorm;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct AU {
    inv_vp: [[f32; 4]; 4],
    eye: [f32; 4],
    p: [f32; 4],
    size: [f32; 4],
    vp: [[f32; 4]; 4],
    sun: [f32; 4],
}

pub(crate) struct AoPipes {
    bgl: wgpu::BindGroupLayout,
    ao: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
}

impl AoPipes {
    pub(crate) fn new(d: &wgpu::Device) -> Self {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("ao"), source: wgpu::ShaderSource::Wgsl(include_str!("ao.wgsl").into()) });
        let f = wgpu::ShaderStages::FRAGMENT;
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ao"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: f, ty: crate::uniform_ty(), count: None },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: f,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: true },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: f,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
            ],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let mk = |entry: &str| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(entry), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: AO_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        AoPipes { ao: mk("fs_ao"), blur: mk("fs_blur"), bgl }
    }

    /// Codifica las dos pasadas y devuelve la vista del AO desenfocado (media resolución).
    pub(crate) fn encode(&self, d: &wgpu::Device, enc: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView, dummy: &wgpu::TextureView, vp: Mat4, eye: Vec3, fov_y: f32, (w, h): (u32, u32), strength: f32, gtao: bool, to_sun: Vec3, contact: bool) -> wgpu::Texture {
        let (hw, hh) = ((w / 2).max(1), (h / 2).max(1));
        let mk_tex = || {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some("ao"),
                size: wgpu::Extent3d { width: hw, height: hh, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: AO_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let (raw, blurred) = (mk_tex(), mk_tex());
        let u = AU {
            inv_vp: vp.inverse().to_cols_array_2d(),
            eye: [eye.x, eye.y, eye.z, 0.0],
            p: [0.9, h as f32 * 0.5 / (fov_y * 0.5).tan(), strength, 0.12],
            size: [w as f32, h as f32, gtao as u32 as f32, 0.0],
            vp: vp.to_cols_array_2d(),
            sun: [to_sun.x, to_sun.y, to_sun.z, contact as u32 as f32],
        };
        let ub = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::bytes_of(&u), usage: wgpu::BufferUsages::UNIFORM });
        let bg = |src: &wgpu::TextureView| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: ub.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(depth) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(src) },
                ],
            })
        };
        let pass = |enc: &mut wgpu::CommandEncoder, pipe: &wgpu::RenderPipeline, bg: &wgpu::BindGroup, target: &wgpu::TextureView| {
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ao"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store } })],
                ..Default::default()
            });
            p.set_pipeline(pipe);
            p.set_bind_group(0, bg, &[]);
            p.draw(0..3, 0..1);
        };
        let (rv, bv) = (raw.create_view(&Default::default()), blurred.create_view(&Default::default()));
        pass(enc, &self.ao, &bg(dummy), &rv);
        pass(enc, &self.blur, &bg(&rv), &bv);
        blurred
    }
}
