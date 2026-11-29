//! Conjunto de fuentes: vectoriales cargadas en tiempo de ejecución desde una ruta que da el juego, con la
//! fuente bitmap 5x7 del overlay como respaldo.
//!
//! El motor NO incluye ninguna fuente con licencia: [`FontSet`] nace vacío (solo bitmap) y el juego añade
//! ficheros `.ttf`/`.otf`/`.ttc` con [`FontSet::load`]. Para cada carácter se usa la primera fuente que lo
//! tenga (así se puede poner una latina primero y una japonesa después); si ninguna lo tiene, se cae a la
//! bitmap (ASCII imprimible) o a `?`. El tamaño `px` es el alto del cuadrado em en píxeles.

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use render::overlay::{FONT_5X7, GLYPH_H};
use std::path::Path;

/// Error al cargar una fuente.
#[derive(Debug)]
pub enum FontError {
    Io(String),
    Invalid(String),
}
impl std::fmt::Display for FontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FontError::Io(s) => write!(f, "no se pudo leer la fuente: {s}"),
            FontError::Invalid(s) => write!(f, "fuente no valida: {s}"),
        }
    }
}
impl std::error::Error for FontError {}

/// Qué cara dibuja un carácter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// Índice en la lista de fuentes vectoriales.
    Vector(usize),
    /// Fuente bitmap 5x7 incrustada.
    Bitmap,
}

/// Métricas verticales de una línea, en píxeles (`ascent` > 0 sobre la línea base, `descent` < 0 bajo ella).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
}
impl LineMetrics {
    /// Distancia entre líneas base consecutivas.
    pub fn height(&self) -> f32 {
        self.ascent - self.descent + self.line_gap
    }
}

/// Máscara de cobertura de un glifo (8 bits) con su posición respecto al origen sobre la línea base.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphBitmap {
    pub w: u32,
    pub h: u32,
    /// Desplazamiento x del borde izquierdo respecto al origen.
    pub left: i32,
    /// Desplazamiento y del borde superior respecto a la línea base (negativo = arriba).
    pub top: i32,
    pub coverage: Vec<u8>,
}

/// Lista ordenada de fuentes vectoriales más el respaldo bitmap.
#[derive(Default)]
pub struct FontSet {
    faces: Vec<FontVec>,
}

/// Escala entera de la fuente bitmap para un tamaño em de `px` píxeles.
pub fn bitmap_scale(px: f32) -> u32 {
    ((px / 9.0).round() as u32).max(1)
}

impl FontSet {
    /// Conjunto sin fuentes vectoriales (solo bitmap).
    pub fn new() -> Self {
        Self::default()
    }
    /// Carga una fuente desde un fichero (en una colección `.ttc` usa la primera).
    pub fn load(&mut self, path: impl AsRef<Path>) -> Result<(), FontError> {
        self.load_indexed(path, 0)
    }
    /// Carga la fuente número `index` de un fichero (colecciones `.ttc`).
    pub fn load_indexed(&mut self, path: impl AsRef<Path>, index: u32) -> Result<(), FontError> {
        let data = std::fs::read(path.as_ref()).map_err(|e| FontError::Io(format!("{}: {e}", path.as_ref().display())))?;
        self.add_bytes(data, index)
    }
    /// Añade una fuente ya leída en memoria.
    pub fn add_bytes(&mut self, data: Vec<u8>, index: u32) -> Result<(), FontError> {
        let f = FontVec::try_from_vec_and_index(data, index).map_err(|e| FontError::Invalid(e.to_string()))?;
        self.faces.push(f);
        Ok(())
    }
    /// Número de fuentes vectoriales cargadas.
    pub fn vector_count(&self) -> usize {
        self.faces.len()
    }
    pub fn has_vector(&self) -> bool {
        !self.faces.is_empty()
    }
    /// Qué cara se usa para `c`: la primera fuente con glifo propio, o la bitmap.
    pub fn face_for(&self, c: char) -> Face {
        for (i, f) in self.faces.iter().enumerate() {
            if f.glyph_id(c).0 != 0 {
                return Face::Vector(i);
            }
        }
        Face::Bitmap
    }
    fn scale(&self, i: usize, px: f32) -> PxScale {
        self.faces[i].pt_to_px_scale(px).unwrap_or(PxScale::from(px))
    }
    /// Métricas de línea a `px`: las de la primera fuente vectorial, o las de la bitmap.
    pub fn line_metrics(&self, px: f32) -> LineMetrics {
        if self.faces.is_empty() {
            let s = bitmap_scale(px) as f32;
            return LineMetrics { ascent: GLYPH_H as f32 * s, descent: -2.0 * s, line_gap: s };
        }
        let sf = self.faces[0].as_scaled(self.scale(0, px));
        LineMetrics { ascent: sf.ascent(), descent: sf.descent(), line_gap: sf.line_gap() }
    }
    /// Avance horizontal de `c` a `px` píxeles. Los caracteres de control no avanzan.
    pub fn advance(&self, c: char, px: f32) -> f32 {
        if c.is_control() {
            return 0.0;
        }
        match self.face_for(c) {
            Face::Vector(i) => {
                let f = &self.faces[i];
                f.as_scaled(self.scale(i, px)).h_advance(f.glyph_id(c))
            }
            Face::Bitmap => 6.0 * bitmap_scale(px) as f32,
        }
    }
    /// Rasteriza `c` a `px`. `None` si el glifo no tiene contorno (espacio, control).
    pub fn rasterize(&self, c: char, px: f32) -> Option<GlyphBitmap> {
        if c.is_control() || c == ' ' {
            return None;
        }
        match self.face_for(c) {
            Face::Vector(i) => {
                let f = &self.faces[i];
                let g = f.glyph_id(c).with_scale_and_position(self.scale(i, px), ab_glyph::point(0.0, 0.0));
                let og = f.outline_glyph(g)?;
                let b = og.px_bounds();
                let (w, h) = ((b.max.x - b.min.x).ceil() as u32, (b.max.y - b.min.y).ceil() as u32);
                if w == 0 || h == 0 {
                    return None;
                }
                let mut cov = vec![0u8; (w * h) as usize];
                og.draw(|x, y, v| {
                    if x < w && y < h {
                        cov[(y * w + x) as usize] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                });
                Some(GlyphBitmap { w, h, left: b.min.x.floor() as i32, top: b.min.y.floor() as i32, coverage: cov })
            }
            Face::Bitmap => {
                let s = bitmap_scale(px);
                let idx = match c as u32 {
                    u @ 0x20..=0x7E => (u - 0x20) as usize,
                    _ => (b'?' - 0x20) as usize,
                };
                let cols = &FONT_5X7[idx];
                let (w, h) = (5 * s, GLYPH_H * s);
                let mut cov = vec![0u8; (w * h) as usize];
                for (cx, col) in cols.iter().enumerate() {
                    for ry in 0..GLYPH_H {
                        if col >> ry & 1 != 0 {
                            for dy in 0..s {
                                for dx in 0..s {
                                    cov[((ry * s + dy) * w + cx as u32 * s + dx) as usize] = 255;
                                }
                            }
                        }
                    }
                }
                Some(GlyphBitmap { w, h, left: 0, top: -(h as i32), coverage: cov })
            }
        }
    }
}
