//! Crate `settings`: opciones del jugador y remapeo de controles, agnostico de juego.
//!
//! - [`value`]: valores tipados, rangos y el [`Schema`] (con [`Schema::standard`] para audio por bus, video e idioma).
//! - [`Settings`]: valores validados + [`input::ActionMap`]; registra que claves cambian ([`Settings::take_changes`])
//!   para que el juego las aplique (volumen, ventana...). El motor no aplica nada por si mismo.
//! - Formato de texto `settings 1`, separado del guardado de partida (`dsave`), con migracion de versiones.
//! - [`screen`]: [`OptionsScreen`] y [`ControlsScreen`] sobre `ui::Screen`.
//!
//! ```text
//! settings 1
//! set audio.master 0.8          # numeros sin comillas, cadenas entre comillas
//! set game.language "es"
//! bind jump kb key:Z key:Space  # solo lo que difiere del valor por defecto
//! ```
//! Cargar es tolerante: lo desconocido o invalido se descarta con un aviso y la opcion queda en su valor por
//! defecto; solo una cabecera ausente/ilegible o una version mas nueva que la conocida es un error.

pub mod screen;
pub mod value;

pub use screen::{CaptureFeed, ControlsScreen, OptionsScreen, SharedSettings};
pub use value::{Kind, OptionDef, Schema, Value};

use input::ActionMap;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

/// Version actual del formato.
pub const VERSION: u32 = 1;
/// Tope de tamano de un fichero de opciones (defensa contra ficheros enormes).
pub const MAX_BYTES: usize = 1 << 20;
/// Clave con la que se anotan los cambios de controles en [`Settings::take_changes`].
pub const CONTROLS_KEY: &str = "controls";

/// Errores duros (el fichero no se puede interpretar).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsError {
    /// Sin cabecera `settings N` o ilegible.
    Header(String),
    /// El fichero es de una version mas nueva que la soportada.
    TooNew { found: u32, supported: u32 },
    /// Una migracion falto o fallo.
    Migration(String),
    TooBig,
    Io(String),
    UnknownKey(String),
    Invalid { key: String, msg: String },
}
impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SettingsError::Header(m) => write!(f, "opciones: cabecera invalida: {m}"),
            SettingsError::TooNew { found, supported } => write!(f, "opciones: version {found} mas nueva que la soportada ({supported})"),
            SettingsError::Migration(m) => write!(f, "opciones: migracion: {m}"),
            SettingsError::TooBig => write!(f, "opciones: fichero demasiado grande"),
            SettingsError::Io(m) => write!(f, "opciones: {m}"),
            SettingsError::UnknownKey(k) => write!(f, "opcion desconocida '{k}'"),
            SettingsError::Invalid { key, msg } => write!(f, "opcion '{key}': {msg}"),
        }
    }
}
impl std::error::Error for SettingsError {}

/// Documento intermedio (ya partido en palabras) que ven las migraciones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawDoc {
    /// (clave, texto del valor, venia entre comillas).
    pub sets: Vec<(String, String, bool)>,
    /// Palabras de cada linea `bind` (sin la palabra `bind`).
    pub binds: Vec<Vec<String>>,
}

/// Paso de migracion: transforma un documento de la version `from` en uno de la `from + 1`.
#[derive(Clone, Copy)]
pub struct Migration {
    pub from: u32,
    pub apply: fn(&mut RawDoc) -> Result<(), String>,
}

/// Opciones del jugador.
#[derive(Clone, Debug)]
pub struct Settings {
    schema: Schema,
    values: BTreeMap<String, Value>,
    keymap: ActionMap,
    changed: BTreeSet<String>,
}

impl Settings {
    /// Opciones en sus valores por defecto.
    pub fn new(schema: Schema, keymap: ActionMap) -> Settings {
        let values = schema.defs().iter().map(|d| (d.key.clone(), d.default.clone())).collect();
        Settings { schema, values, keymap, changed: BTreeSet::new() }
    }

