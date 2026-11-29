//! Carga desde disco, manejo compartido (`I18n`) y hot reload por fecha de modificación.
use crate::{Catalog, Translate};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::SystemTime;

type Stamp = (Option<SystemTime>, u64);

struct Inner { cat: RwLock<Catalog>, src: Mutex<Source> }
#[derive(Default)]
struct Source { dirs: Vec<PathBuf>, files: Vec<(PathBuf, Stamp)> }

/// Catálogo compartido y clonable (`Send + Sync`) con recarga en caliente.
#[derive(Clone)]
pub struct I18n { inner: Arc<Inner> }

fn stamp(p: &Path) -> Stamp {
    fs::metadata(p).map(|m| (m.modified().ok(), m.len())).unwrap_or((None, 0))
}
fn list(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().map_or(false, |x| x == "strings")).collect();
    v.sort();
    Ok(v)
}
fn build(files: &[PathBuf]) -> Result<Catalog, String> {
    let mut c = Catalog::new();
    for p in files {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let s = fs::read_to_string(p).map_err(|e| format!("{name}: {e}"))?;
        c.load_str(&s).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(c)
}

impl I18n {
    pub fn new() -> I18n {
        I18n { inner: Arc::new(Inner { cat: RwLock::new(Catalog::new()), src: Mutex::new(Source::default()) }) }
    }
    /// Carga todos los `*.strings` de un directorio y lo vigila para `reload_if_changed`.
    pub fn load_dir(&self, dir: impl AsRef<Path>) -> Result<Vec<String>, String> {
        let dir = dir.as_ref().to_path_buf();
        let files = list(&dir)?;
        if files.is_empty() { return Err(format!("{}: sin ficheros .strings", dir.display())); }
        let new = build(&files)?;
        {
            let mut c = self.inner.cat.write().map_err(|_| "bloqueo envenenado")?;
            let (act, def) = (c.active().to_string(), c.default_fallback.clone());
            *c = new;
            if !act.is_empty() { let _ = c.set_language(&act); }
            c.default_fallback = def;
        }
        let mut s = self.inner.src.lock().map_err(|_| "bloqueo envenenado")?;
        if !s.dirs.contains(&dir) { s.dirs.push(dir); }
        s.files = Vec::new();
        for d in s.dirs.clone() { for p in list(&d).unwrap_or_default() { let st = stamp(&p); s.files.push((p, st)); } }
        Ok(self.languages())
    }
    /// Recarga si algún fichero cambió, apareció o desapareció. En error conserva lo anterior.
    /// `Ok(true)` si se recargó.
    pub fn reload_if_changed(&self) -> Result<bool, String> {
        let mut s = self.inner.src.lock().map_err(|_| "bloqueo envenenado")?;
        let mut now: Vec<(PathBuf, Stamp)> = Vec::new();
        for d in &s.dirs { for p in list(d)? { let st = stamp(&p); now.push((p, st)); } }
        if now == s.files { return Ok(false); }
        let paths: Vec<PathBuf> = now.iter().map(|(p, _)| p.clone()).collect();
        let new = build(&paths)?;
        let mut c = self.inner.cat.write().map_err(|_| "bloqueo envenenado")?;
        let (act, def) = (c.active().to_string(), c.default_fallback.clone());
        *c = new;
        let _ = c.set_language(&act);
        c.default_fallback = def;
        s.files = now;
        Ok(true)
    }
    pub fn with<R>(&self, f: impl FnOnce(&Catalog) -> R) -> R { f(&self.inner.cat.read().unwrap()) }
    pub fn insert_str(&self, src: &str) -> Result<String, crate::StringsError> { self.inner.cat.write().unwrap().load_str(src) }
    pub fn set_language(&self, l: &str) -> Result<(), String> { self.inner.cat.write().unwrap().set_language(l) }
    pub fn set_default_fallback(&self, l: Option<&str>) { self.inner.cat.write().unwrap().set_default_fallback(l) }
    pub fn active(&self) -> String { self.with(|c| c.active().to_string()) }
    pub fn languages(&self) -> Vec<String> { self.with(|c| c.languages().iter().map(|s| s.to_string()).collect()) }
    pub fn font_hint(&self) -> Option<String> { self.with(|c| c.font_hint().map(|s| s.to_string())) }
}
impl Default for I18n { fn default() -> Self { I18n::new() } }

impl Translate for I18n {
    fn text(&self, key: &str, args: &[(&str, &str)]) -> String { self.with(|c| c.text(key, args)) }
    fn plural(&self, key: &str, n: u64, args: &[(&str, &str)]) -> String { self.with(|c| c.plural(key, n, args)) }
    fn has(&self, key: &str) -> bool { self.with(|c| c.has(key)) }
}
