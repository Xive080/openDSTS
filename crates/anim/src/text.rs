//! Formato de texto `animgraph 1`.
//!
//! ```text
//! animgraph 1
//! root hips
//! param speed float 0
//! param jump trigger
//! layer base weight 1
//!   default idle
//!   state idle clip idle loop
//!   state move blend1d speed loop root_motion
//!     at 0 idle
//!     at 1 walk
//!   state hop clip jump once speed 1.5
//!     event 0.4 land
//!   transition idle move dur 0.2 when speed > 0.1
//!   transition any hop dur 0.1 when jump
//!   transition hop idle dur 0.2 exit 0.9
//! layer wave additive first mask spine+ -armL
//!   ...
//! ```
//! Comentarios con `#`. Condiciones separadas por `and`: `P op V` (> < >= <= == !=), `P` o `not P`.
use crate::graph::*;
use crate::AnimError;
use std::fmt::Write;

fn err<T>(line: usize, m: impl Into<String>) -> Result<T, AnimError> {
    Err(AnimError::new(format!("animgraph línea {line}: {}", m.into())))
}
fn num(line: usize, s: &str) -> Result<f32, AnimError> {
    match s.parse::<f32>() {
        Ok(v) if v.is_finite() => Ok(v),
        _ => err(line, format!("'{s}' no es un número finito")),
    }
}

