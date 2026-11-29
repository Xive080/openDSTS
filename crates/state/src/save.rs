//! Guardado/carga: formato de texto con versión y migraciones, escritura atómica
//! (fichero temporal + rename), varios slots y metadatos del slot.
//!
//! ```text
//! dsave 1              # versión del FORMATO (la fija el motor)
//! version 3            # versión del contenido (la fija el juego; ver Migrator)
//! date "2026-11-29 18:00"   # texto que pasa el llamante (el motor no lee el reloj)
//! playtime 3725.5
//! note "antes del jefe"
//! var flags.x bool true     # tipos: bool int float text
//! item potion 3
//! limit potion 9
//! deflimit 99
//! section quests            # cuerpo libre sangrado 2 espacios (ver Persist)
//!   linea 1
//! endsection
//! eof                       # su ausencia delata un fichero truncado
//! ```
//! `to_string()` es la forma canónica (los comentarios no se conservan). La carga es
//! tolerante: directivas y secciones desconocidas se conservan y se reescriben.
use crate::inventory::Inventory;
use crate::store::{Store, Value};
use crate::text::{quote, tokens, Tok};
use crate::{check_name, Result, StateError};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// Versión del formato de texto (distinta de la versión de contenido del juego).
pub const FORMAT_VERSION: u32 = 1;

/// Metadatos del slot, legibles sin cargar el estado.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Meta {
    /// Fecha como texto libre: la pasa el llamante.
    pub date: String,
    /// Tiempo de juego en segundos.
    pub playtime: f64,
    pub note: String,
}

/// Contenido completo de un guardado, ya en memoria.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SaveData {
    /// Versión de contenido (la del juego que guardó).
    pub version: u32,
    pub meta: Meta,
    pub vars: BTreeMap<String, Value>,
    pub items: BTreeMap<String, i64>,
    pub limits: BTreeMap<String, i64>,
    pub default_limit: Option<i64>,
    /// Secciones del juego (`Persist`), por nombre, con su texto.
    pub sections: BTreeMap<String, String>,
    /// Líneas de directivas desconocidas, conservadas tal cual.
    pub unknown: Vec<String>,
}

fn perr<T>(line: usize, msg: impl Into<String>) -> Result<T> { Err(StateError::Parse { line, msg: msg.into() }) }

impl SaveData {
    /// Captura el estado actual. `version` es la versión de contenido del juego.
    pub fn capture(version: u32, meta: Meta, store: &Store, inv: &Inventory) -> SaveData {
        SaveData {
            version,
            meta,
            vars: store.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
            items: inv.iter().map(|(k, v)| (k.to_string(), v)).collect(),
            limits: inv.limits().map(|(k, v)| (k.to_string(), v)).collect(),
            default_limit: inv.default_limit(),
            ..SaveData::default()
        }
    }
    /// Aplica el guardado al almacén y al inventario (los cambios quedan anotados).
    pub fn apply(&self, store: &mut Store, inv: &mut Inventory) -> Result<()> {
        store.load_values(&self.vars)?;
        inv.load(&self.items, &self.limits, self.default_limit)
    }

