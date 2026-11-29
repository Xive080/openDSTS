//! Iluminación y materiales "estilo juego": parámetros, etapas activables y matemática pura (testeable)
//! de cascadas de sombra, tonemapping filmic y decodificación de tangentes.
//!
//! Procedencia de las constantes por defecto (captura RenderDoc del juego de referencia, parque; búsqueda de
//! vec4 consecutivos en los buffers de constantes del frame):
//! - Dirección HACIA el sol `(-0.34063, 0.76604, 0.54511)` (elevación 50°): aparece en los registros de luz
//!   (tipo "sol", w = 1 / sombra) con repeticiones en todo el frame. CONFIRMED (valor), HIGH (significado).
//! - Color del sol HDR `(4.356, 4.176, 4.050)`: vec4 contiguo al registro anterior. MEDIUM.
//! - Luz de relleno azulada, dirección `(0.21985, 0.76604, 0.60402)` y color `(1.6054, 2.5865, 3.300)`:
//!   segundo registro direccional sin sombra (cielo). MEDIUM (valor) / LOW (papel exacto).
//! - Divisiones de cascada en metros `22.2 / 84.2 / 226.2 / 626.2` (cuatro cascadas en el juego). MEDIUM.
//! - Exposición: NO hallada de forma fiable (el valor `1.6581` junto al sol podría ser intensidad/exposición);
//!   el valor por defecto se ajusta a mano contra la captura de pantalla. LOW.

use crate::vertex::half_to_f32;
use geom::{Geom, Mesh};
use glam::{Mat4, Vec3, Vec4};

/// Número de cascadas de sombra (el juego usa 4; aquí 3 por coste).
pub const CASCADES: usize = 3;
/// Resolución de cada cascada.
pub const SHADOW_RES: u32 = 2048;
/// Divisiones de cascada del juego (m); la última es el alcance máximo. MEDIUM.
pub const GAME_SPLITS: [f32; 4] = [22.2, 84.2, 226.2, 626.2];

/// Bits de calidad (`look` del .dmap / `--quality`): SSAO, IBL del cielo, sombras suaves, tonemap filmic + gradación de la foto.
pub const Q_AO: u32 = 1;
pub const Q_IBL: u32 = 2;
pub const Q_SOFT: u32 = 4;
pub const Q_GRADE: u32 = 8;
/// Cascadas lejanas con follaje aclarado (1/2 y 1/4 de triángulos): rendimiento.
pub const Q_SHADOW_LOD: u32 = 16;
/// PBR avanzado: AA del especular, multi-dispersión, horizon occlusion.
pub const Q_PBR: u32 = 32;
/// PCSS: penumbra variable con la distancia al oclusor.
pub const Q_PCSS: u32 = 64;
/// GTAO (horizontes por rebanadas) en lugar del AO tipo Alchemy.
pub const Q_GTAO: u32 = 128;
/// Follaje (wrap + translucidez) y variación de tono de la hierba por ruido de mundo.
pub const Q_FOLIAGE: u32 = 256;
/// Agua (materiales glTF cuyo nombre contiene "agua"): ondas, rugosidad mínima, especular acotado.
pub const Q_WATER: u32 = 512;
/// Niebla con dispersión hacia el sol.
pub const Q_FOG: u32 = 1024;
/// Viñeteado leve + dithering en la composición.
pub const Q_POST: u32 = 2048;
/// Sombras de contacto en pantalla (marcha corta hacia el sol sobre la profundidad).
pub const Q_CONTACT: u32 = 4096;
/// AgX en lugar del filmic calibrado (opcional; no incluido en el 8191 por defecto).
pub const Q_AGX: u32 = 8192;
/// Acabado mate: sube la rugosidad y baja el reflejo base (excepto agua).
pub const Q_MATTE: u32 = 16384;
/// Detalle fino de hierba en coordenadas de mundo (grano de 1-2 cm) sobre los materiales del suelo.
pub const Q_GRASS_DETAIL: u32 = 32768;
/// SSR: reflejos en espacio de pantalla (marcha en la profundidad HDR) sobre el agua, con espuma de orilla y absorcion.
pub const Q_SSR: u32 = 65536;
/// TAA: jitter Halton + historial reproyectado con clamp de vecindad (solo en presentacion en vivo, o con `Renderer::taa_offscreen`).
pub const Q_TAA: u32 = 131072;
/// Radio (texels de la cascada) de la penumbra de las sombras suaves.
pub const SOFT_SHADOW_TEXELS: f32 = 2.6;
/// Ganancia del cielo como fuente de luz (ambiente difuso y reflejo): el cielo aporta ~1/4 de lo que el sol.
pub const SKY_GAIN: f32 = 0.55;

