//! Traduccion de las pantallas genericas: ninguna cadena fija sin clave y cambiar de idioma cambia la pantalla.
use i18n::{I18n, Translate};
use input::UiAction;
use state::{Inventory, Store};
use std::rc::Rc;
use ui::*;

struct Adapter(I18n);
impl UiText for Adapter {
    fn get(&self, key: &str, args: &[(&str, &str)]) -> Option<String> {
        self.0.has(key).then(|| self.0.text(key, args))
    }
    fn lang(&self) -> String {
        self.0.active()
    }
}
/// Devuelve `<clave>` para toda clave: lo que no salga asi es texto fijo.
struct Tag;
impl UiText for Tag {
    fn get(&self, key: &str, _a: &[(&str, &str)]) -> Option<String> {
        Some(format!("<{key}>"))
    }
}

fn labels(s: &MenuScreen) -> Vec<String> {
    s.menu().items.iter().map(|i| i.label.clone()).collect()
}

#[test]
fn ninguna_cadena_fija_sin_clave() {
    let tr: Option<Tr> = Some(Rc::new(Tag));
    for s in [main_menu_tr("T", tr.clone()), pause_menu_tr(tr.clone())] {
        for l in labels(&s) {
            assert!(l.starts_with("<engine.ui."), "texto fijo: {l}");
        }
    }
    assert_eq!(pause_menu_tr(tr.clone()).title(), "<engine.ui.pause.title>");
    let dir = std::env::temp_dir().join(format!("ui_tr_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let env = SaveEnv::new(&dir, 1, 3);
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    inv.add("x", 2).unwrap();
    inv.set_limit("x", Some(5)).unwrap();
    let mut ctx = GameCtx::new(&mut st, &mut inv);
    ctx.saves = Some(&env);
    let mut sl = SlotsScreen::new(SlotMode::Save).with_tr(tr.clone());
    sl.update(&mut ctx, &[], 0.0);
    for it in &sl.menu().items {
        assert!(it.label.starts_with("<engine.ui.slots."), "{}", it.label);
    }
    sl.update(&mut ctx, &[UiAction::Confirm], 0.0);
    assert_eq!(sl.message, "<engine.ui.slots.saved>");
    let mut iv = InventoryScreen::new().with_tr(tr);
    iv.update(&mut ctx, &[], 0.0);
    let mut u = Ui::new(FontSet::new(), Theme::builtin());
    u.begin_frame(1920, 1080);
    iv.draw(&mut u, &ctx);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn todas_las_claves_ui_existen_en_es_y_en() {
    let i = I18n::new();
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/screens.rs")).unwrap();
    let mut keys: Vec<&str> = src.split('"').filter(|s| s.starts_with("engine.ui.")).collect();
    keys.sort();
    keys.dedup();
    assert!(keys.len() >= 20, "{}", keys.len());
    for lang in ["es", "en"] {
        i.set_language(lang).unwrap();
        for k in &keys {
            assert!(i.has(k), "falta {k} en {lang}");
        }
    }
}

#[test]
fn cambiar_de_idioma_cambia_la_pantalla() {
    let i = I18n::new();
    i.set_language("es").unwrap();
    let tr: Option<Tr> = Some(Rc::new(Adapter(i.clone())));
    let mut p = pause_menu_tr(tr.clone());
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    let mut ctx = GameCtx::new(&mut st, &mut inv);
    let mut u = Ui::new(FontSet::new(), Theme::builtin());
    u.begin_frame(1920, 1080);
    p.draw(&mut u, &ctx);
    assert_eq!(labels(&p)[0], "Reanudar");
    let mut sl = SlotsScreen::new(SlotMode::Load).with_tr(tr.clone());
    let dir = std::env::temp_dir().join(format!("ui_tr2_{}", std::process::id()));
    let env = SaveEnv::new(&dir, 1, 2);
    ctx.saves = Some(&env);
    sl.update(&mut ctx, &[], 0.0);
    assert!(sl.menu().items[0].label.contains("vacia"));
    i.set_language("en").unwrap();
    p.draw(&mut u, &ctx);
    assert_eq!(labels(&p)[0], "Resume");
    sl.update(&mut ctx, &[], 0.0);
    assert!(sl.menu().items[0].label.contains("empty"), "{}", sl.menu().items[0].label);
    let mut iv = InventoryScreen::new().with_tr(tr);
    iv.draw(&mut u, &ctx);
    // sin traductor sigue el texto de respaldo
    assert_eq!(labels(&pause_menu())[0], "Reanudar");
    assert_eq!(labels(&main_menu("T"))[1], "Cargar partida");
    let _ = std::fs::remove_dir_all(&dir);
}