    /// Parsea el texto. Estricto con la estructura, tolerante con lo desconocido.
    pub fn parse(src: &str) -> Result<SaveData> {
        let mut d = SaveData::default();
        let mut lines = src.lines().enumerate().map(|(i, l)| (i + 1, l));
        let mut header = false;
        let mut eof = false;
        while let Some((ln, raw)) = lines.next() {
            if eof {
                if raw.trim().is_empty() || raw.trim_start().starts_with('#') { continue; }
                return perr(ln, "contenido después de `eof`");
            }
            let t = tokens(raw, ln)?;
            let Some(head) = t.first() else { continue };
            if !header {
                if head.text != "dsave" || t.len() != 2 { return perr(ln, "falta la cabecera `dsave N`"); }
                let v: u32 = t[1].text.parse().or_else(|_| perr(ln, "versión de formato no numérica"))?;
                if v == 0 || v > FORMAT_VERSION { return Err(StateError::FutureVersion { found: v, max: FORMAT_VERSION }); }
                header = true;
                continue;
            }
            match (head.text.as_str(), t.len()) {
                ("version", 2) => d.version = num(&t[1], ln)?,
                ("date", 2) => d.meta.date = t[1].text.clone(),
                ("note", 2) => d.meta.note = t[1].text.clone(),
                ("playtime", 2) => d.meta.playtime = num(&t[1], ln)?,
                ("var", 4) => {
                    let (k, ty, v) = (&t[1].text, t[2].text.as_str(), &t[3]);
                    check_name(k).or_else(|_| perr(ln, format!("nombre de variable no válido: {k:?}")))?;
                    let val = match ty {
                        "bool" => Value::Bool(match v.text.as_str() { "true" => true, "false" => false, _ => return perr(ln, "bool debe ser true o false") }),
                        "int" => Value::Int(num(v, ln)?),
                        "float" => Value::Float(num(v, ln)?),
                        "text" => Value::Text(v.text.clone()),
                        _ => { d.unknown.push(raw.trim().to_string()); continue; }
                    };
                    d.vars.insert(k.clone(), val);
                }
                ("item", 3) | ("limit", 3) => {
                    let id = &t[1].text;
                    check_name(id).or_else(|_| perr(ln, format!("id no válido: {id:?}")))?;
                    let n: i64 = num(&t[2], ln)?;
                    if n < 0 { return perr(ln, "cantidad negativa"); }
                    if head.text == "item" { d.items.insert(id.clone(), n); } else { d.limits.insert(id.clone(), n); }
                }
                ("deflimit", 2) => {
                    let n: i64 = num(&t[1], ln)?;
                    if n < 0 { return perr(ln, "límite negativo"); }
                    d.default_limit = Some(n);
                }
                ("section", 2) => {
                    let name = t[1].text.clone();
                    check_name(&name).or_else(|_| perr(ln, format!("nombre de sección no válido: {name:?}")))?;
                    let mut body: Vec<&str> = Vec::new();
                    let mut closed = false;
                    for (bl, l) in lines.by_ref() {
                        if l == "endsection" { closed = true; break; }
                        match l.strip_prefix("  ") {
                            Some(x) => body.push(x),
                            None if l.is_empty() => body.push(""),
                            None => return perr(bl, "línea de sección sin sangrar (¿falta `endsection`?)"),
                        }
                    }
                    if !closed { return perr(0, format!("sección `{name}` sin cerrar (fichero truncado)")); }
                    d.sections.insert(name, body.join("\n"));
                }
                ("eof", 1) => eof = true,
                // Directiva que este motor no conoce: se conserva.
                _ if known_head(&head.text) => return perr(ln, format!("argumentos incorrectos en `{}`", head.text)),
                _ => d.unknown.push(raw.trim().to_string()),
            }
        }
        if !header { return perr(0, "fichero vacío o sin cabecera `dsave`"); }
        if !eof { return perr(0, "falta `eof` (fichero truncado)"); }
        Ok(d)
    }
}

fn known_head(h: &str) -> bool { matches!(h, "version" | "date" | "note" | "playtime" | "var" | "item" | "limit" | "deflimit" | "section" | "eof") }

fn num<T: std::str::FromStr>(t: &Tok, ln: usize) -> Result<T> {
    t.text.parse().or_else(|_| perr(ln, format!("número no válido: {:?}", t.text)))
}

/// Forma canónica.
impl fmt::Display for SaveData {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        writeln!(f, "dsave {FORMAT_VERSION}")?;
        writeln!(f, "version {}", self.version)?;
        writeln!(f, "date {}", quote(&self.meta.date))?;
        writeln!(f, "playtime {}", self.meta.playtime)?;
        writeln!(f, "note {}", quote(&self.meta.note))?;
        for (k, v) in &self.vars {
            match v {
                Value::Bool(b) => writeln!(f, "var {k} bool {b}")?,
                Value::Int(i) => writeln!(f, "var {k} int {i}")?,
                Value::Float(x) => writeln!(f, "var {k} float {x}")?,
                Value::Text(s) => writeln!(f, "var {k} text {}", quote(s))?,
            }
        }
        if let Some(l) = self.default_limit { writeln!(f, "deflimit {l}")?; }
        for (k, v) in &self.limits { writeln!(f, "limit {k} {v}")?; }
        for (k, v) in &self.items { writeln!(f, "item {k} {v}")?; }
        for (n, body) in &self.sections {
            writeln!(f, "section {n}")?;
            if !body.is_empty() {
                for l in body.split('\n') { writeln!(f, "  {l}")?; }
            }
            writeln!(f, "endsection")?;
        }
        for u in &self.unknown { writeln!(f, "{u}")?; }
        writeln!(f, "eof")
    }
}

