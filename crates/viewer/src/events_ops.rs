//! Editor gráfico del visor de eventos: interacción con el grafo (arrastrar nodos, crear y borrar aristas), operaciones
//! sobre eventos, lista de líneas de un evento, guardado y conflictos de disco. Es la mitad «con estado de interfaz» del
//! editor; la lógica sin ventana está en [`super::editor`].
//!
//! Todo cambio del texto pasa por [`events::edit`] (vía [`Editor`]), así que los comentarios y el formato del `.ev` no
//! se pierden. Las posiciones de los nodos van al fichero lateral `.ev.layout`.
//!
//! Atajos (con el foco fuera de un campo de texto): `Ctrl+Z` deshacer, `Ctrl+Y` rehacer, `Ctrl+S` guardar, `N` evento
//! nuevo, `Supr` borrar la arista seleccionada o (con confirmación) el evento seleccionado, `Esc` cancela la confirmación.
//!
//! Banderas para capturas y pruebas sin ratón: `--edit "op|op|..."` (véase [`EventsViewer::apply_edit_op`]),
//! `--cmd-sel N` y `--cmd-text TEXTO`.
use super::editor::{choice_edge, fresh_event_name, validate_command, DiskState, Layout, TEMPLATES};
use super::{fit, fits, graph, EventsViewer, PanelFit, FIT};
use crate::input::FrameInput;
use crate::panel::{ListEvent, Panel};
use events::{edit, EdgeKind, WhenKind};
use ui::Rect;

/// Gesto de ratón en curso sobre el grafo.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Drag {
    /// Mover un nodo (índice y nombre).
    Move(usize, String),
    /// Crear una arista desde el puerto de `from`; `at` = punta actual en unidades de interfaz.
    Connect { from: String, at: (f32, f32) },
    /// Desplazar la vista.
    Pan,
}

const WHEN_KINDS: [WhenKind; 4] = [WhenKind::Trigger, WhenKind::Interact, WhenKind::Enter, WhenKind::Change];

/// Parte `s` en líneas de a lo sumo `n` caracteres (el panel no envuelve bien el texto largo).
pub(super) fn wrap(s: &str, n: usize) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    chars.chunks(n.max(1)).map(|c| c.iter().collect()).collect()
}

/// Operaciones de `--edit` (para detectar espacios en lugar de ':').
const KNOWN_OPS: [&str; 15] = ["new", "rename", "delete", "edge", "unedge", "cmd+", "cmd=", "cmd-", "cmdmv", "when+", "when-", "pos", "save", "undo", "redo"];

impl EventsViewer {
    // ------------------------------------------------------------------ carga y sincronía

    /// Abre `path` con su texto: crea el editor, lee la disposición lateral y analiza el guion.
    pub(super) fn open_path(&mut self, path: &std::path::Path, text: &str) {
        self.path = path.to_path_buf();
        self.ed = super::editor::Editor::new(path, text);
        self.layout = Layout::load(path);
        self.set_text(text);
    }

    /// Copia al grafo las posiciones guardadas en la disposición lateral.
    pub(super) fn apply_layout(&mut self) {
        for n in &mut self.graph.nodes {
            n.pos = if n.ghost { None } else { self.layout.pos.get(&n.name).copied() };
        }
    }

    /// Tras cambiar el texto del editor: reanaliza, refresca la línea en edición y, si se pidió, ejecuta el evento.
    fn sync(&mut self) {
        let t = self.ed.text().to_string();
        self.set_text(&t);
        self.rev += 1;
        self.load_cmd();
        self.status = self.ed.status.clone();
        if let Some(r) = self.ed.changed.first() {
            self.goto_line(r.start.max(1));
        }
        if self.live_run {
            self.run_now();
        }
    }
    fn edit_ok(&mut self, ok: bool) -> bool {
        if ok {
            self.sync();
        } else {
            self.status = self.ed.status.clone();
        }
        ok
    }

    /// El vigilante vio texto nuevo en disco.
    pub(super) fn on_disk(&mut self, t: String) {
        match self.ed.disk_changed(t) {
            DiskState::Same => {}
            DiskState::Reloaded => {
                self.layout = Layout::load(&self.path);
                let t = self.ed.text().to_string();
                self.set_text(&t);
                self.rev += 1;
                self.load_cmd();
                self.status = if self.parse_err.is_some() { "recarga con error".into() } else { "guion recargado".into() };
            }
            DiskState::Conflict => self.status = "el fichero cambió en disco: recargar o conservar mis cambios (panel)".into(),
        }
    }

    pub(super) fn save_file(&mut self) -> bool {
        let names: Vec<String> = self.events().into_iter().map(|e| e.0).collect();
        match self.ed.save() {
            Ok(()) => {
                // la disposición solo conserva nodos que existen
                self.layout.pos.retain(|k, _| names.contains(k));
                if let Err(e) = self.layout.save(&self.path) {
                    self.status = format!("guardado, pero la disposición falló: {e}");
                } else {
                    self.status = self.ed.status.clone();
                }
                true
            }
            Err(e) => {
                self.status = format!("no se guardó: {e}");
                false
            }
        }
    }
    pub(super) fn do_undo(&mut self) {
        if self.ed.undo() {
            self.sync();
        }
    }
    pub(super) fn do_redo(&mut self) {
        if self.ed.redo() {
            self.sync();
        }
    }