    pub fn schema(&self) -> &Schema {
        &self.schema
    }
    pub fn keymap(&self) -> &ActionMap {
        &self.keymap
    }
    /// Acceso mutable al mapa de controles; anota el cambio como [`CONTROLS_KEY`].
    pub fn keymap_mut(&mut self) -> &mut ActionMap {
        self.changed.insert(CONTROLS_KEY.into());
        &mut self.keymap
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }
    /// Lecturas tipadas; si la clave no existe o es de otro tipo, el valor por defecto del esquema o el neutro.
    pub fn bool(&self, key: &str) -> bool {
        matches!(self.get(key), Some(Value::Bool(true)))
    }
    pub fn int(&self, key: &str) -> i64 {
        match self.get(key) {
            Some(Value::Int(i)) => *i,
            _ => 0,
        }
    }
    pub fn float(&self, key: &str) -> f64 {
        match self.get(key) {
            Some(Value::Float(x)) => *x,
            Some(Value::Int(i)) => *i as f64,
            _ => 0.0,
        }
    }
    pub fn text(&self, key: &str) -> &str {
        match self.get(key) {
            Some(Value::Text(s)) => s,
            _ => "",
        }
    }
    /// Volumen 0..1 del bus (`audio.<bus>`); 1 si el bus no existe.
    pub fn volume(&self, bus: &str) -> f32 {
        match self.get(&format!("audio.{bus}")) {
            Some(Value::Float(x)) => *x as f32,
            _ => 1.0,
        }
    }

