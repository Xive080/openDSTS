//! Edición de guiones `.ev` **sobre el texto**: funciones puras que reciben el texto fuente y
//! devuelven el texto nuevo cambiando solo las líneas afectadas (el resto, incluidos
//! comentarios, líneas en blanco, sangrías y finales de línea `\n`/`\r\n`, queda byte a byte).
//!
//! Pensado para un editor gráfico: cada operación devuelve un [`Edit`] con el texto nuevo, los
//! rangos de líneas cambiadas (en el texto nuevo) y los avisos (problemas de validación que antes
//! no estaban, p. ej. referencias rotas al borrar un evento). Garantías:
//! - el texto de entrada debe parsear (si no, `EditError::Parse`);
//! - el texto de salida vuelve a parsear sin errores de sintaxis; si no, la operación falla con
//!   `EditError::Reparse` y no se devuelve nada;
//! - comprobaciones estructurales por operación (p. ej. un comando insertado ocupa exactamente
//!   el índice pedido y no cambia el número de eventos).
//!
//! Direccionamiento: los eventos van por nombre; los comandos, por su índice en `Event::body`
//! (el mismo que usa el ejecutor como contador de programa); los disparadores, por su índice en
//! `Event::whens`. Los comentarios pegados justo encima de una línea (sin línea en blanco de por
//! medio) viajan con ella al moverla; al borrar un comando sus comentarios se conservan, y al
//! borrar un evento se borran con él (se avisa en `avisos`). Para deshacer, véase [`crate::UndoStack`].
use crate::script::{word, Cmd, Event, Meta, Script, WhenKind};
use crate::validate::{validate, ValidateOpts};
use crate::ScriptError;
use state::valid_name;
use std::collections::BTreeSet;
use std::fmt;
use std::ops::Range;

/// Resultado de una edición.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// Texto completo tras la edición.
    pub nuevo_texto: String,
    /// Rangos de líneas cambiadas **en el texto nuevo** (desde 1, abiertos por el final).
    /// Un borrado deja un rango vacío en el punto donde estaba.
    pub rangos_cambiados: Vec<Range<usize>>,
    /// Problemas de validación que el texto nuevo tiene y el original no (referencias rotas, etc.).
    pub avisos: Vec<String>,
}

/// Fallo de una edición.
#[derive(Clone, Debug, PartialEq)]
pub enum EditError {
    /// El texto de partida no parsea.
    Parse(ScriptError),
    /// El resultado no parseaba (la edición se descarta).
    Reparse(ScriptError),
    NoEvent(String),
    /// Índice fuera de rango: `(evento, índice)`.
    NoLine(String, usize),
    BadName(String),
    Duplicate(String),
    BadCommand(String),
    /// La arista pedida no existe.
    NoEdge(String),
    Invalid(String),
}
impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            EditError::Parse(e) => write!(f, "el guion de partida no es válido: {e}"),
            EditError::Reparse(e) => write!(f, "la edición produciría un guion no válido: {e}"),
            EditError::NoEvent(n) => write!(f, "evento inexistente: {n}"),
            EditError::NoLine(e, i) => write!(f, "'{e}' no tiene elemento con índice {i}"),
            EditError::BadName(n) => write!(f, "nombre no válido: {n:?}"),
            EditError::Duplicate(n) => write!(f, "ya existe: {n}"),
            EditError::BadCommand(t) => write!(f, "no es un único comando válido: {t:?}"),
            EditError::NoEdge(m) => write!(f, "no existe esa arista: {m}"),
            EditError::Invalid(m) => write!(f, "{m}"),
        }
    }
}
impl std::error::Error for EditError {}
type Res = Result<Edit, EditError>;

/// Tipo de arista entre eventos.
#[derive(Clone, Debug, PartialEq)]
pub enum EdgeKind {
    /// `goto DESTINO` al final del evento origen.
    Goto,
    /// `call DESTINO` al final del evento origen.
    Call,
    /// Opción `text=ETIQUETA` en el `choice` que está en `body[choice]`; la etiqueta, al final del
    /// evento, lleva a `goto DESTINO`.
    Choice { choice: usize, text: String },
}

