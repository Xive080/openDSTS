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
//! * Recarga en caliente: se vigila la fecha del `.dmap`; al cambiar se vuelve a leer y se rehacen las capas de datos
//!   (entidades, luces, triggers, spawns, emisores, informe) sin tocar la cámara. LÍMITE: los modelos y la colisión de
//!   mallas se suben a la GPU solo en la carga (el trait `Viewer` no entrega `&mut Renderer` a `update`), así que un
//!   cambio de geometría exige reabrir el visor; el panel lo avisa.
//!
//! Banderas (detrás del mapa): `--report F.txt`, `--tab mundo|datos|entidad|jugador|informe`, `--select NOMBRE`,
//! `--hide capa,capa` (models terrain water fog sky light collision lights triggers spawns sound labels props),
//! `--measure A,B`, `--player [NOMBRE|x,y,z]`, `--find-gaps [PASO]`.
//! No hay selección por clic en la escena: el visor no recibe la cámara del shell (ver el informe de la pista).

#[path = "map_check.rs"]
pub mod check;

use crate::camera::CameraKind;
use crate::input::FrameInput;
use crate::panel::{ListEvent, ListState, Panel};
use crate::viewer::{Frame, Label3d, LoadCtx, Viewer};
use check::{CheckInput, Gap, Issue, Sev};
use collide::{CollisionWorld, Controller, InstancedColliders, TriMesh, TriSource};
use glam::{Mat4, Quat, Vec3};
use render::debug_draw::{DebugDraw, BLUE, GRAY, GREEN, RED, WHITE, YELLOW};
use render::map::MapScene;
use render::{Instance, Light, Renderer};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use world::math::Vec3 as MV;
use world::{Entity, Kind, Shape, World};

const TABS: [&str; 5] = ["Mundo", "Datos", "Entidad", "Jugador", "Informe"];
/// Nombres de capa para `--hide`.
#[cfg(test)]
const LAYER_NAMES: [&str; 13] = ["models", "terrain", "water", "fog", "sky", "light", "collision", "lights", "triggers", "spawns", "sound", "labels", "props"];
/// Tope de triángulos dibujados como aristas por cada tipo de colisión.
/// Caracteres que caben en una línea del panel.
const DIM_W: usize = 17;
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
}
impl Default for Layers {
    fn default() -> Self {
        Layers { models: true, terrain: true, water: true, fog: true, sky: true, light: true, collision: false, lights: false, triggers: false, spawns: false, sound: false, labels: false, props: false }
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
        v.path = path.to_path_buf();
        v.base = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        v.world = World::parse(&src).map_err(|e| e.to_string())?;
        v.mtime = std::fs::metadata(path).and_then(|x| x.modified()).ok();
        v.d = derive(&v.world, None, true);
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
    }

    /// Texto del informe de validación.
    pub fn report_text(&self) -> String {
        check::report(&self.world.name, &self.issues)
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
                let sel = self.selected.and_then(|i| self.d.items.get(i)).map(|i| i.name.clone());
                self.world = w;
                self.lights_from_world = true;
                self.d = derive(&self.world, self.scene.as_ref(), true);
                self.selected = sel.and_then(|n| self.d.items.iter().position(|i| i.name == n));
                self.refresh_bounds();
                self.revalidate();
                self.reloads += 1;
                self.reload_msg = format!("recargado ({} veces); la geometria sigue siendo la de la carga", self.reloads);
                true
            }
            Err(e) => {
                self.reload_msg = format!("recarga fallida (se conserva el mapa anterior): {e}");
                false
            }
        }
    }

    fn select_name(&mut self, n: &str) -> bool {
        match self.d.items.iter().position(|i| i.name == n) {
            Some(i) => {
                self.selected = Some(i);
                self.list.selected = i;
                true
            }
            None => false,
        }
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
        if let Some(t) = cli.flag("--tab") {
            self.tab = t.parse::<usize>().ok().or_else(|| TABS.iter().position(|x| x.eq_ignore_ascii_case(&t))).unwrap_or(0).min(TABS.len() - 1);
        }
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

    fn load(&mut self, ctx: &mut LoadCtx, path: &Path) -> Result<(), String> {
        let mut v = MapViewer::open_data(path)?;
        v.has_gamedata = ctx.cli.gamedata.is_some();
        let scene = render::map::load_map(ctx.renderer, &mut ctx.assets, &v.world, &v.base);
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
        wire_edges((0..n_static).map(|i| statics.triangle(i).map(g)), n_static, WIRE_CAP, &mut v.static_lines);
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
                    v.inst_lines.extend([(a, b), (b, c), (c, a)]);
                }
                k += 1;
            }
        }
        v.col_tris = n_static + n_inst;
        v.col_models = scene.col_models.len();
        v.col = Some(CollisionWorld::new(statics, inst));
        println!("mapa '{}': {} instancias, {} triángulos de colisión estáticos + {} instancias de colisión, {} luces, {} spawns, {} triggers", scene.name, scene.instances.len(), n_static, scene.col_instances.len(), scene.lights.len(), scene.spawns.len(), scene.triggers.len());
        v.d = derive(&v.world, Some(&scene), false);
        v.scene = Some(scene);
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
        let low = self.bounds.map_or(-100.0, |b| b.0.y) - 30.0;
        let Some(pl) = &mut self.player else { return };
        let ax = |p: &str, n: &str| input.held(p) as i32 as f32 - input.held(n) as i32 as f32;
        let mv = MV::new(ax("right", "left") * 4.0, 0.0, ax("down", "up") * 4.0);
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
        if let Some(it) = self.selected.and_then(|i| self.d.items.get(i)) {
            dbg.cross(it.pos, 0.6, WHITE);
            dbg.circle(it.pos, Vec3::Y, 0.8, 24, WHITE);
            label(it.pos + Vec3::Y * 1.0, format!("> {}", it.name), WHITE);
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
        p.tabs(&TABS, &mut self.tab);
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
                p.separator();
                p.dim_label(&format!("{} luces {} triggers", self.d.lights.len(), self.d.triggers.len()));
                p.dim_label(&format!("{} spawns {} emisores", self.d.spawns.len(), self.d.emitters.len()));
            }
            2 => {
                let names: Vec<String> = self.d.items.iter().map(|i| trunc(&format!("{} {}", i.tag, i.name), 20)).collect();
                if p.list(&names, &mut self.list, 4) != ListEvent::None {
                    self.selected = Some(self.list.selected).filter(|i| *i < names.len());
                }
                if let Some(it) = self.selected.and_then(|i| self.d.items.get(i)).cloned() {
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
                    for l in describe(&self.world, it).iter().flat_map(|l| wrap(l, DIM_W).into_iter().take(2)).take(11) {
                        p.dim_label(&l);
                    }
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
        let _ = Duration::ZERO;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