fn inv_filmic3(c: [f32; 3]) -> [f32; 3] {
    [inv_filmic(c[0]), inv_filmic(c[1]), inv_filmic(c[2])]
}

/// Radiancia HDR del cielo (misma función que `sky_ibl` del shader, sin la ganancia): degradado horizonte-cénit y rebote del suelo.
pub fn sky_radiance(d: Vec3, horizon: [f32; 3], zenith: [f32; 3], ground: [f32; 3]) -> [f32; 3] {
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
    let col = if d.y >= 0.0 { mix(horizon, zenith, d.y.clamp(0.0, 1.0).powf(0.55)) } else { mix(horizon, ground, (-d.y * 3.0).clamp(0.0, 1.0)) };
    let c = inv_filmic3(col);
    let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    // ambiente neutro-calido: 45 % de desaturacion hacia la luminancia y tinte oliva (quita el azul uniforme de las sombras)
    [(l + (c[0] - l) * 0.55) * 1.05, (l + (c[1] - l) * 0.55) * 1.0, (l + (c[2] - l) * 0.55) * 0.95]
}

/// Armónicos esféricos L2 del cielo, ya convolucionados con el coseno y divididos por pi (el shader obtiene la radiancia
/// media que ve una superficie con normal n) y multiplicados por `gain`. Orden: L00, L1-1(y), L10(z), L11(x), L2-2(xy),
/// L2-1(yz), L20, L21(xz), L22.
pub fn sky_sh(horizon: [f32; 3], zenith: [f32; 3], ground: [f32; 3], gain: f32) -> [[f32; 4]; 9] {
    let mut l = [[0.0f64; 3]; 9];
    let (nu, nv) = (48usize, 24usize);
    for j in 0..nv {
        let th = std::f64::consts::PI * (j as f64 + 0.5) / nv as f64;
        let dw = (std::f64::consts::PI / nv as f64) * (std::f64::consts::TAU / nu as f64) * th.sin();
        for i in 0..nu {
            let ph = std::f64::consts::TAU * (i as f64 + 0.5) / nu as f64;
            let (x, y, z) = (th.sin() * ph.cos(), th.cos(), th.sin() * ph.sin());
            let c = sky_radiance(Vec3::new(x as f32, y as f32, z as f32), horizon, zenith, ground);
            let basis = [0.282095, 0.488603 * y, 0.488603 * z, 0.488603 * x, 1.092548 * x * y, 1.092548 * y * z, 0.315392 * (3.0 * z * z - 1.0), 1.092548 * x * z, 0.546274 * (x * x - y * y)];
            for k in 0..9 {
                for ch in 0..3 {
                    l[k][ch] += c[ch] as f64 * basis[k] * dw;
                }
            }
        }
    }
    let gain = gain / std::f32::consts::PI;
    std::array::from_fn(|k| [l[k][0] as f32 * gain, l[k][1] as f32 * gain, l[k][2] as f32 * gain, 0.0])
}

/// Etapas activables (para comparar). Todas activas = aspecto "juego"; todas inactivas = luz plana antigua.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stages {
    /// Etapa 1: mapa de normales, `_RM` (rugosidad/metal), emisivo, GGX con luz plana.
    pub pbr: bool,
    /// Etapa 2: sol HDR + relleno azul + ambiente hemisférico (si no, hemisferio/sol del `Env` antiguo).
    pub light: bool,
    /// Etapa 2: reflexión de entorno con el cubemap `Env` del material (slot 0x20).
    pub ibl: bool,
    /// Etapa 3: sombras en cascada del sol con PCF.
    pub shadows: bool,
    /// Etapa 4: niebla exponencial de distancia + altura (si no, niebla suavizada antigua).
    pub fog: bool,
    /// Etapa 4: cielo degradado con disco solar.
    pub sky: bool,
    /// Etapa 4: exposición + tonemapping filmic.
    pub tonemap: bool,
}

