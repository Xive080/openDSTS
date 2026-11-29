//! Shell común de los visores: estado compartido ([`Shell`]) y los dos bucles ([`run_headless`], [`run_window`]).
//!
//! [`Shell::step`] avanza un fotograma (cámara, teclas globales, visor y construcción del panel con la entrada del
//! fotograma) y [`Shell::render`] compone lo que hay que pintar (instancias del visor, rejilla y ejes, etiquetas 3D,
//! panel, inspector F3) y se lo pasa a un cierre que lo dibuja en una imagen (headless) o en la superficie (ventana).
//! Teclas globales: Tab cambia de cámara, F encuadra, G rejilla, F3 inspector, Esc sale (ventana).

use crate::camera::{CameraKind, CameraRig};
use crate::cli::Cli;
use crate::input::FrameInput;
use crate::panel::{Panel, PanelMouse, PanelState, TextEvent};
use crate::viewer::{LoadCtx, Registry, Viewer};
use glam::Vec3;
use input::{Key, UiNav};
use render::debug_draw::{pixel_thickness, project, DebugDraw, GRAY};
use render::inspector::{draw_inspector, InspectorData};
use render::{assets::Assets, png::encode_png, Camera, Env, Extras, Instance, Overlay, Post, Renderer};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use ui::{Theme, Ui};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

/// Antepone el nombre del fichero a un error de carga SOLO si el mensaje no lo lleva ya (evita `c1.ev: c1.ev: ...`).
pub fn with_file(file: &Path, e: String) -> String {
    let shown = file.display().to_string();
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
    if e.starts_with(&shown) || name.as_ref().is_some_and(|n| e.contains(&format!("{n}:"))) {
        e
    } else {
        format!("{shown}: {e}")
    }
}

/// Paso «bonito» (1, 2, 5 x 10^n) para una rejilla de unas 8 casillas por lado de `extent`.
pub fn nice_step(extent: f32) -> f32 {
    let raw = (extent / 8.0).max(1e-4);
    let p = 10f32.powf(raw.log10().floor());
    let m = raw / p;
    p * if m <= 1.0 { 1.0 } else if m <= 2.0 { 2.0 } else if m <= 5.0 { 5.0 } else { 10.0 }
}

/// Rejilla y ejes para un AABB: (centro del suelo, mitad del lado, paso, largo de ejes).
pub fn grid_for(bounds: Option<(Vec3, Vec3)>) -> (Vec3, f32, f32, f32) {
    match bounds {
        None => (Vec3::ZERO, 10.0, 1.0, 1.0),
        Some((lo, hi)) => {
            let ext = (hi.x - lo.x).max(hi.z - lo.z).max((hi.y - lo.y) * 0.5).max(1e-3);
            let step = nice_step(ext);
            let half = step * ((ext * 0.75 / step).ceil().max(5.0));
            (Vec3::new((lo.x + hi.x) * 0.5, lo.y, (lo.z + hi.z) * 0.5), half, step, (ext * 0.75).max(step))
        }
    }
}

/// Estado común de un visor en marcha.
pub struct Shell {
    pub viewer: Box<dyn Viewer>,
    pub rig: CameraRig,
    pub ui: Ui,
    pub pstate: PanelState,
    nav: UiNav,
    /// Entrada de la interfaz (flechas, Intro, X y mando); la ventana llama a `poll()` para el mando.
    pub ui_input: input::Input,
    pub show_panel: bool,
    pub show_grid: bool,
    pub show_axes: bool,
    pub show_inspector: bool,
    overlay: Overlay,
    pub fps: f32,
    pub file: String,
    frame_req: bool,
    cli: Cli,
}

/// Datos de juego según `--gamedata`/`ENGINE_GAMEDATA`: vacíos si no se pidió o la carpeta no existe (el aviso lo da
/// [`Cli::path_warnings`]).
fn make_assets(cli: &Cli) -> Result<Assets, String> {
    match &cli.gamedata {
        Some(d) if Path::new(d).is_dir() => Assets::open_gamedata(d).map_err(|e| format!("--gamedata {d}: {e}")),
        _ => Ok(Assets::empty()),
    }
}

