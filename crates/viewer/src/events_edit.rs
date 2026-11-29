//! Lógica del editor gráfico de guiones, sin ventana ni GPU (se prueba con tests normales).
//!
//! * [`Editor`]: el texto del `.ev` con su historial ([`events::UndoStack`]), las operaciones de edición (que se delegan
//!   SIEMPRE en [`events::edit`], así que comentarios, sangrías y finales de línea no se pierden), el guardado atómico
//!   (fichero temporal en la misma carpeta + `rename`), la copia de seguridad `.bak` y la detección de cambios hechos
//!   en disco mientras se edita ([`DiskState`]).
//! * [`Layout`]: posiciones de los nodos del grafo. Viven en un fichero lateral de texto `FICHERO.ev.layout`
//!   (formato `evlayout 1` + líneas `node NOMBRE X Y`), nunca dentro del `.ev`.
//! * [`choice_edge`], [`validate_command`] y plantillas de comandos para la lista de líneas del evento.
use events::{edit, Cmd, Edit, EditError, EdgeKind, Script, UndoStack};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- disposición lateral

/// Posiciones de nodos guardadas aparte del guion.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub pos: BTreeMap<String, (f32, f32)>,
}

impl Layout {
    /// Ruta del fichero lateral de un guion: `a.ev` -> `a.ev.layout`.
    pub fn path_for(ev: &Path) -> PathBuf {
        let mut s = ev.as_os_str().to_os_string();
        s.push(".layout");
        PathBuf::from(s)
    }
    /// Lee el formato de texto; las líneas desconocidas o rotas se ignoran (un fichero lateral nunca debe impedir abrir el guion).
    pub fn parse(text: &str) -> Layout {
        let mut l = Layout::default();
        for line in text.lines() {
            let t: Vec<&str> = line.split_whitespace().collect();
            if let ["node", name, x, y] = t.as_slice() {
                if let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>()) {
                    if x.is_finite() && y.is_finite() {
                        l.pos.insert((*name).to_string(), (x, y));
                    }
                }
            }
        }
        l
    }
    pub fn to_text(&self) -> String {
        let mut s = String::from("evlayout 1\n");
        for (n, (x, y)) in &self.pos {
            s += &format!("node {n} {x} {y}\n");
        }
        s
    }
    /// Carga el fichero lateral (vacío si no existe o no se puede leer).
    pub fn load(ev: &Path) -> Layout {
        std::fs::read_to_string(Layout::path_for(ev)).map(|t| Layout::parse(&t)).unwrap_or_default()
    }
    /// Guarda de forma atómica. Sin posiciones borra el fichero lateral.
    pub fn save(&self, ev: &Path) -> Result<(), String> {
        let p = Layout::path_for(ev);
        if self.pos.is_empty() {
            return match std::fs::remove_file(&p) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("{}: {e}", p.display())),
            };
        }
        write_atomic(&p, self.to_text().as_bytes())
    }
    pub fn rename(&mut self, old: &str, new: &str) {
        if let Some(p) = self.pos.remove(old) {
            self.pos.insert(new.to_string(), p);
        }
    }
    pub fn remove(&mut self, name: &str) {
        self.pos.remove(name);
    }
}

/// Ruta libre para la copia de seguridad de `path`: `FICHERO.bak`, y si existe `FICHERO.bak.1`, `.bak.2`...
pub fn next_backup_path(path: &Path) -> PathBuf {
    let with = |suffix: String| {
        let mut o = path.as_os_str().to_os_string();
        o.push(suffix);
        PathBuf::from(o)
    };
    let first = with(".bak".into());
    if !first.exists() {
        return first;
    }
    (1u32..).map(|n| with(format!(".bak.{n}"))).find(|p| !p.exists()).expect("hay un número libre")
}

/// Copia `path` a la siguiente ruta libre de [`next_backup_path`] (nunca sobrescribe una copia previa) y la devuelve.
pub fn backup_numbered(path: &Path) -> Result<PathBuf, String> {
    let b = next_backup_path(path);
    std::fs::copy(path, &b).map_err(|e| format!("copia de seguridad {}: {e}", b.display()))?;
    Ok(b)
}

