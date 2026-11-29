//! Uso: app <mapa.dmap> [--headless | --window] [--screenshot out.png] [--frames N] [--script "w@0-2;space@2.5-2.6"] [--size AxB] [--gamedata dir]
//!   Sin --screenshot ni --headless abre una ventana (WASD mover, ratón cámara, Espacio salto, Esc salir,
//!   F1 sombras, F2 niebla, F3 inspector (superposición con fps, ms por pasada, recuentos, cámara y calidad), F4 bloom, F5 modo noche,
//!   F6 luces, F7 cámara libre: WASD vuela, Espacio sube, Shift baja).
//!   --events guion.ev (feature `events`): eventos de juego; los triggers del mapa disparan `when trigger NOMBRE` (ver crate `events`).
//!   Los `say`/`choice` salen en pantalla (crate `ui`; Enter/Espacio/E confirman, flechas o W/S eligen, X o Retroceso cancelan, el mando
//!   usa cruceta y botones) y bloquean el movimiento; `--events-console` los imprime por consola y elige siempre la primera opción.
//!   Con eventos: --ui-theme tema.dtheme, --ui-font fuente.ttf (sin ella, fuente bitmap incrustada) y --hud VAR=MAX (barra de una variable).
//!   --companion ID [--companion-idle ANIM] [--companion-run ANIM]: modelo con huesos que sigue al protagonista (sin la bandera no hay compañero;
//!   --no-companion lo desactiva).
//!   Interacción: la tecla E (o el botón de acción) junto a un trigger del mapa con `prop interact true` dispara `when interact EVENTO` (ver `app::interact`).
//!   Audio (feature `audio`, crate `audio`; con `device` sale por el altavoz, sin ella solo a WAV/nulo): --audio-null (por defecto en --headless),
//!   --audio-wav fichero.wav (escribe el audio de la sesión), --music [ID=]ruta y --sfx [ID=]ruta (pistas que da el juego; solo se registran: las inicia un guion
//!   o --music-autoplay, que hace sonar la primera en bucle), --audio-ui move=ID,confirm=ID,cancel=ID, --bus-volume BUS=N. Entidades con `prop sound ID` suenan en 3D (ver `app::audio_glue`);
//!   con --events los guiones tienen play/music/stop_music/volume.
//!   --overlay: el inspector arranca visible (también sale en --screenshot y --headless).
//!   Luces/postproceso por línea de órdenes: --night --no-lights --no-tiles --lights N --no-bloom --bloom x --exposure x
//!   --saturation x --contrast x --tint r,g,b (ver `render::FrameOpts`).
//!   --headless: sin ventana; simula N fotogramas (60 Hz, por defecto 300), imprime la posición cada medio segundo
//!   y los triggers, y guarda --screenshot (render fuera de pantalla). --window con --screenshot/--frames abre la ventana,
//!   corre N fotogramas, guarda la captura y sale. Entrada via crate `input` (teclado/raton; mando con la feature `gamepad`).
//!   --bench N (headless): mide N fotogramas fuera de pantalla.
//!   --render-all (headless): renderiza cada paso de la simulacion (la captura final ya parte con caches calientes).
//!   --record DIR --path ruta.txt [--fps 30]: graba un vídeo (PNG numerados) con cámara cinematográfica; cada línea de la ruta es
//!   `t x y z tx ty tz [fov_grados]` (ojo y objetivo; interpolación Catmull-Rom). Con ffmpeg: -framerate 30 -i DIR/f_%05d.png.
//!   Cámara (crate `camera`, ver `app::cam_glue`): --camera third|first|fixed|side|iso, --cam-dist M, --cam-height M, --cam-fov GRADOS,
//!   --cam-shoulder left|right|M, --cam-ortho ALTO, --cam-show-self, --cam-paths rutas.txt (`campath 1`). Zonas: triggers con `prop camera ZONA`;
//!   con --events los guiones tienen camera, camera_zone, camera_cut, camera_push/pop, camera_shake, camera_fov, camera_look, camera_path, camera_wait, camera_roll.
//!   --script: ver `app::script` (teclas simuladas por tiempo, p. ej. avanzar 2 s).
use app::game::{Game, Input};
use app::script::Script;
use glam::{Mat4, Vec3};
use render::map::{self, MapScene};
use render::{assets::Assets, inspector::{draw_inspector, InspectorData}, Overlay, png::encode_png, proc::MeshBuilder, Env, Extras, FrameOpts, Instance, Light, Model, Post, ProcMaterial, Renderer};
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

fn opt(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}

/// Configuración de la línea de órdenes.
struct Cfg {
    map: String,
    screenshot: Option<String>,
    frames: Option<u32>,
    script: Script,
    size: (u32, u32),
    gamedata: Option<String>,
    bench: Option<u32>,
    args: Vec<String>,
}

/// Compañero (modelo con huesos y dos animaciones: reposo y carrera) que sigue al protagonista.
struct Companion {
    model: Model,
    rest: Vec<anim::Pose>,
    parents: Vec<Option<u16>>,
    w_rest: Vec<Mat4>,
    idle: anim::Anim,
    run: anim::Anim,
    pos: Vec3,
    yaw: f32,
    moving: bool,
    frame: f32,
    /// Segundos que lleva quieto el protagonista.
    idle_t: f32,
    /// Sitio al que solo el compañero puede entrar: va ahí cuando el protagonista se queda cerca.
    lugar: Option<Vec3>,
}
const COMPANION_SCALE: f32 = 0.8;
const COMPANION_FACING: f32 = 0.0;

fn load_companion(r: &mut Renderer, assets: &mut Assets, id: &str, idle: &str, run: &str, pos: Vec3) -> Option<Companion> {
    let gdata = assets.read(&format!("{id}.geom"))?;
    let g = geom::Geom::parse(&gdata)?;
    let idle = anim::Anim::parse(&assets.read(&format!("{id}_{idle}.anim"))?)?;
    let run = anim::Anim::parse(&assets.read(&format!("{id}_{run}.anim"))?)?;
    let rest: Vec<anim::Pose> = g.joints.iter().map(|j| anim::Pose { quat: j.quat_xyzw, trans: j.trans, scale: j.scale }).collect();
    let parents: Vec<Option<u16>> = g.joints.iter().map(|j| j.parent).collect();
    let w_rest = render::skin::world_matrices(&rest, &parents);
    let model = r.load_model(&g, assets);
    Some(Companion { model, rest, parents, w_rest, idle, run, pos, yaw: 0.0, moving: false, frame: 0.0, idle_t: 0.0, lugar: None })
}

impl Companion {
    /// Sigue a `target` (suelo) con aceleración suave; devuelve si se mueve.
    fn follow(&mut self, target: Vec3, player: Vec3, dt: f32) {
        let mut to = Vec3::new(target.x - self.pos.x, 0.0, target.z - self.pos.z);
        let dist = to.length();
        if dist > 10.0 {
            self.pos.x = target.x;
            self.pos.z = target.z;
            to = Vec3::ZERO;
        }
        self.moving = dist > 0.35;
        if self.moving {
            let dir = to / dist;
            let speed = (dist * 2.2).clamp(0.6, 4.2);
            let step = (speed * dt).min(dist);
            self.pos.x += dir.x * step;
            self.pos.z += dir.z * step;
            let want = dir.x.atan2(dir.z);
            self.yaw = lerp_angle(self.yaw, want, (dt * 8.0).min(1.0));
        } else {
            let look = (player.x - self.pos.x).atan2(player.z - self.pos.z);
            self.yaw = lerp_angle(self.yaw, look, (dt * 3.0).min(1.0));
        }
        self.frame += dt * 30.0;
    }
    /// Escribe las paletas de huesos de este fotograma.
    fn pose(&self, r: &Renderer) {
        let an = if self.moving { &self.run } else { &self.idle };
        let f = self.frame % an.frames.max(1) as f32;
        let posed: Vec<anim::Pose> = (0..self.rest.len())
            .map(|i| {
                if i < an.tracks {
                    let (q, t, s) = an.sample(i, f);
                    anim::compose(&self.rest[i], &anim::Pose { quat: q, trans: t, scale: s }, anim::Order::RestDelta)
                } else {
                    self.rest[i]
                }
            })
            .collect();
        let w_anim = render::skin::world_matrices(&posed, &self.parents);
        let m = Mat4::from_translation(self.pos) * Mat4::from_rotation_y(self.yaw + COMPANION_FACING) * Mat4::from_scale(Vec3::splat(COMPANION_SCALE));
        let pal = render::skin::joint_palette(m, &w_anim, &self.w_rest);
        for (i, d) in self.model.draws.iter().enumerate() {
            if !d.palette.is_empty() {
                let mats: Vec<render::skin::Mat3x4> = d.palette.iter().map(|&j| pal.get(j as usize).map_or(render::skin::IDENTITY_3X4, render::skin::to_3x4)).collect();
                r.set_palette(&self.model, i, &mats);
            }
        }
    }
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let mut d = (b - a) % std::f32::consts::TAU;
    if d > std::f32::consts::PI { d -= std::f32::consts::TAU } else if d < -std::f32::consts::PI { d += std::f32::consts::TAU }
    a + d * t
}

