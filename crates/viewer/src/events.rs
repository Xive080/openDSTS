//! Visor, depurador y editor gráfico de guiones `.ev`. La edición vive en [`editor`] (lógica sin ventana: texto con
//! deshacer, guardado atómico con `.bak`, conflictos de disco y disposición lateral `.ev.layout`) y en `ops`
//! (interacción: arrastrar nodos, aristas, lista de líneas, atajos y `--edit`); sexta pestaña `editar`.
//!
//! El visor ocupa el panel lateral (widgets) y, a su derecha, una zona principal dibujada con el crate `ui` (la escena 3D
//! queda tapada: aquí no hay nada que ver en 3D). Cinco pestañas:
//!
//! 1. **Fuente**: lista de eventos con sus `when`, texto con resaltado ([`hl`]), avisos y errores del validador por línea
//!    (clic en un aviso o en una línea la selecciona; clic en el margen alterna un punto de interrupción).
//! 2. **Grafo**: eventos como nodos y `goto`/`call`/opciones de `choice` como aristas ([`graph`]); huérfanos, saltos rotos
//!    y bucles sin espera resaltados; arrastrar desplaza, la rueda hace zoom, clic en un nodo lo selecciona.
//! 3. **Depurar**: ejecución paso a paso ([`dbg`]) con puntos de interrupción, puntero, cola y pila de `call`;
//!    `say`/`choice` se muestran y se responden con teclas (Espacio confirma, A/D cambian de opción).
//! 4. **Estado**: variables e inventario editables a mano, historial de cambios con marca de tiempo y guardado/carga en un
//!    slot de prueba (`state::Slots`).
//! 5. **Disparos**: simula `trigger`, `interact`, `enter` y cambios de variable y muestra qué eventos reaccionan.
//!
//! Recarga en caliente: se vigila la fecha del fichero (`events::Watcher`); si el nuevo texto no parsea se conserva el
//! guion anterior y se muestra el error con su línea.
//!
//! Banderas (detrás del fichero, para capturas y pruebas sin ratón): `--tab fuente|grafo|depurar|estado|disparos` (o su número desde 0),
//! `--select EVENTO`, `--set clave=valor,...`, `--item id=n,...`, `--break L1,L2`, `--debug [EVENTO]`, `--steps N`,
//! `--run`, `--answer N`, `--trigger tipo:nombre` y `--slots DIR` (por defecto un directorio temporal).
#[path = "events_dbg.rs"]
pub mod dbg;
#[path = "events_edit.rs"]
pub mod editor;
#[path = "events_graph.rs"]
pub mod graph;
#[path = "events_ops.rs"]
mod ops;
#[path = "events_hl.rs"]
pub mod hl;

use crate::camera::CameraKind;
use crate::input::FrameInput;
use crate::panel::{ListEvent, ListState, Panel};
use crate::viewer::{Frame, LoadCtx, Viewer};
use dbg::{Dbg, Stop};
use events::cond::lit;
use events::{validate, Cmd, Ctx, Issue, Runner, Script, ScriptError, ValidateOpts, Watcher, WhenKind};
use render::Renderer;
use state::{Inventory, Meta, Migrator, SaveData, Slots, Store, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use ui::{Rect, Ui};

const TABS: [&str; 6] = ["Txt", "Graf", "Dbg", "Est", "Trg", "Edit"];
/// Nombres completos de las pestañas (para `--tab`).
const TAB_NAMES: [&str; 6] = ["fuente", "grafo", "depurar", "estado", "disparos", "editar"];
/// Máximo de caracteres que caben en una línea del panel (fuente bitmap de respaldo; con TTF caben más).
const FIT: usize = 17;

/// Recorta a `n` caracteres con `~` (el panel envuelve el texto largo y se solaparía con el widget siguiente).
pub fn fit(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n.saturating_sub(1)).collect::<String>() + "~"
    }
}
fn fits(v: Vec<String>) -> Vec<String> {
    v.iter().map(|s| fit(s, FIT)).collect()
}

/// Etiquetas y botones del panel con el texto recortado a la anchura del panel.
trait PanelFit {
    fn dim(&mut self, s: &str);
    fn lab(&mut self, s: &str);
    fn btn(&mut self, s: &str) -> bool;
}
impl PanelFit for Panel<'_> {
    fn dim(&mut self, s: &str) {
        self.dim_label(&fit(s, FIT));
    }
    fn lab(&mut self, s: &str) {
        self.label(&fit(s, FIT));
    }
    fn btn(&mut self, s: &str) -> bool {
        self.button(&fit(s, FIT))
    }
}
const ROW_H: f32 = 22.0;
const GUTTER: f32 = 64.0;
const BG: [f32; 4] = [0.075, 0.08, 0.1, 1.0];

/// Texto a valor tipado (`true`, entero, decimal o texto).
pub fn parse_value(s: &str) -> Value {
    match s {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => s.parse::<i64>().map(Value::Int).or_else(|_| s.parse::<f64>().map(Value::Float)).unwrap_or_else(|_| Value::Text(s.to_string())),
    }
}

/// Entrada del ratón y teclas de este fotograma (se guarda en `update` y se usa al dibujar).
#[derive(Default, Clone)]
struct Pointer {
    cursor: (f32, f32),
    clicked: bool,
    left: bool,
    ctrl: bool,
    wheel: f32,
    delta: (f32, f32),
}

/// Visor de guiones.
#[derive(Default)]
pub struct EventsViewer {
    path: PathBuf,
    src: Vec<String>,
    script: Option<Rc<Script>>,
    parse_err: Option<ScriptError>,
    issues: Vec<Issue>,
    graph: graph::Graph,
    watcher: Option<Watcher>,
    poll_t: f32,
    clock: f32,
    // estado de juego de prueba
    store: Store,
    inv: Inventory,
    history: Vec<String>,
    // depurador
    dbg: Dbg,
    bps: BTreeSet<usize>,
    // interfaz
    tab: usize,
    ev_list: ListState,
    issue_list: ListState,
    var_list: ListState,
    item_list: ListState,
    hist_list: ListState,
    trig_list: ListState,
    opt_list: ListState,
    scroll: usize,
    sel_line: usize,
    view: Option<graph::View>,
    node_rects: Vec<Rect>,
    ptr: Pointer,
    prev_keys: [bool; 3],
    reacting: Vec<String>,
    last_trigger: String,
    /// Recién iniciado: un punto de interrupción en la primera instrucción detiene antes de ejecutarla.
    fresh: bool,
    last: Option<(WhenKind, String)>,
    enqueue_reactions: bool,
    status: String,
    slots_dir: PathBuf,
    // editor
    ed: editor::Editor,
    layout: editor::Layout,
    rev: u64,
    cmd_sel: usize,
    cmd_text: String,
    cmd_ctx: String,
    cmd_err: Option<String>,
    cmd_warn: Vec<String>,
    val_key: Option<(u64, String, String)>,
    cmd_list: ListState,
    tmpl_list: ListState,
    when_list: ListState,
    when_kind: usize,
    when_name: String,
    new_name: String,
    rename_buf: String,
    rename_for: String,
    confirm_del: Option<String>,
    sel_edge: Option<(String, String, graph::EdgeKind)>,
    drag: Option<ops::Drag>,
    edge_call: bool,
    live_run: bool,
    prev_save: bool,
}