/// Una referencia a un evento desde otro (o el mismo) punto del guion.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub event: String,
    pub index: usize,
    pub line: usize,
    pub kind: RefKind,
}
/// Cómo se refiere un comando a un evento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    Goto,
    Call,
    TakeElse,
}

/// Referencias que apuntan al evento `name` (un `goto` o `take ... else` cuyo destino es una
/// etiqueta del mismo evento no cuenta: el ejecutor mira primero las etiquetas).
pub fn find_references(sc: &Script, name: &str) -> Vec<Reference> {
    let mut v = Vec::new();
    for e in &sc.events {
        for (i, ins) in e.body.iter().enumerate() {
            let kind = match &ins.cmd {
                Cmd::Goto { target, .. } if target == name && !e.labels.contains_key(name) => RefKind::Goto,
                Cmd::Call { event, .. } if event == name => RefKind::Call,
                Cmd::Take { otherwise: Some(t), .. } if t == name && !e.labels.contains_key(name) => RefKind::TakeElse,
                _ => continue,
            };
            v.push(Reference { event: e.name.clone(), index: i, line: ins.line, kind });
        }
    }
    v
}

// ---------------------------------------------------------------- maquinaria de líneas

enum Op {
    /// Sustituye el contenido de la línea (índice desde 0), conservando su final de línea.
    Replace(usize, String),
    /// Inserta líneas (contenido sin final de línea) antes de la línea con ese índice.
    Insert(usize, Vec<String>),
    Delete(usize),
}

fn split_eol(l: &str) -> (&str, &str) {
    if let Some(c) = l.strip_suffix("\r\n") {
        (c, "\r\n")
    } else if let Some(c) = l.strip_suffix('\n') {
        (c, "\n")
    } else {
        (l, "")
    }
}
fn content(l: &str) -> &str { split_eol(l).0 }

/// Aplica las operaciones y devuelve las líneas nuevas y los rangos (desde 1, abiertos).
fn apply_ops(old: &[String], eol: &str, mut ops: Vec<Op>) -> (Vec<String>, Vec<Range<usize>>) {
    let key = |o: &Op| match o {
        Op::Replace(i, _) | Op::Delete(i) | Op::Insert(i, _) => *i,
    };
    ops.sort_by_key(|o| (key(o), !matches!(o, Op::Insert(..))));
    let mut out: Vec<String> = Vec::new();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mark = |start: usize, end: usize, ranges: &mut Vec<Range<usize>>| {
        if let Some(l) = ranges.last_mut() {
            if l.end >= start && l.start <= start {
                l.end = l.end.max(end);
                return;
            }
        }
        ranges.push(start..end);
    };
    let mut it = ops.into_iter().peekable();
    for i in 0..=old.len() {
        // primero las inserciones de este índice
        while let Some(Op::Insert(..)) = it.peek().filter(|o| key(o) == i) {
            let Some(Op::Insert(_, ls)) = it.next() else { unreachable!() };
            let at_end_no_eol = i == old.len() && old.last().is_some_and(|l| split_eol(l).1.is_empty());
            if at_end_no_eol {
                if let Some(last) = out.last_mut() {
                    if split_eol(last).1.is_empty() {
                        last.push_str(eol);
                        let n = out.len();
                        mark(n, n + 1, &mut ranges);
                    }
                }
            }
            let start = out.len() + 1;
            let n = ls.len();
            for (k, l) in ls.into_iter().enumerate() {
                if at_end_no_eol && k + 1 == n {
                    out.push(l);
                } else {
                    out.push(format!("{l}{eol}"));
                }
            }
            mark(start, out.len() + 1, &mut ranges);
        }
        if i == old.len() {
            break;
        }
        match it.peek().filter(|o| key(o) == i) {
            Some(Op::Replace(..)) => {
                let Some(Op::Replace(_, t)) = it.next() else { unreachable!() };
                let e = split_eol(&old[i]).1;
                out.push(format!("{t}{e}"));
                mark(out.len(), out.len() + 1, &mut ranges);
            }
            Some(Op::Delete(_)) => {
                it.next();
                mark(out.len() + 1, out.len() + 1, &mut ranges);
            }
            _ => out.push(old[i].clone()),
        }
    }
    (out, ranges)
}