/// Todo lo que no depende de la ventana: mapa, personaje y estado de F1/F2.
struct Session {
    /// Cambio de mapa pedido por un trigger `ir:mapa.dmap[@spawn]`.
    next: Option<(String, Option<String>)>,
    map_path: String,
    map: MapScene,
    companion: Option<Companion>,
    player: Model,
    /// Protagonista (GLB con piezas articuladas); si existe sustituye al cilindro provisional.
    hero: Option<render::gltf_scene::GltfModel>,
    walk: f32,
    last_xz: (f32, f32),
    game: Game,
    /// Enlace del anfitrión de comandos de cámara de los guiones con la cámara de este mapa.
    cam_link: app::cam_glue::CamLink,
    /// Efectos, NPCs y parámetros de animación del mapa; `fx_link` es lo que ven los comandos de los guiones.
    fx: std::rc::Rc<std::cell::RefCell<app::fx_glue::Fx>>,
    fx_link: app::fx_glue::FxLink,
    /// Cilindro provisional de los NPC y rejilla de `--nav-debug`.
    #[cfg(feature = "nav")]
    npc_model: Option<Model>,
    #[cfg(feature = "nav")]
    nav_debug: Vec<Model>,
    /// Opciones del jugador (`--settings`); sobreviven al cambio de mapa.
    #[cfg(all(feature = "settings", feature = "events"))]
    opts: Option<app::options_glue::OptionsGlue>,
    /// Textos por clave (`--strings`).
    #[cfg(feature = "i18n")]
    i18n: Option<i18n::I18n>,
    /// Los controles cambiaron: la ventana vuelca el perfil a sus teclas.
    controls_dirty: bool,
    env: Env,
    /// Entorno de día guardado mientras el modo noche está activo.
    day_env: Option<Env>,
    lights: Vec<Light>,
    lights_on: bool,
    post: Post,
    tiles: bool,
    /// Superposición del inspector: lista de dibujo, visibilidad (F3, `--overlay`) y fps medidos.
    overlay: Overlay,
    overlay_on: bool,
    fps: f32,
    fog: (f32, f32),
    t: f32,
    held: Input,
    frame: u32,
    /// Eventos de juego (`--events guion.ev`, feature `events`).
    #[cfg(feature = "events")]
    ev: Option<app::events_glue::EventGlue>,
    /// Interfaz de los eventos (diálogos, elecciones, HUD); vive mientras haya `--events` y sobrevive al cambio de mapa.
    #[cfg(feature = "events")]
    gui: Option<app::ui_glue::UiGlue>,
    /// Entidades con las que se interactúa (triggers con `prop interact`) y detector de pulsación de la acción.
    interactables: Vec<app::interact::Interactable>,
    interact_edge: app::interact::Edge,
    /// Audio de la sesión (`--audio-*`, feature `audio`); sobrevive al cambio de mapa.
    #[cfg(feature = "audio")]
    audio: Option<app::audio_glue::AudioGlue>,
    /// Emisores sonoros de este mapa (entidades con `prop sound`).
    #[cfg(feature = "audio")]
    emitters: Vec<app::audio_glue::EmitterDef>,
}

/// Personaje provisional: cilindro con un "morro" que marca el frente (+Z local).
fn player_model(r: &mut Renderer, assets: &mut Assets) -> Model {
    let p = collide_params();
    let mut b = MeshBuilder::cylinder(p.radius, p.height - 0.1, 16, 2.0);
    let nose = MeshBuilder::cuboid(0.18, 0.18, 0.3, 1.0).transform(Mat4::from_translation(Vec3::new(0.0, p.height * 0.7, p.radius + 0.1)));
    let base = b.verts.len() as u32;
    b.verts.extend(nose.verts);
    b.tris.extend(nose.tris.iter().map(|t| t.map(|i| i + base)));
    let strip = b.to_strip().expect("personaje");
    r.upload_mesh(assets, b.verts, &strip, &ProcMaterial { color: [0.95, 0.45, 0.15, 1.0], ..Default::default() })
}
/// Id del compañero pedido con `--companion ID`;
/// `--no-companion` lo desactiva. Sin bandera no hay compañero: el motor no
/// conoce ningún modelo por defecto.
fn companion_id(args: &[String]) -> Option<String> {
    if args.iter().any(|a| a == "--no-companion") {
        return None;
    }
    opt(args, "--companion")
}

fn collide_params() -> collide::ControllerParams {
    collide::ControllerParams::default()
}

