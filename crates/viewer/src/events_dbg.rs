//! Depurador de guiones: ejecuta un evento instrucción a instrucción sobre un `state::Store` e `Inventory`.
//!
//! `events::Runner` solo cede el control en `say`/`choice`/comandos/`wait` y no expone su puntero, así que no sirve
//! para pasos sueltos ni puntos de interrupción. [`Dbg`] reimplementa la semántica de `Runner::exec` (mismos saltos,
//! mismas condiciones, mismo `add`/`take ... else`, mismos límites de profundidad) y la prueba de equivalencia de
//! este módulo la compara con `Runner` + `TestHost` sobre guiones sintéticos.
//!
//! Anfitrión de depuración: `say` y `choice` quedan **pendientes** hasta que el usuario responde ([`Dbg::answer`]);
//! los comandos del juego se **registran** y se dan por hechos; `wait` se registra y no consume tiempo.
//! El registro usa el mismo formato que `events::TestHost` (`say Quien: texto`, `cmd nombre args`...).
use events::{Cmd, Ctx, Script};
use state::Value;
use std::collections::VecDeque;

/// Qué espera el depurador.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Sin evento en curso ni en cola.
    Idle,
    /// Listo para ejecutar la instrucción apuntada.
    Ready,
    /// `say` mostrado, esperando confirmación.
    WaitSay { who: String, text: String },
    /// `choice` mostrado, esperando elección (`sel` es la opción resaltada).
    WaitChoice { prompt: String, options: Vec<String>, sel: usize },
    /// Un evento acabó y no queda nada más.
    Finished,
    /// El evento falló y se abortó.
    Failed(String),
}

/// Por qué se detuvo una ejecución con [`Dbg::run`].
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    Breakpoint(usize),
    Pending,
    Finished,
    Failed(String),
    /// Se agotó el límite de pasos (posible bucle).
    Limit,
}

/// El depurador.
#[derive(Clone, Debug)]
pub struct Dbg {
    /// Pila de ejecución `(evento, pc)`; el último es el marco activo.
    pub stack: Vec<(String, usize)>,
    /// Eventos pendientes de empezar.
    pub queue: VecDeque<String>,
    pub state: State,
    /// Registro de solicitudes y sucesos (formato de `TestHost`).
    pub log: Vec<String>,
    /// Instrucciones ejecutadas en total.
    pub steps: usize,
    pub max_depth: usize,
}
impl Default for Dbg {
    fn default() -> Self {
        Dbg { stack: Vec::new(), queue: VecDeque::new(), state: State::Idle, log: Vec::new(), steps: 0, max_depth: 32 }
    }
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Int(n) => Some(*n as f64),
        Value::Float(x) => Some(*x),
        _ => None,
    }
}

impl Dbg {
    pub fn new() -> Dbg {
        Dbg::default()
    }
    /// Pone un evento en cola (sin repetir los ya en cola) y, si estaba parado, lo prepara.
    pub fn enqueue(&mut self, ev: &str) {
        if !self.queue.iter().any(|q| q == ev) {
            self.queue.push_back(ev.to_string());
        }
        if matches!(self.state, State::Idle | State::Finished | State::Failed(_)) {
            self.state = State::Ready;
        }
    }
    /// Descarta todo.
    pub fn abort(&mut self) {
        self.stack.clear();
        self.queue.clear();
        self.state = State::Idle;
    }
    /// ¿Hay algo que ejecutar o esperando respuesta?
    pub fn active(&self) -> bool {
        !self.stack.is_empty() || !self.queue.is_empty()
    }
    /// Línea del guion que se ejecutará a continuación (o la `say`/`choice` pendiente).
    pub fn pointer(&self, sc: &Script) -> Option<(String, usize)> {
        let (ev, pc) = self.stack.last()?;
        let e = sc.event(ev)?;
        e.body.get(*pc).map(|i| (ev.clone(), i.line))
    }
    /// Pila de `call` como `(evento, línea)`, del marco más profundo al activo.
    pub fn frames(&self, sc: &Script) -> Vec<(String, usize)> {
        self.stack.iter().map(|(ev, pc)| (ev.clone(), sc.event(ev).and_then(|e| e.body.get(*pc)).map_or(0, |i| i.line))).collect()
    }

