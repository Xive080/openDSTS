//! AST del lenguaje de eventos, su parser y la forma canónica (`Display`).
//!
//! ```text
//! define flag intro_hecha false        # declara variables con valor por defecto
//!
//! event bienvenida
//!   when trigger puerta_norte          # trigger | interact | enter | change
//!   if flag intro_hecha == false       # guardas: todas deben cumplirse al dispararlo
//!   say "Narrador" "Hola"
//!   choice "¿Entrar?" si=entrar no=salir
//!   label entrar
//!   set flag intro_hecha true
//!   give llave 1
//!   take llave 1 else sin_llave        # si no hay llave, salta a la etiqueta sin_llave
//!   goto otro_evento if item llave >= 1   # etiqueta del evento o evento
//!   label salir
//!   end
//! ```
//!
//! Comandos: `say [QUIEN] TEXTO`, `choice PROMPT texto=etiqueta ...`, `set CLAVE VALOR`,
//! `add CLAVE VALOR`, `give OBJ [N]`, `take OBJ [N] [else DESTINO]` (sin unidades suficientes no quita nada y salta a DESTINO, etiqueta o evento), `wait SEGUNDOS`, `label X`,
//! `goto X [if COND]`, `call EVENTO [if COND]`, `end [if COND]`. Cualquier otra palabra
//! es un comando del juego (`play`, `camera`, `spawn`...) que el motor solo reenvía al
//! anfitrión. Un evento acaba donde empieza el siguiente. La sangría no importa;
//! la forma canónica usa dos espacios. `Display` de `Script` da esa forma.
use crate::cond::{key_words, lit, operand, Cond, Operand};
use crate::ScriptError;
use state::text::{quote, tokens, Tok};
use state::{valid_name, Value};
use std::collections::BTreeMap;
use std::fmt;

/// Tipo de disparador.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WhenKind {
    /// El jugador entra en una caja de disparo del mapa (el nombre es su `event`).
    Trigger,
    /// El jugador interactúa con algo.
    Interact,
    /// Se entra en un mapa.
    Enter,
    /// Cambia una variable (`flags.x`, `item.ID` para inventario); un nombre acabado en `.` es un prefijo.
    Change,
}
impl WhenKind {
    pub fn word(self) -> &'static str {
        match self {
            WhenKind::Trigger => "trigger",
            WhenKind::Interact => "interact",
            WhenKind::Enter => "enter",
            WhenKind::Change => "change",
        }
    }
    fn from_word(s: &str) -> Option<WhenKind> {
        Some(match s {
            "trigger" => WhenKind::Trigger,
            "interact" => WhenKind::Interact,
            "enter" => WhenKind::Enter,
            "change" => WhenKind::Change,
            _ => return None,
        })
    }
}
/// Rango de bytes `[start, end)` de una ficha dentro de su línea.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// Posición en el texto fuente y trivia (comentarios y líneas en blanco) de una línea.
///
/// Es información de edición, no de significado: **la igualdad de `Meta` siempre es
/// verdadera**, así que dos guiones iguales salvo formato siguen comparándose como iguales.
#[derive(Clone, Debug, Default)]
pub struct Meta {
    /// Línea de origen (desde 1; 0 = sin origen, p. ej. un `When` creado a mano).
    pub line: usize,
    /// Última línea que ocupa (para un evento: la de su último comando o cabecera).
    pub end_line: usize,
    /// Columna (byte, desde 0) de la primera ficha de la línea.
    pub col: usize,
    /// Rango de cada ficha de la línea (comillas incluidas).
    pub tokens: Vec<Span>,
    /// Líneas de trivia (comentarios y vacías, tal cual, sin salto de línea) justo antes de esta línea.
    pub lead: Vec<String>,
    /// Resto de la línea tras la última ficha (espacios y comentario `# ...`), tal cual; vacío si no hay.
    pub trail: String,
}
impl PartialEq for Meta {
    fn eq(&self, _: &Meta) -> bool { true }
}
impl Meta {
    /// Primera línea del bloque propio de esta línea: la suya menos los comentarios
    /// contiguos justo encima (sin línea en blanco de por medio).
    pub fn block_start(&self) -> usize { self.line - self.attached() }
    /// Cuántas líneas de comentario pegadas encima pertenecen a esta línea.
    pub fn attached(&self) -> usize {
        self.lead.iter().rev().take_while(|l| !l.trim().is_empty()).count()
    }
}