    // ------------------------------------------------------------------ operaciones sobre eventos

    pub(super) fn op_create_event(&mut self) {
        let name = if self.new_name.trim().is_empty() { fresh_event_name(self.script.as_deref()) } else { self.new_name.trim().to_string() };
        let ok = self.ed.create_event(&name, None);
        if self.edit_ok(ok) {
            self.new_name.clear();
            self.select_event(&name);
            self.rename_for.clear();
        }
    }
    pub(super) fn op_rename(&mut self, old: &str, new: &str) {
        let refs = self.script.as_ref().map_or(0, |s| edit::find_references(s, old).len());
        let ok = self.ed.rename_event(old, new);
        if ok {
            if let Some(p) = self.layout.pos.get(old).copied() {
                self.layout.pos.insert(new.to_string(), p);
            }
        }
        if self.edit_ok(ok) {
            self.status = format!("{} ({refs} referencias actualizadas)", self.ed.status);
            self.select_event(new);
            self.rename_for.clear();
        }
    }
    /// Pide confirmación para borrar un evento.
    pub(super) fn ask_delete(&mut self, name: &str) {
        self.confirm_del = Some(name.to_string());
    }
    pub(super) fn op_delete_confirmed(&mut self) {
        let Some(name) = self.confirm_del.take() else { return };
        let ok = self.ed.delete_event(&name);
        if self.edit_ok(ok) {
            self.status = format!("{} ({} avisos)", self.ed.status, self.ed.warnings.len());
            self.rename_for.clear();
            self.sel_edge = None;
        }
    }
    pub(super) fn op_add_edge(&mut self, from: &str, to: &str, call: bool) {
        if from == to {
            self.status = "una arista necesita dos eventos distintos".into();
            return;
        }
        let kind = if call { EdgeKind::Call } else { EdgeKind::Goto };
        let ek = if call { graph::EdgeKind::Call } else { graph::EdgeKind::Goto };
        let exists = self.graph.edges.iter().any(|e| self.graph.nodes[e.from].name == from && self.graph.nodes[e.to].name == to && e.kind == ek);
        if exists {
            self.status = format!("ya existe {from} -> {to}");
            return;
        }
        let ok = self.ed.add_edge(from, to, &kind);
        self.edit_ok(ok);
    }
    /// Borra la arista seleccionada.
    pub(super) fn op_remove_selected_edge(&mut self) {
        let Some((from, to, k)) = self.sel_edge.clone() else { return };
        let kind = match k {
            graph::EdgeKind::Goto => EdgeKind::Goto,
            graph::EdgeKind::Call => EdgeKind::Call,
            graph::EdgeKind::Choice => {
                let Some((choice, text)) = self.script.as_ref().and_then(|s| choice_edge(s, &from, &to)) else {
                    self.status = "no se encontró la opción del choice de esa arista".into();
                    return;
                };
                EdgeKind::Choice { choice, text }
            }
        };
        let ok = self.ed.remove_edge(&from, &to, &kind);
        if self.edit_ok(ok) {
            self.sel_edge = None;
        }
    }

    // ------------------------------------------------------------------ interacción con el grafo

    fn edge_index(&self) -> Option<usize> {
        let (f, t, k) = self.sel_edge.as_ref()?;
        self.graph.edges.iter().position(|e| self.graph.nodes[e.from].name == *f && self.graph.nodes[e.to].name == *t && e.kind == *k)
    }
    pub(super) fn selected_edge_index(&self) -> Option<usize> {
        self.edge_index()
    }

