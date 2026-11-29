//! Tema de interfaz en un fichero de texto recargable (al estilo `.dmap`).
//!
//! Formato (una directiva por línea; `#` abre un comentario si va al inicio de línea o tras espacio):
//! ```text
//! dtheme 1
//! color panel #101828e0          # nombre y color #rrggbb o #rrggbbaa
//! metric radius 8                # nombre y número (unidades de interfaz)
//! effect shadow                  # none | shadow | outline  (efecto de texto por defecto)
//! font /ruta/a/fuente.ttf 0      # ruta que da el juego y, opcional, índice dentro de una colección
//! ```
//! El tema no trae fuentes ni imágenes: solo nombra rutas que el juego aporta. Las rutas relativas se
//! resuelven respecto al fichero del tema ([`Theme::resolve_fonts`]). [`ThemeWatcher`] vigila el fichero y
//! entrega un tema nuevo solo si se parsea bien (uno inválido se rechaza y se conserva el anterior).

use crate::text::parse_hex_color;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Efecto de legibilidad del texto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextEffect {
    None,
    #[default]
    Shadow,
    Outline,
}

/// Error de parseo con número de línea (desde 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeError {
    pub line: usize,
    pub msg: String,
}
impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "tema, linea {}: {}", self.line, self.msg)
    }
}
impl std::error::Error for ThemeError {}

/// Fuente nombrada por el tema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontRef {
    pub path: PathBuf,
    pub index: u32,
}

/// Tema: colores y medidas con nombre, efecto de texto y lista de fuentes.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Theme {
    pub colors: BTreeMap<String, [f32; 4]>,
    pub metrics: BTreeMap<String, f32>,
    pub effect: TextEffect,
    pub fonts: Vec<FontRef>,
}

fn strip_comment(l: &str) -> &str {
    let mut prev_space = true;
    for (i, c) in l.char_indices() {
        if c == '#' && prev_space {
            // un '#' pegado a una palabra de color (#rrggbb) no es comentario si sigue un digito hex tras espacio
            let rest = &l[i + 1..];
            let is_color = rest.chars().take_while(|c| c.is_ascii_hexdigit()).count();
            if is_color == 6 || is_color == 8 {
                if i > 0 {
                    prev_space = false;
                    continue;
                }
            }
            return &l[..i];
        }
        prev_space = c.is_whitespace();
    }
    l
}