struct Ctx0 {
    sc: Script,
    lines: Vec<String>,
    eol: String,
}
fn load(src: &str) -> Result<Ctx0, EditError> {
    let sc = Script::parse(src).map_err(EditError::Parse)?;
    let lines: Vec<String> = src.split_inclusive('\n').map(str::to_string).collect();
    let eol = lines.iter().map(|l| split_eol(l).1).find(|e| !e.is_empty()).unwrap_or("\n").to_string();
    Ok(Ctx0 { sc, lines, eol })
}

fn issue_keys(sc: &Script) -> BTreeSet<(String, String)> {
    validate(sc, &ValidateOpts::default()).into_iter().map(|i| (i.event, i.msg)).collect()
}

/// Aplica las operaciones, reparsea y arma el `Edit`. `check` valida la forma del guion nuevo.
fn commit(c: &Ctx0, ops: Vec<Op>, check: impl FnOnce(&Script) -> Result<(), String>) -> Res { commit_with(c, &c.sc, ops, check) }

/// Como `commit`, comparando los avisos contra `before` (el guion de partida ya adaptado).
fn commit_with(c: &Ctx0, before: &Script, ops: Vec<Op>, check: impl FnOnce(&Script) -> Result<(), String>) -> Res {
    let (lines, rangos) = apply_ops(&c.lines, &c.eol, ops);
    let nuevo_texto: String = lines.concat();
    let new = Script::parse(&nuevo_texto).map_err(EditError::Reparse)?;
    check(&new).map_err(|m| EditError::Reparse(ScriptError::new(0, m)))?;
    let before = issue_keys(before);
    let avisos = validate(&new, &ValidateOpts::default())
        .into_iter()
        .filter(|i| !before.contains(&(i.event.clone(), i.msg.clone())))
        .map(|i| i.to_string())
        .collect();
    Ok(Edit { nuevo_texto, rangos_cambiados: rangos, avisos })
}

fn event<'a>(sc: &'a Script, name: &str) -> Result<&'a Event, EditError> { sc.event(name).ok_or_else(|| EditError::NoEvent(name.to_string())) }
fn check_name(n: &str) -> Result<(), EditError> {
    if valid_name(n) { Ok(()) } else { Err(EditError::BadName(n.to_string())) }
}
/// Línea (índice desde 0) donde empieza el bloque propio de una línea (con sus comentarios pegados).
fn block0(m: &Meta) -> usize { m.block_start() - 1 }
fn indent_of(c: &Ctx0, m: &Meta) -> String { c.lines[m.line - 1][..m.col].to_string() }
fn body_indent(c: &Ctx0, ev: &Event, near: usize) -> String {
    if let Some(i) = ev.body.get(near).or(ev.body.last()) {
        indent_of(c, &i.meta)
    } else if let Some(w) = ev.whens.last() {
        indent_of(c, &w.meta)
    } else if let Some(g) = ev.guard_meta.last() {
        indent_of(c, g)
    } else {
        "  ".into()
    }
}
/// Parsea un único comando de cuerpo.
fn parse_one(text: &str) -> Result<Cmd, EditError> {
    let bad = || EditError::BadCommand(text.to_string());
    if text.contains(['\n', '\r']) || text.trim().is_empty() {
        return Err(bad());
    }
    let sc = Script::parse(&format!("event _\n{}\n", text.trim())).map_err(|_| bad())?;
    match sc.events.as_slice() {
        [e] if e.body.len() == 1 => Ok(e.body[0].cmd.clone()),
        _ => Err(bad()),
    }
}
/// Índice de línea (desde 0) donde insertar un evento nuevo o un bloque: antes del bloque de
/// `before`, o al final del contenido.
fn event_slot(c: &Ctx0, before: Option<&str>) -> Result<usize, EditError> {
    match before {
        Some(b) => Ok(block0(&event(&c.sc, b)?.meta)),
        None => Ok(c.lines.len() - c.sc.tail.lead.len()),
    }
}
/// Separa con líneas en blanco el bloque que se inserta en `at` de sus vecinas.
fn pad_block(c: &Ctx0, at: usize, mut block: Vec<String>) -> Vec<String> {
    if at > 0 && !content(&c.lines[at - 1]).trim().is_empty() {
        block.insert(0, String::new());
    }
    if at < c.lines.len() && !content(&c.lines[at]).trim().is_empty() {
        block.push(String::new());
    }
    block
}