impl Shell {
    /// Crea el visor del fichero, lo carga y coloca la cámara.
    pub fn open(cli: &Cli, reg: &Registry, r: &mut Renderer) -> Result<Shell, String> {
        let mut viewer = reg.create(&cli.file)?;
        for w in cli.path_warnings() {
            eprintln!("aviso: {w}");
        }
        let assets = make_assets(cli)?;
        viewer.load(&mut LoadCtx { renderer: r, assets, cli }, &cli.file).map_err(|e| with_file(&cli.file, e))?;
        let mut theme = match &cli.ui_theme {
            Some(p) => Theme::load(p)?,
            None => Theme::builtin(),
        };
        if let Some(p) = &cli.ui_theme {
            theme.resolve_fonts(p.parent().unwrap_or(Path::new(".")));
        }
        let (mut ui, warns) = Ui::from_theme(theme);
        for w in warns {
            eprintln!("aviso: {w}");
        }
        if let Some(f) = cli.ui_font.as_ref().filter(|f| f.exists()) {
            if let Err(e) = ui.fonts.load(f) {
                eprintln!("aviso: --ui-font: {e}");
            }
        }
        let mut rig = CameraRig::new(viewer.camera_kind());
        if let Some((lo, hi)) = viewer.bounds() {
            rig.frame(lo, hi);
        }
        if let Some(req) = viewer.initial_camera() {
            rig.apply_request(req);
        }
        Ok(Shell {
            viewer, rig, ui, pstate: PanelState::default(), nav: UiNav::new(), ui_input: input::Input::new(),
            show_panel: cli.panel, show_grid: cli.grid, show_axes: cli.axes, show_inspector: false,
            overlay: Overlay::new(), fps: 0.0, file: cli.file.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()), frame_req: false, cli: cli.clone(),
        })
    }

    fn frame_view(&mut self) {
        if let Some((lo, hi)) = self.viewer.bounds() {
            self.rig.frame(lo, hi);
        }
    }

    /// Avanza un fotograma de `dt` segundos con la entrada `inp` en una ventana de `size` píxeles.
    pub fn step(&mut self, dt: f32, inp: &mut FrameInput, size: (u32, u32)) {
        self.ui.begin_frame(size.0, size.1);
        inp.over_panel = self.show_panel && inp.cursor.0 < Panel::width_px(&self.ui);
        for (name, key) in [("up", Key::Up), ("down", Key::Down), ("left", Key::Left), ("right", Key::Right), ("enter", Key::Enter), ("x", Key::X)] {
            self.ui_input.set_key(key, inp.held(name));
        }
        let actions = if self.show_panel { self.nav.update(&self.ui_input, dt) } else { Vec::new() };
        // con un campo de texto en edición, el teclado es del campo: ni atajos ni cámara ni visor ven teclas
        let editing = self.show_panel && self.pstate.is_editing();
        if !editing {
            for k in inp.pressed.clone() {
                match k.as_str() {
                    "tab" => self.rig.toggle(),
                    "f" => self.frame_req = true,
                    "g" => self.show_grid = !self.show_grid,
                    "f3" => self.show_inspector = !self.show_inspector,
                    _ => {}
                }
            }
        }
        if std::mem::take(&mut self.frame_req) {
            self.frame_view();
        }
        let keys_off = inp.without_keys();
        let vin = if editing { &keys_off } else { &*inp };
        let overridden = self.viewer.camera_override().is_some();
        if !overridden {
            self.rig.update(dt, vin, size.1);
        }
        let cam = self.viewer.camera_override().unwrap_or_else(|| self.rig.camera());
        self.viewer.camera_hint(&cam, size);
        self.viewer.update(dt, vin);
        if let Some(req) = self.viewer.take_camera_request() {
            self.rig.apply_request(req);
        }
        if self.show_panel {
            let mouse = PanelMouse { pos: inp.cursor, clicked: inp.clicked, held: inp.left };
            let mut text: Vec<TextEvent> = inp.typed.iter().map(|c| TextEvent::Char(*c)).collect();
            for k in &inp.pressed {
                match k.as_str() {
                    "backspace" => text.push(TextEvent::Backspace),
                    "delete" => text.push(TextEvent::Delete),
                    "home" => text.push(TextEvent::Home),
                    "end" => text.push(TextEvent::End),
                    "escape" => text.push(TextEvent::Escape),
                    _ => {}
                }
            }
            let mut p = Panel::begin(&mut self.ui, &mut self.pstate, &actions, mouse);
            if inp.over_panel {
                p.wheel(inp.wheel);
            }
            p.text_events(text);
            p.title(&format!("{} - {}", self.viewer.name(), self.file));
            p.section("Vista");
            let cam = if self.rig.kind == CameraKind::Orbit { "orbital" } else { "libre" };
            p.dim_label(&format!("Camara {cam} (Tab)"));
            p.checkbox("Rejilla (G)", &mut self.show_grid);
            p.checkbox("Ejes", &mut self.show_axes);
            p.checkbox("Inspector (F3)", &mut self.show_inspector);
            if p.button("Encuadrar (F)") {
                self.frame_req = true;
            }
            p.section(self.viewer.name());
            self.viewer.panel(&mut p);
            p.end();
        }
    }

    /// Si el visor lo pide (`wants_reload`), le da el renderizador para rehacer modelos y colisión. Los bucles con
    /// renderizador lo llaman tras cada [`Shell::step`]. Un fallo se avisa por stderr y no detiene el visor.
    pub fn pump_reload(&mut self, r: &mut Renderer) -> bool {
        if !self.viewer.wants_reload() {
            return false;
        }
        let cli = self.cli.clone();
        let res = make_assets(&cli).and_then(|assets| self.viewer.reload(&mut LoadCtx { renderer: r, assets, cli: &cli }));
        if let Err(e) = res {
            eprintln!("aviso: recarga: {e}");
        }
        true
    }

    /// Compone el fotograma y llama a `f(renderer, instancias, entorno, cámara, extras)` para pintarlo.
    pub fn render<R>(&mut self, r: &mut Renderer, (w, h): (u32, u32), f: impl FnOnce(&Renderer, &[Instance], &Env, &Camera, &Extras) -> R) -> R {
        let cam = self.viewer.camera_override().unwrap_or_else(|| self.rig.camera());
        self.viewer.camera_hint(&cam, (w, h));
        let bounds = self.viewer.bounds();
        let focus = bounds.map_or(Vec3::ZERO, |(lo, hi)| (lo + hi) * 0.5);
        let frame = self.viewer.draw(r);
        let mut dd = DebugDraw::new();
        let (gc, half, step, axis_len) = grid_for(bounds);
        if self.show_grid {
            dd.grid(gc, half, step, GRAY);
        }
        if self.show_axes {
            dd.axes(Vec3::ZERO, axis_len);
        }
        dd.lines.extend(frame.debug.lines.iter().copied());
        let thick = pixel_thickness(2.0, (cam.eye - focus).length().max(0.5), cam.fov_y, h);
        let dbg = r.upload_debug(&dd, thick);
        let vp = cam.view_proj(w as f32 / h.max(1) as f32);
        let mut ls = self.ui.text_style();
        ls.size = 16.0;
        for l in &frame.labels {
            if let Some(p) = project(&vp, l.pos, w, h) {
                let s = self.ui.scale();
                ls.color = l.color;
                self.ui.text(p[0] / s, p[1] / s, &l.text, &ls, None);
            }
        }
        let mut insts: Vec<Instance> = frame.instances;
        insts.extend(dbg.iter().map(|m| Instance { model: m, xf: Some(glam::Mat4::IDENTITY) }));
        self.overlay.clear();
        let post = Post::OFF;
        if self.show_inspector {
            let data = InspectorData {
                fps: self.fps, gpu_ms: r.last_gpu_ms.get(), pass_ms: r.last_pass_ms.get(), instances: insts.len(), lights: frame.lights.len(),
                triangles: Renderer::scene_triangles(&insts), cam_pos: cam.eye.to_array(), cam_yaw: (cam.target - cam.eye).x.atan2((cam.target - cam.eye).z), player_pos: None, player_yaw: None, quality: post.quality,
            };
            self.overlay.scale = if h >= 900 { 2 } else { 1 };
            let x = if self.show_panel { crate::panel::PANEL_WIDTH * self.ui.scale() + 8.0 } else { 8.0 };
            draw_inspector(&mut self.overlay, x, 8.0, &data);
        }
        let layer = self.ui.layer();
        let ex = Extras { lights: &frame.lights, post, tiles: true, overlay: self.show_inspector.then_some(&self.overlay), ui: Some(&layer) };
        r.anim_time.set(0.0);
        f(r, &insts, &frame.env, &cam, &ex)
    }
}

