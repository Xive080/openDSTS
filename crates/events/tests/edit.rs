//! Pruebas de la edición de guiones sobre texto: posiciones, trivia, operaciones, deshacer y
//! propiedades con un generador pseudoaleatorio propio (semilla fija, sin crates externos).
use events::edit::*;
use events::*;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize { (self.next() % n.max(1) as u64) as usize }
    fn chance(&mut self, pct: usize) -> bool { self.below(100) < pct }
}

/// Guion sintético con comentarios únicos `#cN`, líneas en blanco y textos con `#` entre comillas.
fn gen(rng: &mut Rng, n_events: usize, crlf: bool, final_nl: bool) -> String {
    let mut c = 0usize;
    let mut cm = |rng: &mut Rng| {
        c += 1;
        let _ = rng;
        format!("#c{c}")
    };
    let mut out: Vec<String> = vec![format!("# cabecera {}", cm(rng)), String::new()];
    out.push("define flag f0 false".into());
    out.push(format!("define var v0 0   {}", cm(rng)));
    for i in 0..n_events {
        if rng.chance(40) {
            out.push(String::new());
        }
        if rng.chance(50) {
            out.push(cm(rng));
        }
        out.push(format!("event e{i}{}", if rng.chance(30) { format!("   {}", cm(rng)) } else { String::new() }));
        for _ in 0..rng.below(3) {
            let k = ["trigger", "interact", "enter", "change"][rng.below(4)];
            out.push(format!("  when {k} t{}{}", rng.below(50), if rng.chance(30) { format!(" {}", cm(rng)) } else { String::new() }));
        }
        if rng.chance(30) {
            out.push("  if flag f0 == false".into());
        }
        let mut labels = 0;
        for _ in 0..2 + rng.below(7) {
            if rng.chance(25) {
                out.push(format!("  {}", cm(rng)));
            }
            if rng.chance(10) {
                out.push(String::new());
            }
            let ind = ["  ", "    ", "\t"][rng.below(3)];
            let tgt = rng.below(n_events);
            let line = match rng.below(9) {
                0 => format!("say \"N\" \"texto # no comentario {}\"", rng.below(99)),
                1 => "set flag f0 true".to_string(),
                2 => format!("add v0 {}", rng.below(9)),
                3 => format!("give llave {}", 1 + rng.below(3)),
                4 => format!("play musica{} \"a b\"", rng.below(5)),
                5 => format!("call e{tgt}"),
                6 => format!("goto e{tgt} if v0 > {}", rng.below(5)),
                7 => {
                    labels += 1;
                    format!("label l{labels}")
                }
                _ => format!("take llave else e{tgt}"),
            };
            let tr = if rng.chance(25) { format!("   {}", cm(rng)) } else { String::new() };
            out.push(format!("{ind}{line}{tr}"));
        }
        if rng.chance(50) {
            let j = rng.below(n_events);
            out.push(format!("  choice \"¿?\" si=ca{i} no=cb{i}"));
            out.push("  end".into());
            out.push(format!("  label ca{i}"));
            out.push(format!("  goto e{j}"));
            out.push(format!("  label cb{i}"));
            out.push("  end".into());
        }
    }
    if rng.chance(50) {
        out.push(String::new());
        out.push(cm(rng));
    }
    let eol = if crlf { "\r\n" } else { "\n" };
    let mut s = out.join(eol);
    if final_nl {
        s.push_str(eol);
    }
    s
}

/// Fragmentos `#cN` del texto (los comentarios únicos del generador).
fn comments(s: &str) -> Vec<String> {
    let b = s.as_bytes();
    let mut v = Vec::new();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'#' && b[i + 1] == b'c' {
            let mut j = i + 2;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            v.push(s[i..j].to_string());
            i = j;
        } else {
            i += 1;
        }
    }
    v.sort();
    v
}

fn lines_of(s: &str) -> Vec<&str> { s.split_inclusive('\n').collect() }

