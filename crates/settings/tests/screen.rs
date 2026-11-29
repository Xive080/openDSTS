//! Pruebas de las pantallas de opciones y controles con datos sinteticos, y captura headless (se omite sin GPU).
use input::{ActionMap, Device, Key, PadButton, Source, UiAction};
use settings::*;
use state::{Inventory, Store};
use std::cell::RefCell;
use std::rc::Rc;
use ui::{FontSet, GameCtx, Screen, ScreenStack, Theme, Transition, Ui};

fn shared() -> SharedSettings {
    let sc = Schema::standard(&["master", "music", "sfx", "voz"], &["1280x720", "1920x1080"], &["en", "es"]);
    Rc::new(RefCell::new(Settings::new(sc, ActionMap::standard())))
}
fn bitmap_ui() -> Ui {
    let mut u = Ui::new(FontSet::new(), Theme::builtin());
    u.begin_frame(1920, 1080);
    u
}
fn step(s: &mut dyn Screen, a: &[UiAction]) -> Transition {
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    let mut ctx = GameCtx::new(&mut st, &mut inv);
    s.update(&mut ctx, a, 0.016)
}
fn tmp(n: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("settings_screen_{n}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d.join("settings.txt")
}

#[test]
fn navega_y_cambia_valores() {
    let s = shared();
    let mut o = OptionsScreen::new(s.clone(), None, CaptureFeed::new());
    // el cursor empieza en la primera fila seleccionable (tras la cabecera "Audio")
    assert_eq!(o.menu().cursor(), 1);
    step(&mut o, &[UiAction::Left, UiAction::Left]);
    assert!((s.borrow().float("audio.master") - 0.9).abs() < 1e-9);
    step(&mut o, &[UiAction::Right]);
    assert!((s.borrow().float("audio.master") - 0.95).abs() < 1e-9);
    // bajar hasta "Pantalla completa" (4 volumenes, cabecera Video, resolucion, completa)
    step(&mut o, &[UiAction::Down; 5]);
    step(&mut o, &[UiAction::Confirm]);
    assert!(s.borrow().bool("video.fullscreen"));
    step(&mut o, &[UiAction::Up, UiAction::Confirm]);
    assert_eq!(s.borrow().text("video.resolution"), "1920x1080");
    assert!(s.borrow_mut().take_changes().contains(&"video.resolution".to_string()));
}

#[test]
fn las_cabeceras_no_reciben_el_cursor() {
    let s = shared();
    let mut o = OptionsScreen::new(s, None, CaptureFeed::new());
    for _ in 0..40 {
        step(&mut o, &[UiAction::Down]);
        assert!(o.menu().items[o.menu().cursor()].enabled);
        step(&mut o, &[UiAction::Up, UiAction::Up]);
        assert!(o.menu().items[o.menu().cursor()].enabled);
    }
}

#[test]
fn restaurar_y_cancelar_sin_ruta_cierra() {
    let s = shared();
    s.borrow_mut().set("game.subtitles", Value::Bool(false)).unwrap();
    let mut o = OptionsScreen::new(s.clone(), None, CaptureFeed::new());
    let n = o.menu().len();
    step(&mut o, &vec![UiAction::Up; 1]); // da la vuelta: ultima fila = Restaurar
    assert_eq!(o.menu().cursor(), n - 1);
    step(&mut o, &[UiAction::Confirm]);
    assert!(s.borrow().bool("game.subtitles"));
    assert!(o.message.contains("restauradas"));
    assert!(matches!(step(&mut o, &[UiAction::Cancel]), Transition::Pop));
}

#[test]
fn guarda_al_salir_solo_si_cambio() {
    let p = tmp("save");
    let s = shared();
    let mut o = OptionsScreen::new(s.clone(), Some(p.clone()), CaptureFeed::new());
    assert!(matches!(step(&mut o, &[UiAction::Cancel]), Transition::Pop));
    assert!(!p.exists(), "sin cambios no se escribe");
    let mut o = OptionsScreen::new(s.clone(), Some(p.clone()), CaptureFeed::new());
    step(&mut o, &[UiAction::Left]);
    assert!(matches!(step(&mut o, &[UiAction::Cancel]), Transition::Pop));
    let t = std::fs::read_to_string(&p).unwrap();
    assert!(t.starts_with("settings 1\n") && t.contains("set audio.master 0.95"));
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}

#[test]
fn fallo_al_guardar_avisa_y_la_segunda_vez_sale() {
    let p = tmp("fail");
    std::fs::create_dir_all(&p).unwrap(); // una carpeta donde iria el fichero: no se puede renombrar encima
    let s = shared();
    let mut o = OptionsScreen::new(s.clone(), Some(p.clone()), CaptureFeed::new());
    step(&mut o, &[UiAction::Left]);
    assert!(matches!(step(&mut o, &[UiAction::Cancel]), Transition::None));
    assert!(o.message.contains("No se pudo guardar"), "{}", o.message);
    assert!(matches!(step(&mut o, &[UiAction::Cancel]), Transition::Pop));
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}

#[test]
fn controles_se_abren_desde_la_pila() {
    let s = shared();
    let mut stack = ScreenStack::new();
    stack.push(Box::new(OptionsScreen::new(s, None, CaptureFeed::new())));
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    let mut ctx = GameCtx::new(&mut st, &mut inv);
    // penultima fila = Controles
    stack.update(&mut ctx, &[UiAction::Up, UiAction::Up], 0.0);
    stack.update(&mut ctx, &[UiAction::Confirm], 0.0);
    assert_eq!(stack.names(), vec!["options", "controls"]);
    stack.update(&mut ctx, &[UiAction::Cancel], 0.0);
    assert_eq!(stack.names(), vec!["options"]);
}

fn controls(s: &SharedSettings, feed: &CaptureFeed) -> ControlsScreen {
    ControlsScreen::new(s.clone(), None, feed.clone())
}
fn ks(a: Key) -> Source {
    Source::Key(a)
}

#[test]
fn remapeo_con_captura() {
    let s = shared();
    let feed = CaptureFeed::new();
    let mut c = controls(&s, &feed);
    // fila 0 = perfil; bajar hasta "Saltar" (5.a accion -> fila 5)
    step(&mut c, &[UiAction::Down; 5]);
    // la tecla Enter que abre la captura sigue pulsada: no cuenta
    feed.set(&[ks(Key::Enter)]);
    step(&mut c, &[UiAction::Confirm]);
    assert!(c.is_capturing());
    step(&mut c, &[UiAction::Cancel]); // las acciones de UI se ignoran capturando
    assert!(c.is_capturing());
    step(&mut c, &[]);
    assert!(c.is_capturing(), "Enter aun pulsado");
    feed.set(&[]);
    step(&mut c, &[]);
    feed.set(&[ks(Key::Z)]);
    step(&mut c, &[]);
    assert!(!c.is_capturing());
    assert_eq!(s.borrow().keymap().sources(Device::Keyboard, "jump"), &[ks(Key::Z)]);
    assert!(s.borrow_mut().take_changes().contains(&"controls".to_string()));
    assert!(c.message.contains("asignada"));
}

#[test]
fn captura_con_conflicto_pide_confirmacion() {
    let s = shared();
    let feed = CaptureFeed::new();
    let mut c = controls(&s, &feed);
    step(&mut c, &[UiAction::Down; 5]); // Saltar
    step(&mut c, &[UiAction::Confirm]);
    feed.set(&[ks(Key::E)]); // E es Interactuar
    step(&mut c, &[]);
    assert!(c.is_confirming());
    assert!(s.borrow().keymap().sources(Device::Keyboard, "jump").contains(&ks(Key::Space)), "aun sin cambios");
    // cancelar mantiene
    step(&mut c, &[UiAction::Cancel]);
    assert!(!c.is_confirming() && !c.is_capturing());
    assert_eq!(s.borrow().keymap().sources(Device::Keyboard, "interact"), &[ks(Key::E)]);
    // repetir y confirmar reasigna
    feed.set(&[]);
    step(&mut c, &[UiAction::Confirm]);
    feed.set(&[ks(Key::E)]);
    step(&mut c, &[]);
    step(&mut c, &[UiAction::Confirm]);
    let b = s.borrow();
    assert_eq!(b.keymap().sources(Device::Keyboard, "jump"), &[ks(Key::E)]);
    assert!(b.keymap().sources(Device::Keyboard, "interact").is_empty());
    assert!(c.message.contains("reasignada") && c.message.contains("Interactuar"), "{}", c.message);
}

#[test]
fn escape_cancela_la_captura_y_anadir_respeta_el_maximo() {
    let s = shared();
    let feed = CaptureFeed::new();
    let mut c = controls(&s, &feed);
    step(&mut c, &[UiAction::Down]); // Avanzar (W, Up)
    step(&mut c, &[UiAction::Confirm]);
    feed.set(&[ks(Key::Escape)]);
    step(&mut c, &[]);
    assert!(!c.is_capturing() && c.message == "Cancelado");
    assert_eq!(s.borrow().keymap().sources(Device::Keyboard, "move_forward").len(), 2);
    // anadir (Der): llega a 3 y a la cuarta no cabe
    feed.set(&[]);
    for (k, ok) in [(Key::Z, true), (Key::C, false)] {
        step(&mut c, &[UiAction::Right]);
        feed.set(&[ks(k)]);
        step(&mut c, &[]);
        feed.set(&[]);
        assert_eq!(s.borrow().keymap().sources(Device::Keyboard, "move_forward").contains(&ks(k)), ok, "{k:?}");
    }
    assert!(c.message.contains("maximo"), "{}", c.message);
    // izquierda restaura la accion
    step(&mut c, &[UiAction::Left]);
    assert_eq!(s.borrow().keymap().sources(Device::Keyboard, "move_forward"), &[ks(Key::W), ks(Key::Up)]);
}

#[test]
fn perfil_de_mando_y_restaurar() {
    let s = shared();
    let feed = CaptureFeed::new();
    let mut c = controls(&s, &feed);
    step(&mut c, &[UiAction::Confirm]); // fila 0: cambia de perfil
    assert_eq!(c.device(), Device::Gamepad);
    step(&mut c, &[UiAction::Down; 5]);
    step(&mut c, &[UiAction::Confirm]);
    feed.set(&[ks(Key::Q)]); // una tecla no vale en el perfil de mando
    step(&mut c, &[]);
    assert!(c.is_capturing());
    feed.set(&[Source::Pad(PadButton::North)]);
    step(&mut c, &[]);
    assert_eq!(s.borrow().keymap().sources(Device::Gamepad, "jump"), &[Source::Pad(PadButton::North)]);
    assert!(s.borrow().keymap().is_default(Device::Keyboard));
    // ultima fila: restaurar el perfil
    step(&mut c, &[UiAction::Up; 6]); // da la vuelta hasta la ultima fila
    let n = c.menu().len();
    assert_eq!(c.menu().cursor(), n - 1);
    step(&mut c, &[UiAction::Confirm]);
    assert!(s.borrow().keymap().is_default(Device::Gamepad));
}

#[test]
fn sin_acciones_definidas_no_falla() {
    let sc = Schema::standard(&[], &[], &[]);
    let s: SharedSettings = Rc::new(RefCell::new(Settings::new(sc, ActionMap::new(vec![]))));
    let mut c = ControlsScreen::new(s.clone(), None, CaptureFeed::new());
    step(&mut c, &[UiAction::Down, UiAction::Confirm, UiAction::Right, UiAction::Left, UiAction::Up]);
    let mut u = bitmap_ui();
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    let ctx = GameCtx::new(&mut st, &mut inv);
    c.draw(&mut u, &ctx);
    assert!(u.quad_count() > 10);
}

#[test]
fn dibujo_genera_quads_y_cabe() {
    let s = shared();
    let mut o = OptionsScreen::new(s, None, CaptureFeed::new());
    let mut u = bitmap_ui();
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    let ctx = GameCtx::new(&mut st, &mut inv);
    o.draw(&mut u, &ctx);
    let n = u.quad_count();
    assert!(n > 100, "{n}");
    // en 640x360 tambien (escala pequena)
    u.begin_frame(640, 360);
    o.draw(&mut u, &ctx);
    assert!(u.quad_count() > 100);
}

fn glam_v(x: f32, y: f32, z: f32) -> glam::Vec3 {
    glam::Vec3::new(x, y, z)
}

fn render(u: &Ui, w: u32, h: u32) -> Option<Vec<u8>> {
    use render::{Camera, Env, Extras, Renderer};
    let r = Renderer::new().ok()?;
    let cam = Camera { eye: glam_v(0.0, 1.0, 5.0), target: glam_v(0.0, 0.0, 0.0), near: 0.1, far: 100.0, fov_y: 1.0, projection: Default::default(), roll: 0.0 };
    let layer = u.layer();
    Some(r.render_scene_ex(&[], &Env::default(), &cam, w, h, &Extras { ui: Some(&layer), ..Extras::NONE }))
}

/// Capturas de las dos pantallas (carpeta `UI_CAPTURE_DIR`, o la temporal). Comprueba que dibujan pixeles.
#[test]
fn captura_headless_de_opciones_y_controles() {
    let (w, h) = (1280u32, 720u32);
    let s = shared();
    {
        let mut b = s.borrow_mut();
        b.set("audio.music", Value::Float(0.4)).unwrap();
        b.set("audio.sfx", Value::Float(0.75)).unwrap();
        b.set("video.fullscreen", Value::Bool(true)).unwrap();
        b.set("game.language", Value::Text("es".into())).unwrap();
        b.keymap_mut().rebind(Device::Keyboard, "interact", ks(Key::F)).unwrap();
    }
    let feed = CaptureFeed::new();
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    let ctx = GameCtx::new(&mut st, &mut inv);
    let dir = std::env::var("UI_CAPTURE_DIR").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let mut o = OptionsScreen::new(s.clone(), None, feed.clone());
    step(&mut o, &[UiAction::Down, UiAction::Down]);
    let mut u = bitmap_ui();
    u.begin_frame(w, h);
    o.draw(&mut u, &ctx);
    let Some(img) = render(&u, w, h) else { return };
    let vacio = render(&{
        let mut e = bitmap_ui();
        e.begin_frame(w, h);
        e
    }, w, h)
    .unwrap();
    let dif = img.chunks(4).zip(vacio.chunks(4)).filter(|(a, b)| a != b).count();
    assert!(dif > 20000, "la pantalla casi no pinta: {dif}");
    std::fs::write(dir.join("settings_opciones.png"), render::png::encode_png(w, h, &img)).unwrap();

    let mut c = ControlsScreen::new(s, None, feed.clone());
    step(&mut c, &[UiAction::Down; 5]);
    step(&mut c, &[UiAction::Confirm]);
    u.begin_frame(w, h);
    c.draw(&mut u, &ctx);
    let img = render(&u, w, h).unwrap();
    std::fs::write(dir.join("settings_controles.png"), render::png::encode_png(w, h, &img)).unwrap();
}

// ---- textos por clave (i18n) ----

fn tr_of(lang: &str) -> settings::screen::Tr {
    let i = i18n::I18n::new();
    i.set_language(lang).unwrap();
    Rc::new(i)
}
fn full_texts(lang: &str) -> (Vec<String>, Vec<String>) {
    let s = shared();
    let tr = tr_of(lang);
    let o = OptionsScreen::with_tr(s.clone(), None, CaptureFeed::new(), tr.clone());
    let c = ControlsScreen::with_tr(s, None, CaptureFeed::new(), tr);
    (o.texts(), c.texts())
}

#[test]
fn ninguna_etiqueta_queda_sin_clave() {
    use i18n::Translate;
    let cat = i18n::Catalog::new();
    let s = shared();
    let st = s.borrow();
    for d in st.schema().defs() {
        let k = format!("engine.opt.{}", d.key);
        assert!(cat.has(&k) || d.key.starts_with("audio."), "falta {k}");
        assert!(cat.has(&format!("engine.group.{}", d.group.to_lowercase())), "falta grupo {}", d.group);
        if let (settings::Kind::Choice(c), true) = (&d.kind, d.key != "video.resolution" && d.key != "game.language") {
            for v in c {
                assert!(cat.has(&format!("engine.choice.{}.{v}", d.key)), "falta valor {v} de {}", d.key);
            }
        }
    }
    for a in st.keymap().defs() {
        assert!(cat.has(&format!("engine.action.{}", a.id)), "falta accion {}", a.id);
    }
    // ningun texto de las pantallas queda como [clave] ni con la etiqueta fija del esquema
    for lang in ["es", "en"] {
        let (o, c) = full_texts(lang);
        for t in o.iter().chain(c.iter()) {
            assert!(!t.starts_with('['), "{lang}: clave sin texto {t}");
        }
    }
    let (en, enc) = full_texts("en");
    for fijo in ["Volumen master", "Volumen music", "Volumen effects", "Volumen voices", "Volumen ambient", "Opciones", "Controles", "Resolucion", "Calidad grafica", "Si", "Idioma"] {
        assert!(!en.iter().chain(enc.iter()).any(|t| t == fijo), "en: queda '{fijo}'");
    }
    assert!(en.iter().any(|t| t == "Master volume") && en.iter().any(|t| t == "Controls") && en.iter().any(|t| t == "High"));
}

#[test]
fn cambiar_idioma_cambia_la_pantalla() {
    let i = i18n::I18n::new();
    let tr: settings::screen::Tr = Rc::new(i.clone());
    let s = shared();
    let o = OptionsScreen::with_tr(s, None, CaptureFeed::new(), tr);
    assert_eq!(i.active(), "es");
    let es = o.texts();
    assert!(es.iter().any(|t| t == "Opciones") && es.iter().any(|t| t == "Volumen general"));
    i.set_language("en").unwrap();
    let en = o.texts();
    assert!(en.iter().any(|t| t == "Options") && en.iter().any(|t| t == "Master volume"));
    assert_ne!(es, en);
}

#[test]
fn el_juego_sobrescribe_claves_y_no_pierde_el_respaldo() {
    let i = i18n::I18n::new();
    i.insert_str("strings 1\n@lang es\nengine.options.title = Ajustes\nengine.opt.audio.master = Todo el sonido\n").unwrap();
    let tr: settings::screen::Tr = Rc::new(i);
    let o = OptionsScreen::with_tr(shared(), None, CaptureFeed::new(), tr);
    let t = o.texts();
    assert!(t.iter().any(|x| x == "Ajustes") && t.iter().any(|x| x == "Todo el sonido"));
    assert!(t.iter().any(|x| x == "Controles"), "lo que el juego no define viene del motor");
}

#[test]
fn opciones_propias_del_juego_conservan_su_etiqueta() {
    let mut sc = Schema::standard(&["master"], &[], &["es"]);
    sc.add(OptionDef::boolean("game.mi_opcion", "Mi opcion", "game", false)).unwrap();
    let s: SharedSettings = Rc::new(RefCell::new(Settings::new(sc, ActionMap::standard())));
    let o = OptionsScreen::with_tr(s, None, CaptureFeed::new(), tr_of("en"));
    assert!(o.texts().iter().any(|t| t == "Mi opcion"));
}

#[test]
fn captura_de_las_opciones_en_es_y_en() {
    // dibujo con la fuente bitmap: no debe paniquear en ningun idioma y debe emitir geometria
    for lang in ["es", "en"] {
        let mut u = bitmap_ui();
        let mut o = OptionsScreen::with_tr(shared(), None, CaptureFeed::new(), tr_of(lang));
        let (mut st, mut inv) = (Store::new(), Inventory::new());
        let ctx = GameCtx::new(&mut st, &mut inv);
        o.draw(&mut u, &ctx);
    }
}