/// Cuántos fotogramas simular antes de la captura: `--frames` o lo que dura el guion a 60 Hz (mínimo 2).
pub fn frames_for(cli: &Cli) -> u32 {
    cli.frames.unwrap_or_else(|| ((cli.script.duration() * 60.0).ceil() as u32).max(2))
}

/// Corre los fotogramas del guion (`frames_for`) sobre `sh` con la entrada simulada de `--script`.
pub fn simulate(cli: &Cli, sh: &mut Shell) {
    simulate_with(cli, sh, None);
}

/// Como [`simulate`] pero, con renderizador, atiende las recargas en caliente del visor tras cada fotograma.
pub fn simulate_with(cli: &Cli, sh: &mut Shell, mut r: Option<&mut Renderer>) {
    let size = cli.size;
    let dt = 1.0 / 60.0;
    let mut inp = FrameInput::default();
    inp.cursor = (size.0 as f32 - 1.0, size.1 as f32 / 2.0);
    for f in 0..frames_for(cli) {
        inp.left = false;
        inp.right = false;
        inp.middle = false;
        cli.script.apply(f as f32 * dt, dt, &mut inp);
        sh.step(dt, &mut inp, size);
        if let Some(r) = r.as_deref_mut() {
            sh.pump_reload(r);
        }
        inp.end_frame();
    }
}