    /// Cambia un valor validandolo. Un valor igual al actual no cuenta como cambio.
    pub fn set(&mut self, key: &str, v: Value) -> Result<(), SettingsError> {
        let d = self.schema.get(key).ok_or_else(|| SettingsError::UnknownKey(key.into()))?;
        let v = d.validate(&v).map_err(|msg| SettingsError::Invalid { key: key.into(), msg })?;
        self.store(key, v);
        Ok(())
    }
    fn store(&mut self, key: &str, v: Value) {
        if self.values.get(key) != Some(&v) {
            self.values.insert(key.into(), v);
            self.changed.insert(key.into());
        }
    }
    /// Mueve una opcion un paso (izquierda/derecha en la pantalla).
    pub fn adjust(&mut self, key: &str, dir: i32) {
        let Some(d) = self.schema.get(key) else { return };
        let cur = self.values.get(key).cloned().unwrap_or_else(|| d.default.clone());
        let n = d.step(&cur, dir);
        self.store(key, n);
    }
    /// Restaura una opcion.
    pub fn reset(&mut self, key: &str) {
        if let Some(d) = self.schema.get(key) {
            let v = d.default.clone();
            self.store(key, v);
        }
    }
    /// Restaura todas las opciones (no los controles; ver [`Settings::reset_controls`]).
    pub fn reset_all(&mut self) {
        let keys: Vec<String> = self.schema.defs().iter().map(|d| d.key.clone()).collect();
        for k in keys {
            self.reset(&k);
        }
    }
    /// Restaura ambos perfiles de controles.
    pub fn reset_controls(&mut self) {
        let before = self.keymap.clone();
        self.keymap.reset_all(input::Device::Keyboard);
        self.keymap.reset_all(input::Device::Gamepad);
        if before != self.keymap {
            self.changed.insert(CONTROLS_KEY.into());
        }
    }
    /// ¿Todo coincide con los valores por defecto?
    pub fn is_default(&self) -> bool {
        self.schema.defs().iter().all(|d| self.values.get(&d.key) == Some(&d.default)) && self.keymap.is_default(input::Device::Keyboard) && self.keymap.is_default(input::Device::Gamepad)
    }
    /// Claves cambiadas desde la ultima llamada (orden alfabetico).
    pub fn take_changes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.changed).into_iter().collect()
    }
    pub fn has_changes(&self) -> bool {
        !self.changed.is_empty()
    }

    // ---------- texto ----------

    /// Serializa (determinista: opciones en orden del esquema, luego controles).
    pub fn to_text(&self) -> String {
        let mut s = format!("settings {VERSION}\n");
        for d in self.schema.defs() {
            let v = self.values.get(&d.key).unwrap_or(&d.default);
            s.push_str(&format!("set {} {}\n", d.key, fmt_value(v)));
        }
        for l in self.keymap.to_lines() {
            s.push_str(&l);
            s.push('\n');
        }
        s
    }

    /// Interpreta un texto `settings N` con las migraciones que se den. Devuelve los avisos de lo descartado.
    pub fn parse_with(schema: Schema, keymap: ActionMap, text: &str, current: u32, migrations: &[Migration]) -> Result<(Settings, Vec<String>), SettingsError> {
        if text.len() > MAX_BYTES {
            return Err(SettingsError::TooBig);
        }
        let mut warns = Vec::new();
        let (version, mut doc) = parse_doc(text, &mut warns)?;
        if version > current {
            return Err(SettingsError::TooNew { found: version, supported: current });
        }
        let mut v = version;
        while v < current {
            let m = migrations.iter().find(|m| m.from == v).ok_or_else(|| SettingsError::Migration(format!("no hay migracion desde la version {v}")))?;
            (m.apply)(&mut doc).map_err(|e| SettingsError::Migration(format!("version {v}: {e}")))?;
            v += 1;
        }
        let mut s = Settings::new(schema, keymap);
        for (key, raw, quoted) in &doc.sets {
            let Some(d) = s.schema.get(key) else {
                warns.push(format!("opcion desconocida '{key}' descartada"));
                continue;
            };
            match parse_value(&d.kind, raw, *quoted) {
                Ok(val) => match d.validate(&val) {
                    Ok(ok) => {
                        s.values.insert(key.clone(), ok);
                    }
                    Err(e) => {
                        let c = d.clamp(&val);
                        warns.push(format!("'{key}': {e}; se usa {}", d.display(&c)));
                        s.values.insert(key.clone(), c);
                    }
                },
                Err(e) => warns.push(format!("'{key}': {e}; se usa el valor por defecto")),
            }
        }
        for b in &doc.binds {
            let words: Vec<&str> = b.iter().map(|w| w.as_str()).collect();
            if let Err(e) = s.keymap.apply_bind(&words) {
                warns.push(format!("bind descartado: {e}"));
            }
        }
        for dev in [input::Device::Keyboard, input::Device::Gamepad] {
            for (a, b, src) in s.keymap.all_conflicts(dev) {
                warns.push(format!("conflicto de controles: '{a}' y '{b}' comparten {src}"));
            }
        }
        s.changed.clear();
        Ok((s, warns))
    }

    /// [`parse_with`](Self::parse_with) con la version actual y sin migraciones.
    pub fn parse(schema: Schema, keymap: ActionMap, text: &str) -> Result<(Settings, Vec<String>), SettingsError> {
        Self::parse_with(schema, keymap, text, VERSION, &[])
    }

    /// Guarda de forma atomica (fichero temporal y renombrado), creando la carpeta si falta.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        let io = |e: std::io::Error| SettingsError::Io(format!("{}: {e}", file_name(path)));
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, self.to_text()).map_err(io)?;
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            io(e)
        })
    }

    /// Carga el fichero. Si no existe, valores por defecto sin avisos. Si esta roto, se aparta como `.bad`
    /// (para no perderlo) y se usan los valores por defecto con un aviso. Nunca falla.
    pub fn load_or_default(path: &Path, schema: Schema, keymap: ActionMap, current: u32, migrations: &[Migration]) -> (Settings, Vec<String>) {
        let fresh = |schema: Schema, keymap: ActionMap| Settings::new(schema, keymap);
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (fresh(schema, keymap), vec![]),
            Err(e) => return (fresh(schema, keymap), vec![format!("no se pudo leer {}: {e}", file_name(path))]),
        };
        let res = if bytes.len() > MAX_BYTES {
            Err(SettingsError::TooBig)
        } else {
            match String::from_utf8(bytes) {
                Ok(t) => Settings::parse_with(schema.clone(), keymap.clone(), &t, current, migrations),
                Err(_) => Err(SettingsError::Header("no es UTF-8".into())),
            }
        };
        match res {
            Ok(r) => r,
            Err(e) => {
                let mut bad = path.as_os_str().to_owned();
                bad.push(".bad");
                let moved = std::fs::rename(path, PathBuf::from(&bad)).is_ok();
                let note = if moved { format!("; copia en {}.bad", file_name(path)) } else { String::new() };
                (fresh(schema, keymap), vec![format!("{e}{note}; se usan los valores por defecto")])
            }
        }
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn fmt_value(v: &Value) -> String {
    match v {
        Value::Text(s) => {
            let mut o = String::from("\"");
            for c in s.chars() {
                match c {
                    '"' => o.push_str("\\\""),
                    '\\' => o.push_str("\\\\"),
                    '\n' => o.push_str("\\n"),
                    '\r' => o.push_str("\\r"),
                    '\t' => o.push_str("\\t"),
                    c => o.push(c),
                }
            }
            o.push('"');
            o
        }
        Value::Float(x) if x.fract() == 0.0 && x.is_finite() => format!("{x:.1}"),
        other => other.to_string(),
    }
}