    fn fail(&mut self, ev: &str, line: usize, msg: String) {
        self.log.push(format!("failed {ev}@{line}: {msg}"));
        self.log.push(format!("end {ev}"));
        self.stack.clear();
        self.state = State::Failed(format!("línea {line}: {msg}"));
    }
    fn jump(&mut self, sc: &Script, target: &str, what: &str) -> Result<(), String> {
        let (ev, pc) = self.stack.last_mut().ok_or("no hay evento en curso")?;
        let e = sc.event(ev).ok_or("evento inexistente")?;
        if let Some(&p) = e.labels.get(target) {
            *pc = p;
        } else if sc.event(target).is_some() {
            *ev = target.to_string();
            *pc = 0;
        } else {
            return Err(format!("{what} a '{target}': ni etiqueta ni evento"));
        }
        Ok(())
    }
    fn advance(&mut self) {
        if let Some(f) = self.stack.last_mut() {
            f.1 += 1;
        }
    }
    fn pop(&mut self, root: &str) {
        self.stack.pop();
        if self.stack.is_empty() {
            self.log.push(format!("end {root}"));
        }
    }

    /// Ejecuta una instrucción. Con una solicitud pendiente no hace nada (usa [`Dbg::answer`]).
    pub fn step(&mut self, sc: &Script, ctx: &mut Ctx) {
        if matches!(self.state, State::WaitSay { .. } | State::WaitChoice { .. }) {
            return;
        }
        if self.stack.is_empty() {
            let Some(name) = self.queue.pop_front() else {
                if self.state == State::Ready {
                    self.state = State::Finished;
                }
                return;
            };
            if sc.event(&name).is_none() {
                self.log.push(format!("failed {name}@0: evento inexistente"));
                self.state = State::Failed(format!("evento inexistente: {name}"));
                return;
            }
            self.log.push(format!("begin {name}"));
            self.stack.push((name, 0));
            self.state = State::Ready;
            return;
        }
        let root = self.stack[0].0.clone();
        let (evname, pc) = self.stack.last().cloned().unwrap();
        let Some(ev) = sc.event(&evname) else {
            self.fail(&root, 0, format!("evento inexistente: {evname}"));
            return;
        };
        let Some(ins) = ev.body.get(pc) else {
            self.pop(&root);
            self.after_pop();
            return;
        };
        self.steps += 1;
        let line = ins.line;
        let truth = |c: &Option<events::Cond>, ctx: &Ctx| c.as_ref().map_or(true, |c| c.eval(ctx.store, ctx.inv));
        let r: Result<(), String> = (|| {
            match &ins.cmd {
                Cmd::Label(_) => self.advance(),
                Cmd::Say { who, text } => {
                    self.log.push(format!("say {who}: {text}"));
                    self.state = State::WaitSay { who: who.clone(), text: text.clone() };
                }
                Cmd::Choice { prompt, options } => {
                    let opts: Vec<String> = options.iter().map(|o| o.0.clone()).collect();
                    self.log.push(format!("choice {prompt} [{}]", opts.join("|")));
                    self.state = State::WaitChoice { prompt: prompt.clone(), options: opts, sel: 0 };
                }
                Cmd::Game { name, args } => {
                    let a: Vec<String> = args.iter().map(|a| a.text.clone()).collect();
                    self.log.push(format!("cmd {name} {}", a.join(" ")).trim_end().to_string());
                    self.advance();
                }
                Cmd::Wait(s) => {
                    self.log.push(format!("wait {s} (sin consumir tiempo)"));
                    self.advance();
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
                    Some(t) if !ctx.inv.has(item, *n) => self.jump(sc, t, "take ... else")?,
                    _ => {
                        ctx.inv.remove(item, *n);
                        self.advance();
                    }
                },
                Cmd::Goto { target, cond } => {
                    if truth(cond, ctx) {
                        self.jump(sc, target, "goto")?;
                    } else {
                        self.advance();
                    }
                }
                Cmd::Call { event, cond } => {
                    self.advance();
                    if truth(cond, ctx) {
                        if sc.event(event).is_none() {
                            return Err(format!("call a un evento inexistente: {event}"));
                        }
                        if self.stack.len() >= self.max_depth {
                            return Err(format!("pila de 'call' desbordada ({} niveles)", self.max_depth));
                        }
                        self.stack.push((event.clone(), 0));
                    }
                }
                Cmd::End { cond } => {
                    if truth(cond, ctx) {
                        self.pop(&root);
                        self.after_pop();
                    } else {
                        self.advance();
                    }
                }
            }
            Ok(())
        })();
        if let Err(m) = r {
            self.fail(&root, line, m);
        }
    }
    fn after_pop(&mut self) {
        if self.stack.is_empty() && self.queue.is_empty() {
            self.state = State::Finished;
        }
    }