    /// Ratón sobre el grafo: `m` = cursor en unidades de interfaz, `s` = píxeles por unidad. Usa `self.ptr`.
    ///
    /// Clic en el círculo de un nodo y arrastre hasta otro nodo = arista (`call` con Ctrl o con la casilla, si no `goto`);
    /// clic en un nodo = seleccionarlo y arrastrarlo; clic en una arista = seleccionarla; fondo = desplazar; rueda = zoom.
    pub(super) fn graph_input(&mut self, area: Rect, m: (f32, f32), s: f32, ctrl: bool) {
        let over = area.contains(m.0, m.1);
        let mut view = self.view.unwrap_or_else(|| graph::View::fit(&self.graph, area));
        let p = self.ptr.clone();
        let d = (p.delta.0 / s, p.delta.1 / s);
        let rects = graph::screen_rects(&self.graph, view);
        if p.clicked && over && self.drag.is_none() {
            let port = rects.iter().enumerate().position(|(i, r)| !self.graph.nodes[i].ghost && graph::port_rect(*r).inset(-5.0).contains(m.0, m.1));
            let node = port.or_else(|| rects.iter().position(|r| r.contains(m.0, m.1)));
            if let Some(i) = node {
                let name = self.graph.nodes[i].name.clone();
                self.sel_edge = None;
                if !self.graph.nodes[i].ghost {
                    self.select_event(&name);
                }
                if port.is_some() {
                    let c = graph::port_rect(rects[i]);
                    self.drag = Some(Drag::Connect { from: name, at: (c.x + c.w / 2.0, c.y + c.h / 2.0) });
                } else if !self.graph.nodes[i].ghost {
                    self.drag = Some(Drag::Move(i, name));
                }
            } else if let Some(k) = graph::hit_edge(&self.graph, view, m, 6.0) {
                let e = &self.graph.edges[k];
                self.sel_edge = Some((self.graph.nodes[e.from].name.clone(), self.graph.nodes[e.to].name.clone(), e.kind));
                self.status = format!("arista {} -> {} seleccionada (Supr la borra)", self.graph.nodes[e.from].name, self.graph.nodes[e.to].name);
            } else {
                self.sel_edge = None;
                self.drag = Some(Drag::Pan);
            }
        }
        if let Some(dr) = self.drag.clone() {
            if p.left || p.clicked {
                match dr {
                    Drag::Move(i, _) if i < self.graph.nodes.len() => {
                        if d != (0.0, 0.0) {
                            let (x, y, _, _) = self.graph.node_rect(i);
                            self.graph.nodes[i].pos = Some((x + d.0 / view.zoom, y + d.1 / view.zoom));
                        }
                    }
                    Drag::Connect { from, at } => self.drag = Some(Drag::Connect { from, at: (at.0 + d.0, at.1 + d.1) }),
                    Drag::Pan => {
                        view.pan.0 += d.0;
                        view.pan.1 += d.1;
                    }
                    _ => {}
                }
            } else {
                self.drag = None;
                match dr {
                    Drag::Move(i, name) => {
                        if let Some(Some(pos)) = self.graph.nodes.get(i).map(|n| n.pos) {
                            self.layout.pos.insert(name, pos);
                            if let Err(e) = self.layout.save(&self.path) {
                                self.status = format!("disposición: {e}");
                            }
                        }
                    }
                    Drag::Connect { from, at } => {
                        let to = rects.iter().enumerate().position(|(i, r)| !self.graph.nodes[i].ghost && r.contains(at.0, at.1)).map(|i| self.graph.nodes[i].name.clone());
                        match to {
                            Some(to) => self.op_add_edge(&from, &to, ctrl || self.edge_call),
                            None => self.status = "arista cancelada: suelte sobre otro nodo".into(),
                        }
                    }
                    Drag::Pan => {}
                }
            }
        }
        if over && p.wheel != 0.0 && self.drag.is_none() {
            let z = (view.zoom * 1.12f32.powf(p.wheel)).clamp(0.2, 2.5);
            view.pan = (m.0 - (m.0 - view.pan.0) * z / view.zoom, m.1 - (m.1 - view.pan.1) * z / view.zoom);
            view.zoom = z;
        }
        self.view = Some(view);
    }

    /// Teclas del editor (el shell ya las oculta mientras se escribe en un campo de texto).
    pub(super) fn editor_keys(&mut self, input: &FrameInput) {
        let ctrl = input.held("ctrl");
        if ctrl && input.was_pressed("z") {
            self.do_undo();
        }
        if ctrl && input.was_pressed("y") {
            self.do_redo();
        }
        if !ctrl && input.was_pressed("n") && self.tab != 2 {
            self.op_create_event();
        }
        if input.was_pressed("escape") {
            self.confirm_del = None;
        }
        if input.was_pressed("delete") && self.tab == 1 {
            if self.sel_edge.is_some() {
                self.op_remove_selected_edge();
            } else if let Some(n) = self.sel_event() {
                self.ask_delete(&n);
            }
        }
    }

    // ------------------------------------------------------------------ líneas de un evento