/// `--events guion.ev` (feature `events`): carga el guion de eventos de la sesión.
#[cfg(feature = "events")]
fn open_events(args: &[String], map_path: &str, wrap: &dyn Fn(Box<dyn events::EventHost>) -> Box<dyn events::EventHost>) -> (Option<app::events_glue::EventGlue>, Option<app::ui_glue::UiGlue>) {
    let Some(p) = opt(args, "--events") else { return (None, None) };
    let name = std::path::Path::new(map_path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // Por defecto los diálogos salen en pantalla (crate ui); `--events-console` vuelve al anfitrión de consola.
    let (gui, host): (Option<app::ui_glue::UiGlue>, Box<dyn events::EventHost>) = if args.iter().any(|x| x == "--events-console") {
        (None, Box::new(app::events_glue::LogHost))
    } else {
        let (g, h) = app::ui_glue::UiGlue::new(args);
        (Some(g), h)
    };
    let host = wrap(host);
    match app::events_glue::EventGlue::open_with(&p, &name, host) {
        Ok(mut g) => {
            if let Some(gui) = &gui {
                gui.bind(&g.store, &g.inv);
                g.observer = Some(gui.observer());
            }
            (Some(g), gui)
        }
        Err(e) => {
            println!("AVISO: --events {p}: {e}");
            (None, None)
        }
    }
}

/// `--strings DIR` y `--lang CODIGO`: carga los textos por idioma.
#[cfg(feature = "i18n")]
fn open_i18n(args: &[String]) -> i18n::I18n {
    let i = i18n::I18n::new();
    if let Some(dir) = opt(args, "--strings") {
        match i.load_dir(&dir) {
            Ok(langs) => println!("textos: {} idiomas en {dir}: {}", langs.len(), langs.join(", ")),
            Err(e) => println!("AVISO: --strings {dir}: {e}"),
        }
    }
    if let Some(l) = opt(args, "--lang") {
        if let Err(e) = i.set_language(&l) {
            println!("AVISO: --lang {l}: {e}");
        }
    }
    i
}

fn make_session(r: &mut Renderer, cfg: &Cfg, map_path: &str, spawn_name: Option<&str>) -> Result<Session, String> {
    let src = std::fs::read_to_string(map_path).map_err(|e| format!("{map_path}: {e}"))?;
    let world = world::World::parse(&src).map_err(|e| format!("{map_path}: {e}"))?;
    let mut assets = match &cfg.gamedata { Some(d) => Assets::open_gamedata(d).map_err(|e| format!("gamedata: {e}"))?, None => { eprintln!("AVISO: sin --gamedata ni ENGINE_GAMEDATA: solo recursos propios del motor"); Assets::open_gamedata("").map_err(|e| format!("gamedata: {e}"))? } };
    let base = std::path::Path::new(map_path).parent().unwrap_or(std::path::Path::new("."));
    let t0 = Instant::now();
    let mut map = map::load_map(r, &mut assets, &world, base);
    let cli = map.args_with_look(&cfg.args);
    let opts = FrameOpts::from_cli(&cli);
    let mut day_env = None;
    if opts.night {
        day_env = Some(map.env);
        map.env.night();
    }
    map.env.lighting.apply_cli(&cli);
    let lights = opts.collect(&map.lights, 40.0, |x, z| map.ground(x, z));
    println!("{} luces dinámicas, bloom {}", lights.len(), if opts.post.bloom { "on" } else { "off" });
    // las entidades `custom camera` (posiciones de cámara reutilizables) las lee `app::cam_glue`, no el render
    let cam_ents: Vec<String> = world::camera_zone::camera_points(&world).into_iter().map(|c| format!("{}: tipo custom `camera`", c.name)).collect();
    // las entidades `custom npc` las lee `app::fx_glue` (navegación), no el render
    let npc_ents: Vec<String> = world.entities.iter().filter(|e| matches!(&e.kind, world::Kind::Custom { tag } if tag == "npc")).map(|e| format!("{}: tipo custom `npc`", e.name)).collect();
    for w in map.warnings.iter().filter(|w| !cam_ents.iter().chain(npc_ents.iter()).any(|c| w.starts_with(c.as_str()))) {
        println!("AVISO: {}{w}", if w.starts_with("opciones:") { "" } else { "opciones: " });
    }
    let cp: Vec<collide::Vec3> = map.col_positions.iter().map(|v| collide::Vec3::new(v[0], v[1], v[2])).collect();
    let statics = collide::TriMesh::new(&cp, &map.col_indices);
    let mut inst = collide::InstancedColliders::new();
    let models: Vec<Option<usize>> = map
        .col_models
        .iter()
        .map(|(p, i)| {
            let p: Vec<collide::Vec3> = p.iter().map(|v| collide::Vec3::new(v[0], v[1], v[2])).collect();
            Some(inst.add_model(&p, i))
        })
        .collect();
    for ci in &map.col_instances {
        if models[ci.model].and_then(|m| inst.add_instance(m, ci.to_world, ci.id)).is_none() {
            println!("AVISO: instancia de colisión {} descartada (matriz singular o modelo vacío)", ci.id);
        }
    }
    let mesh = collide::CollisionWorld::new(statics, inst);
    println!("mapa '{}' cargado en {:.1}s: {} instancias, {} triángulos de colisión estáticos + {} instancias de colisión ({} modelos), {} spawns, {} triggers", map.name, t0.elapsed().as_secs_f32(), map.instances.len(), mesh.static_len(), map.col_instances.len(), map.col_models.len(), map.spawns.len(), map.triggers.len());
    let chosen = spawn_name.and_then(|n| map.spawns.iter().find(|s| s.name == n)).or(map.spawns.first());
    let (spawn, yaw) = match chosen {
        Some(s) => (s.pos + Vec3::Y * 0.2, s.yaw),
        None => {
            println!("AVISO: el mapa no tiene spawn; se usa el origen");
            (Vec3::new(0.0, map.ground(0.0, 0.0) + 2.0, 0.0), 0.0)
        }
    };
    let (mut normal_triggers, interactables) = app::interact::split_triggers(&world, &map.triggers);
    // un trigger que solo define una zona de cámara (sin `event`) no dispara nada al entrar
    normal_triggers.retain(|t| !(t.event.is_empty() && world.entity(&t.name).is_some_and(|e| e.prop("camera").is_some())));
    let mut game = Game::with_world(mesh, normal_triggers, spawn, yaw);
    let player = player_model(r, &mut assets);
    let hero_path = opt(&cfg.args, "--hero");
    let hero = hero_path.and_then(|p| gltf::Gltf::load(std::path::Path::new(&p)).ok()).map(|sc| r.load_gltf(&sc, render::gltf_scene::GltfOptions::default()));
    // cámara: banderas --camera/--cam-*, zonas del mapa y rutas con nombre
    let mut copts = app::cam_glue::CamOpts::from_args(&cfg.args).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2)
    });
    if hero.is_some() {
        // el protagonista articulado es más bajo: cámara más cerca y baja (salvo que la línea de órdenes diga otra cosa)
        copts.height.get_or_insert(1.15);
        copts.dist.get_or_insert(3.2);
        game.cam_pitch = 14f32.to_radians();
        if let Some(v) = opt(&cfg.args, "--hero-cam") {
            let n: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if n.len() != 3 || n.iter().any(|x| !x.is_finite()) {
                eprintln!("error: --hero-cam espera dist,altura,pitch° (3 numeros), recibido '{v}'");
                std::process::exit(2);
            }
            copts.dist = Some(n[0]);
            copts.height = Some(n[1]);
            game.cam_pitch = n[2].to_radians();
        }
    }
    let mut director = app::cam_glue::CamDirector::new(copts, game.pos());
    for w in director.load_zones(&world, &map.triggers) {
        println!("AVISO: {w}");
    }
    if let Some(p) = opt(&cfg.args, "--cam-paths") {
        match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| app::cam_glue::parse_paths(&t)) {
            Ok(m) => {
                println!("{} rutas de cámara cargadas de {p}", m.len());
                director.paths = m;
            }
            Err(e) => println!("AVISO: --cam-paths {p}: {e}"),
        }
    }
    if director.zone_count() > 0 {
        println!("{} zonas de cámara", director.zone_count());
    }
    game.set_camera(std::rc::Rc::new(std::cell::RefCell::new(director)));
    let mut companion = match companion_id(&cfg.args) {
        Some(id) => {
            let (idle, run) = (opt(&cfg.args, "--companion-idle").unwrap_or_else(|| "idle".into()), opt(&cfg.args, "--companion-run").unwrap_or_else(|| "run".into()));
            let p = game.pos();
            let c = load_companion(r, &mut assets, &id, &idle, &run, Vec3::new(p.x - 1.2, p.y, p.z - 1.2));
            if c.is_none() {
                println!("AVISO: no se pudo cargar el compañero '{id}' (faltan {id}.geom o sus animaciones {id}_{idle}.anim / {id}_{run}.anim)");
            }
            c
        }
        None => None,
    };
    // el sitio reservado al compañero es la entidad `companion_spot` (`bano` se acepta como nombre antiguo)
    if let (Some(d), Some(b)) = (companion.as_mut(), world.entities.iter().find(|e| e.name == "companion_spot" || e.name == "bano")) {
        let m = world.world_matrix(&b.name).unwrap_or(b.local_matrix());
        d.lugar = Some(Vec3::new(m.0[12], 0.0, m.0[14]));
    }
    let env = map.env;
    #[allow(unused_mut)]
    let mut fx = app::fx_glue::Fx::new(&world);
    #[cfg(feature = "particles")]
    if let Some(p) = opt(&cfg.args, "--particles") {
        match app::fx_glue::ParticlesState::load(&p, 1) {
            Ok(mut st) => {
                for (ent, eff, pos) in app::fx_glue::particle_emitters(&world) {
                    if let Err(e) = st.launch(&eff, pos) {
                        println!("AVISO: emisor {ent}: {e}");
                    }
                }
                fx.particles = Some(st);
            }
            Err(e) => println!("AVISO: --particles {e}"),
        }
    }
    #[cfg(not(feature = "particles"))]
    if opt(&cfg.args, "--particles").is_some() {
        println!("AVISO: --particles necesita compilar con --features particles; se ignora");
    }
    #[cfg(feature = "nav")]
    let (mut npc_model, mut nav_debug) = (None, Vec::new());
    #[cfg(feature = "nav")]
    if cfg.args.iter().any(|a| a == "--nav" || a == "--nav-debug") {
        match app::fx_glue::NavState::new(&world) {
            Ok(n) => {
                println!("navegación: {}x{} celdas, {} navegables, {} NPC", n.grid.width(), n.grid.height_cells(), n.grid.walkable_count(), n.npcs.len());
                if !n.npcs.is_empty() {
                    let b = MeshBuilder::cylinder(0.35, 1.5, 14, 1.0);
                    if let Ok(strip) = b.to_strip() {
                        npc_model = Some(r.upload_mesh(&mut assets, b.verts, &strip, &ProcMaterial { color: [0.25, 0.45, 0.95, 1.0], ..Default::default() }));
                    }
                }
                if cfg.args.iter().any(|a| a == "--nav-debug") {
                    nav_debug = r.upload_debug(&n.debug_draw(), 0.05);
                }
                fx.nav = Some(n);
            }
            Err(e) => println!("AVISO: navegación: {e}"),
        }
    }
    #[cfg(not(feature = "nav"))]
    if cfg.args.iter().any(|a| a == "--nav" || a == "--nav-debug") {
        println!("AVISO: --nav necesita compilar con --features nav; se ignora");
    }
    let fx = std::rc::Rc::new(std::cell::RefCell::new(fx));
    let fx_link: app::fx_glue::FxLink = std::rc::Rc::new(std::cell::RefCell::new(fx.clone()));
    let cam_link: app::cam_glue::CamLink = std::rc::Rc::new(std::cell::RefCell::new(game.cam.clone()));
    Ok(Session { next: None, cam_link, fx, fx_link, controls_dirty: false,
        #[cfg(feature = "nav")]
        npc_model,
        #[cfg(feature = "nav")]
        nav_debug,
        #[cfg(all(feature = "settings", feature = "events"))]
        opts: None,
        #[cfg(feature = "i18n")]
        i18n: None, map_path: map_path.to_string(), companion, fog: (env.fog_start, env.fog_end), env, day_env, lights, lights_on: true, overlay: Overlay::new(), overlay_on: cfg.args.iter().any(|x| x == "--overlay"), fps: 0.0, post: opts.post, tiles: opts.tiles, map, player, hero, walk: 0.0, last_xz: (spawn.x, spawn.z), game, t: 0.0, held: Input::default(), frame: 0,
        #[cfg(feature = "events")]
        ev: None,
        #[cfg(feature = "events")]
        gui: None,
        interactables,
        interact_edge: app::interact::Edge::default(),
        #[cfg(feature = "audio")]
        audio: None,
        #[cfg(feature = "audio")]
        emitters: app::audio_glue::emitters_from_world(&world) })
}