    /// Mueve la opción resaltada de una elección pendiente.
    pub fn select(&mut self, delta: i32) {
        if let State::WaitChoice { options, sel, .. } = &mut self.state {
            let n = options.len() as i32;
            *sel = ((*sel as i32 + delta).rem_euclid(n.max(1))) as usize;
        }
    }
    /// Responde a la solicitud pendiente: `say` se confirma; en un `choice` se toma la opción resaltada o `pick`.
    pub fn answer(&mut self, sc: &Script, pick: Option<usize>) -> Result<(), String> {
        match self.state.clone() {
            State::WaitSay { .. } => {
                self.state = State::Ready;
                self.advance();
                Ok(())
            }
            State::WaitChoice { options, sel, .. } => {
                let i = pick.unwrap_or(sel);
                let (ev, pc) = self.stack.last_mut().ok_or("no hay evento en curso")?;
                let e = sc.event(ev).ok_or("evento inexistente")?;
                let Some(Cmd::Choice { options: o, .. }) = e.body.get(*pc).map(|x| &x.cmd) else { return Err("el guion ya no coincide".into()) };
                let (_, label) = o.get(i).ok_or_else(|| format!("opción {i} fuera de rango ({} opciones)", options.len()))?;
                *pc = *e.labels.get(label).ok_or_else(|| format!("etiqueta inexistente: {label}"))?;
                self.state = State::Ready;
                Ok(())
            }
            _ => Err("no hay solicitud pendiente".into()),
        }
    }

