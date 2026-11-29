//! Visor de modelos (`.glb`, `.gltf`, `.obj`): inspección, animación, depuración, estadísticas y comparación A/B.
//!
//! * Carga con el crate `gltf` (y `gltf::obj`) y sube las mallas con `Renderer::load_gltf`; las mallas con piel se posan con
//!   las paletas de `gltf::skin`, exactamente igual que el render de mapas (`GltfModel::pose`).
//! * Panel con cinco pestañas: **Datos** (mallas, materiales, nodos jerárquicos, huesos), **Anim** (clips, barra de tiempo,
//!   reproducir/pausa/espacio, velocidad, bucle, un fotograma adelante/atrás), **Vista** (esqueleto y nombres, normales,
//!   tangentes, caja y esfera, ejes, reglas en metros, alambre, solo colisión `COL_*`, iluminación del motor/estudio/neutra,
//!   fondo, plato giratorio), **Stats** ([`stats`]) y **A/B**.
//! * Cámara (Vista > Camara, [`cam`]): orbital (la libre del shell), frontal, lateral e isométrica, con o sin ortográfica,
//!   por transición suave con `camera::CameraRig`. Banderas `--cam-mode` y `--cam-ortho [ALTO]`.
//! * Comparar A/B: `viewer a.glb --compare b.glb` coloca ambos lado a lado con UNA cámara compartida (la sincronía de cámara
//!   es por construcción) y la misma línea de tiempo (por nombre de clip o índice; opcionalmente por fase). Muestra la
//!   diferencia de AABB y de recuentos.
//! * Banderas (detrás del modelo): `--compare F`, `--clip N|NOMBRE`, `--time S`, `--pause`, `--play`, `--speed X`,
//!   `--debug lista` (`skeleton,names,normals,tangents,aabb,sphere,axes,ruler,wire,hide-solid`), `--light motor|estudio|neutra`,
//!   `--bg 0..1` (gris; sin esta bandera el motor usa su cielo), `--col hide|all|only`, `--turntable`, `--ab a|b|ab`.
//!   Ejemplo: `viewer m.glb --headless --screenshot o.png --debug skeleton,names --clip Bend --time 1`.

use crate::camera::CameraKind;
#[path = "model_cam.rs"]
pub mod cam;
use crate::input::FrameInput;
use pose::PosedPrim;
use stats::{fmt_bytes, Stats, StatsDiff};
use crate::panel::{ListEvent, ListState, Panel};
use crate::shell::grid_for;
use crate::viewer::{Frame, Label3d, LoadCtx, Viewer};
use glam::{Mat4, Vec3};
use gltf::Scene;
use render::debug_draw::{DebugDraw, BLUE, GRAY, GREEN, RED, WHITE, YELLOW};
use render::gltf_scene::{is_collision_name, pose_instances, GltfModel, GltfOptions};
use render::{Env, Instance, Renderer, Stages};
use std::path::Path;

#[path = "model_pose.rs"]
pub mod pose;
#[path = "model_stats.rs"]
pub mod stats;
#[path = "model_synth.rs"]
pub mod synth;

/// Un modelo cargado (A o B).
struct Doc {
    name: String,
    scene: Scene,
    gm: GltfModel,
    stats: Stats,
    /// Desplazamiento en X para ponerlo junto al otro.
    offset: Vec3,
    /// Matrices de mundo de los nodos en la pose actual.
    world: Vec<gltf::Mat4>,
    /// Matriz de modelo (desplazamiento + giro) de este fotograma.
    root: Mat4,
    /// Matriz de cada instancia rígida en la pose actual.
    xf: Vec<Mat4>,
}

impl Doc {
    fn load(r: &mut Renderer, path: &Path) -> Result<Doc, String> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let scene = if ext == "obj" { gltf::obj::load_obj(path) } else { gltf::Gltf::load(path) }.map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Doc::from_scene(r, path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned()), scene))
    }
    fn from_scene(r: &mut Renderer, name: String, scene: Scene) -> Doc {
        let gm = r.load_gltf(&scene, GltfOptions { hide_collision: false });
        let stats = Stats::compute(&scene);
        let world = scene.pose_world(None, 0.0);
        Doc { name, scene, gm, stats, offset: Vec3::ZERO, world, root: Mat4::IDENTITY, xf: Vec::new() }
    }
    fn rest(&self) -> (Vec3, Vec3) {
        (Vec3::from(self.stats.min), Vec3::from(self.stats.max))
    }
    fn center(&self) -> Vec3 {
        let (lo, hi) = self.rest();
        Vec3::new((lo.x + hi.x) * 0.5, 0.0, (lo.z + hi.z) * 0.5)
    }
}

/// Modo de las mallas de colisión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColMode {
    Hide,
    All,
    Only,
}