/// Migraciones de contenido: el paso `from` convierte un guardado de la versión `from`
/// en la `from + 1`. La gramática del fichero no cambia; los pasos renombran variables,
/// reescriben secciones, etc.
pub struct Migrator {
    current: u32,
    steps: BTreeMap<u32, Box<dyn Fn(&mut SaveData) -> std::result::Result<(), String>>>,
}
impl Migrator {
    /// `current` = versión de contenido que escribe y entiende este juego.
    pub fn new(current: u32) -> Migrator { Migrator { current, steps: BTreeMap::new() } }
    pub fn current(&self) -> u32 { self.current }
    /// Registra el paso `from` -> `from + 1`.
    pub fn add(mut self, from: u32, f: impl Fn(&mut SaveData) -> std::result::Result<(), String> + 'static) -> Migrator {
        self.steps.insert(from, Box::new(f));
        self
    }
    /// Lleva `d` a la versión actual; devuelve cuántos pasos aplicó.
    pub fn migrate(&self, d: &mut SaveData) -> Result<u32> {
        if d.version > self.current { return Err(StateError::FutureVersion { found: d.version, max: self.current }); }
        let mut n = 0;
        while d.version < self.current {
            let Some(step) = self.steps.get(&d.version) else {
                return Err(StateError::Migration(format!("falta la migración desde la versión {}", d.version)));
            };
            step(d).map_err(|m| StateError::Migration(format!("paso {} -> {}: {m}", d.version, d.version + 1)))?;
            d.version += 1;
            n += 1;
        }
        Ok(n)
    }
}

/// Punto donde se simula un fallo en la escritura (solo pruebas).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Crash { None, BeforeRename }

/// Escritura atómica: escribe `path.tmp`, sincroniza y renombra sobre `path`. Si algo
/// falla antes del rename, el destino anterior queda intacto.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> { write_atomic_impl(path, data, Crash::None) }

pub(crate) fn write_atomic_impl(path: &Path, data: &[u8], crash: Crash) -> Result<()> {
    use std::io::Write;
    let mut name = path.file_name().ok_or_else(|| StateError::Io("ruta sin nombre de fichero".into()))?.to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let res = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        if crash == Crash::BeforeRename {
            // Simula morir aquí: el .tmp queda huérfano a propósito.
            return Err(std::io::Error::new(std::io::ErrorKind::Other, "fallo simulado antes del rename"));
        }
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = res {
        if crash != Crash::BeforeRename { let _ = std::fs::remove_file(&tmp); }
        return Err(e.into());
    }
    Ok(())
}

/// Información de un slot al listar.
#[derive(Debug)]
pub struct SlotInfo {
    pub slot: u32,
    /// Metadatos, o el error si ese slot está corrupto (no impide listar los demás).
    pub meta: Result<Meta>,
}

/// Directorio de guardados con varios slots (`slot_N.dsave`).
pub struct Slots {
    dir: PathBuf,
}
impl Slots {
    pub fn new(dir: impl Into<PathBuf>) -> Slots { Slots { dir: dir.into() } }
    pub fn path(&self, slot: u32) -> PathBuf { self.dir.join(format!("slot_{slot}.dsave")) }
    pub fn exists(&self, slot: u32) -> bool { self.path(slot).is_file() }

