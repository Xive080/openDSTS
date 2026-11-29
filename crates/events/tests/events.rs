//! Pruebas de integración con datos sintéticos: condiciones, dialogos, elecciones, esperas,
//! saltos, bucles, guardado a mitad de evento y recarga en caliente.
use events::*;
use state::{Inventory, Persist, Store, StateError};
use std::cell::RefCell;
use std::rc::Rc;

fn setup(src: &str) -> (Script, Store, Inventory) {
    let sc = Script::parse(src).unwrap();
    let mut st = Store::new();
    sc.apply_defines(&mut st).unwrap();
    (sc, st, Inventory::new())
}

const BASE: &str = r#"
define flag visto false
define var oro 0
event entrada
  when trigger puerta
  if flag visto == false
  say "Guardia" "Alto"
  choice "¿Pasar?" si=pasar no=fuera
  label pasar
  set flag visto true
  add oro 5
  give llave 2
  marca "paso concedido"
  goto fin
  label fuera
  say "Guardia" "Vuelve"
  label fin
  end
"#;

#[test]
fn say_choice_y_comandos_con_anfitrion() {
    let (sc, mut st, mut inv) = setup(BASE);
    let mut r = Runner::new();
    let mut h = TestHost::new();
    h.choices.push_back(0);
    assert_eq!(r.fire(&sc, WhenKind::Trigger, "puerta", &st, &inv), ["entrada"]);
    drive(&mut r, &sc, &mut Ctx { store: &mut st, inv: &mut inv }, &mut h, 0.016).unwrap();
    assert_eq!(h.log, ["begin entrada", "say Guardia: Alto", "choice ¿Pasar? [si|no]", "cmd marca paso concedido", "end entrada"]);
    assert_eq!(st.get_bool("flags.visto"), Some(true));
    assert_eq!(st.get_int("oro"), Some(5));
    assert_eq!(inv.count("llave"), 2);
    assert!(r.is_idle());
    // la guarda impide repetir
    assert!(r.fire(&sc, WhenKind::Trigger, "puerta", &st, &inv).is_empty());
}

#[test]
fn elegir_la_otra_rama_y_respuesta_tardia() {
    let (sc, mut st, mut inv) = setup(BASE);
    let mut r = Runner::new();
    let mut h = TestHost { manual_say: true, ..Default::default() };
    r.start("entrada");
    let mut c = Ctx { store: &mut st, inv: &mut inv };
    drive(&mut r, &sc, &mut c, &mut h, 0.1).unwrap();
    assert_eq!(h.pending.len(), 1);
    // un tick sin respuesta no repite la solicitud
    drive(&mut r, &sc, &mut c, &mut h, 0.1).unwrap();
    assert_eq!(h.log.iter().filter(|l| l.starts_with("say")).count(), 1);
    let id = h.pending.pop().unwrap();
    assert!(r.answer(&sc, id + 99, Answer::Done).is_err());
    assert!(r.answer(&sc, id, Answer::Choice(0)).is_err());
    r.answer(&sc, id, Answer::Done).unwrap();
    drive(&mut r, &sc, &mut c, &mut h, 0.0).unwrap();
    let cid = h.pending.pop().unwrap();
    assert!(r.answer(&sc, cid, Answer::Choice(5)).is_err());
    assert!(r.answer(&sc, cid, Answer::Done).is_err());
    r.answer(&sc, cid, Answer::Choice(1)).unwrap();
    h.pending.clear();
    drive(&mut r, &sc, &mut c, &mut h, 0.0).unwrap();
    assert_eq!(h.log.last().unwrap(), "say Guardia: Vuelve");
    let id = h.pending.pop().unwrap();
    r.answer(&sc, id, Answer::Done).unwrap();
    drive(&mut r, &sc, &mut c, &mut h, 0.0).unwrap();
    assert_eq!(h.log.last().unwrap(), "end entrada");
    assert_eq!(c.store.get_bool("flags.visto"), Some(false));
}