impl Session {
    /// Abre `--events` en la primera sesión (las siguientes heredan el estado con `adopt_events`).
    #[cfg(feature = "events")]
    fn init_events(&mut self, args: &[String]) {
        #[cfg(feature = "audio")]
        let cmds = self.audio.as_ref().map(|a| a.commands());
        #[cfg(feature = "audio")]
        let wrap = move |h: Box<dyn events::EventHost>| -> Box<dyn events::EventHost> {
            match &cmds {
                Some(c) => Box::new(audio::AudioHost::with_commands(h, c.clone())),
                None => h,
            }
        };
        #[cfg(not(feature = "audio"))]
        let wrap = |h: Box<dyn events::EventHost>| h;
        // comandos de cámara (`camera`, `camera_zone`, `camera_wait`...) por fuera del de audio
        let link = self.cam_link.clone();
        let wrap = move |h: Box<dyn events::EventHost>| -> Box<dyn events::EventHost> { Box::new(app::cam_glue::CameraHost::new(wrap(h), link.clone())) };
        // partículas, NPC, parámetros de animación (`npc_goto`, `particles`, `anim_param`)
        let fxl = self.fx_link.clone();
        let wrap = move |h: Box<dyn events::EventHost>| -> Box<dyn events::EventHost> { Box::new(app::fx_glue::FxHost::new(wrap(h), fxl.clone())) };
        // textos por clave y `lang`, por fuera de todo lo demás
        #[cfg(feature = "i18n")]
        let wrap = {
            let i = open_i18n(args);
            let fxl2 = self.fx_link.clone();
            self.i18n = Some(i.clone());
            // `say $clave` solo se traduce si el juego aporta textos (--strings); el catalogo del motor siempre vale para las opciones
            let game_texts = opt(args, "--strings").is_some();
            move |h: Box<dyn events::EventHost>| -> Box<dyn events::EventHost> {
                if game_texts {
                    Box::new(app::fx_glue::I18nHost { inner: wrap(h), i18n: i.clone(), link: fxl2.clone() })
                } else {
                    wrap(h)
                }
            }
        };
        (self.ev, self.gui) = open_events(args, &self.map_path, &wrap);
        if let Some(g) = &mut self.ev {
            g.register_camera(self.game.cam.borrow().rig.clone());
        }
    }
    #[cfg(not(feature = "events"))]
    fn init_events(&mut self, args: &[String]) {
        if opt(args, "--events").is_some() {
            println!("AVISO: --events necesita compilar con --features events; se ignora");
        }
    }
    /// Abre las opciones (`--settings`) y aplica volumen, idioma y controles guardados. Necesita la interfaz.
    #[cfg(all(feature = "settings", feature = "events"))]
    fn init_settings(&mut self, args: &[String]) {
        let Some(p) = opt(args, "--settings") else { return };
        #[cfg(feature = "i18n")]
        let langs: Vec<String> = self.i18n.as_ref().map(|i| {
            // el idioma activo primero: es el valor por defecto de la opcion
            let mut l = i.languages();
            let a = i.active();
            l.sort_by_key(|x| *x != a);
            l
        }).unwrap_or_default();
        #[cfg(not(feature = "i18n"))]
        let langs: Vec<String> = Vec::new();
        let langs: Vec<&str> = langs.iter().map(|s| s.as_str()).collect();
        #[cfg(feature = "i18n")]
        let tr: Option<settings::screen::Tr> = self.i18n.as_ref().map(|i| std::rc::Rc::new(i.clone()) as settings::screen::Tr);
        #[cfg(not(feature = "i18n"))]
        let tr: Option<settings::screen::Tr> = None;
        let (mut o, warns) = app::options_glue::OptionsGlue::load(&p, &langs, tr);
        #[cfg(feature = "i18n")]
        if let Some(i) = self.i18n.clone() {
            o = o.with_lang(std::rc::Rc::new(move || i.active()));
        }
        for w in warns {
            println!("AVISO: {w}");
        }
        if self.gui.is_none() {
            self.gui = Some(app::ui_glue::UiGlue::new(args).0);
        }
        // `--lang` manda sobre el idioma guardado en el arranque
        let all: Vec<String> = o.settings.borrow().schema().defs().iter().map(|d| d.key.clone()).filter(|k| !(k == "game.language" && opt(args, "--lang").is_some())).collect();
        if let Some(n) = opt(args, "--ui-screen") {
            if !o.open_demo(&n) {
                println!("AVISO: --ui-screen {n}: use main, pause, inventory, save o load");
            }
        }
        self.opts = Some(o);
        self.apply_settings(&all);
        self.controls_dirty = true;
    }
    #[cfg(not(all(feature = "settings", feature = "events")))]
    fn init_settings(&mut self, args: &[String]) {
        if opt(args, "--settings").is_some() {
            println!("AVISO: --settings necesita compilar con --features settings; se ignora");
        }
    }
    /// Aplica las opciones cuyas claves cambiaron.
    #[cfg(all(feature = "settings", feature = "events"))]
    #[allow(unused_variables)]
    fn apply_settings(&mut self, keys: &[String]) {
        let Some(o) = &self.opts else { return };
        for k in keys {
            if k == "controls" {
                self.controls_dirty = true;
            } else if let Some(bus) = k.strip_prefix("audio.") {
                let v = o.settings.borrow().volume(bus);
                #[cfg(feature = "audio")]
                if let Some(a) = &self.audio {
                    a.engine.borrow_mut().set_bus_volume(bus, v);
                }
            } else if k == "game.language" {
                #[cfg(feature = "i18n")]
                if let Some(i) = &self.i18n {
                    let l = o.settings.borrow().text("game.language").to_string();
                    if !l.is_empty() {
                        if let Err(e) = i.set_language(&l) {
                            println!("AVISO: idioma '{l}': {e}");
                        }
                    }
                }
            }
        }
    }
    /// F10: abre o cierra la pantalla de opciones.
    fn toggle_options(&mut self) {
        #[cfg(all(feature = "settings", feature = "events"))]
        if let Some(o) = &mut self.opts {
            o.toggle();
        }
    }
    fn options_open(&self) -> bool {
        #[cfg(all(feature = "settings", feature = "events"))]
        return self.opts.as_ref().is_some_and(|o| o.is_open());
        #[cfg(not(all(feature = "settings", feature = "events")))]
        false
    }
    /// Abre el audio (`--audio-*`, `--music`, `--sfx`) en la primera sesión y le da los emisores del mapa.
    #[cfg(feature = "audio")]
    fn init_audio(&mut self, args: &[String], headless: bool) {
        match app::audio_glue::AudioGlue::new(args, headless) {
            Ok(mut a) => {
                a.set_emitters(self.emitters.clone());
                self.audio = Some(a);
            }
            Err(e) => println!("AVISO: audio desactivado: {e}"),
        }
    }
    #[cfg(not(feature = "audio"))]
    fn init_audio(&mut self, args: &[String], _headless: bool) {
        if ["--audio-null", "--audio-wav", "--music", "--sfx", "--audio-ui"].iter().any(|f| opt(args, f).is_some() || args.iter().any(|a| a == f)) {
            println!("AVISO: las banderas de audio necesitan compilar con --features audio; se ignoran");
        }
    }
    /// Recibe el audio de la sesión anterior (cambio de mapa): la música sigue y los emisores se renuevan.
    #[cfg(feature = "audio")]
    fn adopt_audio(&mut self, prev: Option<app::audio_glue::AudioGlue>) {
        self.audio = prev;
        if let Some(a) = &mut self.audio {
            a.set_emitters(self.emitters.clone());
        }
    }
    /// Recibe los eventos de la sesión anterior (cambio de mapa): el guion, el estado y el evento en curso siguen vivos.
    #[cfg(feature = "events")]
    fn adopt_events(&mut self, prev: Option<app::events_glue::EventGlue>, gui: Option<app::ui_glue::UiGlue>) {
        self.ev = prev;
        self.gui = gui;
        let name = std::path::Path::new(&self.map_path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if let Some(g) = &mut self.ev {
            g.enter_map(&name);
        }
    }
}

impl Session {
    fn instances(&self) -> Vec<Instance<'_>> {
        let mut v = self.map.render_instances();
        if let Some(d) = &self.companion {
            v.push(Instance { model: &d.model, xf: None });
        }
        #[cfg(feature = "nav")]
        {
            if let (Some(m), Some(n)) = (&self.npc_model, self.fx.borrow().nav.as_ref()) {
                for npc in &n.npcs {
                    if let Some(p) = n.npc_pos(&npc.name) {
                        v.push(Instance { model: m, xf: Some(Mat4::from_translation(Vec3::from(p)) * Mat4::from_rotation_y(npc.yaw)) });
                    }
                }
            }
            for m in &self.nav_debug {
                v.push(Instance { model: m, xf: Some(Mat4::IDENTITY) });
            }
        }
        if !self.game.free && !self.game.hide_player() {
            match &self.hero {
                Some(h) => {
                    let root = self.game.player_xf();
                    let moving = self.held.fwd != 0.0 || self.held.right != 0.0;
                    let (sw, bob) = if moving { (self.walk.sin(), self.walk.sin().abs()) } else { (0.0, 0.0) };
                    let breathe = (self.t * 2.0).sin() * 0.004;
                    // modelo con fotogramas horneados (`reposo`, `marcha_NN`): se dibuja el que toca según la fase de la caminata
                    let nf = h.instances.iter().filter(|g| g.name.starts_with("marcha_")).count();
                    if nf > 0 {
                        let want = if moving {
                            let k = ((self.walk / std::f32::consts::TAU).rem_euclid(1.0) * nf as f32) as usize % nf;
                            format!("marcha_{k:02}")
                        } else {
                            "reposo".to_string()
                        };
                        for gi in h.instances.iter().filter(|g| g.name.starts_with(&want)) {
                            v.push(Instance { model: &h.meshes[gi.mesh], xf: Some(root * gi.xf) });
                        }
                        return v;
                    }
                    for gi in &h.instances {
                        let (a, dy) = match gi.name.as_str() {
                            n if n.starts_with("pierna_I") => (-0.62 * sw, 0.0),
                            n if n.starts_with("pierna_D") => (0.62 * sw, 0.0),
                            n if n.starts_with("brazo_I") => (0.50 * sw, 0.0),
                            n if n.starts_with("brazo_D") => (-0.50 * sw, 0.0),
                            n if n.starts_with("torso") => (0.0, 0.035 * bob + breathe),
                            _ => (0.0, 0.0),
                        };
                        let xf = Mat4::from_translation(Vec3::Y * dy) * gi.xf * Mat4::from_rotation_x(a);
                        v.push(Instance { model: &h.meshes[gi.mesh], xf: Some(root * xf) });
                    }
                }
                None => v.push(Instance { model: &self.player, xf: Some(self.game.player_xf()) }),
            }
        }
        v
    }
    /// Actualiza lo que depende del renderizador antes de dibujar (paletas de huesos del compañero).
    fn prep(&mut self, r: &Renderer) {
        if let Some(d) = &self.companion {
            d.pose(r);
        }
        self.map.animate(r, self.t);
        #[cfg(feature = "particles")]
        if let Some(p) = &self.fx.borrow().particles {
            r.set_particles(p.render_batches());
        }
    }
    fn extras(&self) -> Extras<'_> {
        self.extras_ui(None)
    }
    /// Como `extras` con la capa de interfaz ya construida (`build_ui` + `ui_layer`).
    fn extras_ui<'a>(&'a self, ui: Option<&'a render::UiLayer<'a>>) -> Extras<'a> {
        Extras { lights: if self.lights_on { &self.lights } else { &[] }, post: self.post, tiles: self.tiles, overlay: self.overlay_on.then_some(&self.overlay), ui }
    }
    /// Reconstruye la capa de interfaz (diálogos, HUD) para una pantalla de `w` x `h` píxeles.
    #[cfg(feature = "events")]
    fn build_ui(&mut self, (w, h): (u32, u32)) {
        if let Some(g) = &mut self.gui {
            g.build(w, h);
            #[cfg(feature = "settings")]
            if let Some(o) = &mut self.opts {
                o.draw(&mut g.ui);
            }
        }
    }
    #[cfg(not(feature = "events"))]
    fn build_ui(&mut self, _size: (u32, u32)) {}
    /// La capa construida por `build_ui`, si hay interfaz.
    #[cfg(feature = "events")]
    fn ui_layer(&self) -> Option<render::UiLayer<'_>> {
        self.gui.as_ref().map(|g| g.ui.layer())
    }
    #[cfg(not(feature = "events"))]
    fn ui_layer(&self) -> Option<render::UiLayer<'_>> {
        None
    }
    /// Reconstruye el panel del inspector con los datos actuales (tamaño de pantalla `size`, para escalar el texto).
    fn build_overlay(&mut self, r: &Renderer, (_w, h): (u32, u32)) {
        self.overlay.clear();
        if !self.overlay_on {
            return;
        }
        let insts = self.instances();
        let cam = self.game.camera();
        let d = cam.target - cam.eye;
        let p = self.game.pos();
        let data = InspectorData {
            fps: self.fps,
            gpu_ms: r.last_gpu_ms.get(),
            pass_ms: r.last_pass_ms.get(),
            instances: insts.len(),
            lights: if self.lights_on { self.lights.len() } else { 0 },
            triangles: Renderer::scene_triangles(&insts),
            cam_pos: cam.eye.to_array(),
            cam_yaw: d.x.atan2(d.z),
            player_pos: Some(p.to_array()),
            player_yaw: Some(self.game.heading),
            quality: self.post.quality,
        };
        drop(insts);
        self.overlay.scale = if h >= 900 { 2 } else { 1 };
        draw_inspector(&mut self.overlay, 8.0, 8.0, &data);
    }
    fn press(&mut self, key: &str) {
        match key {
            "f4" => {
                self.post.bloom ^= true;
                if self.post.bloom && self.post.intensity <= 0.0 {
                    self.post.intensity = Post::default().intensity;
                }
                println!("bloom: {}", self.post.bloom);
            }
            "f5" => {
                match self.day_env.take() {
                    Some(d) => self.env = d,
                    None => {
                        self.day_env = Some(self.env);
                        self.env.night();
                    }
                }
                println!("noche: {}", self.day_env.is_some());
            }
            "f6" => {
                self.lights_on ^= true;
                println!("luces: {}", self.lights_on);
            }
            "f1" => {
                self.env.lighting.stages.shadows ^= true;
                println!("sombras: {}", self.env.lighting.stages.shadows);
            }
            "f2" => {
                let on = self.env.fog_start > 1e8;
                (self.env.fog_start, self.env.fog_end) = if on { self.fog } else { (1e9, 2e9) };
                println!("niebla: {on}");
            }
            "f3" => {
                self.overlay_on ^= true;
                println!("inspector: {}", self.overlay_on);
            }
            "f10" => self.toggle_options(),
            "f7" => {
                self.game.toggle_free();
                println!("cámara libre: {}", self.game.free);
            }
            _ => {}
        }
    }
    /// Un fotograma de simulación a 60 Hz con la entrada `inp`.
    /// `ui_in` es la entrada de la interfaz (teclado/mando/guion): mientras haya un diálogo o una elección el
    /// movimiento y la interacción quedan bloqueados.
    fn step(&mut self, dt: f32, inp: Input, ui_in: &input::Input) {
        #[cfg(feature = "events")]
        let blocked = self.gui.as_mut().is_some_and(|g| g.update(ui_in, dt));
        #[cfg(all(feature = "events", feature = "audio"))]
        if let (Some(g), Some(a)) = (&self.gui, &mut self.audio) {
            a.ui_actions(&g.last_actions, blocked);
        }
        #[cfg(not(feature = "events"))]
        let blocked = {
            let _ = ui_in;
            false
        };
        // opciones del jugador: la pantalla abierta bloquea el juego y los cambios se aplican en el acto
        #[cfg(all(feature = "settings", feature = "events"))]
        let blocked = {
            let acts = self.gui.as_ref().map(|g| g.last_actions.clone()).unwrap_or_default();
            let changed = self.opts.as_mut().map(|o| o.update(ui_in, &acts, dt)).unwrap_or_default();
            if !changed.is_empty() {
                self.apply_settings(&changed);
            }
            blocked || self.options_open()
        };
        // el flanco se sigue la tecla aunque la interfaz esté activa: cerrar un diálogo con la acción no la dispara de nuevo
        let pressed = self.interact_edge.pressed(inp.interact) && !blocked;
        let inp = if blocked { Input::default() } else { inp };
        self.held = inp;
        if pressed && !self.game.free {
            let body = self.game.pos() + Vec3::Y * 0.9;
            if let Some(it) = app::interact::nearest(&self.interactables, body) {
                println!("[interact] {}", it.area.event);
                #[cfg(feature = "events")]
                if let Some(g) = &mut self.ev {
                    g.on_interact(&it.area.event);
                }
            }
        }
        for ev in self.game.update(dt, &inp) {
            println!("[trigger] {ev}");
            #[cfg(feature = "events")]
            if let Some(g) = &mut self.ev {
                g.on_trigger(&ev);
            }
            if let Some(rest) = ev.strip_prefix("ir:") {
                let (m, sp) = rest.split_once('@').map_or((rest, None), |(a, b)| (a, Some(b.to_string())));
                let dir = std::path::Path::new(&self.map_path).parent().unwrap_or(std::path::Path::new("."));
                self.next = Some((dir.join(m).to_string_lossy().to_string(), sp));
            }
        }
        // cámara: errores de comandos (sin abortar el guion) y eventos de ruta (`@nombre` -> `when trigger nombre`)
        {
            let cam = self.game.cam.clone();
            let mut cam = cam.borrow_mut();
            for e in cam.take_errors() {
                println!("[cámara] {e}");
            }
            #[allow(unused_variables)]
            for n in cam.take_path_events() {
                println!("[cámara] evento de ruta {n}");
                #[cfg(feature = "events")]
                if let Some(g) = &mut self.ev {
                    g.on_trigger(&n);
                }
            }
        }
        #[cfg(feature = "events")]
        if let Some(g) = &mut self.ev {
            g.tick(dt as f64);
        }
        #[cfg(feature = "audio")]
        if let Some(a) = &mut self.audio {
            let c = self.game.camera();
            a.update(dt, c.eye.to_array(), c.target.to_array());
        }
        {
            let mut fx = self.fx.borrow_mut();
            fx.update(dt);
            for e in fx.take_errors() {
                println!("[fx] {e}");
            }
        }
        self.t += dt;
        self.frame += 1;
        let p = self.game.pos();
        let d = ((p.x - self.last_xz.0).powi(2) + (p.z - self.last_xz.1).powi(2)).sqrt();
        self.last_xz = (p.x, p.z);
        self.walk += d * 4.6; // ~1,4 rad por metro: zancada corta de personaje bajito
        if let Some(dg) = &mut self.companion {
            let h = self.game.heading;
            let target = p + Vec3::new(h.sin() * 0.2 + h.cos() * 1.1, 0.0, h.cos() * 0.2 - h.sin() * 1.1);
            let quieto = inp.fwd == 0.0 && inp.right == 0.0;
            dg.idle_t = if quieto { dg.idle_t + dt } else { 0.0 };
            let target = match dg.lugar {
                Some(l) if dg.idle_t > 1.5 && (l - p).length() < 7.0 => Vec3::new(l.x, 0.0, l.z),
                _ => target,
            };
            dg.follow(target, p, dt);
            dg.pos.y = self.map.ground(dg.pos.x, dg.pos.z);
        }
    }
    /// Mide `n` fotogramas fuera de pantalla (incluye la lectura a CPU).
    fn screenshot_timing(&mut self, r: &Renderer, (w, h): (u32, u32), n: u32) {
        r.gpu_timing.set(true);
        r.anim_time.set(self.t);
        let t = Instant::now();
        let mut gpu = 0.0;
        let mut ps = [0.0f32; 4];
        let mut v = Vec::new();
        for _ in 0..n {
            self.prep(r);
            r.render_scene_ex(&self.instances(), &self.env, &self.game.camera(), w, h, &self.extras());
            let g = r.last_gpu_ms.get().unwrap_or(0.0);
            gpu += g;
            v.push(g);
            for (a, b) in ps.iter_mut().zip(r.last_pass_ms.get()) {
                *a += b;
            }
        }
        println!("bench: {n} fotogramas {w}x{h}: {:.1} ms/fotograma (CPU+lectura), GPU {:.2} ms/fotograma", t.elapsed().as_secs_f32() * 1000.0 / n as f32, gpu / n as f32);
        v.sort_by(|a, b| a.total_cmp(b));
        println!("bench GPU mediana {:.2} ms; pasadas medias (ms): sombras {:.2}, escena {:.2}, AO {:.2}, post {:.2}", v[v.len() / 2], ps[0] / n as f32, ps[1] / n as f32, ps[2] / n as f32, ps[3] / n as f32);
        r.gpu_timing.set(false);
    }
    /// Renderiza un fotograma y lo descarta (calienta caches entre pasos; ver `--render-all`).
    fn render_discard(&mut self, r: &Renderer, (w, h): (u32, u32)) {
        r.anim_time.set(self.t);
        self.prep(r);
        let _ = r.render_scene_ex(&self.instances(), &self.env, &self.game.camera(), w, h, &self.extras());
    }
    fn screenshot(&mut self, r: &Renderer, path: &str, (w, h): (u32, u32)) {
        r.anim_time.set(self.t);
        self.prep(r);
        if self.overlay_on {
            // un fotograma previo con medicion de GPU para que el panel muestre tiempos reales
            r.gpu_timing.set(true);
            let t = Instant::now();
            let _ = r.render_scene_ex(&self.instances(), &self.env, &self.game.camera(), w, h, &Extras { overlay: None, ..self.extras() });
            self.fps = 1.0 / t.elapsed().as_secs_f32().max(1e-6);
            r.gpu_timing.set(false);
            self.build_overlay(r, (w, h));
        }
        self.build_ui((w, h));
        let layer = self.ui_layer();
        let img = r.render_scene_ex(&self.instances(), &self.env, &self.game.camera(), w, h, &self.extras_ui(layer.as_ref()));
        std::fs::write(path, encode_png(w, h, &img)).unwrap();
        println!("captura escrita: {path} ({w}x{h})");
    }
}

