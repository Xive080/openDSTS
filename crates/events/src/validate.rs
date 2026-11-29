//! Validador estático de guiones: saltos a eventos o etiquetas inexistentes, variables
//! sin declarar, objetos y comandos de anfitrión desconocidos (si se da la lista) y
//! bucles sin espera (que en ejecución cortaría el límite de pasos por tick).
//!
//! Una variable está declarada si tiene un `define` en el guion o está en
//! `ValidateOpts::vars` (p. ej. las que ya existen en el `Store`).
//! Los avisos (`error == false`) no impiden cargar el guion.
use crate::cond::{Cond, Operand};
use crate::script::{Cmd, Script, WhenKind};
use state::{Store, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Un problema encontrado.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    /// `true` = error; `false` = aviso.
    pub error: bool,
    pub event: String,
    pub line: usize,
    pub msg: String,
}
impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} en '{}', línea {}: {}", if self.error { "error" } else { "aviso" }, self.event, self.line, self.msg)
    }
}
/// ¿Hay algún error (no aviso)?
pub fn has_errors(v: &[Issue]) -> bool { v.iter().any(|i| i.error) }

/// Qué conoce el anfitrión.
#[derive(Clone, Debug, Default)]
pub struct ValidateOpts {
    /// Variables ya declaradas fuera del guion.
    pub vars: BTreeSet<String>,
    /// Objetos válidos; `None` = no se comprueba.
    pub items: Option<BTreeSet<String>>,
    /// Comandos de juego válidos; `None` = no se comprueba.
    pub commands: Option<BTreeSet<String>>,
}
impl ValidateOpts {
    /// Toma como declaradas las variables (efectivas) del `Store`.
    pub fn with_store(store: &Store) -> ValidateOpts {
        ValidateOpts { vars: store.iter_prefix("").into_iter().map(|(k, _)| k.to_string()).collect(), ..Default::default() }
    }
}

fn item_of(c: &Cmd) -> &str {
    match c {
        Cmd::Give { item, .. } | Cmd::Take { item, .. } => item,
        _ => "",
    }
}

fn is_blocking(c: &Cmd) -> bool { matches!(c, Cmd::Wait(_) | Cmd::Say { .. } | Cmd::Choice { .. }) }

/// Valida un guion. Devuelve errores y avisos ordenados por línea.
pub fn validate(sc: &Script, opts: &ValidateOpts) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut declared: BTreeSet<&str> = opts.vars.iter().map(|s| s.as_str()).collect();
    declared.extend(sc.defines.iter().map(|d| d.key.as_str()));
    let events: BTreeSet<&str> = sc.events.iter().map(|e| e.name.as_str()).collect();
    let mut referenced: BTreeSet<&str> = BTreeSet::new();

    for e in &sc.events {
        let mut push = |error: bool, line: usize, msg: String| out.push(Issue { error, event: e.name.clone(), line, msg });
        let check_cond = |c: &Cond, line: usize, push: &mut dyn FnMut(bool, usize, String)| {
            c.visit(&mut |o| match o {
                Operand::Var(k) if !declared.contains(k.as_str()) => push(true, line, format!("variable sin declarar: {k}")),
                Operand::Item(i) if opts.items.as_ref().is_some_and(|s| !s.contains(i)) => push(true, line, format!("objeto desconocido: {i}")),
                _ => {}
            })
        };
        for w in &e.whens {
            if w.kind == WhenKind::Change && !w.name.ends_with('.') && !declared.contains(w.name.as_str()) && !w.name.starts_with("item.") {
                push(false, e.line, format!("'when change' sobre variable sin declarar: {}", w.name));
            }
        }
        for g in &e.guards {
            check_cond(g, e.line, &mut push);
        }
        let seen_flow = |cond: &Option<Cond>, line: usize, push: &mut dyn FnMut(bool, usize, String)| {
            if let Some(c) = cond {
                check_cond(c, line, push)
            }
        };
        for i in &e.body {
            let l = i.line;
            match &i.cmd {
                Cmd::Goto { target, cond } => {
                    seen_flow(cond, l, &mut push);
                    if events.contains(target.as_str()) && !e.labels.contains_key(target) {
                        referenced.insert(target);
                    } else if !e.labels.contains_key(target) {
                        push(true, l, format!("goto a '{target}': no es una etiqueta de este evento ni un evento"));
                    }
                }
                Cmd::Call { event, cond } => {
                    seen_flow(cond, l, &mut push);
                    if events.contains(event.as_str()) {
                        referenced.insert(event);
                    } else {
                        push(true, l, format!("call a un evento inexistente: {event}"));
                    }
                }
                Cmd::End { cond } => seen_flow(cond, l, &mut push),
                Cmd::Choice { options, .. } => {
                    for (t, lab) in options {
                        if !e.labels.contains_key(lab) {
                            push(true, l, format!("opción {t:?}: etiqueta inexistente '{lab}'"));
                        }
                    }
                }
                Cmd::Set { key, val } | Cmd::Add { key, val } => {
                    if !declared.contains(key.as_str()) {
                        push(true, l, format!("variable sin declarar: {key}"));
                    }
                    check_cond(&Cond::Truthy(val.clone()), l, &mut push);
                    if matches!(i.cmd, Cmd::Add { .. }) && matches!(val, Operand::Lit(Value::Bool(_) | Value::Text(_))) {
                        push(true, l, "add necesita un número".into());
                    }
                }
                Cmd::Take { item, otherwise: Some(target), .. } if !e.labels.contains_key(target) => {
                    if events.contains(target.as_str()) {
                        referenced.insert(target);
                    } else {
                        push(true, l, format!("take ... else a '{target}': no es una etiqueta de este evento ni un evento"));
                    }
                    if opts.items.as_ref().is_some_and(|s| !s.contains(item_of(&i.cmd))) {
                        push(true, l, format!("objeto desconocido: {}", item_of(&i.cmd)));
                    }
                }
                Cmd::Give { item, .. } | Cmd::Take { item, .. } => {
                    if opts.items.as_ref().is_some_and(|s| !s.contains(item)) {
                        push(true, l, format!("objeto desconocido: {item}"));
                    }
                }
                Cmd::Game { name, args } => {
                    // los comandos de cámara tienen gramática propia (crate::camera_cmds)
                    let a: Vec<String> = args.iter().map(|t| t.text.clone()).collect();
                    if let Err(m) = crate::camera_cmds::parse_camera(name, &a) {
                        push(true, l, m);
                    }
                    if crate::camera_cmds::is_camera_command(name) {
                        continue;
                    }
                    // partículas, navegación, parámetros de animación e idioma (crate::fx_cmds)
                    if let Err(m) = crate::fx_cmds::parse_fx(name, &a) {
                        push(true, l, m);
                    }
                    if crate::fx_cmds::is_fx_command(name) {
                        continue;
                    }
                    if opts.commands.as_ref().is_some_and(|s| !s.contains(name)) {
                        push(true, l, format!("comando desconocido para este anfitrión: {name}"));
                    }
                }
                Cmd::Label(_) | Cmd::Say { .. } | Cmd::Wait(_) => {}
            }
        }
    }
    for e in &sc.events {
        if e.whens.is_empty() && !referenced.contains(e.name.as_str()) {
            out.push(Issue { error: false, event: e.name.clone(), line: e.line, msg: "evento sin 'when' y que nadie llama".into() });
        }
    }
    loops(sc, &mut out);
    out.sort_by_key(|i| (i.line, !i.error));
    out
}