/// Visor de modelos.
pub struct ModelViewer {
    docs: Vec<Doc>,
    tab: usize,
    sub_data: usize,
    sub_view: usize,
    lists: [ListState; 5],
    // animación
    /// 0 = reposo; i+1 = clip i del modelo A.
    clip: usize,
    time: f32,
    playing: bool,
    speed: f32,
    looping: bool,
    by_phase: bool,
    prev_space: bool,
    // vista
    skeleton: bool,
    names: bool,
    normals: bool,
    tangents: bool,
    aabb: bool,
    sphere: bool,
    axes: bool,
    ruler: bool,
    wire: bool,
    solid: bool,
    normal_len: f32,
    light: usize,
    bg: f32,
    bg_sky: bool,
    col: ColMode,
    turntable: bool,
    yaw: f32,
    ab_view: usize,
    stats_doc: usize,
    file: String,
    /// Vista elegida (orbital/frontal/lateral/isométrica) y su transición; `cam_hint` es la última cámara del shell.
    view: cam::ModelCam,
    cam_hint: Option<render::Camera>,
}

impl Default for ModelViewer {
    fn default() -> Self {
        ModelViewer {
            docs: Vec::new(), tab: 0, sub_data: 0, sub_view: 0, lists: Default::default(), clip: 0, time: 0.0, playing: true, speed: 1.0, looping: true,
            by_phase: false, prev_space: false, skeleton: false, names: false, normals: false, tangents: false, aabb: false, sphere: false, axes: false,
            ruler: false, wire: false, solid: true, normal_len: 0.08, light: 0, bg: 0.18, bg_sky: true, col: ColMode::Hide, turntable: false, yaw: 0.0,
            ab_view: 0, stats_doc: 0, file: String::new(), view: Default::default(), cam_hint: None,
        }
    }
}

const FRAME_STEP: f32 = 1.0 / 30.0;
const MAX_EDGES: usize = 60_000;
const MAX_VECTORS: usize = 2_500;

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}~", s.chars().take(n.saturating_sub(1)).collect::<String>())
    }
}

fn v3(v: [f32; 3]) -> String {
    format!("{:.2},{:.2},{:.2}", v[0], v[1], v[2])
}

impl ModelViewer {
    /// Número de documentos visibles según el selector A/B.
    fn visible(&self) -> Vec<usize> {
        match (self.docs.len(), self.ab_view) {
            (n, _) if n < 2 => (0..n).collect(),
            (_, 1) => vec![0],
            (_, 2) => vec![1],
            _ => vec![0, 1],
        }
    }

    fn keep_node(&self) -> impl Fn(&str) -> bool {
        let col = self.col;
        move |n: &str| match col {
            ColMode::Hide => !is_collision_name(n),
            ColMode::All => true,
            ColMode::Only => is_collision_name(n),
        }
    }

    /// Clip de `doc` para el clip elegido en A: mismo nombre, o mismo índice.
    fn clip_for(&self, di: usize) -> Option<usize> {
        if self.clip == 0 {
            return None;
        }
        let a = self.docs.first()?.scene.animations.get(self.clip - 1)?;
        if di == 0 {
            return Some(self.clip - 1);
        }
        let d = self.docs.get(di)?;
        d.scene.animations.iter().position(|x| x.name == a.name).or_else(|| (self.clip - 1 < d.scene.animations.len()).then_some(self.clip - 1))
    }

    fn duration(&self) -> f32 {
        self.clip_for(0).and_then(|c| self.docs[0].scene.animations.get(c)).map_or(0.0, |a| a.duration)
    }

    /// Tiempo de muestreo de `di` (por fase si se pide y las duraciones difieren).
    fn time_for(&self, di: usize) -> f32 {
        let (Some(ca), Some(cd)) = (self.clip_for(0), self.clip_for(di)) else { return self.time };
        let (da, dd) = (self.docs[0].scene.animations[ca].duration, self.docs[di].scene.animations[cd].duration);
        if self.by_phase && da > 0.0 && dd > 0.0 {
            self.time / da * dd
        } else {
            self.time
        }
    }

    fn lay_out(&mut self) {
        if self.docs.len() < 2 {
            if let Some(d) = self.docs.first_mut() {
                d.offset = Vec3::ZERO;
            }
            return;
        }
        let (a, b) = (self.docs[0].rest(), self.docs[1].rest());
        let gap = 0.25 * (a.1.x - a.0.x).max(b.1.x - b.0.x).max(0.5);
        self.docs[0].offset = Vec3::new(-gap * 0.5 - a.1.x, 0.0, 0.0);
        self.docs[1].offset = Vec3::new(gap * 0.5 - b.0.x, 0.0, 0.0);
    }