// ---------------------------------------------------------------- eventos

fn replace_span(line: &str, s: crate::script::Span, new: &str) -> String { format!("{}{}{}", &line[..s.start], new, &line[s.end..]) }

/// Renombra un evento y todas las referencias (`goto`, `call`, `take ... else`) que lo nombran.
/// Un `goto X` que en su evento resuelve a una etiqueta `X` no se toca (no es una referencia).
pub fn rename_event(src: &str, old: &str, new: &str) -> Res {
    check_name(new)?;
    let c = load(src)?;
    let ev = event(&c.sc, old)?;
    if old != new && c.sc.event(new).is_some() {
        return Err(EditError::Duplicate(new.to_string()));
    }
    let mut ops = Vec::new();
    let s = ev.meta.tokens.get(1).ok_or_else(|| EditError::Invalid("cabecera sin nombre".into()))?;
    ops.push(Op::Replace(ev.line - 1, replace_span(content(&c.lines[ev.line - 1]), *s, new)));
    for r in find_references(&c.sc, old) {
        let ins = &c.sc.event(&r.event).expect("evento").body[r.index];
        let ti = if r.kind == RefKind::TakeElse { ins.meta.tokens.len() - 1 } else { 1 };
        let span = *ins.meta.tokens.get(ti).ok_or_else(|| EditError::Invalid("ficha ausente".into()))?;
        let line = content(&c.lines[ins.line - 1]);
        if &line[span.start..span.end] != old {
            return Err(EditError::Invalid(format!("línea {}: la ficha no es {old}", ins.line)));
        }
        ops.push(Op::Replace(ins.line - 1, replace_span(line, span, new)));
    }
    let (o, n) = (old.to_string(), new.to_string());
    let mut renamed = c.sc.clone();
    for r in find_references(&c.sc, old) {
        match &mut renamed.events.iter_mut().find(|e| e.name == r.event).expect("evento").body[r.index].cmd {
            Cmd::Goto { target, .. } => *target = new.to_string(),
            Cmd::Call { event, .. } => *event = new.to_string(),
            Cmd::Take { otherwise: Some(t), .. } => *t = new.to_string(),
            _ => {}
        }
    }
    renamed.events.iter_mut().find(|e| e.name == old).expect("evento").name = new.to_string();
    commit_with(&c, &renamed, ops, move |s| if s.event(&n).is_some() && (o == n || s.event(&o).is_none()) { Ok(()) } else { Err("el renombrado no dejó el evento esperado".into()) })
}

/// Crea un evento vacío (`event NOMBRE`) antes del evento `before` o, con `None`, al final.
pub fn create_event(src: &str, name: &str, before: Option<&str>) -> Res {
    check_name(name)?;
    let c = load(src)?;
    if c.sc.event(name).is_some() {
        return Err(EditError::Duplicate(name.to_string()));
    }
    let at = event_slot(&c, before)?;
    let block = pad_block(&c, at, vec![format!("event {name}")]);
    let n = c.sc.events.len();
    let nm = name.to_string();
    commit(&c, vec![Op::Insert(at, block)], move |s| if s.events.len() == n + 1 && s.event(&nm).is_some() { Ok(()) } else { Err("evento no creado".into()) })
}

/// Borra un evento con sus líneas y los comentarios pegados encima. Las referencias que queden
/// rotas se devuelven en `avisos` (no se borran ni se modifican).
pub fn delete_event(src: &str, name: &str) -> Res {
    let c = load(src)?;
    let ev = event(&c.sc, name)?;
    let (a, b) = (block0(&ev.meta), ev.meta.end_line - 1);
    let ops = (a..=b).map(Op::Delete).collect();
    let n = c.sc.events.len();
    commit(&c, ops, move |s| if s.events.len() + 1 == n { Ok(()) } else { Err("evento no borrado".into()) })
}

