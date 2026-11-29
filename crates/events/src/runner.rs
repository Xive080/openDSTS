//! Ejecutor de eventos: máquina de estados que avanza por pasos sin bloquear.
//!
//! `Runner::tick(dt, script, ctx)` ejecuta comandos hasta que algo cede el control
//! (una espera, un diálogo, una elección o un comando del juego) y devuelve las
//! [`Request`]s para el anfitrión. Las esperas corren con `dt`; diálogos, elecciones y
//! comandos se reanudan con `Runner::answer(script, id, Answer)`. Cada tick ejecuta como
//! mucho `max_steps` comandos: si se supera (bucle sin espera) el evento se aborta con
//! `Request::Failed`.
//!
//! Los eventos entran por `fire` (disparadores `when` con sus guardas), `react`
//! (vacía `Store::drain_changes` e `Inventory::drain_changes` y dispara `when change`;
//! los objetos se llaman `item.ID`) o `start`. Se ejecuta un evento a la vez; los demás
//! esperan en una cola. `call` apila, `goto` a un evento sustituye al actual y `end`
//! (o llegar al final) vuelve o termina.
//!
//! El estado de ejecución se serializa con `state::Persist` (`save_text`/`load_text`):
//! pila de marcos, solicitud pendiente, espera restante y cola. Tras cargar, la
//! solicitud pendiente se vuelve a emitir en el siguiente tick (la interfaz se perdió).
//! Los datos del guion no se guardan: el estado apunta a `(evento, índice)`.
use crate::script::{Cmd, Event, Instr, Script, WhenKind};
use state::{Inventory, Persist, Store, Value};
use std::collections::VecDeque;

/// Estado del juego que los eventos leen y modifican.
pub struct Ctx<'a> {
    pub store: &'a mut Store,
    pub inv: &'a mut Inventory,
}