impl EventsViewer {
    // ------------------------------------------------------------------ carga

    fn set_text(&mut self, text: &str) {
        self.src = text.lines().map(str::to_string).collect();
        match Script::parse(text) {
            Ok(sc) => {
                let mut st = Store::new();
                let _ = sc.apply_defines(&mut st);
                let mut opts = ValidateOpts::with_store(&self.store);
                opts.vars.extend(st.iter().map(|(k, _)| k.to_string()));
                self.issues = validate(&sc, &opts);
                self.graph = graph::build(&sc, &self.issues);
                // declara en el estado de prueba las variables nuevas sin tocar las ya editadas
                for d in &sc.defines {
                    if !self.store.is_set(&d.key) {
                        let _ = self.store.define(&d.key, d.value.clone());
                    }
                }
                self.script = Some(Rc::new(sc));
                self.parse_err = None;
                self.apply_layout();
                self.ev_list.selected = self.ev_list.selected.min(self.graph.nodes.iter().filter(|n| !n.ghost).count().saturating_sub(1));
            }
            Err(e) => {
                self.parse_err = Some(e);
            }
        }
        self.dbg.abort();
    }

    /// Eventos reales (sin los destinos fantasma del grafo), en orden del guion.
    fn events(&self) -> Vec<(String, usize)> {
        self.script.as_ref().map_or(Vec::new(), |s| s.events.iter().map(|e| (e.name.clone(), e.line)).collect())
    }
    fn sel_event(&self) -> Option<String> {
        self.events().get(self.ev_list.selected).map(|e| e.0.clone())
    }
    fn select_event(&mut self, name: &str) {
        if let Some(i) = self.events().iter().position(|e| e.0 == name) {
            self.ev_list.selected = i;
            let line = self.events()[i].1;
            self.goto_line(line);
        }
    }
    fn goto_line(&mut self, line: usize) {
        self.sel_line = line;
        self.scroll = line.saturating_sub(4);
    }

    // ------------------------------------------------------------------ estado y reacciones

    fn stamp(&self) -> String {
        format!("{:6.2}s", self.clock)
    }
    /// Vacía los cambios de `store`/`inv`, los anota con marca de tiempo y calcula qué eventos reaccionan.
    fn collect_changes(&mut self) {
        let mut keys = Vec::new();
        for c in self.store.drain_changes() {
            let f = |v: &Option<Value>| v.as_ref().map_or("-".to_string(), lit);
            self.history.push(format!("{} {}: {} -> {}", self.stamp(), c.key, f(&c.old), f(&c.new)));
            keys.push(c.key);
        }
        for c in self.inv.drain_changes() {
            self.history.push(format!("{} item.{}: {} -> {}", self.stamp(), c.id, c.old, c.new));
            keys.push(format!("item.{}", c.id));
        }
        for k in keys {
            self.trigger(WhenKind::Change, &k);
        }
        if self.history.len() > 200 {
            self.history.drain(..self.history.len() - 200);
        }
    }
    /// Qué eventos reaccionan a un suceso (respeta las guardas con el estado actual); con la casilla activa los encola.
    fn trigger(&mut self, kind: WhenKind, name: &str) -> Vec<String> {
        let Some(sc) = self.script.clone() else { return Vec::new() };
        let v = Runner::new().fire(&sc, kind, name, &self.store, &self.inv);
        self.last_trigger = format!("{} {}", kind.word(), name);
        self.last = Some((kind, name.to_string()));
        if self.enqueue_reactions {
            for e in &v {
                self.dbg.enqueue(e);
            }
        }
        self.reacting = v.clone();
        v
    }
    fn set_var(&mut self, key: &str, v: Value) {
        match self.store.set(key, v) {
            Ok(_) => {}
            Err(e) => self.status = format!("{key}: {e}"),
        }
        self.collect_changes();
    }

    // ------------------------------------------------------------------ depurador

    fn start_debug(&mut self, ev: &str) {
        self.dbg.abort();
        self.dbg.log.clear();
        self.dbg.enqueue(ev);
        self.status = format!("depurando '{ev}'");
        self.advance_to_first();
        self.fresh = true;
    }
    /// Prepara el primer paso (saca el evento de la cola y apunta a su primera instrucción).
    fn advance_to_first(&mut self) {
        self.with_ctx(|d, sc, ctx| d.step(sc, ctx));
    }
    fn with_ctx(&mut self, f: impl FnOnce(&mut Dbg, &Script, &mut Ctx)) {
        let Some(sc) = self.script.clone() else { return };
        let mut ctx = Ctx { store: &mut self.store, inv: &mut self.inv };
        f(&mut self.dbg, &sc, &mut ctx);
        self.collect_changes();
        if let Some(sc) = self.script.clone() {
            if let Some((_, line)) = self.dbg.pointer(&sc) {
                self.sel_line = line;
                let rows = 24;
                if line < self.scroll + 2 || line > self.scroll + rows {
                    self.scroll = line.saturating_sub(6);
                }
            }
        }
    }
    fn step(&mut self) {
        self.fresh = false;
        if matches!(self.dbg.state, dbg::State::WaitSay { .. } | dbg::State::WaitChoice { .. }) {
            self.answer();
        } else {
            self.with_ctx(|d, sc, ctx| d.step(sc, ctx));
        }
    }
    fn answer(&mut self) {
        if let Some(sc) = self.script.clone() {
            if let Err(e) = self.dbg.answer(&sc, None) {
                self.status = e;
            }
        }
    }
    fn run(&mut self) {
        let first = std::mem::take(&mut self.fresh);
        if let Some(sc) = self.script.clone() {
            if let Some((_, l)) = self.dbg.pointer(&sc) {
                if first && self.bps.contains(&l) && self.dbg.state == dbg::State::Ready {
                    self.status = format!("punto de interrupción en la línea {l}");
                    return;
                }
            }
        }
        let bps: Vec<usize> = self.bps.iter().copied().collect();
        let mut stop = Stop::Limit;
        self.with_ctx(|d, sc, ctx| stop = d.run(sc, ctx, &bps, 10_000));
        self.status = match stop {
            Stop::Breakpoint(l) => format!("punto de interrupción en la línea {l}"),
            Stop::Pending => "esperando respuesta (Espacio)".into(),
            Stop::Finished => "terminado".into(),
            Stop::Failed(m) => format!("FALLO {m}"),
            Stop::Limit => "límite de 10000 pasos: ¿bucle?".into(),
        };
    }
    fn toggle_bp(&mut self, line: usize) {
        if !self.bps.remove(&line) {
            self.bps.insert(line);
        }
    }

    // ------------------------------------------------------------------ guardado