fn check_positions(src: &str) {
    let sc = Script::parse(src).unwrap();
    let raw: Vec<&str> = src.lines().collect();
    let mut trivia = sc.tail.lead.len();
    let mut code = 0;
    let mut chk = |m: &Meta, first_word: &str| {
        code += 1;
        trivia += m.lead.len();
        let l = raw[m.line - 1];
        assert!(l[m.col..].starts_with(first_word), "{l:?} col {} {first_word}", m.col);
        assert!(l[..m.col].chars().all(char::is_whitespace));
        assert_eq!(&l[m.tokens[0].start..m.tokens[0].end], first_word);
        assert!(m.trail.is_empty() || m.trail.trim_start().starts_with('#') || m.trail.trim().is_empty(), "{:?}", m.trail);
        assert_eq!(l[m.tokens.last().unwrap().end..], m.trail);
        for (k, t) in m.lead.iter().enumerate() {
            assert_eq!(raw[m.line - 1 - m.lead.len() + k], t);
        }
    };
    for d in &sc.defines {
        chk(&d.meta, "define");
    }
    for e in &sc.events {
        chk(&e.meta, "event");
        assert!(e.meta.end_line >= e.line);
        for w in &e.whens {
            chk(&w.meta, "when");
        }
        for g in &e.guard_meta {
            chk(g, "if");
        }
        let mut last = e.line;
        for i in &e.body {
            assert_eq!(i.line, i.meta.line);
            assert!(i.line > last);
            last = i.line;
            let w = raw[i.line - 1].split_whitespace().next().unwrap().to_string();
            chk(&i.meta, &w);
        }
        assert_eq!(last.max(e.whens.last().map_or(0, |w| w.meta.line)).max(e.line), e.meta.end_line);
    }
    assert_eq!(code + trivia, raw.len(), "toda línea es código o trivia");
}

#[test]
fn posiciones_y_trivia() {
    let src = "# cab\n\n  # otro\ndefine flag a true  # fin\nevent x   # e\n\twhen trigger \"a b\"  # w\n  say \"hola # no\" # sí\n\n  end\n# cola\n";
    let sc = Script::parse(src).unwrap();
    assert_eq!(sc.defines[0].meta.lead, ["# cab", "", "  # otro"]);
    assert_eq!(sc.defines[0].meta.trail, "  # fin");
    let e = &sc.events[0];
    assert_eq!((e.meta.line, e.meta.end_line, e.meta.col), (5, 9, 0));
    assert_eq!(e.whens[0].meta.col, 1);
    assert_eq!(e.body[0].meta.col, 2);
    assert_eq!(e.body[0].meta.trail, " # sí");
    assert_eq!(e.body[0].meta.tokens.len(), 2);
    assert_eq!(e.body[1].meta.lead, [""]);
    assert_eq!(e.body[1].meta.attached(), 0);
    assert_eq!(sc.tail.lead, ["# cola"]);
    check_positions(src);
    let mut rng = Rng(7);
    for k in 0..30 {
        check_positions(&gen(&mut rng, 1 + k % 12, k % 3 == 0, k % 2 == 0));
    }
}

#[test]
fn meta_no_afecta_a_la_igualdad() {
    let a = Script::parse("event a\n  say \"x\"\n").unwrap();
    let b = Script::parse("# c\n\nevent a   # z\n\n      say \"x\"\n").unwrap();
    assert_eq!(a.events[0].body, b.events[0].body);
}

const S: &str = "# guion\ndefine flag f false\n\n# bienvenida\nevent a   # cab\n  when trigger t1\n  say \"hola\"   # dice\n  label x\n  # va a b\n  goto b\n  call b\n  take llave else b\n  goto x\n  end\n\nevent b\n  say \"b\"\n  goto a if flag f\n";