fn parse_value(kind: &Kind, raw: &str, quoted: bool) -> Result<Value, String> {
    let text_kind = matches!(kind, Kind::Choice(_) | Kind::Text { .. });
    if text_kind != quoted {
        return Err(if text_kind { "se esperaba una cadena entre comillas".into() } else { "no se esperaba una cadena".into() });
    }
    match kind {
        Kind::Bool => match raw {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            _ => Err(format!("'{raw}' no es true/false")),
        },
        Kind::Int { .. } => raw.parse::<i64>().map(Value::Int).map_err(|_| format!("'{raw}' no es un entero")),
        Kind::Float { .. } => raw.parse::<f64>().map(Value::Float).map_err(|_| format!("'{raw}' no es un numero")),
        Kind::Choice(_) | Kind::Text { .. } => Ok(Value::Text(raw.to_string())),
    }
}

/// Parte una linea en palabras; `"..."` agrupa con escapes `\" \\ \n \r \t`; `#` fuera de comillas abre comentario.
/// Devuelve (texto, entre_comillas).
fn tokenize(line: &str) -> Result<Vec<(String, bool)>, String> {
    let mut out = Vec::new();
    let mut it = line.chars().peekable();
    while let Some(&c) = it.peek() {
        if c.is_whitespace() {
            it.next();
        } else if c == '#' {
            break;
        } else if c == '"' {
            it.next();
            let mut s = String::new();
            loop {
                match it.next() {
                    None => return Err("cadena sin cerrar".into()),
                    Some('"') => break,
                    Some('\\') => match it.next() {
                        Some('n') => s.push('\n'),
                        Some('r') => s.push('\r'),
                        Some('t') => s.push('\t'),
                        Some('"') => s.push('"'),
                        Some('\\') => s.push('\\'),
                        Some(o) => return Err(format!("escape '\\{o}' desconocido")),
                        None => return Err("cadena sin cerrar".into()),
                    },
                    Some(ch) => s.push(ch),
                }
            }
            out.push((s, true));
        } else {
            let mut s = String::new();
            while let Some(&ch) = it.peek() {
                if ch.is_whitespace() || ch == '#' {
                    break;
                }
                s.push(ch);
                it.next();
            }
            out.push((s, false));
        }
    }
    Ok(out)
}