    fn slots(&self) -> Slots {
        Slots::new(&self.slots_dir)
    }
    fn save_slot(&mut self) {
        let meta = Meta { date: format!("t={:.1}s", self.clock), playtime: self.clock as f64, note: "visor de eventos".into() };
        let d = SaveData::capture(1, meta, &self.store, &self.inv);
        self.status = match self.slots().save(1, &d) {
            Ok(()) => format!("guardado en {}", self.slots().path(1).display()),
            Err(e) => format!("error al guardar: {e}"),
        };
    }
    fn load_slot(&mut self) {
        let r = self.slots().load(1, &Migrator::new(1)).and_then(|d| d.apply(&mut self.store, &mut self.inv));
        self.status = match r {
            Ok(()) => "slot 1 cargado".into(),
            Err(e) => format!("error al cargar: {e}"),
        };
        self.collect_changes();
    }

    // ------------------------------------------------------------------ banderas

    fn apply_flags(&mut self, cli: &crate::cli::Cli) {
        self.slots_dir = cli.flag("--slots").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("viewer_ev_slots"));
        if let Some(s) = cli.flag("--set") {
            for kv in s.split(',').filter(|x| !x.is_empty()) {
                if let Some((k, v)) = kv.split_once('=') {
                    self.set_var(k.trim(), parse_value(v.trim()));
                }
            }
        }
        if let Some(s) = cli.flag("--item") {
            for kv in s.split(',').filter(|x| !x.is_empty()) {
                if let Some((k, v)) = kv.split_once('=') {
                    let _ = self.inv.set(k.trim(), v.trim().parse().unwrap_or(0));
                }
            }
            self.collect_changes();
        }
        if let Some(e) = cli.flag("--select") {
            self.select_event(&e);
        }
        if let Some(b) = cli.flag("--break") {
            self.bps.extend(b.split(',').filter_map(|x| x.trim().parse::<usize>().ok()));
        }
        if let Some(t) = cli.flag("--trigger") {
            if let Some((k, n)) = t.split_once(':') {
                let kind = match k {
                    "trigger" => Some(WhenKind::Trigger),
                    "interact" => Some(WhenKind::Interact),
                    "enter" => Some(WhenKind::Enter),
                    "change" => Some(WhenKind::Change),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let v = self.trigger(kind, n);
                    self.status = format!("{k} {n}: reaccionan {}", if v.is_empty() { "ninguno".into() } else { v.join(", ") });
                }
            }
        }
        if cli.has_flag("--debug") {
            let ev = cli.flag("--debug").or_else(|| self.sel_event());
            if let Some(ev) = ev {
                self.start_debug(&ev);
            }
        }
        // --run corre hasta la primera pausa; --answer A,B,C responde a cada pausa (en un `say` el valor se ignora) y sigue
        let answers: Vec<Option<usize>> = cli.flag("--answer").map(|a| a.split(',').map(|x| x.trim().parse().ok()).collect()).unwrap_or_default();
        if cli.has_flag("--run") || !answers.is_empty() {
            self.run();
            for a in answers {
                if let Some(sc) = self.script.clone() {
                    if let Err(e) = self.dbg.answer(&sc, a) {
                        self.status = e;
                        break;
                    }
                }
                self.run();
            }
        }
        if let Some(n) = cli.flag("--steps").and_then(|s| s.parse::<usize>().ok()) {
            for _ in 0..n {
                self.with_ctx(|d, sc, ctx| d.step(sc, ctx));
            }
        }
        if let Some(ops) = cli.flag("--edit") {
            for op in ops.split('|').map(str::trim).filter(|o| !o.is_empty()) {
                if let Err(e) = self.apply_edit_op(op) {
                    eprintln!("aviso: --edit {op}: {e}");
                    self.status = e;
                }
            }
        }
        if let Some(n) = cli.flag("--cmd-sel").and_then(|s| s.parse::<usize>().ok()) {
            self.cmd_ctx = self.sel_event().unwrap_or_default();
            self.cmd_sel = n;
            self.load_cmd();
        }
        if let Some(t) = cli.flag("--cmd-text") {
            self.cmd_ctx = self.sel_event().unwrap_or_default();
            self.cmd_text = t;
        }
        crate::viewer::apply_tab_flag(cli, &mut self.tab, &TAB_NAMES, &TABS);
    }

    // ------------------------------------------------------------------ dibujo

    fn main_area(ui: &Ui) -> Rect {
        let (w, h) = ui.screen_size();
        Rect::new(crate::panel::PANEL_WIDTH + 10.0, 10.0, (w - crate::panel::PANEL_WIDTH - 20.0).max(100.0), h - 20.0)
    }
    fn mouse_units(&self, ui: &Ui) -> (f32, f32) {
        (self.ptr.cursor.0 / ui.scale(), self.ptr.cursor.1 / ui.scale())
    }
    fn text(ui: &mut Ui, x: f32, y: f32, s: &str, size: f32, color: [f32; 4], max_w: Option<f32>) {
        let mut st = ui.text_style();
        st.size = size;
        st.color = color;
        ui.text(x, y, s, &st, max_w);
    }

    /// Dibuja una línea con resaltado a partir de `x`; devuelve el ancho usado.
    fn draw_line(ui: &mut Ui, x: f32, y: f32, line: &str, size: f32, max_x: f32) {
        let mut st = ui.text_style();
        st.size = size;
        let sp = {
            let a = ui.measure_text("a a", &st, None).0;
            a - ui.measure_text("aa", &st, None).0
        };
        let mut cx = x;
        for (k, piece) in hl::highlight(line) {
            if cx > max_x {
                break;
            }
            if k == hl::Kind::Space {
                cx += piece.chars().map(|c| if c == '\t' { 4.0 } else { 1.0 }).sum::<f32>() * sp;
                continue;
            }
            st.color = hl::color(k);
            let w = ui.measure_text(piece, &st, None).0;
            ui.text(cx, y, piece, &st, None);
            cx += w;
        }
    }

    fn draw_source(&mut self, ui: &mut Ui, area: Rect) {
        ui.fill_rect(area, BG);
        let title = format!("{}{}   ({} líneas, {} eventos, {} avisos/errores)   {}", if self.ed.dirty() { "* " } else { "" }, self.path.display(), self.src.len(), self.events().len(), self.issues.len(), self.status);
        Self::text(ui, area.x + 10.0, area.y + 6.0, &title, 16.0, [0.7, 0.75, 0.85, 1.0], Some(area.w - 20.0));
        let foot = if self.tab == 2 { 168.0 } else { 96.0 };
        let top = area.y + 32.0;
        let rows = (((area.h - 32.0 - foot) / ROW_H).floor() as usize).max(1);
        let m = self.mouse_units(ui);
        let over = area.contains(m.0, m.1);
        if over && self.ptr.wheel != 0.0 {
            let d = -self.ptr.wheel * 3.0;
            self.scroll = (self.scroll as f32 + d).max(0.0) as usize;
        }
        self.scroll = self.scroll.min(self.src.len().saturating_sub(rows));
        let pointer = self.script.as_ref().and_then(|sc| self.dbg.pointer(sc)).map(|p| p.1);
        let frames = self.script.as_ref().map(|sc| self.dbg.frames(sc)).unwrap_or_default();
        for r in 0..rows {
            let i = self.scroll + r;
            let Some(line) = self.src.get(i) else { break };
            let ln = i + 1;
            let y = top + r as f32 * ROW_H;
            let row = Rect::new(area.x, y, area.w, ROW_H);
            let worst = self.issues.iter().filter(|x| x.line == ln).fold(None, |a: Option<bool>, x| Some(a.unwrap_or(false) || x.error));
            if let Some(err) = worst {
                ui.fill_rect(row, if err { [0.45, 0.1, 0.1, 0.55] } else { [0.45, 0.32, 0.05, 0.5] });
            }
            if self.parse_err.as_ref().is_some_and(|e| e.line == ln) {
                ui.fill_rect(row, [0.6, 0.05, 0.05, 0.7]);
            }
            if self.ed.changed.iter().any(|r| r.contains(&ln)) {
                ui.fill_rect(row, [0.15, 0.5, 0.25, 0.28]);
            }
            if self.sel_line == ln {
                ui.fill_rect(row, [0.3, 0.4, 0.6, 0.35]);
            }
            if pointer == Some(ln) {
                ui.fill_rect(row, [0.2, 0.62, 0.3, 0.55]);
                ui.fill_rect(Rect::new(area.x, y, 5.0, ROW_H), [0.5, 1.0, 0.6, 1.0]);
            } else if frames.iter().rev().skip(1).any(|f| f.1 == ln) {
                ui.fill_rect(Rect::new(area.x, y, 5.0, ROW_H), [0.4, 0.7, 1.0, 0.8]);
            }
            if self.bps.contains(&ln) {
                ui.rounded_rect(Rect::new(area.x + 10.0, y + 4.0, 14.0, 14.0), 7.0, [0.95, 0.15, 0.15, 1.0], 0.0, [0.0; 4]);
            }
            Self::text(ui, area.x + 28.0, y + 2.0, &ln.to_string(), 15.0, [0.45, 0.5, 0.55, 1.0], None);
            Self::draw_line(ui, area.x + GUTTER, y + 1.0, line, 17.0, area.x + area.w - 8.0);
            if over && self.ptr.clicked && row.contains(m.0, m.1) {
                if m.0 < area.x + GUTTER - 6.0 {
                    self.toggle_bp(ln);
                } else {
                    self.sel_line = ln;
                }
            }
        }
        // pie: avisos de la línea seleccionada, error de parseo, o la solicitud del depurador
        let fy = area.y + area.h - foot + 8.0;
        ui.fill_rect(Rect::new(area.x, fy - 6.0, area.w, foot), [0.11, 0.12, 0.15, 1.0]);
        let mut y = fy;
        if let Some(e) = &self.parse_err {
            Self::text(ui, area.x + 10.0, y, &format!("ERROR DE LECTURA {e} (se conserva el guion anterior)"), 16.0, [1.0, 0.4, 0.4, 1.0], Some(area.w - 20.0));
            y += 22.0;
        }
        if self.tab == 5 {
            if let Some(e) = &self.cmd_err {
                Self::text(ui, area.x + 10.0, y, &format!("EDITOR: comando no valido: {e}"), 16.0, [1.0, 0.45, 0.45, 1.0], Some(area.w - 20.0));
                y += 22.0;
            }
        }
        for is in self.issues.iter().filter(|x| x.line == self.sel_line).take(2) {
            Self::text(ui, area.x + 10.0, y, &is.to_string(), 16.0, if is.error { [1.0, 0.5, 0.5, 1.0] } else { [1.0, 0.8, 0.4, 1.0] }, Some(area.w - 20.0));
            y += 22.0;
        }
        if y < fy + 22.0 || self.tab == 2 {
            self.draw_request(ui, Rect::new(area.x + 10.0, y, area.w - 20.0, area.y + area.h - y - 4.0));
            y += 24.0;
        }
        if self.tab == 2 {
            self.draw_debug_info(ui, Rect::new(area.x + 10.0, y, area.w - 20.0, area.y + area.h - y - 4.0));
        }
    }

    /// Solicitud pendiente del depurador (diálogo y opciones) dentro de `r`.
    fn draw_request(&self, ui: &mut Ui, r: Rect) {
        match &self.dbg.state {
            dbg::State::WaitSay { who, text } => {
                let who = if who.is_empty() { "(sin hablante)" } else { who };
                Self::text(ui, r.x, r.y, &format!("DIALOGO  {who}: {text}   [Espacio = continuar]"), 17.0, [0.6, 0.95, 0.6, 1.0], Some(r.w));
            }
            dbg::State::WaitChoice { prompt, options, sel } => {
                let opts: Vec<String> = options.iter().enumerate().map(|(i, o)| if i == *sel { format!("[>{o}<]") } else { format!("[{o}]") }).collect();
                Self::text(ui, r.x, r.y, &format!("ELECCION  {prompt}  {}   [A/D elige, Espacio confirma]", opts.join(" ")), 17.0, [1.0, 0.85, 0.4, 1.0], Some(r.w));
            }
            dbg::State::Failed(m) => Self::text(ui, r.x, r.y, &format!("FALLO  {m}"), 17.0, [1.0, 0.4, 0.4, 1.0], Some(r.w)),
            _ => {}
        }
    }

    /// Puntero, pila de `call`, cola y últimas solicitudes del depurador.
    fn draw_debug_info(&self, ui: &mut Ui, r: Rect) {
        let dim = [0.7, 0.75, 0.85, 1.0];
        let Some(sc) = &self.script else { return };
        let ptr = self.dbg.pointer(sc).map_or("-".to_string(), |(e, l)| format!("{e} línea {l}"));
        let frames = self.dbg.frames(sc);
        let stack = frames.iter().rev().map(|f| format!("{}:{}", f.0, f.1)).collect::<Vec<_>>().join(" < ");
        let q = self.dbg.queue.iter().cloned().collect::<Vec<_>>().join(", ");
        let bps = self.bps.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(",");
        let l1 = format!("puntero: {ptr}   |   pila: {}   |   cola: {}   |   puntos: {}   |   pasos: {}", if stack.is_empty() { "-" } else { &stack }, if q.is_empty() { "-" } else { &q }, if bps.is_empty() { "-" } else { &bps }, self.dbg.steps);
        Self::text(ui, r.x, r.y, &l1, 16.0, dim, Some(r.w));
        let n = self.dbg.log.len();
        let log = self.dbg.log[n.saturating_sub(3)..].join("   >   ");
        Self::text(ui, r.x, r.y + 24.0, &format!("registro: {log}"), 16.0, [0.6, 0.7, 0.6, 1.0], Some(r.w));
    }

    /// Pestaña Datos: variables, inventario e historial con marcas de tiempo, a tamaño legible.
    fn draw_state(&mut self, ui: &mut Ui, area: Rect) {
        ui.fill_rect(area, BG);
        let c = [0.85, 0.87, 0.92, 1.0];
        let h = [1.0, 0.85, 0.4, 1.0];
        let col = area.w / 3.0;
        Self::text(ui, area.x + 12.0, area.y + 8.0, "VARIABLES (store)", 18.0, h, None);
        for (i, (k, v)) in self.store.iter().enumerate().take(((area.h - 60.0) / 22.0) as usize) {
            let sel = i == self.var_list.selected;
            if sel {
                ui.fill_rect(Rect::new(area.x + 6.0, area.y + 36.0 + i as f32 * 22.0, col - 12.0, 22.0), [0.3, 0.4, 0.6, 0.35]);
            }
            Self::text(ui, area.x + 12.0, area.y + 38.0 + i as f32 * 22.0, &format!("{k} = {}  ({})", lit(v), v.type_name()), 16.0, c, Some(col - 20.0));
        }
        Self::text(ui, area.x + col + 12.0, area.y + 8.0, "INVENTARIO", 18.0, h, None);
        for (i, (k, n)) in self.inv.iter().enumerate().take(((area.h - 60.0) / 22.0) as usize) {
            Self::text(ui, area.x + col + 12.0, area.y + 38.0 + i as f32 * 22.0, &format!("{k} x {n}"), 16.0, c, Some(col - 20.0));
        }
        if self.inv.is_empty() {
            Self::text(ui, area.x + col + 12.0, area.y + 38.0, "(vacío)", 16.0, [0.5, 0.55, 0.6, 1.0], None);
        }
        Self::text(ui, area.x + 2.0 * col + 12.0, area.y + 8.0, &format!("HISTORIAL ({})", self.history.len()), 18.0, h, None);
        let rows = ((area.h - 60.0) / 22.0) as usize;
        for (i, l) in self.history.iter().rev().take(rows).enumerate() {
            Self::text(ui, area.x + 2.0 * col + 12.0, area.y + 38.0 + i as f32 * 22.0, l, 16.0, c, Some(col - 20.0));
        }
        if !self.status.is_empty() {
            Self::text(ui, area.x + 12.0, area.y + area.h - 26.0, &self.status, 16.0, [0.7, 0.9, 0.7, 1.0], Some(area.w - 24.0));
        }
    }

    /// Pestaña Trig: para el último suceso, cada evento que lo escucha y si sus guardas dejan pasar.
    fn draw_triggers(&mut self, ui: &mut Ui, area: Rect) {
        ui.fill_rect(area, BG);
        Self::text(ui, area.x + 12.0, area.y + 8.0, &format!("ULTIMO SUCESO: {}", if self.last_trigger.is_empty() { "(ninguno)" } else { &self.last_trigger }), 18.0, [1.0, 0.85, 0.4, 1.0], None);
        let (Some(sc), Some((kind, name))) = (self.script.clone(), self.last.clone()) else {
            Self::text(ui, area.x + 12.0, area.y + 44.0, "Elige un suceso en el panel y pulsa «Disparar».", 16.0, [0.6, 0.65, 0.7, 1.0], None);
            return;
        };
        let mut y = area.y + 44.0;
        let mut any = false;
        for e in &sc.events {
            if !e.whens.iter().any(|w| w.matches(kind, &name)) {
                continue;
            }
            any = true;
            let bad: Vec<String> = e.guards.iter().filter(|g| !g.eval(&self.store, &self.inv)).map(|g| g.to_string()).collect();
            let (txt, col) = if bad.is_empty() { ("REACCIONA".to_string(), [0.5, 1.0, 0.55, 1.0]) } else { (format!("NO reacciona: guarda falsa «{}»", bad.join("; ")), [1.0, 0.55, 0.45, 1.0]) };
            Self::text(ui, area.x + 12.0, y, &format!("{} (línea {})", e.name, e.line), 17.0, [0.9, 0.9, 1.0, 1.0], Some(area.w - 24.0));
            Self::text(ui, area.x + 30.0, y + 22.0, &txt, 16.0, col, Some(area.w - 50.0));
            y += 54.0;
        }
        if !any {
            Self::text(ui, area.x + 12.0, y, "Ningún evento escucha este suceso.", 16.0, [1.0, 0.55, 0.45, 1.0], None);
        }
        if !self.dbg.queue.is_empty() {
            let q = self.dbg.queue.iter().cloned().collect::<Vec<_>>().join(", ");
            Self::text(ui, area.x + 12.0, area.y + area.h - 52.0, &format!("Cola del depurador: {q}"), 16.0, [0.7, 0.8, 1.0, 1.0], Some(area.w - 24.0));
        }
        if !self.status.is_empty() {
            Self::text(ui, area.x + 12.0, area.y + area.h - 26.0, &self.status, 16.0, [0.7, 0.9, 0.7, 1.0], Some(area.w - 24.0));
        }
    }

    fn draw_graph(&mut self, ui: &mut Ui, area: Rect) {
        ui.fill_rect(area, BG);
        let m = self.mouse_units(ui);
        self.graph_input(area, m, ui.scale(), self.ptr.ctrl);
        let view = self.view.unwrap_or_else(|| graph::View::fit(&self.graph, area));
        let sel = self.sel_event().and_then(|n| self.graph.index_of(&n));
        let running = self.dbg.stack.last().map(|f| f.0.clone());
        let marks = graph::Marks { edge: self.selected_edge_index(), selected: sel, running: running.as_deref(), reacting: &self.reacting };
        self.node_rects = graph::draw(ui, &self.graph, view, area, &marks);
        if let Some(ops::Drag::Connect { from, at }) = &self.drag {
            if let Some(i) = self.graph.index_of(from) {
                let c = graph::port_rect(self.node_rects[i]);
                let p0 = (c.x + c.w / 2.0, c.y + c.h / 2.0);
                let col = [1.0, 1.0, 1.0, 0.9];
                graph::seg(ui, p0, (at.0, p0.1), 3.0, col);
                graph::seg(ui, (at.0, p0.1), *at, 3.0, col);
                if let Some(t) = self.node_rects.iter().enumerate().position(|(k, r)| !self.graph.nodes[k].ghost && r.contains(at.0, at.1)) {
                    ui.rounded_rect(self.node_rects[t], 8.0, [1.0, 1.0, 1.0, 0.15], 3.0, [0.4, 1.0, 0.5, 1.0]);
                }
            }
        }
        let (orph, broken, lp) = (self.graph.nodes.iter().filter(|n| n.orphan).count(), self.graph.edges.iter().filter(|e| e.broken).count(), self.graph.nodes.iter().filter(|n| n.loops).count());
        let head = format!("{}{} eventos, {} aristas | huérfanos {orph} | saltos rotos {broken} | bucles sin espera {lp}   {}", if self.ed.dirty() { "* " } else { "" }, self.graph.nodes.iter().filter(|n| !n.ghost).count(), self.graph.edges.len(), self.status);
        ui.fill_rect(Rect::new(area.x, area.y, area.w, 28.0), [0.11, 0.12, 0.15, 1.0]);
        Self::text(ui, area.x + 10.0, area.y + 5.0, &head, 16.0, [0.8, 0.85, 0.95, 1.0], Some(area.w - 20.0));
        // leyenda
        let ly = area.y + area.h - 26.0;
        ui.fill_rect(Rect::new(area.x, ly - 4.0, area.w, 30.0), [0.11, 0.12, 0.15, 1.0]);
        let mut x = area.x + 10.0;
        for (c, t) in [([0.55, 0.75, 1.0, 1.0], "goto"), ([0.5, 0.9, 0.55, 1.0], "call"), ([1.0, 0.8, 0.4, 1.0], "opción de choice"), ([1.0, 0.3, 0.3, 1.0], "salto roto"), ([0.9, 0.85, 0.3, 1.0], "huérfano"), ([1.0, 0.6, 0.15, 1.0], "bucle sin espera"), ([0.4, 1.0, 0.5, 1.0], "en ejecución")] {
            ui.fill_rect(Rect::new(x, ly + 4.0, 14.0, 6.0), c);
            Self::text(ui, x + 20.0, ly, t, 15.0, [0.8, 0.82, 0.9, 1.0], None);
            let mut st = ui.text_style();
            st.size = 15.0;
            x += 44.0 + ui.measure_text(t, &st, None).0;
        }
    }

    fn draw_main(&mut self, ui: &mut Ui) {
        let area = Self::main_area(ui);
        if self.script.is_none() && self.parse_err.is_some() {
            self.draw_source(ui, area);
            return;
        }
        match self.tab {
            1 => self.draw_graph(ui, area),
            3 => self.draw_state(ui, area),
            4 => self.draw_triggers(ui, area),
            _ => self.draw_source(ui, area),
        }
    }

    // ------------------------------------------------------------------ panel por pestañas

    fn when_lines(&self, p: &mut Panel) {
        let Some(sc) = self.script.clone() else { return };
        let Some(e) = self.sel_event().and_then(|n| sc.event(&n).cloned()) else { return };
        for w in e.whens.iter().take(3) {
            p.dim(&format!("when {} {}", w.kind.word(), w.name));
        }
        if e.whens.is_empty() {
            p.dim("(sin when: solo por goto/call)");
        }
        if !e.guards.is_empty() {
            p.dim(&format!("guardas: {}", e.guards.iter().map(|g| g.to_string()).collect::<Vec<_>>().join("; ")));
        }
    }
    fn event_list(&mut self, p: &mut Panel, rows: usize) {
        let items = fits(self.events().iter().map(|e| e.0.clone()).collect());
        if p.list(&items, &mut self.ev_list, rows) != ListEvent::None {
            if let Some(n) = self.sel_event() {
                self.select_event(&n);
            }
        }
    }

    fn tab_source(&mut self, p: &mut Panel) {
        self.file_bar(p);
        p.section(&format!("Eventos ({})", self.events().len()));
        self.event_list(p, 6);
        self.when_lines(p);
        p.section(&format!("Avisos ({})", self.issues.len()));
        let mut items: Vec<String> = self.issues.iter().map(|i| format!("L{} {} {}", i.line, if i.error { "ERR" } else { "aviso" }, i.msg)).collect();
        if let Some(e) = &self.parse_err {
            items.insert(0, format!("L{} LECTURA {}", e.line, e.msg));
        }
        let items = fits(items);
        if items.is_empty() {
            p.dim("sin avisos");
        } else if p.list(&items, &mut self.issue_list, 6) != ListEvent::None {
            let line = items[self.issue_list.selected].trim_start_matches('L').split(' ').next().and_then(|n| n.parse::<usize>().ok());
            if let Some(l) = line {
                self.goto_line(l);
            }
        }
        p.dim("Margen: punto stop");
    }

    fn tab_graph(&mut self, p: &mut Panel) {
        p.section("Eventos");
        self.event_list(p, 5);
        self.when_lines(p);
        if p.btn("Encajar grafo") {
            self.view = None;
        }
        p.dim("Arrastrar/rueda: vista");
        self.file_bar(p);
        self.graph_ops(p);
        let sc = self.script.clone();
        if let (Some(sc), Some(sel)) = (sc, self.sel_event()) {
            let _ = sc;
            if let Some(i) = self.graph.index_of(&sel) {
                let out: Vec<String> = self.graph.edges.iter().filter(|e| e.from == i).map(|e| self.graph.nodes[e.to].name.clone()).collect();
                let inn: Vec<String> = self.graph.edges.iter().filter(|e| e.to == i).map(|e| self.graph.nodes[e.from].name.clone()).collect();
                p.dim(&format!("sale a: {}", if out.is_empty() { "-".into() } else { out.join(", ") }));
                p.dim(&format!("entra desde: {}", if inn.is_empty() { "-".into() } else { inn.join(", ") }));
            }
        }
    }

    fn tab_debug(&mut self, p: &mut Panel) {
        p.section("Evento");
        self.event_list(p, 4);
        if p.btn("Iniciar evento") {
            if let Some(n) = self.sel_event() {
                self.start_debug(&n);
            }
        }
        if p.btn("Paso (Espacio)") {
            self.step();
        }
        if p.btn("Continuar") {
            if !self.dbg.active() {
                if let Some(n) = self.sel_event() {
                    self.start_debug(&n);
                }
            }
            if matches!(self.dbg.state, dbg::State::WaitSay { .. } | dbg::State::WaitChoice { .. }) {
                self.answer();
            }
            self.run();
        }
        if p.btn(&format!("Punto en L{}", self.sel_line)) {
            let l = self.sel_line;
            self.toggle_bp(l);
        }
        if p.btn("Abortar y vaciar") {
            self.dbg.abort();
            self.status = "abortado".into();
        }
        p.section("Ejecucion");
        let st = match &self.dbg.state {
            dbg::State::Idle => "parado".to_string(),
            dbg::State::Ready => "listo".to_string(),
            dbg::State::WaitSay { .. } => "espera 'say'".to_string(),
            dbg::State::WaitChoice { .. } => "espera eleccion".to_string(),
            dbg::State::Finished => "terminado".to_string(),
            dbg::State::Failed(_) => "FALLO".to_string(),
        };
        p.lab(&format!("{st} ({} p)", self.dbg.steps));
        p.dim("Pila, cola y registro:");
        p.dim("ver zona inferior");
        if let dbg::State::WaitChoice { options, sel, .. } = self.dbg.state.clone() {
            self.opt_list.selected = sel;
            if p.list(&fits(options.clone()), &mut self.opt_list, options.len().clamp(1, 3)) != ListEvent::None {
                let d = self.opt_list.selected as i32 - sel as i32;
                self.dbg.select(d);
            }
        }
    }

    fn tab_state(&mut self, p: &mut Panel) {
        let sc = self.script.clone();
        p.section("Variables (store)");
        let vars: Vec<(String, Value)> = self.store.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
        let items = fits(vars.iter().map(|(k, v)| format!("{k} = {}", lit(v))).collect());
        if items.is_empty() {
            p.dim("(sin variables)");
        } else {
            p.list(&items, &mut self.var_list, 5);
            if let Some((k, v)) = vars.get(self.var_list.selected.min(vars.len() - 1)).cloned() {
                match v {
                    Value::Bool(b) => {
                        if p.btn(&format!("Alternar {k} -> {}", !b)) {
                            self.set_var(&k, Value::Bool(!b));
                        }
                    }
                    Value::Int(n) => {
                        if p.btn(&format!("{k} + 1")) {
                            self.set_var(&k, Value::Int(n + 1));
                        }
                        if p.btn(&format!("{k} - 1")) {
                            self.set_var(&k, Value::Int(n - 1));
                        }
                    }
                    Value::Float(x) => {
                        if p.btn(&format!("{k} + 0.5")) {
                            self.set_var(&k, Value::Float(x + 0.5));
                        }
                        if p.btn(&format!("{k} - 0.5")) {
                            self.set_var(&k, Value::Float(x - 0.5));
                        }
                    }
                    Value::Text(_) => p.dim("texto: sin edición en el panel"),
                }
            }
        }
        p.section("Inventario");
        let mut ids: BTreeSet<String> = self.inv.iter().map(|(k, _)| k.to_string()).collect();
        if let Some(sc) = &sc {
            for e in &sc.events {
                for i in &e.body {
                    if let Cmd::Give { item, .. } | Cmd::Take { item, .. } = &i.cmd {
                        ids.insert(item.clone());
                    }
                }
            }
        }
        let ids: Vec<String> = ids.into_iter().collect();
        let items = fits(ids.iter().map(|i| format!("{i} x {}", self.inv.count(i))).collect());
        if items.is_empty() {
            p.dim("(sin objetos)");
        } else {
            p.list(&items, &mut self.item_list, 3);
            let id = ids[self.item_list.selected.min(ids.len() - 1)].clone();
            if p.btn(&format!("+1 {id}")) {
                let _ = self.inv.add(&id, 1);
                self.collect_changes();
            }
            if p.btn(&format!("-1 {id}")) {
                self.inv.remove(&id, 1);
                self.collect_changes();
            }
        }
        p.section(&format!("Historial ({})", self.history.len()));
        let h = fits(self.history.iter().rev().cloned().collect());
        if h.is_empty() {
            p.dim("(sin cambios)");
        } else {
            p.list(&h, &mut self.hist_list, 3);
        }
        if p.btn("Guardar slot 1") {
            self.save_slot();
        }
        if p.btn("Cargar slot 1") {
            self.load_slot();
        }
    }

    fn tab_triggers(&mut self, p: &mut Panel) {
        let sc = self.script.clone();
        p.section("Sucesos del guion");
        let mut names: Vec<(WhenKind, String)> = Vec::new();
        if let Some(sc) = &sc {
            for e in &sc.events {
                for w in &e.whens {
                    if !names.iter().any(|n| n.0 == w.kind && n.1 == w.name) {
                        names.push((w.kind, w.name.clone()));
                    }
                }
            }
        }
        let items = fits(names.iter().map(|(k, n)| format!("{} {n}", k.word())).collect());
        if items.is_empty() {
            p.dim("(el guion no tiene 'when')");
        } else {
            p.list(&items, &mut self.trig_list, 7);
            if p.btn("Disparar") {
                let (k, n) = names[self.trig_list.selected.min(names.len() - 1)].clone();
                let v = self.trigger(k, &n);
                self.status = format!("{} {n}: reaccionan {}", k.word(), if v.is_empty() { "ninguno".into() } else { v.join(", ") });
            }
        }
        let vars: Vec<String> = self.store.iter().map(|(k, _)| k.to_string()).collect();
        if let Some(k) = vars.get(self.var_list.selected.min(vars.len().saturating_sub(1))).cloned() {
            if p.btn("Cambio var sel.") {
                let v = self.trigger(WhenKind::Change, &k);
                self.status = format!("change {k}: reaccionan {}", if v.is_empty() { "ninguno".into() } else { v.join(", ") });
            }
        }
        p.checkbox("Encolar reacc.", &mut self.enqueue_reactions);
        if p.btn("Lanzar cola") {
            if let Some(n) = self.dbg.queue.front().cloned() {
                self.dbg.queue.pop_front();
                self.start_debug(&n);
            }
        }
        p.section("Reaccionan");
        p.lab(&if self.last_trigger.is_empty() { "(ningún suceso aún)".to_string() } else { self.last_trigger.clone() });
        if self.reacting.is_empty() {
            p.dim("ningún evento (revisa las guardas)");
        }
        for e in self.reacting.iter().take(5) {
            p.dim(&format!("-> {e}"));
        }
        p.dim("Estado: pestaña Estado edita variables.");
    }
}

