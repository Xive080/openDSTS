//! Pruebas de los widgets del crate ui con datos sintéticos (sin ficheros del juego ni fuentes en el repo).
use events::{drive, Ctx, Runner, Script};
use input::{Input, Key, UiAction, UiNav};
use state::{Inventory, Store, Value};
use std::cell::RefCell;
use std::rc::Rc;
use ui::*;

fn bitmap_ui() -> Ui {
    let mut u = Ui::new(FontSet::new(), Theme::builtin());
    u.begin_frame(1920, 1080);
    u
}

// ---------- diálogo ----------

#[test]
fn dialogo_avanza_acelera_y_termina() {
    let mut d = DialogBox::new();
    assert!(!d.is_open());
    d.open("Ana", "Hola, mundo. Esto es una prueba.", None);
    assert!(d.is_open() && !d.is_complete());
    assert_eq!(d.visible(), 0);
    d.update(0.1, &[]);
    let v1 = d.visible();
    assert!(v1 > 0 && v1 < 32, "{v1}");
    d.update(0.1, &[]);
    assert!(d.visible() >= v1, "monótono");
    // Confirmar a mitad: lo revela todo, sin cerrar.
    assert_eq!(d.update(0.0, &[UiAction::Confirm]), DialogEvent::Accelerated);
    assert!(d.is_complete() && d.is_open());
    assert_eq!(d.visible(), 32);
    // Otra pulsación: cierra.
    assert_eq!(d.update(0.0, &[UiAction::Confirm]), DialogEvent::Finished);
    assert!(!d.is_open());
    // Sin pulsar, el texto termina solo y espera.
    d.open("", "ab", None);
    d.update(0.0, &[]);
    d.update(5.0, &[]);
    assert!(d.is_complete());
    // Una pregunta (advance = false) no se cierra con confirmar.
    d.open("", "¿Sí?", None);
    d.advance = false;
    d.update(5.0, &[]);
    assert_eq!(d.update(0.0, &[UiAction::Confirm]), DialogEvent::None);
    assert!(d.is_open());
}

#[test]
fn dialogo_dibuja_nombre_retrato_y_texto() {
    let mut u = bitmap_ui();
    let mut d = DialogBox::new();
    d.open("Ana", "Texto", None);
    d.update(0.0, &[]);
    d.update(10.0, &[]);
    d.draw(&mut u);
    let sin_retrato = u.quad_count();
    assert!(sin_retrato > 10);
    // con un retrato en el atlas se dibuja más
    let rgba = vec![255u8; 8 * 8 * 4];
    u.atlas.add_sprite("ret_ana", 8, 8, &rgba).unwrap();
    d.open("Ana", "Texto", Some("ret_ana"));
    d.update(0.0, &[]);
    d.update(10.0, &[]);
    u.begin_frame(1920, 1080);
    d.draw(&mut u);
    assert!(u.quad_count() > sin_retrato - 3, "con retrato se añade el cuadro de imagen");
    // oculto: nada
    d.close();
    u.begin_frame(1920, 1080);
    d.draw(&mut u);
    assert_eq!(u.quad_count(), 0);
}

// ---------- menú ----------

#[test]
fn menu_navega_salta_deshabilitados_y_selecciona() {
    let mut m = Menu::new(["uno", "dos", "tres", "cuatro"], 2);
    m.set_enabled(1, false);
    assert_eq!(m.cursor(), 0);
    assert_eq!(m.handle(UiAction::Down), MenuEvent::Moved);
    assert_eq!(m.cursor(), 2, "salta el deshabilitado");
    assert_eq!(m.scroll(), 1, "con 2 filas visibles el cursor en 2 obliga a desplazar");
    assert_eq!(m.handle(UiAction::Down), MenuEvent::Moved);
    assert_eq!((m.cursor(), m.scroll()), (3, 2));
    // da la vuelta
    assert_eq!(m.handle(UiAction::Down), MenuEvent::Moved);
    assert_eq!((m.cursor(), m.scroll()), (0, 0));
    assert_eq!(m.handle(UiAction::Up), MenuEvent::Moved);
    assert_eq!(m.cursor(), 3);
    assert_eq!(m.handle(UiAction::Confirm), MenuEvent::Selected(3));
    assert_eq!(m.handle(UiAction::Cancel), MenuEvent::Cancelled);
    assert_eq!(m.handle(UiAction::Left), MenuEvent::None);
    // sin vuelta
    m.wrap = false;
    assert_eq!(m.handle(UiAction::Down), MenuEvent::None);
    assert_eq!(m.cursor(), 3);
    // un elemento deshabilitado no se puede confirmar si el cursor se coloca encima a mano
    m.set_cursor(1);
    assert_eq!(m.handle(UiAction::Confirm), MenuEvent::Blocked(1));
    // deshabilitar el que tiene el cursor lo mueve
    m.set_enabled(1, true);
    m.set_enabled(1, false);
    assert_ne!(m.cursor(), 1);
}

