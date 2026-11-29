//! Capturas headless con un visor de prueba (un cubo procedural): rejilla, ejes y panel. Sin ficheros externos.
//! Si no hay GPU/adaptador, las pruebas se saltan con un aviso. Las capturas van a `VIEWER_TEST_OUT` (si está definida).
use glam::{Mat4, Vec3};
use render::proc::MeshBuilder;
use render::{Model, ProcMaterial, Renderer};
use std::path::Path;
use viewer::camera::CameraKind;
use viewer::cli::Cli;
use viewer::input::FrameInput;
use viewer::panel::{ListEvent, ListState, Panel};
use viewer::shell::{simulate, Shell};
use viewer::viewer::{Frame, LoadCtx, Registry, Viewer};

#[derive(Default)]
struct Demo {
    cube: Option<Model>,
    list: ListState,
    picked: usize,
    side: f32,
}

impl Viewer for Demo {
    fn name(&self) -> &'static str {
        "demo"
    }
    fn camera_kind(&self) -> CameraKind {
        CameraKind::Orbit
    }
    fn bounds(&self) -> Option<(Vec3, Vec3)> {
        Some((Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0)))
    }
    fn load(&mut self, ctx: &mut LoadCtx, _path: &Path) -> Result<(), String> {
        let b = MeshBuilder::cuboid(2.0, 2.0, 2.0, 1.0);
        let strip = b.to_strip()?;
        let mat = ProcMaterial { color: [0.8, 0.45, 0.2, 1.0], ..Default::default() };
        self.cube = Some(ctx.renderer.upload_mesh(&mut ctx.assets, b.verts.clone(), &strip, &mat));
        self.side = 0.5;
        Ok(())
    }
    fn update(&mut self, _dt: f32, _i: &FrameInput) {}
    fn draw(&mut self, _r: &Renderer) -> Frame<'_> {
        let mut f = Frame::empty();
        if let Some(m) = &self.cube {
            f.instances.push(render::Instance { model: m, xf: Some(Mat4::IDENTITY) });
        }
        f.debug.aabb(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0), render::debug_draw::YELLOW);
        f.debug.sphere(Vec3::new(0.0, 1.0, 0.0), 1.4, 24, render::debug_draw::WHITE);
        f.debug.arrow(Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 3.2, 0.0), render::debug_draw::GREEN);
        f.labels.push(viewer::viewer::Label3d { pos: Vec3::new(1.0, 2.1, 1.0), text: "cubo".into(), color: [1.0; 4] });
        f
    }
    fn panel(&mut self, p: &mut Panel) {
        p.label("Lista");
        let items: Vec<String> = ["uno", "dos", "tres", "cuatro"].iter().map(|s| s.to_string()).collect();
        if p.list(&items, &mut self.list, 3) == ListEvent::Activated {
            self.picked = self.list.selected;
        }
        p.slider("lado", &mut self.side, 0.0, 1.0);
    }
}

fn reg() -> Registry {
    let mut r = Registry::new();
    r.register(&["demo"], || Box::new(Demo::default()));
    r
}

fn args(extra: &str) -> Cli {
    let mut v = vec!["cubo.demo".to_string()];
    v.extend(extra.split_whitespace().map(String::from));
    Cli::parse(&v).unwrap()
}

fn shot(r: &mut Renderer, cli: &Cli) -> (Shell, Vec<u8>) {
    let mut sh = Shell::open(cli, &reg(), r).unwrap();
    simulate(cli, &mut sh);
    let size = cli.size;
    let img = sh.render(r, size, |r, i, e, c, x| r.render_scene_ex(i, e, c, size.0, size.1, x));
    (sh, img)
}

