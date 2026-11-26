//! Las mallas son listas de triángulos como TIRAS con reinicio 0xFFFF (topología de tira, CONFIRMADO visualmente).
//! Renderizador offscreen (wgpu) para modelos .geom de DSTS: texturas BC, skinning por paleta y PNG.
//! Sala limpia; solo lectura de los datos del juego.

pub mod assets;
pub mod dds;
pub mod png;
pub mod proc;
pub mod scene;
pub mod terrain;
pub mod skin;
pub mod vertex;

use geom::{Geom, Material, SLOT_COLOR};
use glam::{Mat4, Vec3};
use std::collections::HashMap;
use vertex::Vertex;
use wgpu::util::DeviceExt;

pub use assets::{Assets, DEFAULT_GAMEDATA};
pub use skin::Mat3x4;

const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const MSAA: u32 = 4;
/// Máximo de matrices por paleta en el shader (256 x 3 filas vec4).
pub const MAX_PALETTE: usize = 256;

/// Modo de mezcla de un material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blend {
    Opaque,
    Alpha,
    Additive,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    viewproj: [[f32; 4]; 4],
    light_dir: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    eye: [f32; 4],
    /// rgb de la niebla.
    fog: [f32; 4],
    /// x: inicio, y: fin de la niebla (distancia a la cámara).
    fogp: [f32; 4],
}

/// Entorno de una escena: cielo, luz direccional, hemisferio y niebla.
#[derive(Debug, Clone, Copy)]
pub struct Env {
    pub clear: [f32; 3],
    /// Dirección HACIA la luz (no hace falta normalizar) e intensidad en `w`.
    pub light_dir: [f32; 4],
    pub sky: [f32; 3],
    pub ground: [f32; 3],
    pub fog_color: [f32; 3],
    pub fog_start: f32,
    pub fog_end: f32,
}

impl Default for Env {
    fn default() -> Self {
        Env { clear: [0.07, 0.08, 0.10], light_dir: [0.4, 0.8, 0.5, 0.75], sky: [0.70, 0.74, 0.82], ground: [0.30, 0.27, 0.25], fog_color: [0.0; 3], fog_start: 1e9, fog_end: 2e9 }
    }
}

/// Una instancia de un modelo en la escena: transformación de modelo a mundo.
pub struct Instance<'a> {
    pub model: &'a Model,
    /// `None`: usa las paletas propias del modelo (animación por huesos).
    pub xf: Option<Mat4>,
}

/// Material de una malla procedural: hasta tres texturas de color (la 2ª y 3ª solo en modo terreno).
#[derive(Debug, Clone)]
pub struct ProcMaterial {
    pub textures: [Option<String>; 3],
    pub color: [f32; 4],
    pub blend: Blend,
    /// Modo terreno: los `weights` del vértice son (tierra, arena, brillo, roca por pendiente) y mezclan las texturas.
    pub terrain: bool,
}

impl Default for ProcMaterial {
    fn default() -> Self {
        ProcMaterial { textures: [None, None, None], color: [1.0; 4], blend: Blend::Opaque, terrain: false }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MaterialU {
    color: [f32; 4],
    params: [f32; 4],
}

/// Cámara orbital.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub near: f32,
    pub far: f32,
    pub fov_y: f32,
}

impl Camera {
    /// Encuadra el AABB `[min,max]` desde (yaw, pitch) en radianes; yaw 0 mira desde +Z hacia -Z.
    pub fn frame(min: Vec3, max: Vec3, yaw: f32, pitch: f32) -> Self {
        let c = (min + max) * 0.5;
        let r = ((max - min).length() * 0.5).max(1e-3);
        let fov_y = 40f32.to_radians();
        let dist = r / (fov_y * 0.5).sin() * 1.02;
        let dir = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
        Camera { eye: c + dir * dist, target: c, near: (dist - r * 1.5).max(dist * 0.01), far: dist + r * 2.0, fov_y }
    }
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        Mat4::perspective_rh(self.fov_y, aspect, self.near, self.far) * Mat4::look_at_rh(self.eye, self.target, Vec3::Y)
    }
}