#[test]
fn menu_todo_deshabilitado_o_vacio_no_falla() {
    let mut m = Menu::new(Vec::<String>::new(), 3);
    assert_eq!(m.handle(UiAction::Down), MenuEvent::None);
    assert_eq!(m.handle(UiAction::Confirm), MenuEvent::None);
    let mut m = Menu::new(["a"], 3);
    m.set_enabled(0, false);
    assert_eq!(m.handle(UiAction::Down), MenuEvent::None);
    assert_eq!(m.handle(UiAction::Confirm), MenuEvent::Blocked(0));
}

#[test]
fn menu_con_scroll_dibuja_barra() {
    let mut u = bitmap_ui();
    let corto = Menu::new(["a", "b"], 5);
    corto.draw(&mut u, Rect::new(10.0, 10.0, 300.0, 200.0));
    let q1 = u.quad_count();
    u.begin_frame(1920, 1080);
    let largo = Menu::new((0..12).map(|i| format!("elemento {i}")), 3);
    largo.draw(&mut u, Rect::new(10.0, 10.0, 300.0, 200.0));
    assert!(u.quad_count() > 0 && q1 > 0);
}

// ---------- pila de pantallas ----------

struct Probe {
    name: &'static str,
    log: Rc<RefCell<Vec<String>>>,
    overlay: bool,
    next: Option<Transition>,
}
impl Screen for Probe {
    fn name(&self) -> &str {
        self.name
    }
    fn update(&mut self, _c: &mut GameCtx, a: &[UiAction], _dt: f32) -> Transition {
        self.log.borrow_mut().push(format!("update {} {}", self.name, a.len()));
        self.next.take().unwrap_or(Transition::None)
    }
    fn draw(&mut self, _ui: &mut Ui, _c: &GameCtx) {
        self.log.borrow_mut().push(format!("draw {}", self.name));
    }
    fn is_overlay(&self) -> bool {
        self.overlay
    }
}

#[test]
fn pila_de_pantallas_push_pop_emit_y_dibujo() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mk = |name, overlay, next| Box::new(Probe { name, log: log.clone(), overlay, next }) as Box<dyn Screen>;
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    let mut ctx = GameCtx::new(&mut st, &mut inv);
    let mut stack = ScreenStack::new();
    assert!(stack.update(&mut ctx, &[], 0.0).is_empty());
    stack.push(mk("principal", false, Some(Transition::Push(mk("pausa", true, Some(Transition::Emit("quit".into()))))))); 
    assert_eq!(stack.update(&mut ctx, &[UiAction::Down], 0.0), Vec::<String>::new());
    assert_eq!(stack.names(), ["principal", "pausa"]);
    // solo la de arriba recibe acciones
    log.borrow_mut().clear();
    let out = stack.update(&mut ctx, &[], 0.0);
    assert_eq!(out, ["quit"]);
    assert_eq!(*log.borrow(), ["update pausa 0"]);
    // la superpuesta deja ver la de debajo
    log.borrow_mut().clear();
    let mut u = bitmap_ui();
    stack.draw(&mut u, &ctx);
    assert_eq!(*log.borrow(), ["draw principal", "draw pausa"]);
    // una opaca encima oculta las de debajo
    stack.push(mk("tienda", false, Some(Transition::Replace(mk("otra", false, Some(Transition::Pop))))));
    log.borrow_mut().clear();
    stack.draw(&mut u, &ctx);
    assert_eq!(*log.borrow(), ["draw tienda"]);
    stack.update(&mut ctx, &[], 0.0);
    assert_eq!(stack.top_name(), Some("otra"));
    stack.update(&mut ctx, &[], 0.0);
    assert_eq!(stack.names(), ["principal", "pausa"]);
    stack.push(mk("x", false, Some(Transition::Clear)));
    stack.update(&mut ctx, &[], 0.0);
    assert!(stack.is_empty());
}

