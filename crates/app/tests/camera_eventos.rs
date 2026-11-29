//! Comandos de cámara en guiones sintéticos: `camera_wait` reanuda el guion, errores sin abortar, rutas y guardado.
#![cfg(feature = "events")]
use app::cam_glue::{parse_paths, CamDirector, CamLink, CamOpts, CameraHost};
use camera::{CameraCtx, NoCollider};
use events::{drive, Ctx, EventHost, Runner, Script, TestHost, WhenKind};
use glam::Vec3;
use state::{Inventory, Store};
use std::cell::RefCell;
use std::rc::Rc;

struct Banco {
    runner: Runner,
    script: Script,
    store: Store,
    inv: Inventory,
    host: Box<dyn EventHost>,
    dir: Rc<RefCell<CamDirector>>,
}
impl Banco {
    fn new(src: &str) -> Banco {
        let script = Script::parse(src).unwrap();
        let mut store = Store::new();
        script.apply_defines(&mut store).unwrap();
        let mut d = CamDirector::new(CamOpts::default(), Vec3::ZERO);
        d.paths = parse_paths("campath 1\npath giro\n0 0 4 10 0 1 0 50\n1 4 4 6 0 1 0 50 @mitad\n2 8 4 2 0 1 0 50\n").unwrap();
        let dir = Rc::new(RefCell::new(d));
        let link: CamLink = Rc::new(RefCell::new(dir.clone()));
        let host: Box<dyn EventHost> = Box::new(CameraHost::new(TestHost::new(), link));
        Banco { runner: Runner::new(), script, store, inv: Inventory::new(), host, dir }
    }
    /// Un fotograma: cámara y guion.
    fn frame(&mut self, dt: f32) {
        let ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
        self.dir.borrow_mut().update(&ctx, dt, Vec3::Y * 0.9);
        drive(&mut self.runner, &self.script, &mut Ctx { store: &mut self.store, inv: &mut self.inv }, self.host.as_mut(), dt as f64).unwrap();
    }
    fn run(&mut self, secs: f32) {
        for _ in 0..(secs * 60.0) as usize {
            self.frame(1.0 / 60.0);
        }
    }
}

const GUION: &str = "define var paso 0
event escena
 when trigger inicio
 set var paso 1
 camera iso 1
 camera_wait
 set var paso 2
 camera_shake 0.2 0.3
 camera_zone no_existe
 camera_fov 40 0
 camera_roll 5 0
 camera_path giro 2
 camera_wait
 set var paso 3
";

#[test]
fn camera_wait_reanuda_el_guion_cuando_acaba_la_transicion_y_la_ruta() {
    let mut b = Banco::new(GUION);
    b.run(0.1);
    assert_eq!(b.store.get_int("paso"), Some(0), "nada dispara antes del trigger");
    b.runner.fire(&b.script, WhenKind::Trigger, "inicio", &b.store, &b.inv);
    b.run(0.3);
    assert_eq!(b.store.get_int("paso"), Some(1), "esperando la transición de 1 s");
    assert!(b.dir.borrow().rig.borrow().in_transition());
    b.run(1.0);
    // acabó la transición: el guion sigue, lanza la ruta y vuelve a esperar
    assert_eq!(b.store.get_int("paso"), Some(2));
    assert_eq!(b.dir.borrow().kind(), "isometric");
    assert!(b.dir.borrow().busy());
    // errores acumulados, el guion no se aborta
    let errs = b.dir.borrow_mut().take_errors();
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].contains("no_existe"));
    // la ruta dura 2 s a velocidad 2 = 1 s, más el regreso
    b.run(3.0);
    assert_eq!(b.store.get_int("paso"), Some(3));
    assert!(b.runner.is_idle());
    assert!(!b.dir.borrow().busy());
    // el evento de ruta `@mitad` llegó una vez
    assert_eq!(b.dir.borrow_mut().take_path_events(), vec!["mitad".to_string()]);
    // fov y roll de guion aplicados
    assert!((b.dir.borrow().pose.fov_y - 40f32.to_radians()).abs() < 1e-3);
}

#[test]
fn la_gramatica_mal_escrita_no_aborta_y_el_resto_de_comandos_pasa_al_anfitrion() {
    let mut b = Banco::new("event e\n when trigger t\n camera volar\n camera_shake x\n play sonido\n camera_wait\n camera_pop\n");
    b.runner.fire(&b.script, WhenKind::Trigger, "t", &b.store, &b.inv);
    b.run(0.2);
    assert!(b.runner.is_idle(), "el guion terminó");
    let e = b.dir.borrow_mut().take_errors();
    assert_eq!(e.len(), 3, "{e:?}");
    assert!(e[0].contains("volar") && e[2].contains("camera_pop"));
}

#[test]
fn el_estado_de_la_camara_va_en_el_guardado() {
    let p = std::env::temp_dir().join(format!("cam_guardado_{}.ev", std::process::id()));
    std::fs::write(&p, "event e\n when trigger t\n camera iso 0\n").unwrap();
    let p = p.to_str().unwrap();
    let dir = Rc::new(RefCell::new(CamDirector::new(CamOpts::default(), Vec3::ZERO)));
    let mut g = app::events_glue::EventGlue::open(p, "m.dmap").unwrap();
    g.register_camera(dir.borrow().rig.clone());
    let link: CamLink = Rc::new(RefCell::new(dir.clone()));
    // el anfitrión de pruebas del glue no interpreta camera: se ejecuta con el CameraHost directamente
    let mut host = CameraHost::new(TestHost::new(), link);
    host.command(1, "camera", &["iso".into(), "0".into()]);
    let ctx = CameraCtx::at(Vec3::ZERO, &NoCollider);
    dir.borrow_mut().update(&ctx, 0.016, Vec3::ZERO);
    dir.borrow_mut().update(&ctx, 0.016, Vec3::ZERO);
    assert_eq!(dir.borrow().kind(), "isometric");
    let texto = g.snapshot(1, state::Meta::default()).to_string();
    assert!(texto.contains("section camera"), "{texto}");
    // otra sesión: cámara en tercera persona que se restaura a isométrica
    let dir2 = Rc::new(RefCell::new(CamDirector::new(CamOpts::default(), Vec3::ZERO)));
    let mut h = app::events_glue::EventGlue::open(p, "m.dmap").unwrap();
    h.register_camera(dir2.borrow().rig.clone());
    assert_eq!(dir2.borrow().kind(), "third_person");
    h.restore(&state::SaveData::parse(&texto).unwrap()).unwrap();
    assert_eq!(dir2.borrow().kind(), "isometric");
    std::fs::remove_file(p).ok();
}
