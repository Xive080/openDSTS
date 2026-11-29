//! Valores tipados de opciones y su esquema (rangos, listas de opciones, valores por defecto).

use std::fmt;

/// Valor de una opcion.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Float(x) => write!(f, "{x}"),
            Value::Text(s) => write!(f, "{s}"),
        }
    }
}

/// Tipo y limites de una opcion.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Bool,
    Int { min: i64, max: i64, step: i64 },
    Float { min: f64, max: f64, step: f64 },
    /// Una cadena entre varias (almacenada como `Value::Text`).
    Choice(Vec<String>),
    /// Cadena libre de hasta `max_len` caracteres, sin saltos de linea.
    Text { max_len: usize },
}

/// Definicion de una opcion.
#[derive(Clone, Debug, PartialEq)]
pub struct OptionDef {
    pub key: String,
    pub label: String,
    /// Seccion en la pantalla de opciones.
    pub group: String,
    pub kind: Kind,
    pub default: Value,
}

fn valid_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 64 && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
}

impl OptionDef {
    pub fn new(key: &str, label: &str, group: &str, kind: Kind, default: Value) -> OptionDef {
        OptionDef { key: key.into(), label: label.into(), group: group.into(), kind, default }
    }
    pub fn boolean(key: &str, label: &str, group: &str, default: bool) -> OptionDef {
        Self::new(key, label, group, Kind::Bool, Value::Bool(default))
    }
    pub fn float(key: &str, label: &str, group: &str, min: f64, max: f64, step: f64, default: f64) -> OptionDef {
        Self::new(key, label, group, Kind::Float { min, max, step }, Value::Float(default))
    }
    pub fn int(key: &str, label: &str, group: &str, min: i64, max: i64, step: i64, default: i64) -> OptionDef {
        Self::new(key, label, group, Kind::Int { min, max, step }, Value::Int(default))
    }
    pub fn choice(key: &str, label: &str, group: &str, choices: &[&str], default: &str) -> OptionDef {
        Self::new(key, label, group, Kind::Choice(choices.iter().map(|s| s.to_string()).collect()), Value::Text(default.into()))
    }

    /// Comprueba la definicion misma (clave valida, rangos coherentes, por defecto valido).
    pub fn check(&self) -> Result<(), String> {
        if !valid_key(&self.key) {
            return Err(format!("clave invalida '{}' (a-z, 0-9, _ y .)", self.key));
        }
        match &self.kind {
            Kind::Int { min, max, step } if min > max || *step <= 0 => return Err(format!("{}: rango entero invalido", self.key)),
            Kind::Float { min, max, step } if !(min <= max && *step > 0.0 && min.is_finite() && max.is_finite() && step.is_finite()) => {
                return Err(format!("{}: rango decimal invalido", self.key))
            }
            Kind::Choice(c) if c.is_empty() => return Err(format!("{}: lista de opciones vacia", self.key)),
            _ => {}
        }
        self.validate(&self.default).map(|_| ()).map_err(|e| format!("{}: por defecto invalido ({e})", self.key))
    }

    /// Valida estrictamente un valor (tipo y rango). Un entero se acepta en una opcion decimal.
    pub fn validate(&self, v: &Value) -> Result<Value, String> {
        match (&self.kind, v) {
            (Kind::Bool, Value::Bool(_)) => Ok(v.clone()),
            (Kind::Int { min, max, .. }, Value::Int(i)) => {
                if (min..=max).contains(&i) {
                    Ok(v.clone())
                } else {
                    Err(format!("{i} fuera de rango {min}..{max}"))
                }
            }
            (Kind::Float { min, max, .. }, Value::Float(_) | Value::Int(_)) => {
                let x = match v {
                    Value::Float(x) => *x,
                    Value::Int(i) => *i as f64,
                    _ => unreachable!(),
                };
                if !x.is_finite() {
                    Err("no es un numero finito".into())
                } else if x < *min || x > *max {
                    Err(format!("{x} fuera de rango {min}..{max}"))
                } else {
                    Ok(Value::Float(x))
                }
            }
            (Kind::Choice(c), Value::Text(s)) => {
                if c.contains(s) {
                    Ok(v.clone())
                } else {
                    Err(format!("'{s}' no es una de {c:?}"))
                }
            }
            (Kind::Text { max_len }, Value::Text(s)) => {
                if s.chars().count() > *max_len {
                    Err(format!("mas de {max_len} caracteres"))
                } else if s.contains('\n') || s.contains('\r') {
                    Err("contiene saltos de linea".into())
                } else {
                    Ok(v.clone())
                }
            }
            _ => Err("tipo de valor incorrecto".into()),
        }
    }