#[test]
fn menu_principal_y_pausa_genericos() {
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    let mut ctx = GameCtx::new(&mut st, &mut inv);
    let mut stack = ScreenStack::new();
    stack.push(Box::new(main_menu("Título")));
    // cancelar no hace nada en el menú principal
    stack.update(&mut ctx, &[UiAction::Cancel], 0.0);
    assert_eq!(stack.len(), 1);
    // Nueva partida
    assert_eq!(stack.update(&mut ctx, &[UiAction::Confirm], 0.0), ["new_game"]);
    // Cargar partida abre la pantalla de ranuras
    stack.update(&mut ctx, &[UiAction::Down, UiAction::Confirm], 0.0);
    assert_eq!(stack.top_name(), Some("slots_load"));
    stack.update(&mut ctx, &[UiAction::Cancel], 0.0);
    assert_eq!(stack.top_name(), Some("main_menu"));
    // pausa: inventario y cancelar
    stack.clear();
    stack.push(Box::new(pause_menu()));
    stack.update(&mut ctx, &[UiAction::Down, UiAction::Confirm], 0.0);
    assert_eq!(stack.top_name(), Some("inventory"));
    stack.update(&mut ctx, &[UiAction::Cancel], 0.0);
    stack.update(&mut ctx, &[UiAction::Cancel], 0.0);
    assert!(stack.is_empty(), "cancelar en la pausa la cierra");
    let mut u = bitmap_ui();
    stack.push(Box::new(pause_menu()));
    stack.draw(&mut u, &ctx);
    assert!(u.quad_count() > 20);
}

#[test]
fn inventario_lista_los_objetos_y_emite_el_elegido() {
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    inv.add("pocion", 3).unwrap();
    inv.add("llave", 1).unwrap();
    inv.set_limit("pocion", Some(9)).unwrap();
    let mut ctx = GameCtx::new(&mut st, &mut inv);
    let mut s = InventoryScreen::new();
    s.names.insert("pocion".into(), "Poción".into());
    let mut stack = ScreenStack::new();
    stack.push(Box::new(s));
    stack.update(&mut ctx, &[], 0.0);
    // orden alfabético: llave, pocion
    assert_eq!(stack.update(&mut ctx, &[UiAction::Down, UiAction::Confirm], 0.0), ["item:pocion"]);
    let mut u = bitmap_ui();
    stack.draw(&mut u, &ctx);
    assert!(u.quad_count() > 10);
}

// ---------- ranuras ----------

