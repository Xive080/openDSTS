//! Contexto de dibujo de interfaz: primitivas, texto con efecto, anclajes y escala por resolución.
//!
//! [`Ui`] acumula [`render::UiQuad`] durante el fotograma y los entrega como [`render::UiLayer`] para
//! `Extras::ui`. Todas las coordenadas públicas son en UNIDADES DE INTERFAZ (la pantalla mide
//! `screen_size()` unidades); internamente se multiplican por [`Ui::scale`] para obtener píxeles físicos.
//! La escala sale del alto real de la ventana frente a la altura de referencia del tema (`ref_height`, por
//! defecto 1080), multiplicada por el factor de DPI del sistema (`set_dpi_factor`). Los glifos se colocan en
//! píxeles enteros para que el texto salga nítido. Colores `[r,g,b,a]` sRGB; se pasan a lineal al emitir.

use crate::atlas::Atlas;
use crate::font::FontSet;
use crate::text::{layout, parse_markup, Align, StyledChar, TextLayout, Typewriter};
use crate::theme::{TextEffect, Theme};
use render::{UiLayer, UiQuad};

/// Rectángulo en unidades de interfaz.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }
    /// Rectángulo reducido `m` por cada lado.
    pub fn inset(&self, m: f32) -> Rect {
        Rect { x: self.x + m, y: self.y + m, w: (self.w - 2.0 * m).max(0.0), h: (self.h - 2.0 * m).max(0.0) }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
}

/// Punto de anclaje a la pantalla (o a otro rectángulo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}
impl Anchor {
    fn frac(self) -> (f32, f32) {
        match self {
            Anchor::TopLeft => (0.0, 0.0),
            Anchor::Top => (0.5, 0.0),
            Anchor::TopRight => (1.0, 0.0),
            Anchor::Left => (0.0, 0.5),
            Anchor::Center => (0.5, 0.5),
            Anchor::Right => (1.0, 0.5),
            Anchor::BottomLeft => (0.0, 1.0),
            Anchor::Bottom => (0.5, 1.0),
            Anchor::BottomRight => (1.0, 1.0),
        }
    }
}

/// Coloca un rectángulo de `size` dentro de `area` pegado al ancla, con `margin` hacia dentro (en cada eje,
/// el margen empuja hacia el centro: positivo en x aleja del borde izquierdo/derecho; en el centro no actúa).
pub fn anchor_rect(area: Rect, anchor: Anchor, size: (f32, f32), margin: (f32, f32)) -> Rect {
    let (fx, fy) = anchor.frac();
    let mx = margin.0 * (1.0 - 2.0 * fx);
    let my = margin.1 * (1.0 - 2.0 * fy);
    Rect { x: area.x + (area.w - size.0) * fx + mx, y: area.y + (area.h - size.1) * fy + my, w: size.0, h: size.1 }
}

/// Escala de interfaz para un alto de ventana `h` con altura de referencia `ref_h` y factor de DPI.
pub fn ui_scale(h: u32, ref_h: f32, dpi_factor: f32) -> f32 {
    if ref_h <= 0.0 {
        return dpi_factor.max(0.1);
    }
    (h as f32 / ref_h * dpi_factor).clamp(0.25, 8.0)
}

/// Estilo de un trozo de texto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// Alto del cuadrado em en unidades de interfaz.
    pub size: f32,
    pub color: [f32; 4],
    pub effect: TextEffect,
    pub align: Align,
    /// Multiplicador del interlineado.
    pub spacing: f32,
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
fn lin(c: [f32; 4]) -> [f32; 4] {
    [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), c[3]]
}

/// Contexto de interfaz de un fotograma.
pub struct Ui {
    pub fonts: FontSet,
    pub atlas: Atlas,
    pub theme: Theme,
    quads: Vec<UiQuad>,
    screen_px: (u32, u32),
    dpi: f32,
    scale: f32,
}