fn save(name: &str, size: (u32, u32), img: &[u8]) {
    if let Ok(dir) = std::env::var("VIEWER_TEST_OUT") {
        std::fs::write(Path::new(&dir).join(name), render::png::encode_png(size.0, size.1, img)).unwrap();
    }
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

#[test]
fn cubo_con_ejes_rejilla_y_panel_difiere_solo_en_la_zona_del_panel() {
    let Some(mut r) = gpu() else { return };
    let (w, h) = (640u32, 360u32);
    let (_, con) = shot(&mut r, &args("--size 640x360"));
    let (_, sin) = shot(&mut r, &args("--size 640x360 --no-panel"));
    save("con_panel.png", (w, h), &con);
    save("sin_panel.png", (w, h), &sin);
    assert_eq!(con.len(), (w * h * 4) as usize);
    // el panel mide 340 unidades de interfaz * (h / 1080) píxeles
    let panel_px = (340.0 * h as f32 / 1080.0).ceil() as u32 + 1;
    let (mut dentro, mut fuera) = (0u32, 0u32);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            if con[i..i + 4] != sin[i..i + 4] {
                if x < panel_px {
                    dentro += 1;
                } else {
                    fuera += 1;
                }
            }
        }
    }
    assert!(dentro > 2000, "el panel debe cambiar su zona ({dentro})");
    assert_eq!(fuera, 0, "fuera del panel las capturas deben ser idénticas");
    // la escena no está vacía: no todo el fondo es del mismo color
    let first = &sin[0..4];
    assert!(sin.chunks(4).filter(|p| *p != first).count() > 5000);
}

#[test]
fn sin_rejilla_ni_ejes_cambia_la_imagen() {
    let Some(mut r) = gpu() else { return };
    let (_, a) = shot(&mut r, &args("--size 320x180 --no-panel"));
    let (_, b) = shot(&mut r, &args("--size 320x180 --no-panel --no-grid --no-axes"));
    save("sin_ayudas.png", (320, 180), &b);
    assert_ne!(a, b);
}

#[test]
fn guion_tab_f_g_y_panel_por_teclado_y_raton() {
    let Some(mut r) = gpu() else { return };
    // Tab: orbital -> libre; G: rejilla fuera; F3: inspector
    let cli = args("--size 640x360 --script tab@0.1;g@0.2;f3@0.3");
    let (sh, img) = shot(&mut r, &cli);
    save("tab_g_f3.png", (640, 360), &img);
    assert_eq!(sh.rig.kind, CameraKind::Free);
    assert!(!sh.show_grid && sh.show_inspector);
    // el clic sobre la casilla «Rejilla»: segunda fila de widgets del panel. Se calcula su y a partir del escalado.
    let mut cli = args("--size 640x360");
    let s = 360.0 / 1080.0;
    // título (34+4) + sección + etiqueta de cámara + casilla: el recorrido exacto lo fija el panel; se busca clicando cada fila
    let mut toggled = false;
    for y in (20..300).step_by(6) {
        cli.script = viewer::input::Script::parse(&format!("click@0.05={},{}", 60.0 * s, y)).unwrap();
        let mut sh = Shell::open(&cli, &reg(), &mut r).unwrap();
        simulate(&cli, &mut sh);
        if !sh.show_grid {
            toggled = true;
            break;
        }
    }
    assert!(toggled, "algún clic del panel debe llegar a la casilla de la rejilla");
    // navegación con el teclado: Abajo mueve el foco
    let mut cli = args("--size 640x360");
    cli.script = viewer::input::Script::parse("down@0.0-0.05").unwrap();
    let mut sh = Shell::open(&cli, &reg(), &mut r).unwrap();
    simulate(&cli, &mut sh);
    assert_eq!(sh.pstate.focus, 1);
}

#[test]
fn la_orbita_por_script_mueve_la_camara_y_f_la_reencuadra() {
    let Some(mut r) = gpu() else { return };
    let cli = args("--size 320x180 --script drag@0.1=100,30;wheel@0.2=3");
    let base = Shell::open(&args("--size 320x180"), &reg(), &mut r).unwrap().rig.camera();
    let mut sh = Shell::open(&cli, &reg(), &mut r).unwrap();
    simulate(&cli, &mut sh);
    let c = sh.rig.camera();
    assert!((c.eye - base.eye).length() > 0.5, "la cámara debe moverse");
    assert!((c.eye - c.target).length() < (base.eye - base.target).length(), "el zoom acerca");
    let cli = args("--size 320x180 --script drag@0.1=100,30;wheel@0.2=3;f@0.5");
    let mut sh = Shell::open(&cli, &reg(), &mut r).unwrap();
    simulate(&cli, &mut sh);
    let d0 = (base.eye - base.target).length();
    assert!(((sh.rig.camera().eye - sh.rig.camera().target).length() - d0).abs() < 1e-3);
}