    fn env(&self) -> Env {
        let mut e = Env::default();
        let g = [self.bg; 3];
        match self.light {
            1 => {
                e.light_dir = [-0.4, 0.7, 0.6, 1.0];
                let l = &mut e.lighting;
                l.stages = Stages { sky: false, fog: false, ..Stages::ALL };
                l.sun_color = [2.6, 2.5, 2.4];
                l.fill_dir = [0.6, 0.3, -0.5];
                l.fill_color = [0.9, 1.0, 1.2];
                l.ambient_sky = [0.35, 0.37, 0.42];
                l.ambient_ground = [0.18, 0.17, 0.16];
                l.ibl_strength = 0.5;
                l.exposure = 0.5;
                e.clear = g;
            }
            2 => {
                e.light_dir = [0.0, 1.0, 0.3, 1.0];
                let l = &mut e.lighting;
                l.stages = Stages { pbr: true, light: true, ibl: false, shadows: false, fog: false, sky: false, tonemap: true };
                l.sun_color = [1.0; 3];
                l.fill_color = [0.7; 3];
                l.ambient_sky = [0.8; 3];
                l.ambient_ground = [0.6; 3];
                l.exposure = 0.55;
                e.clear = g;
            }
            _ => {
                if !self.bg_sky {
                    e.lighting.stages.sky = false;
                    e.clear = g;
                }
            }
        }
        e
    }

    fn apply_cli(&mut self, cli: &crate::cli::Cli) -> Result<(), String> {
        if let Some(m) = cli.flag("--cam-mode") {
            self.view.mode = cam::ViewMode::parse(&m).ok_or(format!("--cam-mode {m}: use orbital, frontal, lateral o isometrico"))?;
            self.tab = 2;
            self.sub_view = 2;
        }
        if cli.has_flag("--cam-ortho") {
            self.view.ortho = true;
            if let Some(h) = cli.flag("--cam-ortho") {
                if !h.starts_with("--") {
                    self.view.ortho_height = Some(h.parse::<f32>().map_err(|_| format!("--cam-ortho {h}: numero invalido"))?);
                }
            }
        }
        if let Some(c) = cli.flag("--clip") {
            self.clip = match c.parse::<usize>() {
                Ok(n) => n + 1,
                Err(_) => 1 + self.docs[0].scene.animations.iter().position(|a| a.name == c).ok_or(format!("--clip {c}: no hay un clip con ese nombre"))?,
            };
            if self.clip > self.docs[0].scene.animations.len() {
                return Err(format!("--clip {c}: el modelo solo tiene {} clips", self.docs[0].scene.animations.len()));
            }
        }
        crate::viewer::apply_tab_flag(cli, &mut self.tab, &TABS, &TABS);
        if let Some(t) = cli.flag("--time") {
            self.time = t.parse().map_err(|_| format!("--time {t}: número inválido"))?;
            self.playing = false;
        }
        if let Some(s) = cli.flag("--speed") {
            self.speed = s.parse().map_err(|_| format!("--speed {s}: número inválido"))?;
        }
        if cli.has_flag("--pause") {
            self.playing = false;
        }
        if cli.has_flag("--play") {
            self.playing = true;
        }
        if let Some(l) = cli.flag("--debug") {
            for k in l.split(',').map(str::trim).filter(|k| !k.is_empty()) {
                match k {
                    "skeleton" => self.skeleton = true,
                    "names" => self.names = true,
                    "normals" => self.normals = true,
                    "tangents" => self.tangents = true,
                    "aabb" => self.aabb = true,
                    "sphere" => self.sphere = true,
                    "axes" => self.axes = true,
                    "ruler" => self.ruler = true,
                    "wire" => self.wire = true,
                    "hide-solid" => self.solid = false,
                    _ => return Err(format!("--debug: `{k}` desconocido (skeleton names normals tangents aabb sphere axes ruler wire hide-solid)")),
                }
            }
        }
        if let Some(l) = cli.flag("--light") {
            self.light = match l.as_str() {
                "motor" => 0,
                "estudio" => 1,
                "neutra" => 2,
                _ => return Err(format!("--light {l}: use motor, estudio o neutra")),
            };
        }
        if let Some(b) = cli.flag("--bg") {
            self.bg = b.parse::<f32>().map_err(|_| format!("--bg {b}: número inválido"))?.clamp(0.0, 1.0);
            self.bg_sky = false;
        }
        if let Some(c) = cli.flag("--col") {
            self.col = match c.as_str() {
                "hide" => ColMode::Hide,
                "all" => ColMode::All,
                "only" => ColMode::Only,
                _ => return Err(format!("--col {c}: use hide, all u only")),
            };
        }
        self.turntable = cli.has_flag("--turntable");
        if let Some(a) = cli.flag("--ab") {
            self.ab_view = match a.as_str() {
                "ab" => 0,
                "a" => 1,
                "b" => 2,
                _ => return Err(format!("--ab {a}: use ab, a o b")),
            };
        }
        Ok(())
    }