/// Una malla subida a la GPU con su material y su paleta.
pub struct DrawMesh {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    icount: u32,
    mat_bg: wgpu::BindGroup,
    pal_buf: wgpu::Buffer,
    pal_bg: wgpu::BindGroup,
    pub blend: Blend,
    /// Posiciones de reposo en CPU (para calcular el AABB posado).
    pub vertices: Vec<Vertex>,
    pub skinned: bool,
    /// Paleta de la malla (índices de junta).
    pub palette: Vec<u32>,
}

pub struct Model {
    pub draws: Vec<DrawMesh>,
    pub textures_ok: usize,
    pub textures_missing: Vec<String>,
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipelines: [wgpu::RenderPipeline; 3],
    globals_bgl: wgpu::BindGroupLayout,
    mat_bgl: wgpu::BindGroupLayout,
    pal_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: wgpu::TextureView,
    cache: HashMap<String, Option<wgpu::TextureView>>,
    pub adapter_name: String,
    /// Dibujar las mallas de contorno (materiales `MTR_line*`, casco invertido). Sin culling de caras
    /// frontales se tapan el modelo, así que por defecto se omiten.
    pub outlines: bool,
    /// Omitir mallas cuyo material no tiene textura de color (cajas blancas auxiliares de los props).
    pub skip_untextured: bool,
}

fn bgl_entry(binding: u32, vis: wgpu::ShaderStages, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: vis, ty, count: None }
}
fn tex_ty() -> wgpu::BindingType {
    wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }
}
fn uniform_ty() -> wgpu::BindingType {
    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }
}