type Node = (usize, usize);
/// Sucesores de una instrucción que no cede el control.
fn succ(sc: &Script, idx: &BTreeMap<&str, usize>, n: Node) -> Vec<Node> {
    let e = &sc.events[n.0];
    let Some(i) = e.body.get(n.1) else { return vec![] };
    let next = (n.0, n.1 + 1);
    match &i.cmd {
        Cmd::Goto { target, cond } => {
            let mut v = Vec::new();
            if let Some(&p) = e.labels.get(target) {
                v.push((n.0, p));
            } else if let Some(&ev) = idx.get(target.as_str()) {
                v.push((ev, 0));
            }
            if cond.is_some() {
                v.push(next);
            }
            v
        }
        Cmd::Take { otherwise: Some(target), .. } => {
            let mut v = vec![next];
            if let Some(&p) = e.labels.get(target) {
                v.push((n.0, p));
            } else if let Some(&ev) = idx.get(target.as_str()) {
                v.push((ev, 0));
            }
            v
        }
        Cmd::Call { event, .. } => idx.get(event.as_str()).map(|&ev| (ev, 0)).into_iter().chain([next]).collect(),
        Cmd::End { cond } => if cond.is_some() { vec![next] } else { vec![] },
        _ => vec![next],
    }
}

fn loops(sc: &Script, out: &mut Vec<Issue>) {
    let idx: BTreeMap<&str, usize> = sc.events.iter().enumerate().map(|(i, e)| (e.name.as_str(), i)).collect();
    // 0 = sin visitar, 1 = en la pila, 2 = hecho
    let mut color: BTreeMap<Node, u8> = BTreeMap::new();
    let mut reported: BTreeSet<Node> = BTreeSet::new();
    fn dfs(sc: &Script, idx: &BTreeMap<&str, usize>, n: Node, color: &mut BTreeMap<Node, u8>, rep: &mut BTreeSet<Node>, out: &mut Vec<Issue>) {
        let Some(i) = sc.events[n.0].body.get(n.1) else { return };
        if is_blocking(&i.cmd) {
            return;
        }
        match color.get(&n) {
            Some(1) => {
                if rep.insert(n) {
                    out.push(Issue { error: true, event: sc.events[n.0].name.clone(), line: i.line, msg: "bucle sin espera (wait/say/choice) en el ciclo".into() });
                }
                return;
            }
            Some(_) => return,
            None => {}
        }
        color.insert(n, 1);
        for s in succ(sc, idx, n) {
            dfs(sc, idx, s, color, rep, out);
        }
        color.insert(n, 2);
    }
    for (ei, e) in sc.events.iter().enumerate() {
        for pc in 0..e.body.len() {
            dfs(sc, &idx, (ei, pc), &mut color, &mut reported, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(src: &str) -> Vec<Issue> { validate(&Script::parse(src).unwrap(), &ValidateOpts::default()) }
    fn has(is: &[Issue], s: &str) -> bool { is.iter().any(|i| i.msg.contains(s)) }
    #[test]
    fn comandos_de_efectos_navegacion_y_animacion() {
        let ok = v("event x\n when trigger t\n particles humo en horno\n particles_stop humo\n npc_goto ana 1 0 2\n anim_param ana vel 0.5\n lang es\n");
        assert!(!has_errors(&ok), "{ok:?}");
        // con lista cerrada de comandos del anfitrión siguen siendo válidos
        let o = ValidateOpts { commands: Some(BTreeSet::new()), ..Default::default() };
        assert!(!has_errors(&validate(&Script::parse("event x\n when trigger t\n npc_goto ana 1 0 2\n").unwrap(), &o)));
        for (src, msg) in [
            ("particles", "uso"),
            ("particles humo 1 2", "uso"),
            ("particles humo 1 2 x", "no es un número"),
            ("npc_goto ana 1 2", "uso"),
            ("npc_goto ana 1 2 3 ya", "nowait"),
            ("anim_param ana vel", "uso"),
            ("anim_param ana vel mucho", "no es un número"),
            ("lang", "uso"),
            ("particles_stop a b", "uso"),
        ] {
            let r = v(&format!("event x\n when trigger t\n {src}\n"));
            assert!(has_errors(&r) && has(&r, msg), "{src}: {r:?}");
        }
    }
    #[test]
    fn script_limpio() {
        let r = v("define flag a false\nevent x\n when trigger t\n if flag a == false\n say \"hola\"\n set flag a true\n goto y\nevent y\n end\n");
        assert!(!has_errors(&r), "{r:?}");
        // y es llamado por x: sin aviso de inalcanzable
        assert!(r.is_empty(), "{r:?}");
    }
    #[test]
    fn saltos_y_variables() {
        let r = v("event a\n when trigger t\n goto nada\n call otro\n choice \"p\" si=fin\n set flag q true\n goto fin if flag z\n label fin\n");
        assert!(has(&r, "goto a 'nada'") && has(&r, "call a un evento inexistente: otro"));
        assert!(has(&r, "variable sin declarar: flags.q") && has(&r, "variable sin declarar: flags.z"));
        let lines: Vec<usize> = r.iter().filter(|i| i.error).map(|i| i.line).collect();
        assert!(lines.contains(&3) && lines.contains(&4) && lines.contains(&6) && lines.contains(&7), "{lines:?}");
    }
    #[test]
    fn opcion_a_etiqueta_inexistente() {
        let r = v("event a\n when trigger t\n choice \"p\" si=nope\n");
        assert!(r.iter().any(|i| i.line == 3 && i.msg.contains("'nope'")));
    }
    #[test]
    fn bucles() {
        let r = v("event a\n when trigger t\n label x\n set var n 1\n goto x\n");
        assert!(r.iter().any(|i| i.msg.contains("bucle sin espera")));
        let ok = v("define var n 0\nevent a\n when trigger t\n label x\n wait 1\n goto x\n");
        assert!(!ok.iter().any(|i| i.msg.contains("bucle")), "{ok:?}");
        let cross = v("event a\n when trigger t\n goto b\nevent b\n goto a\n");
        assert!(has(&cross, "bucle sin espera"));
        let cond = v("define var n 0\nevent a\n when trigger t\n label x\n add var n 1\n goto x if var n < 3\n");
        assert!(has(&cond, "bucle sin espera"), "un bucle condicional sin espera tambien se avisa");
    }
    #[test]
    fn comandos_y_objetos() {
        let sc = Script::parse("event a\n when trigger t\n play x\n give oro 1\n").unwrap();
        let o = ValidateOpts { commands: Some(["camera".to_string()].into()), items: Some(BTreeSet::new()), ..Default::default() };
        let r = validate(&sc, &o);
        assert!(has(&r, "comando desconocido") && has(&r, "objeto desconocido"));
        assert!(!has_errors(&validate(&sc, &ValidateOpts::default())));
    }
    #[test]
    fn evento_huerfano_y_store() {
        let r = v("event a\n end\n");
        assert!(r.len() == 1 && !r[0].error);
        let mut st = Store::new();
        st.set_int("oro", 1).unwrap();
        let sc = Script::parse("event a\n when trigger t\n add oro 1\n").unwrap();
        assert!(!has_errors(&validate(&sc, &ValidateOpts::with_store(&st))));
        assert!(has_errors(&validate(&sc, &ValidateOpts::default())));
    }
}