    /// Geometría posada del documento `di` (solo si alguna vista la necesita).
    fn posed_of(&self, di: usize) -> Vec<PosedPrim> {
        let d = &self.docs[di];
        pose::posed(&d.scene, &d.world, d.root, self.keep_node())
    }

    fn debug_overlays(&self, bounds: Option<(Vec3, Vec3)>) -> (DebugDraw, Vec<Label3d>) {
        let mut dd = DebugDraw::new();
        let mut labels = Vec::new();
        let ext = bounds.map_or(1.0, |(lo, hi)| (hi - lo).max_element().max(1e-3));
        let need_posed = self.aabb || self.sphere || self.normals || self.tangents || self.wire;
        for di in self.visible() {
            let d = &self.docs[di];
            if self.docs.len() > 1 {
                let (lo, hi) = d.rest();
                labels.push(Label3d { pos: Vec3::new((lo.x + hi.x) * 0.5, hi.y + ext * 0.08, (lo.z + hi.z) * 0.5) + d.offset, text: format!("{}: {}", ["A", "B"][di.min(1)], short(&d.name, 22)), color: [1.0, 0.9, 0.4, 1.0] });
            }
            let posed = if need_posed { self.posed_of(di) } else { Vec::new() };
            if self.wire {
                for (a, b) in pose::edges(&d.scene, &posed, MAX_EDGES) {
                    dd.line(a, b, [0.85, 0.9, 1.0, 1.0]);
                }
            }
            if self.aabb || self.sphere {
                if let Some((lo, hi)) = pose::aabb(&posed) {
                    if self.aabb {
                        dd.aabb(lo, hi, if di == 0 { YELLOW } else { [1.0, 0.55, 0.2, 1.0] });
                    }
                    if self.sphere {
                        let (c, rad) = crate::camera::aabb_sphere(lo, hi);
                        for n in [Vec3::X, Vec3::Y, Vec3::Z] {
                            dd.circle(c, n, rad, 48, [0.6, 0.8, 1.0, 1.0]);
                        }
                    }
                }
            }
            if self.normals {
                for (a, b) in pose::vectors(&posed, false, ext * self.normal_len, MAX_VECTORS) {
                    dd.line(a, b, BLUE);
                }
            }
            if self.tangents {
                for (a, b) in pose::vectors(&posed, true, ext * self.normal_len, MAX_VECTORS) {
                    dd.line(a, b, RED);
                }
            }
            if self.axes {
                dd.gizmo(d.root, ext * 0.4);
            }
            if self.skeleton || self.names {
                for si in 0..d.scene.skins.len() {
                    let (joints, bones) = pose::skeleton(&d.scene, si, &d.world, d.root);
                    if self.skeleton {
                        for (a, b) in bones {
                            dd.arrow(a, b, YELLOW);
                        }
                        for (_, p) in &joints {
                            dd.cross(*p, ext * 0.03, GREEN);
                        }
                    }
                    if self.names {
                        for (j, p) in joints.iter().take(64) {
                            labels.push(Label3d { pos: *p, text: short(&d.scene.nodes[*j].name, 16), color: WHITE });
                        }
                    }
                }
            }
        }
        if self.ruler {
            if let Some((lo, hi)) = bounds {
                let step = grid_for(bounds).2;
                for (k, (axis, col)) in [(Vec3::X, RED), (Vec3::Y, GREEN), (Vec3::Z, BLUE)].into_iter().enumerate() {
                    let len = hi[k] - lo[k];
                    let n = ((len / step).floor() as usize).min(80);
                    dd.line(lo, lo + axis * len, col);
                    let side = if k == 1 { Vec3::X } else { Vec3::Y } * (step * 0.12);
                    for i in 0..=n {
                        let p = lo + axis * (i as f32 * step);
                        dd.line(p - side, p + side, col);
                    }
                    labels.push(Label3d { pos: lo + axis * len, text: format!("{:.2} m", len), color: col });
                }
                labels.push(Label3d { pos: Vec3::new(lo.x, lo.y, hi.z), text: format!("casilla = {} m", step), color: GRAY });
            }
        }
        (dd, labels)
    }

