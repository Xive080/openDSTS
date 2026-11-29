//! Las mallas son listas de triángulos como TIRAS con reinicio 0xFFFF (topología de tira, CONFIRMADO visualmente).
//! Renderizador offscreen (wgpu) para modelos .geom: texturas BC, skinning por paleta y PNG.
//! Sala limpia; solo lectura de los datos del juego.

pub mod assets;
pub mod cubemap;
pub mod dds;
pub mod bloom;
mod ao;
mod fx;
pub mod gltf_scene;
pub mod inspector;
pub mod lights;
pub mod map;
pub mod overlay;
pub mod particles;
pub mod ui;
pub mod lighting;
pub mod png;
pub mod present;
pub mod proc;
pub mod debug_draw;
pub mod scene;
pub mod terrain;
pub mod skin;
pub mod vertex;

use geom::{Geom, Material, SLOT_COLOR, SLOT_EMISSIVE, SLOT_NORMAL, SLOT_PBR_MASK};
use glam::{Mat4, Vec3};
use std::collections::HashMap;
use vertex::Vertex;
use wgpu::util::DeviceExt;

pub use assets::{gamedata_dir, require_gamedata, Assets, GAMEDATA_ENV};
pub use wgpu;
pub use bloom::Post;
pub use lighting::{Lighting, Stages};
pub use lights::{FrameOpts, Light, LightType};
pub use overlay::Overlay;
pub use particles::{ParticleBatch, ParticleBlend, ParticleSprite, ParticleTexture};
pub use ui::{UiLayer, UiQuad};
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

/// Uniformes globales (deben coincidir con `Globals` de `shader.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    viewproj: [[f32; 4]; 4],
    inv_viewproj: [[f32; 4]; 4],
    casc_vp: [[[f32; 4]; 4]; lighting::CASCADES],
    /// Límites de las cascadas (xyz, distancia de vista) y bias de profundidad (w).
    casc_split: [f32; 4],
    /// Tamaño de texel en el mundo de cada cascada (xyz).
    casc_texel: [f32; 4],
    light_dir: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    eye: [f32; 4],
    /// rgb de la niebla; w densidad de la niebla de altura.
    fog: [f32; 4],
    /// inicio, fin (distancia a la cámara), caída con la altura, base de la niebla de altura.
    fogp: [f32; 4],
    sun_color: [f32; 4],
    fill_dir: [f32; 4],
    fill_color: [f32; 4],
    amb_sky: [f32; 4],
    amb_ground: [f32; 4],
    sky_h: [f32; 4],
    sky_z: [f32; 4],
    flags: [u32; 4],
    /// Luces: cantidad, tiles en X, lado del tile, 1 = lista por tile.
    light_info: [u32; 4],
    /// Calidad: armónicos esféricos del cielo (L2, radiancia media previa a exposición).
    sh: [[f32; 4]; 9],
    /// x radio de sombra suave (texels), y ganancia del cielo como luz.
    qp: [f32; 4],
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
    /// Etapas de iluminación/materiales y sus parámetros HDR (ver `lighting`).
    pub lighting: Lighting,
}

impl Default for Env {
    fn default() -> Self {
        Env { clear: [0.07, 0.08, 0.10], light_dir: [-0.34063, 0.76604, 0.54511, 1.0], sky: [0.70, 0.74, 0.82], ground: [0.30, 0.27, 0.25], fog_color: [0.0; 3], fog_start: 1e9, fog_end: 2e9, lighting: Lighting::default() }
    }
}

impl Env {
    /// Modo noche: luna azulada baja, ambiente casi negro, cielo y niebla oscuros y exposición algo mayor.
    /// Las luces puntuales/focos pasan a ser la iluminación principal.
    pub fn night(&mut self) {
        let mul = |c: &mut [f32; 3], k: [f32; 3]| (0..3).for_each(|i| c[i] *= k[i]);
        self.clear = [0.015, 0.025, 0.06];
        self.light_dir[3] *= 0.07;
        mul(&mut self.lighting.sun_color, [0.45, 0.62, 1.0]);
        self.lighting.fill_color = [0.05, 0.09, 0.18];
        self.lighting.ambient_sky = [0.006, 0.012, 0.030];
        self.lighting.ambient_ground = [0.004, 0.005, 0.008];
        self.lighting.exposure = (self.lighting.exposure * 1.5).max(0.5);
        self.lighting.ibl_strength *= 0.15;
        self.lighting.sky_horizon = [0.025, 0.04, 0.08];
        self.lighting.sky_zenith = [0.004, 0.008, 0.022];
        if self.fog_start < 1e8 {
            self.fog_color = [0.02, 0.035, 0.07];
        }
        self.sky = [0.02, 0.03, 0.06];
        self.ground = [0.01, 0.012, 0.02];
    }
}

/// Extras de un fotograma: luces dinámicas y postproceso. `Extras::NONE` = camino LDR original.
#[derive(Clone, Copy)]
pub struct Extras<'a> {
    pub lights: &'a [Light],
    pub post: Post,
    /// Repartir las luces por tiles de pantalla (si no, el shader recorre la lista global).
    pub tiles: bool,
    /// Superposición 2D (texto/rectángulos) que se dibuja tras el postproceso; `None` = nada.
    pub overlay: Option<&'a Overlay>,
    /// Capa de interfaz (crate `ui`): se dibuja tras el postproceso y antes del overlay; `None` = nada.
    pub ui: Option<&'a UiLayer<'a>>,
}
impl Extras<'_> {
    pub const NONE: Extras<'static> = Extras { lights: &[], post: Post::OFF, tiles: true, overlay: None, ui: None };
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
    /// x: umbral alpha-test, y: terreno, z: sin iluminación.
    params: [f32; 4],
    /// x: especular, y: reflexión de entorno, z: intensidad emisiva.
    pbr: [f32; 4],
    emissive: [f32; 4],
    /// x: hay normal, y: hay _RM, z: hay entorno, w: hay emisivo.
    has: [f32; 4],
    /// Solo materiales glTF (`params.w` = 1): x rugosidad, y metal (factores), z escala de normal.
    mr: [f32; 4],
}

/// Texturas y parámetros adicionales de un material (etapa PBR); los vacíos usan texturas neutras.
struct Extra {
    /// normal, _RM, emisivo, entorno (cubo).
    tex: [wgpu::TextureView; 4],
    has: [f32; 4],
    pbr: [f32; 4],
    emissive: [f32; 4],
    tangents: Vec<[f32; 4]>,
    unlit: bool,
    casts_shadow: bool,
    /// Material glTF: `_RM` se lee como G = rugosidad, B = metal, con factores `mr`.
    gltf: bool,
    mr: [f32; 4],
}

/// Tipo de proyección de la cámara.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Projection {
    /// Perspectiva con `Camera::fov_y` (comportamiento histórico y valor por defecto).
    #[default]
    Perspective,
    /// Ortográfica: `height` es el alto visible del volumen en metros; el ancho sale del aspecto. `fov_y` se ignora.
    Orthographic { height: f32 },
}

/// Cámara (ojo + objetivo, Y arriba). Con `projection = Perspective` usa `fov_y`; con `Orthographic{height}` lo ignora.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub near: f32,
    pub far: f32,
    pub fov_y: f32,
    pub projection: Projection,
    /// Alabeo (rad) alrededor del eje de mirada; 0 = Y arriba. Positivo gira la imagen en sentido antihorario visto desde la cámara.
    pub roll: f32,
}

impl Camera {
    /// Encuadra el AABB `[min,max]` desde (yaw, pitch) en radianes; yaw 0 mira desde +Z hacia -Z.
    pub fn frame(min: Vec3, max: Vec3, yaw: f32, pitch: f32) -> Self {
        let c = (min + max) * 0.5;
        let r = ((max - min).length() * 0.5).max(1e-3);
        let fov_y = 40f32.to_radians();
        let dist = r / (fov_y * 0.5).sin() * 1.02;
        let dir = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
        Camera { eye: c + dir * dist, target: c, near: (dist - r * 1.5).max(dist * 0.01), far: dist + r * 2.0, fov_y, projection: Projection::Perspective, roll: 0.0 }
    }
    /// Matriz de proyección (columna-mayor, profundidad 0..1) según `projection`.
    pub fn proj(&self, aspect: f32) -> Mat4 {
        match self.projection {
            Projection::Perspective => Mat4::perspective_rh(self.fov_y, aspect, self.near, self.far),
            Projection::Orthographic { height } => {
                let (hh, hw) = (height * 0.5, height * 0.5 * aspect);
                Mat4::orthographic_rh(-hw, hw, -hh, hh, self.near, self.far)
            }
        }
    }
    /// Matriz de vista (mira de `eye` a `target`, con `roll`).
    pub fn view(&self) -> Mat4 {
        let up = if self.roll == 0.0 {
            Vec3::Y
        } else {
            let f = (self.target - self.eye).normalize_or_zero();
            if f == Vec3::ZERO { Vec3::Y } else { glam::Quat::from_axis_angle(f, self.roll) * Vec3::Y }
        };
        Mat4::look_at_rh(self.eye, self.target, up)
    }
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.proj(aspect) * self.view()
    }
    /// `true` si la proyección es ortográfica.
    pub fn is_ortho(&self) -> bool {
        matches!(self.projection, Projection::Orthographic { .. })
    }
    /// Campo de visión vertical equivalente a la distancia ojo-objetivo (en ortográfica, el ángulo que abarca `height` a esa distancia).
    pub fn equivalent_fov_y(&self) -> f32 {
        match self.projection {
            Projection::Perspective => self.fov_y,
            Projection::Orthographic { height } => 2.0 * (height * 0.5 / self.eye.distance(self.target).max(1e-3)).atan(),
        }
    }
}