/// Mueve un evento (con sus comentarios pegados) antes del evento `before` o, con `None`, al final.
pub fn move_event(src: &str, name: &str, before: Option<&str>) -> Res {
    let c = load(src)?;
    let ev = event(&c.sc, name)?;
    if before == Some(name) {
        return commit(&c, vec![], |_| Ok(()));
    }
    let (a, b) = (block0(&ev.meta), ev.meta.end_line - 1);
    let at = event_slot(&c, before)?;
    if at >= a && at <= b + 1 {
        return commit(&c, vec![], |_| Ok(()));
    }
    let block: Vec<String> = c.lines[a..=b].iter().map(|l| content(l).to_string()).collect();
    // vecinas tras quitar el bloque original
    let at_after = at; // el relleno se calcula sobre el texto original; si el bloque era vecino se compensa
    let mut ops: Vec<Op> = (a..=b).map(Op::Delete).collect();
    ops.push(Op::Insert(at_after, pad_block(&c, at_after, block)));
    let names: Vec<String> = c.sc.events.iter().map(|e| e.name.clone()).collect();
    let nm = name.to_string();
    commit(&c, ops, move |s| {
        let mut got: Vec<&str> = s.events.iter().map(|e| e.name.as_str()).collect();
        let mut want: Vec<&str> = names.iter().map(String::as_str).collect();
        got.sort();
        want.sort();
        if got == want && s.event(&nm).is_some() { Ok(()) } else { Err("el movimiento cambió el conjunto de eventos".into()) }
    })
}

// ---------------------------------------------------------------- comandos

fn insert_texts(src: &str, evn: &str, index: usize, texts: &[String]) -> Res {
    let c = load(src)?;
    let ev = event(&c.sc, evn)?;
    if index > ev.body.len() {
        return Err(EditError::NoLine(evn.to_string(), index));
    }
    let cmds: Vec<Cmd> = texts.iter().map(|t| parse_one(t)).collect::<Result<_, _>>()?;
    let ind = body_indent(&c, ev, index);
    let at = if index < ev.body.len() { block0(&ev.body[index].meta) } else { ev.meta.end_line };
    let lines: Vec<String> = texts.iter().map(|t| format!("{ind}{}", t.trim())).collect();
    let (n, k, en, ne) = (ev.body.len(), texts.len(), evn.to_string(), c.sc.events.len());
    commit(&c, vec![Op::Insert(at, lines)], move |s| {
        let e = s.event(&en).ok_or("evento perdido")?;
        if e.body.len() == n + k && s.events.len() == ne && cmds.iter().enumerate().all(|(j, cm)| &e.body[index + j].cmd == cm) { Ok(()) } else { Err("comando insertado en otro sitio".into()) }
    })
}

/// Inserta un comando (texto de una línea, sin sangría) para que quede en `body[index]`
/// (`index == body.len()` = al final). Va encima de los comentarios pegados al comando que desplaza.
pub fn insert_command(src: &str, event: &str, index: usize, text: &str) -> Res { insert_texts(src, event, index, &[text.to_string()]) }

/// Borra el comando `body[index]` (su línea, con su comentario final; los comentarios de encima se conservan).
pub fn delete_command(src: &str, event_name: &str, index: usize) -> Res {
    let c = load(src)?;
    let ev = event(&c.sc, event_name)?;
    let ins = ev.body.get(index).ok_or_else(|| EditError::NoLine(event_name.to_string(), index))?;
    let (n, en) = (ev.body.len(), event_name.to_string());
    commit(&c, vec![Op::Delete(ins.line - 1)], move |s| if s.event(&en).is_some_and(|e| e.body.len() + 1 == n) { Ok(()) } else { Err("comando no borrado".into()) })
}