    // ---- paneles
    fn data_lists(&self, di: usize) -> [Vec<String>; 4] {
        let d = &self.docs[di];
        let meshes = d.stats.primitives.iter().enumerate().map(|(i, p)| format!("{i:>2} {} {}t{}", short(&p.name, 14), p.triangles, if p.skinned { " piel" } else { "" })).collect();
        let mats = d.scene.materials.iter().enumerate().map(|(i, m)| format!("{i:>2} {}", short(&m.name, 26))).collect();
        let mut nodes = Vec::new();
        fn walk(s: &Scene, n: usize, depth: usize, out: &mut Vec<String>) {
            let nd = &s.nodes[n];
            out.push(format!("{}{}{}{}", "  ".repeat(depth.min(6)), short(&nd.name, 18), if nd.mesh.is_some() { " M" } else { "" }, if nd.skin.is_some() { "S" } else { "" }));
            for &c in &nd.children {
                if c < s.nodes.len() && depth < 32 {
                    walk(s, c, depth + 1, out);
                }
            }
        }
        for &r in &d.scene.roots {
            walk(&d.scene, r, 0, &mut nodes);
        }
        let bones = d.scene.skins.iter().enumerate().flat_map(|(si, s)| s.joints.iter().enumerate().map(move |(ji, &j)| (si, ji, j))).map(|(si, ji, j)| format!("{si}.{ji:<2} {}", short(&d.scene.nodes[j].name, 24))).collect();
        [meshes, mats, nodes, bones]
    }

    fn data_detail(&self, di: usize, sub: usize, sel: usize) -> String {
        let d = &self.docs[di];
        match sub {
            0 => d.stats.primitives.get(sel).map_or(String::new(), |p| {
                let m = p.material.and_then(|m| d.scene.materials.get(m)).map_or("-", |m| m.name.as_str());
                format!("v{} mat {} {}{}", p.vertices, short(m, 12), if p.has_uv { "uv " } else { "" }, if p.has_tangents { "tan" } else { "" })
            }),
            1 => d.scene.materials.get(sel).map_or(String::new(), |m| {
                let tex = |i: Option<usize>| i.and_then(|i| d.scene.images.get(i)).map_or("-".to_string(), |im| format!("{}x{}", im.width, im.height));
                format!("rug {:.2} met {:.2} base {} nrm {}", m.roughness, m.metallic, tex(m.base_color_tex), tex(m.normal_tex))
            }),
            2 => String::new(),
            _ => String::new(),
        }
    }

    fn panel_data(&mut self, p: &mut Panel) {
        let di = 0;
        p.tabs(&["Mallas", "Mats", "Nodos", "Huesos"], &mut self.sub_data);
        let items = self.data_lists(di);
        let sub = self.sub_data.min(3);
        let st = &mut self.lists[sub];
        if items[sub].is_empty() {
            p.dim_label("(vacío)");
        } else if p.list(&items[sub], st, 6) == ListEvent::None {}
        let sel = self.lists[sub].selected;
        // node selection also shows its world position
        let detail = if sub == 2 {
            let mut order = Vec::new();
            fn walk(s: &Scene, n: usize, out: &mut Vec<usize>) {
                out.push(n);
                for &c in &s.nodes[n].children {
                    if c < s.nodes.len() && out.len() < 100_000 {
                        walk(s, c, out);
                    }
                }
            }
            for &r in &self.docs[di].scene.roots {
                walk(&self.docs[di].scene, r, &mut order);
            }
            order.get(sel).map_or(String::new(), |&n| {
                let w = self.docs[di].world[n];
                format!("pos {}", v3([w[3][0], w[3][1], w[3][2]]))
            })
        } else {
            self.data_detail(di, sub, sel)
        };
        p.dim_label(&detail);
        let s = &self.docs[di].stats;
        p.dim_label(&format!("{} mallas {} mats {} nodos {} huesos", s.primitives.len(), s.materials, s.nodes, s.bones));
    }

    fn panel_anim(&mut self, p: &mut Panel) {
        let Some(a) = self.docs.first() else { return };
        let mut items = vec!["Reposo".to_string()];
        items.extend(a.scene.animations.iter().enumerate().map(|(i, c)| format!("{} {} {:.2}s", i, short(&c.name, 16), c.duration)));
        let mut st = ListState { selected: self.clip, scroll: self.lists[4].scroll };
        if p.list(&items, &mut st, 4) != ListEvent::None {
            self.clip = st.selected;
            self.time = 0.0;
        }
        self.lists[4].scroll = st.scroll;
        let dur = self.duration();
        if dur > 0.0 {
            let mut t = self.time;
            if p.slider(&format!("t {:.2}/{:.2}s f{}", self.time, dur, (self.time / FRAME_STEP).round() as i32), &mut t, 0.0, dur) {
                self.time = t;
                self.playing = false;
            }
            let lbl = if self.playing { "Pausa (Espacio)" } else { "Reproducir (Espacio)" };
            if p.button(lbl) {
                self.playing = !self.playing;
            }
            if p.button("Fotograma -1") {
                self.playing = false;
                self.time = (self.time - FRAME_STEP).rem_euclid(dur);
            }
            if p.button("Fotograma +1") {
                self.playing = false;
                self.time = (self.time + FRAME_STEP).rem_euclid(dur);
            }
            p.slider("Velocidad", &mut self.speed, 0.1, 3.0);
            p.checkbox("Bucle", &mut self.looping);
        } else {
            p.dim_label("Sin clip: pose de reposo");
        }
    }