/// Solicitud del ejecutor al anfitrión.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Empieza un evento.
    Begin { event: String },
    /// Termina el evento (también tras un fallo).
    End { event: String },
    /// Mostrar un diálogo; responder `Answer::Done` con ese `id`.
    Say { id: u64, who: String, text: String },
    /// Mostrar opciones; responder `Answer::Choice(índice)`.
    Choice { id: u64, prompt: String, options: Vec<String> },
    /// Comando del juego; responder `Answer::Done` cuando acabe.
    Command { id: u64, name: String, args: Vec<String> },
    /// El evento falló y se abortó.
    Failed { event: String, line: usize, msg: String },
}
/// Respuesta del anfitrión a una solicitud pendiente.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Done,
    Choice(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Frame {
    pub event: String,
    pub pc: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pending {
    None,
    Wait(f64),
    Say(u64),
    Choice(u64),
    Command(u64),
}

/// El ejecutor.
#[derive(Clone, Debug)]
pub struct Runner {
    pub(crate) stack: Vec<Frame>,
    pub(crate) pending: Pending,
    resend: bool,
    pub(crate) queue: VecDeque<String>,
    next_id: u64,
    root: String,
    /// Comandos máximos por tick (por defecto 1000).
    pub max_steps: usize,
    /// Profundidad máxima de `call` (por defecto 32).
    pub max_depth: usize,
}
impl Default for Runner {
    fn default() -> Self {
        Runner { stack: vec![], pending: Pending::None, resend: false, queue: VecDeque::new(), next_id: 1, root: String::new(), max_steps: 1000, max_depth: 32 }
    }
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Int(n) => Some(*n as f64),
        Value::Float(x) => Some(*x),
        _ => None,
    }
}

impl Runner {
    pub fn new() -> Runner { Runner::default() }
    /// Sin evento en curso ni en cola.
    pub fn is_idle(&self) -> bool { self.stack.is_empty() && self.queue.is_empty() }
    /// Evento en curso (el de arriba de la pila).
    pub fn current(&self) -> Option<&str> { self.stack.last().map(|f| f.event.as_str()) }
    pub fn queued(&self) -> Vec<&str> { self.queue.iter().map(|s| s.as_str()).collect() }
    /// Descarta todo lo en curso y la cola.
    pub fn abort(&mut self) {
        self.stack.clear();
        self.queue.clear();
        self.pending = Pending::None;
        self.resend = false;
    }
    /// Pone un evento en cola sin mirar sus disparadores ni guardas.
    pub fn start(&mut self, event: &str) {
        if !self.queue.iter().any(|q| q == event) {
            self.queue.push_back(event.to_string());
        }
    }
    /// Dispara los eventos cuyo `when` coincide y cuyas guardas se cumplen. Devuelve sus nombres.
    pub fn fire(&mut self, script: &Script, kind: WhenKind, name: &str, store: &Store, inv: &Inventory) -> Vec<String> {
        let mut v = Vec::new();
        for e in &script.events {
            if e.whens.iter().any(|w| w.matches(kind, name)) && e.guards.iter().all(|g| g.eval(store, inv)) {
                self.start(&e.name);
                v.push(e.name.clone());
            }
        }
        v
    }
    /// Reacciona a los cambios anotados: vacía `Store::drain_changes` e `Inventory::drain_changes`
    /// y dispara `when change`. Devuelve cuántos eventos se pusieron en cola.
    pub fn react(&mut self, script: &Script, store: &mut Store, inv: &mut Inventory) -> usize {
        let mut keys: Vec<String> = store.drain_changes().into_iter().map(|c| c.key).collect();
        keys.extend(inv.drain_changes().into_iter().map(|c| format!("item.{}", c.id)));
        self.react_keys(script, &keys, store, inv)
    }
    /// Como `react` pero con las claves ya extraídas (el llamante vació antes las colas de cambios, p. ej. para
    /// avisar a la interfaz): dispara `when change` por cada clave (`item.ID` para el inventario).
    pub fn react_keys(&mut self, script: &Script, keys: &[String], store: &Store, inv: &Inventory) -> usize {
        keys.iter().map(|k| self.fire(script, WhenKind::Change, k, store, inv).len()).sum()
    }

    fn event<'a>(&self, script: &'a Script, f: &Frame) -> Option<&'a Event> { script.event(&f.event) }
    fn instr<'a>(&self, script: &'a Script) -> Option<&'a Instr> {
        let f = self.stack.last()?;
        self.event(script, f)?.body.get(f.pc)
    }
    fn request_at(&self, script: &Script) -> Option<Request> {
        let ins = self.instr(script)?;
        match (&self.pending, &ins.cmd) {
            (Pending::Say(id), Cmd::Say { who, text }) => Some(Request::Say { id: *id, who: who.clone(), text: text.clone() }),
            (Pending::Choice(id), Cmd::Choice { prompt, options }) => {
                Some(Request::Choice { id: *id, prompt: prompt.clone(), options: options.iter().map(|o| o.0.clone()).collect() })
            }
            (Pending::Command(id), Cmd::Game { name, args }) => {
                Some(Request::Command { id: *id, name: name.clone(), args: args.iter().map(|a| a.text.clone()).collect() })
            }
            _ => None,
        }
    }
    fn fail(&mut self, out: &mut Vec<Request>, line: usize, msg: String) {
        let event = self.current().unwrap_or("").to_string();
        out.push(Request::Failed { event, line, msg });
        self.stack.clear();
        self.pending = Pending::None;
        self.resend = false;
        out.push(Request::End { event: std::mem::take(&mut self.root) });
    }
    fn advance(&mut self) {
        if let Some(f) = self.stack.last_mut() {
            f.pc += 1;
        }
    }
    /// Salta a una etiqueta del evento actual o, si no existe, al inicio de un evento.
    fn jump(&mut self, script: &Script, ev: &Event, target: &str, what: &str) -> Result<(), String> {
        let f = self.stack.last_mut().ok_or("no hay evento en curso")?;
        if let Some(&p) = ev.labels.get(target) {
            f.pc = p;
        } else if script.event(target).is_some() {
            f.event = target.to_string();
            f.pc = 0;
        } else {
            return Err(format!("{what} a '{target}': ni etiqueta ni evento"));
        }
        Ok(())
    }
    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id - 1
    }

    /// Responde a la solicitud pendiente `id`.
    pub fn answer(&mut self, script: &Script, id: u64, a: Answer) -> Result<(), String> {
        let ok_id = matches!(self.pending, Pending::Say(i) | Pending::Choice(i) | Pending::Command(i) if i == id);
        if !ok_id {
            return Err(format!("no hay solicitud pendiente con id {id}"));
        }
        match (&self.pending, a) {
            (Pending::Say(_) | Pending::Command(_), Answer::Done) => {}
            (Pending::Choice(_), Answer::Choice(i)) => {
                let Some(Cmd::Choice { options, .. }) = self.instr(script).map(|x| &x.cmd) else { return Err("el guion ya no coincide con el estado".into()) };
                let (_, label) = options.get(i).ok_or_else(|| format!("opción {i} fuera de rango ({} opciones)", options.len()))?;
                let f = self.stack.last_mut().ok_or("no hay evento en curso")?;
                let pc = script.event(&f.event).and_then(|e| e.labels.get(label)).copied().ok_or_else(|| format!("etiqueta inexistente: {label}"))?;
                f.pc = pc;
                self.pending = Pending::None;
                return Ok(());
            }
            (Pending::Choice(_), Answer::Done) => return Err("una elección necesita Answer::Choice".into()),
            (_, Answer::Choice(_)) => return Err("solo las elecciones admiten Answer::Choice".into()),
            _ => return Err("respuesta no válida para la solicitud pendiente".into()),
        }
        self.pending = Pending::None;
        self.advance();
        Ok(())
    }

    /// Pila de llamadas, de la más externa a la actual: `(evento, contador de programa)`.
    /// El contador es el índice en `Event::body` de la instrucción que se ejecuta (o está pendiente de respuesta).
    pub fn call_stack(&self) -> Vec<(&str, usize)> { self.stack.iter().map(|f| (f.event.as_str(), f.pc)).collect() }
    /// Evento y contador de programa actuales (cima de la pila), si hay evento en curso.
    pub fn pc(&self) -> Option<(&str, usize)> { self.stack.last().map(|f| (f.event.as_str(), f.pc)) }
    /// Línea de origen de la instrucción actual (0 si no hay o el guion ya no coincide).
    pub fn current_line(&self, script: &Script) -> usize { self.instr(script).map_or(0, |i| i.line) }
    /// ¿Espera la respuesta del anfitrión (diálogo, elección o comando)?
    pub fn awaiting_answer(&self) -> bool { matches!(self.pending, Pending::Say(_) | Pending::Choice(_) | Pending::Command(_)) }
    /// Segundos que le quedan a una espera en curso.
    pub fn wait_remaining(&self) -> Option<f64> {
        match self.pending {
            Pending::Wait(r) => Some(r),
            _ => None,
        }
    }

    /// Un paso de depuración: ejecuta **una** instrucción con el ejecutor real (sin avanzar el tiempo).
    /// Si hay una espera en curso, la da por cumplida (ese es el paso); si espera una respuesta,
    /// solo reemite la solicitud tras cargar un guardado. Arrancar un evento de la cola emite
    /// `Request::Begin` y ejecuta su primera instrucción; pasar del final de un evento emite `End`.
    pub fn step(&mut self, script: &Script, ctx: &mut Ctx) -> Vec<Request> {
        if let Pending::Wait(_) = self.pending {
            self.pending = Pending::None;
            self.advance();
            return Vec::new();
        }
        self.run(0.0, script, ctx, Some(1))
    }

    /// Avanza `dt` segundos y devuelve las solicitudes nuevas.
    pub fn tick(&mut self, dt: f64, script: &Script, ctx: &mut Ctx) -> Vec<Request> { self.run(dt, script, ctx, None) }

    fn run(&mut self, dt: f64, script: &Script, ctx: &mut Ctx, limit: Option<usize>) -> Vec<Request> {
        let mut out = Vec::new();
        let mut executed = 0usize;
        match self.pending.clone() {
            Pending::Wait(r) => {
                let r = r - dt;
                if r > 0.0 {
                    self.pending = Pending::Wait(r);
                    return out;
                }
                self.pending = Pending::None;
                self.advance();
            }
            Pending::None => {}
            _ => {
                if self.resend {
                    self.resend = false;
                    match self.request_at(script) {
                        Some(r) => out.push(r),
                        None => self.fail(&mut out, 0, "el estado guardado no coincide con el guion".into()),
                    }
                }
                return out;
            }
        }
        let mut steps = 0usize;
        loop {
            if self.stack.is_empty() {
                let Some(name) = self.queue.pop_front() else { break };
                if script.event(&name).is_none() {
                    out.push(Request::Failed { event: name, line: 0, msg: "evento inexistente".into() });
                    continue;
                }
                self.root = name.clone();
                self.stack.push(Frame { event: name.clone(), pc: 0 });
                out.push(Request::Begin { event: name });
            }
            steps += 1;
            if steps > self.max_steps {
                let line = self.instr(script).map_or(0, |i| i.line);
                self.fail(&mut out, line, format!("más de {} pasos en un tick: bucle sin espera", self.max_steps));
                steps = 0;
                continue;
            }
            let Some(f) = self.stack.last() else {
                self.fail(&mut out, 0, "pila de ejecución vacía".into());
                continue;
            };
            let Some(ev) = self.event(script, f) else {
                let m = format!("evento inexistente: {}", f.event);
                self.fail(&mut out, 0, m);
                continue;
            };
            let Some(ins) = ev.body.get(f.pc) else {
                self.pop(&mut out);
                continue;
            };
            let line = ins.line;
            match self.exec(script, ev, ins, ctx, &mut out) {
                Ok(true) => break,
                Ok(false) => {}
                Err(m) => self.fail(&mut out, line, m),
            }
            executed += 1;
            if limit.is_some_and(|l| executed >= l) {
                break;
            }
        }
        out
    }
    fn pop(&mut self, out: &mut Vec<Request>) {
        self.stack.pop();
        if self.stack.is_empty() {
            out.push(Request::End { event: std::mem::take(&mut self.root) });
        }
    }
    /// Ejecuta una instrucción. `Ok(true)` = cede el control hasta el próximo tick/respuesta.
    fn exec(&mut self, script: &Script, ev: &Event, ins: &Instr, ctx: &mut Ctx, out: &mut Vec<Request>) -> Result<bool, String> {
        let truth = |c: &Option<crate::Cond>, ctx: &Ctx| c.as_ref().map_or(true, |c| c.eval(ctx.store, ctx.inv));
        match &ins.cmd {
            Cmd::Label(_) => self.advance(),
            Cmd::Say { .. } | Cmd::Choice { .. } | Cmd::Game { .. } => {
                let id = self.new_id();
                self.pending = match &ins.cmd {
                    Cmd::Say { .. } => Pending::Say(id),
                    Cmd::Choice { .. } => Pending::Choice(id),
                    _ => Pending::Command(id),
                };
                out.push(self.request_at(script).ok_or("solicitud no construible")?);
                return Ok(true);
            }
            Cmd::Wait(s) => {
                self.pending = Pending::Wait(*s);
                return Ok(true);
            }
            Cmd::Set { key, val } => {
                let v = val.value(ctx.store, ctx.inv).ok_or_else(|| format!("{val} no tiene valor"))?;
                ctx.store.set(key, v).map_err(|e| e.to_string())?;
                self.advance();
            }
            Cmd::Add { key, val } => {
                let d = val.value(ctx.store, ctx.inv).ok_or_else(|| format!("{val} no tiene valor"))?;
                match (&d, ctx.store.get(key)) {
                    (Value::Int(n), None | Some(Value::Int(_))) => {
                        ctx.store.add_int(key, *n).map_err(|e| e.to_string())?;
                    }
                    _ => {
                        let cur = ctx.store.get(key).and_then(num).unwrap_or(0.0);
                        let d = num(&d).ok_or("add necesita un número")?;
                        ctx.store.set(key, Value::Float(cur + d)).map_err(|e| e.to_string())?;
                    }
                }
                self.advance();
            }
            Cmd::Give { item, n } => {
                ctx.inv.add(item, *n).map_err(|e| e.to_string())?;
                self.advance();
            }
            Cmd::Take { item, n, otherwise } => match otherwise {
                Some(target) if !ctx.inv.has(item, *n) => self.jump(script, ev, target, "take ... else")?,
                _ => {
                    ctx.inv.remove(item, *n);
                    self.advance();
                }
            },
            Cmd::Goto { target, cond } => {
                if truth(cond, ctx) {
                    self.jump(script, ev, target, "goto")?;
                } else {
                    self.advance();
                }
            }
            Cmd::Call { event, cond } => {
                self.advance();
                if truth(cond, ctx) {
                    if script.event(event).is_none() {
                        return Err(format!("call a un evento inexistente: {event}"));
                    }
                    if self.stack.len() >= self.max_depth {
                        return Err(format!("pila de 'call' desbordada ({} niveles)", self.max_depth));
                    }
                    self.stack.push(Frame { event: event.clone(), pc: 0 });
                }
            }
            Cmd::End { cond } => {
                if truth(cond, ctx) {
                    self.pop(out);
                } else {
                    self.advance();
                }
            }
        }
        Ok(false)
    }
}

