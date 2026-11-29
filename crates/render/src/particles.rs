//! Dibujo de partículas como billboards dentro de la pasada principal de la escena (mismo MSAA y buffer de profundidad):
//! prueba de profundidad sin escritura, mezcla alfa o aditiva, cámara perspectiva u ortográfica, atlas de textura opcional
//! y, sin textura, un disco suave. Los sprites alfa se ordenan de atrás adelante con desempate por índice (estable, sin
//! depender de punteros ni de la implementación del ordenamiento). Las partículas no reciben luz pero sí niebla (misma fórmula que el shader principal, incluida la corrección ortográfica; en aditivo la niebla las atenúa hacia 0).
//!
//! Uso: `Renderer::set_particles(lotes)` antes de dibujar; persiste hasta `clear_particles()`.
use crate::{Camera, DEPTH_FORMAT, MSAA};
use glam::{Mat4, Vec3};
use std::cell::RefCell;
use std::rc::Rc;
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleBlend {
    Alpha,
    Additive,
}

/// Un billboard. Mismos campos que `particles::Sprite`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleSprite {
    pub pos: [f32; 3],
    pub size: f32,
    /// Radianes alrededor del eje de mirada.
    pub rot: f32,
    /// Lineal, alfa recta (en aditivo el alfa escala la contribución).
    pub color: [f32; 4],
    /// `[u0, v0, u1, v1]` del atlas.
    pub uv: [f32; 4],
    pub vel: [f32; 3],
    /// > 0: alarga el sprite a lo largo de su velocidad en pantalla (`1 + stretch * |vel|` veces el tamaño).
    pub stretch: f32,
}

/// Textura de partículas ya subida (RGBA8 sRGB). Clonar es barato.
#[derive(Clone)]
pub struct ParticleTexture {
    bind: Rc<wgpu::BindGroup>,
}