impl Theme {
    /// Interpreta el texto de un tema.
    pub fn parse(src: &str) -> Result<Theme, ThemeError> {
        let mut t = Theme::default();
        let mut seen_header = false;
        for (n, raw) in src.lines().enumerate() {
            let line = n + 1;
            let err = |msg: &str| ThemeError { line, msg: msg.to_string() };
            let l = strip_comment(raw).trim();
            if l.is_empty() {
                continue;
            }
            let mut it = l.split_whitespace();
            let key = it.next().unwrap();
            if !seen_header {
                if key != "dtheme" {
                    return Err(err("falta la cabecera `dtheme 1`"));
                }
                match it.next() {
                    Some("1") => {}
                    Some(v) => return Err(err(&format!("version de tema no soportada: {v}"))),
                    None => return Err(err("falta la version")),
                }
                seen_header = true;
                continue;
            }
            match key {
                "color" => {
                    let name = it.next().ok_or_else(|| err("falta el nombre del color"))?;
                    let v = it.next().ok_or_else(|| err("falta el valor del color"))?;
                    let c = parse_hex_color(v).ok_or_else(|| err(&format!("color no valido: {v}")))?;
                    if it.next().is_some() {
                        return Err(err("sobran campos en `color`"));
                    }
                    t.colors.insert(name.to_string(), c);
                }
                "metric" => {
                    let name = it.next().ok_or_else(|| err("falta el nombre de la medida"))?;
                    let v = it.next().ok_or_else(|| err("falta el valor de la medida"))?;
                    let x: f32 = v.parse().map_err(|_| err(&format!("numero no valido: {v}")))?;
                    if !x.is_finite() {
                        return Err(err("la medida debe ser finita"));
                    }
                    if it.next().is_some() {
                        return Err(err("sobran campos en `metric`"));
                    }
                    t.metrics.insert(name.to_string(), x);
                }
                "effect" => {
                    t.effect = match it.next() {
                        Some("none") => TextEffect::None,
                        Some("shadow") => TextEffect::Shadow,
                        Some("outline") => TextEffect::Outline,
                        Some(o) => return Err(err(&format!("efecto desconocido: {o}"))),
                        None => return Err(err("falta el efecto")),
                    };
                }
                "font" => {
                    // la ruta es todo el resto salvo un ultimo campo numerico opcional (indice)
                    let rest: Vec<&str> = it.collect();
                    if rest.is_empty() {
                        return Err(err("falta la ruta de la fuente"));
                    }
                    let (path, index) = match rest.last().and_then(|s| s.parse::<u32>().ok()) {
                        Some(i) if rest.len() > 1 => (rest[..rest.len() - 1].join(" "), i),
                        _ => (rest.join(" "), 0),
                    };
                    t.fonts.push(FontRef { path: PathBuf::from(path), index });
                }
                o => return Err(err(&format!("directiva desconocida: {o}"))),
            }
        }
        if !seen_header {
            return Err(ThemeError { line: 1, msg: "fichero vacio: falta `dtheme 1`".into() });
        }
        Ok(t)
    }
    /// Lee y parsea un fichero de tema; resuelve las rutas de fuentes relativas respecto a su carpeta.
    pub fn load(path: impl AsRef<Path>) -> Result<Theme, String> {
        let p = path.as_ref();
        let s = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let mut t = Theme::parse(&s).map_err(|e| format!("{}: {e}", p.display()))?;
        t.resolve_fonts(p.parent().unwrap_or(Path::new("")));
        Ok(t)
    }
    /// Hace absolutas respecto a `base` las rutas de fuente relativas.
    pub fn resolve_fonts(&mut self, base: &Path) {
        for f in &mut self.fonts {
            if f.path.is_relative() {
                f.path = base.join(&f.path);
            }
        }
    }
    /// Color con nombre o `default`.
    pub fn color(&self, name: &str, default: [f32; 4]) -> [f32; 4] {
        self.colors.get(name).copied().unwrap_or(default)
    }
    /// Medida con nombre o `default`.
    pub fn metric(&self, name: &str, default: f32) -> f32 {
        self.metrics.get(name).copied().unwrap_or(default)
    }
    /// Tema por defecto razonable (oscuro, azulado).
    pub fn builtin() -> Theme {
        Theme::parse(DEFAULT_THEME).expect("tema incrustado valido")
    }
}

/// Texto del tema por defecto.
pub const DEFAULT_THEME: &str = "dtheme 1
color text #f2f4f8
color text_dim #aab2c0
color panel #141c2ce6
color panel_border #8ab4f8
color shadow #000000b0
color outline #000000
color accent #ffd166
metric ref_height 1080
metric font_px 24
metric radius 8
metric border 2
metric padding 12
metric shadow_offset 1.5
metric outline 1
metric line_spacing 1.1
effect shadow
";

/// Vigila un fichero de tema (fecha y tamaño) para recarga en caliente.
pub struct ThemeWatcher {
    path: PathBuf,
    stamp: Option<(SystemTime, u64)>,
}

/// Resultado de [`ThemeWatcher::poll`].
#[derive(Debug)]
pub enum ThemeReload {
    Unchanged,
    Loaded(Theme),
    /// El fichero cambió pero no es válido: se conserva el tema anterior.
    Rejected(String),
}

impl ThemeWatcher {
    pub fn new(path: impl AsRef<Path>) -> Self {
        ThemeWatcher { path: path.as_ref().to_path_buf(), stamp: None }
    }
    /// Comprueba el fichero; la primera llamada carga el tema.
    pub fn poll(&mut self) -> ThemeReload {
        let Ok(md) = std::fs::metadata(&self.path) else { return ThemeReload::Unchanged };
        let stamp = (md.modified().unwrap_or(SystemTime::UNIX_EPOCH), md.len());
        if self.stamp == Some(stamp) {
            return ThemeReload::Unchanged;
        }
        self.stamp = Some(stamp);
        match Theme::load(&self.path) {
            Ok(t) => ThemeReload::Loaded(t),
            Err(e) => ThemeReload::Rejected(e),
        }
    }
}