fn parse_doc(text: &str, warns: &mut Vec<String>) -> Result<(u32, RawDoc), SettingsError> {
    let mut lines = text.lines().enumerate();
    let header = loop {
        match lines.next() {
            None => return Err(SettingsError::Header("fichero vacio".into())),
            Some((n, l)) => {
                let t = tokenize(l).map_err(|e| SettingsError::Header(format!("linea {}: {e}", n + 1)))?;
                if !t.is_empty() {
                    break (n, t);
                }
            }
        }
    };
    let (n, t) = header;
    if t.len() != 2 || t[0].0 != "settings" || t[0].1 || t[1].1 {
        return Err(SettingsError::Header(format!("linea {}: se esperaba 'settings N'", n + 1)));
    }
    let version: u32 = t[1].0.parse().map_err(|_| SettingsError::Header(format!("linea {}: version '{}' no es un numero", n + 1, t[1].0)))?;
    let mut doc = RawDoc::default();
    for (n, l) in lines {
        let n = n + 1;
        let toks = match tokenize(l) {
            Ok(t) => t,
            Err(e) => {
                warns.push(format!("linea {n}: {e}; descartada"));
                continue;
            }
        };
        let Some((cmd, _)) = toks.first() else { continue };
        match cmd.as_str() {
            "set" if toks.len() == 3 && !toks[1].1 => doc.sets.push((toks[1].0.clone(), toks[2].0.clone(), toks[2].1)),
            "set" => warns.push(format!("linea {n}: 'set' necesita CLAVE VALOR; descartada")),
            "bind" => doc.binds.push(toks[1..].iter().map(|t| t.0.clone()).collect()),
            other => warns.push(format!("linea {n}: directiva desconocida '{other}'; descartada")),
        }
    }
    Ok((version, doc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::{ActionMap, Device, Key, Source};

    fn mk() -> Settings {
        Settings::new(Schema::standard(&["master", "music"], &["1280x720", "1920x1080"], &["en", "es"]), ActionMap::standard())
    }
    fn parse(t: &str) -> Result<(Settings, Vec<String>), SettingsError> {
        let s = mk();
        Settings::parse(s.schema.clone(), s.keymap.clone(), t)
    }

    #[test]
    fn defecto_lecturas_tipadas() {
        let s = mk();
        assert!(s.is_default());
        assert_eq!(s.volume("master"), 1.0);
        assert_eq!(s.volume("nada"), 1.0);
        assert!(s.bool("video.vsync") && !s.bool("video.fullscreen"));
        assert_eq!(s.text("video.quality"), "high");
        assert_eq!(s.float("game.text_size"), 1.0);
        assert_eq!(s.int("nada"), 0);
        assert_eq!(s.text("nada"), "");
    }

    #[test]
    fn set_valida_y_anota_cambios() {
        let mut s = mk();
        s.set("audio.music", Value::Float(0.4)).unwrap();
        assert_eq!(s.volume("music"), 0.4f64 as f32);
        assert!(matches!(s.set("audio.music", Value::Float(2.0)), Err(SettingsError::Invalid { .. })));
        assert!(matches!(s.set("audio.music", Value::Bool(true)), Err(SettingsError::Invalid { .. })));
        assert!(matches!(s.set("nada", Value::Bool(true)), Err(SettingsError::UnknownKey(_))));
        assert!(matches!(s.set("video.quality", Value::Text("ultra9".into())), Err(SettingsError::Invalid { .. })));
        assert_eq!(s.volume("music"), 0.4f64 as f32, "los rechazos no cambian nada");
        s.set("audio.music", Value::Float(0.4)).unwrap();
        s.set("video.fullscreen", Value::Bool(true)).unwrap();
        assert_eq!(s.take_changes(), vec!["audio.music", "video.fullscreen"]);
        assert!(s.take_changes().is_empty());
        s.set("video.fullscreen", Value::Bool(true)).unwrap();
        assert!(!s.has_changes(), "mismo valor, sin cambio");
    }

    #[test]
    fn adjust_y_reset() {
        let mut s = mk();
        s.adjust("audio.master", -1);
        assert!((s.float("audio.master") - 0.95).abs() < 1e-9);
        s.adjust("game.language", 1);
        assert_eq!(s.text("game.language"), "es");
        s.adjust("game.language", 1);
        assert_eq!(s.text("game.language"), "en");
        s.adjust("nada", 1);
        s.reset_all();
        assert!(s.is_default());
        s.keymap_mut().rebind(Device::Keyboard, "jump", Source::Key(Key::Z)).unwrap();
        assert!(!s.is_default() && s.take_changes().contains(&"controls".to_string()));
        s.reset_controls();
        assert!(s.is_default());
        assert_eq!(s.take_changes(), vec!["controls"]);
        s.reset_controls();
        assert!(s.take_changes().is_empty());
    }

    #[test]
    fn texto_ida_y_vuelta() {
        let mut s = mk();
        s.set("audio.master", Value::Float(0.35)).unwrap();
        s.set("video.resolution", Value::Text("1920x1080".into())).unwrap();
        s.set("game.language", Value::Text("es".into())).unwrap();
        s.set("game.subtitles", Value::Bool(false)).unwrap();
        s.keymap_mut().rebind(Device::Keyboard, "jump", Source::Key(Key::Z)).unwrap();
        s.keymap_mut().clear(Device::Gamepad, "run");
        let t = s.to_text();
        assert!(t.starts_with("settings 1\n"));
        assert!(t.contains("set audio.master 0.35\n") && t.contains("set game.language \"es\"\n"));
        assert!(t.contains("set audio.music 1.0\n"), "los enteros decimales mantienen el punto");
        assert!(t.contains("bind jump kb key:Z\n") && t.contains("bind run pad\n"));
        let (n, w) = parse(&t).unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(n.to_text(), t);
        assert_eq!(n.float("audio.master"), 0.35);
        assert!(!n.has_changes());
    }

    #[test]
    fn cadenas_con_escapes() {
        let mut sc = Schema::new();
        sc.add(OptionDef::new("player.name", "n", "g", Kind::Text { max_len: 32 }, Value::Text("".into()))).unwrap();
        let mut s = Settings::new(sc.clone(), ActionMap::new(vec![]));
        let raro = "a \"b\" \\ # c";
        s.set("player.name", Value::Text(raro.into())).unwrap();
        let t = s.to_text();
        let (n, w) = Settings::parse(sc, ActionMap::new(vec![]), &t).unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(n.text("player.name"), raro);
    }

    #[test]
    fn comentarios_y_lineas_vacias() {
        let (s, w) = parse("# hola\n\nsettings 1  # version\n\nset audio.master 0.5 # medio\n").unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(s.float("audio.master"), 0.5);
    }

    #[test]
    fn errores_duros() {
        for mal in ["", "# nada\n", "set audio.master 1\n", "settings\n", "settings x\n", "settings 1 2\n", "\"settings\" 1\n", "settings \"1\"\n"] {
            assert!(matches!(parse(mal), Err(SettingsError::Header(_))), "{mal:?}");
        }
        assert_eq!(parse("settings 2\n").unwrap_err(), SettingsError::TooNew { found: 2, supported: 1 });
        assert_eq!(parse("settings 0\n").unwrap_err(), SettingsError::Migration("no hay migracion desde la version 0".into()));
        let grande = format!("settings 1\n{}", "# x\n".repeat(MAX_BYTES / 4 + 1));
        assert_eq!(parse(&grande).unwrap_err(), SettingsError::TooBig);
    }

    #[test]
    fn tolerancia_a_lineas_malas() {
        let t = "settings 1\n\
                 set audio.master 7\n\
                 set audio.music abc\n\
                 set nada 1\n\
                 set video.quality \"ultra9\"\n\
                 set video.vsync \"true\"\n\
                 set game.language es\n\
                 set video.fullscreen true extra\n\
                 set \"x\" 1\n\
                 set game.text_size nan\n\
                 set game.subtitles \"sin cerrar\n\
                 bind jump kb key:Nope\n\
                 bind zz kb key:A\n\
                 flota 3\n\
                 set video.fullscreen true\n";
        let (s, w) = parse(t).unwrap();
        assert_eq!(s.float("audio.master"), 1.0, "7 se recorta a 1");
        assert_eq!(s.float("audio.music"), 1.0, "ilegible: defecto");
        assert_eq!(s.text("video.quality"), "high");
        assert!(s.bool("video.vsync"));
        assert_eq!(s.text("game.language"), "en");
        assert!(s.bool("video.fullscreen"));
        assert_eq!(s.float("game.text_size"), 1.0);
        assert!(s.bool("game.subtitles"));
        assert!(s.keymap().is_default(Device::Keyboard));
        assert!(w.len() >= 11, "{} avisos: {w:?}", w.len());
        assert!(w.iter().any(|x| x.contains("'audio.master'") && x.contains("recorta") || x.contains("fuera de rango")));
    }

    #[test]
    fn conflicto_en_fichero_editado_se_avisa() {
        let (s, w) = parse("settings 1\nbind jump kb key:E\n").unwrap();
        assert!(w.iter().any(|x| x.contains("conflicto") && x.contains("jump") && x.contains("interact")), "{w:?}");
        assert_eq!(s.keymap().sources(Device::Keyboard, "jump"), &[Source::Key(Key::E)]);
    }

    fn mig0(d: &mut RawDoc) -> Result<(), String> {
        // sintetica: la v1 llamaba "audio.main" a lo que la v2 llama "audio.master", y guardaba el volumen 0..100
        for (k, v, _) in &mut d.sets {
            if k == "audio.main" {
                *k = "audio.master".into();
                let n: f64 = v.parse().map_err(|_| "volumen ilegible".to_string())?;
                *v = format!("{}", n / 100.0);
            }
        }
        Ok(())
    }
    fn mig_malo(_: &mut RawDoc) -> Result<(), String> {
        Err("roto".into())
    }

    #[test]
    fn migracion_de_versiones() {
        let s = mk();
        let migs = [Migration { from: 1, apply: mig0 }];
        let (n, w) = Settings::parse_with(s.schema.clone(), s.keymap.clone(), "settings 1\nset audio.main 40\nset video.vsync false\n", 2, &migs).unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(n.float("audio.master"), 0.4);
        assert!(!n.bool("video.vsync"));
        // sin migracion registrada
        assert!(matches!(Settings::parse_with(s.schema.clone(), s.keymap.clone(), "settings 1\n", 3, &migs), Err(SettingsError::Migration(_))));
        // migracion que falla
        let malas = [Migration { from: 1, apply: mig_malo }];
        let e = Settings::parse_with(s.schema.clone(), s.keymap.clone(), "settings 1\n", 2, &malas).unwrap_err();
        assert_eq!(e, SettingsError::Migration("version 1: roto".into()));
        let e = Settings::parse_with(s.schema.clone(), s.keymap.clone(), "settings 1\nset audio.main x\n", 2, &migs).unwrap_err();
        assert!(matches!(e, SettingsError::Migration(_)));
    }

    fn tmpdir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("settings_test_{n}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn guardar_y_cargar_fichero() {
        let d = tmpdir("io");
        let p = d.join("sub").join("settings.txt");
        let mut s = mk();
        s.set("audio.music", Value::Float(0.1)).unwrap();
        s.save(&p).unwrap();
        assert!(!d.join("sub").join("settings.txt.tmp").exists());
        let (n, w) = Settings::load_or_default(&p, s.schema.clone(), s.keymap.clone(), VERSION, &[]);
        assert!(w.is_empty());
        assert_eq!(n.float("audio.music"), 0.1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn fichero_ausente_o_roto_da_defecto_sin_perder_el_original() {
        let d = tmpdir("bad");
        std::fs::create_dir_all(&d).unwrap();
        let s = mk();
        let p = d.join("s.txt");
        let (n, w) = Settings::load_or_default(&p, s.schema.clone(), s.keymap.clone(), VERSION, &[]);
        assert!(n.is_default() && w.is_empty());
        std::fs::write(&p, "esto no es un fichero de opciones\n").unwrap();
        let (n, w) = Settings::load_or_default(&p, s.schema.clone(), s.keymap.clone(), VERSION, &[]);
        assert!(n.is_default());
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("s.txt.bad"), "{w:?}");
        assert!(!p.exists() && d.join("s.txt.bad").exists());
        std::fs::write(&p, [0xffu8, 0xfe, 0x00]).unwrap();
        let (_, w) = Settings::load_or_default(&p, s.schema.clone(), s.keymap.clone(), VERSION, &[]);
        assert!(w[0].contains("UTF-8"), "{w:?}");
        std::fs::write(&p, "settings 9\n").unwrap();
        let (_, w) = Settings::load_or_default(&p, s.schema.clone(), s.keymap.clone(), VERSION, &[]);
        assert!(w[0].contains("mas nueva"), "{w:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn carpeta_en_lugar_de_fichero_no_entra_en_panico() {
        let d = tmpdir("dir");
        std::fs::create_dir_all(&d).unwrap();
        let s = mk();
        let (n, w) = Settings::load_or_default(&d, s.schema.clone(), s.keymap.clone(), VERSION, &[]);
        assert!(n.is_default() && !w.is_empty());
        assert!(s.save(&d).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