pub fn parse(text: &str) -> Result<Graph, AnimError> {
    let mut g = Graph::default();
    let mut header = false;
    for (n, raw) in text.lines().enumerate() {
        let n = n + 1;
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let tk: Vec<&str> = line.split_whitespace().collect();
        if !header {
            if tk != ["animgraph", "1"] {
                return err(n, "se esperaba la cabecera 'animgraph 1'");
            }
            header = true;
            continue;
        }
        match tk[0] {
            "root" => {
                if tk.len() != 2 {
                    return err(n, "uso: root HUESO");
                }
                g.root = Some(tk[1].to_string());
            }
            "param" => {
                if tk.len() < 3 || tk.len() > 4 {
                    return err(n, "uso: param NOMBRE float|int|bool|trigger [DEFECTO]");
                }
                let kind = match tk[2] {
                    "float" => ParamKind::Float,
                    "int" => ParamKind::Int,
                    "bool" => ParamKind::Bool,
                    "trigger" => ParamKind::Trigger,
                    k => return err(n, format!("tipo de parámetro desconocido '{k}'")),
                };
                let default = match (tk.get(3), kind) {
                    (None, _) => 0.0,
                    (Some(&"true"), ParamKind::Bool) => 1.0,
                    (Some(&"false"), ParamKind::Bool) => 0.0,
                    (Some(_), ParamKind::Trigger) => return err(n, "un trigger no admite valor por defecto"),
                    (Some(v), _) => num(n, v)?,
                };
                g.params.push(ParamDef { name: tk[1].to_string(), kind, default });
            }
            "layer" => {
                if tk.len() < 2 {
                    return err(n, "uso: layer NOMBRE [weight W] [additive [rest|first]] [mask ESPEC...]");
                }
                let mut l = Layer { name: tk[1].to_string(), weight: 1.0, additive: None, mask: vec![], default_state: String::new(), states: vec![], transitions: vec![] };
                let mut i = 2;
                while i < tk.len() {
                    match tk[i] {
                        "weight" => {
                            l.weight = num(n, tk.get(i + 1).ok_or_else(|| AnimError::new(format!("animgraph línea {n}: weight sin valor")))?)?;
                            i += 2;
                        }
                        "additive" => {
                            l.additive = Some(AdditiveRef::Rest);
                            match tk.get(i + 1) {
                                Some(&"rest") => i += 2,
                                Some(&"first") => {
                                    l.additive = Some(AdditiveRef::First);
                                    i += 2;
                                }
                                _ => i += 1,
                            }
                        }
                        "mask" => {
                            let end = (i + 1..tk.len()).find(|&k| matches!(tk[k], "weight" | "additive")).unwrap_or(tk.len());
                            l.mask = tk[i + 1..end].iter().map(|s| s.to_string()).collect();
                            if l.mask.is_empty() {
                                return err(n, "mask sin huesos");
                            }
                            i = end;
                        }
                        o => return err(n, format!("opción de capa desconocida '{o}'")),
                    }
                }
                g.layers.push(l);
            }
            "default" | "state" | "transition" | "at" | "event" => {
                let Some(l) = g.layers.last_mut() else { return err(n, format!("'{}' fuera de una capa", tk[0])) };
                match tk[0] {
                    "default" => {
                        if tk.len() != 2 {
                            return err(n, "uso: default ESTADO");
                        }
                        l.default_state = tk[1].to_string();
                    }
                    "state" => l.states.push(parse_state(n, &tk)?),
                    "transition" => l.transitions.push(parse_transition(n, &tk)?),
                    "at" => {
                        let Some(s) = l.states.last_mut() else { return err(n, "'at' fuera de un estado") };
                        match &mut s.motion {
                            Motion::Blend1D { entries, .. } => {
                                if tk.len() != 3 {
                                    return err(n, "uso: at CLAVE CLIP");
                                }
                                entries.push((num(n, tk[1])?, tk[2].to_string()));
                            }
                            Motion::Blend2D { entries, .. } => {
                                if tk.len() != 4 {
                                    return err(n, "uso: at X Y CLIP");
                                }
                                entries.push(([num(n, tk[1])?, num(n, tk[2])?], tk[3].to_string()));
                            }
                            Motion::Clip(_) => return err(n, "'at' solo en estados blend1d/blend2d"),
                        }
                    }
                    _ => {
                        let Some(s) = l.states.last_mut() else { return err(n, "'event' fuera de un estado") };
                        if tk.len() != 3 {
                            return err(n, "uso: event TIEMPO NOMBRE");
                        }
                        s.events.push(EventDef { time: num(n, tk[1])?, name: tk[2].to_string() });
                    }
                }
            }
            o => return err(n, format!("palabra desconocida '{o}'")),
        }
    }
    if !header {
        return Err(AnimError::new("animgraph vacío: falta la cabecera 'animgraph 1'"));
    }
    for l in &mut g.layers {
        if l.default_state.is_empty() {
            if let Some(s) = l.states.first() {
                l.default_state = s.name.clone();
            }
        }
        for s in &mut l.states {
            if let Motion::Blend1D { entries, .. } = &mut s.motion {
                entries.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
        }
    }
    g.validate()?;
    Ok(g)
}

fn parse_state(n: usize, tk: &[&str]) -> Result<State, AnimError> {
    if tk.len() < 4 {
        return err(n, "uso: state NOMBRE clip C | blend1d P | blend2d PX PY [opciones]");
    }
    let (motion, mut i) = match tk[2] {
        "clip" => (Motion::Clip(tk[3].to_string()), 4),
        "blend1d" => (Motion::Blend1D { param: tk[3].to_string(), entries: vec![] }, 4),
        "blend2d" => {
            if tk.len() < 5 {
                return err(n, "blend2d necesita dos parámetros");
            }
            (Motion::Blend2D { px: tk[3].to_string(), py: tk[4].to_string(), entries: vec![] }, 5)
        }
        m => return err(n, format!("movimiento desconocido '{m}'")),
    };
    let mut s = State { name: tk[1].to_string(), motion, looped: true, speed: 1.0, speed_param: None, root_motion: false, events: vec![] };
    while i < tk.len() {
        match tk[i] {
            "loop" => s.looped = true,
            "once" => s.looped = false,
            "root_motion" => s.root_motion = true,
            "speed" | "speed_param" => {
                let Some(v) = tk.get(i + 1) else { return err(n, format!("{} sin valor", tk[i])) };
                if tk[i] == "speed" {
                    s.speed = num(n, v)?;
                } else {
                    s.speed_param = Some(v.to_string());
                }
                i += 1;
            }
            o => return err(n, format!("opción de estado desconocida '{o}'")),
        }
        i += 1;
    }
    Ok(s)
}

fn parse_transition(n: usize, tk: &[&str]) -> Result<Transition, AnimError> {
    if tk.len() < 3 {
        return err(n, "uso: transition ORIGEN|any DESTINO [dur D] [exit T] [when COND [and COND]...]");
    }
    let mut t = Transition { from: (tk[1] != "any").then(|| tk[1].to_string()), to: tk[2].to_string(), duration: 0.0, exit_time: None, conditions: vec![] };
    let mut i = 3;
    while i < tk.len() {
        match tk[i] {
            "dur" | "exit" => {
                let Some(v) = tk.get(i + 1) else { return err(n, format!("{} sin valor", tk[i])) };
                let v = num(n, v)?;
                if tk[i] == "dur" {
                    t.duration = v;
                } else {
                    t.exit_time = Some(v);
                }
                i += 2;
            }
            "when" => {
                i += 1;
                loop {
                    let rest = &tk[i.min(tk.len())..];
                    let (c, used) = match rest {
                        ["not", p, ..] => (Cond { param: p.to_string(), op: Op::False, value: 0.0 }, 2),
                        [p, op @ (">" | "<" | ">=" | "<=" | "==" | "!="), v, ..] => {
                            let op = match *op {
                                ">" => Op::Gt,
                                "<" => Op::Lt,
                                ">=" => Op::Ge,
                                "<=" => Op::Le,
                                "==" => Op::Eq,
                                _ => Op::Ne,
                            };
                            (Cond { param: p.to_string(), op, value: num(n, v)? }, 3)
                        }
                        [p, ..] if *p != "and" => (Cond { param: p.to_string(), op: Op::True, value: 0.0 }, 1),
                        _ => return err(n, "condición incompleta tras 'when'/'and'"),
                    };
                    t.conditions.push(c);
                    i += used;
                    if tk.get(i) == Some(&"and") {
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            o => return err(n, format!("opción de transición desconocida '{o}'")),
        }
    }
    Ok(t)
}

fn f(v: f32) -> String {
    format!("{v}")
}

/// Serializa a `animgraph 1`; `parse(to_text(g)) == g` para un grafo válido.
pub fn to_text(g: &Graph) -> String {
    let mut o = String::from("animgraph 1\n");
    if let Some(r) = &g.root {
        let _ = writeln!(o, "root {r}");
    }
    for p in &g.params {
        let k = match p.kind {
            ParamKind::Float => "float",
            ParamKind::Int => "int",
            ParamKind::Bool => "bool",
            ParamKind::Trigger => "trigger",
        };
        match p.kind {
            ParamKind::Trigger => {
                let _ = writeln!(o, "param {} {k}", p.name);
            }
            ParamKind::Bool => {
                let _ = writeln!(o, "param {} {k} {}", p.name, if p.default != 0.0 { "true" } else { "false" });
            }
            _ => {
                let _ = writeln!(o, "param {} {k} {}", p.name, f(p.default));
            }
        }
    }
    for l in &g.layers {
        let _ = write!(o, "layer {} weight {}", l.name, f(l.weight));
        match l.additive {
            Some(AdditiveRef::Rest) => o.push_str(" additive rest"),
            Some(AdditiveRef::First) => o.push_str(" additive first"),
            None => {}
        }
        if !l.mask.is_empty() {
            let _ = write!(o, " mask {}", l.mask.join(" "));
        }
        o.push('\n');
        let _ = writeln!(o, "  default {}", l.default_state);
        for s in &l.states {
            let _ = write!(o, "  state {} ", s.name);
            match &s.motion {
                Motion::Clip(c) => {
                    let _ = write!(o, "clip {c}");
                }
                Motion::Blend1D { param, .. } => {
                    let _ = write!(o, "blend1d {param}");
                }
                Motion::Blend2D { px, py, .. } => {
                    let _ = write!(o, "blend2d {px} {py}");
                }
            }
            o.push_str(if s.looped { " loop" } else { " once" });
            let _ = write!(o, " speed {}", f(s.speed));
            if let Some(p) = &s.speed_param {
                let _ = write!(o, " speed_param {p}");
            }
            if s.root_motion {
                o.push_str(" root_motion");
            }
            o.push('\n');
            match &s.motion {
                Motion::Blend1D { entries, .. } => {
                    for (k, c) in entries {
                        let _ = writeln!(o, "    at {} {c}", f(*k));
                    }
                }
                Motion::Blend2D { entries, .. } => {
                    for (k, c) in entries {
                        let _ = writeln!(o, "    at {} {} {c}", f(k[0]), f(k[1]));
                    }
                }
                Motion::Clip(_) => {}
            }
            for e in &s.events {
                let _ = writeln!(o, "    event {} {}", f(e.time), e.name);
            }
        }
        for t in &l.transitions {
            let _ = write!(o, "  transition {} {} dur {}", t.from.as_deref().unwrap_or("any"), t.to, f(t.duration));
            if let Some(x) = t.exit_time {
                let _ = write!(o, " exit {}", f(x));
            }
            for (i, c) in t.conditions.iter().enumerate() {
                o.push_str(if i == 0 { " when " } else { " and " });
                match c.op {
                    Op::True => o.push_str(&c.param),
                    Op::False => {
                        let _ = write!(o, "not {}", c.param);
                    }
                    op => {
                        let s = match op {
                            Op::Gt => ">",
                            Op::Lt => "<",
                            Op::Ge => ">=",
                            Op::Le => "<=",
                            Op::Eq => "==",
                            _ => "!=",
                        };
                        let _ = write!(o, "{} {s} {}", c.param, f(c.value));
                    }
                }
            }
            o.push('\n');
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    pub const DEMO: &str = "animgraph 1
# demo
root root
param speed float 0
param grounded bool true
param jump trigger
param dir_x float
param dir_y float
layer base weight 1
  default idle
  state idle clip idle loop
  state move blend1d speed loop root_motion speed_param speed
    at 1 walk
    at 0 idle
    at 2 run
  state strafe blend2d dir_x dir_y
    at 0 0 idle
    at 1 0 walk
  state hop clip jump once speed 1.5
    event 0.4 land
    event 1 end
  transition idle move dur 0.2 when speed > 0.1 and grounded
  transition any hop dur 0.1 when jump
  transition hop idle exit 0.9 dur 0.25 when not jump
layer wave additive first mask spine+ -armL weight 0.5
  state w clip wave once
";
    #[test]
    fn parsea_y_ordena_blend1d() {
        let g = parse(DEMO).unwrap();
        assert_eq!(g.params.len(), 5);
        assert_eq!(g.layers.len(), 2);
        let m = &g.layers[0].states[1];
        assert!(m.root_motion && m.speed_param.as_deref() == Some("speed"));
        let Motion::Blend1D { entries, .. } = &m.motion else { panic!() };
        assert_eq!(entries.iter().map(|e| e.0).collect::<Vec<_>>(), vec![0.0, 1.0, 2.0]);
        assert_eq!(g.layers[0].transitions[0].conditions.len(), 2);
        assert_eq!(g.layers[0].transitions[1].from, None);
        assert_eq!(g.layers[0].transitions[2].exit_time, Some(0.9));
        assert_eq!(g.layers[1].additive, Some(AdditiveRef::First));
        assert_eq!(g.layers[1].mask, vec!["spine+", "-armL"]);
        assert_eq!(g.layers[1].default_state, "w");
        assert_eq!(g.layers[1].weight, 0.5);
    }
    #[test]
    fn ida_y_vuelta() {
        let g = parse(DEMO).unwrap();
        let t = to_text(&g);
        let g2 = parse(&t).unwrap();
        assert_eq!(g, g2);
        assert_eq!(to_text(&g2), t);
    }
    #[test]
    fn errores_con_linea() {
        let bad = |s: &str| parse(s).unwrap_err().to_string();
        assert!(bad("").contains("cabecera"));
        assert!(bad("animgraph 2\n").contains("línea 1"));
        assert!(bad("animgraph 1\nfoo\n").contains("línea 2"));
        assert!(bad("animgraph 1\nparam a float x\n").contains("no es un número"));
        assert!(bad("animgraph 1\nparam a float NaN\n").contains("no es un número"));
        assert!(bad("animgraph 1\nstate a clip b\n").contains("fuera de una capa"));
        assert!(bad("animgraph 1\nlayer l\nat 1 c\n").contains("fuera de un estado"));
        assert!(bad("animgraph 1\nlayer l\nstate a clip\n").contains("uso: state"));
        assert!(bad("animgraph 1\nlayer l\nstate a clip c\ntransition a b when\n").contains("incompleta"));
        assert!(bad("animgraph 1\nlayer l\nstate a clip c\nat 1 d\n").contains("solo en estados"));
        assert!(bad("animgraph 1\nlayer l bogus\n").contains("opción de capa"));
        assert!(bad("animgraph 1\nparam j trigger 1\n").contains("trigger"));
    }
    #[test]
    fn errores_semanticos() {
        let base = "animgraph 1\nparam p float\nlayer l\n  state a clip c\n";
        assert!(parse(base).is_ok());
        assert!(parse(&format!("{base}  transition a z\n")).unwrap_err().to_string().contains("destino"));
        assert!(parse(&format!("{base}  transition a a when q\n")).unwrap_err().to_string().contains("no existe"));
        assert!(parse(&format!("{base}  transition a a when p\n")).unwrap_err().to_string().contains("ni trigger"));
        assert!(parse(&format!("{base}  transition a a dur -1\n")).unwrap_err().to_string().contains("duración"));
        assert!(parse(&format!("{base}  transition a a exit 2\n")).unwrap_err().to_string().contains("exit"));
        assert!(parse(&format!("{base}  event 2 x\n")).unwrap_err().to_string().contains("evento"));
        assert!(parse(&format!("{base}  default nada\n")).unwrap_err().to_string().contains("por defecto"));
        assert!(parse("animgraph 1\nlayer l\n").unwrap_err().to_string().contains("sin estados"));
        assert!(parse("animgraph 1\n").unwrap_err().to_string().contains("no tiene capas"));
        assert!(parse("animgraph 1\nlayer l additive\n  state a clip c\n").unwrap_err().to_string().contains("aditiva"));
        assert!(parse("animgraph 1\nlayer l weight 3\n  state a clip c\n").unwrap_err().to_string().contains("peso"));
        assert!(parse("animgraph 1\nlayer l\n  state a blend1d q\n").unwrap_err().to_string().contains("no existe"));
        assert!(parse("animgraph 1\nparam q float\nlayer l\n  state a blend1d q\n").unwrap_err().to_string().contains("sin entradas"));
        assert!(parse("animgraph 1\nparam q float\nlayer l\n  state a blend1d q\n    at 1 x\n    at 1 y\n").unwrap_err().to_string().contains("repetidas"));
        assert!(parse("animgraph 1\nlayer l\n  state a clip c\n  state a clip d\n").unwrap_err().to_string().contains("repetido"));
    }
}