#[test]
fn renombrar_evento_y_referencias() {
    let e = rename_event(S, "b", "bb").unwrap();
    assert_eq!(e.nuevo_texto, S.replace("event b", "event bb").replace("goto b", "goto bb").replace("call b", "call bb").replace("else b", "else bb"));
    assert_eq!(e.rangos_cambiados, vec![10..13, 16..17]);
    assert!(e.avisos.is_empty());
    // la etiqueta 'x' no es evento: renombrar 'a' no toca 'goto x'
    let e = rename_event(S, "a", "inicio").unwrap();
    assert!(e.nuevo_texto.contains("goto inicio if flag f") && e.nuevo_texto.contains("goto x\n"));
    assert_eq!(rename_event(S, "a", "b").unwrap_err(), EditError::Duplicate("b".into()));
    assert!(matches!(rename_event(S, "zz", "q"), Err(EditError::NoEvent(_))));
    assert!(matches!(rename_event(S, "a", "con espacio"), Err(EditError::BadName(_))));
    // una etiqueta que se llama igual que el evento sombrea el goto: no es referencia
    let t = "event a\n  label b\n  goto b\n  end\nevent b\n  end\n";
    let e = rename_event(t, "b", "c").unwrap();
    assert_eq!(e.nuevo_texto, "event a\n  label b\n  goto b\n  end\nevent c\n  end\n");
}

#[test]
fn crear_borrar_y_mover_evento() {
    let e = create_event(S, "nuevo", None).unwrap();
    assert!(e.nuevo_texto.ends_with("  goto a if flag f\n\nevent nuevo\n"));
    let e2 = create_event(S, "nuevo", Some("b")).unwrap();
    assert!(e2.nuevo_texto.contains("  end\n\nevent nuevo\n\nevent b\n"), "{}", e2.nuevo_texto);
    assert!(matches!(create_event(S, "a", None), Err(EditError::Duplicate(_))));
    let d = delete_event(S, "b").unwrap();
    assert!(d.avisos.iter().any(|a| a.contains("goto a") || a.contains("'b'")), "{:?}", d.avisos);
    assert!(!d.nuevo_texto.contains("event b"));
    assert!(d.avisos.len() >= 2, "goto, call y take quedan rotos: {:?}", d.avisos);
    let d = delete_event(S, "a").unwrap();
    assert!(!d.nuevo_texto.contains("# bienvenida") && d.nuevo_texto.contains("# guion"));
    let m = move_event(S, "b", Some("a")).unwrap();
    let sc = Script::parse(&m.nuevo_texto).unwrap();
    assert_eq!(sc.events.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["b", "a"]);
    assert_eq!(comments(&m.nuevo_texto), comments(S));
    let m = move_event(S, "a", None).unwrap();
    let sc = Script::parse(&m.nuevo_texto).unwrap();
    assert_eq!(sc.events[1].name, "a");
    assert!(m.nuevo_texto.contains("# bienvenida"));
    assert_eq!(move_event(S, "b", None).unwrap().nuevo_texto, S);
}

#[test]
fn comandos() {
    let e = insert_command(S, "a", 1, "give oro 3").unwrap();
    assert!(e.nuevo_texto.contains("  say \"hola\"   # dice\n  give oro 3\n  label x\n"));
    assert_eq!(e.rangos_cambiados, vec![8..9]);
    // al desplazar un comando con comentario pegado, el comando entra encima del comentario
    let e = insert_command(S, "a", 2, "wait 1").unwrap();
    assert!(e.nuevo_texto.contains("  wait 1\n  # va a b\n  goto b\n"));
    assert!(insert_command(S, "a", 99, "end").is_err());
    for bad in ["", "when trigger x", "event z", "say", "say \"a\"\nsay \"b\"", "define flag z true"] {
        assert!(matches!(insert_command(S, "a", 0, bad), Err(EditError::BadCommand(_))), "{bad}");
    }
    let r = replace_command(S, "a", 0, "say \"adiós\"").unwrap();
    assert!(r.nuevo_texto.contains("  say \"adiós\"   # dice\n"));
    let d = delete_command(S, "a", 2).unwrap();
    assert!(d.nuevo_texto.contains("  # va a b\n  call b\n"), "comentario conservado");
    let m = move_command(S, "a", 2, 0).unwrap();
    assert!(m.nuevo_texto.contains("  # va a b\n  goto b\n  say \"hola\"   # dice\n"), "{}", m.nuevo_texto);
    let m = move_command(S, "a", 0, 5).unwrap();
    let sc = Script::parse(&m.nuevo_texto).unwrap();
    assert!(matches!(sc.events[0].body[5].cmd, Cmd::Say { .. }));
    assert_eq!(comments(&m.nuevo_texto), comments(S));
    assert_eq!(move_command(S, "a", 1, 1).unwrap().nuevo_texto, S);
    assert!(delete_command(S, "a", 50).is_err());
    // etiqueta duplicada -> el resultado no parsea y se rechaza
    assert!(matches!(insert_command(S, "a", 0, "label x"), Err(EditError::Reparse(_))));
}