impl Ui {
    /// Crea el contexto. Con `FontSet::new()` vacío todo el texto sale con la fuente bitmap.
    pub fn new(fonts: FontSet, theme: Theme) -> Self {
        Ui { fonts, atlas: Atlas::new(1024), theme, quads: Vec::new(), screen_px: (1, 1), dpi: 1.0, scale: 1.0 }
    }
    /// Crea el contexto cargando las fuentes que nombra el tema. Devuelve también los avisos de las que no se
    /// pudieron cargar (el texto cae a la bitmap para lo que no cubran las demás).
    pub fn from_theme(theme: Theme) -> (Self, Vec<String>) {
        let mut fonts = FontSet::new();
        let mut warns = Vec::new();
        for f in &theme.fonts {
            if let Err(e) = fonts.load_indexed(&f.path, f.index) {
                warns.push(e.to_string());
            }
        }
        (Ui::new(fonts, theme), warns)
    }
    /// Cambia el tema (recarga en caliente). Si nombra fuentes distintas se recargan; si alguna falla se
    /// conservan las anteriores y se devuelven los avisos.
    pub fn set_theme(&mut self, theme: Theme) -> Vec<String> {
        let mut warns = Vec::new();
        if theme.fonts != self.theme.fonts {
            let mut fonts = FontSet::new();
            for f in &theme.fonts {
                if let Err(e) = fonts.load_indexed(&f.path, f.index) {
                    warns.push(e.to_string());
                }
            }
            if warns.is_empty() || fonts.has_vector() {
                self.fonts = fonts;
                self.atlas.evict_glyphs();
            }
        }
        self.theme = theme;
        warns
    }
    /// Factor de DPI del sistema (1.0 = normal) que se multiplica a la escala por resolución.
    pub fn set_dpi_factor(&mut self, f: f32) {
        self.dpi = f.max(0.1);
    }
    /// Empieza un fotograma: vacía los cuadrados y recalcula la escala para una pantalla de `w`x`h` píxeles.
    pub fn begin_frame(&mut self, w: u32, h: u32) {
        self.quads.clear();
        self.screen_px = (w.max(1), h.max(1));
        self.scale = ui_scale(h, self.theme.metric("ref_height", 1080.0), self.dpi);
    }
    pub fn scale(&self) -> f32 {
        self.scale
    }
    /// Tamaño de la pantalla en unidades de interfaz.
    pub fn screen_size(&self) -> (f32, f32) {
        (self.screen_px.0 as f32 / self.scale, self.screen_px.1 as f32 / self.scale)
    }
    /// Rectángulo de toda la pantalla en unidades de interfaz.
    pub fn screen_rect(&self) -> Rect {
        let (w, h) = self.screen_size();
        Rect::new(0.0, 0.0, w, h)
    }
    /// Rectángulo anclado a un borde/esquina/centro de la pantalla.
    pub fn anchor(&self, a: Anchor, size: (f32, f32), margin: (f32, f32)) -> Rect {
        anchor_rect(self.screen_rect(), a, size, margin)
    }
    /// Número de cuadrados emitidos (para pruebas y estadísticas).
    pub fn quad_count(&self) -> usize {
        self.quads.len()
    }
    pub fn quads(&self) -> &[UiQuad] {
        &self.quads
    }
    /// Capa lista para `Extras { ui: Some(&layer), .. }`.
    pub fn layer(&self) -> UiLayer<'_> {
        UiLayer { atlas: self.atlas.pixels(), atlas_size: self.atlas.size(), revision: self.atlas.revision, quads: &self.quads }
    }
    /// Estilo base con los valores del tema (`font_px`, color `text`, efecto del tema, `line_spacing`).
    pub fn text_style(&self) -> TextStyle {
        TextStyle { size: self.theme.metric("font_px", 24.0), color: self.theme.color("text", [1.0; 4]), effect: self.theme.effect, align: Align::Left, spacing: self.theme.metric("line_spacing", 1.1) }
    }

    fn push(&mut self, rect_px: [f32; 4], uv: [f32; 4], color: [f32; 4], border: [f32; 4], radius: f32, bw: f32, mode: f32) {
        self.quads.push(UiQuad { rect: rect_px, uv, color: lin(color), border: lin(border), params: [radius, bw, mode, 0.0] });
    }

    /// Rectángulo relleno.
    pub fn fill_rect(&mut self, r: Rect, color: [f32; 4]) {
        self.rounded_rect(r, 0.0, color, 0.0, [0.0; 4]);
    }
    /// Rectángulo con esquinas redondeadas de radio `radius` y borde de grosor `border_w` (dentro del rectángulo).
    pub fn rounded_rect(&mut self, r: Rect, radius: f32, fill: [f32; 4], border_w: f32, border: [f32; 4]) {
        let s = self.scale;
        let uv = self.atlas.white_uv();
        self.push([r.x * s, r.y * s, r.w * s, r.h * s], uv, fill, border, radius * s, border_w * s, 1.0);
    }
    /// Panel con el estilo del tema (colores `panel`/`panel_border`, medidas `radius`/`border`).
    pub fn panel(&mut self, r: Rect) {
        let (fill, bd) = (self.theme.color("panel", [0.1, 0.12, 0.18, 0.9]), self.theme.color("panel_border", [0.5, 0.7, 1.0, 1.0]));
        let (rad, bw) = (self.theme.metric("radius", 8.0), self.theme.metric("border", 2.0));
        self.rounded_rect(r, rad, fill, bw, bd);
    }
    /// Imagen registrada, estirada al rectángulo y teñida (`[1;4]` = sin teñir).
    pub fn image(&mut self, r: Rect, name: &str, tint: [f32; 4]) -> bool {
        let Some(sp) = self.atlas.sprite(name) else { return false };
        self.sprite_quad(r, sp.uv, tint);
        true
    }
    fn sprite_quad(&mut self, r: Rect, uv: [f32; 4], tint: [f32; 4]) {
        let s = self.scale;
        self.push([r.x * s, r.y * s, r.w * s, r.h * s], uv, tint, [0.0; 4], 0.0, 0.0, 0.0);
    }
    /// Icono de una hoja registrada: `cell` = (x, y, ancho, alto) en píxeles de la hoja.
    pub fn icon(&mut self, r: Rect, sheet: &str, cell: (u32, u32, u32, u32), tint: [f32; 4]) -> bool {
        let Some(sp) = self.atlas.sprite(sheet) else { return false };
        if cell.0 + cell.2 > sp.w || cell.1 + cell.3 > sp.h {
            return false;
        }
        let (du, dv) = ((sp.uv[2] - sp.uv[0]) / sp.w as f32, (sp.uv[3] - sp.uv[1]) / sp.h as f32);
        let uv = [sp.uv[0] + cell.0 as f32 * du, sp.uv[1] + cell.1 as f32 * dv, sp.uv[0] + (cell.0 + cell.2) as f32 * du, sp.uv[1] + (cell.1 + cell.3) as f32 * dv];
        self.sprite_quad(r, uv, tint);
        true
    }
    /// Icono de una cuadrícula regular de `cols` columnas con celdas de `cw`x`ch`, por número.
    pub fn icon_grid(&mut self, r: Rect, sheet: &str, cw: u32, ch: u32, index: u32, tint: [f32; 4]) -> bool {
        let Some(sp) = self.atlas.sprite(sheet) else { return false };
        let cols = (sp.w / cw.max(1)).max(1);
        self.icon(r, sheet, (index % cols * cw, index / cols * ch, cw, ch), tint)
    }
    /// Nueve cortes: la imagen `name` se divide con `insets` = (izq, arriba, der, abajo) en píxeles de la
    /// textura; las esquinas conservan su tamaño (multiplicado por `border_scale`) y los lados/centro se estiran.
    /// Sin imagen registrada cae a un panel con el estilo del tema.
    pub fn nine_slice(&mut self, r: Rect, name: &str, insets: (f32, f32, f32, f32), border_scale: f32, tint: [f32; 4]) {
        let Some(sp) = self.atlas.sprite(name) else {
            self.panel(r);
            return;
        };
        let (l, t, rr, b) = (insets.0.min(sp.w as f32 / 2.0), insets.1.min(sp.h as f32 / 2.0), insets.2.min(sp.w as f32 / 2.0), insets.3.min(sp.h as f32 / 2.0));
        let (dl, dt, dr, db) = (l * border_scale, t * border_scale, rr * border_scale, b * border_scale);
        // si la caja es menor que las esquinas, se reducen proporcionalmente
        let k = (r.w / (dl + dr).max(0.001)).min(r.h / (dt + db).max(0.001)).min(1.0);
        let (dl, dt, dr, db) = (dl * k, dt * k, dr * k, db * k);
        let xs = [r.x, r.x + dl, r.x + r.w - dr, r.x + r.w];
        let ys = [r.y, r.y + dt, r.y + r.h - db, r.y + r.h];
        let (du, dv) = ((sp.uv[2] - sp.uv[0]) / sp.w as f32, (sp.uv[3] - sp.uv[1]) / sp.h as f32);
        let us = [sp.uv[0], sp.uv[0] + l * du, sp.uv[2] - rr * du, sp.uv[2]];
        let vs = [sp.uv[1], sp.uv[1] + t * dv, sp.uv[3] - b * dv, sp.uv[3]];
        for j in 0..3 {
            for i in 0..3 {
                let rect = Rect::new(xs[i], ys[j], xs[i + 1] - xs[i], ys[j + 1] - ys[j]);
                if rect.w <= 0.0 || rect.h <= 0.0 {
                    continue;
                }
                self.sprite_quad(rect, [us[i], vs[j], us[i + 1], vs[j + 1]], tint);
            }
        }
    }

    /// Maqueta texto con marcas a la escala actual. `max_width` en unidades de interfaz. El resultado está en
    /// píxeles físicos; úselo con [`Ui::draw_layout`].
    pub fn layout_text(&mut self, text: &str, style: &TextStyle, max_width: Option<f32>) -> (TextLayout, Vec<StyledChar>) {
        let chars = parse_markup(text);
        let px = (style.size * self.scale).round().max(1.0);
        let l = layout(&self.fonts, &chars, px, max_width.map(|w| w * self.scale), style.align, style.spacing);
        (l, chars)
    }
    /// Medida de `text` en unidades de interfaz: (ancho, alto), con ajuste si hay `max_width`.
    pub fn measure_text(&mut self, text: &str, style: &TextStyle, max_width: Option<f32>) -> (f32, f32) {
        let (l, _) = self.layout_text(text, style, max_width);
        (l.width / self.scale, l.height / self.scale)
    }
    /// Dibuja una maquetación con su esquina en (`x`, `y`) (unidades de interfaz), mostrando solo los
    /// caracteres de índice menor que `visible` (`usize::MAX` = todos). Devuelve el rectángulo ocupado.
    pub fn draw_layout(&mut self, x: f32, y: f32, l: &TextLayout, style: &TextStyle, visible: usize) -> Rect {
        let s = self.scale;
        let px = (style.size * s).round().max(1.0) as u32;
        let (ox, oy) = ((x * s).round(), (y * s).round());
        let shadow_col = self.theme.color("shadow", [0.0, 0.0, 0.0, 0.7]);
        let outline_col = self.theme.color("outline", [0.0, 0.0, 0.0, 1.0]);
        let sh = (self.theme.metric("shadow_offset", 1.5) * s).round().max(1.0);
        let ow = (self.theme.metric("outline", 1.0) * s).round().max(1.0);
        // primero todo el efecto (sombra/contorno) y despues el texto, para que el contorno no tape glifos vecinos
        let passes: &[(f32, f32, bool)] = match style.effect {
            TextEffect::None => &[(0.0, 0.0, false)],
            TextEffect::Shadow => &[(1.0, 1.0, true), (0.0, 0.0, false)],
            TextEffect::Outline => &[(-1.0, -1.0, true), (0.0, -1.0, true), (1.0, -1.0, true), (-1.0, 0.0, true), (1.0, 0.0, true), (-1.0, 1.0, true), (0.0, 1.0, true), (1.0, 1.0, true), (0.0, 0.0, false)],
        };
        let off = if style.effect == TextEffect::Outline { ow } else { sh };
        for &(dx, dy, is_fx) in passes {
            for g in l.glyphs.iter().filter(|g| g.index < visible) {
                let Some(slot) = self.atlas.glyph(&self.fonts, g.ch, px) else { continue };
                let base = oy + g.y.round() + l.ascent.round();
                let gx = ox + g.x.round() + slot.left as f32 + dx * off;
                let gy = base + slot.top as f32 + dy * off;
                let col = if is_fx {
                    let c = if style.effect == TextEffect::Outline { outline_col } else { shadow_col };
                    let a = g.color.map_or(style.color[3], |c| c[3]);
                    [c[0], c[1], c[2], c[3] * a]
                } else {
                    g.color.unwrap_or(style.color)
                };
                self.push([gx, gy, slot.w as f32, slot.h as f32], slot.uv, col, [0.0; 4], 0.0, 0.0, 0.0);
            }
        }
        Rect::new(x, y, l.width / s, l.height / s)
    }
    /// Dibuja texto con marcas en (`x`, `y`) con ajuste opcional a `max_width`. Devuelve el rectángulo ocupado.
    pub fn text(&mut self, x: f32, y: f32, text: &str, style: &TextStyle, max_width: Option<f32>) -> Rect {
        let (l, _) = self.layout_text(text, style, max_width);
        self.draw_layout(x, y, &l, style, usize::MAX)
    }
    /// Texto con efecto de máquina de escribir tras `elapsed` segundos. Devuelve (rectángulo de la caja
    /// COMPLETA, true si ya se ha mostrado todo). El rectángulo es el del texto entero para que la caja no
    /// crezca mientras se revela.
    pub fn text_typewriter(&mut self, x: f32, y: f32, text: &str, style: &TextStyle, max_width: Option<f32>, tw: &Typewriter, elapsed: f32) -> (Rect, bool) {
        let (l, chars) = self.layout_text(text, style, max_width);
        let n = tw.visible(&chars, elapsed);
        let r = self.draw_layout(x, y, &l, style, n);
        (r, n >= chars.len())
    }
}