impl Viewer for EventsViewer {
    fn name(&self) -> &'static str {
        "events"
    }
    fn camera_kind(&self) -> CameraKind {
        CameraKind::Orbit
    }
    fn load(&mut self, ctx: &mut LoadCtx, path: &Path) -> Result<(), String> {
        self.path = path.to_path_buf();
        let mut w = Watcher::new(path);
        let text = w.poll()?.unwrap_or_default();
        self.watcher = Some(w);
        self.open_path(path, &text);
        if let Some(e) = &self.parse_err {
            // no se aborta: se muestra el error con su línea (útil para depurar el propio guion)
            eprintln!("aviso: {}: {e}", path.display());
        }
        self.apply_flags(ctx.cli);
        Ok(())
    }
    fn update(&mut self, dt: f32, input: &FrameInput) {
        self.clock += dt;
        self.poll_t += dt;
        if self.poll_t >= 0.5 {
            self.poll_t = 0.0;
            if let Some(w) = &mut self.watcher {
                match w.poll() {
                    Ok(Some(t)) => self.on_disk(t),
                    Ok(None) => {}
                    Err(e) => self.status = e,
                }
            }
        }
        self.ptr = Pointer { cursor: input.cursor, clicked: input.clicked, left: input.left, ctrl: input.held("ctrl"), wheel: input.wheel, delta: input.mouse_delta };
        let was_save = self.prev_save;
        self.prev_save = input.held("ctrl") && input.held("s");
        let now = [input.held("space"), input.held("a"), input.held("d")];
        let edge = |i: usize| now[i] && !self.prev_keys[i];
        if self.tab == 2 {
            if edge(1) {
                self.dbg.select(-1);
            }
            if edge(2) {
                self.dbg.select(1);
            }
            if edge(0) {
                if input.held("shift") {
                    self.run();
                } else {
                    self.step();
                }
            }
        }
        self.prev_keys = now;
        self.editor_keys(input);
        if input.held("ctrl") && input.held("s") && !was_save {
            self.save_file();
        }
    }
    fn draw(&mut self, _r: &Renderer) -> Frame<'_> {
        Frame::empty()
    }
    fn panel(&mut self, p: &mut Panel) {
        p.tabs(&TABS, &mut self.tab);
        p.dim(&format!("pestaña: {}", TAB_NAMES[self.tab.min(5)]));
        match self.tab {
            0 => self.tab_source(p),
            1 => self.tab_graph(p),
            2 => self.tab_debug(p),
            3 => self.tab_state(p),
            5 => self.tab_edit(p),
            _ => self.tab_triggers(p),
        }
        // zona principal: se dibuja con el mismo `Ui` que el panel
        let ui: &mut Ui = &mut *p.ui;
        self.draw_main(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "define var vida 3\ndefine flag puerta false\ndefine var monedas 0\n\
event entrada\n  when enter taller\n  say \"A\" \"hola\"\n  call puerta\n\
event puerta\n  when change flags.puerta\n  if var monedas >= 2\n  set var vida 9\n  end\n\
event tienda\n  when interact mostrador\n  if var monedas >= 5\n  zumbido x\n";

    fn viewer() -> EventsViewer {
        let mut v = EventsViewer::default();
        v.slots_dir = std::env::temp_dir().join(format!("viewer_ev_test_{}", std::process::id()));
        v.set_text(SRC);
        v
    }

    #[test]
    fn carga_lista_eventos_y_declara_variables() {
        let v = viewer();
        assert!(v.parse_err.is_none());
        assert_eq!(v.events().iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ["entrada", "puerta", "tienda"]);
        assert_eq!(v.store.get_int("vida"), Some(3));
        assert_eq!(v.store.get_bool("flags.puerta"), Some(false));
        assert!(v.graph.edges.iter().any(|e| v.graph.nodes[e.from].name == "entrada" && v.graph.nodes[e.to].name == "puerta"));
    }

    #[test]
    fn un_guion_roto_conserva_el_anterior_y_da_la_linea() {
        let mut v = viewer();
        v.set_text("event a\n  say \"x\" \"y\"\n  choice\nwhen enter\n");
        let e = v.parse_err.clone().expect("error de lectura");
        assert!(e.line > 0, "{e}");
        assert_eq!(v.events().len(), 3, "se conserva el guion anterior");
    }

    #[test]
    fn editar_variables_anota_historial_y_dispara_reacciones() {
        let mut v = viewer();
        // sin monedas la guarda de `puerta` no deja pasar
        v.set_var("flags.puerta", Value::Bool(true));
        assert!(v.reacting.is_empty(), "guarda falsa: {:?}", v.reacting);
        assert!(v.history.last().unwrap().contains("flags.puerta: false -> true"), "{:?}", v.history);
        assert!(v.history[0].starts_with("  0.00s"));
        // con monedas reacciona
        v.set_var("monedas", Value::Int(2));
        v.set_var("flags.puerta", Value::Bool(false));
        v.set_var("flags.puerta", Value::Bool(true));
        assert_eq!(v.reacting, ["puerta"]);
        assert_eq!(v.last_trigger, "change flags.puerta");
        // el inventario también anota y dispara `item.ID`
        let _ = v.inv.add("llave", 2);
        v.collect_changes();
        assert!(v.history.last().unwrap().contains("item.llave: 0 -> 2"));
    }

    #[test]
    fn simulador_de_disparadores_y_cola() {
        let mut v = viewer();
        assert_eq!(v.trigger(WhenKind::Enter, "taller"), ["entrada"]);
        assert!(v.trigger(WhenKind::Interact, "mostrador").is_empty(), "monedas 0 < 5");
        v.set_var("monedas", Value::Int(5));
        assert_eq!(v.trigger(WhenKind::Interact, "mostrador"), ["tienda"]);
        assert!(v.dbg.queue.is_empty(), "sin la casilla no se encola");
        v.enqueue_reactions = true;
        v.trigger(WhenKind::Enter, "taller");
        assert_eq!(v.dbg.queue.iter().collect::<Vec<_>>(), ["entrada"]);
        assert!(v.trigger(WhenKind::Enter, "otro_mapa").is_empty());
    }

    #[test]
    fn depurar_con_breakpoint_y_estado_compartido() {
        let mut v = viewer();
        v.toggle_bp(11); // `set var vida 9`
        v.set_var("monedas", Value::Int(2));
        v.start_debug("puerta");
        v.run();
        assert!(v.status.contains("línea 11"), "{}", v.status);
        assert_eq!(v.dbg.pointer(v.script.as_ref().unwrap()), Some(("puerta".to_string(), 11)));
        assert_eq!(v.store.get_int("vida"), Some(3), "aún no ejecutada");
        v.step();
        assert_eq!(v.store.get_int("vida"), Some(9));
        assert!(v.history.last().unwrap().contains("vida: 3 -> 9"));
        v.toggle_bp(11);
        assert!(v.bps.is_empty());
    }

    #[test]
    fn guardar_y_cargar_slot_de_prueba() {
        let mut v = viewer();
        v.set_var("vida", Value::Int(42));
        v.save_slot();
        assert!(v.status.starts_with("guardado"), "{}", v.status);
        v.set_var("vida", Value::Int(1));
        v.load_slot();
        assert_eq!(v.status, "slot 1 cargado");
        assert_eq!(v.store.get_int("vida"), Some(42));
        assert!(v.history.last().unwrap().contains("vida: 1 -> 42"), "{:?}", v.history);
        let _ = std::fs::remove_dir_all(&v.slots_dir);
    }

    #[test]
    fn recarga_en_caliente_y_error_de_lectura() {
        let dir = std::env::temp_dir().join(format!("viewer_ev_reload_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("g.ev");
        std::fs::write(&f, "event a\n  say \"\" \"x\"\n").unwrap();
        let mut v = EventsViewer::default();
        v.path = f.clone();
        let mut w = Watcher::new(&f);
        let t = w.poll().unwrap().unwrap();
        v.watcher = Some(w);
        v.set_text(&t);
        assert_eq!(v.events().len(), 1);
        std::fs::write(&f, "event a\n  say \"\" \"x\"\nevent b\n  say \"\" \"y\"\n").unwrap();
        v.update(0.6, &FrameInput::default());
        assert_eq!(v.events().len(), 2, "recargado");
        assert_eq!(v.status, "guion recargado");
        std::fs::write(&f, "event a\n  say\n  choice \"x\"\n  ???\n").unwrap();
        v.update(0.6, &FrameInput::default());
        assert!(v.status.contains("error") || v.parse_err.is_some(), "{}", v.status);
        assert_eq!(v.events().len(), 2, "se conserva el último guion válido");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn valores_y_recorte() {
        assert_eq!(parse_value("true"), Value::Bool(true));
        assert_eq!(parse_value("-4"), Value::Int(-4));
        assert_eq!(parse_value("2.5"), Value::Float(2.5));
        assert_eq!(parse_value("hola"), Value::Text("hola".into()));
        assert_eq!(fit("abcdef", 4), "abc~");
        assert_eq!(fit("abc", 4), "abc");
    }
}
