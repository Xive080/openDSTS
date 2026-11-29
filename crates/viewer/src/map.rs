//! Visor de mapas `.dmap`: carga el mapa con `render::map`, lo muestra con cámara libre y superpone capas de datos.
//!
//! * Capas conmutables (pestañas «Mundo» y «Datos» del panel): modelos, terreno, agua, niebla, cielo y luces dinámicas;
//!   colisiones (aristas de las mallas estáticas en verde y de las instancias en cian), luces (esfera de alcance, cono de
//!   foco), triggers (cajas orientadas con `nombre -> evento`), spawns (flecha de orientación), emisores de sonido
//!   (`prop sound`, radios mínimo y máximo), etiquetas de entidades y props (ejes).
//! * Selección (pestaña «Entidad»): lista de entidades y spawns; muestra nombre, tipo, transform y props; marca los puntos
//!   A y B para medir distancias y teletransporta el jugador a la selección.
//! * Jugador (pestaña «Jugador»): cápsula del controlador de `collide` que cae y camina con las flechas (espacio salta);
//!   muestra suelo, normal y altura; registra caídas al vacío y busca huecos con rayos en cuadrícula.
//! * Informe (pestaña «Informe»): validación del mapa (ver [`check`]), también con `--report fichero.txt`.
//! * Selección por clic: un clic (sin arrastrar) en la escena lanza un rayo desde la cámara (ver [`pick`]) contra formas
//!   proxy de entidades, triggers, luces, spawns, props y emisores (cajas orientadas para triggers, colliders y
//!   `proc:box`; esferas para el resto, engrosadas a ~8 px para poder pinchar lo pequeño). Gana lo más cercano, con
//!   prioridad para lo que no es `custom` (así un suelo no tapa lo que hay encima). La selección se resalta en blanco
//!   (forma proxy, cruz y nombre) y el panel salta a «Entidad» con sus propiedades. En esa pestaña, Intro o doble clic
//!   en la lista (y «Camara aqui») teletransporta la cámara a la entidad con encuadre según su tamaño; «Spawn
//!   siguiente» recorre los spawns y se coloca detrás de cada uno mirando donde mira.
//! * Edición básica: la entidad seleccionada (sin padre) se mueve y gira con los botones del panel o arrastrando las
//!   puntas de los ejes del gizmo; hay deshacer. «Guardar» escribe el `.dmap` con la forma canónica de `world`
//!   ([`World`]'s `Display`) solo si el fichero no tiene comentarios (la forma canónica los perdería) y la ida y vuelta
//!   `parse(display(w)) == w` es exacta; antes deja una copia `.bak`. Si no, el panel explica por qué no guarda.
//! * Recarga en caliente: se vigila la fecha del `.dmap`; al cambiar se vuelve a leer y se rehacen las capas de datos
//!   y, con `reload` (que recibe el renderizador), los modelos, el terreno, las luces glTF y las mallas de colisión.
//!   La cámara y la selección (por nombre) se conservan.
//!
//! * Zonas de cámara (pestaña «Camaras», capa `cameras`; formato y comprobaciones en [`cam`]): cada entidad con
//!   `prop camera ...` se dibuja como tronco de visión (o caja si es ortográfica), flecha de mirada, caja del trigger
//!   y etiqueta `nombre [modo] prio N` (la seleccionada en naranja). «Ver desde la camara» (o `--cam-view`) hace una
//!   transición `camera::CameraRig` desde la vista actual hasta el modo de la zona con su `camera_blend`; se sale con
//!   Esc o con el botón y la cámara libre queda intacta. El panel lista las zonas con sus propiedades y avisos
//!   (sin modo, modo desconocido, props mal escritas, solape con la misma prioridad, cámara dentro de una pared por
//!   raycast). Los avisos también van a «Informe» y `--report` añade la sección «Zonas de camara».
//!
//! Banderas (detrás del mapa): `--cam-zone NOMBRE`, `--cam-view NOMBRE`, `--report F.txt`, `--tab mundo|datos|entidad|jugador|informe|camaras` (o su número desde 0), `--select NOMBRE`,
//! `--hide capa,capa` (models terrain water fog sky light collision lights triggers spawns sound labels props cameras),
//! `--measure A,B`, `--player [NOMBRE|x,y,z]`, `--find-gaps [PASO]`.
//! El jugador (cápsula) se mueve con las flechas relativas a la cámara (arriba = hacia donde mira) y salta con espacio;
//! el espacio ya no mueve la cámara libre (E/Q suben y bajan; Ctrl también baja).

#[path = "map_cam.rs"]
pub mod cam;
#[path = "map_check.rs"]
pub mod check;
#[path = "map_pick.rs"]
pub mod pick;

use crate::camera::CameraKind;
use crate::input::FrameInput;
use crate::panel::{strip_accents, ListEvent, ListState, Panel};
use crate::viewer::{Frame, Label3d, LoadCtx, Viewer};
use check::{CheckInput, Gap, Issue, Sev};
use collide::{CollisionWorld, Controller, InstancedColliders, TriMesh, TriSource};
use glam::{Mat4, Quat, Vec3};
use render::debug_draw::{DebugDraw, BLUE, GRAY, GREEN, RED, WHITE, YELLOW};
use render::map::MapScene;
use render::{Instance, Light, Renderer};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use world::math::Vec3 as MV;
use world::{Entity, Kind, Shape, World};

const TABS: [&str; 6] = ["Mundo", "Datos", "Entidad", "Jugador", "Informe", "Camaras"];
/// Rótulos cortos del panel (seis pestañas no caben con los nombres largos); `--tab` acepta ambos.
const TABS_SHORT: [&str; 6] = ["Mun", "Dat", "Ent", "Jug", "Inf", "Cam"];
/// Nombres de capa para `--hide`.
#[cfg(test)]
const LAYER_NAMES: [&str; 14] = ["models", "terrain", "water", "fog", "sky", "light", "collision", "lights", "triggers", "spawns", "sound", "labels", "props", "cameras"];
/// Tope de triángulos dibujados como aristas por cada tipo de colisión.
/// Caracteres que caben en una línea del panel.
const DIM_W: usize = 17;
/// Filas visibles de la lista de entidades.
const ROWS: usize = 10;
const WIRE_CAP: usize = 3000;
const CYAN: [f32; 4] = [0.2, 0.9, 0.95, 1.0];
const ORANGE: [f32; 4] = [1.0, 0.55, 0.1, 1.0];

fn g(v: MV) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}
fn m(v: Vec3) -> MV {
    MV::new(v.x, v.y, v.z)
}
fn gm(x: &world::math::Mat4) -> Mat4 {
    Mat4::from_cols_array(&x.0)
}

/// Capas visibles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layers {
    pub models: bool,
    pub terrain: bool,
    pub water: bool,
    pub fog: bool,
    pub sky: bool,
    pub light: bool,
    pub collision: bool,
    pub lights: bool,
    pub triggers: bool,
    pub spawns: bool,
    pub sound: bool,
    pub labels: bool,
    pub props: bool,
    /// Zonas de cámara (tronco de visión, flecha de mirada y etiqueta).
    pub cameras: bool,
}
impl Default for Layers {
    fn default() -> Self {
        Layers { models: true, terrain: true, water: true, fog: true, sky: true, light: true, collision: false, lights: false, triggers: false, spawns: false, sound: false, labels: false, props: false, cameras: false }
    }
}
impl Layers {
    /// Capa por nombre de `--hide` / `--show`.
    fn slot(&mut self, name: &str) -> Option<&mut bool> {
        Some(match name {
            "models" => &mut self.models,
            "terrain" => &mut self.terrain,
            "water" => &mut self.water,
            "fog" => &mut self.fog,
            "sky" => &mut self.sky,
            "light" => &mut self.light,
            "collision" => &mut self.collision,
            "lights" => &mut self.lights,
            "triggers" => &mut self.triggers,
            "spawns" => &mut self.spawns,
            "sound" => &mut self.sound,
            "labels" => &mut self.labels,
            "props" => &mut self.props,
            "cameras" => &mut self.cameras,
            _ => return None,
        })
    }
}

/// Elemento de la lista de selección: una entidad del mapa o un spawn que solo existe en el glTF.
#[derive(Debug, Clone)]
struct Item {
    name: String,
    tag: String,
    pos: Vec3,
    /// Índice en `World::entities` (None = spawn de un nodo glTF).
    ent: Option<usize>,
}

struct Trig {
    name: String,
    event: String,
    center: Vec3,
    half: Vec3,
    rot: Quat,
}
impl Trig {
    fn contains(&self, p: Vec3) -> bool {
        let l = self.rot.inverse() * (p - self.center);
        l.x.abs() <= self.half.x && l.y.abs() <= self.half.y && l.z.abs() <= self.half.z
    }
}

struct Emitter {
    name: String,
    pos: Vec3,
    sound: String,
    min: f32,
    max: f32,
}

/// Todo lo que se deriva del `World` y por tanto se rehace en la recarga en caliente.
#[derive(Default)]
struct Derived {
    items: Vec<Item>,
    lights: Vec<Light>,
    light_names: Vec<String>,
    triggers: Vec<Trig>,
    spawns: Vec<(String, Vec3, f32)>,
    emitters: Vec<Emitter>,
    props: Vec<(String, Mat4)>,
    zones: Vec<cam::Zone>,
}

/// Vista previa «desde la cámara» de una zona: un `CameraRig` que viaja desde la vista actual al modo de la zona.
struct Preview {
    rig: engine_camera::CameraRig,
    zone: usize,
}

struct Player {
    c: Controller,
    acc: f32,
    start: Vec3,
}

/// Visor de mapas.
#[derive(Default)]
pub struct MapViewer {
    path: PathBuf,
    base: PathBuf,
    mtime: Option<SystemTime>,
    poll: f32,
    time: f32,
    world: World,
    scene: Option<MapScene>,
    col: Option<CollisionWorld>,
    col_tris: usize,
    col_models: usize,
    has_gamedata: bool,
    reloads: u32,
    /// El mapa cambió en disco y falta rehacer la geometría (lo hace `reload`, que tiene el renderizador).
    geom_dirty: bool,
    cam_hint: Option<(render::Camera, (u32, u32))>,
    cam_req: Option<crate::camera::CameraRequest>,
    reload_msg: String,
    lights_from_world: bool,
    d: Derived,
    static_lines: Vec<(Vec3, Vec3)>,
    inst_lines: Vec<(Vec3, Vec3)>,
    bounds: Option<(Vec3, Vec3)>,
    layers: Layers,
    tab: usize,
    list: ListState,
    selected: Option<usize>,
    a: Option<Vec3>,
    b: Option<Vec3>,
    player: Option<Player>,
    falls: Vec<Vec3>,
    gaps: Vec<Gap>,
    gap_list: ListState,
    gap_step: f32,
    issues: Vec<Issue>,
    issue_list: ListState,
    /// Clic pendiente de resolver: (x, y, píxeles arrastrados). Se resuelve al soltar el botón.
    press: Option<(f32, f32, f32)>,
    /// Texto del buscador de la lista de entidades y los índices de `d.items` que lo cumplen.
    filter: String,
    shown: Vec<usize>,
    /// Paso (m) de los botones de mover y grados de los de girar.
    edit_step: f32,
    rot_step: f32,
    /// Cambios deshacibles: (índice de entidad, posición, rotación) anteriores.
    undo: Vec<(usize, MV, world::math::Quat)>,
    /// Hay cambios sin guardar en memoria.
    edited: bool,
    /// Ya se hizo la copia `.bak` numerada de esta sesión.
    backup_done: bool,
    /// Por qué no se puede guardar (calculado al leer el fichero); `None` = se puede.
    save_block: Option<String>,
    save_msg: String,
    spawn_i: usize,
    /// Poses estables de las zonas de cámara (misma posición que `d.zones`); se rehacen al validar.
    zone_poses: Vec<Option<engine_camera::CameraPose>>,
    cam_issues: Vec<Issue>,
    zone_sel: usize,
    zone_list: ListState,
    preview: Option<Preview>,
    /// Zona (por nombre) cuya vista previa pide `--cam-view`; se arranca en el primer `update` con cámara conocida.
    pending_preview: Option<String>,
}

