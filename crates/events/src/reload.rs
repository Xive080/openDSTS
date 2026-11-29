//! Recarga en caliente: vigila la fecha de modificación (y el tamaño) de un fichero de
//! guion y, si cambió, lo vuelve a leer sin perder los eventos en curso cuando son
//! compatibles.
//!
//! Un guion nuevo con errores de sintaxis o de validación se rechaza y se conserva el
//! anterior (`Reload::Failed`). Los eventos en curso se reubican así: cada marco de la
//! pila sigue en la misma instrucción si el texto de esa instrucción no cambió; si cambió
//! de sitio y aparece una sola vez en el evento, se mueve allí; un diálogo, comando o
//! espera editados (mismo tipo de comando) se conservan en su sitio. Si algún marco no
//! se puede reubicar, se aborta lo en curso y se informa (`compatible == false`).
use crate::runner::Runner;
use crate::script::{Cmd, Script};
use crate::validate::{has_errors, validate, ValidateOpts};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Vigilante de un fichero.
#[derive(Debug)]
pub struct Watcher {
    path: PathBuf,
    stamp: Option<(SystemTime, u64)>,
}
impl Watcher {
    pub fn new(path: impl AsRef<Path>) -> Watcher { Watcher { path: path.as_ref().to_path_buf(), stamp: None } }
    pub fn path(&self) -> &Path { &self.path }
    /// Devuelve el texto si el fichero cambió desde la última lectura (o es la primera).
    pub fn poll(&mut self) -> Result<Option<String>, String> {
        let md = std::fs::metadata(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
        let stamp = (md.modified().map_err(|e| e.to_string())?, md.len());
        if self.stamp == Some(stamp) {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
        self.stamp = Some(stamp);
        Ok(Some(text))
    }
}

/// Resultado de un intento de recarga.
#[derive(Debug, PartialEq)]
pub enum Reload {
    Unchanged,
    /// Guion nuevo en uso. `compatible == false`: se abortaron los eventos en curso (`reason`).
    Loaded { compatible: bool, reason: String },
    /// No se pudo leer, parsear o validar; se conserva el guion anterior.
    Failed(String),
}

fn same_kind(a: &Cmd, b: &Cmd) -> bool {
    match (a, b) {
        (Cmd::Choice { options: x, .. }, Cmd::Choice { options: y, .. }) => x.len() == y.len(),
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

impl Runner {
    /// Reubica la pila, la espera y la cola del `old` al `new`. `Err(motivo)` si no es
    /// posible (el ejecutor queda intacto).
    pub fn rebase(&mut self, old: &Script, new: &Script) -> Result<(), String> {
        let mut frames = Vec::with_capacity(self.stack.len());
        for (depth, f) in self.stack.iter().enumerate() {
            let top = depth + 1 == self.stack.len();
            let ne = new.event(&f.event).ok_or_else(|| format!("el evento '{}' ya no existe", f.event))?;
            let oe = old.event(&f.event).ok_or_else(|| format!("el estado apunta a '{}', que no estaba en el guion anterior", f.event))?;
            let mut pc = f.pc;
            match oe.body.get(f.pc) {
                None => pc = ne.body.len(),
                Some(oi) => {
                    if ne.body.get(f.pc).map(|n| &n.cmd) == Some(&oi.cmd) {
                        // igual: se queda
                    } else {
                        let same: Vec<usize> = ne.body.iter().enumerate().filter(|(_, n)| n.cmd == oi.cmd).map(|(i, _)| i).collect();
                        if same.len() == 1 {
                            pc = same[0];
                        } else if top && ne.body.get(f.pc).is_some_and(|n| same_kind(&n.cmd, &oi.cmd) && matches!(oi.cmd, Cmd::Say { .. } | Cmd::Wait(_) | Cmd::Game { .. } | Cmd::Choice { .. })) {
                            // texto o duración editados en el mismo sitio
                        } else {
                            return Err(format!("la instrucción de '{}' línea {} cambió y no se puede localizar", f.event, oi.line));
                        }
                    }
                }
            }
            frames.push(crate::runner::Frame { event: f.event.clone(), pc });
        }
        self.stack = frames;
        self.queue.retain(|q| new.event(q).is_some());
        Ok(())
    }
}

/// Si el fichero cambió, recarga `script` y reubica `runner`. Con `opts` se valida el
/// guion nuevo y se rechaza si tiene errores.
pub fn reload_if_changed(w: &mut Watcher, script: &mut Script, runner: &mut Runner, opts: &ValidateOpts) -> Reload {
    let text = match w.poll() {
        Ok(None) => return Reload::Unchanged,
        Ok(Some(t)) => t,
        Err(e) => return Reload::Failed(e),
    };
    let new = match Script::parse(&text) {
        Ok(s) => s,
        Err(e) => return Reload::Failed(format!("{}: {e}", w.path().display())),
    };
    let issues = validate(&new, opts);
    if has_errors(&issues) {
        let first = issues.iter().find(|i| i.error).unwrap();
        return Reload::Failed(format!("{}: {first}", w.path().display()));
    }
    let r = runner.rebase(script, &new);
    *script = new;
    match r {
        Ok(()) => Reload::Loaded { compatible: true, reason: String::new() },
        Err(reason) => {
            runner.abort();
            Reload::Loaded { compatible: false, reason }
        }
    }
}