    fn panel_view(&mut self, p: &mut Panel) {
        p.tabs(&["Debug", "Escena", "Camara"], &mut self.sub_view);
        if self.sub_view == 2 {
            let mut i = self.view.mode.index();
            if p.tabs(&cam::ViewMode::LABELS, &mut i) {
                self.view.mode = cam::ViewMode::ALL[i];
            }
            p.checkbox("Ortografica", &mut self.view.ortho);
            p.dim_label(if self.view.mode == cam::ViewMode::Orbital { "Raton: camara libre" } else { "Vista fija (Orbital la suelta)" });
            if self.view.in_transition() {
                p.dim_label("transicion...");
            }
        } else if self.sub_view == 0 {
            p.checkbox("Esqueleto", &mut self.skeleton);
            p.checkbox("Nombres de huesos", &mut self.names);
            p.checkbox("Normales", &mut self.normals);
            p.checkbox("Tangentes", &mut self.tangents);
            p.checkbox("AABB", &mut self.aabb);
            p.checkbox("Esfera", &mut self.sphere);
            p.checkbox("Ejes del modelo", &mut self.axes);
            p.checkbox("Reglas en metros", &mut self.ruler);
            p.checkbox("Alambre", &mut self.wire);
        } else {
            let mut l = self.light;
            if p.tabs(&["Motor", "Estudio", "Neutra"], &mut l) {
                self.light = l;
            }
            let mut c = self.col as usize;
            if p.tabs(&["Sin COL", "Con COL", "Solo COL"], &mut c) {
                self.col = [ColMode::Hide, ColMode::All, ColMode::Only][c];
            }
            p.checkbox("Sólido", &mut self.solid);
            p.checkbox("Plato giratorio", &mut self.turntable);
            p.checkbox("Cielo del motor", &mut self.bg_sky);
            p.slider("Fondo gris", &mut self.bg, 0.0, 1.0);
            p.slider("Largo normales", &mut self.normal_len, 0.01, 0.3);
        }
    }

    fn panel_stats(&mut self, p: &mut Panel) {
        if self.docs.len() > 1 {
            p.tabs(&["A", "B"], &mut self.stats_doc);
        }
        let Some(d) = self.docs.get(self.stats_doc.min(self.docs.len().saturating_sub(1))) else { return };
        let s = &d.stats;
        p.label(&format!("{} tris  {} verts", s.triangles, s.vertices));
        p.label(&format!("{} mats  {} texturas", s.materials, s.textures.len()));
        for t in s.textures.iter().take(2) {
            p.dim_label(&format!("{} {}x{} {}", short(&t.name, 12), t.width, t.height, fmt_bytes(t.bytes)));
        }
        p.label(&format!("Memoria {}", fmt_bytes(s.memory_bytes())));
        p.label(&format!("{} huesos  infl. max {}", s.bones, s.max_influence));
        p.dim_label(&format!("Tam {}", v3(s.size())));
        let mut shown = 0;
        for (n, txt) in [(s.max_influence.saturating_sub(4), "! >4 influencias".to_string()), (s.bad_weight_sum, format!("! pesos != 1: {}", s.bad_weight_sum)), (s.uv_outside, format!("! UV fuera [0,1]: {}", s.uv_outside)), (s.normals_degenerate + s.normals_missing, format!("! normales malas: {}", s.normals_degenerate + s.normals_missing)), (s.triangles_degenerate, format!("! tris degenerados: {}", s.triangles_degenerate))] {
            if n > 0 && shown < 3 {
                p.label(&txt);
                shown += 1;
            }
        }
        if s.warnings.is_empty() {
            p.dim_label("Sin avisos");
        }
    }

    fn panel_ab(&mut self, p: &mut Panel) {
        if self.docs.len() < 2 {
            p.dim_label("Un solo modelo.");
            p.dim_label("Use --compare OTRO.glb");
            return;
        }
        p.tabs(&["A y B", "Solo A", "Solo B"], &mut self.ab_view);
        p.checkbox("Sincronia por fase", &mut self.by_phase);
        let (a, b) = (&self.docs[0], &self.docs[1]);
        p.dim_label(&format!("A {}", short(&a.name, 28)));
        p.dim_label(&format!("B {}", short(&b.name, 28)));
        let d = StatsDiff::between(&a.stats, &b.stats);
        let sg = |x: i64| format!("{x:+}");
        p.label(&format!("tris {}  verts {}", sg(d.triangles), sg(d.vertices)));
        p.label(&format!("mats {}  tex {}  huesos {}", sg(d.materials), sg(d.textures), sg(d.bones)));
        p.label(&format!("memoria {} B", sg(d.memory)));
        p.label(&format!("AABB {:+.2},{:+.2},{:+.2}", d.size[0], d.size[1], d.size[2]));
        p.dim_label(&format!("clips {} / {}", a.scene.animations.len(), b.scene.animations.len()));
    }
}