    /// Carga en el campo de texto el comando seleccionado del evento seleccionado.
    pub(super) fn load_cmd(&mut self) {
        self.cmd_text.clear();
        let (Some(sc), Some(name)) = (self.script.clone(), self.sel_event()) else { return };
        let Some(e) = sc.event(&name) else { return };
        self.cmd_sel = self.cmd_sel.min(e.body.len().saturating_sub(1));
        self.cmd_list.selected = self.cmd_sel;
        if let Some(ins) = e.body.get(self.cmd_sel) {
            let line = self.ed.text().lines().nth(ins.line - 1).unwrap_or("");
            let (a, b) = (ins.meta.col.min(line.len()), ins.meta.tokens.last().map_or(line.len(), |t| t.end).min(line.len()));
            self.cmd_text = line.get(a..b).unwrap_or(line.trim()).to_string();
            self.goto_line(ins.line);
        }
    }
    fn refresh_validation(&mut self) {
        let Some(ev) = self.sel_event() else { return };
        let idx = if self.cmd_count() > 0 { Some(self.cmd_sel) } else { None };
        let key = (self.rev, format!("{ev}#{idx:?}"), self.cmd_text.clone());
        if self.val_key.as_ref() == Some(&key) {
            return;
        }
        match validate_command(self.ed.text(), &ev, idx, &self.cmd_text) {
            Ok(w) => {
                self.cmd_err = None;
                self.cmd_warn = w;
            }
            Err(e) => {
                self.cmd_err = Some(e);
                self.cmd_warn.clear();
            }
        }
        self.val_key = Some(key);
    }
    pub(super) fn cmd_count(&self) -> usize {
        self.script.as_ref().zip(self.sel_event()).and_then(|(s, n)| s.event(&n).map(|e| e.body.len())).unwrap_or(0)
    }
    pub(super) fn op_cmd_apply(&mut self) {
        let Some(ev) = self.sel_event() else { return };
        let (i, t) = (self.cmd_sel, self.cmd_text.clone());
        let ok = if self.cmd_count() == 0 { self.ed.insert_command(&ev, 0, &t) } else { self.ed.replace_command(&ev, i, &t) };
        self.edit_ok(ok);
    }
    pub(super) fn op_cmd_insert(&mut self) {
        let Some(ev) = self.sel_event() else { return };
        let at = if self.cmd_count() == 0 { 0 } else { self.cmd_sel + 1 };
        let t = self.cmd_text.clone();
        let ok = self.ed.insert_command(&ev, at, &t);
        if self.edit_ok(ok) {
            self.cmd_sel = at;
            self.load_cmd();
        }
    }
    pub(super) fn op_cmd_delete(&mut self) {
        let Some(ev) = self.sel_event() else { return };
        let ok = self.ed.delete_command(&ev, self.cmd_sel);
        self.edit_ok(ok);
    }
    pub(super) fn op_cmd_move(&mut self, down: bool) {
        let Some(ev) = self.sel_event() else { return };
        let (from, n) = (self.cmd_sel, self.cmd_count());
        let to = if down { from + 1 } else { from.wrapping_sub(1) };
        if to >= n {
            return;
        }
        let ok = self.ed.move_command(&ev, from, to);
        if self.edit_ok(ok) {
            self.cmd_sel = to;
            self.load_cmd();
        }
    }
    /// Ejecuta ya el evento seleccionado (tal como está editado) con el depurador y el estado de prueba.
    pub(super) fn run_now(&mut self) {
        if self.parse_err.is_some() {
            self.status = "no se ejecuta: el guion tiene un error de lectura".into();
            return;
        }
        if let Some(n) = self.sel_event() {
            self.start_debug(&n);
            self.run();
            self.status = format!("{n}: {}", self.status);
        }
    }

    // ------------------------------------------------------------------ panel

    /// Barra de archivo: estado, guardar, deshacer/rehacer y pregunta por conflicto de disco.
    pub(super) fn file_bar(&mut self, p: &mut Panel) {
        p.section(if self.ed.dirty() { "Archivo *" } else { "Archivo" });
        p.dim(&if self.ed.dirty() { "sin guardar".to_string() } else { "guardado".to_string() });
        if self.ed.conflict.is_some() {
            p.lab("DISCO CAMBIO");
            for l in wrap("El fichero cambió fuera del editor.", FIT) {
                p.dim(&l);
            }
            if p.btn("Recargar (pierdo)") {
                if self.ed.resolve_reload() {
                    self.layout = Layout::load(&self.path);
                    self.sync();
                    self.status = self.ed.status.clone();
                }
            }
            if p.btn("Conservar mios") {
                self.ed.resolve_keep();
                self.status = self.ed.status.clone();
            }
        } else if p.btn("Guardar (Ctrl+S)") {
            self.save_file();
        }
        let ul = self.ed.undo_label().map(|l| fit(l, 9)).unwrap_or_default();
        if p.btn(&format!("Deshacer {ul}")) {
            self.do_undo();
        }
        let rl = self.ed.redo_label().map(|l| fit(l, 9)).unwrap_or_default();
        if p.btn(&format!("Rehacer {rl}")) {
            self.do_redo();
        }
        for w in self.ed.warnings.clone().iter().take(2) {
            for l in wrap(&format!("aviso: {w}"), FIT).into_iter().take(2) {
                p.dim(&l);
            }
        }
    }

    /// Operaciones sobre eventos y aristas (pestaña del grafo).
    pub(super) fn graph_ops(&mut self, p: &mut Panel) {
        p.section("Editar grafo");
        p.text_field("Nombre nuevo", &mut self.new_name);
        if p.btn("Crear evento (N)") {
            self.op_create_event();
        }
        let sel = self.sel_event();
        if let Some(sel) = sel.clone() {
            if self.rename_for != sel {
                self.rename_for = sel.clone();
                self.rename_buf = sel.clone();
            }
            p.text_field("Renombrar", &mut self.rename_buf);
            if p.btn("Aplicar nombre") && self.rename_buf != sel {
                let new = self.rename_buf.clone();
                self.op_rename(&sel, &new);
            }
            if self.confirm_del.as_deref() == Some(sel.as_str()) {
                let refs = self.script.as_ref().map_or(Vec::new(), |s| edit::find_references(s, &sel));
                p.lab(&format!("¿Borrar {}?", fit(&sel, 10)));
                if refs.is_empty() {
                    p.dim("sin referencias");
                } else {
                    p.dim(&format!("{} referencias se rompen:", refs.len()));
                    for r in refs.iter().take(3) {
                        p.dim(&fit(&format!("L{} en {}", r.line, r.event), FIT));
                    }
                }
                if p.btn("Si, borrar") {
                    self.op_delete_confirmed();
                }
                if p.btn("Cancelar (Esc)") {
                    self.confirm_del = None;
                }
            } else if p.btn("Borrar evento (Supr)") {
                self.ask_delete(&sel);
            }
        }
        p.checkbox("Arista nueva = call", &mut self.edge_call);
        if let Some((f, t, k)) = self.sel_edge.clone() {
            p.lab(&fit(&format!("{f} > {t}"), FIT));
            p.dim(&format!("tipo {k:?}"));
            if p.btn("Borrar arista") {
                self.op_remove_selected_edge();
            }
        } else {
            p.dim("Arista: arrastre el");
            p.dim("circulo de un nodo");
            p.dim("a otro; clic en una");
            p.dim("arista la selecciona.");
        }
    }