impl Persist for Runner {
    fn save_text(&self) -> String {
        let mut s = format!("runner 1\nroot {}\nnext_id {}\n", if self.root.is_empty() { "-" } else { &self.root }, self.next_id);
        for f in &self.stack {
            s += &format!("frame {} {}\n", f.event, f.pc);
        }
        match &self.pending {
            Pending::None => {}
            Pending::Wait(r) => s += &format!("pending wait {r:?}\n"),
            Pending::Say(i) => s += &format!("pending say {i}\n"),
            Pending::Choice(i) => s += &format!("pending choice {i}\n"),
            Pending::Command(i) => s += &format!("pending command {i}\n"),
        }
        for q in &self.queue {
            s += &format!("queue {q}\n");
        }
        s
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        let mut n = Runner { max_steps: self.max_steps, max_depth: self.max_depth, ..Runner::default() };
        let mut seen_header = false;
        for (i, l) in text.lines().enumerate() {
            let w: Vec<&str> = l.split_whitespace().collect();
            let e = |m: &str| format!("línea {}: {m}", i + 1);
            match w.as_slice() {
                [] => {}
                ["runner", "1"] => seen_header = true,
                ["runner", v] => return Err(e(&format!("versión no soportada: {v}"))),
                ["root", r] => n.root = if *r == "-" { String::new() } else { r.to_string() },
                ["next_id", v] => n.next_id = v.parse().map_err(|_| e("next_id no válido"))?,
                ["frame", ev, pc] => n.stack.push(Frame { event: ev.to_string(), pc: pc.parse().map_err(|_| e("pc no válido"))? }),
                ["pending", k, v] => {
                    let id = || v.parse::<u64>().map_err(|_| e("id no válido"));
                    n.pending = match *k {
                        "wait" => Pending::Wait(v.parse().map_err(|_| e("espera no válida"))?),
                        "say" => Pending::Say(id()?),
                        "choice" => Pending::Choice(id()?),
                        "command" => Pending::Command(id()?),
                        _ => return Err(e("pendiente desconocido")),
                    }
                }
                ["queue", q] => n.queue.push_back(q.to_string()),
                _ => return Err(e("línea no reconocida")),
            }
        }
        if !seen_header {
            return Err("falta la cabecera 'runner 1'".into());
        }
        if n.pending != Pending::None && n.stack.is_empty() {
            return Err("solicitud pendiente sin evento en curso".into());
        }
        n.resend = matches!(n.pending, Pending::Say(_) | Pending::Choice(_) | Pending::Command(_));
        *self = n;
        Ok(())
    }
}