/// Pestañas del panel (`--tab` acepta nombre o número desde 0).
const TABS: [&str; 5] = ["Datos", "Anim", "Vista", "Stats", "A/B"];

impl Viewer for ModelViewer {
    fn name(&self) -> &'static str {
        "model"
    }
    fn camera_kind(&self) -> CameraKind {
        CameraKind::Orbit
    }
    fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for di in self.visible() {
            let d = &self.docs[di];
            if d.stats.min[0] > d.stats.max[0] {
                continue;
            }
            let (a, b) = d.rest();
            lo = lo.min(a + d.offset);
            hi = hi.max(b + d.offset);
        }
        (lo.x <= hi.x).then_some((lo, hi))
    }
    fn camera_hint(&mut self, cam: &render::Camera, _size: (u32, u32)) {
        if self.view.camera().is_none() {
            self.cam_hint = Some(*cam);
        }
    }
    fn camera_override(&self) -> Option<render::Camera> {
        self.view.camera()
    }
    fn load(&mut self, ctx: &mut LoadCtx, path: &Path) -> Result<(), String> {
        self.file = path.display().to_string();
        self.docs.push(Doc::load(ctx.renderer, path)?);
        if let Some(b) = ctx.cli.flag("--compare") {
            self.docs.push(Doc::load(ctx.renderer, Path::new(&b))?);
        }
        self.lay_out();
        self.apply_cli(ctx.cli)?;
        if self.docs[0].scene.animations.is_empty() {
            self.playing = false;
        } else if self.clip == 0 && ctx.cli.flag("--clip").is_none() {
            self.clip = 1;
        }
        Ok(())
    }
    fn update(&mut self, dt: f32, input: &FrameInput) {
        let (b, from) = (self.bounds(), self.cam_hint);
        self.view.update(dt, b, from.as_ref());
        let space = input.held("space");
        if space && !self.prev_space && self.duration() > 0.0 {
            self.playing = !self.playing;
        }
        self.prev_space = space;
        let dur = self.duration();
        if self.playing && dur > 0.0 {
            self.time += dt * self.speed;
            if self.looping {
                self.time = self.time.rem_euclid(dur);
            } else if self.time >= dur {
                self.time = dur;
                self.playing = false;
            }
        }
        if self.turntable {
            self.yaw = (self.yaw + dt * 0.6).rem_euclid(std::f32::consts::TAU);
        }
    }
    fn draw(&mut self, r: &Renderer) -> Frame<'_> {
        if self.docs.is_empty() {
            return Frame::empty();
        }
        // 1. pose de cada modelo
        for di in 0..self.docs.len() {
            let (clip, t) = (self.clip_for(di), self.time_for(di));
            let yaw = if self.turntable { self.yaw } else { 0.0 };
            let d = &mut self.docs[di];
            let c = d.center();
            d.root = Mat4::from_translation(d.offset) * Mat4::from_translation(c) * Mat4::from_rotation_y(yaw) * Mat4::from_translation(-c);
            let Doc { scene, gm, root, .. } = d;
            let anim = clip.and_then(|i| scene.animations.get(i));
            gm.pose(r, scene, anim, t, *root);
            d.world = d.scene.pose_world(anim_of(&d.scene, clip), t);
            d.xf = pose_instances(&d.scene, &d.gm.instances, anim_of(&d.scene, clip), t, d.root);
        }
        // 2. depuración
        let (debug, labels) = self.debug_overlays(self.bounds());
        // 3. instancias
        let mut instances: Vec<Instance<'_>> = Vec::new();
        if self.solid {
            let keep = self.keep_node();
            for di in self.visible() {
                let d = &self.docs[di];
                for (i, inst) in d.gm.instances.iter().enumerate() {
                    if keep(&inst.name) {
                        instances.push(Instance { model: &d.gm.meshes[inst.mesh], xf: if inst.skin.is_some() { None } else { Some(d.xf[i]) } });
                    }
                }
            }
        }
        Frame { instances, lights: Vec::new(), env: self.env(), debug, labels }
    }
    fn panel(&mut self, p: &mut Panel) {
        p.tabs(&TABS, &mut self.tab);
        if self.docs.is_empty() {
            return;
        }
        match self.tab {
            0 => self.panel_data(p),
            1 => self.panel_anim(p),
            2 => self.panel_view(p),
            3 => self.panel_stats(p),
            _ => self.panel_ab(p),
        }
    }
}

