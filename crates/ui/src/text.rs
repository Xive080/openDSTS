//! Texto: marcas en línea, medida, ajuste de línea por palabras, alineación y máquina de escribir.
//!
//! Todo es función pura sobre un [`FontSet`] (sin GPU), así que se puede probar sin ventana.
//!
//! Marcas: `{color:#rrggbb}` o `{color:#rrggbbaa}` abre un color, `{/}` vuelve al anterior (pila), `{{` es una
//! llave literal. Una marca mal formada se deja tal cual como texto. Las marcas no cuentan como caracteres
//! visibles (ni para medir ni para la máquina de escribir).
//!
//! Ajuste: se corta en espacios; una palabra más ancha que la caja se parte por caracteres; entre caracteres
//! CJK (U+2E80 en adelante) se puede cortar en cualquier sitio y no se deja signo de cierre al inicio de línea.
//! No hay kerning (avance fijo por glifo).

use crate::font::FontSet;

/// Carácter con su color en línea (`None` = el color base del estilo).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StyledChar {
    pub ch: char,
    pub color: Option<[f32; 4]>,
}

/// Alineación horizontal de las líneas dentro de la caja.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// Convierte `#rrggbb` o `#rrggbbaa` (con o sin `#`) a `[r,g,b,a]` en 0..1 (sRGB).
pub fn parse_hex_color(s: &str) -> Option<[f32; 4]> {
    let h = s.strip_prefix('#').unwrap_or(s);
    if (h.len() != 6 && h.len() != 8) || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap() as f32 / 255.0;
    Some([b(0), b(2), b(4), if h.len() == 8 { b(6) } else { 1.0 }])
}

/// Descompone `text` con marcas en caracteres con color.
pub fn parse_markup(text: &str) -> Vec<StyledChar> {
    let cs: Vec<char> = text.chars().collect();
    let mut out = Vec::with_capacity(cs.len());
    let mut stack: Vec<[f32; 4]> = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c == '{' {
            if cs.get(i + 1) == Some(&'{') {
                out.push(StyledChar { ch: '{', color: stack.last().copied() });
                i += 2;
                continue;
            }
            if let Some(end) = cs[i..].iter().position(|&x| x == '}') {
                let body: String = cs[i + 1..i + end].iter().collect();
                if body == "/" {
                    stack.pop();
                    i += end + 1;
                    continue;
                }
                if let Some(col) = body.strip_prefix("color:").and_then(parse_hex_color) {
                    stack.push(col);
                    i += end + 1;
                    continue;
                }
            }
        }
        out.push(StyledChar { ch: c, color: stack.last().copied() });
        i += 1;
    }
    out
}

/// Un glifo colocado: posición del origen izquierdo de la línea (`x`) y del borde superior de la línea (`y`),
/// relativas a la esquina de la caja de texto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub ch: char,
    pub x: f32,
    pub y: f32,
    pub color: Option<[f32; 4]>,
    /// Posición del carácter en la entrada (para la máquina de escribir).
    pub index: usize,
}

/// Resultado de la maquetación.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLayout {
    pub glyphs: Vec<Placed>,
    /// Ancho de cada línea (sin el espacio final).
    pub line_widths: Vec<f32>,
    /// Ancho de la línea más larga.
    pub width: f32,
    pub height: f32,
    /// Distancia de la parte alta de la línea a su línea base.
    pub ascent: f32,
    pub line_height: f32,
}

fn is_cjk(c: char) -> bool {
    (c as u32) >= 0x2E80
}
/// Signos que no deben quedar al inicio de línea.
fn is_closing(c: char) -> bool {
    "、。，．・：；？！）」』】〕〉》ー々ぁぃぅぇぉっゃゅょゎ!?),.;:".contains(c)
}