impl Stages {
    pub const ALL: Stages = Stages { pbr: true, light: true, ibl: true, shadows: true, fog: true, sky: true, tonemap: true };
    pub const NONE: Stages = Stages { pbr: false, light: false, ibl: false, shadows: false, fog: false, sky: false, tonemap: false };
    /// Máscara de bits para el shader (`F_*` en `shader.wgsl`).
    pub fn bits(&self) -> u32 {
        (self.pbr as u32) | (self.light as u32) << 1 | (self.ibl as u32) << 2 | (self.shadows as u32) << 3 | (self.fog as u32) << 4 | (self.sky as u32) << 5 | (self.tonemap as u32) << 6
    }
}

/// Parámetros de iluminación (espacio lineal HDR).
#[derive(Debug, Clone, Copy)]
pub struct Lighting {
    pub stages: Stages,
    /// Color HDR del sol (multiplicado por `Env::light_dir.w`).
    pub sun_color: [f32; 3],
    pub fill_dir: [f32; 3],
    pub fill_color: [f32; 3],
    /// Cielo/suelo del ambiente hemisférico (HDR, ya con el relleno incluido en la parte del cielo).
    pub ambient_sky: [f32; 3],
    pub ambient_ground: [f32; 3],
    pub exposure: f32,
    /// Escala de la reflexión de entorno (el cubemap es LDR).
    pub ibl_strength: f32,
    /// Densidad de la niebla de altura (1/m) y caída con la altura (1/m); base en Y.
    pub height_density: f32,
    pub height_falloff: f32,
    pub height_base: f32,
    /// Colores del cielo (horizonte y cénit), lineales, ya en espacio de pantalla (no pasan por exposición).
    pub sky_horizon: [f32; 3],
    pub sky_zenith: [f32; 3],
}

impl Default for Lighting {
    fn default() -> Self {
        Lighting {
            stages: Stages::ALL,
            sun_color: [4.356, 4.176, 4.050],
            fill_dir: [0.21985, 0.76604, 0.60402],
            fill_color: [1.6054, 2.5865, 3.3],
            ambient_sky: [0.04, 0.14, 0.30],
            ambient_ground: [0.16, 0.14, 0.12],
            exposure: 0.40,
            ibl_strength: 0.8,
            height_density: 0.002,
            height_falloff: 0.06,
            height_base: 0.0,
            sky_horizon: [0.60, 0.74, 0.92],
            sky_zenith: [0.10, 0.28, 0.68],
        }
    }
}

impl Lighting {
    /// Interpreta banderas de línea de órdenes: `--flat` (todo apagado, aspecto antiguo), `--no-pbr`,
    /// `--no-light`, `--no-ibl`, `--no-shadow`, `--no-fog`, `--no-sky`, `--no-tonemap`, `--exposure x`,
    /// `--only-pbr` (solo etapa 1).
    pub fn apply_cli(&mut self, a: &[String]) {
        let has = |k: &str| a.iter().any(|x| x == k);
        if has("--flat") {
            self.stages = Stages::NONE;
        }
        if has("--only-pbr") {
            self.stages = Stages { pbr: true, ..Stages::NONE };
        }
        if has("--no-pbr") {
            self.stages.pbr = false;
        }
        if has("--no-light") {
            self.stages.light = false;
        }
        if has("--no-ibl") {
            self.stages.ibl = false;
        }
        if has("--no-shadow") {
            self.stages.shadows = false;
        }
        if has("--no-fog") {
            self.stages.fog = false;
        }
        if has("--no-sky") {
            self.stages.sky = false;
        }
        if has("--no-tonemap") {
            self.stages.tonemap = false;
        }
        if let Some(v) = a.iter().position(|x| x == "--exposure").and_then(|i| a.get(i + 1)).and_then(|s| s.parse().ok()) {
            self.exposure = v;
        }
    }
}

/// ¿Es una bandera booleana de línea de órdenes (sin valor a continuación)?
pub fn is_bool_flag(a: &str) -> bool {
    matches!(a, "--outlines" | "--flat" | "--only-pbr" | "--no-pbr" | "--no-light" | "--no-ibl" | "--no-shadow" | "--no-fog" | "--no-sky" | "--no-tonemap" | "--no-bloom" | "--no-lights" | "--no-tiles" | "--night")
}

/// Curva filmic de Narkowicz (aproximación de ACES) para un canal lineal ya multiplicado por la exposición.
pub fn filmic(x: f32) -> f32 {
    let x = x.max(0.0);
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}

/// Inversa de [`filmic`] (la usa el shader para pasar colores "de pantalla" —cielo, niebla— al espacio previo al
/// tonemap del camino HDR). La entrada se limita a `[0, 0.995]`.
pub fn inv_filmic(y: f32) -> f32 {
    let y = y.clamp(0.0, 0.995);
    let (a, b, c) = (2.43 * y - 2.51, 0.59 * y - 0.03, 0.14 * y);
    (-b - (b * b - 4.0 * a * c).sqrt()) / (2.0 * a)
}

