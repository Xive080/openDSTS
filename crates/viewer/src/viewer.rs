//! Contrato de los visores: el trait [`Viewer`], lo que dibujan ([`Frame`]) y el registro por extensión ([`Registry`]).
//!
//! Cada visor (`model`, `map`, `events`) implementa [`Viewer`] en su propio módulo y solo ese módulo se toca para
//! rellenarlo; `lib.rs` y `main.rs` ya los tienen registrados en [`default_registry`] con `Default`.
//! El shell (módulo `shell`) se ocupa de la ventana, la cámara, el panel base, la rejilla/ejes y la captura.

use crate::camera::CameraKind;
use crate::cli::Cli;
use crate::input::FrameInput;
use crate::panel::Panel;
use glam::Vec3;
use render::debug_draw::DebugDraw;
use render::{assets::Assets, Env, Instance, Light, Renderer};
use std::path::Path;

/// Recursos para cargar: renderizador (para subir mallas) y acceso a datos de juego (vacío si no hay `--gamedata`).
pub struct LoadCtx<'a> {
    pub renderer: &'a mut Renderer,
    pub assets: Assets,
    pub cli: &'a Cli,
}

/// Texto anclado a un punto 3D; el shell lo proyecta a pantalla y lo dibuja con el crate `ui`.
#[derive(Debug, Clone, PartialEq)]
pub struct Label3d {
    pub pos: Vec3,
    pub text: String,
    pub color: [f32; 4],
}

/// Lo que un visor pide dibujar en un fotograma. Las instancias prestan modelos del visor.
pub struct Frame<'a> {
    pub instances: Vec<Instance<'a>>,
    pub lights: Vec<Light>,
    pub env: Env,
    /// Líneas de depuración propias (cajas, flechas, ...); el shell añade rejilla y ejes aparte.
    pub debug: DebugDraw,
    pub labels: Vec<Label3d>,
}

impl Frame<'_> {
    /// Fotograma sin nada (visores aún vacíos).
    pub fn empty() -> Frame<'static> {
        Frame { instances: Vec::new(), lights: Vec::new(), env: Env::default(), debug: DebugDraw::new(), labels: Vec::new() }
    }
}

/// Un visor concreto.
pub trait Viewer {
    /// Nombre corto que sale en el título del panel.
    fn name(&self) -> &'static str;
    /// Cámara con la que arranca (orbital para modelos, libre para mapas). Tab alterna después.
    fn camera_kind(&self) -> CameraKind {
        CameraKind::Orbit
    }
    /// AABB de lo cargado (para encuadrar con F y dimensionar la rejilla); `None` si está vacío.
    fn bounds(&self) -> Option<(Vec3, Vec3)> {
        None
    }
    /// Carga el fichero. Un error se muestra y termina el programa con código 1.
    fn load(&mut self, ctx: &mut LoadCtx, path: &Path) -> Result<(), String>;
    /// Avanza `dt` segundos con la entrada del fotograma (la cámara ya la mueve el shell).
    fn update(&mut self, dt: f32, input: &FrameInput);
    /// Lo que hay que dibujar ahora. Recibe `&mut self` para poder posar animaciones (paletas) antes de dibujar.
    fn draw(&mut self, r: &Renderer) -> Frame<'_>;
    /// Widgets propios del visor; el shell ya dibujó el título y la sección «Vista».
    fn panel(&mut self, p: &mut Panel);
}

/// Fábrica de un visor.
pub type Factory = fn() -> Box<dyn Viewer>;

/// Registro de visores por extensión (sin distinguir mayúsculas).
#[derive(Default)]
pub struct Registry {
    entries: Vec<(Vec<String>, Factory)>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }
    /// Registra `exts` (sin punto). La última registración de una extensión gana.
    pub fn register(&mut self, exts: &[&str], f: Factory) {
        self.entries.push((exts.iter().map(|e| e.to_ascii_lowercase()).collect(), f));
    }
    pub fn extensions(&self) -> Vec<String> {
        self.entries.iter().flat_map(|(e, _)| e.iter().cloned()).collect()
    }
    /// Visor para la extensión del fichero.
    pub fn create(&self, path: &Path) -> Result<Box<dyn Viewer>, String> {
        let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).ok_or_else(|| format!("{}: sin extensión; admitidas: {}", path.display(), self.extensions().join(", ")))?;
        self.entries.iter().rev().find(|(e, _)| e.contains(&ext)).map(|(_, f)| f()).ok_or_else(|| format!("{}: extensión `.{ext}` sin visor; admitidas: {}", path.display(), self.extensions().join(", ")))
    }
}

/// Registro con los visores del motor: modelos (`glb gltf obj`), mapas (`dmap`) y guiones (`ev`).
pub fn default_registry() -> Registry {
    let mut r = Registry::new();
    r.register(&["glb", "gltf", "obj"], || Box::new(crate::model::ModelViewer::default()));
    r.register(&["dmap"], || Box::new(crate::map::MapViewer::default()));
    r.register(&["ev"], || Box::new(crate::events::EventsViewer::default()));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registro_por_extension_sin_mayusculas() {
        let r = default_registry();
        for (f, name) in [("a.glb", "model"), ("a.GLTF", "model"), ("x/y.obj", "model"), ("m.dmap", "map"), ("g.EV", "events")] {
            assert_eq!(r.create(Path::new(f)).unwrap().name(), name, "{f}");
        }
    }
    #[test]
    fn extension_desconocida_o_ausente_da_error_claro() {
        let r = default_registry();
        let e = |p: &str| r.create(Path::new(p)).err().unwrap();
        assert!(e("a.xyz").contains(".xyz") && e("a.xyz").contains("glb"));
        assert!(e("sin_ext").contains("sin extensión"));
    }
    #[test]
    fn la_ultima_registracion_gana() {
        let mut r = default_registry();
        r.register(&["glb"], || Box::new(crate::map::MapViewer::default()));
        assert_eq!(r.create(Path::new("a.glb")).unwrap().name(), "map");
        assert!(r.extensions().contains(&"dmap".to_string()));
    }
}