    /// Pestaña «Editar»: lista de líneas del evento seleccionado, campo de texto con validación y disparadores.
    pub(super) fn tab_edit(&mut self, p: &mut Panel) {
        self.file_bar(p);
        p.section("Evento");
        self.event_list(p, 3);
        let Some(ev) = self.sel_event() else {
            p.dim("(sin eventos)");
            return;
        };
        if self.cmd_ctx != ev {
            self.cmd_ctx = ev.clone();
            self.cmd_sel = 0;
            self.load_cmd();
        }
        p.section(&format!("Lineas {}", fit(&ev, 11)));
        let items: Vec<String> = match self.script.as_ref().and_then(|s| s.event(&ev)) {
            Some(e) => e.body.iter().enumerate().map(|(i, ins)| format!("{i}: {}", self.ed.text().lines().nth(ins.line - 1).unwrap_or("").trim())).collect(),
            None => Vec::new(),
        };
        if items.is_empty() {
            p.dim("(sin comandos)");
        } else if p.list(&fits(items), &mut self.cmd_list, 5) != ListEvent::None {
            self.cmd_sel = self.cmd_list.selected;
            self.load_cmd();
        }
        p.text_field("Comando (texto)", &mut self.cmd_text);
        self.refresh_validation();
        match self.cmd_err.clone() {
            Some(e) => {
                p.lab("ERROR (ver abajo)");
                for l in wrap(&e, FIT).into_iter().take(2) {
                    p.dim(&l);
                }
            }
            None => {
                p.dim("comando valido");
                for w in self.cmd_warn.clone().iter().take(1) {
                    for l in wrap(&format!("aviso: {w}"), FIT).into_iter().take(2) {
                        p.dim(&l);
                    }
                }
            }
        }
        let ok = self.cmd_err.is_none();
        if p.btn("Aplicar a la linea") && ok {
            self.op_cmd_apply();
        }
        if p.btn("Insertar debajo") && ok {
            self.op_cmd_insert();
        }
        if p.btn("Borrar linea") {
            self.op_cmd_delete();
        }
        if p.btn("Subir") {
            self.op_cmd_move(false);
        }
        if p.btn("Bajar") {
            self.op_cmd_move(true);
        }
        p.dim("Plantillas:");
        let names: Vec<String> = TEMPLATES.iter().map(|t| t.0.to_string()).collect();
        if p.list(&names, &mut self.tmpl_list, 3) != ListEvent::None {
            self.cmd_text = TEMPLATES[self.tmpl_list.selected.min(TEMPLATES.len() - 1)].1.to_string();
        }
        p.section("Disparadores");
        let whens: Vec<(WhenKind, String)> = self.script.as_ref().and_then(|s| s.event(&ev)).map_or(Vec::new(), |e| e.whens.iter().map(|w| (w.kind, w.name.clone())).collect());
        if whens.is_empty() {
            p.dim("(sin when)");
        } else if p.list(&fits(whens.iter().map(|w| format!("{} {}", w.0.word(), w.1)).collect()), &mut self.when_list, 3) != ListEvent::None {
            let w = &whens[self.when_list.selected.min(whens.len() - 1)];
            self.when_kind = WHEN_KINDS.iter().position(|k| *k == w.0).unwrap_or(0);
            self.when_name = w.1.clone();
        }
        if p.btn(&format!("Tipo: {}", WHEN_KINDS[self.when_kind % 4].word())) {
            self.when_kind = (self.when_kind + 1) % WHEN_KINDS.len();
        }
        p.text_field("Nombre del when", &mut self.when_name);
        let (k, n) = (WHEN_KINDS[self.when_kind % 4], self.when_name.trim().to_string());
        let wi = self.when_list.selected;
        if p.btn("Anadir when") && !n.is_empty() {
            let ok = self.ed.apply(edit::add_when(self.ed.text(), &ev, k, &n), "añadir when");
            self.edit_ok(ok);
        }
        if p.btn("Cambiar when sel.") && !n.is_empty() && wi < whens.len() {
            let ok = self.ed.apply(edit::set_when(self.ed.text(), &ev, wi, k, &n), "cambiar when");
            self.edit_ok(ok);
        }
        if p.btn("Quitar when sel.") && wi < whens.len() {
            let ok = self.ed.apply(edit::remove_when(self.ed.text(), &ev, wi), "quitar when");
            self.edit_ok(ok);
        }
        p.section("Probar");
        if p.btn("Ejecutar ya") {
            self.run_now();
        }
        p.checkbox("Ejecutar al editar", &mut self.live_run);
        let n = self.dbg.log.len();
        for l in self.dbg.log[n.saturating_sub(2)..].iter() {
            p.dim(&fit(l, FIT));
        }
    }