/// Sustituye el comando `body[index]` por `text`, conservando sangría y comentario final.
pub fn replace_command(src: &str, event_name: &str, index: usize, text: &str) -> Res {
    let c = load(src)?;
    let ev = event(&c.sc, event_name)?;
    let ins = ev.body.get(index).ok_or_else(|| EditError::NoLine(event_name.to_string(), index))?;
    let cmd = parse_one(text)?;
    let line = content(&c.lines[ins.line - 1]);
    let last = ins.meta.tokens.last().map_or(line.len(), |s| s.end);
    let trail = &line[last..];
    let new = format!("{}{}{}", &line[..ins.meta.col], text.trim(), trail);
    let (n, en) = (ev.body.len(), event_name.to_string());
    commit(&c, vec![Op::Replace(ins.line - 1, new)], move |s| {
        let e = s.event(&en).ok_or("evento perdido")?;
        if e.body.len() == n && e.body[index].cmd == cmd { Ok(()) } else { Err("el comando no quedó como se pidió".into()) }
    })
}

/// Mueve el comando `body[from]` (con sus comentarios pegados) para que acabe en `body[to]`.
pub fn move_command(src: &str, event_name: &str, from: usize, to: usize) -> Res {
    let c = load(src)?;
    let ev = event(&c.sc, event_name)?;
    let n = ev.body.len();
    if from >= n {
        return Err(EditError::NoLine(event_name.to_string(), from));
    }
    if to >= n {
        return Err(EditError::NoLine(event_name.to_string(), to));
    }
    if from == to {
        return commit(&c, vec![], |_| Ok(()));
    }
    let m = &ev.body[from].meta;
    let (a, b) = (block0(m), m.line - 1);
    let at = if to == n - 1 {
        ev.meta.end_line
    } else {
        let orig = if to < from { to } else { to + 1 };
        block0(&ev.body[orig].meta)
    };
    let block: Vec<String> = c.lines[a..=b].iter().map(|l| content(l).to_string()).collect();
    let mut ops: Vec<Op> = (a..=b).map(Op::Delete).collect();
    ops.push(Op::Insert(at, block));
    let mut want: Vec<Cmd> = ev.body.iter().map(|i| i.cmd.clone()).collect();
    let x = want.remove(from);
    want.insert(to, x);
    let en = event_name.to_string();
    commit(&c, ops, move |s| {
        let e = s.event(&en).ok_or("evento perdido")?;
        if e.body.iter().map(|i| &i.cmd).eq(want.iter()) { Ok(()) } else { Err("orden de comandos inesperado".into()) }
    })
}

// ---------------------------------------------------------------- disparadores

/// Cambia el disparador `whens[index]` por `when KIND NOMBRE` (conserva sangría y comentario final).
pub fn set_when(src: &str, event_name: &str, index: usize, kind: WhenKind, name: &str) -> Res {
    if name.is_empty() {
        return Err(EditError::BadName(name.to_string()));
    }
    let c = load(src)?;
    let ev = event(&c.sc, event_name)?;
    let w = ev.whens.get(index).ok_or_else(|| EditError::NoLine(event_name.to_string(), index))?;
    let line = content(&c.lines[w.meta.line - 1]);
    let last = w.meta.tokens.last().map_or(line.len(), |s| s.end);
    let new = format!("{}when {} {}{}", &line[..w.meta.col], kind.word(), word(name), &line[last..]);
    let (en, nm) = (event_name.to_string(), name.to_string());
    commit(&c, vec![Op::Replace(w.meta.line - 1, new)], move |s| {
        let w = s.event(&en).and_then(|e| e.whens.get(index)).ok_or("disparador perdido")?;
        if w.kind == kind && w.name == nm { Ok(()) } else { Err("disparador distinto del pedido".into()) }
    })
}