/// Divisiones de cascada (distancia de vista, m) proporcionales a las del juego y limitadas por el plano lejano.
/// Devuelve los límites `[near, s0, s1, s2]`.
pub fn cascade_splits(near: f32, far: f32) -> [f32; CASCADES + 1] {
    let reach = far.min(GAME_SPLITS[CASCADES - 1]).max(near * 1.01);
    let mut s = [near; CASCADES + 1];
    for i in 0..CASCADES {
        s[i + 1] = (reach * GAME_SPLITS[i] / GAME_SPLITS[CASCADES - 1]).max(near * 1.001);
    }
    s
}

/// Divisiones de cascada para camara ortografica: reparte el rango de profundidad que rodea al objetivo
/// (`d` = distancia ojo-objetivo, `height` = alto visible), acotado por `near`/`far`.
pub fn cascade_splits_ortho(near: f32, far: f32, d: f32, height: f32) -> [f32; CASCADES + 1] {
    let lo = (d - height * 1.5).max(near).min(far * 0.99);
    let hi = (d + height * 1.5).min(far).max(lo * 1.01);
    let mut s = [lo; CASCADES + 1];
    for i in 0..CASCADES {
        s[i + 1] = lo + (hi - lo) * GAME_SPLITS[i] / GAME_SPLITS[CASCADES - 1];
    }
    s
}

/// Las 8 esquinas (mundo) del tramo `[d0, d1]` (distancia de vista) del frustum de una cámara.
pub fn frustum_slice(eye: Vec3, target: Vec3, fov_y: f32, aspect: f32, d0: f32, d1: f32) -> [Vec3; 8] {
    let fwd = (target - eye).normalize();
    let right = fwd.cross(Vec3::Y).normalize_or_zero();
    let right = if right == Vec3::ZERO { Vec3::X } else { right };
    let up = right.cross(fwd);
    let th = (fov_y * 0.5).tan();
    let mut out = [Vec3::ZERO; 8];
    for (i, d) in [d0, d1].into_iter().enumerate() {
        let (hh, hw) = (th * d, th * d * aspect);
        let c = eye + fwd * d;
        for (j, (sx, sy)) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().enumerate() {
            out[i * 4 + j] = c + right * (sx * hw) + up * (sy * hh);
        }
    }
    out
}

/// Como `frustum_slice` para una cámara ortográfica de alto `height`: el tramo es una caja de sección constante.
pub fn frustum_slice_ortho(eye: Vec3, target: Vec3, height: f32, aspect: f32, d0: f32, d1: f32) -> [Vec3; 8] {
    let fwd = (target - eye).normalize();
    let right = fwd.cross(Vec3::Y).normalize_or_zero();
    let right = if right == Vec3::ZERO { Vec3::X } else { right };
    let up = right.cross(fwd);
    let (hh, hw) = (height * 0.5, height * 0.5 * aspect);
    let mut out = [Vec3::ZERO; 8];
    for (i, d) in [d0, d1].into_iter().enumerate() {
        let c = eye + fwd * d;
        for (j, (sx, sy)) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().enumerate() {
            out[i * 4 + j] = c + right * (sx * hw) + up * (sy * hh);
        }
    }
    out
}

/// Esfera envolvente (centro, radio) de un conjunto de puntos (centro del AABB: estable ante rotación de cámara no es
/// necesario; basta que cubra).
pub fn bounding_sphere(pts: &[Vec3]) -> (Vec3, f32) {
    let c = pts.iter().copied().sum::<Vec3>() / pts.len() as f32;
    let r = pts.iter().map(|p| p.distance(c)).fold(0.0, f32::max);
    (c, r)
}

/// Matriz vista-proyección ortográfica de una cascada: cubre la esfera `(c, r)` mirando contra el sol
/// (`to_sun` = dirección HACIA la luz) y se extiende `back` metros hacia el sol para incluir casters.
/// La posición se ajusta a la rejilla de texels para que las sombras no "naden" al mover la cámara.
pub fn cascade_matrix(c: Vec3, r: f32, to_sun: Vec3, back: f32, res: u32) -> Mat4 {
    let l = to_sun.normalize();
    let up = if l.y.abs() > 0.99 { Vec3::X } else { Vec3::Y };
    let view = Mat4::look_at_rh(c + l * back, c, up);
    let texel = 2.0 * r / res as f32;
    // ajuste a texel del centro en espacio de luz
    let cl = view.transform_point3(c);
    let snapped = Vec3::new((cl.x / texel).round() * texel, (cl.y / texel).round() * texel, cl.z);
    let shift = Mat4::from_translation(snapped - cl);
    let proj = Mat4::orthographic_rh(-r, r, -r, r, 0.0, back + r);
    proj * shift * view
}