    // ------------------------------------------------------------------ banderas

    /// Aplica una operación de edición de texto plano (para `--edit` y pruebas). Formato, campos separados por `:`:
    /// `new:NOMBRE`, `rename:A>B`, `delete:NOMBRE`, `edge:A>B[:call]`, `unedge:A>B[:call|choice]`, `cmd+:EVENTO:IDX:TEXTO`,
    /// `cmd=:EVENTO:IDX:TEXTO`, `cmd-:EVENTO:IDX`, `cmdmv:EVENTO:DE:A`, `when+:EVENTO:TIPO:NOMBRE`, `when-:EVENTO:IDX`,
    /// `pos:NOMBRE:X:Y`, `save`, `undo`, `redo`.
    pub fn apply_edit_op(&mut self, op: &str) -> Result<(), String> {
        let f: Vec<&str> = op.splitn(4, ':').collect();
        let num = |s: Option<&&str>| -> Result<usize, String> { s.and_then(|x| x.trim().parse().ok()).ok_or_else(|| format!("{op}: índice no válido")) };
        let arrow = |s: Option<&&str>| -> Result<(String, String), String> {
            s.and_then(|x| x.split_once('>')).map(|(a, b)| (a.trim().to_string(), b.trim().to_string())).ok_or_else(|| format!("{op}: use A>B"))
        };
        let ok = match f[0] {
            "new" => {
                self.new_name = f.get(1).unwrap_or(&"").to_string();
                self.op_create_event();
                true
            }
            "rename" => {
                let (a, b) = arrow(f.get(1))?;
                self.op_rename(&a, &b);
                true
            }
            "delete" => {
                self.ask_delete(f.get(1).unwrap_or(&""));
                self.op_delete_confirmed();
                true
            }
            "edge" | "unedge" => {
                let (a, b) = arrow(f.get(1))?;
                let how = f.get(2).copied().unwrap_or("goto");
                if f[0] == "edge" {
                    self.op_add_edge(&a, &b, how == "call");
                } else {
                    let k = match how {
                        "call" => graph::EdgeKind::Call,
                        "choice" => graph::EdgeKind::Choice,
                        _ => graph::EdgeKind::Goto,
                    };
                    self.sel_edge = Some((a, b, k));
                    self.op_remove_selected_edge();
                }
                true
            }
            "cmd+" | "cmd=" => {
                let (ev, i, t) = (f.get(1).ok_or("falta evento")?.to_string(), num(f.get(2))?, f.get(3).ok_or("falta texto")?.to_string());
                let ok = if f[0] == "cmd+" { self.ed.insert_command(&ev, i, &t) } else { self.ed.replace_command(&ev, i, &t) };
                self.edit_ok(ok)
            }
            "cmd-" => {
                let ok = self.ed.delete_command(f.get(1).ok_or("falta evento")?, num(f.get(2))?);
                self.edit_ok(ok)
            }
            "cmdmv" => {
                let rest: Vec<&str> = op.splitn(4, ':').collect();
                let ok = self.ed.move_command(rest.get(1).ok_or("falta evento")?, num(rest.get(2))?, num(rest.get(3))?);
                self.edit_ok(ok)
            }
            "when+" => {
                let (ev, k, n) = (f.get(1).ok_or("falta evento")?.to_string(), f.get(2).ok_or("falta tipo")?, f.get(3).ok_or("falta nombre")?.to_string());
                let kind = WHEN_KINDS.iter().copied().find(|w| w.word() == *k).ok_or_else(|| format!("tipo de when desconocido: {k}"))?;
                let ok = self.ed.apply(edit::add_when(self.ed.text(), &ev, kind, &n), "añadir when");
                self.edit_ok(ok)
            }
            "when-" => {
                let (ev, i) = (f.get(1).ok_or("falta evento")?.to_string(), num(f.get(2))?);
                let ok = self.ed.apply(edit::remove_when(self.ed.text(), &ev, i), "quitar when");
                self.edit_ok(ok)
            }
            "pos" => {
                let r: Vec<&str> = op.split(':').collect();
                let (x, y) = (r.get(2).and_then(|v| v.parse::<f32>().ok()), r.get(3).and_then(|v| v.parse::<f32>().ok()));
                let (Some(x), Some(y)) = (x, y) else { return Err(format!("{op}: use pos:NOMBRE:X:Y")) };
                self.layout.pos.insert(r[1].to_string(), (x, y));
                self.apply_layout();
                self.layout.save(&self.path)?;
                true
            }
            "save" => {
                self.save_file()
            }
            "undo" => {
                self.do_undo();
                true
            }
            "redo" => {
                self.do_redo();
                true
            }
            _ => {
                let first = op.split_whitespace().next().unwrap_or("");
                if op.contains(char::is_whitespace) && KNOWN_OPS.contains(&first) {
                    let fixed: Vec<&str> = op.split_whitespace().collect();
                    return Err(format!("`{op}`: los campos de --edit se separan con ':' y no con espacios; pruebe `{}`", fixed.join(":")));
                }
                return Err(format!("operación de edición desconocida: {op} (use new, rename, delete, edge, unedge, cmd+, cmd=, cmd-, cmdmv, when+, when-, pos, save, undo, redo; vea viewer --help)"));
            }
        };
        if ok {
            Ok(())
        } else {
            Err(self.status.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Pointer;
    use std::path::PathBuf;

    const SRC: &str = "# Guion sintetico\r\ndefine var monedas 0\n\n# entrada\nevent inicio  # primero\n  when enter taller\n  say \"Ana\" \"Hola\"   # saludo\n  call tienda\n\n\t# tienda\nevent tienda\n  when interact mostrador\n  say \"T\" \"Pase\"\nevent solo\n  say \"\" \"x\"\n";

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("viewer_ops_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("g.ev")
    }
    fn open(tag: &str) -> (EventsViewer, PathBuf) {
        let p = tmp(tag);
        std::fs::write(&p, SRC).unwrap();
        let mut v = EventsViewer::default();
        v.open_path(&p, SRC);
        (v, p)
    }
    fn lines(s: &str) -> Vec<String> {
        s.split_inclusive('\n').map(str::to_string).collect()
    }
    fn click(v: &mut EventsViewer, at: (f32, f32), left: bool, clicked: bool, delta: (f32, f32)) {
        v.ptr = Pointer { cursor: at, clicked, left, ctrl: false, wheel: 0.0, delta };
    }
    const AREA: Rect = Rect { x: 0.0, y: 0.0, w: 800.0, h: 500.0 };

    #[test]
    fn crear_renombrar_arista_borrar_y_guardar_ida_y_vuelta() {
        let (mut v, p) = open("rt");
        v.apply_edit_op("new:final").unwrap();
        assert_eq!(v.events().last().unwrap().0, "final");
        v.apply_edit_op("rename:tienda>comercio").unwrap();
        assert!(v.status.contains("1 referencias"), "{}", v.status);
        v.apply_edit_op("edge:solo>final").unwrap();
        v.apply_edit_op("edge:solo>comercio:call").unwrap();
        assert!(v.graph.edges.iter().any(|e| v.graph.nodes[e.from].name == "solo" && v.graph.nodes[e.to].name == "final"));
        v.apply_edit_op("unedge:solo>comercio:call").unwrap();
        v.apply_edit_op("cmd=:solo:0:say \"\" \"editado\"").unwrap();
        v.apply_edit_op("when+:solo:trigger:caja").unwrap();
        // borrar con referencias avisa
        v.ask_delete("comercio");
        v.op_delete_confirmed();
        assert!(!v.ed.warnings.is_empty(), "la referencia call tienda queda rota");
        v.apply_edit_op("undo").unwrap();
        assert_eq!(v.events().iter().any(|e| e.0 == "comercio"), true);
        v.apply_edit_op("save").unwrap();
        let out = std::fs::read_to_string(&p).unwrap();
        assert_eq!(out, v.ed.text());
        // los comentarios y el \r\n de la cabecera siguen byte a byte
        assert!(out.starts_with("# Guion sintetico\r\ndefine var monedas 0\n\n# entrada\nevent inicio  # primero\n  when enter taller\n  say \"Ana\" \"Hola\"   # saludo\n  call comercio\n\n\t# tienda\nevent comercio\n"), "{out}");
        // relee: el guion guardado parsea y tiene lo editado
        let sc = events::Script::parse(&out).unwrap();
        assert!(sc.event("final").is_some() && sc.event("solo").unwrap().whens.len() == 1);
        // diff de líneas: solo las tocadas
        let (a, b) = (lines(SRC), lines(&out));
        let same_prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        assert!(same_prefix >= 7, "el comienzo no cambió: {same_prefix}");
        assert!(std::fs::read_to_string(format!("{}.bak", p.display())).unwrap() == SRC);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn atajos_de_deshacer_rehacer() {
        let (mut v, p) = open("keys");
        v.apply_edit_op("new:uno").unwrap();
        assert!(v.ed.dirty());
        let mut inp = FrameInput::default();
        inp.set_held("ctrl", true);
        inp.pressed.push("z".into());
        v.editor_keys(&inp);
        assert_eq!(v.ed.text(), SRC);
        assert!(v.events().iter().all(|e| e.0 != "uno"));
        inp.pressed = vec!["y".into()];
        v.editor_keys(&inp);
        assert!(v.events().iter().any(|e| e.0 == "uno"));
        let mut n = FrameInput::default();
        n.pressed.push("n".into());
        v.editor_keys(&n);
        assert!(v.events().iter().any(|e| e.0 == "evento_nuevo"));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn arrastrar_nodo_guarda_posicion_en_el_fichero_lateral() {
        let (mut v, p) = open("drag");
        click(&mut v, (0.0, 0.0), false, false, (0.0, 0.0));
        v.graph_input(AREA, (0.0, 0.0), 1.0, false);
        let view = v.view.unwrap();
        let rects = graph::screen_rects(&v.graph, view);
        let i = v.graph.index_of("solo").unwrap();
        let c = (rects[i].x + 20.0, rects[i].y + 10.0);
        let (x0, y0, _, _) = v.graph.node_rect(i);
        click(&mut v, c, true, true, (0.0, 0.0));
        v.graph_input(AREA, c, 1.0, false);
        click(&mut v, c, true, false, (60.0, 30.0));
        v.graph_input(AREA, c, 1.0, false);
        click(&mut v, c, false, false, (0.0, 0.0));
        v.graph_input(AREA, c, 1.0, false);
        let (x1, y1, _, _) = v.graph.node_rect(i);
        assert!((x1 - x0 - 60.0 / view.zoom).abs() < 0.01 && (y1 - y0 - 30.0 / view.zoom).abs() < 0.01, "{x0},{y0} -> {x1},{y1}");
        assert_eq!(v.sel_event().as_deref(), Some("solo"));
        // fichero lateral con la posición; el .ev intacto
        let lay = std::fs::read_to_string(Layout::path_for(&p)).unwrap();
        assert!(lay.starts_with("evlayout 1\n") && lay.contains("node solo "), "{lay}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), SRC);
        // reabrir recupera la posición
        let mut w = EventsViewer::default();
        w.open_path(&p, SRC);
        let j = w.graph.index_of("solo").unwrap();
        assert_eq!(w.graph.nodes[j].pos, Some((x1, y1)));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn arrastrar_del_puerto_crea_arista_y_clic_en_arista_la_borra() {
        let (mut v, p) = open("edge");
        v.graph_input(AREA, (0.0, 0.0), 1.0, false);
        let view = v.view.unwrap();
        let rects = graph::screen_rects(&v.graph, view);
        let (a, b) = (v.graph.index_of("solo").unwrap(), v.graph.index_of("tienda").unwrap());
        let port = graph::port_rect(rects[a]);
        let pc = (port.x + port.w / 2.0, port.y + port.h / 2.0);
        let target = (rects[b].x + rects[b].w / 2.0, rects[b].y + rects[b].h / 2.0);
        click(&mut v, pc, true, true, (target.0 - pc.0, target.1 - pc.1));
        v.graph_input(AREA, pc, 1.0, false);
        assert!(matches!(v.drag, Some(Drag::Connect { .. })));
        click(&mut v, target, false, false, (0.0, 0.0));
        v.graph_input(AREA, target, 1.0, false);
        let k = v.graph.edges.iter().position(|e| e.from == v.graph.index_of("solo").unwrap() && e.to == v.graph.index_of("tienda").unwrap()).expect("arista creada");
        assert!(v.ed.text().contains("goto tienda"));
        // clic sobre la arista
        let view = v.view.unwrap();
        let rects = graph::screen_rects(&v.graph, view);
        let pts = graph::edge_points(&v.graph, &rects, k, view.zoom);
        let mid = ((pts[1].0 + pts[2].0) / 2.0, (pts[1].1 + pts[2].1) / 2.0);
        click(&mut v, mid, true, true, (0.0, 0.0));
        v.graph_input(AREA, mid, 1.0, false);
        click(&mut v, mid, false, false, (0.0, 0.0));
        v.graph_input(AREA, mid, 1.0, false);
        assert!(v.sel_edge.is_some(), "{:?}", v.status);
        let mut d = FrameInput::default();
        d.pressed.push("delete".into());
        v.tab = 1;
        v.editor_keys(&d);
        assert!(!v.ed.text().contains("goto tienda"));
        assert!(v.sel_edge.is_none());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn conflicto_de_recarga_con_cambios_propios() {
        let (mut v, p) = open("conf");
        v.apply_edit_op("new:propio").unwrap();
        let ajeno = SRC.replace("Hola", "Buenas");
        v.on_disk(ajeno.clone());
        assert!(v.ed.conflict.is_some() && v.status.contains("cambió en disco"), "{}", v.status);
        assert!(v.events().iter().any(|e| e.0 == "propio"), "no se pierde lo editado");
        v.save_file();
        assert!(v.status.starts_with("no se guardó"), "{}", v.status);
        // recargar descarta lo propio y adopta el disco
        assert!(v.ed.resolve_reload());
        v.sync();
        assert!(v.events().iter().all(|e| e.0 != "propio"));
        assert_eq!(v.ed.text(), ajeno);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn comando_en_edicion_se_valida_y_ejecutar_ya_usa_el_depurador() {
        let (mut v, p) = open("val");
        v.cmd_ctx = "inicio".into();
        v.select_event("inicio");
        v.cmd_sel = 0;
        v.load_cmd();
        assert_eq!(v.cmd_text, "say \"Ana\" \"Hola\"", "sin sangría ni comentario final");
        v.cmd_text = "choice \"x\"".into();
        v.refresh_validation();
        let e = v.cmd_err.clone().expect("error");
        assert!(!e.is_empty(), "{e}");
        v.cmd_text = "set var monedas 7".into();
        v.refresh_validation();
        assert!(v.cmd_err.is_none());
        v.op_cmd_insert();
        assert!(v.ed.text().contains("  set var monedas 7"), "{}", v.ed.text());
        v.run_now();
        assert!(v.status.starts_with("inicio:") && v.status.contains("esperando"), "{}", v.status);
        v.step();
        v.run();
        assert_eq!(v.store.get_int("monedas"), Some(7));
        v.op_cmd_move(true);
        assert!(v.ed.can_undo());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }
}