/// Una línea `when`.
#[derive(Clone, Debug, PartialEq)]
pub struct When {
    pub kind: WhenKind,
    pub name: String,
    pub meta: Meta,
}
impl When {
    pub fn new(kind: WhenKind, name: impl Into<String>) -> When { When { kind, name: name.into(), meta: Meta::default() } }
}
impl When {
    /// ¿Dispara este `when` el suceso `(kind, name)`?
    pub fn matches(&self, kind: WhenKind, name: &str) -> bool {
        self.kind == kind
            && (self.name == name || (kind == WhenKind::Change && self.name.ends_with('.') && name.starts_with(&self.name)))
    }
}

/// Un comando.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Label(String),
    /// `who` vacío = sin hablante.
    Say { who: String, text: String },
    /// Opciones `(texto, etiqueta)`.
    Choice { prompt: String, options: Vec<(String, String)> },
    Set { key: String, val: Operand },
    Add { key: String, val: Operand },
    Give { item: String, n: i64 },
    /// `otherwise`: etiqueta o evento al que saltar si no hay `n` unidades (no se quita nada); sin él, un fallo se ignora.
    Take { item: String, n: i64, otherwise: Option<String> },
    Wait(f64),
    /// `target`: etiqueta del evento o, si no existe, evento.
    Goto { target: String, cond: Option<Cond> },
    Call { event: String, cond: Option<Cond> },
    End { cond: Option<Cond> },
    /// Comando del juego, no implementado por el motor.
    Game { name: String, args: Vec<Tok> },
}
/// Comando con su línea de origen (la línea no cuenta en la igualdad).
#[derive(Clone, Debug)]
pub struct Instr {
    pub line: usize,
    pub cmd: Cmd,
    pub meta: Meta,
}
impl PartialEq for Instr {
    fn eq(&self, o: &Instr) -> bool { self.cmd == o.cmd }
}

/// Un evento.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub name: String,
    pub line: usize,
    pub whens: Vec<When>,
    pub guards: Vec<Cond>,
    /// Posición de cada guarda de `guards` (mismo orden).
    pub guard_meta: Vec<Meta>,
    pub body: Vec<Instr>,
    /// Posición de la cabecera `event` (`meta.end_line` = última línea del evento).
    pub meta: Meta,
    /// Etiqueta -> índice de su instrucción `label` en `body`.
    pub labels: BTreeMap<String, usize>,
}
/// Declaración `define`.
#[derive(Clone, Debug, PartialEq)]
pub struct Define {
    pub line: usize,
    pub key: String,
    pub value: Value,
    pub meta: Meta,
}
/// Un guion completo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    pub defines: Vec<Define>,
    pub events: Vec<Event>,
    /// Trivia tras la última línea con contenido (en `tail.lead`).
    pub tail: Meta,
}

/// Rangos de byte de las fichas de una línea, con la misma regla que `state::text::tokens`.
pub fn token_spans(line: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut it = line.char_indices().peekable();
    while let Some(&(i, c)) = it.peek() {
        if c.is_whitespace() {
            it.next();
        } else if c == '#' {
            break;
        } else if c == '"' {
            it.next();
            let mut end = line.len();
            while let Some((j, c)) = it.next() {
                if c == '\\' {
                    it.next();
                } else if c == '"' {
                    end = j + 1;
                    break;
                }
            }
            out.push(Span { start: i, end });
        } else {
            let mut end = line.len();
            while let Some(&(j, c)) = it.peek() {
                if c.is_whitespace() || c == '"' {
                    end = j;
                    break;
                }
                it.next();
            }
            out.push(Span { start: i, end });
        }
    }
    out
}