impl Renderer {
    /// Crea el dispositivo (Vulkan, con TEXTURE_COMPRESSION_BC) y los pipelines.
    pub fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::VULKAN, ..Default::default() });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .ok_or("sin adaptador Vulkan")?;
        let adapter_name = adapter.get_info().name;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("render"),
                required_features: wgpu::Features::TEXTURE_COMPRESSION_BC,
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::default(),
            },
            None,
        ))
        .map_err(|e| format!("request_device: {e}"))?;

        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let globals_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[bgl_entry(0, vf, uniform_ty())] });
        let mat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                bgl_entry(0, vf, uniform_ty()),
                bgl_entry(1, wgpu::ShaderStages::FRAGMENT, tex_ty()),
                bgl_entry(2, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                bgl_entry(3, wgpu::ShaderStages::FRAGMENT, tex_ty()),
                bgl_entry(4, wgpu::ShaderStages::FRAGMENT, tex_ty()),
            ],
        });
        let pal_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[bgl_entry(0, wgpu::ShaderStages::VERTEX, uniform_ty())] });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&globals_bgl, &mat_bgl, &pal_bgl], push_constant_ranges: &[] });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("shader"), source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()) });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Uint8x4, 4 => Float32x4];
        let mk = |blend: Option<wgpu::BlendState>, depth_write: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: wgpu::PrimitiveState { cull_mode: None, topology: wgpu::PrimitiveTopology::TriangleStrip, strip_index_format: Some(wgpu::IndexFormat::Uint16), ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: depth_write,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: MSAA, ..Default::default() },
                multiview: None,
                cache: None,
            })
        };
        let add = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::OVER,
        };
        let pipelines = [mk(None, true), mk(Some(wgpu::BlendState::ALPHA_BLENDING), false), mk(Some(add), false)];
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let wt = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("blanca"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &[255, 255, 255, 255],
        );
        let white = wt.create_view(&Default::default());
        Ok(Self { device, queue, pipelines, globals_bgl, mat_bgl, pal_bgl, sampler, white, cache: HashMap::new(), adapter_name, outlines: false, skip_untextured: false })
    }

    /// Sube una textura DDS (con los mips completos de tamaño >= 4). `None` si el formato no está soportado.
    fn upload_dds(&self, bytes: &[u8], name: &str) -> Option<wgpu::TextureView> {
        let lower = name.to_lowercase();
        let srgb = lower.ends_with("_c") || lower.ends_with("_ca") || lower.ends_with("_em") || lower.ends_with("_e");
        let dds = dds::parse_dds(bytes, srgb)?;
        let mips: Vec<_> = dds.mips.iter().filter(|m| m.0 >= 4 && m.1 >= 4).collect();
        if mips.is_empty() || dds.width > self.device.limits().max_texture_dimension_2d {
            return None;
        }
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(name),
            size: wgpu::Extent3d { width: dds.width, height: dds.height, depth_or_array_layers: 1 },
            mip_level_count: mips.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: dds.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let (bw, bh) = dds.format.block_dimensions();
        for (level, &&(w, h, data)) in mips.iter().enumerate() {
            let bytes_per_block = data.len() as u32 / (w.div_ceil(bw) * h.div_ceil(bh));
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w.div_ceil(bw) * bytes_per_block), rows_per_image: Some(h.div_ceil(bh)) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        }
        Some(tex.create_view(&Default::default()))
    }


    /// Crea la `DrawMesh` (buffers + bind groups) de una malla ya decodificada.
    #[allow(clippy::too_many_arguments)]
    fn make_draw(&self, verts: Vec<Vertex>, idx: &[u16], color: [f32; 4], params: [f32; 4], blend: Blend, tex: &[wgpu::TextureView; 3], skinned: bool, palette: Vec<u32>) -> DrawMesh {
        let mu = MaterialU { color, params };
        let mat_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::bytes_of(&mu), usage: wgpu::BufferUsages::UNIFORM });
        let mat_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.mat_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: mat_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&tex[0]) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&tex[1]) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&tex[2]) },
            ],
        });
        let ident: Vec<f32> = (0..MAX_PALETTE).flat_map(|_| skin::IDENTITY_3X4).collect();
        let pal_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&ident), usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST });
        let pal_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.pal_bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: pal_buf.as_entire_binding() }] });
        let vb = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&verts), usage: wgpu::BufferUsages::VERTEX });
        let ib = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(idx), usage: wgpu::BufferUsages::INDEX });
        DrawMesh { vb, ib, icount: idx.len() as u32, mat_bg, pal_buf, pal_bg, blend, skinned, palette, vertices: verts }
    }

    /// Sube una malla procedural (tira con reinicio 0xFFFF) como un `Model` de una sola malla.
    pub fn upload_mesh(&mut self, assets: &mut Assets, verts: Vec<Vertex>, strip: &[u16], mat: &ProcMaterial) -> Model {
        let mut tex = [self.white.clone(), self.white.clone(), self.white.clone()];
        let (mut ok, mut missing) = (0, Vec::new());
        for (i, n) in mat.textures.iter().enumerate() {
            if let Some(n) = n {
                match self.color_texture(assets, n) {
                    Some(t) => {
                        tex[i] = t;
                        ok += 1;
                    }
                    None => missing.push(n.clone()),
                }
            }
        }
        let params = [0.0, if mat.terrain { 1.0 } else { 0.0 }, 0.0, 0.0];
        let d = self.make_draw(verts, strip, mat.color, params, mat.blend, &tex, false, Vec::new());
        Model { draws: vec![d], textures_ok: ok, textures_missing: missing }
    }

    fn color_texture(&mut self, assets: &mut Assets, name: &str) -> Option<wgpu::TextureView> {
        if !self.cache.contains_key(name) {
            let v = assets.read_texture(name).and_then(|b| self.upload_dds(&b, name));
            self.cache.insert(name.to_string(), v);
        }
        self.cache[name].clone()
    }

    /// Sube todas las mallas del .geom con sus texturas de color.
    pub fn load_model(&mut self, g: &Geom, assets: &mut Assets) -> Model {
        let mut draws = Vec::new();
        let (mut ok, mut missing) = (0, Vec::new());
        for m in &g.meshes {
            let verts = vertex::decode_vertices(g, m);
            let idx = g.indices(m);
            
            if verts.is_empty() || idx.is_empty() {
                continue;
            }
            let mat = g.materials.get(m.material as usize);
            // Mallas auxiliares sin textura (`hide_*`, volúmenes de colisión): fuera si `skip_untextured`.
            if self.skip_untextured && g.texture(m.material, SLOT_COLOR).is_none() {
                continue;
            }
            if !self.outlines && mat.is_some_and(|x| x.name.starts_with("MTR_line")) {
                continue;
            }
            let (color, params, blend) = material_params(mat);
            let tex = match g.texture(m.material, SLOT_COLOR) {
                Some(n) => match self.color_texture(assets, n) {
                    Some(t) => {
                        ok += 1;
                        t
                    }
                    None => {
                        missing.push(n.to_string());
                        self.white.clone()
                    }
                },
                None => self.white.clone(),
            };
            let t = [tex.clone(), self.white.clone(), self.white.clone()];
            draws.push(self.make_draw(verts, &idx, color, params, blend, &t, vertex::is_skinned(m), m.palette.clone()));
        }
        Model { draws, textures_ok: ok, textures_missing: missing }
    }

    /// Escribe la paleta (hasta `MAX_PALETTE` matrices 3x4) de la malla `i`.
    pub fn set_palette(&self, model: &Model, i: usize, mats: &[Mat3x4]) {
        let n = mats.len().min(MAX_PALETTE);
        self.queue.write_buffer(&model.draws[i].pal_buf, 0, bytemuck::cast_slice(&mats[..n]));
    }

    /// Dibuja el modelo a `w`x`h` y devuelve RGBA8 (sRGB) de la imagen final.
    pub fn render(&self, model: &Model, cam: &Camera, w: u32, h: u32) -> Vec<u8> {
        self.render_scene(&[Instance { model, xf: None }], &Env::default(), cam, w, h)
    }

    /// Dibuja varias instancias (cada una con su matriz de modelo) con el entorno `env`.
    /// Opacas primero, luego mezcla alfa de atrás adelante y aditivas.
    pub fn render_scene(&self, insts: &[Instance], env: &Env, cam: &Camera, w: u32, h: u32) -> Vec<u8> {
        let d = &self.device;
        let globals = Globals {
            viewproj: cam.view_proj(w as f32 / h as f32).to_cols_array_2d(),
            light_dir: env.light_dir,
            sky: [env.sky[0], env.sky[1], env.sky[2], 0.0],
            ground: [env.ground[0], env.ground[1], env.ground[2], 0.0],
            eye: [cam.eye.x, cam.eye.y, cam.eye.z, 0.0],
            fog: [env.fog_color[0], env.fog_color[1], env.fog_color[2], 0.0],
            fogp: [env.fog_start, env.fog_end, 0.0, 0.0],
        };
        // Una paleta por instancia: todas las entradas = matriz de modelo (3x4 fila-mayor).
        let pals: Vec<Option<(wgpu::Buffer, wgpu::BindGroup)>> = insts
            .iter()
            .map(|i| {
                let c = i.xf?.to_cols_array_2d();
                let m: Mat3x4 = std::array::from_fn(|k| c[k % 4][k / 4]);
                let data: Vec<f32> = (0..MAX_PALETTE).flat_map(|_| m).collect();
                let buf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&data), usage: wgpu::BufferUsages::UNIFORM });
                let bg = d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.pal_bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() }] });
                Some((buf, bg))
            })
            .collect();
        let mut order: Vec<usize> = (0..insts.len()).collect();
        let dist = |i: usize| insts[i].xf.map_or(0.0, |x| x.w_axis.truncate().distance(cam.eye));
        order.sort_by(|&a, &b| dist(b).total_cmp(&dist(a)));
        let gbuf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::bytes_of(&globals), usage: wgpu::BufferUsages::UNIFORM });
        let gbg = d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.globals_bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: gbuf.as_entire_binding() }] });
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let tdesc = |format, sc, usage| wgpu::TextureDescriptor { label: None, size, mip_level_count: 1, sample_count: sc, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] };
        let msaa = d.create_texture(&tdesc(COLOR_FORMAT, MSAA, wgpu::TextureUsages::RENDER_ATTACHMENT)).create_view(&Default::default());
        let depth = d.create_texture(&tdesc(DEPTH_FORMAT, MSAA, wgpu::TextureUsages::RENDER_ATTACHMENT)).create_view(&Default::default());
        let resolve = d.create_texture(&tdesc(COLOR_FORMAT, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC));
        let rview = resolve.create_view(&Default::default());
        let row = w * 4; // 1280*4 ya es múltiplo de 256; en general se rellena
        let padded = row.div_ceil(256) * 256;
        let out = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: (padded * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &msaa,
                    resolve_target: Some(&rview),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: env.clear[0] as f64, g: env.clear[1] as f64, b: env.clear[2] as f64, a: 1.0 }), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &gbg, &[]);
            for mode in [Blend::Opaque, Blend::Alpha, Blend::Additive] {
                pass.set_pipeline(&self.pipelines[mode as usize]);
                for &ii in &order {
                    for dm in insts[ii].model.draws.iter().filter(|x| x.blend == mode) {
                        pass.set_bind_group(1, &dm.mat_bg, &[]);
                        pass.set_bind_group(2, pals[ii].as_ref().map_or(&dm.pal_bg, |p| &p.1), &[]);
                        pass.set_vertex_buffer(0, dm.vb.slice(..));
                        pass.set_index_buffer(dm.ib.slice(..), wgpu::IndexFormat::Uint16);
                        pass.draw_indexed(0..dm.icount, 0, 0..1);
                    }
                }
            }
        }
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &resolve, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &out, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) } },
            size,
        );
        self.queue.submit([enc.finish()]);
        let slice = out.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map_async"));
        d.poll(wgpu::Maintain::Wait);
        let data = slice.get_mapped_range();
        let mut img = Vec::with_capacity((row * h) as usize);
        for r in 0..h as usize {
            img.extend_from_slice(&data[r * padded as usize..r * padded as usize + row as usize]);
        }
        img
    }
}