#[test]
fn disparadores() {
    let e = set_when(S, "a", 0, WhenKind::Change, "flags.").unwrap();
    assert!(e.nuevo_texto.contains("  when change flags.\n"));
    let e = add_when(S, "a", WhenKind::Interact, "mesa 1").unwrap();
    assert!(e.nuevo_texto.contains("  when trigger t1\n  when interact \"mesa 1\"\n  say"));
    let e = add_when(S, "b", WhenKind::Enter, "m").unwrap();
    assert!(e.nuevo_texto.contains("event b\n  when enter m\n  say \"b\""));
    let e = remove_when(S, "a", 0).unwrap();
    assert!(!e.nuevo_texto.contains("when trigger"));
    assert!(set_when(S, "a", 3, WhenKind::Enter, "x").is_err());
}

#[test]
fn aristas() {
    let e = add_edge(S, "b", "a", &EdgeKind::Call).unwrap();
    assert!(e.nuevo_texto.ends_with("  goto a if flag f\n  call a\n"));
    let r = remove_edge(&e.nuevo_texto, "b", "a", &EdgeKind::Call).unwrap();
    assert_eq!(r.nuevo_texto, S);
    let r = remove_edge(S, "a", "b", &EdgeKind::Goto).unwrap();
    assert!(!r.nuevo_texto.contains("goto b") && r.nuevo_texto.contains("call b"));
    assert!(matches!(remove_edge(S, "b", "b", &EdgeKind::Call), Err(EditError::NoEdge(_))));
    let t = "event a\n  choice \"?\" si=x\n  end\n  label x\n  end\nevent b\n  end\n";
    let e = add_edge(t, "a", "b", &EdgeKind::Choice { choice: 0, text: "ir a b".into() }).unwrap();
    let sc = Script::parse(&e.nuevo_texto).unwrap();
    assert!(matches!(&sc.events[0].body[0].cmd, Cmd::Choice { options, .. } if options.len() == 2 && options[1] == ("ir a b".to_string(), "ir_b".to_string())));
    assert!(e.nuevo_texto.contains("  label ir_b\n  goto b\n"));
    assert!(e.avisos.is_empty(), "{:?}", e.avisos);
    let r = remove_edge(&e.nuevo_texto, "a", "b", &EdgeKind::Choice { choice: 0, text: "ir a b".into() }).unwrap();
    assert_eq!(r.nuevo_texto, t, "el choice ya acababa su flujo: no se añadió guarda");
    assert!(add_edge(t, "a", "b", &EdgeKind::Choice { choice: 1, text: "x".into() }).is_err());
}

#[test]
fn finales_de_linea_y_sin_salto_final() {
    let src = "event a\r\n  say \"x\"\r\n  end";
    let e = insert_command(src, "a", 2, "wait 1").unwrap();
    assert_eq!(e.nuevo_texto, "event a\r\n  say \"x\"\r\n  end\r\n  wait 1");
    let e = rename_event(src, "a", "b").unwrap();
    assert_eq!(e.nuevo_texto, "event b\r\n  say \"x\"\r\n  end");
    let e = create_event("", "a", None).unwrap();
    assert_eq!(e.nuevo_texto, "event a\n");
    assert!(matches!(rename_event("say \"x\"", "a", "b"), Err(EditError::Parse(_))));
}