const KEYWORDS: &[&str] = &["event", "define", "when", "if", "label", "say", "choice", "set", "add", "give", "take", "wait", "goto", "call", "end"];

/// Palabra con comillas solo si hacen falta.
pub(crate) fn word(s: &str) -> String {
    let ok = !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | ':' | '-' | '/' | '@' | '+'));
    if ok { s.to_string() } else { quote(s) }
}

impl Script {
    pub fn parse(src: &str) -> Result<Script, ScriptError> {
        let mut sc = Script::default();
        let mut cur: Option<Event> = None;
        let mut lead: Vec<String> = Vec::new();
        for (i, raw) in src.lines().enumerate() {
            let ln = i + 1;
            let t = tokens(raw, ln)?;
            if t.is_empty() {
                lead.push(raw.to_string());
                continue;
            }
            let spans = token_spans(raw);
            let meta = Meta {
                line: ln,
                end_line: ln,
                col: spans.first().map_or(0, |s| s.start),
                trail: raw[spans.last().map_or(0, |s| s.end)..].to_string(),
                tokens: spans,
                lead: std::mem::take(&mut lead),
            };
            if let Some(e) = cur.as_mut() {
                if t[0].text != "event" || t[0].quoted {
                    e.meta.end_line = ln;
                }
            }
            let err = |m: String| ScriptError::new(ln, m);
            if t[0].quoted {
                return Err(err("se esperaba una palabra al principio de la línea".into()));
            }
            match t[0].text.as_str() {
                "define" => {
                    if cur.is_some() || !sc.events.is_empty() {
                        return Err(err("'define' va antes del primer evento".into()));
                    }
                    let mut p = 1;
                    let key = parse_key(&t, &mut p, ln)?;
                    let val = operand(&t, &mut p, ln)?;
                    no_more(&t, p, ln)?;
                    let Operand::Lit(value) = val else { return Err(err("'define' necesita un valor literal".into())) };
                    if sc.defines.iter().any(|d| d.key == key) {
                        return Err(err(format!("variable ya declarada: {key}")));
                    }
                    sc.defines.push(Define { line: ln, key, value, meta });
                }
                "event" => {
                    if t.len() != 2 || t[1].quoted || !valid_name(&t[1].text) {
                        return Err(err("uso: event NOMBRE".into()));
                    }
                    if let Some(e) = cur.take() {
                        sc.events.push(e);
                    }
                    if sc.events.iter().any(|e| e.name == t[1].text) {
                        return Err(err(format!("evento repetido: {}", t[1].text)));
                    }
                    cur = Some(Event { name: t[1].text.clone(), line: ln, whens: vec![], guards: vec![], guard_meta: vec![], body: vec![], meta, labels: BTreeMap::new() });
                }
                w => {
                    let Some(ev) = cur.as_mut() else { return Err(err(format!("'{w}' fuera de un evento"))) };
                    match w {
                        "when" => {
                            if !ev.body.is_empty() {
                                return Err(err("'when' va antes de los comandos".into()));
                            }
                            let kind = t.get(1).filter(|k| !k.quoted).and_then(|k| WhenKind::from_word(&k.text));
                            let (Some(kind), 3) = (kind, t.len()) else { return Err(err("uso: when trigger|interact|enter|change NOMBRE".into())) };
                            if t[2].text.is_empty() {
                                return Err(err("nombre vacío en 'when'".into()));
                            }
                            ev.whens.push(When { kind, name: t[2].text.clone(), meta });
                        }
                        "if" => {
                            if !ev.body.is_empty() {
                                return Err(err("'if' solo vale en la cabecera; en el cuerpo use 'goto X if COND'".into()));
                            }
                            ev.guards.push(Cond::parse(&t[1..], ln)?);
                            ev.guard_meta.push(meta);
                        }
                        _ => {
                            let cmd = parse_cmd(&t, ln)?;
                            if let Cmd::Label(l) = &cmd {
                                if ev.labels.insert(l.clone(), ev.body.len()).is_some() {
                                    return Err(err(format!("etiqueta repetida: {l}")));
                                }
                            }
                            ev.body.push(Instr { line: ln, cmd, meta });
                        }
                    }
                }
            }
        }
        sc.events.extend(cur);
        sc.tail.lead = lead;
        Ok(sc)
    }
    pub fn event(&self, name: &str) -> Option<&Event> { self.events.iter().find(|e| e.name == name) }
    /// Declara en el `Store` las variables de los `define` (si ya tienen defecto, falla el tipo si difiere).
    pub fn apply_defines(&self, store: &mut state::Store) -> Result<(), String> {
        for d in &self.defines {
            store.define(&d.key, d.value.clone()).map_err(|e| format!("línea {}: {e}", d.line))?;
        }
        Ok(())
    }
}