/// Mensaje de aviso si no hay fuente vectorial y `text` trae caracteres fuera de la bitmap
/// (acentos, eñe, signos invertidos...), que saldrían como `?`. `None` si todo es representable.
pub fn missing_font_warning(fonts: &FontSet, text: &str) -> Option<String> {
    if fonts.has_vector() {
        return None;
    }
    let bad: Vec<char> = text.chars().filter(|c| !(c.is_ascii_graphic() || matches!(c, ' ' | '\n' | '\t'))).collect();
    if bad.is_empty() {
        return None;
    }
    let ej: String = bad.iter().take(5).collect();
    Some(format!("AVISO ui: no hay fuente vectorial cargada y el texto tiene caracteres que la fuente bitmap no dibuja ({ej}); saldran como '?'. Pase --ui-font fuente.ttf (o cargue una con FontSet::load)."))
}

static FONT_WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Emite por stderr, UNA sola vez por proceso, el aviso de [`missing_font_warning`].
/// Devuelve `true` si lo emitió en esta llamada.
pub fn warn_missing_font_once(fonts: &FontSet, text: &str) -> bool {
    warn_once_with(&FONT_WARNED, fonts, text, |m| eprintln!("{m}"))
}

fn warn_once_with(flag: &std::sync::atomic::AtomicBool, fonts: &FontSet, text: &str, out: impl FnOnce(&str)) -> bool {
    use std::sync::atomic::Ordering::SeqCst;
    if flag.load(SeqCst) {
        return false;
    }
    match missing_font_warning(fonts, text) {
        Some(m) if !flag.swap(true, SeqCst) => { out(&m); true }
        _ => false,
    }
}

/// Maqueta `text` (ya sin marcas) a `px` píxeles. `max_width`: ancho de la caja para ajustar líneas
/// (`None` = sin ajuste). `spacing`: multiplicador del interlineado (1.0 = el de la fuente).
pub fn layout(fonts: &FontSet, text: &[StyledChar], px: f32, max_width: Option<f32>, align: Align, spacing: f32) -> TextLayout {
    if !fonts.has_vector() {
        let plain: String = text.iter().map(|s| s.ch).collect();
        warn_missing_font_once(fonts, &plain);
    }
    let m = fonts.line_metrics(px);
    let line_h = m.height() * spacing;
    let adv: Vec<f32> = text.iter().map(|s| if s.ch == '\t' { fonts.advance(' ', px) * 4.0 } else { fonts.advance(s.ch, px) }).collect();
    // lineas como rangos [a, b) de indices, mas el ancho visible
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    let n = text.len();
    let mut i = 0;
    let mut w = 0.0f32; // ancho acumulado de la linea actual
    let mut last_break: Option<usize> = None; // indice donde se puede cortar (la linea acaba antes de el)
    while i < n {
        let c = text[i].ch;
        if c == '\n' {
            lines.push((start, i));
            start = i + 1;
            w = 0.0;
            last_break = None;
            i += 1;
            continue;
        }
        let is_space = c == ' ' || c == '\t';
        if let Some(maxw) = max_width {
            // el espacio final no cuenta para decidir si cabe
            if !is_space && w + adv[i] > maxw + 0.001 && i > start {
                let cut = match last_break {
                    Some(b) if b > start => b,
                    _ => i, // palabra mas larga que la caja: partir por caracteres
                };
                lines.push((start, cut));
                // saltar espacios al inicio de la nueva linea
                let mut ns = cut;
                while ns < n && (text[ns].ch == ' ') {
                    ns += 1;
                }
                start = ns;
                i = ns;
                w = 0.0;
                last_break = None;
                continue;
            }
        }
        w += adv[i];
        // puntos de corte: despues de un espacio, o entre caracteres CJK (no antes de un cierre)
        if is_space {
            last_break = Some(i + 1);
        } else if is_cjk(c) && text.get(i + 1).map_or(false, |nx| !is_closing(nx.ch)) {
            last_break = Some(i + 1);
        }
        i += 1;
    }
    lines.push((start, n));
    let mut glyphs = Vec::new();
    let mut widths = Vec::new();
    for (li, &(a, b)) in lines.iter().enumerate() {
        // ancho sin espacios finales
        let mut e = b;
        while e > a && text[e - 1].ch == ' ' {
            e -= 1;
        }
        let lw: f32 = adv[a..e].iter().sum();
        widths.push(lw);
        let avail = max_width.unwrap_or(lw);
        let x0 = match align {
            Align::Left => 0.0,
            Align::Center => ((avail - lw) * 0.5).max(0.0),
            Align::Right => (avail - lw).max(0.0),
        };
        let y = li as f32 * line_h;
        let mut x = x0;
        for k in a..e {
            if text[k].ch != ' ' && text[k].ch != '\t' && !text[k].ch.is_control() {
                glyphs.push(Placed { ch: text[k].ch, x, y, color: text[k].color, index: k });
            }
            x += adv[k];
        }
    }
    let width = widths.iter().cloned().fold(0.0, f32::max);
    let height = if lines.is_empty() { 0.0 } else { (lines.len() - 1) as f32 * line_h + m.ascent - m.descent };
    TextLayout { glyphs, line_widths: widths, width, height, ascent: m.ascent, line_height: line_h }
}

