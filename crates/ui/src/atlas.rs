//! Atlas de glifos e iconos en RGBA8 con empaquetado por estantes y caché de glifos.
//!
//! Los glifos se guardan en blanco con alfa = cobertura (el color lo pone el vértice); los iconos conservan su
//! RGBA. Cada subida a la GPU la gobierna `revision`. Hay un píxel blanco opaco reservado en (0,0) para
//! rellenos. Si el atlas se llena, [`Atlas::glyph`] vacía los glifos (los iconos se reempaquetan) y sube
//! `generation`; los cuadrados ya emitidos en ese fotograma con UV viejas saldrían mal una vez, y por eso
//! [`Atlas::new`] reserva por defecto 1024x1024, de sobra para texto de juego.

use crate::font::FontSet;
use std::collections::HashMap;

/// Hueco de un glifo en el atlas y su colocación.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphSlot {
    /// u0, v0, u1, v1 normalizadas (sin el relleno).
    pub uv: [f32; 4],
    pub w: u32,
    pub h: u32,
    pub left: i32,
    pub top: i32,
}

/// Imagen registrada por nombre (icono, panel de nueve cortes, hoja de iconos).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub uv: [f32; 4],
    pub w: u32,
    pub h: u32,
}

struct SpriteData {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

/// Atlas dinámico.
pub struct Atlas {
    w: u32,
    h: u32,
    px: Vec<u8>,
    /// Sube con cada cambio del contenido.
    pub revision: u64,
    /// Sube cuando se vacían los glifos por falta de sitio.
    pub generation: u64,
    cur_x: u32,
    cur_y: u32,
    row_h: u32,
    glyphs: HashMap<(char, u32), Option<GlyphSlot>>,
    sprites: Vec<(String, SpriteData)>,
    sprite_pos: HashMap<String, Sprite>,
}

const PAD: u32 = 1;

impl Atlas {
    pub fn new(size: u32) -> Self {
        let mut a = Atlas { w: size, h: size, px: vec![0; (size * size * 4) as usize], revision: 1, generation: 0, cur_x: 0, cur_y: 0, row_h: 0, glyphs: HashMap::new(), sprites: Vec::new(), sprite_pos: HashMap::new() };
        a.reset_layout();
        a
    }
    fn reset_layout(&mut self) {
        self.px.iter_mut().for_each(|b| *b = 0);
        self.cur_x = 0;
        self.cur_y = 0;
        self.row_h = 0;
        // 2x2 blanco opaco en (0,0)
        let (x, y) = self.alloc(2, 2).expect("atlas vacio");
        for j in 0..2 {
            for i in 0..2 {
                let o = (((y + j) * self.w + x + i) * 4) as usize;
                self.px[o..o + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    }
    pub fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }
    pub fn pixels(&self) -> &[u8] {
        &self.px
    }
    /// UV (centro) del píxel blanco reservado.
    pub fn white_uv(&self) -> [f32; 4] {
        let (u, v) = (1.0 / self.w as f32, 1.0 / self.h as f32);
        [u, v, u, v]
    }
    /// Reserva `w`x`h` más relleno; devuelve la esquina superior izquierda del área útil.
    fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (pw, ph) = (w + PAD * 2, h + PAD * 2);
        if pw > self.w || ph > self.h {
            return None;
        }
        if self.cur_x + pw > self.w {
            self.cur_y += self.row_h;
            self.cur_x = 0;
            self.row_h = 0;
        }
        if self.cur_y + ph > self.h {
            return None;
        }
        let pos = (self.cur_x + PAD, self.cur_y + PAD);
        self.cur_x += pw;
        self.row_h = self.row_h.max(ph);
        Some(pos)
    }
    fn uv_of(&self, x: u32, y: u32, w: u32, h: u32) -> [f32; 4] {
        [x as f32 / self.w as f32, y as f32 / self.h as f32, (x + w) as f32 / self.w as f32, (y + h) as f32 / self.h as f32]
    }
    fn blit_rgba(&mut self, x: u32, y: u32, w: u32, h: u32, rgba: &[u8]) {
        for j in 0..h {
            let d = (((y + j) * self.w + x) * 4) as usize;
            let s = (j * w * 4) as usize;
            self.px[d..d + (w * 4) as usize].copy_from_slice(&rgba[s..s + (w * 4) as usize]);
        }
        self.revision += 1;
    }
    /// Registra (o reemplaza) una imagen RGBA8 con nombre. `None` si no cabe o los datos no cuadran.
    pub fn add_sprite(&mut self, name: &str, w: u32, h: u32, rgba: &[u8]) -> Option<Sprite> {
        if w == 0 || h == 0 || rgba.len() != (w * h * 4) as usize {
            return None;
        }
        self.sprites.retain(|(n, _)| n != name);
        self.sprites.push((name.to_string(), SpriteData { w, h, rgba: rgba.to_vec() }));
        let (x, y) = match self.alloc(w, h) {
            Some(p) => p,
            None => {
                // repack ya recoloca tambien este icono (esta en `sprites`)
                self.repack();
                return self.sprite_pos.get(name).copied();
            }
        };
        self.blit_rgba(x, y, w, h, rgba);
        let s = Sprite { uv: self.uv_of(x, y, w, h), w, h };
        self.sprite_pos.insert(name.to_string(), s);
        Some(s)
    }
    pub fn sprite(&self, name: &str) -> Option<Sprite> {
        self.sprite_pos.get(name).copied()
    }
    /// Vacía los glifos y vuelve a colocar los iconos.
    pub fn evict_glyphs(&mut self) {
        self.repack();
    }
    fn repack(&mut self) {
        self.glyphs.clear();
        self.sprite_pos.clear();
        self.reset_layout();
        self.generation += 1;
        let list: Vec<(String, u32, u32, Vec<u8>)> = self.sprites.iter().map(|(n, d)| (n.clone(), d.w, d.h, d.rgba.clone())).collect();
        for (n, w, h, rgba) in list {
            if let Some((x, y)) = self.alloc(w, h) {
                self.blit_rgba(x, y, w, h, &rgba);
                let s = Sprite { uv: self.uv_of(x, y, w, h), w, h };
                self.sprite_pos.insert(n, s);
            }
        }
        self.revision += 1;
    }
    /// Hueco del glifo de `c` a `px` píxeles (rasteriza y sube al atlas la primera vez). `None` si el glifo es
    /// vacío (espacio) o no cabe aunque se vacíe el atlas.
    pub fn glyph(&mut self, fonts: &FontSet, c: char, px: u32) -> Option<GlyphSlot> {
        if let Some(s) = self.glyphs.get(&(c, px)) {
            return *s;
        }
        let Some(bm) = fonts.rasterize(c, px as f32) else {
            self.glyphs.insert((c, px), None);
            return None;
        };
        let pos = match self.alloc(bm.w, bm.h) {
            Some(p) => p,
            None => {
                self.repack();
                match self.alloc(bm.w, bm.h) {
                    Some(p) => p,
                    None => return None,
                }
            }
        };
        for j in 0..bm.h {
            for i in 0..bm.w {
                let o = (((pos.1 + j) * self.w + pos.0 + i) * 4) as usize;
                self.px[o..o + 4].copy_from_slice(&[255, 255, 255, bm.coverage[(j * bm.w + i) as usize]]);
            }
        }
        self.revision += 1;
        let s = GlyphSlot { uv: self.uv_of(pos.0, pos.1, bm.w, bm.h), w: bm.w, h: bm.h, left: bm.left, top: bm.top };
        self.glyphs.insert((c, px), Some(s));
        Some(s)
    }
}