/// Simula sin ventana y, con `--screenshot`, guarda la captura (render fuera de pantalla).
pub fn run_headless(cli: &Cli, reg: &Registry) -> Result<(), String> {
    let mut r = Renderer::new()?;
    println!("GPU: {}", r.adapter_name);
    let mut sh = Shell::open(cli, reg, &mut r)?;
    let size = cli.size;
    simulate_with(cli, &mut sh, Some(&mut r));
    println!("visor `{}`: cámara {:?}, panel {}, rejilla {}, ejes {}", sh.viewer.name(), sh.rig.kind, sh.show_panel, sh.show_grid, sh.show_axes);
    if let Some(out) = &cli.screenshot {
        let t = Instant::now();
        let img = sh.render(&mut r, size, |r, i, e, c, x| r.render_scene_ex(i, e, c, size.0, size.1, x));
        std::fs::write(out, encode_png(size.0, size.1, &img)).map_err(|e| format!("{}: {e}", out.display()))?;
        println!("captura escrita: {} ({}x{}, {:.0} ms)", out.display(), size.0, size.1, t.elapsed().as_secs_f32() * 1000.0);
    }
    Ok(())
}

// ------------------------------------------------------------------ ventana

/// Traduce una tecla física a los nombres de [`FrameInput`]: (mantenible, pulsación suelta).
fn key_names(code: KeyCode) -> (Option<&'static str>, Option<&'static str>) {
    match code {
        KeyCode::KeyW => (Some("w"), None),
        KeyCode::KeyA => (Some("a"), None),
        KeyCode::KeyD => (Some("d"), None),
        KeyCode::KeyQ => (Some("q"), None),
        KeyCode::KeyE => (Some("e"), None),
        KeyCode::KeyX => (Some("x"), None),
        KeyCode::Space => (Some("space"), None),
        KeyCode::ShiftLeft | KeyCode::ShiftRight => (Some("shift"), None),
        KeyCode::ControlLeft | KeyCode::ControlRight => (Some("ctrl"), None),
        KeyCode::ArrowUp => (Some("up"), None),
        KeyCode::ArrowDown => (Some("down"), None),
        KeyCode::ArrowLeft => (Some("left"), None),
        KeyCode::ArrowRight => (Some("right"), None),
        KeyCode::Enter | KeyCode::NumpadEnter => (Some("enter"), None),
        KeyCode::KeyF => (None, Some("f")),
        KeyCode::KeyG => (None, Some("g")),
        KeyCode::KeyZ => (None, Some("z")),
        KeyCode::KeyY => (None, Some("y")),
        KeyCode::KeyN => (None, Some("n")),
        KeyCode::KeyS => (Some("s"), None),
        KeyCode::Tab => (None, Some("tab")),
        KeyCode::F3 => (None, Some("f3")),
        KeyCode::Backspace => (None, Some("backspace")),
        KeyCode::Delete => (None, Some("delete")),
        KeyCode::Home => (None, Some("home")),
        KeyCode::End => (None, Some("end")),
        _ => (None, None),
    }
}