fn no_more(t: &[Tok], p: usize, ln: usize) -> Result<(), ScriptError> {
    match t.get(p) {
        Some(x) => Err(ScriptError::new(ln, format!("sobra {:?}", x.text))),
        None => Ok(()),
    }
}

/// Clave de variable: `flag X`, `var K` o `K`.
fn parse_key(t: &[Tok], p: &mut usize, ln: usize) -> Result<String, ScriptError> {
    let err = |m: String| ScriptError::new(ln, m);
    let a = t.get(*p).filter(|a| !a.quoted).ok_or_else(|| err("falta el nombre de la variable".into()))?;
    *p += 1;
    let (prefix, name) = match a.text.as_str() {
        "flag" | "var" => {
            let n = t.get(*p).filter(|n| !n.quoted).ok_or_else(|| err(format!("tras '{}' falta el nombre", a.text)))?;
            *p += 1;
            (if a.text == "flag" { "flags." } else { "" }, n.text.as_str())
        }
        "item" => return Err(err("los objetos se cambian con give/take".into())),
        s => ("", s),
    };
    if !valid_name(name) {
        return Err(err(format!("nombre de variable no válido: {name:?}")));
    }
    Ok(format!("{prefix}{name}"))
}

fn split_if(t: &[Tok]) -> (&[Tok], Option<&[Tok]>) {
    match t.iter().position(|x| !x.quoted && x.text == "if") {
        Some(i) => (&t[..i], Some(&t[i + 1..])),
        None => (t, None),
    }
}
fn opt_cond(c: Option<&[Tok]>, ln: usize) -> Result<Option<Cond>, ScriptError> {
    c.map(|c| Cond::parse(c, ln)).transpose()
}
fn name_arg(t: &[Tok], ln: usize, what: &str) -> Result<String, ScriptError> {
    match t {
        [n] if valid_name(&n.text) => Ok(n.text.clone()),
        [n] => Err(ScriptError::new(ln, format!("{what} no válido: {:?}", n.text))),
        _ => Err(ScriptError::new(ln, format!("se esperaba un único {what}"))),
    }
}