/// Añade un disparador tras el último `when` del evento (o tras su cabecera si no tiene).
pub fn add_when(src: &str, event_name: &str, kind: WhenKind, name: &str) -> Res {
    if name.is_empty() {
        return Err(EditError::BadName(name.to_string()));
    }
    let c = load(src)?;
    let ev = event(&c.sc, event_name)?;
    let (at, ind) = match ev.whens.last() {
        Some(w) => (w.meta.line, indent_of(&c, &w.meta)),
        None => (ev.line, ev.guard_meta.first().map(|g| indent_of(&c, g)).or_else(|| ev.body.first().map(|b| indent_of(&c, &b.meta))).unwrap_or_else(|| "  ".into())),
    };
    let text = format!("{ind}when {} {}", kind.word(), word(name));
    let (n, en) = (ev.whens.len(), event_name.to_string());
    commit(&c, vec![Op::Insert(at, vec![text])], move |s| if s.event(&en).is_some_and(|e| e.whens.len() == n + 1) { Ok(()) } else { Err("disparador no añadido".into()) })
}

/// Quita el disparador `whens[index]`.
pub fn remove_when(src: &str, event_name: &str, index: usize) -> Res {
    let c = load(src)?;
    let ev = event(&c.sc, event_name)?;
    let w = ev.whens.get(index).ok_or_else(|| EditError::NoLine(event_name.to_string(), index))?;
    let (n, en) = (ev.whens.len(), event_name.to_string());
    commit(&c, vec![Op::Delete(w.meta.line - 1)], move |s| if s.event(&en).is_some_and(|e| e.whens.len() + 1 == n) { Ok(()) } else { Err("disparador no quitado".into()) })
}

// ---------------------------------------------------------------- aristas

fn fresh_label(ev: &Event, to: &str) -> String {
    let base = format!("ir_{to}");
    let mut l = base.clone();
    let mut k = 2;
    while ev.labels.contains_key(&l) {
        l = format!("{base}_{k}");
        k += 1;
    }
    l
}
fn ends_flow(ev: &Event) -> bool { matches!(ev.body.last().map(|i| &i.cmd), Some(Cmd::End { cond: None } | Cmd::Goto { cond: None, .. })) }

/// Añade una arista `from -> to`. `Goto` y `Call` añaden `goto TO` / `call TO` al final de `from`.
/// `Choice` añade la opción al `choice` indicado y, al final de `from`, `label ir_TO` + `goto TO`
/// (precedidos de `end` si el evento no terminaba ya su flujo, para no caer en la etiqueta).
pub fn add_edge(src: &str, from: &str, to: &str, kind: &EdgeKind) -> Res {
    let c = load(src)?;
    let ev = event(&c.sc, from)?;
    event(&c.sc, to)?;
    match kind {
        EdgeKind::Goto => insert_texts(src, from, ev.body.len(), &[format!("goto {to}")]),
        EdgeKind::Call => insert_texts(src, from, ev.body.len(), &[format!("call {to}")]),
        EdgeKind::Choice { choice, text } => {
            let ins = ev.body.get(*choice).ok_or_else(|| EditError::NoLine(from.to_string(), *choice))?;
            let Cmd::Choice { prompt, options } = &ins.cmd else {
                return Err(EditError::Invalid(format!("'{from}' body[{choice}] no es un choice")));
            };
            let label = fresh_label(ev, to);
            let mut options = options.clone();
            options.push((text.clone(), label.clone()));
            let new_cmd = Cmd::Choice { prompt: prompt.clone(), options };
            let line = content(&c.lines[ins.line - 1]);
            let last = ins.meta.tokens.last().map_or(line.len(), |s| s.end);
            let repl = format!("{}{}{}", &line[..ins.meta.col], new_cmd, &line[last..]);
            let ind = body_indent(&c, ev, 0);
            let mut add = Vec::new();
            if !ends_flow(ev) {
                add.push(format!("{ind}end"));
            }
            add.push(format!("{ind}label {label}"));
            add.push(format!("{ind}goto {to}"));
            let ops = vec![Op::Replace(ins.line - 1, repl), Op::Insert(ev.meta.end_line, add)];
            let (en, ci, lb, t) = (from.to_string(), *choice, label, text.clone());
            commit(&c, ops, move |s| {
                let e = s.event(&en).ok_or("evento perdido")?;
                match &e.body[ci].cmd {
                    Cmd::Choice { options, .. } if options.last() == Some(&(t.clone(), lb.clone())) && e.labels.contains_key(&lb) => Ok(()),
                    _ => Err("opción no añadida".into()),
                }
            })
        }
    }
}