/// Color difuso (param 0x19), umbral de alpha-test (0x7c) y mezcla (0x7d) del material.
fn material_params(m: Option<&Material>) -> ([f32; 4], [f32; 4], Blend) {
    let mut color = [1.0; 4];
    let mut alpha_test = 0.0;
    let mut blend = Blend::Opaque;
    if let Some(m) = m {
        for p in &m.params {
            match (p.id, p.kind) {
                (0x19, _) if p.values.iter().all(|x| x.is_finite()) => color = p.values,
                (0x7c, 100) if p.raw[0] == 1 => alpha_test = 0.5,
                (0x7d, 100) if p.raw[0] == 0x302 && p.raw[1] == 0x303 => blend = Blend::Alpha,
                (0x7d, 100) if p.raw[0] == 0x302 && p.raw[1] == 1 => blend = Blend::Additive,
                _ => {}
            }
        }
    }
    (color, [alpha_test, 0.0, 0.0, 0.0], blend)
}

/// AABB de las posiciones transformadas con `f(malla, posición)`.
pub fn bounds(model: &Model, mut f: impl FnMut(usize, &Vertex) -> [f32; 3]) -> (Vec3, Vec3) {
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for (i, d) in model.draws.iter().enumerate() {
        for v in &d.vertices {
            let p = Vec3::from(f(i, v));
            if p.is_finite() {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
    }
    (lo, hi)
}

/// Como `bounds` pero recortando el `pct`% extremo de cada eje (ignora cielos/geometría lejana en escenarios).
pub fn robust_bounds(model: &Model, mut f: impl FnMut(usize, &Vertex) -> [f32; 3], pct: f32) -> (Vec3, Vec3) {
    let mut axes: [Vec<f32>; 3] = Default::default();
    for (i, d) in model.draws.iter().enumerate() {
        for v in &d.vertices {
            let p = f(i, v);
            if p.iter().all(|x| x.is_finite()) {
                for k in 0..3 {
                    axes[k].push(p[k]);
                }
            }
        }
    }
    let (mut lo, mut hi) = (Vec3::ZERO, Vec3::ZERO);
    for k in 0..3 {
        axes[k].sort_by(|a, b| a.total_cmp(b));
        let n = axes[k].len();
        if n == 0 {
            continue;
        }
        let cut = ((n as f32 * pct / 100.0) as usize).min((n - 1) / 2);
        lo[k] = axes[k][cut];
        hi[k] = axes[k][n - 1 - cut];
    }
    (lo, hi)
}