fn parse_cmd(t: &[Tok], ln: usize) -> Result<Cmd, ScriptError> {
    let err = |m: String| ScriptError::new(ln, m);
    let w = t[0].text.as_str();
    Ok(match w {
        "label" => Cmd::Label(name_arg(&t[1..], ln, "nombre de etiqueta")?),
        "say" => match &t[1..] {
            [x] => Cmd::Say { who: String::new(), text: x.text.clone() },
            [a, b] => Cmd::Say { who: a.text.clone(), text: b.text.clone() },
            _ => return Err(err("uso: say [QUIEN] \"TEXTO\"".into())),
        },
        "choice" => {
            let prompt = t.get(1).ok_or_else(|| err("uso: choice \"PROMPT\" texto=etiqueta ...".into()))?.text.clone();
            let mut options = Vec::new();
            let mut i = 2;
            while i < t.len() {
                let k = &t[i];
                if !k.quoted && !k.text.starts_with('=') && k.text.contains('=') {
                    let (a, b) = k.text.split_once('=').ok_or_else(|| err(format!("opción no válida {:?}", k.text)))?;
                    if b.is_empty() {
                        return Err(err(format!("opción sin etiqueta: {}", k.text)));
                    }
                    options.push((a.to_string(), b.to_string()));
                    i += 1;
                } else if k.quoted && t.get(i + 1).is_some_and(|n| !n.quoted && n.text.starts_with('=')) {
                    let n = &t[i + 1].text[1..];
                    let (target, used) = if n.is_empty() { (t.get(i + 2).map(|x| x.text.clone()).unwrap_or_default(), 3) } else { (n.to_string(), 2) };
                    if target.is_empty() {
                        return Err(err(format!("opción sin etiqueta: {:?}", k.text)));
                    }
                    options.push((k.text.clone(), target));
                    i += used;
                } else {
                    return Err(err(format!("opción no válida {:?} (use texto=etiqueta)", k.text)));
                }
            }
            if options.is_empty() {
                return Err(err("'choice' necesita al menos una opción".into()));
            }
            if let Some((_, l)) = options.iter().find(|(_, l)| !valid_name(l)) {
                return Err(err(format!("etiqueta no válida: {l:?}")));
            }
            Cmd::Choice { prompt, options }
        }
        "set" | "add" => {
            let mut p = 1;
            let key = parse_key(t, &mut p, ln)?;
            let val = operand(t, &mut p, ln)?;
            no_more(t, p, ln)?;
            if w == "set" { Cmd::Set { key, val } } else { Cmd::Add { key, val } }
        }
        "give" | "take" => {
            let item = match t.get(1) {
                Some(x) if valid_name(&x.text) => x.text.clone(),
                _ => return Err(err(format!("uso: {w} OBJETO [N]"))),
            };
            let is_else = |x: &Tok| !x.quoted && x.text == "else";
            let mut p = 2;
            let n = match t.get(p) {
                None => 1,
                Some(x) if is_else(x) => 1,
                Some(x) => {
                    p += 1;
                    x.text.parse::<i64>().ok().filter(|n| *n >= 0 && !x.quoted).ok_or_else(|| err(format!("cantidad no válida: {:?}", x.text)))?
                }
            };
            let mut otherwise = None;
            if t.get(p).is_some_and(is_else) {
                if w == "give" {
                    return Err(err("'else' solo vale en 'take'".into()));
                }
                otherwise = Some(name_arg(&t[p + 1..], ln, "destino del 'else'")?);
                p = t.len();
            }
            no_more(t, p, ln)?;
            if w == "give" { Cmd::Give { item, n } } else { Cmd::Take { item, n, otherwise } }
        }
        "wait" => {
            let s = match t.get(1) {
                Some(x) if !x.quoted => x.text.parse::<f64>().ok().filter(|s| s.is_finite() && *s >= 0.0),
                _ => None,
            };
            no_more(t, 2, ln)?;
            Cmd::Wait(s.ok_or_else(|| err("uso: wait SEGUNDOS (número >= 0)".into()))?)
        }
        "goto" => {
            let (a, c) = split_if(&t[1..]);
            Cmd::Goto { target: name_arg(a, ln, "destino")?, cond: opt_cond(c, ln)? }
        }
        "call" => {
            let (a, c) = split_if(&t[1..]);
            Cmd::Call { event: name_arg(a, ln, "evento")?, cond: opt_cond(c, ln)? }
        }
        "end" => {
            let (a, c) = split_if(&t[1..]);
            if !a.is_empty() {
                return Err(err("uso: end [if COND]".into()));
            }
            Cmd::End { cond: opt_cond(c, ln)? }
        }
        name => {
            if !valid_name(name) || KEYWORDS.contains(&name) {
                return Err(err(format!("comando no válido: {name:?}")));
            }
            Cmd::Game { name: name.to_string(), args: t[1..].to_vec() }
        }
    })
}