/// Mide `text` con marcas, sin ajuste de línea: (ancho, alto) en píxeles.
pub fn measure(fonts: &FontSet, text: &str, px: f32) -> (f32, f32) {
    let l = layout(fonts, &parse_markup(text), px, None, Align::Left, 1.0);
    (l.width, l.height)
}

/// Efecto de máquina de escribir: revelado por tiempo, con pausa extra tras signos de puntuación.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Typewriter {
    /// Caracteres por segundo.
    pub cps: f32,
    /// Segundos extra tras `. ! ? , ; :` (y sus equivalentes japoneses).
    pub pause: f32,
}
impl Default for Typewriter {
    fn default() -> Self {
        Typewriter { cps: 30.0, pause: 0.2 }
    }
}
impl Typewriter {
    /// Cuántos caracteres de `text` son visibles tras `elapsed` segundos (los espacios y saltos de línea cuentan
    /// pero no esperan). Función pura y monótona; con `cps <= 0` se ve todo.
    pub fn visible(&self, text: &[StyledChar], elapsed: f32) -> usize {
        if self.cps <= 0.0 || elapsed.is_nan() {
            return text.len();
        }
        let per = 1.0 / self.cps;
        let mut t = 0.0f32;
        for (i, s) in text.iter().enumerate() {
            if s.ch != ' ' && s.ch != '\n' {
                t += per;
            }
            if elapsed < t {
                return i;
            }
            if ".!?,;:。、！？，".contains(s.ch) {
                t += self.pause;
                if elapsed < t {
                    return i + 1;
                }
            }
        }
        text.len()
    }
    /// Duración total hasta mostrar todo el texto.
    pub fn duration(&self, text: &[StyledChar]) -> f32 {
        if self.cps <= 0.0 {
            return 0.0;
        }
        text.iter().map(|s| (if s.ch != ' ' && s.ch != '\n' { 1.0 / self.cps } else { 0.0 }) + if ".!?,;:。、！？，".contains(s.ch) { self.pause } else { 0.0 }).sum()
    }
}

#[cfg(test)]
mod aviso_fuente_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn avisa_solo_con_caracteres_fuera_de_la_bitmap() {
        let f = FontSet::new();
        assert!(missing_font_warning(&f, "Hola, mundo 123").is_none());
        let m = missing_font_warning(&f, "¿Camión?").unwrap();
        assert!(m.contains("--ui-font") && m.contains('¿') && m.contains('ó'));
    }

    #[test]
    fn una_sola_vez() {
        let f = FontSet::new();
        let flag = AtomicBool::new(false);
        let mut n = 0;
        assert!(!warn_once_with(&flag, &f, "solo ascii", |_| n += 1));
        assert!(warn_once_with(&flag, &f, "año", |_| n += 1));
        assert!(!warn_once_with(&flag, &f, "otra ñ", |_| n += 1));
        assert_eq!(n, 1);
        assert!(flag.load(Ordering::SeqCst));
    }
}
