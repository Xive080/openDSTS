//! Cargador glTF 2.0 (.gltf / .glb) puro: devuelve datos en CPU (sin wgpu).
//!
//! Convenciones de salida de [`Gltf::load`] (sin convertir):
//! * Sistema glTF: Y arriba, mano derecha, metros, +Z hacia el frente del modelo.
//! * Matrices `[[f32;4];4]` por columnas: `m[columna][fila]` (traslación en `m[3]`).
//! * Winding antihorario = cara frontal; UV con origen arriba-izquierda (V hacia abajo).
//! * Cuaterniones (x,y,z,w). Solo se usa el juego de UV 0.
//! * Use [`to_engine_space`] con una [`AxisConvention`] para pasar al espacio del motor.

mod convert;
pub mod clip;
mod load;
pub mod math;
pub mod obj;
pub mod skin;

pub use convert::{to_engine_space, AxisConvention};
pub use math::Mat4;

use std::fmt;

/// Errores de carga.
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Json(serde_json::Error),
    /// Archivo malformado o referencias inválidas.
    Invalid(String),
    /// Característica glTF no soportada.
    Unsupported(String),
    /// Fallo al decodificar una imagen.
    Image(String),
}
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "E/S: {e}"),
            Error::Json(e) => write!(f, "JSON: {e}"),
            Error::Invalid(s) => write!(f, "glTF inválido: {s}"),
            Error::Unsupported(s) => write!(f, "no soportado: {s}"),
            Error::Image(s) => write!(f, "imagen: {s}"),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

/// Traslación, rotación (cuaternión xyzw) y escala locales.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trs {
    pub t: [f32; 3],
    pub r: [f32; 4],
    pub s: [f32; 3],
}

/// Nodo de la jerarquía; `world` ya está acumulado desde la raíz.
#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    /// TRS local original (None si el nodo usaba `matrix`).
    pub trs: Option<Trs>,
    pub local: Mat4,
    pub world: Mat4,
    /// Campo `extras` del nodo (p. ej. propiedades personalizadas de Blender).
    pub extras: Option<serde_json::Value>,
}

/// Primitiva triangulada. Los campos opcionales quedan vacíos si no existen.
#[derive(Debug, Clone, Default)]
pub struct Primitive {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// xyz + w (signo de la bitangente). Vacío si el archivo no los trae.
    pub tangents: Vec<[f32; 4]>,
    pub uv0: Vec<[f32; 2]>,
    /// RGBA 0..1 (COLOR_0 vec3 recibe alfa 1).
    pub colors: Vec<[f32; 4]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub material: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub name: String,
    pub primitives: Vec<Primitive>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlphaMode {
    Opaque,
    Mask,
    Blend,
}

/// Material PBR metálico-rugoso. Las texturas son índices a `Scene::images`.
/// `emissive_factor` ya incluye `KHR_materials_emissive_strength`.
#[derive(Debug, Clone)]
pub struct Material {
    pub name: String,
    pub base_color_factor: [f32; 4],
    pub base_color_tex: Option<usize>,
    pub metallic: f32,
    pub roughness: f32,
    /// G = rugosidad, B = metálico.
    pub metallic_roughness_tex: Option<usize>,
    pub normal_tex: Option<usize>,
    pub normal_scale: f32,
    pub occlusion_tex: Option<usize>,
    pub emissive_factor: [f32; 3],
    pub emissive_tex: Option<usize>,
    pub alpha_mode: AlphaMode,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
}

impl Default for Material {
    fn default() -> Self {
        Material {
            name: String::new(),
            base_color_factor: [1.0; 4],
            base_color_tex: None,
            metallic: 1.0,
            roughness: 1.0,
            metallic_roughness_tex: None,
            normal_tex: None,
            normal_scale: 1.0,
            occlusion_tex: None,
            emissive_factor: [0.0; 3],
            emissive_tex: None,
            alpha_mode: AlphaMode::Opaque,
            alpha_cutoff: 0.5,
            double_sided: false,
        }
    }
}

/// Imagen decodificada a RGBA8.
#[derive(Debug, Clone)]
pub struct Image {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
    /// true si se usa como color (base color / emisivo): subir como sRGB.
    pub srgb: bool,
}

#[derive(Debug, Clone)]
pub struct Skin {
    pub name: String,
    /// Índices de nodo de las juntas.
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<Mat4>,
    pub skeleton: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelPath {
    Translation,
    Rotation,
    Scale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    Linear,
    Step,
    /// CUBICSPLINE de glTF: `values` tiene 3 entradas por clave `[tangente_entrada, valor, tangente_salida]`.
    CubicSpline,
}

/// Canal de animación: `values[i]` es xyz0 (traslación/escala) o xyzw (rotación).
#[derive(Debug, Clone)]
pub struct Channel {
    pub node: usize,
    pub path: ChannelPath,
    pub interpolation: Interpolation,
    pub times: Vec<f32>,
    pub values: Vec<[f32; 4]>,
}

#[derive(Debug, Clone, Default)]
pub struct Animation {
    pub name: String,
    pub duration: f32,
    pub channels: Vec<Channel>,
}

/// Escena completa cargada.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub nodes: Vec<Node>,
    /// Nodos raíz de la escena por defecto.
    pub roots: Vec<usize>,
    pub meshes: Vec<Mesh>,
    pub materials: Vec<Material>,
    pub images: Vec<Image>,
    pub skins: Vec<Skin>,
    pub animations: Vec<Animation>,
    /// true si las matrices fueron transpuestas por [`to_engine_space`].
    pub matrices_transposed: bool,
}

/// Punto de entrada del cargador.
pub struct Gltf;

impl Gltf {
    /// Carga un `.glb` o `.gltf` (buffers externos o data-URI).
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Scene> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)?;
        load::parse(&bytes, path.parent())
    }

    /// Carga desde memoria; `base_dir` resuelve URIs relativas de `.gltf`.
    pub fn from_slice(bytes: &[u8], base_dir: Option<&std::path::Path>) -> Result<Scene> {
        load::parse(bytes, base_dir)
    }
}