    /// Lleva un valor del tipo correcto al rango (decimales no finitos y cadenas invalidas dan el defecto).
    pub fn clamp(&self, v: &Value) -> Value {
        match (&self.kind, v) {
            (Kind::Int { min, max, .. }, Value::Int(i)) => Value::Int((*i).clamp(*min, *max)),
            (Kind::Float { min, max, .. }, Value::Float(x)) if x.is_finite() => Value::Float(x.clamp(*min, *max)),
            (Kind::Float { min, max, .. }, Value::Int(i)) => Value::Float((*i as f64).clamp(*min, *max)),
            (Kind::Text { max_len }, Value::Text(s)) => Value::Text(s.chars().filter(|c| *c != '\n' && *c != '\r').take(*max_len).collect()),
            _ => self.validate(v).unwrap_or_else(|_| self.default.clone()),
        }
    }

    /// Texto de la lectura de un valor para la interfaz.
    pub fn display(&self, v: &Value) -> String {
        match (&self.kind, v) {
            (_, Value::Bool(b)) => (if *b { "Si" } else { "No" }).into(),
            (Kind::Float { min, max, .. }, Value::Float(x)) if *min == 0.0 && *max == 1.0 => format!("{}%", (x * 100.0).round() as i64),
            (_, Value::Float(x)) => format!("{}", (x * 100.0).round() / 100.0),
            (_, other) => other.to_string(),
        }
    }

    /// Fraccion 0..1 del valor dentro de su rango, para dibujar una barra (solo numericos).
    pub fn fraction(&self, v: &Value) -> Option<f32> {
        match (&self.kind, v) {
            (Kind::Float { min, max, .. }, Value::Float(x)) if max > min => Some(((x - min) / (max - min)).clamp(0.0, 1.0) as f32),
            (Kind::Int { min, max, .. }, Value::Int(i)) if max > min => Some(((*i - min) as f64 / (*max - min) as f64).clamp(0.0, 1.0) as f32),
            _ => None,
        }
    }

    /// Mueve el valor `dir` pasos (-1/+1). Booleanos alternan; numericos se detienen en los limites; listas dan la vuelta.
    pub fn step(&self, v: &Value, dir: i32) -> Value {
        match (&self.kind, v) {
            (Kind::Bool, Value::Bool(b)) => Value::Bool(!b),
            (Kind::Int { min, max, step }, Value::Int(i)) => Value::Int((i + step * dir as i64).clamp(*min, *max)),
            (Kind::Float { min, max, step }, Value::Float(x)) => {
                // redondea al multiplo del paso para no acumular error
                let n = ((x - min) / step).round() + dir as f64;
                Value::Float((min + n * step).clamp(*min, *max))
            }
            (Kind::Choice(c), Value::Text(s)) => {
                let i = c.iter().position(|x| x == s).unwrap_or(0) as i64;
                Value::Text(c[(i + dir as i64).rem_euclid(c.len() as i64) as usize].clone())
            }
            _ => v.clone(),
        }
    }
}

/// Lista ordenada de opciones.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Schema {
    defs: Vec<OptionDef>,
}

impl Schema {
    pub fn new() -> Schema {
        Schema::default()
    }
    /// Anade una opcion. Rechaza claves repetidas o definiciones incoherentes.
    pub fn add(&mut self, d: OptionDef) -> Result<(), String> {
        d.check()?;
        if self.get(&d.key).is_some() {
            return Err(format!("clave repetida '{}'", d.key));
        }
        self.defs.push(d);
        Ok(())
    }
    pub fn with(mut self, d: OptionDef) -> Schema {
        if let Err(e) = self.add(d) {
            panic!("esquema de opciones invalido: {e}");
        }
        self
    }
    pub fn defs(&self) -> &[OptionDef] {
        &self.defs
    }
    pub fn get(&self, key: &str) -> Option<&OptionDef> {
        self.defs.iter().find(|d| d.key == key)
    }