/// Escritura atómica: fichero temporal junto al destino, `sync_all` y `rename`.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let r = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    r.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

// ---------------------------------------------------------------- editor

/// Qué pasó al comparar el disco con lo que el editor conocía.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskState {
    /// Igual (por ejemplo, es nuestro propio guardado).
    Same,
    /// Cambió y no había cambios sin guardar: se adoptó el texto nuevo (el historial se reinicia).
    Reloaded,
    /// Cambió y había cambios sin guardar: hay que preguntar ([`Editor::conflict`]).
    Conflict,
}

/// Texto editable de un `.ev` con historial, guardado y detección de conflictos.
pub struct Editor {
    pub path: PathBuf,
    undo: UndoStack,
    /// Último contenido conocido del fichero en disco.
    disk: String,
    backup_done: bool,
    /// Texto que apareció en disco mientras había cambios sin guardar.
    pub conflict: Option<String>,
    /// Líneas (desde 1) tocadas por la última edición, para resaltarlas.
    pub changed: Vec<std::ops::Range<usize>>,
    /// Avisos de la última edición (referencias rotas, etc.).
    pub warnings: Vec<String>,
    pub status: String,
}

impl Editor {
    pub fn new(path: &Path, text: &str) -> Editor {
        Editor { path: path.to_path_buf(), undo: UndoStack::new(text), disk: text.to_string(), backup_done: false, conflict: None, changed: Vec::new(), warnings: Vec::new(), status: String::new() }
    }
    pub fn text(&self) -> &str {
        self.undo.text()
    }
    /// ¿Hay cambios sin guardar?
    pub fn dirty(&self) -> bool {
        self.undo.text() != self.disk
    }
    pub fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.undo_label()
    }
    pub fn redo_label(&self) -> Option<&str> {
        self.undo.redo_label()
    }
    pub fn undo_len(&self) -> usize {
        self.undo.undo_len()
    }

    /// Aplica el resultado de una función de [`events::edit`]. `true` si el texto cambió. Un error se deja en `status`.
    pub fn apply(&mut self, r: Result<Edit, EditError>, label: &str) -> bool {
        match r {
            Ok(e) => {
                self.warnings = e.avisos.clone();
                self.changed = e.rangos_cambiados.clone();
                let ch = self.undo.apply(&e, label);
                self.status = if ch { label.to_string() } else { format!("{label}: sin cambios") };
                if ch && !self.warnings.is_empty() {
                    self.status = format!("{label} ({} avisos)", self.warnings.len());
                }
                ch
            }
            Err(e) => {
                self.status = format!("{label}: {e}");
                false
            }
        }
    }
    pub fn undo(&mut self) -> bool {
        let l = self.undo.undo_label().map(str::to_string);
        let ok = self.undo.undo();
        if ok {
            self.changed.clear();
            self.warnings.clear();
            self.status = format!("deshecho: {}", l.unwrap_or_default());
        }
        ok
    }
    pub fn redo(&mut self) -> bool {
        let l = self.undo.redo_label().map(str::to_string);
        let ok = self.undo.redo();
        if ok {
            self.changed.clear();
            self.warnings.clear();
            self.status = format!("rehecho: {}", l.unwrap_or_default());
        }
        ok
    }

    // --- operaciones con nombre (todas pasan por events::edit)
    pub fn create_event(&mut self, name: &str, before: Option<&str>) -> bool {
        let r = edit::create_event(self.text(), name, before);
        self.apply(r, &format!("crear evento {name}"))
    }
    pub fn rename_event(&mut self, old: &str, new: &str) -> bool {
        let r = edit::rename_event(self.text(), old, new);
        self.apply(r, &format!("renombrar {old} -> {new}"))
    }
    pub fn delete_event(&mut self, name: &str) -> bool {
        let r = edit::delete_event(self.text(), name);
        self.apply(r, &format!("borrar evento {name}"))
    }
    pub fn add_edge(&mut self, from: &str, to: &str, kind: &EdgeKind) -> bool {
        let r = edit::add_edge(self.text(), from, to, kind);
        self.apply(r, &format!("arista {from} -> {to}"))
    }
    pub fn remove_edge(&mut self, from: &str, to: &str, kind: &EdgeKind) -> bool {
        let r = edit::remove_edge(self.text(), from, to, kind);
        self.apply(r, &format!("quitar arista {from} -> {to}"))
    }
    pub fn insert_command(&mut self, ev: &str, index: usize, text: &str) -> bool {
        let r = edit::insert_command(self.text(), ev, index, text);
        self.apply(r, "insertar comando")
    }
    pub fn replace_command(&mut self, ev: &str, index: usize, text: &str) -> bool {
        let r = edit::replace_command(self.text(), ev, index, text);
        self.apply(r, "editar comando")
    }
    pub fn delete_command(&mut self, ev: &str, index: usize) -> bool {
        let r = edit::delete_command(self.text(), ev, index);
        self.apply(r, "borrar comando")
    }
    pub fn move_command(&mut self, ev: &str, from: usize, to: usize) -> bool {
        let r = edit::move_command(self.text(), ev, from, to);
        self.apply(r, "mover comando")
    }

    // --- disco
    /// Escribe el texto actual. Se niega (sin crear `.bak` ni tocar el fichero) si hay un conflicto pendiente, si el
    /// guion no parsea o si no hay cambios respecto al disco. La primera vez real de la sesión copia el contenido
    /// previo con [`backup_numbered`] (`FICHERO.bak`, `.bak.1`, ... sin borrar nunca una copia existente).
    pub fn save(&mut self) -> Result<(), String> {
        if self.conflict.is_some() {
            return Err("el fichero cambió en disco: elija recargar o conservar mis cambios".into());
        }
        if let Err(e) = Script::parse(self.text()) {
            return Err(format!("guion con errores: no se guarda (línea {}: {})", e.line, e.msg));
        }
        if !self.dirty() {
            return Err("nada que guardar".into());
        }
        if !self.backup_done && self.path.exists() {
            backup_numbered(&self.path)?;
        }
        self.backup_done = true;
        write_atomic(&self.path, self.text().as_bytes())?;
        self.disk = self.text().to_string();
        self.status = format!("guardado {}", self.path.display());
        Ok(())
    }
    /// El vigilante vio texto nuevo en disco.
    pub fn disk_changed(&mut self, t: String) -> DiskState {
        if t == self.disk {
            return DiskState::Same;
        }
        if !self.dirty() {
            self.undo = UndoStack::new(t.clone());
            self.disk = t;
            self.conflict = None;
            self.changed.clear();
            return DiskState::Reloaded;
        }
        if t == self.text() {
            // el disco ya coincide con lo editado
            self.disk = t;
            return DiskState::Same;
        }
        self.conflict = Some(t);
        DiskState::Conflict
    }
    /// Conflicto: descarta mis cambios y toma el disco.
    pub fn resolve_reload(&mut self) -> bool {
        let Some(t) = self.conflict.take() else { return false };
        self.undo = UndoStack::new(t.clone());
        self.disk = t;
        self.changed.clear();
        self.status = "recargado desde disco (cambios propios descartados)".into();
        true
    }
    /// Conflicto: conserva mis cambios; el próximo guardado sobrescribe el disco (y vuelve a hacer copia `.bak` del texto ajeno).
    pub fn resolve_keep(&mut self) -> bool {
        let Some(t) = self.conflict.take() else { return false };
        self.disk = t;
        self.backup_done = false;
        self.status = "cambios propios conservados: al guardar se sobrescribe el disco".into();
        true
    }
}