#[test]
fn deshacer_exacto_con_pila() {
    let mut u = UndoStack::new(S);
    let ops: Vec<Res0> = vec![
        rename_event(u.text(), "b", "bb"),
        create_event(u.text(), "z", None),
    ];
    let _ = ops;
    let e = rename_event(u.text(), "b", "bb").unwrap();
    u.apply(&e, "renombrar");
    let e = insert_command(u.text(), "a", 0, "wait 2").unwrap();
    u.apply(&e, "insertar");
    let e = delete_event(u.text(), "bb").unwrap();
    u.apply(&e, "borrar");
    let fin = u.text().to_string();
    while u.undo() {}
    assert_eq!(u.text(), S);
    while u.redo() {}
    assert_eq!(u.text(), fin);
}
type Res0 = Result<Edit, EditError>;

fn step_random(rng: &mut Rng, text: &str, conservador: bool) -> Option<Edit> {
    let sc = Script::parse(text).unwrap();
    if sc.events.is_empty() {
        return create_event(text, "n0", None).ok();
    }
    let e = &sc.events[rng.below(sc.events.len())];
    let other = &sc.events[rng.below(sc.events.len())];
    let nb = e.body.len();
    let r = match rng.below(if conservador { 10 } else { 14 }) {
        0 => rename_event(text, &e.name, &format!("r{}", rng.below(100000))),
        1 => create_event(text, &format!("n{}", rng.below(100000)), if rng.chance(50) { Some(&other.name) } else { None }),
        2 => insert_command(text, &e.name, rng.below(nb + 1), &format!("say \"nuevo {}\"", rng.below(99))),
        3 => replace_command(text, &e.name, rng.below(nb.max(1)), &format!("add v0 {}", rng.below(9))),
        4 | 5 => move_command(text, &e.name, rng.below(nb.max(1)), rng.below(nb.max(1))),
        6 => set_when(text, &e.name, rng.below(e.whens.len().max(1)), WhenKind::Trigger, &format!("w{}", rng.below(99))),
        7 => add_when(text, &e.name, WhenKind::Enter, "m 1"),
        8 => move_event(text, &e.name, if rng.chance(50) { Some(&other.name) } else { None }),
        9 => add_edge(text, &e.name, &other.name, if rng.chance(50) { &EdgeKind::Goto } else { &EdgeKind::Call }),
        10 => remove_edge(text, &e.name, &other.name, &EdgeKind::Goto),
        11 => delete_command(text, &e.name, rng.below(nb.max(1))),
        12 => delete_event(text, &e.name),
        _ => remove_when(text, &e.name, rng.below(e.whens.len().max(1))),
    };
    match r {
        Ok(ed) => Some(ed),
        Err(EditError::Reparse(x)) => {
            // solo es legítimo rechazar (p. ej. etiqueta repetida); nunca se devuelve texto roto
            let _ = x;
            None
        }
        Err(EditError::Parse(x)) => panic!("el texto de partida dejó de parsear: {x}"),
        Err(_) => None,
    }
}

#[test]
fn propiedad_conserva_comentarios_y_deshace() {
    let mut rng = Rng(0xC0FFEE);
    let mut hechas = 0;
    for k in 0..40 {
        let src = gen(&mut rng, 2 + k % 9, k % 4 == 0, k % 3 != 0);
        let base = comments(&src);
        let mut u = UndoStack::new(src.clone());
        for _ in 0..60 {
            if let Some(ed) = step_random(&mut rng, u.text(), true) {
                let antes = u.text().to_string();
                assert!(Script::parse(&ed.nuevo_texto).is_ok());
                // solo cambian los rangos declarados
                let (a, b) = (lines_of(&antes), lines_of(&ed.nuevo_texto));
                let fuera = b.iter().enumerate().filter(|(i, _)| !ed.rangos_cambiados.iter().any(|r| r.contains(&(i + 1)))).count();
                let iguales_fuera = b.iter().enumerate().filter(|(i, l)| !ed.rangos_cambiados.iter().any(|r| r.contains(&(i + 1))) && a.contains(l)).count();
                assert_eq!(fuera, iguales_fuera, "líneas fuera de los rangos cambiaron");
                u.apply(&ed, "op");
                hechas += 1;
            }
        }
        assert_eq!(comments(u.text()), base, "comentarios conservados (k={k})");
        let fin = u.text().to_string();
        while u.undo() {}
        assert_eq!(u.text(), src, "deshacer = original byte a byte (k={k})");
        while u.redo() {}
        assert_eq!(u.text(), fin);
    }
    assert!(hechas > 500, "pocas ediciones aplicadas: {hechas}");
}

