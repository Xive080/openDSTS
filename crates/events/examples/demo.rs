//! Ejemplo con datos sintéticos: carga un guion, dispara un trigger, responde con un
//! anfitrión que imprime por consola y guarda/restaura el estado a mitad de evento.
//! Uso: `cargo run -p events --example demo [guion.ev]` (sin argumento usa uno incrustado).
use events::*;
use state::{Inventory, Persist, Store};

const DEMO: &str = r#"
# Guion sintético: un cofre que da una moneda una sola vez
define flag cofre_abierto false
define var monedas 0

event cofre
  when trigger cofre_1
  if flag cofre_abierto == false
  say "Cofre" "Está cerrado con un candado."
  choice "¿Forzarlo?" si=forzar no=dejar
  label forzar
  wait 0.5
  sonido "crujido" 1.0          # comando del juego: el motor solo lo reenvía
  set flag cofre_abierto true
  give moneda 1
  add monedas 1
  say "Cofre" "¡Dentro había una moneda!"
  end
  label dejar
  say "Cofre" "Mejor lo dejas."

event avisar
  when change item.moneda
  say "Sistema" "Tienes monedas."
"#;

fn main() {
    let src = match std::env::args().nth(1) {
        Some(p) => std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}")),
        None => DEMO.to_string(),
    };
    let script = match Script::parse(&src) {
        Ok(s) => s,
        Err(e) => return eprintln!("error: {e}"),
    };
    let mut store = Store::new();
    let mut inv = Inventory::new();
    script.apply_defines(&mut store).unwrap();
    let issues = validate(&script, &ValidateOpts::with_store(&store));
    for i in &issues {
        println!("{i}");
    }
    if has_errors(&issues) {
        return;
    }
    println!("--- forma canónica ---\n{}", script.to_string().trim());

    let mut runner = Runner::new();
    let mut host = TestHost { manual_say: true, ..Default::default() };
    host.choices.push_back(0);
    runner.fire(&script, WhenKind::Trigger, "cofre_1", &store, &inv);
    drive(&mut runner, &script, &mut Ctx { store: &mut store, inv: &mut inv }, &mut host, 0.0).unwrap();
    // el jugador cierra el diálogo; la elección se resuelve; llega a `wait 0.5`
    host.manual_say = false;
    let id = host.pending.remove(0);
    runner.answer(&script, id, Answer::Done).unwrap();
    drive(&mut runner, &script, &mut Ctx { store: &mut store, inv: &mut inv }, &mut host, 0.2).unwrap();

    // guardar a mitad de evento (durante la espera) y restaurar en un ejecutor nuevo
    let saved = runner.save_text();
    println!("--- estado del ejecutor guardado ---\n{}", saved.trim());
    let mut restored = Runner::new();
    restored.load_text(&saved).unwrap();
    for _ in 0..5 {
        drive(&mut restored, &script, &mut Ctx { store: &mut store, inv: &mut inv }, &mut host, 0.2).unwrap();
        restored.react(&script, &mut store, &mut inv);
    }
    println!("--- registro del anfitrión ---");
    for l in &host.log {
        println!("{l}");
    }
    println!("monedas = {:?}, objeto moneda = {}", store.get_int("monedas"), inv.count("moneda"));
}