/// Índices de una malla: tira u16 con reinicio 0xFFFF (juego) o lista de triángulos u32 (glTF).
pub(crate) enum Idx<'a> {
    Strip(&'a [u16]),
    List(&'a [u32]),
}
impl Idx<'_> {
    fn bytes(&self) -> &[u8] {
        match self {
            Idx::Strip(s) => bytemuck::cast_slice(s),
            Idx::List(l) => bytemuck::cast_slice(l),
        }
    }
    fn len(&self) -> usize {
        match self {
            Idx::Strip(s) => s.len(),
            Idx::List(l) => l.len(),
        }
    }
    fn is_list(&self) -> bool {
        matches!(self, Idx::List(_))
    }
}

/// Una malla subida a la GPU con su material y su paleta.
pub struct DrawMesh {
    vb: wgpu::Buffer,
    /// Tangentes (xyz, w = signo de la bitangente); ceros = usar base por derivadas en el shader.
    tb: wgpu::Buffer,
    ib: wgpu::Buffer,
    icount: u32,
    /// Lista de triángulos con índices u32 (glTF); si no, tira u16 con reinicio.
    list: bool,
    mat_bg: wgpu::BindGroup,
    pal_buf: wgpu::Buffer,
    pal_bg: wgpu::BindGroup,
    pub blend: Blend,
    /// Posiciones de reposo en CPU (para calcular el AABB posado).
    pub vertices: Vec<Vertex>,
    pub skinned: bool,
    /// Paleta de la malla (índices de junta).
    pub palette: Vec<u32>,
    /// ¿Entra en el mapa de sombras? (opaco, con iluminación).
    pub casts_shadow: bool,
    /// Trozos espaciales (rejilla XZ) de las mallas grandes sin huesos: permiten descartar trozos fuera de cámara/cascada.
    chunks: Vec<Chunk>,
    /// Índices aclarados (1/2, 1/4) de las mallas pequeñas que se repiten mucho (árboles) para las cascadas lejanas.
    lod: Vec<(wgpu::Buffer, u32)>,
}

/// Trozo de una malla grande: su propio buffer de índices (comparte vértices) y su AABB de reposo.
struct Chunk {
    ib: wgpu::Buffer,
    icount: u32,
    /// Versiones aclaradas (1 de cada 2 y 1 de cada 4 triángulos) de las mallas con alpha-test (follaje) para las cascadas lejanas.
    lod: Vec<(wgpu::Buffer, u32)>,
    lo: Vec3,
    hi: Vec3,
}

/// Mallas con más índices que esto se parten en trozos de `CHUNK_CELL` m.
const CHUNK_MIN_INDICES: usize = 6000;
const CHUNK_CELL: f32 = 8.0;

/// ¿Cae la caja `lo..hi` (en el espacio de `m`) completamente fuera de algún plano del volumen de `vp`?
/// `z_planes` activa los planos near/far (cámara); en sombras se desactivan (casters delante del recorte siguen dejando sombra).
fn box_outside(vp: &Mat4, m: Option<&Mat4>, lo: Vec3, hi: Vec3, z_planes: bool) -> bool {
    let mvp = m.map_or(*vp, |m| *vp * *m);
    let mut out = [true; 6];
    for p in lighting::aabb_corners(lo, hi) {
        let c = mvp * p.extend(1.0);
        out[0] &= c.x < -c.w * 1.02;
        out[1] &= c.x > c.w * 1.02;
        out[2] &= c.y < -c.w * 1.02;
        out[3] &= c.y > c.w * 1.02;
        out[4] &= c.z < 0.0 && z_planes;
        out[5] &= c.z > c.w && z_planes;
    }
    out.iter().any(|&o| o)
}

impl Model {
    /// Triángulos del modelo (aproximado para tiras: `índices - 2` por malla).
    pub fn triangle_count(&self) -> u64 {
        self.draws.iter().map(|d| if d.list { d.icount as u64 / 3 } else { (d.icount as u64).saturating_sub(2) }).sum()
    }
}

pub struct Model {
    pub draws: Vec<DrawMesh>,
    pub textures_ok: usize,
    pub textures_missing: Vec<String>,
    /// AABB de reposo de las mallas que proyectan sombra (para ajustar las cascadas).
    pub caster_aabb: Option<(Vec3, Vec3)>,
}

/// Medidor de tiempo de GPU del fotograma (consultas de marca de tiempo, si el dispositivo las soporta).
struct GpuTimer {
    qs: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
}

pub struct Renderer {
    timer: Option<GpuTimer>,
    /// Tiempo de GPU (ms) del último `render_scene_ex`, si hay soporte de marcas de tiempo.
    pub last_gpu_ms: std::cell::Cell<Option<f32>>,
    pub(crate) overlay: overlay::OverlayGpu,
    pub(crate) ui: ui::UiGpu,
    pub(crate) particles: particles::ParticleGpu,
    /// Desglose (ms) del último fotograma medido: sombras, escena (prepasada+color), AO, postproceso.
    pub last_pass_ms: std::cell::Cell<[f32; 4]>,
    /// Tiempo de animación (s) para el viento y el agua; lo fija la aplicación antes de dibujar.
    pub anim_time: std::cell::Cell<f32>,
    /// Medir el tiempo de GPU en cada fotograma (apagado por defecto; tiene un pequeño coste).
    pub gpu_timing: std::cell::Cell<bool>,
    /// Permitir TAA (`Q_TAA`) tambien en dibujos fuera de pantalla (capturas, grabaciones). Apagado por defecto: las capturas
    /// `--screenshot` son deterministas (sin jitter ni historial); la presentacion en vivo siempre lo usa.
    pub taa_offscreen: std::cell::Cell<bool>,
    taa_live: std::cell::Cell<bool>,
    taa_frame: std::cell::Cell<u32>,
    taa_hist: std::cell::RefCell<Option<fx::TaaState>>,
    /// Cache de sombras entre fotogramas: textura de cascadas persistente y la clave de lo ya dibujado en cada una.
    shadow_cache: std::cell::RefCell<Option<ShadowCache>>,
    fx: fx::FxPipes,
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Índice = `lista * 3 + mezcla` (lista: triángulos con índices u32; si no, tiras u16 con reinicio).
    pipelines: [wgpu::RenderPipeline; 6],
    /// Igual que `pipelines` pero con destino `Rgba16Float` (camino HDR con postproceso).
    pipelines_hdr: [wgpu::RenderPipeline; 6],
    sky_pipeline: wgpu::RenderPipeline,
    sky_pipeline_hdr: wgpu::RenderPipeline,
    bloom: bloom::BloomPipes,
    ao: ao::AoPipes,
    /// Pasada de profundidad: [tiras, listas].
    shadow_pipelines: [wgpu::RenderPipeline; 2],
    /// Prepasada de profundidad de los opacos (con luces dinámicas): `[hdr][lista]`, sin escritura de color.
    prepass: [[wgpu::RenderPipeline; 2]; 2],
    /// Opacos sin escritura de profundidad (tras la prepasada, para que el early-Z descarte lo tapado): `[hdr][lista]`.
    opaque_nz: [[wgpu::RenderPipeline; 2]; 2],
    globals_bgl: wgpu::BindGroupLayout,
    shadow_bgl: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    /// Mapa de sombras mudo (1x1) para cuando la etapa está apagada.
    dummy_shadow: wgpu::TextureView,
    /// Texturas neutras: normal plana, _RM por defecto, negro, cubo gris.
    flat_normal: wgpu::TextureView,
    default_rm: wgpu::TextureView,
    black: wgpu::TextureView,
    flat_cube: wgpu::TextureView,
    /// Cielo degradado: reflejo de entorno de los materiales glTF.
    sky_cube: wgpu::TextureView,
    cube_cache: HashMap<String, Option<wgpu::TextureView>>,
    mat_bgl: wgpu::BindGroupLayout,
    pal_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: wgpu::TextureView,
    cache: HashMap<String, Option<wgpu::TextureView>>,
    pub adapter_name: String,
    adapter: wgpu::Adapter,
    /// Dibujar las mallas de contorno (materiales `MTR_line*`, casco invertido). Sin culling de caras
    /// frontales se tapan el modelo, así que por defecto se omiten.
    pub outlines: bool,
    /// Omitir mallas cuyo material no tiene textura de color (cajas blancas auxiliares de los props).
    pub skip_untextured: bool,
    /// Iluminación usada por `render` (las escenas pasan la suya en `Env::lighting`).
    pub lighting: Lighting,
}