/// Sprites con la misma mezcla y textura (`None` = disco suave). Los lotes se dibujan en el orden dado.
#[derive(Clone)]
pub struct ParticleBatch {
    pub blend: ParticleBlend,
    pub texture: Option<ParticleTexture>,
    pub sprites: Vec<ParticleSprite>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Inst {
    pos_size: [f32; 4],
    color: [f32; 4],
    uv: [f32; 4],
    vel_rot: [f32; 4],
    extra: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct U {
    vp: [[f32; 4]; 4],
    right: [f32; 4],
    up: [f32; 4],
    eye: [f32; 4],
    /// rgb del color de niebla, w densidad de altura (ya corregida por `ortho_d`).
    fog: [f32; 4],
    /// inicio, fin (ya con `ortho_d`), caida de altura, base de altura.
    fogp: [f32; 4],
    /// x = niebla exponencial (etapa fog), y = HDR, z = tonemap, w = niebla activa.
    flags: [u32; 4],
}

/// Niebla de `Env` tal como la ve el shader principal.
#[derive(Clone, Copy)]
pub(crate) struct FogU {
    pub eye: [f32; 3],
    pub fog: [f32; 4],
    pub fogp: [f32; 4],
    pub exp_stage: bool,
    pub hdr: bool,
    pub tonemap: bool,
    pub on: bool,
}

/// Recursos de GPU de la pasada.
pub struct ParticleGpu {
    /// `[hdr][blend]`.
    pipes: [[wgpu::RenderPipeline; 2]; 2],
    ubgl: wgpu::BindGroupLayout,
    tbgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: Rc<wgpu::BindGroup>,
    frame: RefCell<Vec<ParticleBatch>>,
}

/// Buffers y grupos de un fotograma, vivos hasta que acabe la pasada.
pub(crate) struct Prepared {
    ubo: Option<wgpu::BindGroup>,
    vb: Option<wgpu::Buffer>,
    /// `(hdr-independiente: blend, textura, rango de instancias)`.
    runs: Vec<(usize, Rc<wgpu::BindGroup>, std::ops::Range<u32>)>,
    hdr: usize,
}

impl ParticleGpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, color_format: wgpu::TextureFormat, hdr_format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("particulas"), source: wgpu::ShaderSource::Wgsl(include_str!("particles.wgsl").into()) });
        let ubgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None }],
        });
        let tbgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&ubgl, &tbgl], push_constant_ranges: &[] });
        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4];
        let mk = |format: wgpu::TextureFormat, blend: ParticleBlend| {
            let dst = match blend {
                ParticleBlend::Alpha => wgpu::BlendFactor::OneMinusSrcAlpha,
                ParticleBlend::Additive => wgpu::BlendFactor::One,
            };
            let comp = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: dst, operation: wgpu::BlendOperation::Add };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("particulas"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Inst>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &attrs }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState { color: comp, alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add } }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: false, depth_compare: wgpu::CompareFunction::LessEqual, stencil: Default::default(), bias: Default::default() }),
                multisample: wgpu::MultisampleState { count: MSAA, ..Default::default() },
                multiview: None,
                cache: None,
            })
        };
        let pipes = [[mk(color_format, ParticleBlend::Alpha), mk(color_format, ParticleBlend::Additive)], [mk(hdr_format, ParticleBlend::Alpha), mk(hdr_format, ParticleBlend::Additive)]];
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, address_mode_u: wgpu::AddressMode::ClampToEdge, address_mode_v: wgpu::AddressMode::ClampToEdge, ..Default::default() });
        let white = Rc::new(make_texture(device, queue, &tbgl, &sampler, &[255; 4], 1, 1));
        ParticleGpu { pipes, ubgl, tbgl, sampler, white, frame: RefCell::new(vec![]) }
    }

    pub fn upload_texture(&self, device: &wgpu::Device, queue: &wgpu::Queue, rgba: &[u8], w: u32, h: u32) -> Result<ParticleTexture, String> {
        if w == 0 || h == 0 || w > 8192 || h > 8192 {
            return Err(format!("textura de partículas con tamaño inválido {w}x{h}"));
        }
        if rgba.len() as u64 != w as u64 * h as u64 * 4 {
            return Err(format!("textura de partículas: se esperaban {} bytes y hay {}", w as u64 * h as u64 * 4, rgba.len()));
        }
        Ok(ParticleTexture { bind: Rc::new(make_texture(device, queue, &self.tbgl, &self.sampler, rgba, w, h)) })
    }

    pub fn set(&self, batches: Vec<ParticleBatch>) {
        *self.frame.borrow_mut() = batches;
    }
    pub fn clear(&self) {
        self.frame.borrow_mut().clear();
    }
    pub fn is_empty(&self) -> bool {
        self.frame.borrow().iter().all(|b| b.sprites.is_empty())
    }

    /// Prepara los buffers del fotograma: instancias (alfa ordenado) y uniforme de cámara.
    pub(crate) fn prepare(&self, device: &wgpu::Device, vp: &Mat4, cam: &Camera, aspect: f32, hdr: bool, fog: &FogU) -> Prepared {
        let frame = self.frame.borrow();
        let mut prep = Prepared { ubo: None, vb: None, runs: vec![], hdr: hdr as usize };
        if frame.iter().all(|b| b.sprites.is_empty()) {
            return prep;
        }
        let view = cam.view();
        let right = Vec3::new(view.x_axis.x, view.y_axis.x, view.z_axis.x);
        let up = Vec3::new(view.x_axis.y, view.y_axis.y, view.z_axis.y);
        let fwd = -Vec3::new(view.x_axis.z, view.y_axis.z, view.z_axis.z);
        let mut insts: Vec<Inst> = Vec::new();
        for b in frame.iter().filter(|b| !b.sprites.is_empty()) {
            let start = insts.len() as u32;
            let order = draw_order(&b.sprites, b.blend, cam.eye, fwd);
            let disc = b.texture.is_none() as u32 as f32;
            for &i in &order {
                let s = &b.sprites[i];
                if !s.pos.iter().chain(s.vel.iter()).chain(s.color.iter()).chain(s.uv.iter()).all(|v| v.is_finite()) || !s.size.is_finite() || !s.rot.is_finite() {
                    continue;
                }
                insts.push(Inst {
                    pos_size: [s.pos[0], s.pos[1], s.pos[2], s.size.max(0.0)],
                    color: s.color,
                    uv: s.uv,
                    vel_rot: [s.vel[0], s.vel[1], s.vel[2], s.rot],
                    extra: [s.stretch.max(0.0), disc, (b.blend == ParticleBlend::Additive) as u32 as f32, 0.0],
                });
            }
            let end = insts.len() as u32;
            if end > start {
                let bind = b.texture.as_ref().map_or_else(|| self.white.clone(), |t| t.bind.clone());
                prep.runs.push((b.blend as usize, bind, start..end));
            }
        }
        if insts.is_empty() {
            return prep;
        }
        let u = U { vp: vp.to_cols_array_2d(), right: [right.x, right.y, right.z, aspect], up: [up.x, up.y, up.z, 0.0], eye: [fog.eye[0], fog.eye[1], fog.eye[2], 0.0], fog: fog.fog, fogp: fog.fogp, flags: [fog.exp_stage as u32, fog.hdr as u32, fog.tonemap as u32, fog.on as u32] };
        let ub = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("particulas u"), contents: bytemuck::bytes_of(&u), usage: wgpu::BufferUsages::UNIFORM });
        prep.ubo = Some(device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.ubgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: ub.as_entire_binding() }] }));
        prep.vb = Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("particulas"), contents: bytemuck::cast_slice(&insts), usage: wgpu::BufferUsages::VERTEX }));
        prep
    }

    pub(crate) fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, prep: &'a Prepared) {
        let (Some(ubo), Some(vb)) = (&prep.ubo, &prep.vb) else { return };
        pass.set_bind_group(0, ubo, &[]);
        pass.set_vertex_buffer(0, vb.slice(..));
        for (blend, bind, range) in &prep.runs {
            pass.set_pipeline(&self.pipes[prep.hdr][*blend]);
            pass.set_bind_group(1, &**bind, &[]);
            pass.draw(0..4, range.clone());
        }
    }
}