/// Fotograma clave de la ruta cinematográfica: tiempo, ojo, objetivo, fov (grados).
struct Key {
    t: f32,
    eye: Vec3,
    tgt: Vec3,
    fov: f32,
}

fn parse_path(src: &str) -> Vec<Key> {
    let mut v = Vec::new();
    for l in src.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let n: Vec<f32> = l.split_whitespace().map(|x| x.parse().unwrap_or_else(|_| panic!("ruta: número inválido `{x}` en `{l}`"))).collect();
        assert!(n.len() >= 7, "ruta: faltan campos en `{l}` (t x y z tx ty tz [fov])");
        v.push(Key { t: n[0], eye: Vec3::new(n[1], n[2], n[3]), tgt: Vec3::new(n[4], n[5], n[6]), fov: n.get(7).copied().unwrap_or(55.0) });
    }
    assert!(v.len() >= 2, "ruta: hacen falta al menos 2 fotogramas clave");
    v.sort_by(|a, b| a.t.total_cmp(&b.t));
    v
}

fn catmull(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, u: f32) -> Vec3 {
    let (u2, u3) = (u * u, u * u * u);
    0.5 * ((2.0 * p1) + (p2 - p0) * u + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * u2 + (3.0 * p1 - p0 - 3.0 * p2 + p3) * u3)
}