/// Estado de primitiva: tiras u16 con reinicio (juego) o listas de triángulos (glTF). Sin culling: el shader orienta la normal.
fn prim_state(list: bool) -> wgpu::PrimitiveState {
    if list {
        wgpu::PrimitiveState { cull_mode: None, topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() }
    } else {
        wgpu::PrimitiveState { cull_mode: None, topology: wgpu::PrimitiveTopology::TriangleStrip, strip_index_format: Some(wgpu::IndexFormat::Uint16), ..Default::default() }
    }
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
        Self::with_instance(&Self::instance(), None)
    }

    /// Instancia Vulkan de wgpu (hay que crear la superficie de una ventana con esta misma instancia).
    pub fn instance() -> wgpu::Instance {
        wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::VULKAN, ..Default::default() })
    }

    /// Como [`Renderer::new`] pero con una instancia dada y, si hay ventana, el adaptador compatible con su superficie.
    pub fn with_instance(instance: &wgpu::Instance, surface: Option<&wgpu::Surface>) -> Result<Self, String> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface,
            ..Default::default()
        }))
        .ok_or("sin adaptador Vulkan")?;
        let adapter_name = adapter.get_info().name;
        let ts_all = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let ts_features = if adapter.features().contains(ts_all) { ts_all } else { wgpu::Features::empty() };
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("render"),
                required_features: wgpu::Features::TEXTURE_COMPRESSION_BC | ts_features,
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::default(),
            },
            None,
        ))
        .map_err(|e| format!("request_device: {e}"))?;

        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let storage = |binding| bgl_entry(binding, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None });
        let globals_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[bgl_entry(0, vf, uniform_ty()), storage(1), storage(2), storage(3), bgl_entry(4, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false })] });
        let mat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                bgl_entry(0, vf, uniform_ty()),
                bgl_entry(1, wgpu::ShaderStages::FRAGMENT, tex_ty()),
                bgl_entry(2, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                bgl_entry(3, wgpu::ShaderStages::FRAGMENT, tex_ty()),
                bgl_entry(4, wgpu::ShaderStages::FRAGMENT, tex_ty()),
                bgl_entry(5, wgpu::ShaderStages::FRAGMENT, tex_ty()),
                bgl_entry(6, wgpu::ShaderStages::FRAGMENT, tex_ty()),
                bgl_entry(7, wgpu::ShaderStages::FRAGMENT, tex_ty()),
                bgl_entry(
                    8,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::Cube, multisampled: false },
                ),
            ],
        });
        let pal_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[bgl_entry(0, wgpu::ShaderStages::VERTEX, uniform_ty())] });
        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sombras"),
            entries: &[
                bgl_entry(
                    0,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                ),
                bgl_entry(1, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&globals_bgl, &mat_bgl, &pal_bgl, &shadow_bgl], push_constant_ranges: &[] });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&globals_bgl, &mat_bgl, &pal_bgl], push_constant_ranges: &[] });
        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&globals_bgl], push_constant_ranges: &[] });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("shader"), source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()) });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Uint8x4, 4 => Float32x4];
        let tattrs = wgpu::vertex_attr_array![5 => Float32x4];
        // matriz de modelo por instancia (3 filas vec4, fila-mayor): ubicaciones 6, 7, 8
        let iattrs = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 0, shader_location: 6 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 16, shader_location: 7 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 32, shader_location: 8 },
        ];
        let vbufs = [
            wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs },
            wgpu::VertexBufferLayout { array_stride: 16, step_mode: wgpu::VertexStepMode::Vertex, attributes: &tattrs },
            wgpu::VertexBufferLayout { array_stride: 48, step_mode: wgpu::VertexStepMode::Instance, attributes: &iattrs },
        ];
        let mk = |blend: Option<wgpu::BlendState>, depth_write: bool, list: bool, fmt: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &vbufs,
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: fmt, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: prim_state(list),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: depth_write,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                // alpha-to-coverage en los materiales opacos/alpha-mask (bordes de hojas suaves con MSAA); el shader emite alfa=1 si no hay recorte
                multisample: wgpu::MultisampleState { count: MSAA, alpha_to_coverage_enabled: blend.is_none(), ..Default::default() },
                multiview: None,
                cache: None,
            })
        };
        let add = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::OVER,
        };
        let set = |fmt| [mk(None, true, false, fmt), mk(Some(wgpu::BlendState::ALPHA_BLENDING), false, false, fmt), mk(Some(add), false, false, fmt), mk(None, true, true, fmt), mk(Some(wgpu::BlendState::ALPHA_BLENDING), false, true, fmt), mk(Some(add), false, true, fmt)];
        let pipelines = set(COLOR_FORMAT);
        let opaque_nz = [[mk(None, false, false, COLOR_FORMAT), mk(None, false, true, COLOR_FORMAT)], [mk(None, false, false, bloom::HDR_FORMAT), mk(None, false, true, bloom::HDR_FORMAT)]];
        let pipelines_hdr = set(bloom::HDR_FORMAT);
        // Pasada de profundidad del sol: mismo vértice, alpha-test en `fs_shadow`, sin color, una muestra.
        let mk_shadow = |list: bool| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sombra"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &vbufs },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs_shadow"), compilation_options: Default::default(), targets: &[] }),
            primitive: prim_state(list),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let shadow_pipelines = [mk_shadow(false), mk_shadow(true)];
        // Prepasada de profundidad (misma muestra que el color): evita sombrear con N luces los fragmentos tapados.
        // El bias empuja un poco su profundidad para que la pasada de color (LessEqual) nunca la rechace.
        let mk_pre = |fmt: wgpu::TextureFormat, list: bool| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("prepasada"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &vbufs },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_shadow"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: fmt, blend: None, write_mask: wgpu::ColorWrites::empty() })],
            }),
            primitive: prim_state(list),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: 2, slope_scale: 0.0, clamp: 0.0 },
            }),
            multisample: wgpu::MultisampleState { count: MSAA, ..Default::default() },
            multiview: None,
            cache: None,
        });
        let prepass = [[mk_pre(COLOR_FORMAT, false), mk_pre(COLOR_FORMAT, true)], [mk_pre(bloom::HDR_FORMAT, false), mk_pre(bloom::HDR_FORMAT, true)]];
        // Cielo: triángulo a pantalla completa en el plano lejano, sin escribir profundidad.
        let mk_sky = |fmt: wgpu::TextureFormat| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cielo"),
            layout: Some(&sky_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_sky"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sky"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: fmt, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: false, depth_compare: wgpu::CompareFunction::Always, stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: MSAA, ..Default::default() },
            multiview: None,
            cache: None,
        });
        let (sky_pipeline, sky_pipeline_hdr) = (mk_sky(COLOR_FORMAT), mk_sky(bloom::HDR_FORMAT));
        let bloom = bloom::BloomPipes::new(&device, COLOR_FORMAT);
        let ao = ao::AoPipes::new(&device);
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let dummy_shadow = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("sombra muda"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: lighting::CASCADES as u32 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let px = |label: &str, fmt: wgpu::TextureFormat, rgba: [u8; 4]| {
            device
                .create_texture_with_data(
                    &queue,
                    &wgpu::TextureDescriptor { label: Some(label), size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: fmt, usage: wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    &rgba,
                )
                .create_view(&Default::default())
        };
        let flat_normal = px("normal plana", wgpu::TextureFormat::Rgba8Unorm, [128, 128, 255, 255]);
        // _RM por defecto: rugosidad 0.65, no metal
        let default_rm = px("rm", wgpu::TextureFormat::Rgba8Unorm, [166, 0, 0, 255]);
        let black = px("negro", wgpu::TextureFormat::Rgba8Unorm, [0, 0, 0, 255]);
        let flat_cube = cubemap::flat_cube(&device, &queue, [128, 128, 128, 255]);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            anisotropy_clamp: 16,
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
        let sky_cube = cubemap::sky_gradient_cube(&device, &queue);
        let timer = (!ts_features.is_empty()).then(|| GpuTimer {
            qs: device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("tiempo"), ty: wgpu::QueryType::Timestamp, count: 6 }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 48, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false }),
            read: device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 48, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
        });
        Ok(Self {
            overlay: overlay::OverlayGpu::new(&device, &queue, COLOR_FORMAT),
            ui: ui::UiGpu::new(&device, COLOR_FORMAT),
            particles: particles::ParticleGpu::new(&device, &queue, COLOR_FORMAT, bloom::HDR_FORMAT),
            timer,
            last_gpu_ms: Default::default(),
            last_pass_ms: Default::default(),
            anim_time: Default::default(),
            gpu_timing: Default::default(),
            taa_offscreen: Default::default(),
            taa_live: Default::default(),
            taa_frame: Default::default(),
            taa_hist: Default::default(),
            shadow_cache: Default::default(),
            fx: fx::FxPipes::new(&device),
            device,
            queue,
            pipelines,
            pipelines_hdr,
            sky_pipeline,
            sky_pipeline_hdr,
            bloom,
            ao,
            shadow_pipelines,
            prepass,
            opaque_nz,
            globals_bgl,
            shadow_bgl,
            shadow_sampler,
            dummy_shadow,
            flat_normal,
            default_rm,
            black,
            sky_cube,
            flat_cube,
            cube_cache: HashMap::new(),
            mat_bgl,
            pal_bgl,
            sampler,
            white,
            cache: HashMap::new(),
            adapter_name,
            adapter,
            outlines: false,
            skip_untextured: false,
            lighting: Lighting::default(),
        })
    }

    /// Sube una textura DDS (con los mips completos de tamaño >= 4). `None` si el formato no está soportado.
    /// `linear`: datos no-color (normales, _RM): se quita la variante sRGB aunque la cabecera la declare.
    fn upload_dds(&self, bytes: &[u8], name: &str, linear: bool) -> Option<wgpu::TextureView> {
        let lower = name.to_lowercase();
        let srgb = !linear && (lower.ends_with("_c") || lower.ends_with("_ca") || lower.ends_with("_em") || lower.ends_with("_e"));
        let mut dds = dds::parse_dds(bytes, srgb)?;
        if linear {
            dds.format = dds.format.remove_srgb_suffix();
        }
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
    fn make_draw(&self, verts: Vec<Vertex>, idx: Idx, color: [f32; 4], params: [f32; 4], blend: Blend, tex: &[wgpu::TextureView; 3], skinned: bool, palette: Vec<u32>, ex: Extra) -> DrawMesh {
        let mut params = params;
        params[2] = if ex.unlit { 1.0 } else { 0.0 };
        params[3] = if ex.gltf { 1.0 } else { 0.0 };
        let mu = MaterialU { color, params, pbr: ex.pbr, emissive: ex.emissive, has: ex.has, mr: ex.mr };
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
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&ex.tex[0]) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&ex.tex[1]) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&ex.tex[2]) },
                wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(&ex.tex[3]) },
            ],
        });
        let ident: Vec<f32> = (0..MAX_PALETTE).flat_map(|_| skin::IDENTITY_3X4).collect();
        let pal_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&ident), usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST });
        let pal_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.pal_bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: pal_buf.as_entire_binding() }] });
        let vb = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&verts), usage: wgpu::BufferUsages::VERTEX });
        let mut tangents = ex.tangents;
        tangents.resize(verts.len(), [0.0; 4]);
        let tb = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&tangents), usage: wgpu::BufferUsages::VERTEX });
        let ib = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: idx.bytes(), usage: wgpu::BufferUsages::INDEX });
        let mut chunks = Vec::new();
        if let (Idx::List(l), false) = (&idx, skinned) {
            if l.len() >= CHUNK_MIN_INDICES {
                let mut cells: std::collections::HashMap<(i32, i32), Vec<u32>> = Default::default();
                for t in l.chunks_exact(3) {
                    let c = (Vec3::from(verts[t[0] as usize].pos) + Vec3::from(verts[t[1] as usize].pos) + Vec3::from(verts[t[2] as usize].pos)) / 3.0;
                    if c.is_finite() {
                        cells.entry(((c.x / CHUNK_CELL).floor() as i32, (c.z / CHUNK_CELL).floor() as i32)).or_default().extend_from_slice(t);
                    }
                }
                if cells.len() > 1 {
                    let mut keys: Vec<_> = cells.keys().copied().collect();
                    keys.sort();
                    for k in keys {
                        let ids = &cells[&k];
                        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                        for &i in ids {
                            let p = Vec3::from(verts[i as usize].pos);
                            lo = lo.min(p);
                            hi = hi.max(p);
                        }
                        let ib = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(ids), usage: wgpu::BufferUsages::INDEX });
                        let mut lod = Vec::new();
                        if params[0] > 0.0 {
                            for stride in [2usize, 4] {
                                let sub: Vec<u32> = ids.chunks_exact(3).step_by(stride).flatten().copied().collect();
                                lod.push((self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&sub), usage: wgpu::BufferUsages::INDEX }), sub.len() as u32));
                            }
                        }
                        chunks.push(Chunk { ib, icount: ids.len() as u32, lod, lo, hi });
                    }
                }
            }
        }
        let mut lod = Vec::new();
        if let (Idx::List(l), false, true) = (&idx, skinned, ex.casts_shadow) {
            if chunks.is_empty() && l.len() >= 900 {
                for stride in [2usize, 4] {
                    let sub: Vec<u32> = l.chunks_exact(3).step_by(stride).flatten().copied().collect();
                    lod.push((self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&sub), usage: wgpu::BufferUsages::INDEX }), sub.len() as u32));
                }
            }
        }
        DrawMesh { vb, tb, ib, icount: idx.len() as u32, list: idx.is_list(), mat_bg, pal_buf, pal_bg, blend, skinned, palette, vertices: verts, casts_shadow: ex.casts_shadow, chunks, lod }
    }

    /// Extras neutros (sin normal/_RM/emisivo/entorno).
    fn neutral_extra(&self, tangents: Vec<[f32; 4]>, casts_shadow: bool) -> Extra {
        Extra { tex: [self.flat_normal.clone(), self.default_rm.clone(), self.black.clone(), self.flat_cube.clone()], has: [0.0; 4], pbr: [1.0, 1.0, 1.0, 0.0], emissive: [1.0, 1.0, 1.0, 0.0], tangents, unlit: false, casts_shadow, gltf: false, mr: [1.0, 1.0, 1.0, 0.0] }
    }

    /// Sube una malla procedural (tira con reinicio 0xFFFF) como un `Model` de una sola malla.
    pub fn upload_mesh(&mut self, assets: &mut Assets, verts: Vec<Vertex>, strip: &[u16], mat: &ProcMaterial) -> Model {
        self.upload_mesh_ex(assets, verts, strip, mat, false)
    }

    /// Como [`Renderer::upload_mesh`]; con `unlit` el color sale tal cual (sin iluminación ni sombras): ayudas de depuración.
    pub fn upload_mesh_ex(&mut self, assets: &mut Assets, verts: Vec<Vertex>, strip: &[u16], mat: &ProcMaterial, unlit: bool) -> Model {
        self.upload_mesh_layer(assets, verts, strip, mat, unlit, 0)
    }

    /// Como [`Renderer::upload_mesh_ex`] con una `capa` de profundidad para mallas sin iluminación: cada capa se acerca
    /// un poco más a la cámara que la anterior (ver `vs_main`), de modo que dos lotes de ayudas que se solapan en el
    /// mismo plano (rejilla y caja, por ejemplo) nunca empatan en profundidad. Un empate entre fragmentos de
    /// colores distintos lo resuelve la GPU en orden no determinista (RADV), y la imagen cambia entre envíos.
    pub fn upload_mesh_layer(&mut self, assets: &mut Assets, verts: Vec<Vertex>, strip: &[u16], mat: &ProcMaterial, unlit: bool, layer: u32) -> Model {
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
        let mut ex = self.neutral_extra(Vec::new(), mat.blend == Blend::Opaque && !unlit);
        ex.unlit = unlit;
        ex.emissive[3] = layer.min(64) as f32;
        let d = self.make_draw(verts, Idx::Strip(strip), mat.color, params, mat.blend, &tex, false, Vec::new(), ex);
        let caster_aabb = caster_bounds(std::slice::from_ref(&d));
        Model { draws: vec![d], textures_ok: ok, textures_missing: missing, caster_aabb }
    }

    fn color_texture(&mut self, assets: &mut Assets, name: &str) -> Option<wgpu::TextureView> {
        if !self.cache.contains_key(name) {
            let v = assets.read_texture(name).and_then(|b| self.upload_dds(&b, name, false));
            self.cache.insert(name.to_string(), v);
        }
        self.cache[name].clone()
    }

    /// Textura de datos (normal, _RM): sin sRGB. Caché propia (misma textura puede ser color en otro material).
    fn linear_texture(&mut self, assets: &mut Assets, name: &str) -> Option<wgpu::TextureView> {
        let key = format!("{name}#lin");
        if !self.cache.contains_key(&key) {
            let v = assets.read_texture(name).and_then(|b| self.upload_dds(&b, name, true));
            self.cache.insert(key.clone(), v);
        }
        self.cache[&key].clone()
    }

    fn cube_texture(&mut self, assets: &mut Assets, name: &str) -> Option<wgpu::TextureView> {
        if !self.cube_cache.contains_key(name) {
            let v = assets.read_texture(name).and_then(|b| cubemap::upload_cube(&self.device, &self.queue, &b, name));
            self.cube_cache.insert(name.to_string(), v);
        }
        self.cube_cache[name].clone()
    }

    /// Texturas y parámetros PBR de un material del juego (normal 0x1b, _RM 0x9d, emisivo 0x12f, entorno cubo 0x20).
    fn pbr_extra(&mut self, g: &Geom, m: &geom::Mesh, assets: &mut Assets, tangents: Vec<[f32; 4]>, blend: Blend) -> Extra {
        let mut ex = self.neutral_extra(tangents, false);
        let mat = g.materials.get(m.material as usize);
        if let Some(t) = g.texture(m.material, SLOT_NORMAL).and_then(|n| self.linear_texture(assets, n)) {
            ex.tex[0] = t;
            ex.has[0] = 1.0;
        }
        if let Some(t) = g.texture(m.material, SLOT_PBR_MASK).and_then(|n| self.linear_texture(assets, n)) {
            ex.tex[1] = t;
            ex.has[1] = 1.0;
        }
        if let Some(t) = g.texture(m.material, SLOT_EMISSIVE).and_then(|n| self.color_texture(assets, n)) {
            ex.tex[2] = t;
            ex.has[3] = 1.0;
        }
        if let Some(t) = g.texture(m.material, 0x20).and_then(|n| self.cube_texture(assets, n)) {
            ex.tex[3] = t;
            ex.has[2] = 1.0;
        }
        if let Some(mt) = mat {
            let ps: Vec<(u16, [f32; 4])> = mt.params.iter().map(|p| (p.id, p.values)).collect();
            let (pbr, em) = lighting::pbr_from_params(&ps);
            ex.pbr = pbr;
            ex.emissive = em;
            // cielos y similares: sin iluminación (el nombre del material lo delata; LOW)
            ex.unlit = mt.name.to_lowercase().contains("sky");
        }
        ex.casts_shadow = blend == Blend::Opaque && !ex.unlit;
        ex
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
            let ex = self.pbr_extra(g, m, assets, lighting::decode_tangents(g, m), blend);
            draws.push(self.make_draw(verts, Idx::Strip(&idx), color, params, blend, &t, vertex::is_skinned(m), m.palette.clone(), ex));
        }
        let caster_aabb = caster_bounds(&draws);
        Model { draws, textures_ok: ok, textures_missing: missing, caster_aabb }
    }

    /// Escribe la paleta (hasta `MAX_PALETTE` matrices 3x4) de la malla `i`.
    pub fn set_palette(&self, model: &Model, i: usize, mats: &[Mat3x4]) {
        let n = mats.len().min(MAX_PALETTE);
        self.queue.write_buffer(&model.draws[i].pal_buf, 0, bytemuck::cast_slice(&mats[..n]));
    }

    /// Dibuja el modelo a `w`x`h` y devuelve RGBA8 (sRGB) de la imagen final.
    /// Triángulos que dibuja una lista de instancias (aproximado: una tira cuenta `índices - 2`; sin LOD ni descartes).
    pub fn scene_triangles(insts: &[Instance]) -> u64 {
        insts.iter().map(|i| i.model.triangle_count()).sum()
    }

    pub fn render(&self, model: &Model, cam: &Camera, w: u32, h: u32) -> Vec<u8> {
        let mut env = Env { lighting: self.lighting, ..Env::default() };
        if !self.lighting.stages.light {
            // luz plana antigua (para comparar con `--flat`)
            env.light_dir = [0.4, 0.8, 0.5, 0.75];
        }
        self.render_scene(&[Instance { model, xf: None }], &env, cam, w, h)
    }

    /// Codifica la escena completa (sombras, cielo, opacos, mezcla) y devuelve el codificador y la textura resuelta.
    fn encode_scene(&self, insts: &[Instance], env: &Env, cam: &Camera, w: u32, h: u32, ex: &Extras) -> (wgpu::CommandEncoder, wgpu::Texture) {
        let d = &self.device;
        let hdr = ex.post.needs_hdr();
        let scene_format = if hdr { bloom::HDR_FORMAT } else { COLOR_FORMAT };
        let aspect = w as f32 / h as f32;
        let lt = &env.lighting;
        let st = lt.stages;
        let to_sun = Vec3::new(env.light_dir[0], env.light_dir[1], env.light_dir[2]).normalize_or(Vec3::Y);
        let fog_on = env.fog_start < 1e8;
        let vp_clean = cam.view_proj(aspect);
        // TAA: jitter sub-pixel de la proyeccion (solo en vivo o si se pide fuera de pantalla)
        let taa_on = hdr && st.light && ex.post.quality & lighting::Q_TAA != 0 && (self.taa_live.get() || self.taa_offscreen.get());
        let vp = if taa_on {
            let f = self.taa_frame.get();
            self.taa_frame.set(f.wrapping_add(1));
            fx::jittered(vp_clean, fx::jitter(f), w, h)
        } else {
            vp_clean
        };

        // --- cascadas del sol: ajustadas al frustum de la cámara y a los casters de la escena
        let caster = scene_caster_bounds(insts);
        let shadows = st.shadows && st.light && caster.is_some();
        // En ortografica la escena esta a ~|eye-target| del ojo: las divisiones se centran ahi, no cerca del ojo.
        let ortho_d = if cam.is_ortho() { cam.eye.distance(cam.target).max(1e-3) } else { 0.0 };
        let splits = match cam.projection {
            Projection::Perspective => lighting::cascade_splits(cam.near, cam.far),
            Projection::Orthographic { height } => lighting::cascade_splits_ortho(cam.near, cam.far, ortho_d, height),
        };
        let mut casc_vp = [Mat4::IDENTITY; lighting::CASCADES];
        let mut casc_texel = [0.0f32; 4];
        if let (true, Some((lo, hi))) = (shadows, caster) {
            for c in 0..lighting::CASCADES {
                let pts = match cam.projection {
                    Projection::Perspective => lighting::frustum_slice(cam.eye, cam.target, cam.fov_y, aspect, splits[c], splits[c + 1]),
                    Projection::Orthographic { height } => lighting::frustum_slice_ortho(cam.eye, cam.target, height, aspect, splits[c], splits[c + 1]),
                };
                let (ctr, r) = lighting::bounding_sphere(&pts);
                let r = r.max(0.25);
                let back = lighting::back_extent(ctr, to_sun, lo, hi, r) + r * 0.5;
                casc_vp[c] = lighting::cascade_matrix(ctr, r, to_sun, back, lighting::SHADOW_RES);
                casc_texel[c] = 2.0 * r / lighting::SHADOW_RES as f32;
            }
        }
        // --- luces dinámicas: registros + reparto por tiles
        let lights = &ex.lights[..ex.lights.len().min(lights::MAX_LIGHTS)];
        let mut gpu_lights: Vec<lights::LightGpu> = lights.iter().map(|l| l.to_gpu()).collect();
        let grid = if ex.tiles && !lights.is_empty() { lights::bin_lights(lights, &vp, w, h) } else { Default::default() };
        let light_info = [lights.len() as u32, grid.tiles_x, lights::TILE, (ex.tiles && !lights.is_empty()) as u32];
        if gpu_lights.is_empty() {
            gpu_lights.push(bytemuck::Zeroable::zeroed());
        }
        let ranges: Vec<[u32; 2]> = if grid.ranges.is_empty() { vec![[0, 0]] } else { grid.ranges };
        let indices: Vec<u32> = if grid.indices.is_empty() { vec![0] } else { grid.indices };
        let sbuf = |data: &[u8]| d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("luces"), contents: data, usage: wgpu::BufferUsages::STORAGE });
        let (lbuf, rbuf, ibuf) = (sbuf(bytemuck::cast_slice(&gpu_lights)), sbuf(bytemuck::cast_slice(&ranges)), sbuf(bytemuck::cast_slice(&indices)));
        let make_gbg = |ub: &wgpu::Buffer, aov: &wgpu::TextureView| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.globals_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: ub.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: lbuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: rbuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: ibuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(aov) },
                ],
            })
        };
        let horizon = if fog_on { env.fog_color } else { lt.sky_horizon };
        // calidad (`look`): solo con luz y camino HDR; el cielo como luz usa los mismos colores que el fondo
        let quality = if hdr && st.light { ex.post.quality } else { 0 };
        let sky_sh = if quality & lighting::Q_IBL != 0 { lighting::sky_sh(horizon, lt.sky_zenith, [env.ground[0] * 0.6, env.ground[1] * 0.6, env.ground[2] * 0.6], lighting::SKY_GAIN / lt.exposure.max(1e-3)) } else { [[0.0; 4]; 9] };
        let ao_on = quality & lighting::Q_AO != 0;
        let ssr_on = quality & lighting::Q_SSR != 0;
        let keep_depth = ao_on || ssr_on || taa_on;
        let shadow_lod = quality & lighting::Q_SHADOW_LOD != 0;
        let globals = Globals {
            viewproj: vp.to_cols_array_2d(),
            inv_viewproj: vp.inverse().to_cols_array_2d(),
            casc_vp: casc_vp.map(|m| m.to_cols_array_2d()),
            casc_split: [splits[1], splits[2], splits[3], 0.0004],
            casc_texel,
            light_dir: env.light_dir,
            sky: [env.sky[0], env.sky[1], env.sky[2], 0.0],
            ground: [env.ground[0], env.ground[1], env.ground[2], 0.0],
            eye: [cam.eye.x, cam.eye.y, cam.eye.z, 0.0],
            fog: [horizon[0], horizon[1], horizon[2], if fog_on { lt.height_density / (1.0 + ortho_d * 0.1) } else { 0.0 }],
            fogp: [env.fog_start + ortho_d, env.fog_end + ortho_d, lt.height_falloff, lt.height_base],
            sun_color: [lt.sun_color[0], lt.sun_color[1], lt.sun_color[2], lt.exposure],
            fill_dir: [lt.fill_dir[0], lt.fill_dir[1], lt.fill_dir[2], lt.ibl_strength],
            fill_color: [lt.fill_color[0], lt.fill_color[1], lt.fill_color[2], 0.0],
            amb_sky: [lt.ambient_sky[0], lt.ambient_sky[1], lt.ambient_sky[2], 0.0],
            amb_ground: [lt.ambient_ground[0], lt.ambient_ground[1], lt.ambient_ground[2], 0.0],
            sky_h: [horizon[0], horizon[1], horizon[2], 0.0],
            sky_z: [lt.sky_zenith[0], lt.sky_zenith[1], lt.sky_zenith[2], 0.0],
            flags: [Stages { shadows, ..st }.bits(), hdr as u32, quality, 0],
            light_info,
            sh: sky_sh,
            qp: [lighting::SOFT_SHADOW_TEXELS, lighting::SKY_GAIN, self.anim_time.get(), if ortho_d > 0.0 { 1.0 } else { 0.0 }],
        };
        // Una paleta por instancia: todas las entradas = matriz de modelo (3x4 fila-mayor).
        // Un único buffer para todas las paletas (subida única por fotograma); cada instancia enlaza su tramo (12288 B, múltiplo de 256).
        let pal_stride = (MAX_PALETTE * 48) as u64;
        let mut pal_data: Vec<f32> = Vec::new();
        let mut pal_slot: Vec<Option<u64>> = Vec::with_capacity(insts.len());
        for i in insts {
            let m = (i.model.draws.iter().any(|d| d.skinned)).then_some(i.xf).flatten().map(|x| {
                let c = x.to_cols_array_2d();
                let m: Mat3x4 = std::array::from_fn(|k| c[k % 4][k / 4]);
                m
            });
            pal_slot.push(m.map(|m| {
                let off = pal_data.len() as u64 * 4;
                pal_data.extend((0..MAX_PALETTE).flat_map(|_| m));
                off
            }));
        }
        let pal_shared = (!pal_data.is_empty()).then(|| d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("paletas"), contents: bytemuck::cast_slice(&pal_data), usage: wgpu::BufferUsages::UNIFORM }));
        let pals: Vec<Option<((), wgpu::BindGroup)>> = pal_slot
            .iter()
            .map(|o| {
                let off = (*o)?;
                let buf = pal_shared.as_ref()?;
                let bg = d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.pal_bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: buf, offset: off, size: wgpu::BufferSize::new(pal_stride) }) }] });
                Some(((), bg))
            })
            .collect();
        let mut order: Vec<usize> = (0..insts.len()).collect();
        let dist = |i: usize| insts[i].xf.map_or(0.0, |x| x.w_axis.truncate().distance(cam.eye));
        order.sort_by(|&a, &b| dist(b).total_cmp(&dist(a)));
        let gbuf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::bytes_of(&globals), usage: wgpu::BufferUsages::UNIFORM });
        let gbg = make_gbg(&gbuf, &self.white);
        // Mapa de sombras (array de cascadas) y su bind group (el mudo cuando la etapa está apagada).
        let shadow_tex = shadows.then(|| {
            let mut c = self.shadow_cache.borrow_mut();
            let mk = |label| {
                d.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: lighting::SHADOW_RES, height: lighting::SHADOW_RES, depth_or_array_layers: lighting::CASCADES as u32 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: DEPTH_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            };
            c.get_or_insert_with(|| ShadowCache { tex: mk("cascadas"), stat: mk("cascadas_estaticas"), key: [None; lighting::CASCADES], age: [0; lighting::CASCADES] })
            .tex
            .clone()
        });
        let shadow_view = shadow_tex.as_ref().map(|t| t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() }));
        let sbg = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.shadow_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(shadow_view.as_ref().unwrap_or(&self.dummy_shadow)) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.shadow_sampler) },
            ],
        });
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let tdesc = |format, sc, usage| wgpu::TextureDescriptor { label: None, size, mip_level_count: 1, sample_count: sc, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] };
        let msaa = d.create_texture(&tdesc(scene_format, MSAA, wgpu::TextureUsages::RENDER_ATTACHMENT)).create_view(&Default::default());
        let depth_tex = d.create_texture(&tdesc(DEPTH_FORMAT, MSAA, if keep_depth { wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::RENDER_ATTACHMENT }));
        let depth = depth_tex.create_view(&Default::default());
        let resolve = d.create_texture(&tdesc(COLOR_FORMAT, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING));
        // camino HDR: la escena se resuelve en `Rgba16Float` y el postproceso escribe en `resolve`
        let hdr_resolve = hdr.then(|| d.create_texture(&tdesc(scene_format, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING)));
        let rview = hdr_resolve.as_ref().unwrap_or(&resolve).create_view(&Default::default());
        let use_pre = hdr || !lights.is_empty();
        let (pipes, sky_pipe) = if hdr { (&self.pipelines_hdr, &self.sky_pipeline_hdr) } else { (&self.pipelines, &self.sky_pipeline) };
        let mut enc = d.create_command_encoder(&Default::default());
        let timer = self.timer.as_ref().filter(|_| self.gpu_timing.get());
        if let Some(t) = timer {
            enc.write_timestamp(&t.qs, 0);
        }
        // visibilidad por instancia en la cámara (la caja de los casters con un margen); las opacas se agrupan por modelo
        let main_vis: Vec<bool> = insts.iter().map(|i| i.model.caster_aabb.is_none_or(|(l, h)| i.xf.is_none() || !box_outside(&vp, i.xf.as_ref(), l - Vec3::splat(0.5), h + Vec3::splat(0.5), true))).collect();
        let mut opaque_runs: Vec<usize> = order.iter().rev().copied().filter(|&ii| main_vis[ii]).collect();
        // Agrupar por modelo con un orden ESTABLE: la clave es la posición de la primera instancia del modelo, no su
        // dirección de memoria (esta cambia entre fotogramas y volvía no determinista el orden de dibujo, y con él el
        // resultado de cualquier empate de profundidad entre lotes).
        let mut first_of: std::collections::HashMap<*const Model, usize> = Default::default();
        for (k, i) in insts.iter().enumerate() {
            first_of.entry(i.model as *const Model).or_insert(k);
        }
        opaque_runs.sort_by_key(|&ii| first_of[&(insts[ii].model as *const Model)]);
        let mut reps: std::collections::HashMap<*const Model, u32> = Default::default();
        for i in insts {
            *reps.entry(i.model as *const Model).or_default() += 1;
        }
        // buffer de instancias: matriz de modelo 3x4 de cada instancia (identidad si lleva paleta propia). Bloques: una copia por
        // cascada (instancias visibles ordenadas por modelo), otra de las opacas visibles en cámara y otra de todas en orden de índice.
        let mut idata: Vec<f32> = Vec::new();
        let slot = |idata: &mut Vec<f32>, ii: usize| {
            let m: Mat3x4 = match (insts[ii].xf, &pals[ii]) {
                (Some(x), None) => {
                    let c = x.to_cols_array_2d();
                    std::array::from_fn(|k| c[k % 4][k / 4])
                }
                _ => skin::IDENTITY_3X4,
            };
            idata.extend_from_slice(&m);
        };
        let shadow_vis: Vec<Vec<usize>> = (0..lighting::CASCADES)
            .map(|c| {
                if shadow_tex.is_none() {
                    return Vec::new();
                }
                let mut v: Vec<usize> = (0..insts.len()).filter(|&ii| cascade_sees(&casc_vp[c], &insts[ii])).collect();
                v.sort_by_key(|&ii| insts[ii].model as *const Model as usize);
                v
            })
            .collect();
        // instancias dinamicas (huesos propios o mallas con piel) aparte: las estaticas se cachean entre fotogramas
        let is_dyn = |ii: usize| insts[ii].xf.is_none() || insts[ii].model.draws.iter().any(|d| d.skinned);
        let shadow_stat: Vec<Vec<usize>> = shadow_vis.iter().map(|v| v.iter().copied().filter(|&ii| !is_dyn(ii)).collect()).collect();
        let shadow_dyn: Vec<Vec<usize>> = shadow_vis.iter().map(|v| v.iter().copied().filter(|&ii| is_dyn(ii)).collect()).collect();
        let mut shadow_first = [[0u32; lighting::CASCADES]; 2];
        for c in 0..lighting::CASCADES {
            for (k, list) in [&shadow_stat, &shadow_dyn].into_iter().enumerate() {
                shadow_first[k][c] = (idata.len() / 12) as u32;
                for &ii in &list[c] {
                    slot(&mut idata, ii);
                }
            }
        }
        let main_first = (idata.len() / 12) as u32;
        for &ii in &opaque_runs {
            slot(&mut idata, ii);
        }
        let single_first = (idata.len() / 12) as u32;
        for ii in 0..insts.len() {
            slot(&mut idata, ii);
        }
        if idata.is_empty() {
            idata.extend_from_slice(&skin::IDENTITY_3X4);
        }
        let ibuf_inst = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("instancias"), contents: bytemuck::cast_slice(&idata), usage: wgpu::BufferUsages::VERTEX });
        // --- pasadas de sombra: una por cascada, con globals propios (viewproj = matriz de la luz)
        if let Some(t) = &shadow_tex {
            let stat_tex = self.shadow_cache.borrow().as_ref().unwrap().stat.clone();
            for c in 0..lighting::CASCADES {
                // Cache: las instancias estaticas de la cascada se dibujan solo cuando cambia su matriz o su contenido
                // (con viento, Q_FOLIAGE, cada 16 fotogramas); cada fotograma se copian y se les suman las dinamicas.
                let key = shadow_key(&casc_vp[c], &shadow_stat[c], insts, quality, shadow_lod);
                let wind = quality & lighting::Q_FOLIAGE != 0;
                let stale = {
                    let mut sc = self.shadow_cache.borrow_mut();
                    let sc = sc.as_mut().unwrap();
                    let fresh = !no_shadow_cache() && sc.key[c] == Some(key) && !(wind && sc.age[c] >= 16);
                    if fresh {
                        sc.age[c] += 1;
                    } else {
                        sc.key[c] = Some(key);
                        sc.age[c] = 0;
                    }
                    !fresh
                };
                let mut gl = globals;
                gl.viewproj = casc_vp[c].to_cols_array_2d();
                let buf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::bytes_of(&gl), usage: wgpu::BufferUsages::UNIFORM });
                let bg = make_gbg(&buf, &self.white);
                let layer = |tx: &wgpu::Texture| tx.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: c as u32, array_layer_count: Some(1), ..Default::default() });
                let draw = |enc: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, load: bool, vis: &[usize], first_base: u32| {
                    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("cascada"),
                        color_attachments: &[],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view,
                            depth_ops: Some(wgpu::Operations { load: if load { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(1.0) }, store: wgpu::StoreOp::Store }),
                            stencil_ops: None,
                        }),
                        ..Default::default()
                    });
                    pass.set_bind_group(0, &bg, &[]);
                    for list in [false, true] {
                        pass.set_pipeline(&self.shadow_pipelines[list as usize]);
                        pass.set_vertex_buffer(2, ibuf_inst.slice(..));
                        let mut off = 0u32;
                        for run in vis.chunk_by(|&a, &b| std::ptr::eq(insts[a].model, insts[b].model)) {
                            let model = insts[run[0]].model;
                            let lodc = if shadow_lod && reps[&(model as *const Model)] >= 16 { c } else { 0 };
                            let first = first_base + off;
                            off += run.len() as u32;
                            for dm in model.draws.iter().filter(|x| x.casts_shadow && x.list == list) {
                                pass.set_bind_group(1, &dm.mat_bg, &[]);
                                pass.set_vertex_buffer(0, dm.vb.slice(..));
                                pass.set_vertex_buffer(1, dm.tb.slice(..));
                                draw_run(&mut pass, dm, list, lodc, run, first, &pals, &|ii, lo, hi| !box_outside(&casc_vp[c], insts[ii].xf.as_ref(), lo, hi, false));
                            }
                        }
                    }
                };
                if stale {
                    draw(&mut enc, &layer(&stat_tex), false, &shadow_stat[c], shadow_first[0][c]);
                }
                enc.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo { texture: &stat_tex, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: c as u32 }, aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyTextureInfo { texture: t, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: c as u32 }, aspect: wgpu::TextureAspect::All },
                    wgpu::Extent3d { width: lighting::SHADOW_RES, height: lighting::SHADOW_RES, depth_or_array_layers: 1 },
                );
                if !shadow_dyn[c].is_empty() {
                    draw(&mut enc, &layer(t), true, &shadow_dyn[c], shadow_first[1][c]);
                }
            }
        }
        if let Some(t) = timer {
            enc.write_timestamp(&t.qs, 2);
        }
        // con AO: la prepasada de profundidad va en su propia pasada para calcular el AO (y las sombras de contacto) antes del color
        let split = ao_on && use_pre;
        let mut ao_tex: Option<wgpu::Texture> = None;
        if split {
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("prepasada"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &msaa, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Discard } })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
                    ..Default::default()
                });
                pass.set_bind_group(0, &gbg, &[]);
                for list in [false, true] {
                    pass.set_pipeline(&self.prepass[hdr as usize][list as usize]);
                    pass.set_vertex_buffer(2, ibuf_inst.slice(..));
                    let mut off = 0u32;
                    for run in opaque_runs.chunk_by(|&a, &b| std::ptr::eq(insts[a].model, insts[b].model)) {
                        let first = main_first + off;
                        off += run.len() as u32;
                        for dm in insts[run[0]].model.draws.iter().filter(|x| x.blend == Blend::Opaque && x.list == list) {
                            pass.set_bind_group(1, &dm.mat_bg, &[]);
                            pass.set_vertex_buffer(0, dm.vb.slice(..));
                            pass.set_vertex_buffer(1, dm.tb.slice(..));
                            draw_run(&mut pass, dm, list, 0, run, first, &pals, &|ii, lo, hi| !box_outside(&vp, insts[ii].xf.as_ref(), lo, hi, true));
                        }
                    }
                }
            }
            if let Some(t) = timer {
                enc.write_timestamp(&t.qs, 5);
            }
            ao_tex = Some(self.ao.encode(d, &mut enc, &depth, &self.black, vp, cam.eye, cam.equivalent_fov_y(), (w, h), 1.0, quality & lighting::Q_GTAO != 0, to_sun, quality & lighting::Q_CONTACT != 0));
            if let Some(t) = timer {
                enc.write_timestamp(&t.qs, 4);
            }
        }
        let ao_view = ao_tex.as_ref().map(|t| t.create_view(&Default::default()));
        let gbg = match &ao_view {
            Some(v) => make_gbg(&gbuf, v),
            None => gbg,
        };
        let pfx = {
            let fu = particles::FogU { eye: [cam.eye.x, cam.eye.y, cam.eye.z], fog: globals.fog, fogp: globals.fogp, exp_stage: st.fog, hdr, tonemap: st.tonemap, on: fog_on };
            self.particles.prepare(d, &vp, cam, aspect, hdr, &fu)
        };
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
                    depth_ops: Some(wgpu::Operations { load: if split { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(1.0) }, store: if keep_depth && !split { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard } }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            if st.sky {
                pass.set_pipeline(sky_pipe);
                pass.set_bind_group(0, &gbg, &[]);
                pass.draw(0..3, 0..1);
            }
            // prepasada de profundidad de los opacos (solo con luces: el coste por fragmento es alto)
            if use_pre && !split {
                pass.set_bind_group(0, &gbg, &[]);
                for list in [false, true] {
                    pass.set_pipeline(&self.prepass[hdr as usize][list as usize]);
                    pass.set_vertex_buffer(2, ibuf_inst.slice(..));
                    let mut off = 0u32;
                    for run in opaque_runs.chunk_by(|&a, &b| std::ptr::eq(insts[a].model, insts[b].model)) {
                        let first = main_first + off;
                        off += run.len() as u32;
                        for dm in insts[run[0]].model.draws.iter().filter(|x| x.blend == Blend::Opaque && x.list == list) {
                            pass.set_bind_group(1, &dm.mat_bg, &[]);
                            pass.set_vertex_buffer(0, dm.vb.slice(..));
                            pass.set_vertex_buffer(1, dm.tb.slice(..));
                            draw_run(&mut pass, dm, list, 0, run, first, &pals, &|ii, lo, hi| !box_outside(&vp, insts[ii].xf.as_ref(), lo, hi, true));
                        }
                    }
                }
            }
            pass.set_bind_group(0, &gbg, &[]);
            pass.set_bind_group(3, &sbg, &[]);
            for mode in [Blend::Opaque, Blend::Alpha, Blend::Additive] {
                for list in [false, true] {
                    if use_pre && mode == Blend::Opaque {
                        pass.set_pipeline(&self.opaque_nz[hdr as usize][list as usize]);
                    } else {
                        pass.set_pipeline(&pipes[list as usize * 3 + mode as usize]);
                    }
                    if mode == Blend::Opaque {
                        pass.set_vertex_buffer(2, ibuf_inst.slice(..));
                        let mut off = 0u32;
                        for run in opaque_runs.chunk_by(|&a, &b| std::ptr::eq(insts[a].model, insts[b].model)) {
                            let first = main_first + off;
                            off += run.len() as u32;
                            for dm in insts[run[0]].model.draws.iter().filter(|x| x.blend == mode && x.list == list) {
                                pass.set_bind_group(1, &dm.mat_bg, &[]);
                                pass.set_vertex_buffer(0, dm.vb.slice(..));
                                pass.set_vertex_buffer(1, dm.tb.slice(..));
                                draw_run(&mut pass, dm, list, 0, run, first, &pals, &|ii, lo, hi| !box_outside(&vp, insts[ii].xf.as_ref(), lo, hi, true));
                            }
                        }
                        continue;
                    }
                    pass.set_vertex_buffer(2, ibuf_inst.slice(..));
                    for &ii in order.iter().filter(|&&ii| main_vis[ii]) {
                        for dm in insts[ii].model.draws.iter().filter(|x| x.blend == mode && x.list == list) {
                            pass.set_bind_group(1, &dm.mat_bg, &[]);
                            pass.set_vertex_buffer(0, dm.vb.slice(..));
                            pass.set_vertex_buffer(1, dm.tb.slice(..));
                            draw_run(&mut pass, dm, list, 0, &[ii], single_first + ii as u32, &pals, &|ii, lo, hi| !box_outside(&vp, insts[ii].xf.as_ref(), lo, hi, true));
                        }
                    }
                }
            }
            self.particles.draw(&mut pass, &pfx);
        }
        if let Some(t) = timer {
            enc.write_timestamp(&t.qs, 3);
        }
        if hdr_resolve.is_some() {
            let out = resolve.create_view(&Default::default());
            let mut fx_tex: Option<wgpu::Texture> = None;
            let mut cur_view: Option<wgpu::TextureView> = None;
            let fxp = |vp: Mat4, prev_vp: Mat4, valid: bool| fx::FxParams { vp, prev_vp, eye: cam.eye, size: (w, h), time: self.anim_time.get(), history_valid: valid, ssr_strength: 1.0 };
            if ssr_on {
                let t = self.fx.encode_ssr(d, &mut enc, &rview, &depth, &fxp(vp, vp_clean, false));
                cur_view = Some(t.create_view(&Default::default()));
                fx_tex = Some(t);
            }
            if taa_on {
                let mut hist = self.taa_hist.borrow_mut();
                let src = cur_view.as_ref().unwrap_or(&rview);
                let prev = hist.as_ref().filter(|s| s.size == (w, h));
                let hv = prev.map(|s| s.tex.create_view(&Default::default()));
                let t = self.fx.encode_taa(d, &mut enc, src, &depth, hv.as_ref().unwrap_or(src), &fxp(vp, prev.map_or(vp_clean, |s| s.prev_vp), prev.is_some()));
                cur_view = Some(t.create_view(&Default::default()));
                *hist = Some(fx::TaaState { tex: t.clone(), size: (w, h), prev_vp: vp_clean });
                fx_tex = Some(t);
            } else if quality & lighting::Q_TAA == 0 {
                *self.taa_hist.borrow_mut() = None;
            }
            let _keep = fx_tex;
            self.bloom.encode(d, &mut enc, cur_view.as_ref().unwrap_or(&rview), &self.black, &out, &ex.post, st.tonemap, None, (w, h));
        }
        if let Some(ui) = ex.ui {
            self.ui.encode(d, &self.queue, &mut enc, &resolve.create_view(&Default::default()), ui, (w, h));
        }
        if let Some(ov) = ex.overlay {
            self.overlay.encode(d, &self.queue, &mut enc, &resolve.create_view(&Default::default()), ov, (w, h));
        }
        if let Some(t) = timer {
            enc.write_timestamp(&t.qs, 1);
            enc.resolve_query_set(&t.qs, 0..6, &t.resolve, 0);
            enc.copy_buffer_to_buffer(&t.resolve, 0, &t.read, 0, 48);
        }
        (enc, resolve)
    }

    /// Dibuja varias instancias (cada una con su matriz de modelo) con el entorno `env`.
    /// Opacas primero, luego mezcla alfa de atrás adelante y aditivas. Devuelve RGBA8 (sRGB) de `w`x`h`.
    /// Fija los lotes de partículas que se dibujan en cada fotograma (billboards con profundidad, tras los transparentes).
    /// Persisten hasta [`Renderer::clear_particles`] o una nueva llamada.
    pub fn set_particles(&self, batches: Vec<ParticleBatch>) {
        self.particles.set(batches);
    }
    pub fn clear_particles(&self) {
        self.particles.clear();
    }
    /// Sube una textura RGBA8 (sRGB, `w*h*4` bytes) para partículas; puede ser un atlas.
    pub fn upload_particle_texture(&self, rgba: &[u8], w: u32, h: u32) -> Result<ParticleTexture, String> {
        self.particles.upload_texture(&self.device, &self.queue, rgba, w, h)
    }

    pub fn render_scene(&self, insts: &[Instance], env: &Env, cam: &Camera, w: u32, h: u32) -> Vec<u8> {
        self.render_scene_ex(insts, env, cam, w, h, &Extras::NONE)
    }

    /// Como [`Renderer::render_scene`] con luces dinámicas y postproceso (bloom, gradación).
    pub fn render_scene_ex(&self, insts: &[Instance], env: &Env, cam: &Camera, w: u32, h: u32, ex: &Extras) -> Vec<u8> {
        let d = &self.device;
        let (mut enc, resolve) = self.encode_scene(insts, env, cam, w, h, ex);
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let row = w * 4;
        let padded = row.div_ceil(256) * 256;
        let out = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: (padded * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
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
        if let Some(t) = self.timer.as_ref().filter(|_| self.gpu_timing.get()) {
            let s = t.read.slice(..);
            s.map_async(wgpu::MapMode::Read, |r| r.expect("map_async"));
            d.poll(wgpu::Maintain::Wait);
            let ticks: [u64; 6] = bytemuck::pod_read_unaligned(&s.get_mapped_range()[..48]);
            t.read.unmap();
            let k = self.queue.get_timestamp_period() / 1e6;
            let dt = |a: usize, b: usize| ticks[b].saturating_sub(ticks[a]) as f32 * k;
            self.last_gpu_ms.set(Some(dt(0, 1)));
            let ao_ms = if ticks[4] >= ticks[5] && ticks[5] > 0 { dt(5, 4) } else { 0.0 };
            self.last_pass_ms.set([dt(0, 2), dt(2, 3) - ao_ms, ao_ms, dt(3, 1).max(0.0)]);
        }
        let mut img = Vec::with_capacity((row * h) as usize);
        for r in 0..h as usize {
            img.extend_from_slice(&data[r * padded as usize..r * padded as usize + row as usize]);
        }
        img
    }
}

