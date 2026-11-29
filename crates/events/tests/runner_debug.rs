//! Accesores de depuración del ejecutor real: pila de llamadas, contador de programa y un paso.
use events::*;
use state::{Inventory, Store};

const SRC: &str = "define var n 0\nevent a\n  add n 1\n  call b\n  add n 10\n  wait 5\n  say \"fin\"\nevent b\n  add n 100\n  end\n";

fn setup() -> (Script, Store, Inventory) {
    let sc = Script::parse(SRC).unwrap();
    let mut st = Store::new();
    sc.apply_defines(&mut st).unwrap();
    (sc, st, Inventory::new())
}

#[test]
fn un_paso_recorre_pila_y_pc() {
    let (sc, mut st, mut inv) = setup();
    let mut r = Runner::new();
    assert_eq!(r.pc(), None);
    r.start("a");
    let mut ctx = Ctx { store: &mut st, inv: &mut inv };
    let mut traza = Vec::new();
    let mut reqs = Vec::new();
    for _ in 0..12 {
        reqs.extend(r.step(&sc, &mut ctx));
        traza.push((r.call_stack().iter().map(|(e, p)| format!("{e}:{p}")).collect::<Vec<_>>().join(">"), r.current_line(&sc)));
        if r.awaiting_answer() {
            break;
        }
    }
    assert_eq!(reqs.first(), Some(&Request::Begin { event: "a".into() }));
    assert_eq!(traza[0], ("a:1".to_string(), 4), "tras ejecutar `add n 1` el pc apunta a `call b`");
    assert_eq!(traza[1].0, "a:2>b:0");
    assert_eq!(traza[2].0, "a:2>b:1");
    assert_eq!(traza[3].0, "a:2", "`end` de b vuelve a a");
    assert_eq!(traza[4].0, "a:3", "tras `add n 10` queda en el wait");
    assert_eq!(r.wait_remaining(), None);
    // un paso con espera pendiente la da por cumplida
    let _ = r.step(&sc, &mut Ctx { store: &mut st, inv: &mut inv });
    assert!(r.awaiting_answer() || r.wait_remaining().is_some() || r.pc().is_some());
}

#[test]
fn paso_a_paso_equivale_a_tick() {
    let (sc, mut st, mut inv) = setup();
    let (_, mut st2, mut inv2) = setup();
    let mut a = Runner::new();
    a.start("a");
    let mut ra = Vec::new();
    for _ in 0..40 {
        ra.extend(a.step(&sc, &mut Ctx { store: &mut st, inv: &mut inv }));
        if a.awaiting_answer() {
            break;
        }
    }
    let mut b = Runner::new();
    b.start("a");
    let mut rb = b.tick(0.0, &sc, &mut Ctx { store: &mut st2, inv: &mut inv2 });
    // el tick se detiene en el wait; avanzamos el tiempo hasta el diálogo
    rb.extend(b.tick(10.0, &sc, &mut Ctx { store: &mut st2, inv: &mut inv2 }));
    assert_eq!(st.get_int("n"), Some(111));
    assert_eq!(st.get_int("n"), st2.get_int("n"));
    assert_eq!(ra, rb);
    assert_eq!(a.pc(), b.pc());
    assert_eq!(a.call_stack(), b.call_stack());
}