#[test]
fn wait_corre_con_dt() {
    let (sc, mut st, mut inv) = setup("event e\n say \"a\"\n wait 1.0\n say \"b\"\n");
    let mut r = Runner::new();
    let mut h = TestHost::new();
    r.start("e");
    let mut c = Ctx { store: &mut st, inv: &mut inv };
    drive(&mut r, &sc, &mut c, &mut h, 0.0).unwrap();
    assert_eq!(h.log, ["begin e", "say : a"]);
    for _ in 0..3 {
        drive(&mut r, &sc, &mut c, &mut h, 0.25).unwrap();
    }
    assert_eq!(h.log.len(), 2, "aun no pasó 1 s");
    drive(&mut r, &sc, &mut c, &mut h, 0.25).unwrap();
    assert_eq!(h.log[2..], ["say : b", "end e"]);
}

#[test]
fn goto_bucles_y_limite_de_pasos() {
    // bucle con espera: legítimo
    let (sc, mut st, mut inv) = setup("define var n 0\nevent e\n label x\n add var n 1\n wait 0.1\n goto x if var n < 3\n");
    let mut r = Runner::new();
    let mut h = TestHost::new();
    r.start("e");
    let mut c = Ctx { store: &mut st, inv: &mut inv };
    for _ in 0..10 {
        drive(&mut r, &sc, &mut c, &mut h, 0.1).unwrap();
    }
    assert_eq!(c.store.get_int("n"), Some(3));
    assert!(r.is_idle());
    // bucle sin espera: lo corta el límite y avisa con la línea
    let (sc, mut st, mut inv) = setup("event e\n label x\n goto x\nevent f\n say \"vivo\"\n");
    assert!(has_errors(&validate(&sc, &ValidateOpts::default())));
    let mut r = Runner::new();
    r.max_steps = 50;
    r.start("e");
    r.start("f");
    let reqs = r.tick(0.0, &sc, &mut Ctx { store: &mut st, inv: &mut inv });
    assert!(reqs.iter().any(|q| matches!(q, Request::Failed { line: 2..=3, .. })), "{reqs:?}");
    assert!(reqs.iter().any(|q| matches!(q, Request::Say { .. })), "el siguiente evento sigue: {reqs:?}");
}

#[test]
fn call_vuelve_y_recursion_acotada() {
    let (sc, mut st, mut inv) = setup("event a\n say \"1\"\n call b\n say \"3\"\nevent b\n say \"2\"\n end\n say \"nunca\"\nevent r\n call r\n");
    let mut r = Runner::new();
    let mut h = TestHost::new();
    r.start("a");
    let mut c = Ctx { store: &mut st, inv: &mut inv };
    drive(&mut r, &sc, &mut c, &mut h, 0.0).unwrap();
    assert_eq!(h.log, ["begin a", "say : 1", "say : 2", "say : 3", "end a"]);
    r.start("r");
    let q = r.tick(0.0, &sc, &mut c);
    assert!(q.iter().any(|x| matches!(x, Request::Failed { msg, .. } if msg.contains("desbordada"))), "{q:?}");
}

#[test]
fn react_a_cambios_de_store_e_inventario() {
    let (sc, mut st, mut inv) = setup("define flag a false\nevent x\n when change flags.\n say \"cambio\"\nevent y\n when change item.llave\n say \"llave\"\n");
    let mut r = Runner::new();
    st.set_bool("flags.a", true).unwrap();
    inv.add("llave", 1).unwrap();
    inv.add("otro", 1).unwrap();
    assert_eq!(r.react(&sc, &mut st, &mut inv), 2);
    assert_eq!(r.queued(), ["x", "y"]);
    assert!(!st.has_changes() && !inv.has_changes());
}