/// Dibuja una malla entera (o los trozos que `visible` acepte) con las instancias `inst`.
fn draw_mesh<'a>(pass: &mut wgpu::RenderPass<'a>, dm: &'a DrawMesh, list: bool, lod: usize, inst: std::ops::Range<u32>, visible: impl Fn(Vec3, Vec3) -> bool) {
    if dm.chunks.is_empty() {
        if lod > 0 && !dm.lod.is_empty() {
            let l = &dm.lod[(lod - 1).min(dm.lod.len() - 1)];
            pass.set_index_buffer(l.0.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..l.1, 0, inst);
            return;
        }
        pass.set_index_buffer(dm.ib.slice(..), if list { wgpu::IndexFormat::Uint32 } else { wgpu::IndexFormat::Uint16 });
        pass.draw_indexed(0..dm.icount, 0, inst);
        return;
    }
    for c in &dm.chunks {
        if visible(c.lo, c.hi) {
            let (ib, n) = if lod > 0 && !c.lod.is_empty() { let l = &c.lod[(lod - 1).min(c.lod.len() - 1)]; (&l.0, l.1) } else { (&c.ib, c.icount) };
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..n, 0, inst.clone());
        }
    }
}

type Pal = Option<((), wgpu::BindGroup)>;

/// Dibuja una malla para todas las instancias de `run` (mismo modelo; sus matrices están en `first..` del buffer de instancias):
/// un solo dibujo con instancias, salvo mallas partidas en trozos o con paleta propia, que van instancia a instancia.
#[allow(clippy::too_many_arguments)]
fn draw_run<'a>(pass: &mut wgpu::RenderPass<'a>, dm: &'a DrawMesh, list: bool, lod: usize, run: &[usize], first: u32, pals: &'a [Pal], cull: &dyn Fn(usize, Vec3, Vec3) -> bool) {
    if pals[run[0]].is_some() || !dm.chunks.is_empty() {
        for (k, &ii) in run.iter().enumerate() {
            pass.set_bind_group(2, pals[ii].as_ref().map_or(&dm.pal_bg, |p| &p.1), &[]);
            draw_mesh(pass, dm, list, lod, first + k as u32..first + k as u32 + 1, |lo, hi| cull(ii, lo, hi));
        }
    } else {
        pass.set_bind_group(2, &dm.pal_bg, &[]);
        draw_mesh(pass, dm, list, lod, first..first + run.len() as u32, |_, _| true);
    }
}