/// Quita la arista `from -> to`. `Goto`/`Call`: borra todas las líneas `goto TO`/`call TO` de
/// `from` (con o sin condición). `Choice`: quita la opción `text` del `choice` y, si su etiqueta
/// solo contenía `goto TO` y nadie más la usa, también `label` y `goto`.
pub fn remove_edge(src: &str, from: &str, to: &str, kind: &EdgeKind) -> Res {
    let c = load(src)?;
    let ev = event(&c.sc, from)?;
    let en = from.to_string();
    match kind {
        EdgeKind::Goto | EdgeKind::Call => {
            let is_goto = *kind == EdgeKind::Goto;
            let hits: Vec<usize> = ev
                .body
                .iter()
                .filter(|i| match &i.cmd {
                    Cmd::Goto { target, .. } => is_goto && target == to && !ev.labels.contains_key(to),
                    Cmd::Call { event, .. } => !is_goto && event == to,
                    _ => false,
                })
                .map(|i| i.line - 1)
                .collect();
            if hits.is_empty() {
                return Err(EditError::NoEdge(format!("{from} -> {to}")));
            }
            let (n, k) = (ev.body.len(), hits.len());
            commit(&c, hits.into_iter().map(Op::Delete).collect(), move |s| if s.event(&en).is_some_and(|e| e.body.len() + k == n) { Ok(()) } else { Err("aristas no quitadas".into()) })
        }
        EdgeKind::Choice { choice, text } => {
            let ins = ev.body.get(*choice).ok_or_else(|| EditError::NoLine(from.to_string(), *choice))?;
            let Cmd::Choice { prompt, options } = &ins.cmd else {
                return Err(EditError::Invalid(format!("'{from}' body[{choice}] no es un choice")));
            };
            let pos = options.iter().position(|(t, _)| t == text).ok_or_else(|| EditError::NoEdge(format!("opción {text:?} en {from}")))?;
            if options.len() == 1 {
                return Err(EditError::Invalid("un 'choice' necesita al menos una opción: borre el comando".into()));
            }
            let label = options[pos].1.clone();
            let lp = *ev.labels.get(&label).ok_or_else(|| EditError::NoEdge(format!("etiqueta {label} inexistente")))?;
            let goes = matches!(ev.body.get(lp + 1).map(|i| &i.cmd), Some(Cmd::Goto { target, .. }) if target == to);
            if !goes {
                return Err(EditError::NoEdge(format!("la opción {text:?} no lleva a {to}")));
            }
            let mut rest = options.clone();
            rest.remove(pos);
            let new_cmd = Cmd::Choice { prompt: prompt.clone(), options: rest.clone() };
            let line = content(&c.lines[ins.line - 1]);
            let last = ins.meta.tokens.last().map_or(line.len(), |s| s.end);
            let mut ops = vec![Op::Replace(ins.line - 1, format!("{}{}{}", &line[..ins.meta.col], new_cmd, &line[last..]))];
            let used_elsewhere = rest.iter().any(|(_, l)| *l == label)
                || ev.body.iter().any(|i| matches!(&i.cmd, Cmd::Goto { target, .. } if *target == label) || matches!(&i.cmd, Cmd::Take { otherwise: Some(t), .. } if *t == label) || matches!(&i.cmd, Cmd::Choice { options, .. } if !std::ptr::eq(i, ins) && options.iter().any(|(_, l)| *l == label)));
            if !used_elsewhere {
                ops.push(Op::Delete(ev.body[lp].line - 1));
                ops.push(Op::Delete(ev.body[lp + 1].line - 1));
            }
            let (ci, t) = (*choice, text.clone());
            commit(&c, ops, move |s| {
                let e = s.event(&en).ok_or("evento perdido")?;
                match &e.body[ci].cmd {
                    Cmd::Choice { options, .. } if !options.iter().any(|(x, _)| *x == t) => Ok(()),
                    _ => Err("opción no quitada".into()),
                }
            })
        }
    }
}