#[test]
fn guardar_a_mitad_de_evento_y_cargar() {
    let src = "define var n 0\nevent e\n when trigger t\n add var n 1\n say \"uno\"\n wait 2\n choice \"?\" a=x b=y\n label x\n add var n 10\n label y\n end\nevent q\n say \"en cola\"\n";
    let (sc, mut st, mut inv) = setup(src);
    // 1) a mitad de un diálogo
    let mut r = Runner::new();
    let mut h = TestHost { manual_say: true, ..Default::default() };
    r.start("e");
    r.start("q");
    drive(&mut r, &sc, &mut Ctx { store: &mut st, inv: &mut inv }, &mut h, 0.0).unwrap();
    let text = r.save_text();
    assert!(text.contains("pending say") && text.contains("queue q"), "{text}");
    let r2 = Rc::new(RefCell::new(Runner::new()));
    r2.borrow_mut().load_text(&text).unwrap();
    assert_eq!(r2.borrow().save_text(), text, "ida y vuelta");
    let mut h2 = TestHost { manual_say: true, ..Default::default() };
    drive(&mut r2.borrow_mut(), &sc, &mut Ctx { store: &mut st, inv: &mut inv }, &mut h2, 0.0).unwrap();
    assert_eq!(h2.log, ["say : uno"], "la solicitud pendiente se vuelve a emitir");
    let id = h2.pending[0];
    r2.borrow_mut().answer(&sc, id, Answer::Done).unwrap();
    // 2) a mitad de una espera
    let mut c = Ctx { store: &mut st, inv: &mut inv };
    drive(&mut r2.borrow_mut(), &sc, &mut c, &mut h2, 0.5).unwrap(); // la espera nace con 2.0
    drive(&mut r2.borrow_mut(), &sc, &mut c, &mut h2, 0.5).unwrap();
    let t2 = r2.borrow().save_text();
    assert!(t2.contains("pending wait 1.5"), "{t2}");
    let mut r3 = Runner::new();
    r3.load_text(&t2).unwrap();
    let mut h3 = TestHost::new();
    h3.choices.push_back(0);
    drive(&mut r3, &sc, &mut c, &mut h3, 1.0).unwrap();
    assert!(h3.log.is_empty(), "faltaban 0.5 s");
    drive(&mut r3, &sc, &mut c, &mut h3, 0.6).unwrap();
    assert_eq!(h3.log[0], "choice ? [a|b]");
    assert_eq!(c.store.get_int("n"), Some(11));
    assert!(h3.log.contains(&"say : en cola".to_string()) && r3.is_idle());
    // errores de carga
    assert!(Runner::new().load_text("basura").is_err());
    assert!(Runner::new().load_text("runner 9\n").unwrap_err().contains("versión"));
    assert!(Runner::new().load_text("runner 1\npending say 3\n").is_err());
}

#[test]
fn guardado_completo_con_registry_y_savedata() {
    let (sc, mut st, mut inv) = setup("event e\n when trigger t\n say \"hola\"\n set var k 7\n");
    let r = Rc::new(RefCell::new(Runner::new()));
    let mut reg = state::Registry::new();
    reg.register("events", r.clone()).unwrap();
    let mut h = TestHost { manual_say: true, ..Default::default() };
    r.borrow_mut().start("e");
    drive(&mut r.borrow_mut(), &sc, &mut Ctx { store: &mut st, inv: &mut inv }, &mut h, 0.0).unwrap();
    let mut data = state::SaveData::capture(1, state::Meta::default(), &st, &inv);
    reg.collect(&mut data);
    let text = data.to_string();
    let back = state::SaveData::parse(&text).unwrap();
    r.borrow_mut().abort();
    assert!(reg.restore(&back).is_empty());
    assert_eq!(r.borrow().current(), Some("e"));
    let _: Option<StateError> = None;
}

