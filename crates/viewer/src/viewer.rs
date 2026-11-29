//! Contrato de los visores: el trait [`Viewer`], lo que dibujan ([`Frame`]) y el registro por extensión ([`Registry`]).
//!
//! Cada visor (`model`, `map`, `events`) implementa [`Viewer`] en su propio módulo y solo ese módulo se toca para
//! rellenarlo; `lib.rs` y `main.rs` ya los tienen registrados en [`default_registry`] con `Default`.
//! `camera_override` deja a un visor imponer la cámara (vista previa de zonas de cámara, vistas del visor de modelos).
//! El shell (módulo `shell`) se ocupa de la ventana, la cámara, el panel base, la rejilla/ejes y la captura.

use crate::camera::{CameraKind, CameraRequest};
use crate::cli::Cli;
use crate::input::FrameInput;
use crate::panel::Panel;
use glam::Vec3;
use render::debug_draw::DebugDraw;
use render::{assets::Assets, Camera, Env, Instance, Light, Renderer};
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
    /// Cámara inicial propia (p. ej. vista general de un mapa grande con niebla). `None`: la que sale de `camera_kind` + `bounds`.
    fn initial_camera(&self) -> Option<CameraRequest> {
        None
    }
    /// El shell la llama antes de `update` y de `draw` con la cámara actual y el tamaño de la ventana en píxeles
    /// (para seleccionar por clic, medir distancias a la cámara, etc.).
    fn camera_hint(&mut self, _cam: &Camera, _size: (u32, u32)) {}
    /// Petición de mover la cámara (teletransporte). El shell la recoge tras `update` y la aplica; devolverla la consume.
    fn take_camera_request(&mut self) -> Option<CameraRequest> {
        None
    }
    /// Cámara que sustituye a la del shell mientras el visor la pida (vista previa «desde la cámara» de una zona). Con `Some`
    /// el shell no mueve su cámara con la entrada y dibuja con esta; al volver a `None` retoma la suya intacta.
    fn camera_override(&self) -> Option<Camera> {
        None
    }
    /// ¿Hay que rehacer lo que depende de la GPU (modelos, colisión)? El shell lo consulta tras `update` y, si es cierto,
    /// llama a [`Viewer::reload`] (solo en los bucles que tienen el renderizador a mano).
    fn wants_reload(&self) -> bool {
        false
    }
    /// Recarga en caliente con acceso a `&mut Renderer` (en `ctx`) para rehacer modelos y colisión. Por defecto no hace nada.
    fn reload(&mut self, _ctx: &mut LoadCtx) -> Result<(), String> {
        Ok(())
    }
    /// Avanza `dt` segundos con la entrada del fotograma (la cámara ya la mueve el shell).
    fn update(&mut self, dt: f32, input: &FrameInput);
    /// Lo que hay que dibujar ahora. Recibe `&mut self` para poder posar animaciones (paletas) antes de dibujar.
    fn draw(&mut self, r: &Renderer) -> Frame<'_>;
    /// Widgets propios del visor; el shell ya dibujó el título y la sección «Vista».
    fn panel(&mut self, p: &mut Panel);
}

/// Interpreta el valor de `--tab`: un número (desde 0) o un nombre (sin distinguir mayúsculas ni `/`), contra los
/// nombres largos y los cortos del panel. `None` si no vale (el llamador avisa por stderr y deja la pestaña por defecto).
pub fn parse_tab(value: &str, long: &[&str], short: &[&str]) -> Option<usize> {
    let norm = |s: &str| s.trim().to_lowercase().replace('/', "");
    let v = norm(value);
    if let Ok(n) = v.parse::<usize>() {
        return (n < long.len().max(short.len())).then_some(n);
    }
    long.iter().position(|x| norm(x) == v).or_else(|| short.iter().position(|x| norm(x) == v))
}

/// Aplica `--tab` a `tab` con aviso por stderr si no vale.
pub fn apply_tab_flag(cli: &Cli, tab: &mut usize, long: &[&str], short: &[&str]) {
    if let Some(t) = cli.flag("--tab") {
        match parse_tab(&t, long, short) {
            Some(i) => *tab = i,
            None => eprintln!("aviso: --tab {t}: no es una pestaña; use un número 0..{} o uno de: {}", long.len().saturating_sub(1), long.join(", ")),
        }
    }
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
    fn tab_por_nombre_o_numero() {
        let long = ["mundo", "datos", "entidad"];
        let short = ["Mun", "Dat", "Ent"];
        assert_eq!(parse_tab("1", &long, &short), Some(1));
        assert_eq!(parse_tab("ENTIDAD", &long, &short), Some(2));
        assert_eq!(parse_tab("dat", &long, &short), Some(1));
        assert_eq!(parse_tab("3", &long, &short), None);
        assert_eq!(parse_tab("zzz", &long, &short), None);
        assert_eq!(parse_tab("A/B", &["datos", "ab"], &["Datos", "A/B"]), Some(1));
    }
    #[test]
    fn la_ultima_registracion_gana() {
        let mut r = default_registry();
        r.register(&["glb"], || Box::new(crate::map::MapViewer::default()));
        assert_eq!(r.create(Path::new("a.glb")).unwrap().name(), "map");
        assert!(r.extensions().contains(&"dmap".to_string()));
    }
}