/// Cámara de la ruta en el instante `t` (Catmull-Rom con tiempos de los extremos duplicados).
fn path_camera(k: &[Key], t: f32) -> render::Camera {
    let t = t.clamp(k[0].t, k[k.len() - 1].t);
    let i = (0..k.len() - 1).rev().find(|&i| k[i].t <= t).unwrap_or(0);
    let (a, b) = (&k[i], &k[i + 1]);
    let u = if b.t > a.t { ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0) } else { 0.0 };
    let u = u * u * (3.0 - 2.0 * u) * 0.35 + u * 0.65; // arranque/parada suaves sin frenar del todo entre claves
    let g = |j: isize| &k[j.clamp(0, k.len() as isize - 1) as usize];
    let (p0, p3) = (g(i as isize - 1), g(i as isize + 2));
    let eye = catmull(p0.eye, a.eye, b.eye, p3.eye, u);
    let tgt = catmull(p0.tgt, a.tgt, b.tgt, p3.tgt, u);
    render::Camera { eye, target: tgt, near: 0.1, far: 400.0, fov_y: (a.fov + (b.fov - a.fov) * u).to_radians(), projection: Default::default(), roll: 0.0 }
}

/// Si un trigger pidió cambiar de mapa, carga el nuevo y sustituye la sesión.
fn maybe_switch(s: &mut Session, r: &mut Renderer, cfg: &Cfg) {
    if let Some((path, sp)) = s.next.take() {
        println!("cambio de mapa -> {path} (spawn {:?})", sp);
        match make_session(r, cfg, &path, sp.as_deref()) {
            Ok(n) => {
                #[cfg(feature = "events")]
                let n = {
                    let mut n = n;
                    n.adopt_events(s.ev.take(), s.gui.take());
                    n
                };
                #[cfg(feature = "audio")]
                let n = {
                    let mut n = n;
                    n.adopt_audio(s.audio.take());
                    n
                };
                let mut n = n;
                #[cfg(all(feature = "settings", feature = "events"))]
                {
                    n.opts = s.opts.take();
                }
                #[cfg(feature = "i18n")]
                {
                    n.i18n = s.i18n.take();
                }
                // los comandos de efectos, NPC y animación siguen apuntando al mapa nuevo
                n.fx_link = s.fx_link.clone();
                *n.fx_link.borrow_mut() = n.fx.clone();
                // el anfitrión de eventos (y el guardado) siguen apuntando a la cámara del mapa nuevo
                n.cam_link = s.cam_link.clone();
                *n.cam_link.borrow_mut() = n.game.cam.clone();
                #[cfg(feature = "events")]
                if let Some(g) = &mut n.ev {
                    g.register_camera(n.game.cam.borrow().rig.clone());
                }
                *s = n;
            }
            Err(e) => println!("ERROR al cambiar de mapa: {e}"),
        }
    }
}