/// Las 8 esquinas del AABB.
pub fn aabb_corners(lo: Vec3, hi: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|i| Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z }))
}

/// Cuánto retroceder hacia el sol para abarcar un AABB de casters: máxima proyección sobre `to_sun` menos la del
/// centro de la cascada.
pub fn back_extent(c: Vec3, to_sun: Vec3, lo: Vec3, hi: Vec3, min_back: f32) -> f32 {
    let l = to_sun.normalize();
    let m = aabb_corners(lo, hi).iter().map(|p| (*p - c).dot(l)).fold(f32::MIN, f32::max);
    m.max(min_back)
}

/// Tangentes (semántica 3, half4 @20 en los .geom vistos; w = ±1 signo de la bitangente). Ceros si la malla no las trae.
pub fn decode_tangents(g: &Geom, m: &Mesh) -> Vec<[f32; 4]> {
    let Some(a) = m.attrs.iter().find(|a| a.semantic == 3 && a.comps == 4 && a.format == 8) else {
        return vec![[0.0; 4]; m.vcount as usize];
    };
    let raw = g.vertices(m);
    let stride = m.stride as usize;
    (0..m.vcount as usize)
        .map(|i| {
            let o = i * stride + a.offset as usize;
            let h = |k: usize| half_to_f32(u16::from_le_bytes(raw[o + 2 * k..o + 2 * k + 2].try_into().unwrap()));
            let t = [h(0), h(1), h(2), h(3)];
            if t.iter().all(|x| x.is_finite()) {
                t
            } else {
                [0.0; 4]
            }
        })
        .collect()
}

/// Parámetros PBR a partir de los parámetros del material del juego: `(pbr, emisivo)` como vec4.
/// - `pbr = (especular, reflexión, intensidad emisiva, 0)`.
/// - `emisivo = (r, g, b, 0)`.
///
/// Ids: 0x12d (vec3) + 0x12e (float) = color e intensidad emisivos (HIGH: coinciden con `EmissiveColor` 12 B +
/// `EmissiveIntensity` 4 B del `$Params` y solo aparecen con la textura 0x12f). 0x21 = fuerza de reflexión
/// (LOW: rango 0.3–1.0, junto a la textura de entorno). El resto de ids (0x1c, 0x1e, 0x9c, 0x1f, 0x95...) no
/// están identificados y no se usan.
pub fn pbr_from_params(params: &[(u16, [f32; 4])]) -> ([f32; 4], [f32; 4]) {
    let get = |id: u16| params.iter().find(|p| p.0 == id).map(|p| p.1);
    let refl = get(0x21).map_or(1.0, |v| v[0]).clamp(0.0, 2.0);
    let em_col = get(0x12d).map_or([1.0; 3], |v| [v[0], v[1], v[2]]);
    let em_int = get(0x12e).map_or(1.0, |v| v[0]);
    ([1.0, refl, em_int, 0.0], [em_col[0], em_col[1], em_col[2], 0.0])
}