#[test]
fn propiedad_con_borrados_siempre_parsea_y_deshace() {
    let mut rng = Rng(42);
    for k in 0..30 {
        let src = gen(&mut rng, 3 + k % 8, k % 5 == 0, true);
        let mut u = UndoStack::new(src.clone());
        for _ in 0..50 {
            if let Some(ed) = step_random(&mut rng, u.text(), false) {
                u.apply(&ed, "op");
            }
            assert!(Script::parse(u.text()).is_ok());
        }
        while u.undo() {}
        assert_eq!(u.text(), src);
    }
}

#[test]
fn propiedad_renombrado_de_referencias() {
    let mut rng = Rng(99);
    for k in 0..30 {
        let src = gen(&mut rng, 2 + k % 10, false, true);
        let sc = Script::parse(&src).unwrap();
        let old = sc.events[rng.below(sc.events.len())].name.clone();
        let nuevo = "renombrado_x";
        let n_refs = find_references(&sc, &old).len();
        let ed = rename_event(&src, &old, nuevo).unwrap();
        let ns = Script::parse(&ed.nuevo_texto).unwrap();
        assert!(ns.event(&old).is_none() && ns.event(nuevo).is_some());
        assert!(find_references(&ns, &old).is_empty(), "no quedan referencias al nombre viejo");
        assert_eq!(find_references(&ns, nuevo).len(), n_refs);
        assert_eq!(validate(&sc, &ValidateOpts::default()).len(), validate(&ns, &ValidateOpts::default()).len());
        assert!(ed.avisos.is_empty());
        // solo cambian la cabecera y las líneas con referencia
        let (a, b) = (lines_of(&src), lines_of(&ed.nuevo_texto));
        assert_eq!(a.len(), b.len());
        assert_eq!(a.iter().zip(&b).filter(|(x, y)| x != y).count(), 1 + n_refs);
        assert_eq!(comments(&src), comments(&ed.nuevo_texto));
        let back = rename_event(&ed.nuevo_texto, nuevo, &old).unwrap();
        assert_eq!(back.nuevo_texto, src, "renombrar y volver = original");
    }
}

#[test]
fn guion_de_200_eventos() {
    let mut rng = Rng(2024);
    let src = gen(&mut rng, 200, false, true);
    let sc = Script::parse(&src).unwrap();
    assert_eq!(sc.events.len(), 200);
    check_positions(&src);
    let t0 = std::time::Instant::now();
    let mut u = UndoStack::new(src.clone());
    for i in 0..200 {
        let ed = rename_event(u.text(), &format!("e{i}"), &format!("evento_{i}")).unwrap();
        u.apply(&ed, "ren");
    }
    let ns = Script::parse(u.text()).unwrap();
    assert!((0..200).all(|i| ns.event(&format!("evento_{i}")).is_some()));
    assert_eq!(comments(u.text()), comments(&src));
    for i in 0..50 {
        let ed = move_event(u.text(), &format!("evento_{i}"), None).unwrap();
        u.apply(&ed, "mov");
    }
    assert_eq!(Script::parse(u.text()).unwrap().events.len(), 200);
    assert_eq!(comments(u.text()), comments(&src));
    while u.undo() {}
    assert_eq!(u.text(), src);
    assert!(t0.elapsed().as_secs() < 60, "demasiado lento: {:?}", t0.elapsed());
}