fn record(s: &mut Session, r: &Renderer, cfg: &Cfg, dir: &str) {
    let path = opt(&cfg.args, "--path").unwrap_or_else(|| panic!("--record necesita --path ruta.txt"));
    let keys = parse_path(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")));
    let fps: f32 = opt(&cfg.args, "--fps").map_or(30.0, |x| x.parse().expect("--fps N"));
    std::fs::create_dir_all(dir).unwrap();
    if !s.game.free {
        s.game.toggle_free(); // oculta al personaje provisional
    }
    let total = keys[keys.len() - 1].t - keys[0].t;
    let n = (total * fps).round() as u32;
    let t0 = Instant::now();
    for f in 0..=n {
        let t = keys[0].t + f as f32 / fps;
        s.t = t;
        r.anim_time.set(t);
        let cam = path_camera(&keys, t);
        s.prep(r);
        let img = r.render_scene_ex(&s.instances(), &s.env, &cam, cfg.size.0, cfg.size.1, &s.extras());
        std::fs::write(format!("{dir}/f_{f:05}.png"), encode_png(cfg.size.0, cfg.size.1, &img)).unwrap();
        if f % 30 == 0 {
            println!("grabado {f}/{n} ({:.0}s)", t0.elapsed().as_secs_f32());
        }
    }
    println!("{} fotogramas en {dir}", n + 1);
}

/// Graba una caminata en tercera persona: el guion (`--script`) mueve al personaje y la cámara orbital lo sigue.
fn record_walk(s: &mut Session, r: &mut Renderer, cfg: &Cfg, dir: &str) {
    let fps: f32 = opt(&cfg.args, "--fps").map_or(30.0, |x| x.parse().expect("--fps N"));
    let speed: f32 = opt(&cfg.args, "--speed").map_or(1.0, |x| x.parse().expect("--speed 0..1"));
    let secs: f32 = opt(&cfg.args, "--secs").map_or(20.0, |x| x.parse().expect("--secs S"));
    std::fs::create_dir_all(dir).unwrap();
    // la cámara sigue con retraso suave al rumbo del personaje (como un juego en 3.ª persona)
    let n = (secs * fps) as u32;
    let sub = (60.0 / fps).round().max(1.0) as u32;
    let dt = 1.0 / (fps * sub as f32);
    let mut t = 0.0f32;
    for f in 0..n {
        for _ in 0..sub {
            let (dy, dp, keys) = cfg.script.instant(t, t + dt);
            if dy != 0.0 || dp != 0.0 {
                s.game.look(-dy, dp);
            }
            for k in keys {
                s.press(&k);
            }
            s.step(dt * speed, cfg.script.held(t), &cfg.script.ui_input(t));
            maybe_switch(s, r, cfg); // el controlador normaliza la entrada: se camina más despacio ralentizando su reloj
            t += dt;
        }
        r.anim_time.set(t);
        if f % (fps as u32).max(1) == 0 {
            let p = s.game.pos();
            println!("t={t:.1} x={:.1} z={:.1}", p.x, p.z);
        }
        s.prep(r);
        let img = r.render_scene_ex(&s.instances(), &s.env, &s.game.camera(), cfg.size.0, cfg.size.1, &s.extras());
        std::fs::write(format!("{dir}/f_{f:05}.png"), encode_png(cfg.size.0, cfg.size.1, &img)).unwrap();
    }
    println!("{n} fotogramas en {dir}");
}

fn headless(cfg: Cfg) {
    let mut r = Renderer::new().expect("wgpu");
    println!("GPU: {}", r.adapter_name);
    let mut s = make_session(&mut r, &cfg, &cfg.map, None).unwrap_or_else(|e| panic!("{e}"));
    s.init_audio(&cfg.args, true);
    s.init_events(&cfg.args);
    s.init_settings(&cfg.args);
    if let Some(dir) = opt(&cfg.args, "--record") {
        record(&mut s, &r, &cfg, &dir);
        return;
    }
    if let Some(dir) = opt(&cfg.args, "--record-walk") {
        record_walk(&mut s, &mut r, &cfg, &dir);
        return;
    }
    let frames = cfg.frames.unwrap_or(300);
    let render_all = cfg.args.iter().any(|x| x == "--render-all");
    let dt = 1.0 / 60.0;
    let p0 = s.game.pos();
    println!("inicio: pies en ({:.2}, {:.2}, {:.2})", p0.x, p0.y, p0.z);
    let t0 = Instant::now();
    for f in 0..frames {
        let t = f as f32 * dt;
        let (dy, dp, keys) = cfg.script.instant(t, t + dt);
        if dy != 0.0 || dp != 0.0 {
            s.game.look(-dy, dp);
        }
        for k in keys {
            s.press(&k);
        }
        s.step(dt, cfg.script.held(t), &cfg.script.ui_input(t));
        maybe_switch(&mut s, &mut r, &cfg);
        if render_all {
            s.render_discard(&r, cfg.size);
        }
        if f % 30 == 29 {
            let p = s.game.pos();
            println!("t={:.1}s pies=({:.2}, {:.2}, {:.2}) suelo={} h={:.2}", t + dt, p.x, p.y, p.z, if s.game.ctrl.grounded { "sí" } else { "no" }, s.map.ground(p.x, p.z));
        }
    }
    println!("{frames} pasos de simulación en {:.2}s", t0.elapsed().as_secs_f32());
    if let Some(n) = cfg.bench {
        s.screenshot_timing(&r, cfg.size, n);
    }
    if let Some(out) = &cfg.screenshot {
        let t1 = Instant::now();
        s.screenshot(&r, out, cfg.size);
        println!("un fotograma renderizado en {:.0} ms (incluye lectura a CPU)", t1.elapsed().as_secs_f32() * 1000.0);
    }
    #[cfg(feature = "audio")]
    if let Some(a) = &mut s.audio {
        a.finish();
        println!("audio: {} frames ({:.2} s) entregados", a.frames_out, a.frames_out as f64 / app::audio_glue::RATE as f64);
    }
}

// ------------------------------------------------------------------ ventana

struct State {
    window: Arc<Window>,
    surface: render::wgpu::Surface<'static>,
    cfg_surf: render::wgpu::SurfaceConfiguration,
    presenter: render::present::Presenter,
    r: Renderer,
    s: Session,
    inp: input::Input,
    last: Instant,
    fps_t: Instant,
    fps_n: u32,
    grabbed: bool,
}

struct App {
    cfg: Cfg,
    st: Option<State>,
    err: Option<String>,
}


impl State {
    fn new(el: &ActiveEventLoop, cfg: &Cfg) -> Result<State, String> {
        let attrs = Window::default_attributes().with_title("engine").with_inner_size(LogicalSize::new(cfg.size.0, cfg.size.1));
        let window = Arc::new(el.create_window(attrs).map_err(|e| format!("create_window: {e}"))?);
        let instance = Renderer::instance();
        let surface = instance.create_surface(window.clone()).map_err(|e| format!("create_surface: {e}"))?;
        let mut r = Renderer::with_instance(&instance, Some(&surface))?;
        println!("GPU: {}", r.adapter_name);
        let size = window.inner_size();
        let cfg_surf = r.configure_surface(&surface, size.width, size.height);
        println!("ventana {}x{}, formato de superficie {:?}", cfg_surf.width, cfg_surf.height, cfg_surf.format);
        let presenter = r.make_presenter(cfg_surf.format);
        let mut s = make_session(&mut r, cfg, &cfg.map, None)?;
        s.init_audio(&cfg.args, false);
        s.init_events(&cfg.args);
    s.init_settings(&cfg.args);
        let mut st = State { window, surface, cfg_surf, presenter, r, s, inp: input::Input::new(), last: Instant::now(), fps_t: Instant::now(), fps_n: 0, grabbed: false };
        if cfg.frames.is_none() && cfg.screenshot.is_none() {
            st.grab(true);
        }
        Ok(st)
    }

    fn grab(&mut self, on: bool) {
        let mode = if on { CursorGrabMode::Locked } else { CursorGrabMode::None };
        let ok = self.window.set_cursor_grab(mode).is_ok() || (on && self.window.set_cursor_grab(CursorGrabMode::Confined).is_ok());
        self.window.set_cursor_visible(!on);
        self.grabbed = on && ok;
    }

    fn input(&self) -> Input {
        let ax = self.inp.axes();
        let mut inp = Input { fwd: ax.move_y, right: ax.move_x, up: ax.vertical, jump: self.inp.held(input::Action::Jump), interact: self.inp.held(input::Action::Interact) };
        if self.s.game.free {
            inp.jump = false;
        } else {
            inp.up = 0.0;
        }
        inp
    }

    fn redraw(&mut self, el: &ActiveEventLoop, cfg: &Cfg) {
        let now = Instant::now();
        let dt = if cfg.frames.is_some() { 1.0 / 60.0 } else { now.duration_since(self.last).as_secs_f32().min(0.1) };
        self.last = now;
        let mut ui_in_script = None;
        let inp = if cfg.script.0.is_empty() {
            self.inp.poll();
            let (dy, dp) = self.inp.look_delta(dt);
            if dy != 0.0 || dp != 0.0 {
                self.s.game.look(dy, dp);
            }
            self.input()
        } else {
            let t = self.s.t;
            let (dy, dp, keys) = cfg.script.instant(t, t + dt);
            if dy != 0.0 || dp != 0.0 {
                self.s.game.look(-dy, dp);
            }
            for k in keys {
                self.s.press(&k);
            }
            ui_in_script = Some(cfg.script.ui_input(t));
            cfg.script.held(t)
        };
        self.s.step(dt, inp, ui_in_script.as_ref().unwrap_or(&self.inp));
        if std::mem::take(&mut self.s.controls_dirty) {
            #[cfg(all(feature = "settings", feature = "events"))]
            if let Some(o) = &self.s.opts {
                o.apply_controls(&mut self.inp.bindings);
            }
        }
        maybe_switch(&mut self.s, &mut self.r, cfg);
        let (w, h) = (self.cfg_surf.width, self.cfg_surf.height);
        self.r.anim_time.set(self.s.t);
        self.s.prep(&self.r);
        self.r.gpu_timing.set(self.s.overlay_on);
        self.s.build_overlay(&self.r, (w, h));
        self.s.build_ui((w, h));
        let layer = self.s.ui_layer();
        let ok = self.r.render_to_surface(&self.surface, &self.presenter, &self.s.instances(), &self.s.env, &self.s.game.camera(), w, h, &self.s.extras_ui(layer.as_ref()));
        if !ok {
            let size = self.window.inner_size();
            self.cfg_surf = self.r.configure_surface(&self.surface, size.width, size.height);
        }
        self.fps_n += 1;
        if self.fps_t.elapsed().as_secs_f32() >= 1.0 {
            self.s.fps = self.fps_n as f32 / self.fps_t.elapsed().as_secs_f32();
            let p = self.s.game.pos();
            self.window.set_title(&format!("engine - {} fps - ({:.1}, {:.1}, {:.1})", self.fps_n, p.x, p.y, p.z));
            if cfg.frames.is_some() {
                println!("{} fps, pies=({:.2}, {:.2}, {:.2})", self.fps_n, p.x, p.y, p.z);
            }
            self.fps_n = 0;
            self.fps_t = Instant::now();
        }
        if let Some(n) = cfg.frames {
            if self.s.frame >= n {
                if let Some(out) = &cfg.screenshot {
                    self.s.screenshot(&self.r, out, (w, h));
                }
                el.exit();
            }
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.st.is_none() {
            match State::new(el, &self.cfg) {
                Ok(s) => self.st = Some(s),
                Err(e) => {
                    self.err = Some(e);
                    el.exit();
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        let Some(st) = self.st.as_mut() else { return };
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(sz) if sz.width > 0 && sz.height > 0 => st.cfg_surf = st.r.configure_surface(&st.surface, sz.width, sz.height),
            WindowEvent::Focused(f) if self.cfg.frames.is_none() => st.grab(f),
            WindowEvent::KeyboardInput { event, .. } => {
                let down = event.state == ElementState::Pressed;
                let PhysicalKey::Code(code) = event.physical_key else { return };
                match code {
                    KeyCode::Escape if down && !st.s.options_open() => el.exit(),
                    KeyCode::Escape => st.inp.set_key(input::Key::Escape, down),
                    KeyCode::F10 if down && !event.repeat => st.s.toggle_options(),
                    KeyCode::KeyQ => st.inp.set_key(input::Key::Q, down),
                    KeyCode::KeyR => st.inp.set_key(input::Key::R, down),
                    KeyCode::KeyF => st.inp.set_key(input::Key::F, down),
                    KeyCode::KeyC => st.inp.set_key(input::Key::C, down),
                    KeyCode::KeyV => st.inp.set_key(input::Key::V, down),
                    KeyCode::KeyZ => st.inp.set_key(input::Key::Z, down),
                    KeyCode::Tab => st.inp.set_key(input::Key::Tab, down),
                    KeyCode::ControlLeft | KeyCode::ControlRight => st.inp.set_key(input::Key::Ctrl, down),
                    KeyCode::KeyW => st.inp.set_key(input::Key::W, down),
                    KeyCode::KeyA => st.inp.set_key(input::Key::A, down),
                    KeyCode::KeyS => st.inp.set_key(input::Key::S, down),
                    KeyCode::KeyD => st.inp.set_key(input::Key::D, down),
                    KeyCode::Space => st.inp.set_key(input::Key::Space, down),
                    KeyCode::ShiftLeft | KeyCode::ShiftRight => st.inp.set_key(input::Key::Shift, down),
                    KeyCode::KeyE => st.inp.set_key(input::Key::E, down),
                    KeyCode::ArrowUp => st.inp.set_key(input::Key::Up, down),
                    KeyCode::ArrowDown => st.inp.set_key(input::Key::Down, down),
                    KeyCode::ArrowLeft => st.inp.set_key(input::Key::Left, down),
                    KeyCode::ArrowRight => st.inp.set_key(input::Key::Right, down),
                    KeyCode::Enter | KeyCode::NumpadEnter => st.inp.set_key(input::Key::Enter, down),
                    KeyCode::Backspace => st.inp.set_key(input::Key::Backspace, down),
                    KeyCode::KeyX => st.inp.set_key(input::Key::X, down),
                    KeyCode::F1 if down && !event.repeat => st.s.press("f1"),
                    KeyCode::F2 if down && !event.repeat => st.s.press("f2"),
                    KeyCode::F3 if down && !event.repeat => st.s.press("f3"),
                    KeyCode::F7 if down && !event.repeat => st.s.press("f7"),
                    KeyCode::F4 if down && !event.repeat => st.s.press("f4"),
                    KeyCode::F5 if down && !event.repeat => st.s.press("f5"),
                    KeyCode::F6 if down && !event.repeat => st.s.press("f6"),
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested => st.redraw(el, &self.cfg),
            _ => {}
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, ev: DeviceEvent) {
        if let (Some(st), DeviceEvent::MouseMotion { delta }) = (self.st.as_mut(), ev) {
            if st.grabbed {
                st.s.game.look(delta.0 as f32 * 0.0025, delta.1 as f32 * 0.0025);
            }
        }
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(st) = &self.st {
            st.window.request_redraw();
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let Some(map) = a.first().filter(|x| !x.starts_with("--")).cloned() else {
        eprintln!("uso: app mapa.dmap [--headless | --window] [--screenshot out.png] [--frames N] [--script \"w@0-2\"] [--size AxB]");
        std::process::exit(2);
    };
    let size = opt(&a, "--size").map_or((1280, 720), |s| {
        let (x, y) = s.split_once('x').expect("--size AxB");
        (x.parse().unwrap(), y.parse().unwrap())
    });
    let script = Script::parse(&opt(&a, "--script").unwrap_or_default()).unwrap_or_else(|e| {
        eprintln!("--script: {e}");
        std::process::exit(2)
    });
    let cfg = Cfg { map, screenshot: opt(&a, "--screenshot"), frames: opt(&a, "--frames").map(|s| s.parse().expect("--frames N")), script, size, gamedata: render::gamedata_dir(opt(&a, "--gamedata")), bench: opt(&a, "--bench").map(|s| s.parse().expect("--bench N")), args: a.clone() };
    let want_window = a.iter().any(|x| x == "--window") || !(a.iter().any(|x| x == "--headless") || cfg.screenshot.is_some());
    if !want_window {
        return headless(cfg);
    }
    let el = EventLoop::new().unwrap_or_else(|e| {
        eprintln!("No se pudo crear el bucle de eventos / abrir la ventana: {e}");
        std::process::exit(1)
    });
    el.set_control_flow(ControlFlow::Poll);
    let mut app = App { cfg, st: None, err: None };
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("Error del bucle de eventos: {e}");
        std::process::exit(1);
    }
    if let Some(e) = app.err {
        eprintln!("No se pudo abrir la ventana: {e}");
        std::process::exit(1);
    }
}