fn make_texture(device: &wgpu::Device, queue: &wgpu::Queue, tbgl: &wgpu::BindGroupLayout, sampler: &wgpu::Sampler, rgba: &[u8], w: u32, h: u32) -> wgpu::BindGroup {
    let tex = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor { label: Some("particulas"), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8UnormSrgb, usage: wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] },
        wgpu::util::TextureDataOrder::LayerMajor,
        rgba,
    );
    let view = tex.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: tbgl,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) }],
    })
}


/// Orden de dibujo de los sprites de un lote: aditivo = el dado (la suma conmuta); alfa = de atrás adelante por profundidad
/// de vista, empatando por índice. Siempre determinista.
pub fn draw_order(sprites: &[ParticleSprite], blend: ParticleBlend, eye: Vec3, fwd: Vec3) -> Vec<usize> {
    let mut order: Vec<usize> = (0..sprites.len()).collect();
    if blend == ParticleBlend::Alpha {
        let depth = |i: usize| (Vec3::from(sprites[i].pos) - eye).dot(fwd);
        order.sort_by(|&a, &b| depth(b).total_cmp(&depth(a)).then(a.cmp(&b)));
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sp(z: f32) -> ParticleSprite {
        ParticleSprite { pos: [0.0, 0.0, z], size: 1.0, rot: 0.0, color: [1.0; 4], uv: [0.0, 0.0, 1.0, 1.0], vel: [0.0; 3], stretch: 0.0 }
    }
    #[test]
    fn alfa_de_atras_adelante() {
        let s = [sp(-1.0), sp(-5.0), sp(-3.0)];
        let o = draw_order(&s, ParticleBlend::Alpha, Vec3::ZERO, -Vec3::Z);
        assert_eq!(o, vec![1, 2, 0]);
    }
    #[test]
    fn empates_por_indice_y_aditivo_intacto() {
        let s = [sp(-2.0), sp(-2.0), sp(-2.0), sp(-1.0)];
        assert_eq!(draw_order(&s, ParticleBlend::Alpha, Vec3::ZERO, -Vec3::Z), vec![0, 1, 2, 3]);
        let s = [sp(-1.0), sp(-9.0)];
        assert_eq!(draw_order(&s, ParticleBlend::Additive, Vec3::ZERO, -Vec3::Z), vec![0, 1]);
    }
    #[test]
    fn nan_no_rompe_el_orden() {
        let mut s = [sp(-1.0), sp(-2.0), sp(-3.0)];
        s[1].pos[2] = f32::NAN;
        let o = draw_order(&s, ParticleBlend::Alpha, Vec3::ZERO, -Vec3::Z);
        assert_eq!(o.len(), 3);
        assert_eq!(o, draw_order(&s, ParticleBlend::Alpha, Vec3::ZERO, -Vec3::Z));
    }
    #[test]
    fn ortografica_usa_profundidad_de_vista() {
        // con ojo lejos, el orden depende solo de la distancia a lo largo del eje de mirada
        let s = [sp(10.0), sp(20.0)];
        let o = draw_order(&s, ParticleBlend::Alpha, Vec3::new(0.0, 0.0, 100.0), -Vec3::Z);
        assert_eq!(o, vec![0, 1]);
    }
}