fn opt_if(f: &mut fmt::Formatter, c: &Option<Cond>) -> fmt::Result {
    match c {
        Some(c) => write!(f, " if {c}"),
        None => Ok(()),
    }
}
impl fmt::Display for Cmd {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Cmd::Label(l) => write!(f, "label {l}"),
            Cmd::Say { who, text } if who.is_empty() => write!(f, "say {}", quote(text)),
            Cmd::Say { who, text } => write!(f, "say {} {}", quote(who), quote(text)),
            Cmd::Choice { prompt, options } => {
                write!(f, "choice {}", quote(prompt))?;
                for (k, l) in options {
                    let bare = !k.is_empty() && !k.contains(|c: char| c.is_whitespace() || matches!(c, '=' | '"' | '#' | '\\'));
                    if bare { write!(f, " {k}={l}")? } else { write!(f, " {}={l}", quote(k))? }
                }
                Ok(())
            }
            Cmd::Set { key, val } => write!(f, "set {} {val}", key_words(key)),
            Cmd::Add { key, val } => write!(f, "add {} {val}", key_words(key)),
            Cmd::Give { item, n } => write!(f, "give {item} {n}"),
            Cmd::Take { item, n, otherwise: None } => write!(f, "take {item} {n}"),
            Cmd::Take { item, n, otherwise: Some(l) } => write!(f, "take {item} {n} else {l}"),
            Cmd::Wait(s) => write!(f, "wait {s:?}"),
            Cmd::Goto { target, cond } => {
                write!(f, "goto {target}")?;
                opt_if(f, cond)
            }
            Cmd::Call { event, cond } => {
                write!(f, "call {event}")?;
                opt_if(f, cond)
            }
            Cmd::End { cond } => {
                write!(f, "end")?;
                opt_if(f, cond)
            }
            Cmd::Game { name, args } => {
                write!(f, "{name}")?;
                for a in args {
                    if a.quoted { write!(f, " {}", quote(&a.text))? } else { write!(f, " {}", a.text)? }
                }
                Ok(())
            }
        }
    }
}
impl fmt::Display for Script {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for d in &self.defines {
            writeln!(f, "define {} {}", key_words(&d.key), lit(&d.value))?;
        }
        for e in &self.events {
            writeln!(f)?;
            writeln!(f, "event {}", e.name)?;
            for w in &e.whens {
                writeln!(f, "  when {} {}", w.kind.word(), word(&w.name))?;
            }
            for g in &e.guards {
                writeln!(f, "  if {g}")?;
            }
            for i in &e.body {
                writeln!(f, "  {}", i.cmd)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SRC: &str = r#"
# guion sintético
define flag intro_hecha false
define var oro 10
define var tasa 1.5
define var zona "norte # 1"

event bienvenida
  when trigger puerta_norte
  when change flags.
  when enter "mapa con espacios.dmap"
  if flag intro_hecha == false
  if item llave < 1 o oro >= 5
  say "Narrador" "Hola \"mundo\"\nlinea 2"
  say "sin hablante"
  choice "¿Entrar?" si=entrar "No, gracias"=salir   # comentario
  label entrar
  set flag intro_hecha true
  add oro 5
  give llave
  take llave 0
  take llave 2 else salir
  take llave else salir
  play musica "sonido 1" 3
  wait 0.5
  goto otro if flag intro_hecha y (oro > 3 o no flag x)
  label salir
  end if oro == 0
event otro
  call bienvenida if false
  end
"#;
    #[test]
    fn parsea_todo() {
        let s = Script::parse(SRC).unwrap();
        assert_eq!(s.defines.len(), 4);
        assert_eq!(s.events.len(), 2);
        let e = s.event("bienvenida").unwrap();
        assert_eq!(e.whens.len(), 3);
        assert_eq!(e.guards.len(), 2);
        assert_eq!(e.labels["entrar"], 3);
        assert!(matches!(&e.body[2].cmd, Cmd::Choice { options, .. } if options[1] == ("No, gracias".to_string(), "salir".to_string())));
        assert!(matches!(&e.body[8].cmd, Cmd::Take { n: 2, otherwise: Some(l), .. } if l == "salir"));
        assert!(matches!(&e.body[9].cmd, Cmd::Take { n: 1, otherwise: Some(_), .. }));
        assert!(matches!(&e.body[10].cmd, Cmd::Game { name, args } if name == "play" && args.len() == 3 && args[1].quoted));
    }
    #[test]
    fn ida_y_vuelta_canonica() {
        let s1 = Script::parse(SRC).unwrap();
        let t1 = s1.to_string();
        let s2 = Script::parse(&t1).unwrap();
        for (a, b) in s1.events.iter().zip(&s2.events) {
            assert_eq!((&a.name, &a.whens, &a.guards, &a.body, &a.labels), (&b.name, &b.whens, &b.guards, &b.body, &b.labels));
        }
        assert_eq!(s1.events.len(), s2.events.len());
        assert_eq!(s1.defines.iter().map(|d| (&d.key, &d.value)).collect::<Vec<_>>(), s2.defines.iter().map(|d| (&d.key, &d.value)).collect::<Vec<_>>());
        assert_eq!(s2.to_string(), t1);
        assert!(t1.contains("choice \"¿Entrar?\" si=entrar \"No, gracias\"=salir"));
        assert!(t1.contains("take llave 2 else salir") && t1.contains("take llave 1 else salir"));
        assert!(t1.contains("when enter \"mapa con espacios.dmap\""));
    }
    #[test]
    fn errores_con_linea() {
        let e = |s: &str| Script::parse(s).unwrap_err();
        assert_eq!(e("event a\n  say\n").line, 2);
        assert_eq!(e("say \"x\"").line, 1);
        assert_eq!(e("event a\nevent a").line, 2);
        assert_eq!(e("event a\n label x\n\n label x").line, 4);
        assert_eq!(e("event a\n say \"abierta").line, 2);
        assert_eq!(e("event a\n  wait mucho").line, 2);
        assert_eq!(e("event a\n  give").line, 2);
        assert_eq!(e("event a\n  take x else").line, 2);
        assert_eq!(e("event a\n  take x 2 else a b").line, 2);
        assert_eq!(e("event a\n  give x else a").line, 2);
        assert_eq!(e("event a\n  take x 2 3").line, 2);
        assert_eq!(e("event a\n  choice \"p\"").line, 2);
        assert_eq!(e("event a\n  choice \"p\" suelto").line, 2);
        assert_eq!(e("event a\n  say \"x\"\n  if flag a").line, 3);
        assert_eq!(e("event a\n  say \"x\"\n  when trigger t").line, 3);
        assert_eq!(e("event a\n  goto b if (flag").line, 2);
        assert_eq!(e("event a\n  set item x 1").line, 2);
        assert_eq!(e("event a\nend\ndefine flag x true").line, 3);
        assert!(e("event a\n  set x").to_string().starts_with("línea 2:"));
    }
    #[test]
    fn define_aplica_al_store() {
        let s = Script::parse(SRC).unwrap();
        let mut st = state::Store::new();
        s.apply_defines(&mut st).unwrap();
        assert_eq!(st.get_bool("flags.intro_hecha"), Some(false));
        assert_eq!(st.get_int("oro"), Some(10));
    }
}