    /// Ejecuta hasta un punto de interrupción (línea en `bps`, comprobado ANTES de ejecutar la instrucción, salvo en la
    /// primera), una solicitud pendiente, el final, un fallo o `limit` pasos.
    pub fn run(&mut self, sc: &Script, ctx: &mut Ctx, bps: &[usize], limit: usize) -> Stop {
        for _ in 0..limit {
            match &self.state {
                State::WaitSay { .. } | State::WaitChoice { .. } => return Stop::Pending,
                State::Failed(m) => return Stop::Failed(m.clone()),
                State::Finished | State::Idle => return Stop::Finished,
                State::Ready => {}
            }
            self.step(sc, ctx);
            if let Some((_, line)) = self.pointer(sc) {
                if bps.contains(&line) && !matches!(self.state, State::WaitSay { .. } | State::WaitChoice { .. }) {
                    return Stop::Breakpoint(line);
                }
            }
        }
        Stop::Limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use events::{drive, Runner, TestHost};
    use state::{Inventory, Store};

    const SRC: &str = "define var vida 3\ndefine var monedas 0\ndefine flag visto false\n\
event a\n  when enter m\n  say \"Ana\" \"Hola\"\n  choice \"Que?\" x=x y=y\n  label x\n  give moneda 2\n  add monedas 4\n  goto fin\n  label y\n  take llave 1 else sin\n  label sin\n  call b\n  label fin\n  set visto true\n  zumbido fuerte 2\n  wait 1\n  end if monedas >= 4\n  say \"\" \"no llega\"\n\
event b\n  say \"Bea\" \"Desde b\"\n  add vida -1\n  goto b2 if vida > 1\n  end\n  label b2\n  zumbido otra\n";

    fn script() -> Script {
        Script::parse(SRC).unwrap()
    }

    fn real(sc: &Script, pick: usize) -> (Vec<String>, Store, Inventory) {
        let (mut st, mut inv) = (Store::new(), Inventory::new());
        sc.apply_defines(&mut st).unwrap();
        let mut h = TestHost::new();
        h.choices.push_back(pick);
        let mut r = Runner::new();
        r.start("a");
        let mut ctx = Ctx { store: &mut st, inv: &mut inv };
        drive(&mut r, sc, &mut ctx, &mut h, 0.0).unwrap();
        // los say quedan resueltos (TestHost responde Done sin manual_say) y el wait avanza con dt
        drive(&mut r, sc, &mut ctx, &mut h, 2.0).unwrap();
        (h.log, st, inv)
    }
    fn mine(sc: &Script, pick: usize) -> (Vec<String>, Store, Inventory) {
        let (mut st, mut inv) = (Store::new(), Inventory::new());
        sc.apply_defines(&mut st).unwrap();
        let mut d = Dbg::new();
        d.enqueue("a");
        let mut ctx = Ctx { store: &mut st, inv: &mut inv };
        for _ in 0..50 {
            match d.run(sc, &mut ctx, &[], 1000) {
                Stop::Pending => {
                    if matches!(d.state, State::WaitChoice { .. }) {
                        d.answer(sc, Some(pick)).unwrap();
                    } else {
                        d.answer(sc, None).unwrap();
                    }
                }
                _ => break,
            }
        }
        let log: Vec<String> = d.log.iter().filter(|l| !l.starts_with("wait ")).cloned().collect();
        (log, st, inv)
    }

    #[test]
    fn equivale_al_runner_real() {
        let sc = script();
        for pick in [0, 1] {
            let (l1, s1, i1) = real(&sc, pick);
            let (l2, s2, i2) = mine(&sc, pick);
            assert_eq!(l1, l2, "registro distinto con opción {pick}");
            assert_eq!(s1.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<Vec<_>>(), s2.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<Vec<_>>());
            assert_eq!(i1.iter().collect::<Vec<_>>(), i2.iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn puntos_de_interrupcion_y_pasos() {
        let sc = script();
        let (mut st, mut inv) = (Store::new(), Inventory::new());
        sc.apply_defines(&mut st).unwrap();
        let mut ctx = Ctx { store: &mut st, inv: &mut inv };
        let mut d = Dbg::new();
        d.enqueue("a");
        let line_add = sc.event("a").unwrap().body.iter().find(|i| matches!(i.cmd, Cmd::Add { .. })).unwrap().line;
        // hasta el say (pendiente)
        assert_eq!(d.run(&sc, &mut ctx, &[line_add], 100), Stop::Pending);
        d.answer(&sc, None).unwrap();
        assert_eq!(d.run(&sc, &mut ctx, &[line_add], 100), Stop::Pending); // choice
        d.answer(&sc, Some(0)).unwrap();
        // el punto de interrupción para ANTES del add: monedas sigue en 0 y el puntero está en esa línea
        assert_eq!(d.run(&sc, &mut ctx, &[line_add], 100), Stop::Breakpoint(line_add));
        assert_eq!(d.pointer(&sc).unwrap().1, line_add);
        assert_eq!(ctx.inv.count("moneda"), 2);
        assert_eq!(ctx.store.get_int("monedas"), Some(0));
        d.step(&sc, &mut ctx);
        assert_eq!(ctx.store.get_int("monedas"), Some(4));
        // el resto corre hasta el final: `end if monedas >= 4` cierra el evento
        assert_eq!(d.run(&sc, &mut ctx, &[], 100), Stop::Finished);
        assert!(d.log.iter().any(|l| l == "cmd zumbido fuerte 2"));
        assert_eq!(d.log.last().unwrap(), "end a");
    }

    #[test]
    fn pila_de_call_y_cola() {
        let sc = script();
        let (mut st, mut inv) = (Store::new(), Inventory::new());
        sc.apply_defines(&mut st).unwrap();
        let mut ctx = Ctx { store: &mut st, inv: &mut inv };
        let mut d = Dbg::new();
        d.enqueue("a");
        d.enqueue("b");
        d.enqueue("b"); // sin duplicados
        assert_eq!(d.queue.len(), 2);
        d.run(&sc, &mut ctx, &[], 100);
        d.answer(&sc, None).unwrap();
        d.run(&sc, &mut ctx, &[], 100);
        d.answer(&sc, Some(1)).unwrap(); // y: take sin llave -> sin, call b
        assert_eq!(d.run(&sc, &mut ctx, &[], 100), Stop::Pending);
        let f = d.frames(&sc);
        assert_eq!(f.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["a", "b"], "{f:?}");
    }

    #[test]
    fn fallo_y_bucle_sin_espera() {
        let sc = Script::parse("event l\n  label x\n  goto x\nevent r\n  goto nada\n").unwrap();
        let (mut st, mut inv) = (Store::new(), Inventory::new());
        let mut ctx = Ctx { store: &mut st, inv: &mut inv };
        let mut d = Dbg::new();
        d.enqueue("l");
        assert_eq!(d.run(&sc, &mut ctx, &[], 500), Stop::Limit);
        d.abort();
        d.enqueue("r");
        assert!(matches!(d.run(&sc, &mut ctx, &[], 50), Stop::Failed(m) if m.contains("nada")));
        assert!(d.stack.is_empty());
    }
}