fn entity_mat(w: &World, e: &Entity, scene: Option<&MapScene>) -> Mat4 {
    let mut x = gm(&w.world_matrix(&e.name).unwrap_or(e.local_matrix()));
    if e.prop("snap") == Some("ground") {
        if let Some(s) = scene {
            x.w_axis.y = s.ground(x.w_axis.x, x.w_axis.z);
        }
    }
    x
}

fn derive(w: &World, scene: Option<&MapScene>, from_world_lights: bool) -> Derived {
    let mut d = Derived::default();
    for (i, e) in w.entities.iter().enumerate() {
        let x = entity_mat(w, e, scene);
        let pos = x.w_axis.truncate();
        d.items.push(Item { name: e.name.clone(), tag: e.kind.tag().into(), pos, ent: Some(i) });
        match &e.kind {
            Kind::Light { kind, color, intensity, radius, angle } => {
                let col = g(*color);
                d.light_names.push(e.name.clone());
                d.lights.push(match kind {
                    world::LightKind::Point => Light::point(pos, col, *intensity, *radius),
                    world::LightKind::Spot => {
                        let v: Vec<f32> = e.prop("dir").unwrap_or("").split_whitespace().filter_map(|s| s.parse().ok()).collect();
                        let dir = if v.len() == 3 { Vec3::new(v[0], v[1], v[2]) } else { x.transform_vector3(-Vec3::Z) };
                        let inner = e.prop_f32("inner").unwrap_or(angle * 0.75);
                        Light::spot(pos, dir, col, *intensity, *radius, inner, *angle)
                    }
                });
            }
            Kind::Spawn => {
                let f = x.transform_vector3(Vec3::Z);
                d.spawns.push((e.name.clone(), pos, f.x.atan2(f.z)));
            }
            Kind::Trigger { half, event } => {
                let (s, q, t) = x.to_scale_rotation_translation();
                d.triggers.push(Trig { name: e.name.clone(), event: event.clone(), center: t, half: g(*half) * s, rot: q });
            }
            Kind::Model { .. } | Kind::Custom { .. } => d.props.push((e.name.clone(), x)),
            Kind::Collider(_) => {}
        }
        let resolve = |n: &str| w.entities.iter().find(|o| o.name == n).map(|o| entity_mat(w, o, scene).w_axis.truncate());
        d.zones.extend(cam::Zone::from_entity(e, &x, &resolve));
        if let Some(s) = e.prop("sound") {
            d.emitters.push(Emitter { name: e.name.clone(), pos, sound: s.to_string(), min: e.prop_f32("sound_min").unwrap_or(1.0).max(0.0), max: e.prop_f32("sound_max").unwrap_or(50.0) });
        }
    }
    if let Some(s) = scene {
        for sp in &s.spawns {
            if !d.spawns.iter().any(|x| x.0 == sp.name) {
                d.items.push(Item { name: sp.name.clone(), tag: "spawn(gltf)".into(), pos: sp.pos, ent: None });
                d.spawns.push((sp.name.clone(), sp.pos, sp.yaw));
            }
        }
        if !from_world_lights {
            // las luces de los nodos glTF solo existen en la escena cargada
            d.lights = s.lights.clone();
        }
    }
    d
}

/// Aristas (máx. `cap` triángulos, a saltos regulares) de una lista de triángulos en mundo.
fn wire_edges(tris: impl Iterator<Item = [Vec3; 3]>, total: usize, cap: usize, out: &mut Vec<(Vec3, Vec3)>) {
    let stride = (total / cap.max(1)).max(1);
    for (i, t) in tris.enumerate() {
        if i % stride == 0 {
            out.push((t[0], t[1]));
            out.push((t[1], t[2]));
            out.push((t[2], t[0]));
        }
    }
}

fn trunc(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}...", s.chars().take(n.saturating_sub(3)).collect::<String>()) }
}