/// Teclas de edición que se repiten al mantenerlas.
fn k_rep(code: KeyCode) -> bool {
    matches!(code, KeyCode::Backspace | KeyCode::Delete)
}

struct WinState {
    window: Arc<Window>,
    surface: render::wgpu::Surface<'static>,
    cfg_surf: render::wgpu::SurfaceConfiguration,
    presenter: render::present::Presenter,
    r: Renderer,
    sh: Shell,
    inp: FrameInput,
    last: Instant,
    fps_t: Instant,
    fps_n: u32,
    cursor_prev: Option<(f32, f32)>,
}

struct App<'a> {
    cli: &'a Cli,
    reg: &'a Registry,
    st: Option<WinState>,
    err: Option<String>,
}

impl WinState {
    fn new(el: &ActiveEventLoop, cli: &Cli, reg: &Registry) -> Result<WinState, String> {
        let attrs = Window::default_attributes().with_title("viewer").with_inner_size(LogicalSize::new(cli.size.0, cli.size.1));
        let window = Arc::new(el.create_window(attrs).map_err(|e| format!("create_window: {e}"))?);
        let instance = Renderer::instance();
        let surface = instance.create_surface(window.clone()).map_err(|e| format!("create_surface: {e}"))?;
        let mut r = Renderer::with_instance(&instance, Some(&surface))?;
        println!("GPU: {}", r.adapter_name);
        let size = window.inner_size();
        let cfg_surf = r.configure_surface(&surface, size.width, size.height);
        let presenter = r.make_presenter(cfg_surf.format);
        let mut sh = Shell::open(cli, reg, &mut r)?;
        sh.ui.set_dpi_factor(window.scale_factor() as f32);
        Ok(WinState { window, surface, cfg_surf, presenter, r, sh, inp: FrameInput::default(), last: Instant::now(), fps_t: Instant::now(), fps_n: 0, cursor_prev: None })
    }

    fn redraw(&mut self, cli: &Cli, el: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.1);
        self.last = now;
        self.sh.ui_input.poll();
        let size = (self.cfg_surf.width, self.cfg_surf.height);
        self.sh.step(dt, &mut self.inp, size);
        self.sh.pump_reload(&mut self.r);
        self.inp.end_frame();
        let (surface, presenter) = (&self.surface, &self.presenter);
        let ok = self.sh.render(&mut self.r, size, |r, i, e, c, x| r.render_to_surface(surface, presenter, i, e, c, size.0, size.1, x));
        if !ok {
            let s = self.window.inner_size();
            self.cfg_surf = self.r.configure_surface(&self.surface, s.width, s.height);
        }
        self.fps_n += 1;
        if self.fps_t.elapsed().as_secs_f32() >= 1.0 {
            self.sh.fps = self.fps_n as f32 / self.fps_t.elapsed().as_secs_f32();
            self.window.set_title(&format!("viewer - {} - {} fps", self.sh.file, self.fps_n));
            self.fps_n = 0;
            self.fps_t = Instant::now();
        }
        let _ = (cli, el);
    }
}