#[test]
fn recarga_en_caliente_compatible_e_incompatible() {
    let dir = std::env::temp_dir().join(format!("events_reload_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("guion.ev");
    let v1 = "define var n 0\nevent e\n say \"a\"\n say \"b\"\n wait 5\n say \"c\"\n";
    std::fs::write(&path, v1).unwrap();
    let mut w = Watcher::new(&path);
    let mut script = Script::default();
    let mut runner = Runner::new();
    let opts = ValidateOpts::default();
    assert_eq!(reload_if_changed(&mut w, &mut script, &mut runner, &opts), Reload::Loaded { compatible: true, reason: String::new() });
    assert_eq!(reload_if_changed(&mut w, &mut script, &mut runner, &opts), Reload::Unchanged);
    let mut st = Store::new();
    let mut inv = Inventory::new();
    script.apply_defines(&mut st).unwrap();
    let mut h = TestHost::new();
    runner.start("e");
    let mut c = Ctx { store: &mut st, inv: &mut inv };
    drive(&mut runner, &script, &mut c, &mut h, 1.0).unwrap(); // en `wait 5`
    assert!(runner.save_text().contains("pending wait 5.0"));
    let bump = |secs: u64| {
        let f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(secs)).unwrap();
    };
    // v2: se inserta una línea antes: el wait se desplaza y se conserva
    std::fs::write(&path, "define var n 0\nevent e\n say \"nuevo\"\n say \"a\"\n say \"b\"\n wait 5\n say \"c\" \n say \"d\"\n").unwrap();
    bump(10);
    let r = reload_if_changed(&mut w, &mut script, &mut runner, &opts);
    assert_eq!(r, Reload::Loaded { compatible: true, reason: String::new() }, "{r:?}");
    assert!(runner.save_text().contains("frame e 3"), "{}", runner.save_text());
    let mut c = Ctx { store: &mut st, inv: &mut inv };
    drive(&mut runner, &script, &mut c, &mut h, 4.5).unwrap();
    assert!(!h.log.iter().any(|l| l.contains("say : c")), "faltaban 0.5 s");
    drive(&mut runner, &script, &mut c, &mut h, 1.0).unwrap();
    assert!(h.log.contains(&"say : d".to_string()));
    // v3 con error de sintaxis: se rechaza y se conserva el guion
    std::fs::write(&path, "event e\n say\n").unwrap();
    bump(20);
    let before = script.clone();
    assert!(matches!(reload_if_changed(&mut w, &mut script, &mut runner, &opts), Reload::Failed(m) if m.contains("línea 2")));
    assert_eq!(script, before);
    // v4 con error de validación: también se rechaza
    std::fs::write(&path, "event e\n goto nada\n").unwrap();
    bump(30);
    assert!(matches!(reload_if_changed(&mut w, &mut script, &mut runner, &opts), Reload::Failed(_)));
    // v5 incompatible: el evento en curso desaparece
    let mut runner = Runner::new();
    runner.start("e");
    let mut st2 = Store::new();
    let mut c = Ctx { store: &mut st2, inv: &mut inv };
    let mut h = TestHost { manual_say: true, ..Default::default() };
    drive(&mut runner, &script, &mut c, &mut h, 0.0).unwrap();
    std::fs::write(&path, "event otro\n say \"x\"\n").unwrap();
    bump(40);
    let r = reload_if_changed(&mut w, &mut script, &mut runner, &opts);
    assert!(matches!(&r, Reload::Loaded { compatible: false, reason } if reason.contains("'e'")), "{r:?}");
    assert!(runner.is_idle());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn errores_con_linea_en_parser_y_validador() {
    let e = Script::parse("event a\n  say \"x\"\n  choice \"p\" mal\n").unwrap_err();
    assert_eq!((e.line, e.to_string().starts_with("línea 3:")), (3, true));
    let sc = Script::parse("event a\n when trigger t\n  call nadie\n  set flag z 1\n").unwrap();
    let issues = validate(&sc, &ValidateOpts::default());
    assert_eq!(issues.iter().filter(|i| i.error).map(|i| i.line).collect::<Vec<_>>(), [3, 4]);
    assert!(issues[0].to_string().contains("línea 3"));
}

const TIENDA: &str = r#"
define var oro 0
event comprar
  when trigger mostrador
  take moneda 3 else sin_fondos
  give pan 1
  say "Tendero" "Gracias"
  end
  label sin_fondos
  say "Tendero" "No te alcanza"
event sin_etiqueta
  when trigger otro
  take moneda 1 else fallo_global
  say "ok"
event fallo_global
  say "Global"
"#;

#[test]
fn take_else_salta_sin_quitar_nada() {
    let (sc, mut st, mut inv) = setup(TIENDA);
    assert!(!has_errors(&validate(&sc, &ValidateOpts::default())), "{:?}", validate(&sc, &ValidateOpts::default()));
    let mut r = Runner::new();
    let mut h = TestHost::new();
    inv.add("moneda", 2).unwrap();
    r.fire(&sc, WhenKind::Trigger, "mostrador", &st, &inv);
    drive(&mut r, &sc, &mut Ctx { store: &mut st, inv: &mut inv }, &mut h, 0.016).unwrap();
    assert!(h.log.contains(&"say Tendero: No te alcanza".to_string()), "{:?}", h.log);
    assert_eq!((inv.count("moneda"), inv.count("pan")), (2, 0));
    // con fondos: quita y sigue
    h.log.clear();
    inv.add("moneda", 1).unwrap();
    r.fire(&sc, WhenKind::Trigger, "mostrador", &st, &inv);
    drive(&mut r, &sc, &mut Ctx { store: &mut st, inv: &mut inv }, &mut h, 0.016).unwrap();
    assert!(h.log.contains(&"say Tendero: Gracias".to_string()), "{:?}", h.log);
    assert_eq!((inv.count("moneda"), inv.count("pan")), (0, 1));
    // el destino puede ser un evento
    h.log.clear();
    r.fire(&sc, WhenKind::Trigger, "otro", &st, &inv);
    drive(&mut r, &sc, &mut Ctx { store: &mut st, inv: &mut inv }, &mut h, 0.016).unwrap();
    assert!(h.log.contains(&"say : Global".to_string()) || h.log.iter().any(|l| l.contains("Global")), "{:?}", h.log);
}

#[test]
fn validador_detecta_take_else_roto() {
    let sc = Script::parse("event a\n when trigger t\n take x 1 else nada\n").unwrap();
    let v = validate(&sc, &ValidateOpts::default());
    assert!(v.iter().any(|i| i.error && i.msg.contains("nada")), "{v:?}");
    let sc = Script::parse("event a\n when trigger t\n take x 1 else l\n label l\n say \"s\"\n").unwrap();
    assert!(!has_errors(&validate(&sc, &ValidateOpts::default())));
}

/// Un anfitrión con interfaz responde más tarde por `poll_answers`: `drive` las entrega antes de avanzar.
#[test]
fn drive_entrega_las_respuestas_diferidas_del_anfitrion() {
    struct Diferido(Vec<(u64, Answer)>, Vec<u64>);
    impl EventHost for Diferido {
        fn say(&mut self, id: u64, _: &str, _: &str) -> Reply { self.1.push(id); Reply::Later }
        fn choice(&mut self, _: u64, _: &str, _: &[String]) -> Reply { Reply::Later }
        fn command(&mut self, _: u64, _: &str, _: &[String]) -> Reply { Reply::Done }
        fn poll_answers(&mut self) -> Vec<(u64, Answer)> { std::mem::take(&mut self.0) }
    }
    let (sc, mut st, mut inv) = setup("define var n 0\nevent e\n  say \"x\"\n  add var n 1\n");
    let mut r = Runner::new();
    r.start("e");
    let mut h = Diferido(vec![], vec![]);
    drive(&mut r, &sc, &mut Ctx { store: &mut st, inv: &mut inv }, &mut h, 0.0).unwrap();
    assert_eq!(st.get_int("n"), Some(0));
    h.0.push((h.1[0], Answer::Done));
    h.0.push((9999, Answer::Done)); // caducada: se descarta sin error
    drive(&mut r, &sc, &mut Ctx { store: &mut st, inv: &mut inv }, &mut h, 0.0).unwrap();
    assert_eq!(st.get_int("n"), Some(1));
    assert!(r.is_idle());
}