    /// Opciones genericas: un volumen por bus (`audio.<bus>`), video (`video.resolution|fullscreen|vsync|quality`)
    /// y juego (`game.language|subtitles|text_size`). Las listas vacias dan una cadena libre / sin opcion de resolucion.
    pub fn standard(buses: &[&str], resolutions: &[&str], languages: &[&str]) -> Schema {
        let mut s = Schema::new();
        for b in buses {
            let label = format!("Volumen {b}");
            s = s.with(OptionDef::float(&format!("audio.{b}"), &label, "Audio", 0.0, 1.0, 0.05, 1.0));
        }
        if !resolutions.is_empty() {
            s = s.with(OptionDef::choice("video.resolution", "Resolucion", "Video", resolutions, resolutions[0]));
        }
        s = s
            .with(OptionDef::boolean("video.fullscreen", "Pantalla completa", "Video", false))
            .with(OptionDef::boolean("video.vsync", "Sincronia vertical", "Video", true))
            .with(OptionDef::choice("video.quality", "Calidad grafica", "Video", &["low", "medium", "high", "ultra"], "high"));
        s = if languages.is_empty() {
            s.with(OptionDef::new("game.language", "Idioma", "Juego", Kind::Text { max_len: 16 }, Value::Text("en".into())))
        } else {
            s.with(OptionDef::choice("game.language", "Idioma", "Juego", languages, languages[0]))
        };
        s.with(OptionDef::boolean("game.subtitles", "Subtitulos", "Juego", true)).with(OptionDef::float("game.text_size", "Tamano del texto", "Juego", 0.75, 2.0, 0.25, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validacion_de_tipos_y_rangos() {
        let f = OptionDef::float("a.b", "x", "g", 0.0, 1.0, 0.1, 0.5);
        assert!(f.validate(&Value::Float(0.3)).is_ok());
        assert_eq!(f.validate(&Value::Int(1)).unwrap(), Value::Float(1.0));
        assert!(f.validate(&Value::Float(1.5)).is_err());
        assert!(f.validate(&Value::Float(f64::NAN)).is_err());
        assert!(f.validate(&Value::Bool(true)).is_err());
        let i = OptionDef::int("n", "x", "g", 1, 5, 1, 3);
        assert!(i.validate(&Value::Int(0)).is_err() && i.validate(&Value::Int(5)).is_ok());
        assert!(i.validate(&Value::Float(2.0)).is_err());
        let c = OptionDef::choice("c", "x", "g", &["a", "b"], "a");
        assert!(c.validate(&Value::Text("b".into())).is_ok() && c.validate(&Value::Text("z".into())).is_err());
        let t = OptionDef::new("t", "x", "g", Kind::Text { max_len: 3 }, Value::Text("ab".into()));
        assert!(t.validate(&Value::Text("abcd".into())).is_err());
        assert!(t.validate(&Value::Text("a\nb".into())).is_err());
    }

    #[test]
    fn definiciones_incoherentes_se_rechazan() {
        let mut s = Schema::new();
        assert!(s.add(OptionDef::float("A", "x", "g", 0.0, 1.0, 0.1, 0.5)).is_err(), "clave en mayusculas");
        assert!(s.add(OptionDef::float("a", "x", "g", 1.0, 0.0, 0.1, 0.5)).is_err());
        assert!(s.add(OptionDef::float("a", "x", "g", 0.0, 1.0, 0.0, 0.5)).is_err());
        assert!(s.add(OptionDef::float("a", "x", "g", 0.0, 1.0, 0.1, 2.0)).is_err(), "defecto fuera de rango");
        assert!(s.add(OptionDef::new("a", "x", "g", Kind::Choice(vec![]), Value::Text("".into()))).is_err());
        assert!(s.add(OptionDef::boolean("a", "x", "g", true)).is_ok());
        assert!(s.add(OptionDef::boolean("a", "x", "g", true)).is_err(), "repetida");
    }

    #[test]
    fn paso_y_clamp() {
        let f = OptionDef::float("a", "x", "g", 0.0, 1.0, 0.05, 1.0);
        let mut v = Value::Float(0.9);
        for _ in 0..10 {
            v = f.step(&v, 1);
        }
        assert_eq!(v, Value::Float(1.0));
        let mut v = Value::Float(1.0);
        for _ in 0..20 {
            v = f.step(&v, -1);
        }
        assert_eq!(v, Value::Float(0.0), "sin error acumulado en los limites");
        let c = OptionDef::choice("c", "x", "g", &["a", "b", "c"], "a");
        assert_eq!(c.step(&Value::Text("c".into()), 1), Value::Text("a".into()));
        assert_eq!(c.step(&Value::Text("a".into()), -1), Value::Text("c".into()));
        assert_eq!(f.clamp(&Value::Float(7.0)), Value::Float(1.0));
        assert_eq!(f.clamp(&Value::Float(f64::INFINITY)), Value::Float(1.0), "infinito fuera de rango (no finito) usa el defecto");
        assert_eq!(f.clamp(&Value::Bool(true)), Value::Float(1.0));
        let b = OptionDef::boolean("b", "x", "g", false);
        assert_eq!(b.step(&Value::Bool(false), -1), Value::Bool(true));
    }

    #[test]
    fn lecturas_y_fraccion() {
        let f = OptionDef::float("a", "x", "g", 0.0, 1.0, 0.05, 1.0);
        assert_eq!(f.display(&Value::Float(0.8)), "80%");
        assert_eq!(f.fraction(&Value::Float(0.25)), Some(0.25));
        let t = OptionDef::float("t", "x", "g", 0.75, 2.0, 0.25, 1.0);
        assert_eq!(t.display(&Value::Float(1.25)), "1.25");
        assert_eq!(OptionDef::boolean("b", "x", "g", true).display(&Value::Bool(true)), "Si");
        assert!(OptionDef::boolean("b", "x", "g", true).fraction(&Value::Bool(true)).is_none());
    }

    #[test]
    fn esquema_estandar_es_valido() {
        let s = Schema::standard(&["master", "music", "sfx"], &["1280x720", "1920x1080"], &["en", "es"]);
        assert!(s.get("audio.music").is_some() && s.get("video.vsync").is_some() && s.get("game.text_size").is_some());
        assert_eq!(s.get("game.language").unwrap().default, Value::Text("en".into()));
        let s = Schema::standard(&[], &[], &[]);
        assert!(s.get("video.resolution").is_none());
        assert!(matches!(s.get("game.language").unwrap().kind, Kind::Text { .. }));
    }
}