    /// Guarda de forma atómica (crea el directorio si falta).
    pub fn save(&self, slot: u32, d: &SaveData) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        write_atomic(&self.path(slot), d.to_string().as_bytes())
    }
    /// Lee y migra a la versión del juego.
    pub fn load(&self, slot: u32, m: &Migrator) -> Result<SaveData> {
        let mut d = self.read_raw(slot)?;
        m.migrate(&mut d)?;
        Ok(d)
    }
    /// Lee sin migrar.
    pub fn read_raw(&self, slot: u32) -> Result<SaveData> {
        let p = self.path(slot);
        let s = std::fs::read(&p).map_err(|e| StateError::Io(format!("{}: {e}", p.display())))?;
        let s = String::from_utf8(s).map_err(|_| StateError::Parse { line: 0, msg: "no es UTF-8".into() })?;
        SaveData::parse(&s)
    }
    pub fn delete(&self, slot: u32) -> Result<()> { Ok(std::fs::remove_file(self.path(slot))?) }

    /// Lista los slots existentes por número, con sus metadatos. Ignora ficheros temporales.
    pub fn list(&self) -> Vec<SlotInfo> {
        let mut v = Vec::new();
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return v };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if let Some(num) = n.strip_prefix("slot_").and_then(|r| r.strip_suffix(".dsave")).and_then(|r| r.parse::<u32>().ok()) {
                v.push(SlotInfo { slot: num, meta: self.read_raw(num).map(|d| d.meta) });
            }
        }
        v.sort_by_key(|s| s.slot);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn tmpdir() -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("state_test_{}_{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&d);
        d
    }
    fn sample() -> SaveData {
        let mut s = Store::new();
        s.set("flags.intro", true).unwrap();
        s.set("player.name", "Ana \"la\" jefa\n2ª línea").unwrap();
        s.set("x.ratio", 0.1f64 + 0.2).unwrap();
        s.set("x.n", -7i64).unwrap();
        let mut i = Inventory::new();
        i.set_default_limit(Some(99));
        i.set_limit("potion", Some(9)).unwrap();
        i.add("potion", 4).unwrap();
        let mut d = SaveData::capture(2, Meta { date: "2026-11-29 18:00".into(), playtime: 3725.5, note: "antes # del jefe".into() }, &s, &i);
        d.sections.insert("quests".into(), "a\n\n  b con sangría\nendsection\n".into());
        d.sections.insert("vacia".into(), String::new());
        d
    }

    #[test]
    fn roundtrip_exact() {
        let d = sample();
        let t = d.to_string();
        let back = SaveData::parse(&t).unwrap();
        assert_eq!(back, d);
        assert_eq!(back.to_string(), t, "forma canónica estable");
        let (mut s, mut i) = (Store::new(), Inventory::new());
        back.apply(&mut s, &mut i).unwrap();
        assert_eq!(s.get_float("x.ratio"), Some(0.1 + 0.2));
        assert_eq!(s.get_text("player.name"), Some("Ana \"la\" jefa\n2ª línea"));
        assert_eq!(i.count("potion"), 4);
        assert_eq!(i.limit("potion"), Some(9));
        assert!(s.has_changes() && i.has_changes(), "cargar anota cambios");
    }

    #[test]
    fn unknown_is_kept() {
        let t = "# c\ndsave 1\nversion 1\nfuturo a b c\nvar k tipo_nuevo 3\nvar ok int 1\neof\n";
        let d = SaveData::parse(t).unwrap();
        assert_eq!(d.unknown, ["futuro a b c", "var k tipo_nuevo 3"]);
        assert_eq!(d.vars.get("ok"), Some(&Value::Int(1)));
        let again = SaveData::parse(&d.to_string()).unwrap();
        assert_eq!(again.unknown, d.unknown);
        // Variables que el juego no declaró también se conservan.
        let mut s = Store::new();
        s.define("otra", 1i64).unwrap();
        d.apply(&mut s, &mut Inventory::new()).unwrap();
        assert_eq!(s.get_int("ok"), Some(1));
    }

    #[test]
    fn corrupt_errors_not_panics() {
        let casos = [
            "", "basura", "dsave x\neof\n", "dsave 1\nvar a int zz\neof\n", "dsave 1\nvar a bool 1\neof\n",
            "dsave 1\nvar mal..nombre int 1\neof\n", "dsave 1\nitem a -3\neof\n", "dsave 1\nnote \"abierta\neof\n",
            "dsave 1\nsection s\n  x\n", "dsave 1\nsection s\nsin sangria\nendsection\neof\n", "dsave 1\nvar a int 1\n",
            "dsave 1\nitem a\neof\n", "dsave 1\neof\ncola\n", "dsave 9\neof\n",
        ];
        for c in casos {
            let e = SaveData::parse(c).expect_err(c);
            assert!(!e.to_string().is_empty());
        }
        let e = SaveData::parse("dsave 1\nvar a int zz\neof\n").unwrap_err();
        assert!(matches!(e, StateError::Parse { line: 2, .. }), "{e:?}");
        // Truncado en mitad de cualquier punto: nunca panico.
        let t = sample().to_string();
        for n in 0..t.len() { if t.is_char_boundary(n) { let _ = SaveData::parse(&t[..n]); } }
        assert!(matches!(SaveData::parse("dsave 9\neof\n"), Err(StateError::FutureVersion { .. })));
    }

    #[test]
    fn migration_chain() {
        let mut v1 = SaveData { version: 1, ..SaveData::default() };
        v1.vars.insert("old.gold".into(), Value::Int(5));
        v1.items.insert("pocion".into(), 2);
        let m = Migrator::new(3)
            .add(1, |d| { let v = d.vars.remove("old.gold").ok_or("falta old.gold")?; d.vars.insert("inv.gold".into(), v); Ok(()) })
            .add(2, |d| { if let Some(n) = d.items.remove("pocion") { d.items.insert("potion".into(), n); } Ok(()) });
        assert_eq!(m.migrate(&mut v1).unwrap(), 2);
        assert_eq!(v1.version, 3);
        assert_eq!(v1.vars.get("inv.gold"), Some(&Value::Int(5)));
        assert_eq!(v1.items.get("potion"), Some(&2));
        assert_eq!(m.migrate(&mut v1).unwrap(), 0);
        let mut fut = SaveData { version: 4, ..SaveData::default() };
        assert!(matches!(m.migrate(&mut fut), Err(StateError::FutureVersion { found: 4, max: 3 })));
        let mut hueco = SaveData { version: 0, ..SaveData::default() };
        assert!(matches!(m.migrate(&mut hueco), Err(StateError::Migration(_))));
        let mut malo = SaveData { version: 1, ..SaveData::default() };
        let e = m.migrate(&mut malo).unwrap_err();
        assert!(e.to_string().contains("falta old.gold"));
    }

    #[test]
    fn slots_save_load_list() {
        let dir = tmpdir();
        let sl = Slots::new(&dir);
        assert!(sl.list().is_empty());
        let d = sample();
        sl.save(2, &d).unwrap();
        sl.save(1, &SaveData { version: 2, meta: Meta { note: "otro".into(), ..Meta::default() }, ..SaveData::default() }).unwrap();
        std::fs::write(dir.join("slot_3.dsave"), "roto").unwrap();
        std::fs::write(dir.join("slot_9.dsave.tmp"), "huérfano").unwrap();
        assert_eq!(sl.load(2, &Migrator::new(2)).unwrap(), d);
        let l = sl.list();
        assert_eq!(l.iter().map(|s| s.slot).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(l[1].meta.as_ref().unwrap().playtime, 3725.5);
        assert!(l[2].meta.is_err());
        assert!(sl.load(3, &Migrator::new(2)).is_err());
        assert!(sl.load(7, &Migrator::new(2)).is_err());
        sl.delete(1).unwrap();
        assert!(!sl.exists(1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_write_survives_crash() {
        let dir = tmpdir();
        let sl = Slots::new(&dir);
        let bueno = sample();
        sl.save(1, &bueno).unwrap();
        let nuevo = SaveData { version: 2, ..SaveData::default() };
        let e = write_atomic_impl(&sl.path(1), nuevo.to_string().as_bytes(), Crash::BeforeRename).unwrap_err();
        assert!(e.to_string().contains("simulado"));
        assert_eq!(sl.load(1, &Migrator::new(2)).unwrap(), bueno, "el guardado anterior sigue intacto");
        assert!(dir.join("slot_1.dsave.tmp").exists(), "queda el temporal huérfano");
        assert_eq!(sl.list().len(), 1, "el temporal no cuenta como slot");
        sl.save(1, &nuevo).unwrap();
        assert!(!dir.join("slot_1.dsave.tmp").exists());
        assert_eq!(sl.load(1, &Migrator::new(2)).unwrap(), nuevo);
        // Error real (directorio destino inexistente): Err, sin restos.
        assert!(write_atomic(&dir.join("no/existe/x"), b"a").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
