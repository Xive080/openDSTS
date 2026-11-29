//! Ampliación del trait `Viewer` y del panel, de extremo a extremo con GPU: cámara inicial y peticiones de cámara,
//! `camera_hint`, recarga en caliente con renderizador, título largo, desplazamiento del panel y campo de texto.
//! Visores de prueba propios (sin datos de ningún juego). Sin GPU las pruebas se saltan con aviso.
//! Las capturas van a `VIEWER_TEST_OUT` si está definida.
use glam::Vec3;
use render::{Camera, Renderer};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use viewer::camera::{CameraKind, CameraRequest};
use viewer::cli::Cli;
use viewer::panel::Panel;
use viewer::shell::{simulate, simulate_with, Shell};
use viewer::viewer::{default_registry, Frame, LoadCtx, Registry, Viewer};
use viewer::input::FrameInput;

thread_local! {
    static HINTS: RefCell<Vec<(u32, u32)>> = const { RefCell::new(Vec::new()) };
    static LAST_CAM: Cell<Option<Camera>> = const { Cell::new(None) };
    static RELOADS: Cell<u32> = const { Cell::new(0) };
    static NAME: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Visor de prueba: AABB grande, cámara inicial propia, una petición de cámara a los 5 fotogramas, recarga pedida a los 3,
/// filas de relleno (`--rows N`) y un campo de texto.
#[derive(Default)]
struct Probe {
    frames: u32,
    reload_asked: bool,
    name: String,
    rows: usize,
    told: bool,
}

impl Viewer for Probe {
    fn name(&self) -> &'static str {
        "probe"
    }
    fn camera_kind(&self) -> CameraKind {
        CameraKind::Free
    }
    fn bounds(&self) -> Option<(Vec3, Vec3)> {
        Some((Vec3::new(-300.0, 0.0, -300.0), Vec3::new(300.0, 40.0, 300.0)))
    }
    fn initial_camera(&self) -> Option<CameraRequest> {
        Some(CameraRequest { pos: Vec3::new(1.0, 2.0, 3.0), yaw: 0.25, pitch: -0.5 })
    }
    fn camera_hint(&mut self, cam: &Camera, size: (u32, u32)) {
        HINTS.with(|h| h.borrow_mut().push(size));
        LAST_CAM.with(|c| c.set(Some(*cam)));
    }
    fn take_camera_request(&mut self) -> Option<CameraRequest> {
        (self.frames == 5 && !std::mem::replace(&mut self.told, true)).then_some(CameraRequest { pos: Vec3::new(50.0, 60.0, 70.0), yaw: -0.7, pitch: -0.2 })
    }
    fn wants_reload(&self) -> bool {
        self.reload_asked
    }
    fn reload(&mut self, ctx: &mut LoadCtx) -> Result<(), String> {
        // con acceso al renderizador: se puede subir una malla
        let b = render::proc::MeshBuilder::cuboid(1.0, 1.0, 1.0, 1.0);
        let strip = b.to_strip()?;
        let _m = ctx.renderer.upload_mesh(&mut ctx.assets, b.verts.clone(), &strip, &render::ProcMaterial::default());
        self.reload_asked = false;
        RELOADS.with(|r| r.set(r.get() + 1));
        Ok(())
    }
    fn load(&mut self, _ctx: &mut LoadCtx, _p: &Path) -> Result<(), String> {
        self.rows = _ctx.cli.flag("--rows").and_then(|s| s.parse().ok()).unwrap_or(0);
        Ok(())
    }
    fn update(&mut self, _dt: f32, _i: &FrameInput) {
        self.frames += 1;
        self.reload_asked |= self.frames == 3;
    }
    fn draw(&mut self, _r: &Renderer) -> Frame<'_> {
        Frame::empty()
    }
    fn panel(&mut self, p: &mut Panel) {
        if p.text_field("Nombre", &mut self.name) {
            NAME.with(|n| *n.borrow_mut() = self.name.clone());
        }
        for i in 0..self.rows {
            p.button(&format!("fila {i}"));
        }
    }
}