/// Vec4 de glam a array (azúcar).
pub fn v4(v: Vec4) -> [f32; 4] {
    v.to_array()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filmic_monotona_y_acotada() {
        assert_eq!(filmic(0.0), 0.0);
        let mut p = 0.0;
        for i in 1..100 {
            let v = filmic(i as f32 * 0.2);
            assert!(v >= p && v <= 1.0);
            p = v;
        }
        assert!(filmic(100.0) > 0.99);
        assert!((filmic(0.18) - 0.267).abs() < 0.02);
    }

    #[test]
    fn inv_filmic_es_inversa() {
        for i in 0..=19 {
            let y = i as f32 * 0.05;
            assert!((filmic(inv_filmic(y)) - y).abs() < 2e-3, "{y}");
        }
        assert!(inv_filmic(2.0) > 5.0);
    }

    #[test]
    fn splits_crecientes_y_limitados() {
        let s = cascade_splits(0.1, 1000.0);
        assert!((s[3] - 226.2).abs() < 1e-3 && (s[1] - 22.2).abs() < 1e-3 && (s[2] - 84.2).abs() < 1e-3);
        assert!(s.windows(2).all(|w| w[1] > w[0]));
        let s = cascade_splits(0.1, 6.0);
        assert!((s[3] - 6.0).abs() < 1e-4 && s.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn cascada_cubre_esfera() {
        let c = Vec3::new(3.0, 1.0, -2.0);
        let m = cascade_matrix(c, 10.0, Vec3::new(-0.34, 0.77, 0.55), 50.0, 2048);
        for d in [Vec3::X, -Vec3::X, Vec3::Z, Vec3::Y * 0.9, -Vec3::Y * 0.9] {
            let p = m.project_point3(c + d * 9.0);
            assert!(p.x.abs() <= 1.01 && p.y.abs() <= 1.01 && (0.0..=1.0).contains(&p.z), "{p:?}");
        }
        // un caster 30 m hacia el sol queda dentro del rango de profundidad
        let p = m.project_point3(c + Vec3::new(-0.34, 0.77, 0.55).normalize() * 30.0);
        assert!((0.0..=1.0).contains(&p.z));
    }

    #[test]
    fn frustum_ortho_seccion_constante() {
        let pts = frustum_slice_ortho(Vec3::ZERO, -Vec3::Z, 4.0, 2.0, 1.0, 10.0);
        for p in &pts[..4] { assert!((p.z + 1.0).abs() < 1e-5 && p.x.abs() <= 4.0 + 1e-5 && p.y.abs() <= 2.0 + 1e-5); }
        assert!((pts[0].x + 4.0).abs() < 1e-5 && (pts[7].y - 2.0).abs() < 1e-5 && (pts[4].x + 4.0).abs() < 1e-5);
    }

    #[test]
    fn frustum_y_esfera() {
        let pts = frustum_slice(Vec3::ZERO, -Vec3::Z, 1.0, 1.5, 1.0, 10.0);
        assert!(pts[0].z + 1.0 < 1e-4 && (pts[4].z + 10.0).abs() < 1e-4);
        let (c, r) = bounding_sphere(&pts);
        assert!(pts.iter().all(|p| p.distance(c) <= r + 1e-4));
    }

    #[test]
    fn banderas_cli() {
        let mut l = Lighting::default();
        assert_eq!(l.stages.bits(), 127);
        l.apply_cli(&["--no-shadow".into(), "--exposure".into(), "0.5".into()]);
        assert!(!l.stages.shadows && l.exposure == 0.5 && l.stages.bits() == 127 & !8);
        l.apply_cli(&["--flat".into()]);
        assert_eq!(l.stages.bits(), 0);
        l.apply_cli(&["--only-pbr".into()]);
        assert_eq!(l.stages.bits(), 1);
    }

    #[test]
    fn sh_cielo_constante_da_radiancia_constante() {
        // cielo uniforme: la irradiancia / pi evaluada con la fórmula del shader es la propia radiancia
        let c = [0.5, 0.5, 0.5];
        let sh = sky_sh(c, c, c, 1.0);
        let e = |n: Vec3| 0.886227 * sh[0][0] - 0.247708 * sh[6][0] + 0.743125 * sh[6][0] * n.z * n.z + 0.429043 * sh[8][0] * (n.x * n.x - n.y * n.y)
            + 2.0 * 0.429043 * (sh[4][0] * n.x * n.y + sh[7][0] * n.x * n.z + sh[5][0] * n.y * n.z)
            + 2.0 * 0.511664 * (sh[3][0] * n.x + sh[1][0] * n.y + sh[2][0] * n.z);
        let want = inv_filmic(0.5) * 1.05; // canal R del tinte calido
        for n in [Vec3::Y, Vec3::X, -Vec3::Y, Vec3::new(1.0, 1.0, 0.0).normalize()] {
            assert!((e(n) - want).abs() < 0.03 * want, "{n:?} {} {want}", e(n));
        }
    }

    #[test]
    fn params_emisivo() {
        let (p, e) = pbr_from_params(&[(0x12d, [1.0, 0.5, 0.25, 0.0]), (0x12e, [2.0, 0.0, 0.0, 0.0]), (0x21, [0.6, 0.0, 0.0, 0.0])]);
        assert_eq!((p[1], p[2], e[1]), (0.6, 2.0, 0.5));
        let (p, _) = pbr_from_params(&[]);
        assert_eq!((p[1], p[2]), (1.0, 1.0));
    }
}