// ---------------------------------------------------------------- líneas de un evento

/// Plantillas de comando para el botón «+» de la lista de líneas (el texto va al campo y se edita antes de insertar).
pub const TEMPLATES: [(&str, &str); 9] = [
    ("say", "say \"Quien\" \"Texto\""),
    ("choice", "choice \"Pregunta\" si=etiqueta no=otra"),
    ("set", "set var nombre 1"),
    ("add", "add var nombre 1"),
    ("give", "give objeto 1"),
    ("take", "take objeto 1"),
    ("wait", "wait 1.0"),
    ("goto", "goto evento"),
    ("juego", "orden_de_juego argumento"),
];

/// Valida un comando que se está escribiendo sin tocar el texto: `index` = `Some(i)` sustituye `body[i]`, `None` inserta al
/// final. Devuelve los avisos de validación si es correcto, o el error (con su línea) si no.
pub fn validate_command(text: &str, event: &str, index: Option<usize>, cmd: &str) -> Result<Vec<String>, String> {
    if cmd.trim().is_empty() {
        return Err("comando vacío".into());
    }
    let r = match index {
        Some(i) => edit::replace_command(text, event, i, cmd),
        None => {
            let n = Script::parse(text).ok().and_then(|s| s.event(event).map(|e| e.body.len())).unwrap_or(0);
            edit::insert_command(text, event, n, cmd)
        }
    };
    // línea del fichero donde caería el comando (para dar el error con línea)
    let line = Script::parse(text).ok().and_then(|s| {
        let e = s.event(event)?;
        Some(match index {
            Some(i) => e.body.get(i).map_or(e.meta.end_line, |x| x.line),
            None => e.meta.end_line + 1,
        })
    });
    r.map(|e| e.avisos).map_err(|e| {
        let at = line.map_or(String::new(), |l| format!("línea {l}: "));
        match e {
            EditError::Reparse(s) => format!("línea {}: {}", s.line, s.msg),
            EditError::BadCommand(_) => {
                // se reparsea el comando suelto para dar el motivo concreto
                match Script::parse(&format!("event _t\n  {}\n", cmd.trim())) {
                    Err(s) => format!("{at}{}", s.msg),
                    Ok(_) => format!("{at}no es un único comando válido"),
                }
            }
            e => format!("{at}{e}"),
        }
    })
}