/// Parte `s` en líneas de a lo sumo `n` caracteres, cortando por palabras (una palabra más larga se trocea).
fn wrap(s: &str, n: usize) -> Vec<String> {
    let n = n.max(1);
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for w in s.split_whitespace() {
        let mut w: Vec<char> = w.chars().collect();
        while w.len() > n {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push(w.drain(..n).collect());
        }
        let w: String = w.into_iter().collect();
        if !cur.is_empty() && cur.chars().count() + 1 + w.chars().count() > n {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur += &w;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn fmt1(v: Vec3) -> String {
    format!("{:.1} {:.1} {:.1}", v.x, v.y, v.z)
}

fn fmt3(v: Vec3) -> String {
    format!("{:.2} {:.2} {:.2}", v.x, v.y, v.z)
}

/// Líneas de descripción de una entidad (nombre, tipo, transform, datos del tipo y props).
fn describe(w: &World, it: &Item) -> Vec<String> {
    let mut o = vec![format!("{} [{}]", it.name, it.tag), format!("pos {}", fmt1(it.pos))];
    let Some(e) = it.ent.and_then(|i| w.entities.get(i)) else {
        o.push("(nodo glTF; sin entidad en el .dmap)".into());
        return o;
    };
    if let Some(p) = &e.parent {
        o.push(format!("padre {p}"));
    }
    let f = e.rot.rotate(MV::new(0.0, 0.0, 1.0));
    o.push(format!("yaw {:.1} grados", f.x.atan2(f.z).to_degrees()));
    o.push(format!("escala {}", fmt1(g(e.scale))));
    match &e.kind {
        Kind::Model { path } => o.push(format!("modelo {path}")),
        Kind::Light { kind, color, intensity, radius, angle } => {
            o.push(format!("luz {kind:?} color {} i {intensity} radio {radius}{}", fmt3(g(*color)), if matches!(kind, world::LightKind::Spot) { format!(" ang {angle}") } else { String::new() }))
        }
        Kind::Trigger { half, event } => o.push(format!("mitad {} evento '{}'", fmt3(g(*half)), event)),
        Kind::Collider(Shape::Box(h)) => o.push(format!("collider caja {}", fmt3(g(*h)))),
        Kind::Collider(Shape::Sphere(r)) => o.push(format!("collider esfera r {r}")),
        Kind::Collider(Shape::Mesh(p)) => o.push(format!("collider malla {p}")),
        Kind::Custom { tag } => o.push(format!("custom {tag}")),
        Kind::Spawn => {}
    }
    for (k, v) in e.props.iter().take(5) {
        o.push(format!("prop {k} = {v}"));
    }
    if e.props.len() > 5 {
        o.push(format!("(+{} props mas)", e.props.len() - 5));
    }
    o
}

impl MapViewer {
    /// Lee y parsea el mapa sin GPU (sin modelos ni colisión de mallas). Lo usan las pruebas y `load`.
    pub fn open_data(path: &Path) -> Result<MapViewer, String> {
        let mut v = MapViewer::default();
        v.layers = Layers::default();
        v.gap_step = 2.0;
        v.edit_step = 0.5;
        v.rot_step = 15.0;
        v.path = path.to_path_buf();
        v.base = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        v.world = World::parse(&src).map_err(|e| e.to_string())?;
        v.mtime = std::fs::metadata(path).and_then(|x| x.modified()).ok();
        v.save_block = Self::save_blocker(&src);
        v.d = derive(&v.world, None, true);
        v.refilter();
        v.refresh_bounds();
        v.revalidate();
        Ok(v)
    }

    fn refresh_bounds(&mut self) {
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        let mut any = false;
        let mut add = |p: Vec3| {
            lo = lo.min(p);
            hi = hi.max(p);
            any = true;
        };
        for it in &self.d.items {
            add(it.pos);
        }
        for (a, b) in self.static_lines.iter().chain(self.inst_lines.iter()) {
            add(*a);
            add(*b);
        }
        if let Some(c) = &self.col {
            if !c.statics.is_empty() {
                let b = c.statics.bounds();
                add(g(b.min));
                add(g(b.max));
            }
        }
        self.bounds = any.then(|| {
            let pad = Vec3::splat(1.0);
            (lo - pad, hi + pad)
        });
    }

    fn revalidate(&mut self) {
        let spawns: Vec<(String, MV)> = self.d.spawns.iter().map(|(n, p, _)| (n.clone(), m(*p))).collect();
        let warnings: Vec<String> = self.scene.as_ref().map(|s| s.warnings.clone()).unwrap_or_default();
        let col = self.col.as_ref().map(|c| c as &dyn TriSource);
        self.cam_issues = cam::check(&self.d.zones, col);
        self.zone_poses = self.d.zones.iter().map(|z| match col {
            Some(c) => z.pose(&cam::MapCollider(c)),
            None => z.pose(&engine_camera::NoCollider),
        }).collect();
        self.issues = check::validate(&CheckInput {
            world: &self.world,
            base: &self.base,
            has_gamedata: self.has_gamedata,
            col: self.col.as_ref().map(|c| c as &dyn TriSource),
            col_tris: self.col_tris,
            col_models: self.col_models,
            warnings: &warnings,
            spawns: &spawns,
        });
        self.issues.extend(self.cam_issues.iter().cloned());
        self.issues.sort_by_key(|i| i.sev);
    }

    /// Texto del informe de validación.
    pub fn report_text(&self) -> String {
        format!("{}\n{}", check::report(&self.world.name, &self.issues), cam::report_section(&self.d.zones))
    }

    /// Zonas de cámara del mapa.
    pub fn zones(&self) -> &[cam::Zone] {
        &self.d.zones
    }

    /// ¿Hay una vista previa «desde la cámara» en marcha? Devuelve el nombre de la zona.
    pub fn previewing(&self) -> Option<&str> {
        self.preview.as_ref().and_then(|p| self.d.zones.get(p.zone)).map(|z| z.name.as_str())
    }

    /// Empieza la vista previa de la zona `i`: transición suave (o corte con `camera_blend 0`) desde la vista actual.
    pub fn start_preview(&mut self, i: usize) -> Result<(), String> {
        let z = self.d.zones.get(i).ok_or("no hay esa zona")?;
        let mode = z.build_mode().ok_or_else(|| format!("la zona `{}` no tiene un modo de camara valido", z.name))?;
        let spec = if z.blend <= 0.0 { engine_camera::TransitionSpec::cut() } else { engine_camera::TransitionSpec::smooth(z.blend) };
        let from = self.cam_hint.map(|c| c.0).unwrap_or(render::Camera::frame(Vec3::splat(-5.0), Vec3::splat(5.0), 0.6, 0.4));
        let mut start = engine_camera::FixedZone::new(from.eye, from.target, from.fov_y);
        start.near = from.near;
        start.far = from.far;
        let mut rig = engine_camera::CameraRig::new(Box::new(start));
        let ctx = engine_camera::CameraCtx::at(z.feet(), &engine_camera::NoCollider);
        rig.update(&ctx, 0.0);
        rig.request(mode, spec);
        self.zone_sel = i;
        self.preview = Some(Preview { rig, zone: i });
        Ok(())
    }

    /// Termina la vista previa (la cámara del visor no se movió).
    pub fn stop_preview(&mut self) {
        self.preview = None;
    }

    /// Avanza la vista previa `dt` s con el jugador del visor (si lo hay) o un objetivo quieto en el suelo de la zona.
    fn step_preview(&mut self, dt: f32) {
        let Some(pv) = &mut self.preview else { return };
        let Some(z) = self.d.zones.get(pv.zone) else {
            self.preview = None;
            return;
        };
        let feet = self.player.as_ref().map_or_else(|| z.feet(), |p| g(p.c.pos));
        let none = engine_camera::NoCollider;
        let mapc = self.col.as_ref().map(|c| cam::MapCollider(c as &dyn TriSource));
        let collider: &dyn engine_camera::CameraCollider = match &mapc {
            Some(c) => c,
            None => &none,
        };
        let mut ctx = engine_camera::CameraCtx::at(feet, collider);
        ctx.time = self.time;
        pv.rig.update(&ctx, dt);
    }

    /// Hallazgos actuales.
    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }

    /// ¿Cambió el fichero? Si sí, lo relee y rehace las capas de datos. Devuelve true si recargó.
    pub fn check_reload(&mut self) -> bool {
        let now = std::fs::metadata(&self.path).and_then(|x| x.modified()).ok();
        if now.is_none() || now == self.mtime {
            return false;
        }
        self.mtime = now;
        let src = match std::fs::read_to_string(&self.path) {
            Ok(s) => s,
            Err(e) => {
                self.reload_msg = format!("recarga fallida: {e}");
                return false;
            }
        };
        match World::parse(&src) {
            Ok(w) => {
                let sel = self.selected_name();
                self.world = w;
                self.save_block = Self::save_blocker(&src);
                self.undo.clear();
                self.edited = false;
                self.lights_from_world = true;
                self.d = derive(&self.world, self.scene.as_ref(), true);
                self.reselect(sel);
                self.refresh_bounds();
                self.revalidate();
                self.reloads += 1;
                self.geom_dirty = true;
                self.reload_msg = format!("recargado ({} veces); geometria pendiente", self.reloads);
                true
            }
            Err(e) => {
                self.reload_msg = format!("recarga fallida (se conserva el mapa anterior): {e}");
                false
            }
        }
    }

    /// Rehace todo lo que depende de la GPU y de la colisión (modelos, terreno, luces glTF, mallas de colisión) desde `self.world`.
    fn build_geometry(&mut self, ctx: &mut LoadCtx) {
        self.static_lines.clear();
        self.inst_lines.clear();
        let scene = render::map::load_map(ctx.renderer, &mut ctx.assets, &self.world, &self.base);
        // colisión como en la app: estáticos + modelos instanciados
        let cp: Vec<MV> = scene.col_positions.iter().map(|p| MV::new(p[0], p[1], p[2])).collect();
        let statics = TriMesh::new(&cp, &scene.col_indices);
        let mut inst = InstancedColliders::new();
        let models: Vec<usize> = scene
            .col_models
            .iter()
            .map(|(p, i)| {
                let p: Vec<MV> = p.iter().map(|x| MV::new(x[0], x[1], x[2])).collect();
                inst.add_model(&p, i)
            })
            .collect();
        for ci in &scene.col_instances {
            let _ = inst.add_instance(models[ci.model], ci.to_world, ci.id);
        }
        let n_static = statics.len();
        wire_edges((0..n_static).map(|i| statics.triangle(i).map(g)), n_static, WIRE_CAP, &mut self.static_lines);
        let n_inst: usize = scene.col_instances.iter().map(|c| scene.col_models[c.model].1.len() / 3).sum();
        let stride = (n_inst / WIRE_CAP).max(1);
        let mut k = 0usize;
        for ci in &scene.col_instances {
            let x = Mat4::from_cols_array_2d(&ci.to_world);
            let (p, idx) = &scene.col_models[ci.model];
            for t in idx.chunks_exact(3) {
                if k % stride == 0 {
                    let q = |i: u32| x.transform_point3(Vec3::from(p[i as usize]));
                    let (a, b, c) = (q(t[0]), q(t[1]), q(t[2]));
                    self.inst_lines.extend([(a, b), (b, c), (c, a)]);
                }
                k += 1;
            }
        }
        self.col_tris = n_static + n_inst;
        self.col_models = scene.col_models.len();
        self.col = Some(CollisionWorld::new(statics, inst));
        println!("mapa '{}': {} instancias, {} triángulos de colisión estáticos + {} instancias de colisión, {} luces, {} spawns, {} triggers", scene.name, scene.instances.len(), n_static, scene.col_instances.len(), scene.lights.len(), scene.spawns.len(), scene.triggers.len());
        self.d = derive(&self.world, Some(&scene), self.lights_from_world);
        self.scene = Some(scene);
    }

    fn select_name(&mut self, n: &str) -> bool {
        match self.d.items.iter().position(|i| i.name == n) {
            Some(i) => {
                self.select_item(i);
                true
            }
            None => false,
        }
    }

    /// Si cambió el número de elementos desde el último filtrado (recarga), rehace la lista visible.
    fn refilter_if_stale(&mut self) {
        if self.shown.iter().any(|&i| i >= self.d.items.len()) || (self.filter.is_empty() && self.shown.len() != self.d.items.len()) {
            self.refilter();
        }
    }

    fn selected_name(&self) -> Option<String> {
        self.selected.and_then(|i| self.d.items.get(i)).map(|i| i.name.clone())
    }

    /// Tras rehacer `d`: vuelve a seleccionar por nombre (si ya no existe, se pierde la selección).
    fn reselect(&mut self, name: Option<String>) {
        self.selected = name.and_then(|n| self.d.items.iter().position(|i| i.name == n));
        self.refilter();
        if let Some(p) = self.selected.and_then(|s| self.shown.iter().position(|x| *x == s)) {
            self.list.selected = p;
        }
    }

    /// Recalcula los elementos visibles de la lista según el buscador (sin mayúsculas ni acentos).
    fn refilter(&mut self) {
        let f = strip_accents(&self.filter).to_lowercase();
        let f = f.trim();
        self.shown = (0..self.d.items.len())
            .filter(|&i| {
                let it = &self.d.items[i];
                f.is_empty() || strip_accents(&format!("{} {}", it.tag, it.name)).to_lowercase().contains(f)
            })
            .collect();
    }

    /// Selecciona el elemento `i` (índice de `d.items`); si el buscador lo ocultaba, lo vacía.
    fn select_item(&mut self, i: usize) {
        self.selected = Some(i);
        self.refilter();
        if !self.shown.contains(&i) {
            self.filter.clear();
            self.refilter();
        }
        if let Some(p) = self.shown.iter().position(|x| *x == i) {
            self.list.selected = p;
        }
    }

    /// Forma de selección del elemento `i`.
    fn proxy_of(&self, i: usize) -> Option<pick::Proxy> {
        use pick::Proxy;
        let it = self.d.items.get(i)?;
        let Some(e) = it.ent.and_then(|k| self.world.entities.get(k)) else {
            return Some(Proxy::Sphere { c: it.pos + Vec3::Y * 0.5, r: 0.6 });
        };
        let (s, q, t) = entity_mat(&self.world, e, self.scene.as_ref()).to_scale_rotation_translation();
        let sa = s.abs();
        let smax = sa.max_element().max(0.1);
        Some(match &e.kind {
            Kind::Trigger { half, .. } => Proxy::Obb { c: t, rot: q, half: g(*half) * sa },
            Kind::Light { .. } => Proxy::Sphere { c: t, r: 0.5 },
            Kind::Spawn => Proxy::Sphere { c: t + Vec3::Y * 0.9, r: 0.9 },
            Kind::Collider(Shape::Box(h)) => Proxy::Obb { c: t, rot: q, half: g(*h) * sa },
            Kind::Collider(Shape::Sphere(r)) => Proxy::Sphere { c: t, r: r * smax },
            Kind::Custom { tag } if tag == "proc:box" => {
                let a: Vec<f32> = e.prop("args").unwrap_or("").split_whitespace().take(3).filter_map(|x| x.parse().ok()).collect();
                if a.len() == 3 && a.iter().all(|x| *x > 0.0) {
                    Proxy::Obb { c: t, rot: q, half: Vec3::new(a[0], a[1], a[2]) * 0.5 * sa }
                } else {
                    Proxy::Sphere { c: t, r: 0.7 * smax }
                }
            }
            Kind::Model { .. } => Proxy::Sphere { c: t + Vec3::Y * 0.8 * smax.min(3.0), r: 0.8 * smax },
            _ => Proxy::Sphere { c: t, r: 0.6 * smax.max(1.0) },
        })
    }

    /// Elemento bajo el píxel `px` según la última cámara conocida (ver el resumen del módulo para el criterio).
    pub fn pick_at(&self, px: (f32, f32)) -> Option<usize> {
        let (cam, size) = self.cam_hint?;
        let (o, d) = pick::pixel_ray(&cam, size, px);
        let mut best: [Option<(f32, usize)>; 2] = [None, None];
        for i in 0..self.d.items.len() {
            let Some(p) = self.proxy_of(i) else { continue };
            let pad = pick::pixel_size(&cam, (p.center() - cam.eye).length(), size.1) * 8.0;
            let Some(t) = p.inflate(pad).hit(o, d) else { continue };
            let class = usize::from(self.d.items[i].tag == "custom");
            if best[class].is_none_or(|(bt, _)| t < bt) {
                best[class] = Some((t, i));
            }
        }
        best[0].or(best[1]).map(|b| b.1)
    }

    /// Nombre de la entidad seleccionada (para pruebas y para quien use el visor como biblioteca).
    pub fn selected_entity(&self) -> Option<String> {
        self.selected_name()
    }

    /// Pide a la cámara que encuadre el elemento `i`, manteniendo el rumbo actual.
    fn goto_item(&mut self, i: usize) {
        let Some(p) = self.proxy_of(i) else { return };
        let from = self.cam_hint.map_or(Vec3::new(0.0, 0.6, 1.0), |(c, _)| {
            let f = c.target - c.eye;
            Vec3::new(-f.x, 0.0, -f.z).normalize_or_zero() + Vec3::Y * 0.6
        });
        self.cam_req = Some(crate::camera::CameraRequest::look_at(p.center(), from, (p.radius() * 2.5).clamp(3.0, 60.0)));
    }

    /// Teletransporta la cámara al siguiente spawn (detrás de él, mirando hacia donde mira) y lo selecciona.
    fn goto_spawn(&mut self) {
        if self.d.spawns.is_empty() {
            return;
        }
        let (n, p, yaw) = self.d.spawns[self.spawn_i % self.d.spawns.len()].clone();
        self.spawn_i = (self.spawn_i + 1) % self.d.spawns.len();
        let dir = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        self.cam_req = Some(crate::camera::CameraRequest::look_at(p + Vec3::Y, -dir + Vec3::Y * 0.35, 5.0));
        self.select_name(&n);
    }

    /// Entidad editable: la seleccionada, si existe en el .dmap y no tiene padre (con padre el transform es relativo).
    fn editable(&self) -> Option<usize> {
        let k = self.selected.and_then(|i| self.d.items.get(i))?.ent?;
        self.world.entities.get(k)?.parent.is_none().then_some(k)
    }

    /// Aplica un cambio a la entidad `k` (con deshacer) y rehace lo derivado; la geometría se rehace en `reload`.
    fn edit_entity(&mut self, k: usize, f: impl FnOnce(&mut Entity)) {
        let e = &self.world.entities[k];
        self.undo.push((k, e.pos, e.rot));
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
        f(&mut self.world.entities[k]);
        self.after_edit();
    }

    fn after_edit(&mut self) {
        let sel = self.selected_name();
        self.edited = true;
        self.d = derive(&self.world, self.scene.as_ref(), self.lights_from_world);
        self.reselect(sel);
        self.refresh_bounds();
        self.geom_dirty = true;
        self.reload_msg = "editado; sin guardar".into();
    }

    /// Mueve la selección `amount` metros a lo largo de `axis` (ejes del mundo).
    pub fn nudge(&mut self, axis: Vec3, amount: f32) -> bool {
        let Some(k) = self.editable() else { return false };
        self.edit_entity(k, |e| e.pos = e.pos + m(axis * amount));
        true
    }

    /// Gira la selección `deg` grados alrededor de Y.
    pub fn rotate_yaw(&mut self, deg: f32) -> bool {
        let Some(k) = self.editable() else { return false };
        self.edit_entity(k, |e| e.rot = (world::math::Quat::from_axis_angle(MV::Y, deg.to_radians()) * e.rot).normalize());
        true
    }

    /// Deshace el último cambio.
    pub fn undo_edit(&mut self) -> bool {
        let Some((k, pos, rot)) = self.undo.pop() else { return false };
        if let Some(e) = self.world.entities.get_mut(k) {
            e.pos = pos;
            e.rot = rot;
        }
        self.after_edit();
        self.edited = !self.undo.is_empty();
        true
    }

    /// Motivo por el que `src` no se puede reescribir con la forma canónica (`None` = sí se puede): comentarios (la forma
    /// canónica los perdería) o una ida y vuelta `parse(display(w))` distinta.
    fn save_blocker(src: &str) -> Option<String> {
        if src.lines().any(|l| l.trim_start().starts_with('#')) {
            return Some("el .dmap tiene comentarios (#) y la forma canonica los perderia".into());
        }
        match World::parse(src) {
            Ok(w) => match World::parse(&w.to_string()) {
                Ok(w2) if w2 == w => None,
                _ => Some("la forma canonica no reproduce el mapa".into()),
            },
            Err(e) => Some(format!("no se puede leer el mapa: {e}")),
        }
    }

    /// Guarda el mapa con la forma canónica de `world`, dejando antes (solo en el primer guardado de la sesión) `NOMBRE.dmap.bak`, o `.bak.1`, `.bak.2`... si ya existe. Se niega si
    /// [`MapViewer::save_blocker`] lo impide o si el fichero cambió en disco desde la última lectura.
    pub fn save(&mut self) -> Result<(), String> {
        if let Some(b) = &self.save_block {
            return Err(format!("no se guarda: {b}"));
        }
        let now = std::fs::metadata(&self.path).and_then(|x| x.modified()).ok();
        if now != self.mtime {
            return Err("no se guarda: el fichero cambio en disco; espere a la recarga".into());
        }
        let text = self.world.to_string();
        if World::parse(&text).ok().as_ref() != Some(&self.world) {
            return Err("no se guarda: la forma canonica no reproduce el mapa".into());
        }
        let with = |suffix: &str| {
            let mut o = self.path.clone().into_os_string();
            o.push(suffix);
            PathBuf::from(o)
        };
        if !self.edited {
            return Err("nada que guardar".into());
        }
        if !self.backup_done {
            crate::events::editor::backup_numbered(&self.path)?;
            self.backup_done = true;
        }
        let tmp = with(".tmp");
        std::fs::write(&tmp, &text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
        self.mtime = std::fs::metadata(&self.path).and_then(|x| x.modified()).ok();
        self.edited = false;
        self.undo.clear();
        self.save_block = Self::save_blocker(&text);
        self.reload_msg = "guardado (copia .bak)".into();
        Ok(())
    }

    fn sel_pos(&self) -> Option<Vec3> {
        self.selected.and_then(|i| self.d.items.get(i)).map(|i| i.pos)
    }

    fn empty_world() -> CollisionWorld {
        CollisionWorld::new(TriMesh::new(&[], &[]), InstancedColliders::new())
    }

    /// Suelta el jugador en `p` (los pies; se eleva 0.3 m para que caiga sobre el suelo).
    pub fn drop_player(&mut self, p: Vec3) {
        let start = p + Vec3::Y * 0.3;
        self.player = Some(Player { c: Controller::new(m(start), Default::default()), acc: 0.0, start });
    }

    /// Posición de los pies del jugador, si existe.
    pub fn player_pos(&self) -> Option<Vec3> {
        self.player.as_ref().map(|p| g(p.c.pos))
    }

    pub fn player_grounded(&self) -> Option<bool> {
        self.player.as_ref().map(|p| p.c.grounded)
    }

    /// Caídas al vacío registradas.
    pub fn falls(&self) -> &[Vec3] {
        &self.falls
    }

    /// Busca huecos con rayos en cuadrícula sobre la colisión.
    pub fn find_gaps(&mut self, step: f32) -> usize {
        self.gap_step = step;
        self.gaps = match (&self.col, self.bounds) {
            (Some(c), Some((lo, hi))) if self.col_tris > 0 || self.col_models > 0 => {
                // solo se explora la caja de la colisión (más las entidades no aportan suelo)
                let cb = if c.statics.is_empty() { (lo, hi) } else { (g(c.statics.bounds().min), g(c.statics.bounds().max)) };
                check::find_gaps(c, m(cb.0), m(cb.1), step)
            }
            _ => Vec::new(),
        };
        self.gap_list = ListState::default();
        self.gaps.len()
    }

    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    fn apply_flags(&mut self, ctx: &LoadCtx) {
        let cli = ctx.cli;
        if let Some(h) = cli.flag("--hide") {
            for n in h.split(',') {
                if let Some(s) = self.layers.slot(n.trim()) {
                    *s = false;
                }
            }
        }
        if let Some(h) = cli.flag("--show") {
            for n in h.split(',') {
                if let Some(s) = self.layers.slot(n.trim()) {
                    *s = true;
                }
            }
        }
        crate::viewer::apply_tab_flag(cli, &mut self.tab, &TABS, &TABS_SHORT);
        if let Some(n) = cli.flag("--select") {
            if !self.select_name(&n) {
                eprintln!("aviso: --select {n}: no hay entidad con ese nombre");
            }
        }
        if let Some(ab) = cli.flag("--measure") {
            let mut it = ab.split(',').filter_map(|n| self.d.items.iter().find(|i| i.name == n.trim()).map(|i| i.pos));
            self.a = it.next();
            self.b = it.next();
        }
        if let Some(n) = cli.flag("--cam-zone") {
            match self.d.zones.iter().position(|z| z.name == n || z.entity == n) {
                Some(i) => {
                    self.zone_sel = i;
                    self.layers.cameras = true;
                    self.cam_req = Some(self.frame_zone(i));
                }
                None => eprintln!("aviso: --cam-zone {n}: no hay zona de camara con ese nombre"),
            }
        }
        if let Some(n) = cli.flag("--cam-view") {
            self.pending_preview = Some(n);
        }
        if cli.has_flag("--player") {
            let target = cli.flag("--player").and_then(|s| {
                let v: Vec<f32> = s.split(',').filter_map(|x| x.parse().ok()).collect();
                if v.len() == 3 { Some(Vec3::new(v[0], v[1], v[2])) } else { self.d.items.iter().find(|i| i.name == s).map(|i| i.pos) }
            });
            let p = target.or_else(|| self.sel_pos()).or_else(|| self.d.spawns.first().map(|s| s.1)).unwrap_or(Vec3::ZERO);
            self.drop_player(p);
        }
        if cli.has_flag("--find-gaps") {
            let step = cli.flag("--find-gaps").and_then(|s| s.parse().ok()).unwrap_or(self.gap_step);
            let n = self.find_gaps(step);
            println!("huecos encontrados: {n}");
        }
    }
}

impl MapViewer {
    /// Cámara libre que deja a la vista la caja de la zona y su cámara (desde arriba y algo hacia un lado).
    fn frame_zone(&self, i: usize) -> crate::camera::CameraRequest {
        let z = &self.d.zones[i];
        let eye = self.zone_poses.get(i).copied().flatten().map_or(z.center, |p| p.eye);
        let mid = (z.center + eye) * 0.5;
        let size = (z.center - eye).length() * 0.5 + z.half.map_or(1.0, |h| h.max_element());
        crate::camera::CameraRequest::look_at(mid, Vec3::new(0.5, 0.8, 1.0), (size * 3.4).max(10.0))
    }

    /// Pestaña «Camaras»: lista de zonas, propiedades, avisos del validador y «Ver desde la camara».
    fn panel_cameras(&mut self, p: &mut Panel) {
        p.checkbox("Zonas de camara", &mut self.layers.cameras);
        let names: Vec<String> = self.d.zones.iter().map(|z| trunc(&format!("{} {} {}", z.priority, z.mode.or(z.effective_mode()).unwrap_or("?"), z.name), 20)).collect();
        if names.is_empty() {
            p.dim_label("Sin zonas (prop camera)");
            return;
        }
        self.zone_sel = self.zone_sel.min(names.len() - 1);
        self.zone_list.selected = self.zone_sel;
        if p.list(&names, &mut self.zone_list, 6) != ListEvent::None {
            self.zone_sel = self.zone_list.selected.min(names.len() - 1);
        }
        let i = self.zone_sel;
        let z = self.d.zones[i].clone();
        if self.preview.is_some() {
            if p.button("Salir de la vista (Esc)") {
                self.stop_preview();
            }
            if let Some(pv) = &self.preview {
                match pv.rig.transition_progress() {
                    Some(k) => p.dim_label(&format!("transicion {:.0}%", k * 100.0)),
                    None => p.dim_label("viendo desde la zona"),
                }
            }
        } else if p.button("Ver desde la camara") {
            if let Err(e) = self.start_preview(i) {
                self.save_msg = e;
            }
        }
        if p.button("Ir a la zona") {
            self.cam_req = Some(self.frame_zone(i));
        }
        p.separator();
        p.dim_label(&format!("entidad {}", trunc(&z.entity, 11)));
        p.dim_label(&format!("modo {} prio {}", z.mode.map(str::to_string).or_else(|| z.mode_raw.clone().map(|r| format!("{r}?"))).unwrap_or_else(|| "(falta)".into()), z.priority));
        p.dim_label(&format!("blend {:.2}s fov {}", z.blend, z.fov.map_or("-".to_string(), |v| format!("{v:.0}"))));
        if let Some(o) = z.ortho {
            p.dim_label(&format!("ortografica {o:.1} m"));
        }
        if let Some(v) = z.pos {
            p.dim_label(&format!("pos {}", fmt1(v)));
        }
        if let Some(v) = z.target {
            p.dim_label(&format!("mira {}", fmt1(v)));
        }
        p.separator();
        let mine: Vec<&Issue> = self.cam_issues.iter().filter(|x| x.entity.as_deref() == Some(z.entity.as_str())).collect();
        if mine.is_empty() {
            p.dim_label("Sin avisos");
        }
        for x in mine {
            p.label(x.sev.tag());
            for c in wrap(&x.msg, DIM_W).into_iter().take(12) {
                p.dim_label(&c);
            }
        }
    }
}

impl Viewer for MapViewer {
    fn name(&self) -> &'static str {
        "map"
    }
    fn camera_kind(&self) -> CameraKind {
        CameraKind::Free
    }
    fn bounds(&self) -> Option<(Vec3, Vec3)> {
        self.bounds
    }
    fn initial_camera(&self) -> Option<crate::camera::CameraRequest> {
        let fog = self.scene.as_ref().map(|s| s.env.fog_end).filter(|f| *f < 1e8);
        crate::camera::default_map_camera(self.bounds, fog)
    }
    fn camera_hint(&mut self, cam: &render::Camera, size: (u32, u32)) {
        self.cam_hint = Some((*cam, size));
    }
    fn take_camera_request(&mut self) -> Option<crate::camera::CameraRequest> {
        self.cam_req.take()
    }
    fn camera_override(&self) -> Option<render::Camera> {
        self.preview.as_ref().map(|p| p.rig.render_camera())
    }
    fn wants_reload(&self) -> bool {
        self.geom_dirty
    }
    fn reload(&mut self, ctx: &mut LoadCtx) -> Result<(), String> {
        if !std::mem::take(&mut self.geom_dirty) {
            return Ok(());
        }
        let sel = self.selected_name();
        self.build_geometry(ctx);
        self.reselect(sel);
        self.refresh_bounds();
        self.revalidate();
        self.reload_msg = if self.edited { "geometria rehecha (cambios sin guardar)".into() } else { format!("recargado ({} veces) con geometria y colision", self.reloads) };
        Ok(())
    }

    fn load(&mut self, ctx: &mut LoadCtx, path: &Path) -> Result<(), String> {
        let mut v = MapViewer::open_data(path)?;
        v.has_gamedata = ctx.cli.gamedata.is_some();
        v.build_geometry(ctx);
        v.refresh_bounds();
        v.revalidate();
        v.apply_flags(ctx);
        if let Some(f) = ctx.cli.flag("--report") {
            std::fs::write(&f, v.report_text()).map_err(|e| format!("--report {f}: {e}"))?;
            println!("informe escrito: {f} ({} hallazgos)", v.issues.len());
        }
        *self = v;
        Ok(())
    }

    fn update(&mut self, dt: f32, input: &FrameInput) {
        self.time += dt;
        self.poll += dt;
        if self.poll >= 0.5 {
            self.poll = 0.0;
            self.check_reload();
        }
        // clic sin arrastre (más de 4 px es mirar alrededor) = seleccionar; se resuelve al soltar
        if input.clicked && !input.over_panel {
            self.press = Some((input.cursor.0, input.cursor.1, 0.0));
        }
        if let Some(p) = &mut self.press {
            p.2 += input.mouse_delta.0.hypot(input.mouse_delta.1);
            if !input.left {
                let (x, y, moved) = *p;
                self.press = None;
                if moved < 4.0 {
                    if let Some(i) = self.pick_at((x, y)) {
                        self.select_item(i);
                        self.tab = 2;
                    }
                }
            }
        }
        if let Some(n) = self.pending_preview.take() {
            match self.d.zones.iter().position(|z| z.name == n || z.entity == n) {
                Some(i) => {
                    if let Err(e) = self.start_preview(i) {
                        eprintln!("aviso: --cam-view {n}: {e}");
                    }
                }
                None => eprintln!("aviso: --cam-view {n}: no hay zona de camara con ese nombre"),
            }
        }
        if self.preview.is_some() && input.was_pressed("escape") {
            self.stop_preview();
        }
        self.step_preview(dt);
        let low = self.bounds.map_or(-100.0, |b| b.0.y) - 30.0;
        let Some(pl) = &mut self.player else { return };
        let ax = |p: &str, n: &str| input.held(p) as i32 as f32 - input.held(n) as i32 as f32;
        // arriba = hacia donde mira la cámara (en el plano), izquierda/derecha = su costado
        let fwd = self.cam_hint.map_or(-Vec3::Z, |(c, _)| {
            let f = c.target - c.eye;
            Vec3::new(f.x, 0.0, f.z).normalize_or_zero()
        });
        let fwd = if fwd == Vec3::ZERO { -Vec3::Z } else { fwd };
        let right = fwd.cross(Vec3::Y);
        let dir = (fwd * ax("up", "down") + right * ax("right", "left")).clamp_length_max(1.0) * 4.0;
        let mv = MV::new(dir.x, 0.0, dir.z);
        let empty;
        let mesh = match &self.col {
            Some(c) => c,
            None => {
                empty = Self::empty_world();
                &empty
            }
        };
        pl.c.advance(mesh, &mut pl.acc, dt, mv, input.held("space"));
        if pl.c.pos.y < low {
            self.falls.push(g(pl.c.pos));
            *pl = Player { c: Controller::new(m(pl.start), Default::default()), acc: 0.0, start: pl.start };
        }
    }

    fn draw(&mut self, r: &Renderer) -> Frame<'_> {
        if let Some(s) = &mut self.scene {
            if !s.anims.is_empty() {
                s.animate(r, self.time);
            }
        }
        let mut f: Frame<'_> = Frame::empty();
        let ly = self.layers;
        if let Some(s) = &self.scene {
            let (t_idx, w_idx) = match &s.terrain {
                Some(t) => (Some(0usize), t.water_mesh().map(|_| 1usize)),
                None => (None, None),
            };
            for (k, (mi, x)) in s.instances.iter().enumerate() {
                let show = if Some(k) == t_idx { ly.terrain } else if Some(k) == w_idx { ly.water } else { ly.models };
                if show {
                    f.instances.push(Instance { model: &s.models[*mi], xf: Some(*x) });
                }
            }
            if ly.models {
                f.instances.extend(s.skinned_models.iter().map(|i| Instance { model: &s.models[*i], xf: None }));
            }
            f.env = s.env;
            if !ly.fog {
                f.env.fog_start = 1e9;
                f.env.fog_end = 2e9;
            }
            if !ly.sky {
                f.env.clear = [0.12, 0.12, 0.14];
            }
            if ly.light {
                f.lights = if self.lights_from_world { self.d.lights.clone() } else { s.lights.clone() };
            }
        }
        let dbg: &mut DebugDraw = &mut f.debug;
        if ly.collision {
            for (a, b) in &self.static_lines {
                dbg.line(*a, *b, [0.25, 0.85, 0.35, 1.0]);
            }
            for (a, b) in &self.inst_lines {
                dbg.line(*a, *b, CYAN);
            }
        }
        let mut labels: Vec<Label3d> = Vec::new();
        let mut label = |pos: Vec3, text: String, color: [f32; 4]| labels.push(Label3d { pos, text, color });
        if ly.lights {
            for (i, l) in self.d.lights.iter().enumerate() {
                let c = [l.color.x.max(0.25), l.color.y.max(0.25), l.color.z.max(0.25), 1.0];
                dbg.cross(l.pos, 0.3, c);
                dbg.sphere(l.pos, l.radius, 32, [c[0], c[1], c[2], 0.8]);
                if l.kind == render::LightType::Spot {
                    let d = l.dir.normalize_or_zero();
                    let len = l.radius.min(5.0);
                    let end = l.pos + d * len;
                    dbg.arrow(l.pos, end, c);
                    let rad = len * l.outer_deg.to_radians().tan();
                    dbg.circle(end, d, rad, 24, c);
                    let (u, v) = render::debug_draw::basis(d);
                    for s in [u, -u, v, -v] {
                        dbg.line(l.pos, end + s * rad, c);
                    }
                }
                let name = self.d.light_names.get(i).cloned().unwrap_or_else(|| format!("luz {i}"));
                label(l.pos + Vec3::Y * 0.4, format!("{name} r{:.0}", l.radius), c);
            }
        }
        let player_pos = self.player.as_ref().map(|p| g(p.c.pos));
        if ly.triggers {
            for t in &self.d.triggers {
                let inside = player_pos.is_some_and(|p| t.contains(p + Vec3::Y));
                let col = if t.event.is_empty() { RED } else if inside { GREEN } else { YELLOW };
                let c: Vec<Vec3> = (0..8).map(|i| t.center + t.rot * Vec3::new(if i & 1 == 0 { -t.half.x } else { t.half.x }, if i & 2 == 0 { -t.half.y } else { t.half.y }, if i & 4 == 0 { -t.half.z } else { t.half.z })).collect();
                for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
                    dbg.line(c[a], c[b], col);
                }
                let ev = if t.event.is_empty() { "(sin evento)".to_string() } else { t.event.clone() };
                label(t.center + Vec3::Y * (t.half.y + 0.3), format!("{} -> {ev}", t.name), col);
            }
        }
        if ly.spawns {
            for (n, p, yaw) in &self.d.spawns {
                let dir = Vec3::new(yaw.sin(), 0.0, yaw.cos());
                dbg.arrow(*p + Vec3::Y * 0.1, *p + Vec3::Y * 0.1 + dir * 1.4, GREEN);
                dbg.circle(*p, Vec3::Y, 0.3, 16, GREEN);
                dbg.line(*p, *p + Vec3::Y * 1.8, GREEN);
                label(*p + Vec3::Y * 2.0, format!("spawn {n}"), GREEN);
            }
        }
        if ly.sound {
            for e in &self.d.emitters {
                dbg.cross(e.pos, 0.25, BLUE);
                dbg.sphere(e.pos, e.min.max(0.05), 20, [0.4, 0.6, 1.0, 1.0]);
                dbg.sphere(e.pos, e.max.max(0.1), 32, [0.2, 0.3, 0.9, 1.0]);
                label(e.pos + Vec3::Y * 0.4, format!("{}: {} [{:.0}..{:.0}]", e.name, e.sound, e.min, e.max), [0.5, 0.7, 1.0, 1.0]);
            }
        }
        if ly.props {
            for (_, x) in &self.d.props {
                dbg.gizmo(*x, 0.5);
            }
        }
        if ly.labels {
            for it in &self.d.items {
                if !matches!(it.tag.as_str(), "light" | "spawn" | "trigger") {
                    label(it.pos + Vec3::Y * 0.2, format!("{} [{}]", it.name, it.tag), [0.9, 0.9, 0.9, 1.0]);
                }
            }
        }
        if ly.cameras || self.preview.is_some() {
            let aspect = self.cam_hint.map_or(16.0 / 9.0, |(_, s)| s.0 as f32 / s.1.max(1) as f32);
            for (i, z) in self.d.zones.iter().enumerate() {
                let sel = i == self.zone_sel;
                let col = if sel { ORANGE } else { [0.8, 0.4, 1.0, 1.0] };
                for (a, b) in z.box_edges() {
                    dbg.line(a, b, [col[0] * 0.6, col[1] * 0.6, col[2] * 0.6, 1.0]);
                }
                let name = |extra: &str| format!("{}{} [{}] prio {}{extra}", if sel { "> " } else { "" }, z.name, z.mode.or(z.effective_mode()).unwrap_or("?"), z.priority);
                if self.preview.as_ref().is_some_and(|p| p.zone == i) {
                    continue; // la zona que se está viendo no dibuja su propio tronco (taparía la vista)
                }
                match self.zone_poses.get(i).copied().flatten() {
                    Some(p) => {
                        for (a, b) in cam::frustum_lines(&p, aspect, p.distance().clamp(2.0, 8.0)) {
                            dbg.line(a, b, col);
                        }
                        let f = p.forward();
                        dbg.arrow(p.eye, p.eye + f * (p.distance().clamp(1.5, 6.0) * 0.8), YELLOW);
                        dbg.cross(p.target, 0.25, col);
                        if z.half.is_some() {
                            dbg.line(z.center, p.eye, [col[0], col[1], col[2], 0.5]);
                        }
                        label(p.eye + Vec3::Y * 0.4, name(""), col);
                    }
                    None => label(z.center + Vec3::Y * (z.half.map_or(0.0, |h| h.y) + 0.4), name(" (sin camara)"), RED),
                }
            }
        }
        if let Some(it) = self.selected.and_then(|i| self.d.items.get(i)) {
            dbg.cross(it.pos, 0.6, WHITE);
            dbg.circle(it.pos, Vec3::Y, 0.8, 24, WHITE);
            label(it.pos + Vec3::Y * 1.0, format!("> {}", it.name), WHITE);
            if let Some(px) = self.proxy_of(self.selected.unwrap_or(0)) {
                match px {
                    pick::Proxy::Sphere { c, r } => dbg.sphere(c, r, 24, WHITE),
                    pick::Proxy::Obb { .. } => px.edges().into_iter().for_each(|(a, b)| dbg.line(a, b, WHITE)),
                }
            }
            if self.editable().is_some() {
                // gizmo: ejes del mundo (X rojo, Y verde, Z azul) y anillo de giro en Y; tamaño ~12 % de la distancia
                let len = self.cam_hint.map_or(1.5, |(c, _)| ((c.eye - it.pos).length() * 0.12).clamp(0.8, 30.0));
                for (ax, col) in [(Vec3::X, RED), (Vec3::Y, GREEN), (Vec3::Z, BLUE)] {
                    dbg.arrow(it.pos, it.pos + ax * len, col);
                }
                dbg.circle(it.pos, Vec3::Y, len * 0.7, 32, ORANGE);
            }
        }
        if let (Some(a), Some(b)) = (self.a, self.b) {
            dbg.line(a, b, YELLOW);
            let d = b - a;
            label((a + b) * 0.5, format!("{:.2} m (horiz {:.2}, vert {:+.2})", d.length(), Vec3::new(d.x, 0.0, d.z).length(), d.y), YELLOW);
        }
        for (p, t) in [(self.a, "A"), (self.b, "B")] {
            if let Some(p) = p {
                dbg.cross(p, 0.4, YELLOW);
                label(p + Vec3::Y * 0.3, t.into(), YELLOW);
            }
        }
        if let Some(p) = &self.player {
            let c = &p.c;
            let (a, b, rad) = (g(c.pos) + Vec3::Y * c.params.radius, g(c.pos) + Vec3::Y * (c.params.height - c.params.radius), c.params.radius);
            let col = if c.grounded { GREEN } else { ORANGE };
            dbg.circle(a, Vec3::Y, rad, 16, col);
            dbg.circle(b, Vec3::Y, rad, 16, col);
            for s in [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z] {
                dbg.line(a + s * rad, b + s * rad, col);
            }
            if c.grounded {
                dbg.arrow(g(c.pos), g(c.pos) + g(c.ground_normal) * 1.0, BLUE);
            }
            label(b + Vec3::Y * 0.4, "jugador".into(), col);
        }
        for p in &self.falls {
            dbg.cross(*p, 0.8, RED);
        }
        for gp in &self.gaps {
            let y = gp.center.y + 0.05;
            dbg.aabb(Vec3::new(gp.min.x, y - 0.05, gp.min.z), Vec3::new(gp.max.x, y + 0.05, gp.max.z), RED);
            dbg.cross(g(gp.center), 0.6, RED);
            label(g(gp.center) + Vec3::Y * 0.5, format!("hueco {} celdas", gp.cells), RED);
        }
        let _ = GRAY;
        f.labels = labels;
        f
    }

    fn panel(&mut self, p: &mut Panel) {
        p.tabs(&TABS_SHORT, &mut self.tab);
        let ly = &mut self.layers;
        match self.tab {
            0 => {
                p.checkbox("Modelos", &mut ly.models);
                p.checkbox("Terreno", &mut ly.terrain);
                p.checkbox("Agua", &mut ly.water);
                p.checkbox("Niebla", &mut ly.fog);
                p.checkbox("Cielo", &mut ly.sky);
                p.checkbox("Luz dinamica", &mut ly.light);
                p.separator();
                if let Some(s) = &self.scene {
                    p.dim_label(&format!("{} inst, {} luces", s.instances.len(), s.lights.len()));
                }
                p.dim_label(&format!("{} tris de colision", self.col_tris));
                if !self.reload_msg.is_empty() {
                    for c in wrap(&self.reload_msg, DIM_W).into_iter().take(3) {
                        p.dim_label(&c);
                    }
                }
                p.dim_label("Recarga en caliente");
            }
            1 => {
                p.checkbox("Colisiones", &mut ly.collision);
                p.checkbox("Luces", &mut ly.lights);
                p.checkbox("Triggers", &mut ly.triggers);
                p.checkbox("Spawns", &mut ly.spawns);
                p.checkbox("Sonido", &mut ly.sound);
                p.checkbox("Etiquetas", &mut ly.labels);
                p.checkbox("Props", &mut ly.props);
                p.checkbox("Camaras", &mut ly.cameras);
                p.separator();
                p.dim_label(&format!("{} luces {} triggers", self.d.lights.len(), self.d.triggers.len()));
                p.dim_label(&format!("{} spawns {} emisores", self.d.spawns.len(), self.d.emitters.len()));
                p.dim_label(&format!("{} zonas de camara", self.d.zones.len()));
            }
            2 => {
                if p.text_field("Buscar", &mut self.filter) {
                    self.refilter();
                }
                self.refilter_if_stale();
                let names: Vec<String> = self.shown.iter().filter_map(|&i| self.d.items.get(i)).map(|i| trunc(&format!("{} {}", i.tag, i.name), 20)).collect();
                // la lista guarda la posición dentro de lo visible; `selected` es el índice en `d.items`
                if let Some(pos) = self.selected.and_then(|s| self.shown.iter().position(|x| *x == s)) {
                    self.list.selected = pos;
                }
                let ev = p.list(&names, &mut self.list, ROWS);
                if ev != ListEvent::None {
                    if let Some(&i) = self.shown.get(self.list.selected) {
                        self.selected = Some(i);
                        if ev == ListEvent::Activated {
                            self.goto_item(i);
                        }
                    }
                }
                if names.is_empty() {
                    p.dim_label("Sin coincidencias");
                }
                if let Some(it) = self.selected.and_then(|i| self.d.items.get(i)).cloned() {
                    if p.button("Camara aqui") {
                        if let Some(i) = self.selected {
                            self.goto_item(i);
                        }
                    }
                    if p.button("Marcar A") {
                        self.a = Some(it.pos);
                    }
                    if p.button("Marcar B") {
                        self.b = Some(it.pos);
                    }
                    if p.button("Jugador aqui") {
                        self.drop_player(it.pos);
                        self.tab = 3;
                    }
                }
                if p.button("Spawn siguiente") {
                    self.goto_spawn();
                }
                if let (Some(a), Some(b)) = (self.a, self.b) {
                    let d = b - a;
                    p.label(&format!("A-B: {:.2} m", d.length()));
                    p.dim_label(&format!("h {:.2} v {:+.2}", Vec3::new(d.x, 0.0, d.z).length(), d.y));
                }
                if (self.a.is_some() || self.b.is_some()) && p.button("Borrar medida") {
                    self.a = None;
                    self.b = None;
                }
                if let Some(it) = self.selected.and_then(|i| self.d.items.get(i)) {
                    for l in describe(&self.world, it).iter().flat_map(|l| wrap(l, DIM_W).into_iter().take(2)).take(14) {
                        p.dim_label(&l);
                    }
                }
                p.separator();
                if self.editable().is_some() {
                    p.label("Editar (gizmo)");
                    p.slider("Paso (m)", &mut self.edit_step, 0.05, 5.0);
                    p.slider("Giro (grados)", &mut self.rot_step, 1.0, 90.0);
                    let (st, rs) = (self.edit_step, self.rot_step);
                    for (name, ax) in [("X", Vec3::X), ("Y", Vec3::Y), ("Z", Vec3::Z)] {
                        if p.button(&format!("Mover +{name}")) {
                            self.nudge(ax, st);
                        }
                        if p.button(&format!("Mover -{name}")) {
                            self.nudge(ax, -st);
                        }
                    }
                    if p.button("Girar +") {
                        self.rotate_yaw(rs);
                    }
                    if p.button("Girar -") {
                        self.rotate_yaw(-rs);
                    }
                } else if self.selected.is_some() {
                    p.dim_label("No editable (padre o nodo glTF)");
                }
                if !self.undo.is_empty() && p.button("Deshacer") {
                    self.undo_edit();
                }
                if self.edited {
                    p.label("Cambios sin guardar");
                    if let Some(b) = self.save_block.clone() {
                        for c in wrap(&format!("No se puede guardar: {b}"), DIM_W).into_iter().take(6) {
                            p.dim_label(&c);
                        }
                    } else if p.button("Guardar .dmap") {
                        self.save_msg = match self.save() {
                            Ok(()) => "guardado".into(),
                            Err(e) => e,
                        };
                    }
                }
                for c in wrap(&self.save_msg, DIM_W).into_iter().take(4) {
                    p.dim_label(&c);
                }
            }
            3 => {
                let mut on = self.player.is_some();
                if p.checkbox("Jugador activo", &mut on) {
                    if on {
                        let q = self.sel_pos().or_else(|| self.d.spawns.first().map(|s| s.1)).unwrap_or(Vec3::ZERO);
                        self.drop_player(q);
                    } else {
                        self.player = None;
                    }
                }
                if p.button("Soltar en spawn") {
                    if let Some(s) = self.d.spawns.first().map(|s| s.1) {
                        self.drop_player(s);
                    }
                }
                match &self.player {
                    Some(pl) => {
                        let c = &pl.c;
                        p.dim_label("Flechas: andar");
                        p.dim_label("Espacio: saltar");
                        p.label(&format!("pies {}", fmt1(g(c.pos))));
                        p.label(&format!("suelo: {}", if c.grounded { "si" } else { "no (aire)" }));
                        let n = g(c.ground_normal);
                        let below = check::ground_below(self.col.as_ref().unwrap_or(&Self::empty_world()), c.pos + MV::Y * 0.05, 500.0);
                        p.dim_label(&format!("normal {}", fmt1(n)));
                        p.dim_label(&format!("pendiente {:.0} grados", n.y.clamp(-1.0, 1.0).acos().to_degrees()));
                        p.dim_label(&match below {
                            Some((d, _)) => format!("altura suelo {:.2} m", d - 0.05),
                            None => "sin suelo debajo".into(),
                        });
                    }
                    None => p.dim_label("Sin jugador"),
                }
                p.label(&format!("Caidas: {}", self.falls.len()));
                p.separator();
                p.slider("Paso (m)", &mut self.gap_step, 0.25, 4.0);
                if p.button("Buscar huecos") {
                    let step = self.gap_step;
                    self.find_gaps(step);
                }
                let items: Vec<String> = self.gaps.iter().map(|g| format!("hueco {:.0},{:.0} ({} c)", g.center.x, g.center.z, g.cells)).collect();
                if p.list(&items, &mut self.gap_list, 3) == ListEvent::Activated {
                    if let Some(gp) = self.gaps.get(self.gap_list.selected) {
                        let at = g(gp.center) + Vec3::Y * 2.0;
                        self.drop_player(at);
                    }
                }
                if items.is_empty() {
                    p.dim_label("Sin huecos");
                }
            }
            5 => self.panel_cameras(p),
            _ => {
                let e = self.issues.iter().filter(|i| i.sev == Sev::Error).count();
                let w = self.issues.iter().filter(|i| i.sev == Sev::Warn).count();
                p.label(&format!("{e} err {w} av {} n", self.issues.len() - e - w));
                let items: Vec<String> = self.issues.iter().map(|i| format!("{} {}", &i.sev.tag()[..1], i.entity.as_deref().unwrap_or(i.msg.as_str()))).map(|s| trunc(&s, 20)).collect();
                if p.list(&items, &mut self.issue_list, 8) != ListEvent::None {
                    if let Some(n) = self.issues.get(self.issue_list.selected).and_then(|i| i.entity.clone()) {
                        self.select_name(&n);
                    }
                }
                if let Some(i) = self.issues.get(self.issue_list.selected) {
                    for chunk in wrap(&i.msg, DIM_W).into_iter().take(6) {
                        p.dim_label(&chunk);
                    }
                }
                if p.button("Revalidar") {
                    self.revalidate();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("viewer_map_{}_{name}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    const BASE: &str = "dmap 1\nname t\n\nentity luz light point\n  pos 0 3 0\n  radius 8\n\nentity inicio spawn\n  pos 1 0 2\n\nentity zona trigger\n  pos 0 1 0\n  half 1 1 1\n  event ev1\n\nentity radio custom emitter\n  pos 4 1 0\n  prop sound zumbido\n  prop sound_max 12\n";

    #[test]
    fn el_ejemplo_del_repo_se_lee_y_se_deriva() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../world/examples/maps/prueba_gltf.dmap");
        let v = MapViewer::open_data(&p).unwrap();
        assert_eq!(v.d.spawns.len(), 1);
        assert_eq!(v.d.lights.len(), 4);
        assert_eq!(v.d.triggers.len(), 1);
        assert!(v.d.items.iter().any(|i| i.name == "zona" && i.tag == "trigger"));
        // el modelo `game:` no se puede comprobar sin gamedata; los glb existen
        assert!(v.issues().iter().any(|i| i.msg.contains("game:")), "{:?}", v.issues());
        assert!(!v.issues().iter().any(|i| i.msg.contains("inexistente")), "{:?}", v.issues());
        assert!(v.bounds().is_some());
    }

    #[test]
    fn deriva_emisores_y_describe_la_seleccion() {
        let d = tmp("deriva");
        let f = d.join("m.dmap");
        fs::write(&f, BASE).unwrap();
        let mut v = MapViewer::open_data(&f).unwrap();
        assert_eq!(v.d.emitters.len(), 1);
        assert_eq!((v.d.emitters[0].min, v.d.emitters[0].max), (1.0, 12.0));
        assert!(v.select_name("zona"));
        let it = v.d.items[v.selected.unwrap()].clone();
        let t = describe(&v.world, &it).join("\n");
        assert!(t.contains("zona [trigger]") && t.contains("evento 'ev1'") && t.contains("pos 0.0 1.0 0.0"), "{t}");
        assert!(!v.select_name("nadie"));
    }

    #[test]
    fn recarga_en_caliente_al_cambiar_el_fichero_y_conserva_el_anterior_si_falla() {
        let d = tmp("reload");
        let f = d.join("m.dmap");
        fs::write(&f, BASE).unwrap();
        let mut v = MapViewer::open_data(&f).unwrap();
        assert!(!v.check_reload(), "sin cambios no recarga");
        assert_eq!(v.d.triggers.len(), 1);
        // mtime con resolución gruesa en algunos sistemas de ficheros: se adelanta explícitamente
        fs::write(&f, format!("{BASE}\nentity zona2 trigger\n  pos 5 1 0\n")).unwrap();
        let t = SystemTime::now() + Duration::from_secs(5);
        fs::File::options().write(true).open(&f).unwrap().set_modified(t).unwrap();
        assert!(v.check_reload());
        assert_eq!(v.d.triggers.len(), 2);
        assert!(v.issues().iter().any(|i| i.entity.as_deref() == Some("zona2") && i.msg.contains("sin evento")));
        // fichero roto: se conserva lo anterior y se avisa
        fs::write(&f, "esto no es un mapa").unwrap();
        fs::File::options().write(true).open(&f).unwrap().set_modified(t + Duration::from_secs(5)).unwrap();
        assert!(!v.check_reload());
        assert_eq!(v.d.triggers.len(), 2);
        assert!(v.reload_msg.contains("fallida"), "{}", v.reload_msg);
    }

    #[test]
    fn el_jugador_cae_a_un_suelo_y_camina() {
        let d = tmp("jugador");
        let f = d.join("m.dmap");
        fs::write(&f, BASE).unwrap();
        let mut v = MapViewer::open_data(&f).unwrap();
        // suelo plano de 40x40 a y=0 como colisión
        let (mut p, mut i) = (vec![], vec![]);
        collide::mesh::push_box(&mut p, &mut i, &collide::Aabb::new(MV::new(-20.0, -1.0, -20.0), MV::new(20.0, 0.0, 20.0)));
        v.col = Some(CollisionWorld::new(TriMesh::new(&p, &i), InstancedColliders::new()));
        v.drop_player(Vec3::new(0.0, 3.0, 0.0));
        let mut inp = FrameInput::default();
        for _ in 0..90 {
            v.update(1.0 / 60.0, &inp);
        }
        let p0 = v.player_pos().unwrap();
        assert!(p0.y.abs() < 0.05 && v.player_grounded() == Some(true), "{p0:?}");
        inp.set_held("right", true);
        for _ in 0..60 {
            v.update(1.0 / 60.0, &inp);
        }
        let p1 = v.player_pos().unwrap();
        assert!(p1.x - p0.x > 3.0 && p1.y.abs() < 0.05, "{p0:?} -> {p1:?}");
    }

    #[test]
    fn caer_al_vacio_se_registra_y_reaparece() {
        let d = tmp("caida");
        let f = d.join("m.dmap");
        fs::write(&f, BASE).unwrap();
        let mut v = MapViewer::open_data(&f).unwrap();
        v.drop_player(Vec3::new(0.0, 3.0, 0.0));
        let inp = FrameInput::default();
        for _ in 0..600 {
            v.update(1.0 / 60.0, &inp);
        }
        assert!(!v.falls().is_empty());
        assert!(v.player_pos().unwrap().y > -100.0);
    }

    #[test]
    fn los_nombres_de_capa_de_hide_son_validos() {
        let mut l = Layers::default();
        for n in LAYER_NAMES {
            assert!(l.slot(n).is_some(), "{n}");
        }
        assert!(l.slot("zzz").is_none());
    }

    const INTER: &str = "dmap 1\nname inter\nsky 0.5 0.6 0.8\n\nentity suelo custom proc:box\n  pos 0 -1 0\n  prop args 24 1 24 0.4 0.5 0.4\n\nentity inicio spawn\n  pos 0 0 0\n\nentity farol light point\n  pos 3 3 0\n  color 1 0.8 0.5\n  intensity 6\n  radius 9\n\nentity zona trigger\n  pos -4 1 0\n  half 1.5 1 1.5\n  event abrir\n\nentity hijo spawn\n  parent inicio\n  pos 1 0 0\n";

    fn cam() -> render::Camera {
        render::Camera { eye: Vec3::new(0.0, 6.0, 12.0), target: Vec3::ZERO, near: 0.1, far: 500.0, fov_y: 60f32.to_radians(), projection: Default::default(), roll: 0.0 }
    }
    fn px(p: Vec3) -> (f32, f32) {
        let q = cam().view_proj(800.0 / 600.0).project_point3(p);
        ((q.x + 1.0) * 0.5 * 800.0, (1.0 - q.y) * 0.5 * 600.0)
    }
    fn click(v: &mut MapViewer, at: (f32, f32)) {
        let mut i = FrameInput::default();
        i.clicked = true;
        i.cursor = at;
        v.update(1.0 / 60.0, &i);
    }
    fn inter(tag: &str, src: &str) -> (PathBuf, MapViewer) {
        let f = tmp(tag).join("m.dmap");
        fs::write(&f, src).unwrap();
        let mut v = MapViewer::open_data(&f).unwrap();
        v.camera_hint(&cam(), (800, 600));
        (f, v)
    }

    #[test]
    fn el_clic_selecciona_lo_mas_cercano_y_un_suelo_no_tapa_lo_que_hay_encima() {
        let (_, mut v) = inter("clic", INTER);
        assert_eq!(v.selected_entity(), None);
        click(&mut v, px(Vec3::new(3.0, 3.0, 0.0)));
        assert_eq!(v.selected_entity().as_deref(), Some("farol"));
        assert_eq!(v.tab, 2, "salta a la pestana Entidad");
        click(&mut v, px(Vec3::new(-4.0, 1.0, 0.0)));
        assert_eq!(v.selected_entity().as_deref(), Some("zona"));
        // el spawn esta sobre el suelo (caja 24x1x24): gana el spawn
        click(&mut v, px(Vec3::new(0.0, 0.9, 0.0)));
        assert_eq!(v.selected_entity().as_deref(), Some("inicio"));
        // sin nada bajo el cursor se conserva la seleccion; sobre el suelo vacio se elige el suelo
        click(&mut v, (5.0, 5.0));
        assert_eq!(v.selected_entity().as_deref(), Some("inicio"));
        click(&mut v, px(Vec3::new(8.0, -0.5, 5.0)));
        assert_eq!(v.selected_entity().as_deref(), Some("suelo"));
        // arrastrar (mirar alrededor) no selecciona
        let mut i = FrameInput::default();
        i.clicked = true;
        i.left = true;
        i.cursor = px(Vec3::new(3.0, 3.0, 0.0));
        i.mouse_delta = (30.0, 0.0);
        v.update(0.016, &i);
        i.clicked = false;
        i.left = false;
        i.mouse_delta = (0.0, 0.0);
        v.update(0.016, &i);
        assert_eq!(v.selected_entity().as_deref(), Some("suelo"));
        // sobre el panel no se selecciona
        let mut i = FrameInput::default();
        i.clicked = true;
        i.over_panel = true;
        i.cursor = px(Vec3::new(3.0, 3.0, 0.0));
        v.update(0.016, &i);
        assert_eq!(v.selected_entity().as_deref(), Some("suelo"));
    }

    #[test]
    fn teletransporte_a_entidad_y_a_spawns_con_encuadre() {
        let (_, mut v) = inter("goto", INTER);
        v.select_name("zona");
        let i = v.selected.unwrap();
        v.goto_item(i);
        let r = v.take_camera_request().unwrap();
        assert!(v.take_camera_request().is_none(), "la peticion se consume");
        assert!(r.pos.distance(Vec3::new(-4.0, 1.0, 0.0)) >= 3.0, "con encuadre, no encima: {r:?}");
        v.goto_spawn();
        assert_eq!(v.selected_entity().as_deref(), Some("inicio"));
        assert!(v.take_camera_request().is_some());
        v.goto_spawn();
        assert_eq!(v.selected_entity().as_deref(), Some("hijo"));
        v.goto_spawn();
        assert_eq!(v.selected_entity().as_deref(), Some("inicio"), "vuelve al primero");
    }

    #[test]
    fn el_buscador_filtra_y_seleccionar_lo_oculto_lo_muestra() {
        let (_, mut v) = inter("buscar", INTER);
        v.filter = "SUELO".into();
        v.refilter();
        assert_eq!(v.shown.len(), 1);
        v.select_name("farol");
        assert!(v.filter.is_empty() && v.shown.len() == v.d.items.len());
    }

    #[test]
    fn mover_girar_deshacer_y_guardar_sin_comentarios() {
        let (f, mut v) = inter("editar", INTER);
        v.select_name("farol");
        assert!(v.nudge(Vec3::X, 2.0));
        assert!((v.d.items.iter().find(|i| i.name == "farol").unwrap().pos.x - 5.0).abs() < 1e-5);
        assert!(v.rotate_yaw(90.0));
        assert!(v.undo_edit());
        assert!(v.undo_edit());
        assert!(!v.undo_edit());
        assert!(!v.edited);
        assert!(v.nudge(Vec3::Y, 1.0) && v.rotate_yaw(90.0));
        // con padre no se edita
        v.select_name("hijo");
        assert!(!v.nudge(Vec3::X, 1.0));
        v.save().unwrap();
        let w = World::parse(&fs::read_to_string(&f).unwrap()).unwrap();
        let e = w.entity("farol").unwrap();
        assert!((e.pos.y - 4.0).abs() < 1e-5 && (e.pos.x - 3.0).abs() < 1e-5);
        assert!(e.rot.y.abs() > 0.5, "girado: {:?}", e.rot);
        assert!(f.with_extension("dmap.bak").exists());
        assert_eq!(World::parse(&fs::read_to_string(f.with_extension("dmap.bak")).unwrap()).unwrap().entity("farol").unwrap().pos.y, 3.0);
        assert!(!v.edited);
    }

    #[test]
    fn bak_numerados_una_copia_por_sesion_y_nada_que_guardar() {
        let (f, mut v) = inter("numerados", INTER);
        assert_eq!(v.save().unwrap_err(), "nada que guardar");
        assert!(!f.with_extension("dmap.bak").exists());
        v.select_name("farol");
        assert!(v.nudge(Vec3::X, 1.0));
        v.save().unwrap();
        assert!(v.nudge(Vec3::X, 1.0));
        v.save().unwrap();
        let b = |n: &str| PathBuf::from(format!("{}.bak{n}", f.display()));
        assert!(b("").exists() && !b(".1").exists(), "un solo .bak por sesion");
        // sesion nueva sobre el mismo fichero: .bak.1, y el primero no se toca
        let primero = fs::read_to_string(b("")).unwrap();
        let mut v2 = MapViewer::open_data(&f).unwrap();
        v2.select_name("farol");
        assert!(v2.nudge(Vec3::X, 1.0));
        v2.save().unwrap();
        assert!(b(".1").exists());
        assert_eq!(fs::read_to_string(b("")).unwrap(), primero);
    }

    #[test]
    fn con_comentarios_no_se_guarda_y_el_fichero_queda_intacto() {
        let src = format!("# nota importante\n{INTER}");
        let (f, mut v) = inter("comentarios", &src);
        v.select_name("farol");
        assert!(v.nudge(Vec3::X, 1.0));
        let e = v.save().unwrap_err();
        assert!(e.contains("comentarios"), "{e}");
        assert_eq!(fs::read_to_string(&f).unwrap(), src);
        assert!(!f.with_extension("dmap.bak").exists());
    }

    #[test]
    fn la_recarga_conserva_la_seleccion_por_nombre() {
        let (f, mut v) = inter("recarga_sel", INTER);
        v.select_name("zona");
        fs::write(&f, INTER.replace("pos -4 1 0", "pos -9 1 2")).unwrap();
        fs::File::options().write(true).open(&f).unwrap().set_modified(SystemTime::now() + Duration::from_secs(9)).unwrap();
        assert!(v.check_reload());
        assert_eq!(v.selected_entity().as_deref(), Some("zona"));
        assert_eq!(v.d.items[v.selected.unwrap()].pos.x, -9.0);
    }

    #[test]
    fn el_jugador_se_mueve_relativo_a_la_camara_y_el_espacio_solo_salta() {
        let (_, mut v) = inter("rel", INTER);
        v.drop_player(Vec3::new(0.0, 0.0, 0.0));
        // la cámara mira hacia +X: «arriba» avanza por +X
        let c = render::Camera { eye: Vec3::new(-10.0, 3.0, 0.0), target: Vec3::new(0.0, 0.0, 0.0), ..cam() };
        v.camera_hint(&c, (800, 600));
        let p0 = v.player_pos().unwrap();
        let mut i = FrameInput::default();
        i.set_held("up", true);
        for _ in 0..30 {
            v.update(1.0 / 60.0, &i);
        }
        let d = v.player_pos().unwrap() - p0;
        assert!(d.x > 1.0 && d.z.abs() < 0.2, "{d:?}");
        // «derecha» con esa cámara es +Z
        let mut j = FrameInput::default();
        j.set_held("right", true);
        let p1 = v.player_pos().unwrap();
        for _ in 0..30 {
            v.update(1.0 / 60.0, &j);
        }
        let d = v.player_pos().unwrap() - p1;
        assert!(d.z > 1.0 && d.x.abs() < 0.2, "{d:?}");
    }

    const ZONAS: &str = "dmap 1\nname z\n\nentity za trigger\n  pos 0 1 0\n  half 2 1 2\n  event e\n  prop camera sala\n  prop camera_mode fixed\n  prop camera_pos 0 4 9\n  prop camera_target 0 1 0\n  prop camera_blend 0.5\n\nentity zb trigger\n  pos 1 1 0\n  half 2 1 2\n  event e\n  prop camera otra\n  prop camera_mode side\n";

    #[test]
    fn las_zonas_se_derivan_validan_y_salen_en_el_informe() {
        let (_, v) = inter("zonas", ZONAS);
        assert_eq!(v.zones().len(), 2);
        assert!(v.issues().iter().any(|i| i.msg.contains("solapa con")), "{:?}", v.issues());
        let t = v.report_text();
        assert!(t.contains("Zonas de camara: 2") && t.contains("sala") && t.contains("blend=0.50s"), "{t}");
        assert_eq!(v.zone_poses.iter().flatten().count(), 2, "las dos tienen pose");
    }

    #[test]
    fn la_vista_previa_viaja_a_la_zona_y_escape_sale() {
        let (_, mut v) = inter("previa", ZONAS);
        assert!(v.camera_override().is_none());
        let from = cam();
        v.camera_hint(&from, (960, 540));
        v.start_preview(0).unwrap();
        assert_eq!(v.previewing(), Some("sala"));
        let inp = FrameInput::default();
        v.update(0.0, &inp);
        let c0 = v.camera_override().unwrap();
        assert!((c0.eye - from.eye).length() < 0.05, "empieza donde estaba la cámara");
        for _ in 0..10 {
            v.update(1.0 / 60.0, &inp);
        }
        let mid = v.camera_override().unwrap();
        assert!((mid.eye - c0.eye).length() > 0.01 && (mid.eye - Vec3::new(0.0, 4.0, 9.0)).length() > 0.5, "va a mitad de camino");
        for _ in 0..60 {
            v.update(1.0 / 60.0, &inp);
        }
        let end = v.camera_override().unwrap();
        assert!((end.eye - Vec3::new(0.0, 4.0, 9.0)).length() < 1e-2, "{:?}", end.eye);
        let mut esc = FrameInput::default();
        esc.pressed.push("escape".into());
        v.update(1.0 / 60.0, &esc);
        assert!(v.camera_override().is_none() && v.previewing().is_none());
        let (_, mut sin) = inter("sinmodo", "dmap 1\nname z\n\nentity z trigger\n  half 1 1 1\n  event e\n  prop camera_mode volador\n");
        assert!(sin.start_preview(0).is_err(), "modo desconocido: no hay vista");
    }
}