fn anim_of(scene: &Scene, clip: Option<usize>) -> Option<&gltf::Animation> {
    clip.and_then(|i| scene.animations.get(i))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Cli;

    fn cli(extra: &str) -> Cli {
        let mut a = vec!["x.glb".to_string()];
        a.extend(extra.split_whitespace().map(String::from));
        Cli::parse(&a).unwrap()
    }
    fn viewer_with(scene_bytes: &[Vec<u8>]) -> ModelViewer {
        let mut v = ModelViewer::default();
        for (i, b) in scene_bytes.iter().enumerate() {
            let sc = gltf::Gltf::from_slice(b, None).unwrap();
            let stats = Stats::compute(&sc);
            // sin GPU: se rellena a mano un documento sin modelos subidos
            v.docs.push(Doc { name: format!("m{i}.glb"), world: sc.pose_world(None, 0.0), scene: sc, gm: GltfModel { meshes: Vec::new(), instances: Vec::new(), textures_ok: 0, skinned: Vec::new() }, stats, offset: Vec3::ZERO, root: Mat4::IDENTITY, xf: Vec::new() });
        }
        v.lay_out();
        v
    }

    #[test]
    fn banderas_se_interpretan() {
        let mut v = viewer_with(&[synth::skinned_column()]);
        v.apply_cli(&cli("--clip Twist --time 0.5 --debug skeleton,names,normals --light estudio --bg 0.3 --col only --turntable --ab b")).unwrap();
        assert_eq!(v.clip, 2);
        assert!(!v.playing && (v.time - 0.5).abs() < 1e-6);
        assert!(v.skeleton && v.names && v.normals && !v.wire);
        assert_eq!((v.light, v.col, v.turntable, v.ab_view), (1, ColMode::Only, true, 2));
        assert!(v.apply_cli(&cli("--debug zzz")).is_err());
        assert!(v.apply_cli(&cli("--clip Nada")).is_err());
        assert!(v.apply_cli(&cli("--light x")).is_err());
        assert!(v.apply_cli(&cli("--clip 7")).is_err());
    }
    #[test]
    fn ab_coloca_lado_a_lado_y_sincroniza_clips() {
        let mut v = viewer_with(&[synth::skinned_column(), synth::skinned_column_v2()]);
        let (a, b) = (v.docs[0].rest(), v.docs[1].rest());
        assert!(a.1.x + v.docs[0].offset.x < b.0.x + v.docs[1].offset.x, "sin solaparse");
        let (lo, hi) = v.bounds().unwrap();
        assert!(hi.x - lo.x > (a.1.x - a.0.x) * 2.0);
        v.ab_view = 2;
        let (lo2, _) = v.bounds().unwrap();
        assert!(lo2.x > lo.x);
        v.clip = 2; // Twist, 1 s
        assert_eq!(v.clip_for(1), Some(1));
        v.time = 0.5;
        assert!((v.time_for(1) - 0.5).abs() < 1e-6);
        assert_eq!(v.duration(), 1.0);
        v.clip = 0;
        assert_eq!(v.clip_for(0), None);
    }
    #[test]
    fn superposiciones_de_depuracion() {
        let mut v = viewer_with(&[synth::skinned_column()]);
        v.skeleton = true;
        v.names = true;
        v.aabb = true;
        v.ruler = true;
        v.wire = true;
        v.normals = true;
        v.sphere = true;
        for d in &mut v.docs {
            d.world = d.scene.pose_world(None, 0.0);
        }
        let b = v.bounds();
        let (dd, labels) = v.debug_overlays(b);
        assert!(dd.len() > 100);
        assert!(labels.iter().any(|l| l.text == "J0") && labels.iter().any(|l| l.text.ends_with(" m")) && labels.iter().any(|l| l.text.starts_with("casilla")));
        let (dd0, l0) = viewer_with(&[synth::skinned_column()]).debug_overlays(b);
        assert!(dd0.is_empty() && l0.is_empty());
    }
    #[test]
    fn la_ventana_de_datos_lista_todo() {
        let v = viewer_with(&[synth::skinned_column()]);
        let [meshes, mats, nodes, bones] = v.data_lists(0);
        assert_eq!((meshes.len(), mats.len(), bones.len()), (2, 2, 2));
        assert!(nodes.iter().any(|n| n.starts_with("  J1")), "J1 sangrado bajo J0: {nodes:?}");
        assert!(meshes[0].contains("piel"));
    }
}