fn reg() -> Registry {
    let mut r = Registry::new();
    r.register(&["probe"], || Box::new(Probe::default()));
    r
}

fn cli(file: &str, extra: &str) -> Cli {
    let mut v = vec![file.to_string()];
    v.extend(extra.split_whitespace().map(String::from));
    Cli::parse(&v).unwrap()
}

fn gpu() -> Option<Renderer> {
    match Renderer::new() {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SALTADA: sin GPU ({e})");
            None
        }
    }
}

fn capture(sh: &mut Shell, r: &mut Renderer, c: &Cli, name: &str) -> Vec<u8> {
    let size = c.size;
    let img = sh.render(r, size, |r, i, e, cam, x| r.render_scene_ex(i, e, cam, size.0, size.1, x));
    if let Ok(dir) = std::env::var("VIEWER_TEST_OUT") {
        std::fs::write(Path::new(&dir).join(name), render::png::encode_png(size.0, size.1, &img)).unwrap();
    }
    img
}

fn diff(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count()
}

#[test]
fn camara_inicial_hint_y_peticion() {
    let Some(mut r) = gpu() else { return };
    HINTS.with(|h| h.borrow_mut().clear());
    let c = cli("a.probe", "--size 320x180");
    let mut sh = Shell::open(&c, &reg(), &mut r).unwrap();
    // la cámara inicial del visor gana al encuadre por AABB
    assert_eq!(sh.rig.free.pos, Vec3::new(1.0, 2.0, 3.0));
    assert!((sh.rig.free.yaw - 0.25).abs() < 1e-5 && (sh.rig.free.pitch + 0.5).abs() < 1e-5);
    for _ in 0..4 {
        sh.step(1.0 / 60.0, &mut FrameInput::default(), (320, 180));
    }
    assert!((sh.rig.free.pos - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-4, "aún sin petición");
    sh.step(1.0 / 60.0, &mut FrameInput::default(), (320, 180));
    let h = HINTS.with(|h| h.borrow().clone());
    assert_eq!(h.len(), 5);
    assert!(h.iter().all(|s| *s == (320, 180)), "el visor recibe el tamaño de la ventana");
    assert!((sh.rig.free.pos - Vec3::new(50.0, 60.0, 70.0)).length() < 1e-4, "la petición mueve la cámara");
    assert!((sh.rig.free.yaw + 0.7).abs() < 1e-5);
    // el render también entrega la cámara actual
    let _ = capture(&mut sh, &mut r, &c, "trait_camara.png");
    let cam = LAST_CAM.with(|c| c.get()).unwrap();
    assert!((cam.eye - Vec3::new(50.0, 60.0, 70.0)).length() < 1e-4);
}

#[test]
fn la_recarga_recibe_el_renderizador_solo_con_bucle_que_lo_tiene() {
    let Some(mut r) = gpu() else { return };
    let c = cli("a.probe", "--size 160x90 --frames 8");
    RELOADS.with(|x| x.set(0));
    let mut sh = Shell::open(&c, &reg(), &mut r).unwrap();
    simulate(&c, &mut sh);
    assert_eq!(RELOADS.with(|x| x.get()), 0, "simulate sin renderizador no recarga");
    let mut sh = Shell::open(&c, &reg(), &mut r).unwrap();
    simulate_with(&c, &mut sh, Some(&mut r));
    assert_eq!(RELOADS.with(|x| x.get()), 1, "recarga una vez con renderizador");
}

const LARGE_FOG: &str = "dmap 1\nname grande\nsky 0.55 0.66 0.82\nfog 0.6 0.65 0.7 80 400\nsun 0.45 0.85 0.35 1.1\nambient 0.62 0.68 0.76 0.34 0.32 0.26\n
entity a custom proc:box\n  pos 0 -1 -200\n  prop args 200 1 60 0.45 0.55 0.40\n
entity b custom proc:box\n  pos 0 -1 200\n  prop args 200 1 60 0.40 0.50 0.45\n
entity torre custom proc:box\n  pos 40 15 0\n  prop args 6 30 6 0.8 0.5 0.3\n";

fn tmpdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("viewer_trait_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn mapa_grande_con_niebla_arranca_desde_arriba_y_atras_y_la_recarga_rehace_la_geometria() {
    let Some(mut r) = gpu() else { return };
    let d = tmpdir("mapa");
    let f = d.join("grande.dmap");
    std::fs::write(&f, LARGE_FOG).unwrap();
    let c = cli(&f.display().to_string(), "--size 480x270");
    let mut sh = Shell::open(&c, &default_registry(), &mut r).unwrap();
    let cam = sh.rig.camera();
    assert!(sh.rig.kind == CameraKind::Free);
    assert!(cam.eye.y > 40.0, "desde arriba: {:?}", cam.eye);
    assert!(cam.eye.z > 100.0, "y atrás: {:?}", cam.eye);
    assert!(cam.target.y < cam.eye.y, "mirando hacia abajo");
    simulate(&c, &mut sh);
    let antes = capture(&mut sh, &mut r, &c, "mapa_grande_niebla.png");
    // sin niebla el mapa grande se queda a ras de suelo (cámara por defecto de la libre)
    std::fs::write(d.join("sinniebla.dmap"), LARGE_FOG.replace("fog 0.6 0.65 0.7 80 400\n", "")).unwrap();
    let c2 = cli(&d.join("sinniebla.dmap").display().to_string(), "--size 480x270");
    let sh2 = Shell::open(&c2, &default_registry(), &mut r).unwrap();
    assert!(sh2.rig.camera().eye.y < cam.eye.y, "sin niebla no cambia la cámara");
    // recarga en caliente: se añade una entidad y, pasado el sondeo, la geometría nueva aparece en la captura
    let nuevo = LARGE_FOG.to_string() + "entity extra custom proc:box\n  pos 0 0 150\n  prop args 80 40 8 0.9 0.1 0.1\n";
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(&f, nuevo).unwrap();
    for _ in 0..45 {
        sh.step(1.0 / 60.0, &mut FrameInput::default(), c.size);
        sh.pump_reload(&mut r);
    }
    let despues = capture(&mut sh, &mut r, &c, "mapa_grande_recargado.png");
    assert!(diff(&antes, &despues) > 300, "la geometria recargada debe verse ({})", diff(&antes, &despues));
}

#[test]
fn titulo_largo_en_una_linea_sin_pisar_la_seccion_vista() {
    let Some(mut r) = gpu() else { return };
    let corto = cli("a.probe", "--size 640x360 --frames 3");
    let largo = cli("un_nombre_de_fichero_larguisimo_que_no_cabe_en_el_panel_lateral_version_12_final.probe", "--size 640x360 --frames 3");
    let mut s1 = Shell::open(&corto, &reg(), &mut r).unwrap();
    simulate(&corto, &mut s1);
    let a = capture(&mut s1, &mut r, &corto, "titulo_corto.png");
    let mut s2 = Shell::open(&largo, &reg(), &mut r).unwrap();
    simulate(&largo, &mut s2);
    let b = capture(&mut s2, &mut r, &largo, "titulo_largo.png");
    assert!(diff(&a, &b) > 100, "el titulo cambia");
    // todo lo que queda por debajo de la fila del titulo (48 u de interfaz) es identico: no se parte ni empuja nada
    let (w, h) = (640usize, 360usize);
    let from = (50.0 * h as f32 / 1080.0).ceil() as usize + 1;
    let panel = (340.0 * h as f32 / 1080.0) as usize;
    let mut distintos = 0;
    for y in from..h {
        for x in 0..panel {
            let i = (y * w + x) * 4;
            distintos += (a[i..i + 4] != b[i..i + 4]) as u32;
        }
    }
    assert_eq!(distintos, 0, "bajo el titulo el panel debe ser igual con titulo corto y largo");
}

#[test]
fn el_panel_se_desplaza_con_la_rueda_y_con_el_teclado() {
    let Some(mut r) = gpu() else { return };
    let base = cli("a.probe", "--size 640x360 --rows 40 --frames 3");
    let mut s0 = Shell::open(&base, &reg(), &mut r).unwrap();
    simulate(&base, &mut s0);
    let sin = capture(&mut s0, &mut r, &base, "scroll_inicio.png");
    assert_eq!(s0.pstate.scroll, 0.0);
    assert!(s0.pstate.content_h > 1080.0);
    // la rueda con el cursor sobre el panel (el clic lo coloca en una zona sin widgets)
    let mut c = cli("a.probe", "--size 640x360 --rows 40");
    c.script = viewer::input::Script::parse("click@0.05=10,5;wheel@0.1=-6").unwrap();
    let mut s1 = Shell::open(&c, &reg(), &mut r).unwrap();
    simulate(&c, &mut s1);
    assert!((s1.pstate.scroll - 240.0).abs() < 1e-3, "{}", s1.pstate.scroll);
    let con = capture(&mut s1, &mut r, &c, "scroll_rueda.png");
    assert!(diff(&sin, &con) > 2000);
    // la rueda fuera del panel mueve la cámara y no el panel
    let mut c2 = cli("a.probe", "--size 640x360 --rows 40");
    c2.script = viewer::input::Script::parse("wheel@0.1=-6").unwrap();
    let mut s2 = Shell::open(&c2, &reg(), &mut r).unwrap();
    simulate(&c2, &mut s2);
    assert_eq!(s2.pstate.scroll, 0.0);
    // el teclado: bajar el foco hasta el final arrastra el panel
    let mut c3 = cli("a.probe", "--size 640x360 --rows 40");
    c3.script = viewer::input::Script::parse("down@0.0-3.0").unwrap();
    let mut s3 = Shell::open(&c3, &reg(), &mut r).unwrap();
    simulate(&c3, &mut s3);
    assert!(s3.pstate.scroll > 100.0 && s3.pstate.focus > 10, "scroll {} foco {}", s3.pstate.scroll, s3.pstate.focus);
    capture(&mut s3, &mut r, &c3, "scroll_teclado.png");
}

#[test]
fn campo_de_texto_por_guion() {
    let Some(mut r) = gpu() else { return };
    // se busca el clic que cae en el campo (el panel fija la fila; se recorre la altura como en los demas tests)
    let s = 360.0 / 1080.0;
    let mut hit = None;
    for y in (20..300).step_by(4) {
        let mut c = cli("a.probe", "--size 640x360");
        c.script = viewer::input::Script::parse(&format!("click@0.05={},{y}", 60.0 * s)).unwrap();
        let mut sh = Shell::open(&c, &reg(), &mut r).unwrap();
        simulate(&c, &mut sh);
        if sh.pstate.is_editing() {
            hit = Some(y);
            break;
        }
    }
    let y = hit.expect("algun clic debe empezar la edicion del campo");
    NAME.with(|n| n.borrow_mut().clear());
    let mut c = cli("a.probe", "--size 640x360");
    c.script = viewer::input::Script::parse(&format!("click@0.05={},{y};type@0.2=Hola g;type@0.3=ato;backspace@0.4;home@0.5;type@0.6=>>;f@0.8;w@0.85-0.9", 60.0 * s)).unwrap();
    let mut sh = Shell::open(&c, &reg(), &mut r).unwrap();
    let kind0 = sh.rig.kind;
    simulate(&c, &mut sh);
    assert!(sh.pstate.is_editing());
    assert_eq!(NAME.with(|n| n.borrow().clone()), ">>Hola gat", "tecleo, Borrar, Inicio");
    assert_eq!(sh.rig.kind, kind0);
    let img = capture(&mut sh, &mut r, &c, "campo_texto_editando.png");
    // Esc cancela y restaura
    let mut c3 = cli("a.probe", "--size 640x360");
    c3.script = viewer::input::Script::parse(&format!("click@0.05={},{y};type@0.2=abc;escape@0.3", 60.0 * s)).unwrap();
    let mut sh3 = Shell::open(&c3, &reg(), &mut r).unwrap();
    simulate(&c3, &mut sh3);
    assert!(!sh3.pstate.is_editing(), "Esc termina la edicion");
    let fin = capture(&mut sh3, &mut r, &c3, "campo_texto_cancelado.png");
    assert!(diff(&img, &fin) > 100);
}