/// Para una arista `Choice` del grafo (`from -> to`), la opción que la origina: (índice del `choice`, texto de la opción).
pub fn choice_edge(sc: &Script, from: &str, to: &str) -> Option<(usize, String)> {
    let ev = sc.event(from)?;
    for (ci, ins) in ev.body.iter().enumerate() {
        let Cmd::Choice { options, .. } = &ins.cmd else { continue };
        for (text, label) in options {
            let Some(&start) = ev.labels.get(label) else { continue };
            for x in ev.body.iter().skip(start) {
                match &x.cmd {
                    Cmd::Goto { target, .. } | Cmd::Call { event: target, .. } if target == to => return Some((ci, text.clone())),
                    Cmd::Take { otherwise: Some(t), .. } if t == to => return Some((ci, text.clone())),
                    Cmd::End { cond: None } | Cmd::Goto { cond: None, .. } => break,
                    _ => {}
                }
            }
        }
    }
    None
}

/// Nombre libre para un evento nuevo (`evento_nuevo`, `evento_nuevo2`, ...).
pub fn fresh_event_name(sc: Option<&Script>) -> String {
    let taken = |n: &str| sc.is_some_and(|s| s.event(n).is_some());
    let mut n = "evento_nuevo".to_string();
    let mut k = 2;
    while taken(&n) {
        n = format!("evento_nuevo{k}");
        k += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "# cabecera\r\ndefine var x 0\n\n# primero\nevent a  # trailing\n  when enter m\n  say \"A\" \"hola\"   # nota\n  goto b\n\n# segundo\nevent b\n  say \"B\" \"adios\"\n";

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("viewer_edit_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("t.ev")
    }

    #[test]
    fn layout_ida_y_vuelta_y_tolerancia() {
        let mut l = Layout::default();
        l.pos.insert("a".into(), (10.5, -3.0));
        l.pos.insert("b".into(), (0.0, 7.0));
        assert_eq!(Layout::parse(&l.to_text()), l);
        let m = Layout::parse("evlayout 1\nnode a 1 2\nbasura\nnode b x y\nnode c 3\nnode d NaN 1\n");
        assert_eq!(m.pos.len(), 1);
        let p = tmp("layout");
        l.save(&p).unwrap();
        assert!(Layout::path_for(&p).ends_with("t.ev.layout"));
        assert_eq!(Layout::load(&p), l);
        assert!(!p.exists(), "el .ev no se crea ni se toca");
        l.rename("a", "z");
        assert!(l.pos.contains_key("z") && !l.pos.contains_key("a"));
        l.remove("z");
        l.remove("b");
        l.save(&p).unwrap();
        assert!(!Layout::path_for(&p).exists(), "sin posiciones se borra");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn guardar_rechaza_guion_roto_y_sin_cambios_sin_tocar_nada() {
        let p = tmp("rechazo");
        std::fs::write(&p, SRC).unwrap();
        let mut ed = Editor::new(&p, SRC);
        assert_eq!(ed.save().unwrap_err(), "nada que guardar");
        let roto = "event a\n  say \"sin cerrar\n";
        assert!(Script::parse(roto).is_err(), "el texto de prueba debe ser un guion roto");
        let mut ed2 = Editor::new(&p, roto);
        let e = ed2.save().unwrap_err();
        assert!(e.contains("guion con errores"), "{e}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), SRC);
        assert!(!PathBuf::from(format!("{}.bak", p.display())).exists());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn bak_numerados_sin_borrar_ninguno() {
        let p = tmp("numerados");
        std::fs::write(&p, "uno").unwrap();
        let b = |n: &str| PathBuf::from(format!("{}.bak{n}", p.display()));
        assert_eq!(backup_numbered(&p).unwrap(), b(""));
        std::fs::write(&p, "dos").unwrap();
        assert_eq!(backup_numbered(&p).unwrap(), b(".1"));
        assert_eq!(backup_numbered(&p).unwrap(), b(".2"));
        assert_eq!(std::fs::read_to_string(b("")).unwrap(), "uno");
        assert_eq!(std::fs::read_to_string(b(".1")).unwrap(), "dos");
        // sesion nueva: no pisa el .bak existente y crea .bak.3
        std::fs::write(&p, SRC).unwrap();
        let mut ed = Editor::new(&p, SRC);
        assert!(ed.replace_command("b", 0, "say \"B\" \"otro\""));
        ed.save().unwrap();
        assert_eq!(std::fs::read_to_string(b(".3")).unwrap(), SRC);
        assert_eq!(std::fs::read_to_string(b("")).unwrap(), "uno");
        // segundo guardado de la misma sesion: sin copia nueva
        assert!(ed.insert_command("a", 0, "wait 1"));
        ed.save().unwrap();
        let n = std::fs::read_dir(p.parent().unwrap()).unwrap().count();
        assert!(!b(".4").exists(), "{n} ficheros");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn guardar_hace_bak_una_vez_y_solo_cambian_las_lineas_editadas() {
        let p = tmp("save");
        std::fs::write(&p, SRC).unwrap();
        let mut ed = Editor::new(&p, SRC);
        assert!(!ed.dirty());
        assert!(ed.replace_command("b", 0, "say \"B\" \"nuevo\""));
        assert!(ed.dirty());
        ed.save().unwrap();
        let bak = PathBuf::from(format!("{}.bak", p.display()));
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), SRC, "copia del original");
        let out = std::fs::read_to_string(&p).unwrap();
        let (a, b): (Vec<&str>, Vec<&str>) = (SRC.split_inclusive('\n').collect(), out.split_inclusive('\n').collect());
        assert_eq!(a.len(), b.len());
        let diff: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        assert_eq!(diff, vec![11], "solo la línea editada cambió (comentarios, \\r\\n y blancos intactos)");
        assert!(!p.with_extension("ev.tmp").exists());
        // segunda edición: el .bak NO se rehace
        assert!(ed.insert_command("a", 0, "wait 1"));
        ed.save().unwrap();
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), SRC);
        assert!(!ed.dirty());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn deshacer_y_rehacer_son_exactos() {
        let mut ed = Editor::new(Path::new("x.ev"), SRC);
        assert!(ed.create_event("c", None));
        assert!(ed.rename_event("a", "inicio"));
        assert!(ed.add_edge("inicio", "c", &EdgeKind::Call));
        assert!(ed.delete_event("b"));
        let fin = ed.text().to_string();
        let mut n = 0;
        while ed.undo() {
            n += 1;
        }
        assert_eq!(n, 4);
        assert_eq!(ed.text(), SRC);
        assert!(!ed.dirty());
        while ed.redo() {}
        assert_eq!(ed.text(), fin);
        assert!(ed.dirty());
        // errores no ensucian
        assert!(!ed.create_event("c", None));
        assert!(ed.status.contains("ya existe"), "{}", ed.status);
        // borrar un evento referenciado avisa de la referencia rota
        assert!(ed.warnings.is_empty());
        assert!(ed.undo());
        let mut ed2 = Editor::new(Path::new("x.ev"), SRC);
        assert!(ed2.delete_event("b"));
        assert!(!ed2.warnings.is_empty(), "goto b queda roto");
    }

    #[test]
    fn conflicto_con_el_disco() {
        let p = tmp("conf");
        std::fs::write(&p, SRC).unwrap();
        let mut ed = Editor::new(&p, SRC);
        // sin cambios propios: se adopta
        let otro = SRC.replace("hola", "HOLA");
        assert_eq!(ed.disk_changed(otro.clone()), DiskState::Reloaded);
        assert_eq!(ed.text(), otro);
        assert!(!ed.can_undo());
        // nuestro propio guardado no es un conflicto
        assert!(ed.replace_command("b", 0, "say \"B\" \"x\""));
        ed.save().unwrap();
        assert_eq!(ed.disk_changed(ed.text().to_string()), DiskState::Same);
        // con cambios propios y cambio ajeno: conflicto, y guardar se niega
        assert!(ed.insert_command("a", 0, "wait 2"));
        let ajeno = format!("{}\nevent z\n  say \"\" \"z\"\n", ed.text().replace("wait 2", "wait 9").lines().take(3).collect::<Vec<_>>().join("\n"));
        assert_eq!(ed.disk_changed(ajeno.clone()), DiskState::Conflict);
        assert!(ed.save().is_err());
        // conservar: el guardado sobrescribe, y el .bak guarda lo ajeno
        let mine = ed.text().to_string();
        std::fs::write(&p, &ajeno).unwrap();
        assert!(ed.resolve_keep());
        assert_eq!(ed.text(), mine);
        assert!(ed.dirty());
        ed.save().unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), mine);
        assert_eq!(std::fs::read_to_string(format!("{}.bak", p.display())).unwrap(), SRC, "la primera copia no se pisa");
        assert_eq!(std::fs::read_to_string(format!("{}.bak.1", p.display())).unwrap(), ajeno, "la segunda guarda lo ajeno");
        // recargar: descarta lo propio
        assert!(ed.insert_command("a", 0, "wait 3"));
        assert_eq!(ed.disk_changed(ajeno.clone()), DiskState::Conflict);
        assert!(ed.resolve_reload());
        assert_eq!(ed.text(), ajeno);
        assert!(!ed.dirty() && !ed.can_undo());
        assert!(!ed.resolve_reload());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn validar_comandos_y_aristas_de_choice() {
        let src = "event a\n  choice \"Q\" si=x no=y\n  label x\n  goto b\n  label y\n  end\nevent b\n  say \"\" \"b\"\n";
        assert!(validate_command(src, "b", None, "say \"Q\" \"hola\"").unwrap().is_empty());
        assert!(validate_command(src, "b", Some(0), "").is_err());
        let e = validate_command(src, "b", Some(0), "choice \"x\"").unwrap_err();
        assert!(!e.is_empty(), "{e}");
        let sc = Script::parse(src).unwrap();
        assert_eq!(choice_edge(&sc, "a", "b"), Some((0, "si".to_string())));
        assert_eq!(choice_edge(&sc, "a", "a"), None);
        let mut ed = Editor::new(Path::new("x"), src);
        assert!(ed.remove_edge("a", "b", &EdgeKind::Choice { choice: 0, text: "si".into() }));
        assert_eq!(fresh_event_name(Some(&sc)), "evento_nuevo");
        let s2 = Script::parse("event evento_nuevo\n  end\n").unwrap();
        assert_eq!(fresh_event_name(Some(&s2)), "evento_nuevo2");
    }
}

impl Default for Editor {
    fn default() -> Editor {
        Editor::new(Path::new(""), "")
    }
}