impl ApplicationHandler for App<'_> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.st.is_none() {
            match WinState::new(el, self.cli, self.reg) {
                Ok(s) => self.st = Some(s),
                Err(e) => {
                    self.err = Some(e);
                    el.exit();
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        let cli = self.cli;
        let Some(st) = self.st.as_mut() else { return };
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(sz) if sz.width > 0 && sz.height > 0 => st.cfg_surf = st.r.configure_surface(&st.surface, sz.width, sz.height),
            WindowEvent::KeyboardInput { event, .. } => {
                let down = event.state == ElementState::Pressed;
                let PhysicalKey::Code(code) = event.physical_key else { return };
                if code == KeyCode::Escape && down {
                    if st.sh.pstate.is_editing() {
                        st.inp.pressed.push("escape".to_string());
                        return;
                    }
                    return el.exit();
                }
                if down && st.sh.pstate.is_editing() {
                    if let Some(t) = &event.text {
                        st.inp.typed.extend(t.chars().filter(|c| !c.is_control()));
                    }
                }
                let (held, press) = key_names(code);
                if let Some(k) = held {
                    st.inp.set_held(k, down);
                }
                if let (Some(k), true, true) = (press, down, !event.repeat || k_rep(code)) {
                    st.inp.pressed.push(k.to_string());
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = (position.x as f32, position.y as f32);
                if let Some(q) = st.cursor_prev {
                    st.inp.mouse_delta.0 += p.0 - q.0;
                    st.inp.mouse_delta.1 += p.1 - q.1;
                }
                st.cursor_prev = Some(p);
                st.inp.cursor = p;
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let d = state == ElementState::Pressed;
                match button {
                    MouseButton::Left => {
                        st.inp.left = d;
                        st.inp.clicked |= d;
                    }
                    MouseButton::Right => st.inp.right = d,
                    MouseButton::Middle => st.inp.middle = d,
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                st.inp.wheel += match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
            }
            WindowEvent::RedrawRequested => st.redraw(cli, el),
            _ => {}
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, _ev: DeviceEvent) {}

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(st) = &self.st {
            st.window.request_redraw();
        }
    }
}

/// Abre la ventana y corre hasta cerrarla.
pub fn run_window(cli: &Cli, reg: &Registry) -> Result<(), String> {
    let el = EventLoop::new().map_err(|e| format!("no se pudo crear el bucle de eventos / abrir la ventana: {e}"))?;
    el.set_control_flow(ControlFlow::Poll);
    let mut app = App { cli, reg, st: None, err: None };
    el.run_app(&mut app).map_err(|e| format!("bucle de eventos: {e}"))?;
    app.err.map_or(Ok(()), |e| Err(format!("no se pudo abrir la ventana: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paso_bonito() {
        for (ext, want) in [(8.0, 1.0), (16.0, 2.0), (40.0, 5.0), (80.0, 10.0), (0.8, 0.1), (3.0, 0.5)] {
            assert!((nice_step(ext) - want).abs() < 1e-5, "{ext} -> {}", nice_step(ext));
        }
    }
    #[test]
    fn rejilla_cubre_el_aabb_y_se_apoya_en_su_base() {
        let (c, half, step, axis) = grid_for(Some((Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0))));
        assert_eq!(c, Vec3::ZERO);
        assert!(half >= 1.0 && half / step >= 5.0 && axis >= step);
        let (c, ..) = grid_for(Some((Vec3::new(10.0, 3.0, 10.0), Vec3::new(20.0, 9.0, 14.0))));
        assert_eq!(c, Vec3::new(15.0, 3.0, 12.0));
        assert_eq!(grid_for(None).1, 10.0);
    }
    #[test]
    fn frames_por_guion() {
        let c = Cli::parse(&["a.glb".into(), "--script".into(), "f@1".into()]).unwrap();
        assert_eq!(frames_for(&c), 66);
        assert_eq!(frames_for(&Cli::parse(&["a.glb".into()]).unwrap()), 2);
        assert_eq!(frames_for(&Cli::parse(&["a.glb".into(), "--frames".into(), "7".into()]).unwrap()), 7);
    }
    #[test]
    fn teclas_de_edicion() {
        assert_eq!(key_names(KeyCode::Backspace).1, Some("backspace"));
        assert!(k_rep(KeyCode::Delete) && !k_rep(KeyCode::KeyF));
    }
    #[test]
    fn teclas_de_ventana() {
        assert_eq!(key_names(KeyCode::KeyW).0, Some("w"));
        assert_eq!(key_names(KeyCode::Tab).1, Some("tab"));
        assert_eq!(key_names(KeyCode::F11), (None, None));
    }
}

#[cfg(test)]
mod with_file_tests {
    use super::with_file;
    use std::path::Path;
    #[test]
    fn un_solo_nombre_de_fichero_en_el_error() {
        let f = Path::new("/x/c1.ev");
        assert_eq!(with_file(f, "/x/c1.ev: línea 3: mal".into()), "/x/c1.ev: línea 3: mal");
        assert_eq!(with_file(f, "c1.ev: mal".into()), "c1.ev: mal");
        assert_eq!(with_file(f, "línea 3: mal".into()), "/x/c1.ev: línea 3: mal");
    }
}