/// `ENGINE_NO_SHADOW_CACHE=1` apaga la cache de sombras estaticas (para comparar capturas con y sin ella).
fn no_shadow_cache() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("ENGINE_NO_SHADOW_CACHE").is_some())
}

/// Estado persistente del mapa de sombras entre fotogramas.
struct ShadowCache {
    tex: wgpu::Texture,
    /// Solo las instancias estaticas de cada cascada; `tex` = copia de esto + las dinamicas (huesos) de cada fotograma.
    stat: wgpu::Texture,
    key: [Option<u64>; lighting::CASCADES],
    age: [u32; lighting::CASCADES],
}

/// Huella de lo que dibuja una cascada: su matriz, la calidad y, por instancia visible, el modelo y su transformacion.
fn shadow_key(vp: &Mat4, vis: &[usize], insts: &[Instance], quality: u32, lod: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in vp.to_cols_array() {
        f.to_bits().hash(&mut h);
    }
    (quality, lod, vis.len()).hash(&mut h);
    for &ii in vis {
        (insts[ii].model as *const Model as usize).hash(&mut h);
        if let Some(x) = insts[ii].xf {
            for f in x.to_cols_array() {
                f.to_bits().hash(&mut h);
            }
        }
    }
    h.finish()
}

/// ¿Puede la instancia dejar sombra dentro de la cascada `vp` (ortográfica)? Descarta las que quedan fuera en X o Y de la luz.
fn cascade_sees(vp: &Mat4, i: &Instance) -> bool {
    let Some((l, h)) = i.model.caster_aabb else { return false };
    let Some(m) = i.xf else { return true };
    let mut out = [true; 4]; // todas a la izquierda / derecha / abajo / arriba
    for p in lighting::aabb_corners(l, h) {
        let c = vp.project_point3(m.transform_point3(p));
        out[0] &= c.x < -1.05;
        out[1] &= c.x > 1.05;
        out[2] &= c.y < -1.05;
        out[3] &= c.y > 1.05;
    }
    !out.iter().any(|&o| o)
}

/// AABB (mundo) de todos los casters de las instancias; las de paleta propia (huesos) se amplían un 25 %.
fn scene_caster_bounds(insts: &[Instance]) -> Option<(Vec3, Vec3)> {
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for i in insts {
        let Some((l, h)) = i.model.caster_aabb else { continue };
        let (l, h) = if i.xf.is_none() {
            let pad = ((h - l) * 0.25).max(Vec3::splat(0.5));
            (l - pad, h + pad)
        } else {
            (l, h)
        };
        let m = i.xf.unwrap_or(Mat4::IDENTITY);
        for p in lighting::aabb_corners(l, h) {
            let q = m.transform_point3(p);
            lo = lo.min(q);
            hi = hi.max(q);
        }
    }
    (lo.x <= hi.x).then_some((lo, hi))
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

/// AABB de reposo de las mallas que proyectan sombra.
fn caster_bounds(draws: &[DrawMesh]) -> Option<(Vec3, Vec3)> {
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for d in draws.iter().filter(|d| d.casts_shadow) {
        for v in &d.vertices {
            let p = Vec3::from(v.pos);
            if p.is_finite() {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
    }
    (lo.x <= hi.x).then_some((lo, hi))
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