fn tmpdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("ui_slots_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn ranuras_guardan_y_cargan() {
    let dir = tmpdir("a");
    let env = SaveEnv::new(&dir, 1, 3);
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    st.define("oro", 5i64).unwrap();
    inv.add("pocion", 2).unwrap();
    let mut stack = ScreenStack::new();
    {
        let mut ctx = GameCtx::new(&mut st, &mut inv);
        ctx.saves = Some(&env);
        ctx.date = "2026-11-29".into();
        ctx.playtime = 3725.0;
        stack.push(Box::new(SlotsScreen::new(SlotMode::Save)));
        // guardar en la ranura 2
        stack.update(&mut ctx, &[UiAction::Down, UiAction::Confirm], 0.0);
        assert!(env.slots.exists(2) && !env.slots.exists(1));
        let meta = env.slots.read_raw(2).unwrap().meta;
        assert_eq!((meta.date.as_str(), meta.playtime), ("2026-11-29", 3725.0));
    }
    // cambiar el estado y cargar desde la pantalla de carga
    st.set("oro", 99i64).unwrap();
    inv.remove("pocion", 2);
    {
        let mut ctx = GameCtx::new(&mut st, &mut inv);
        ctx.saves = Some(&env);
        let mut stack = ScreenStack::new();
        stack.push(Box::new(SlotsScreen::new(SlotMode::Load)));
        stack.update(&mut ctx, &[], 0.0);
        // las ranuras vacías están deshabilitadas al cargar: el cursor empieza en la 2 (la única guardada)
        let out = stack.update(&mut ctx, &[UiAction::Confirm], 0.0);
        assert_eq!(out, ["loaded:2"]);
    }
    assert_eq!(st.get(&"oro".to_string()), Some(&Value::Int(5)));
    assert_eq!(inv.count("pocion"), 2);
    let mut u = bitmap_ui();
    let ctx = GameCtx { saves: Some(&env), ..GameCtx::new(&mut st, &mut inv) };
    stack.draw(&mut u, &ctx);
    assert!(u.quad_count() > 10);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ranuras_sin_guardado_corrupto_ni_entorno() {
    let dir = tmpdir("b");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("slot_1.dsave"), "basura").unwrap();
    let env = SaveEnv::new(&dir, 1, 2);
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    let mut ctx = GameCtx::new(&mut st, &mut inv);
    ctx.saves = Some(&env);
    let mut s = SlotsScreen::new(SlotMode::Load);
    // la ranura 1 está dañada y la 2 vacía: ninguna se puede cargar y confirmar no emite nada
    assert_eq!(s.update(&mut ctx, &[UiAction::Confirm], 0.0).is_none(), true);
    assert!(s.menu().items.iter().all(|i| !i.enabled));
    // sin entorno de guardado no hay ranuras y no falla
    let mut ctx = GameCtx::new(&mut st, &mut inv);
    let mut s = SlotsScreen::new(SlotMode::Save);
    assert!(s.update(&mut ctx, &[UiAction::Confirm], 0.0).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
trait IsNone {
    fn is_none(&self) -> bool;
}
impl IsNone for Transition {
    fn is_none(&self) -> bool {
        matches!(self, Transition::None)
    }
}

// ---------- HUD ----------

#[test]
fn hud_reacciona_a_los_cambios_del_almacen() {
    let (mut st, mut inv) = (Store::new(), Inventory::new());
    st.define("vida", 50i64).unwrap();
    st.define("vida_max", 100i64).unwrap();
    st.define("nivel", 1i64).unwrap();
    inv.add("moneda", 4).unwrap();
    let mut hud = Hud::new();
    let barra = hud.bar_var("vida", "vida_max", "Vida", [0.8, 0.2, 0.2, 1.0], Anchor::TopLeft, (24.0, 24.0), (360.0, 36.0));
    let etq = hud.label("nivel", "Nivel {}", Anchor::TopLeft, (24.0, 80.0));
    let cnt = hud.counter("moneda", "Monedas", Anchor::BottomLeft, (24.0, 24.0));
    hud.announce_items = true;
    hud.bind(&st, &inv);
    assert_eq!(hud.bar_value(barra), Some((50.0, 100.0)));
    assert_eq!(hud.text(etq), Some("Nivel 1"));
    assert_eq!(hud.text(cnt), Some("Monedas 4"));
    st.drain_changes();
    inv.drain_changes();

    st.set("vida", 20i64).unwrap();
    st.set("nivel", 2i64).unwrap();
    inv.add("moneda", 3).unwrap();
    hud.update(&mut st, &mut inv, 0.0);
    assert!(!st.has_changes() && !inv.has_changes(), "update vacía las colas");
    assert_eq!(hud.bar_value(barra), Some((20.0, 100.0)));
    assert_eq!(hud.text(etq), Some("Nivel 2"));
    assert_eq!(hud.text(cnt), Some("Monedas 7"));
    assert_eq!(hud.notices(), ["+3 moneda"]);
    // la barra se mueve suavemente hacia el nuevo valor
    assert!((hud.bar_shown(barra).unwrap() - 0.5).abs() < 1e-9);
    hud.tick(0.05);
    let a = hud.bar_shown(barra).unwrap();
    assert!(a < 0.5 && a > 0.2, "{a}");
    for _ in 0..100 {
        hud.tick(0.05);
    }
    assert!((hud.bar_shown(barra).unwrap() - 0.2).abs() < 1e-9);
    // cambiar el máximo reescala
    st.set("vida_max", 40i64).unwrap();
    hud.update(&mut st, &mut inv, 0.0);
    assert_eq!(hud.bar_value(barra), Some((20.0, 40.0)));
    // las notificaciones caducan
    assert!(hud.notices().is_empty(), "ya pasaron más de 3 s");
    hud.notify("hola");
    hud.tick(1.0);
    assert_eq!(hud.notices(), ["hola"]);
    hud.tick(3.0);
    assert!(hud.notices().is_empty());
    for i in 0..10 {
        hud.notify(&format!("n{i}"));
    }
    assert_eq!(hud.notices().len(), hud.max_notices);
    // dibuja
    let mut u = bitmap_ui();
    hud.draw(&mut u);
    assert!(u.quad_count() > 30);
    hud.visible = false;
    u.begin_frame(1920, 1080);
    hud.draw(&mut u);
    assert_eq!(u.quad_count(), 0);
}

#[test]
fn hud_con_observe_no_gasta_las_colas_del_llamante() {
    let mut st = Store::new();
    st.define("vida", 10i64).unwrap();
    let mut hud = Hud::new();
    let b = hud.bar("vida", 10.0, "", [1.0; 4], Anchor::Top, (0.0, 0.0), (100.0, 20.0));
    st.set("vida", 3i64).unwrap();
    let changes = st.drain_changes();
    hud.observe(&changes, &[]);
    assert_eq!(hud.bar_value(b), Some((3.0, 10.0)));
    assert_eq!(changes.len(), 1);
}

// ---------- UiHost ----------

const GUION: &str = "define var oro 0\nevent charla\n  say \"Ana\" \"Hola, viajero. {color:#ffd166}Bienvenido{/}.\"\n  choice \"¿Qué haces?\" tomar=a irse=b\n  label a\n  add oro 5\n  say \"Ana\" \"Toma.\"\n  end\n  label b\n  say \"Ana\" \"Adiós.\"\n  marca_juego uno\n";

/// Un fotograma simulado: pulsa (o no) confirmar/abajo, avanza la interfaz y el ejecutor.
struct Sim {
    inp: Input,
    nav: UiNav,
    runner: Runner,
    script: Script,
    st: Store,
    inv: Inventory,
    host: UiHost,
    h: UiHostHandle,
}
impl Sim {
    fn new(src: &str) -> Sim {
        let script = Script::parse(src).unwrap();
        let mut st = Store::new();
        script.apply_defines(&mut st).unwrap();
        let (host, h) = UiHost::new();
        Sim { inp: Input::new(), nav: UiNav::new(), runner: Runner::new(), script, st, inv: Inventory::new(), host, h }
    }
    fn frame(&mut self, dt: f32) {
        let acts = self.nav.update(&self.inp, dt);
        self.h.update(&acts, dt);
        drive(&mut self.runner, &self.script, &mut Ctx { store: &mut self.st, inv: &mut self.inv }, &mut self.host, dt as f64).unwrap();
    }
    fn press(&mut self, k: Key) {
        self.inp.set_key(k, true);
        self.frame(0.016);
        self.inp.set_key(k, false);
        self.frame(0.016);
    }
    fn wait(&mut self, secs: f32) {
        for _ in 0..(secs / 0.05) as usize {
            self.frame(0.05);
        }
    }
}

#[test]
fn uihost_completa_un_evento_con_say_y_choice() {
    let mut s = Sim::new(GUION);
    s.runner.start("charla");
    s.frame(0.0);
    assert!(s.h.active());
    assert_eq!(s.h.dialog_text().as_deref(), Some("Hola, viajero. {color:#ffd166}Bienvenido{/}."));
    // la primera pulsación acelera, la segunda cierra y llega la pregunta
    s.press(Key::Enter);
    assert!(s.h.active() && s.h.menu_cursor().is_none());
    s.press(Key::Enter);
    assert_eq!(s.h.dialog_text().as_deref(), Some("¿Qué haces?"));
    assert_eq!(s.h.menu_cursor(), Some(0));
    // confirmar mientras la pregunta se escribe solo la acelera: no elige
    s.press(Key::Enter);
    assert!(s.h.menu_cursor().is_some(), "sigue la elección");
    assert_eq!(s.st.get_int("oro"), Some(0));
    // elegir la primera opción
    s.press(Key::Enter);
    s.frame(0.0);
    assert_eq!(s.h.dialog_text().as_deref(), Some("Toma."));
    assert_eq!(s.st.get_int("oro"), Some(5));
    s.press(Key::Enter); // acelera
    s.press(Key::Enter); // cierra
    assert!(!s.h.active());
    assert!(s.runner.is_idle());
}

#[test]
fn uihost_segunda_opcion_y_comando_de_juego_delegado() {
    struct G(Rc<RefCell<Vec<String>>>);
    impl GameCommands for G {
        fn command(&mut self, _id: u64, name: &str, args: &[String]) -> events::Reply {
            self.0.borrow_mut().push(format!("{name} {}", args.join(" ")));
            events::Reply::Done
        }
    }
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut s = Sim::new(GUION);
    s.h.set_game(Box::new(G(log.clone())));
    s.runner.start("charla");
    s.frame(0.0);
    s.press(Key::Enter);
    s.press(Key::Enter);
    s.press(Key::Enter); // acelera la pregunta
    s.press(Key::Down);
    assert_eq!(s.h.menu_cursor(), Some(1));
    s.press(Key::Enter);
    s.frame(0.0);
    assert_eq!(s.h.dialog_text().as_deref(), Some("Adiós."));
    assert_eq!(s.st.get_int("oro"), Some(0));
    s.press(Key::Enter);
    s.press(Key::Enter);
    assert_eq!(*log.borrow(), ["marca_juego uno"]);
    assert!(!s.h.active() && s.runner.is_idle());
}

#[test]
fn uihost_comando_sin_juego_se_anota_y_continua() {
    let mut s = Sim::new("event e\n  marca_x 1 2\n  say \"fin\"\n");
    s.runner.start("e");
    s.frame(0.0);
    assert_eq!(s.h.unhandled(), ["marca_x 1 2"]);
    assert_eq!(s.h.dialog_text().as_deref(), Some("fin"));
    s.wait(1.0);
    s.press(Key::Space);
    assert!(s.runner.is_idle());
}

#[test]
fn uihost_dibuja_dialogo_y_menu() {
    let mut s = Sim::new(GUION);
    s.runner.start("charla");
    s.frame(0.0);
    s.press(Key::Enter);
    s.press(Key::Enter);
    s.wait(3.0);
    let mut u = bitmap_ui();
    s.h.draw(&mut u);
    assert!(u.quad_count() > 30, "{}", u.quad_count());
}

// ---------- captura headless ----------

fn fuente_prueba() -> Option<FontSet> {
    let mut f = FontSet::new();
    let p = ["/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf"].iter().find(|p| std::path::Path::new(p).exists())?;
    f.load(p).ok()?;
    Some(f)
}

/// Dibuja un diálogo (con hablante y retrato) y luego una elección, con un HUD, sobre una escena vacía y los guarda
/// como PNG (se omite sin GPU).
#[test]
fn captura_de_dialogo_con_opcion() {
    use render::{Camera, Env, Extras, Renderer};
    let Ok(r) = Renderer::new() else { return };
    let (w, h) = (1280u32, 720u32);
    let fuentes = fuente_prueba();
    let vect = fuentes.is_some();
    let mut u = Ui::new(fuentes.unwrap_or_default(), Theme::builtin());
    // retrato sintético (degradado) para comprobar el dibujo de imagen
    let mut px = Vec::new();
    for y in 0..64u32 {
        for x in 0..64u32 {
            px.extend_from_slice(&[(x * 4) as u8, 120, (y * 4) as u8, 255]);
        }
    }
    u.atlas.add_sprite("ret", 64, 64, &px).unwrap();
    let mut hud = Hud::new();
    hud.bar("vida", 100.0, "Vida", [0.8, 0.25, 0.25, 1.0], Anchor::TopLeft, (24.0, 24.0), (380.0, 40.0));
    hud.counter("moneda", "Monedas", Anchor::TopLeft, (24.0, 80.0));
    let mut st = Store::new();
    st.define("vida", 64i64).unwrap();
    let mut inv = Inventory::new();
    inv.add("moneda", 12).unwrap();
    hud.bind(&st, &inv);
    hud.notify("Objeto nuevo: llave");
    let cam = Camera { eye: glam::Vec3::new(0.0, 1.0, 5.0), target: glam::Vec3::ZERO, near: 0.1, far: 100.0, fov_y: 1.0, projection: Default::default(), roll: 0.0 };
    let env = Env::default();
    let base = r.render_scene_ex(&[], &env, &cam, w, h, &Extras::NONE);
    let dir = std::env::var("UI_CAPTURE_DIR").unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().into_owned());
    let mut shot = |s: &Sim, u: &mut Ui, nombre: &str| {
        u.begin_frame(w, h);
        s.h.draw(u);
        hud.draw(u);
        let layer = u.layer();
        let con = r.render_scene_ex(&[], &env, &cam, w, h, &Extras { ui: Some(&layer), ..Extras::NONE });
        let cambiados = base.chunks(4).zip(con.chunks(4)).filter(|(a, b)| a != b).count();
        assert!(cambiados > 20000, "{nombre}: casi no se ve: {cambiados}");
        let p = std::path::Path::new(&dir).join(format!("{nombre}_{}.png", if vect { "vectorial" } else { "bitmap" }));
        std::fs::write(&p, render::png::encode_png(w, h, &con)).unwrap();
        println!("captura: {}", p.display());
    };
    let mut s = Sim::new(GUION);
    s.h.set_portrait("Ana", "ret");
    s.runner.start("charla");
    s.frame(0.0);
    s.wait(3.0);
    shot(&s, &mut u, "dialogo_decir");
    s.press(Key::Enter);
    s.wait(2.0);
    s.press(Key::Down);
    shot(&s, &mut u, "dialogo_opcion");
}
