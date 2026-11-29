//! Definición de efectos (datos puros) y formato de texto `particles 1`.
//!
//! ```text
//! particles 1
//! effect humo
//!   shape sphere 0.2          # point | box SX SY SZ | sphere R [shell] | cone ANGULO RADIO
//!   rate 12                   # particulas por segundo (continuo)
//!   burst 0 30                # TIEMPO CANTIDAD (varias lineas)
//!   duration 0                # s de emision; 0 = sin fin
//!   loop 1                    # repetir la emision al cumplir `duration`
//!   life 1.5 2.5              # MIN [MAX] segundos
//!   speed 0.3 0.6             # MIN [MAX] m/s
//!   dir 0 1 0                 # direccion de emision (local)
//!   spread 10                 # grados de dispersion alrededor de `dir`
//!   radial 0                  # 1 = velocidad hacia fuera desde el origen del emisor
//!   gravity 0 0.3 0
//!   drag 0.5                  # arrastre: v *= exp(-drag*dt)
//!   size 0.2 0.3              # MIN [MAX] metros
//!   size_curve 0:0.4 1:1.6    # multiplicador por vida (t:valor ...)
//!   color 1 1 1 0.6           # RGBA lineal
//!   color_curve 0:1,1,1,0 0.2:1,1,1,1 1:1,1,1,0   # multiplicador RGBA por vida
//!   rot 0 360                 # grados iniciales MIN [MAX]
//!   spin -30 30               # grados/s MIN [MAX]
//!   blend alpha               # alpha | additive
//!   texture nombre            # referencia opaca (la resuelve la aplicacion); sin textura = disco suave
//!   atlas 4 4 random          # COLUMNAS FILAS [random | life]
//!   stretch 0.1               # alarga el billboard segun la velocidad (lluvia, chispas)
//!   max 500                   # tope de particulas vivas del emisor
//!   space world               # world | local
//!   on_death otro_efecto 2    # EFECTO [N]: subemisor al morir una particula
//! end
//! ```
//! Cada línea es `clave valores`; `#` comenta. Todo error de lectura lleva número de línea.
use glam::Vec3;
use std::collections::BTreeMap;

pub const HEADER: &str = "particles 1";
pub const MAX_EFFECTS: usize = 1024;
pub const MAX_RATE: f32 = 20_000.0;
pub const MAX_BURST: u32 = 20_000;
pub const MAX_LIVE: u32 = 100_000;
pub const MAX_CURVE: usize = 32;
pub const MAX_BURSTS: usize = 64;
pub const MAX_ATLAS: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Point,
    /// Tamaño completo en cada eje.
    Box(Vec3),
    Sphere { radius: f32, shell: bool },
    /// Semiángulo (grados) de las velocidades y radio del disco de origen (perpendicular a `dir`).
    Cone { angle: f32, radius: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f32,
    pub max: f32,
}
impl Range {
    pub fn one(v: f32) -> Range { Range { min: v, max: v } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Blend {
    Alpha,
    Additive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    World,
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameMode {
    Random,
    OverLife,
}

/// Curva lineal a trozos de `t` en `[0,1]`; vacía = constante 1 (o blanco opaco).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Curve<T> {
    pub pts: Vec<(f32, T)>,
}

impl Curve<f32> {
    pub fn sample(&self, t: f32) -> f32 {
        sample_with(&self.pts, t, 1.0, |a, b, k| a + (b - a) * k)
    }
}
impl Curve<[f32; 4]> {
    pub fn sample(&self, t: f32) -> [f32; 4] {
        sample_with(&self.pts, t, [1.0; 4], |a, b, k| [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * k))
    }
}
fn sample_with<T: Copy>(pts: &[(f32, T)], t: f32, one: T, lerp: impl Fn(T, T, f32) -> T) -> T {
    let Some(first) = pts.first() else { return one };
    if !(t > first.0) {
        return first.1;
    }
    for w in pts.windows(2) {
        if t <= w[1].0 {
            let span = (w[1].0 - w[0].0).max(1e-9);
            return lerp(w[0].1, w[1].1, ((t - w[0].0) / span).clamp(0.0, 1.0));
        }
    }
    pts[pts.len() - 1].1
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectDef {
    pub name: String,
    pub shape: Shape,
    pub rate: f32,
    /// `(tiempo, cantidad)` ordenado por tiempo.
    pub bursts: Vec<(f32, u32)>,
    /// Segundos de emisión; 0 = sin fin.
    pub duration: f32,
    pub looping: bool,
    pub life: Range,
    pub speed: Range,
    pub dir: Vec3,
    /// Grados.
    pub spread: f32,
    pub radial: bool,
    pub gravity: Vec3,
    pub drag: f32,
    pub size: Range,
    pub size_curve: Curve<f32>,
    pub color: [f32; 4],
    pub color_curve: Curve<[f32; 4]>,
    /// Grados.
    pub rot: Range,
    /// Grados por segundo.
    pub spin: Range,
    pub blend: Blend,
    pub texture: Option<String>,
    pub atlas: (u32, u32),
    pub frame_mode: FrameMode,
    pub stretch: f32,
    pub max: u32,
    pub space: Space,
    pub on_death: Option<(String, u32)>,
}

impl EffectDef {
    /// Efecto por defecto: nada de emisión, una partícula blanca de 0,2 m que vive 1 s.
    pub fn new(name: &str) -> EffectDef {
        EffectDef {
            name: name.to_string(),
            shape: Shape::Point,
            rate: 0.0,
            bursts: vec![],
            duration: 0.0,
            looping: false,
            life: Range::one(1.0),
            speed: Range::one(0.0),
            dir: Vec3::Y,
            spread: 0.0,
            radial: false,
            gravity: Vec3::ZERO,
            drag: 0.0,
            size: Range::one(0.2),
            size_curve: Curve::default(),
            color: [1.0; 4],
            color_curve: Curve::default(),
            rot: Range::one(0.0),
            spin: Range::one(0.0),
            blend: Blend::Alpha,
            texture: None,
            atlas: (1, 1),
            frame_mode: FrameMode::Random,
            stretch: 0.0,
            max: 1000,
            space: Space::World,
            on_death: None,
        }
    }
}

/// Conjunto de efectos con nombre (orden alfabético, estable).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    pub effects: BTreeMap<String, EffectDef>,
}

impl Library {
    pub fn get(&self, name: &str) -> Option<&EffectDef> { self.effects.get(name) }
    pub fn names(&self) -> impl Iterator<Item = &str> { self.effects.keys().map(String::as_str) }

    /// Lee el formato `particles 1`. Nunca entra en pánico: devuelve un error con la línea.
    pub fn parse(src: &str) -> Result<Library, String> {
        let mut lines = src.lines().enumerate().map(|(i, l)| (i + 1, strip(l))).filter(|(_, l)| !l.is_empty());
        match lines.next() {
            Some((_, h)) if h == HEADER => {}
            Some((n, h)) if h.starts_with("particles") => return Err(format!("línea {n}: versión no soportada `{h}` (se espera `{HEADER}`)")),
            _ => return Err(format!("falta la cabecera `{HEADER}`")),
        }
        let mut lib = Library::default();
        let mut cur: Option<(usize, EffectDef)> = None;
        for (n, l) in lines {
            let e = |m: String| format!("línea {n}: {m}");
            let tok: Vec<&str> = l.split_whitespace().collect();
            match (&mut cur, tok[0]) {
                (None, "effect") => {
                    let [_, name] = tok[..] else { return Err(e("`effect` necesita un nombre".into())) };
                    if !valid_name(name) {
                        return Err(e(format!("nombre de efecto inválido `{name}`")));
                    }
                    if lib.effects.contains_key(name) {
                        return Err(e(format!("efecto repetido `{name}`")));
                    }
                    if lib.effects.len() >= MAX_EFFECTS {
                        return Err(e(format!("demasiados efectos (máx. {MAX_EFFECTS})")));
                    }
                    cur = Some((n, EffectDef::new(name)));
                }
                (None, k) => return Err(e(format!("`{k}` fuera de un `effect`"))),
                (Some(_), "end") => {
                    let (start, d) = cur.take().unwrap();
                    check(&d).map_err(|m| format!("línea {start}: efecto `{}`: {m}", d.name))?;
                    lib.effects.insert(d.name.clone(), d);
                }
                (Some(_), "effect") => return Err(e("`effect` dentro de otro (falta `end`)".into())),
                (Some((_, d)), k) => field(d, k, &tok[1..]).map_err(e)?,
            }
        }
        if let Some((n, d)) = cur {
            return Err(format!("línea {n}: el efecto `{}` no termina con `end`", d.name));
        }
        lib.validate()?;
        Ok(lib)
    }

    /// Comprueba referencias entre efectos: subemisores existentes y sin ciclos.
    pub fn validate(&self) -> Result<(), String> {
        for d in self.effects.values() {
            if let Some((t, _)) = &d.on_death {
                if !self.effects.contains_key(t) {
                    return Err(format!("efecto `{}`: on_death apunta a `{t}`, que no existe", d.name));
                }
            }
        }
        for d in self.effects.values() {
            let mut seen = vec![d.name.as_str()];
            let mut c = d;
            while let Some((t, _)) = &c.on_death {
                if seen.contains(&t.as_str()) {
                    return Err(format!("efecto `{}`: ciclo de subemisores ({} -> {t})", d.name, seen.join(" -> ")));
                }
                seen.push(t);
                c = &self.effects[t];
            }
        }
        Ok(())
    }

    /// Escribe el formato de texto (ida y vuelta exacta con [`Library::parse`]).
    pub fn to_text(&self) -> String {
        let mut o = format!("{HEADER}\n");
        for d in self.effects.values() {
            o += &format!("effect {}\n", d.name);
            o += &match d.shape {
                Shape::Point => "  shape point\n".to_string(),
                Shape::Box(s) => format!("  shape box {:?} {:?} {:?}\n", s.x, s.y, s.z),
                Shape::Sphere { radius, shell } => format!("  shape sphere {radius:?}{}\n", if shell { " shell" } else { "" }),
                Shape::Cone { angle, radius } => format!("  shape cone {angle:?} {radius:?}\n"),
            };
            o += &format!("  rate {:?}\n", d.rate);
            for (t, c) in &d.bursts {
                o += &format!("  burst {t:?} {c}\n");
            }
            o += &format!("  duration {:?}\n  loop {}\n", d.duration, d.looping as u8);
            o += &format!("  life {:?} {:?}\n  speed {:?} {:?}\n", d.life.min, d.life.max, d.speed.min, d.speed.max);
            o += &format!("  dir {:?} {:?} {:?}\n  spread {:?}\n  radial {}\n", d.dir.x, d.dir.y, d.dir.z, d.spread, d.radial as u8);
            o += &format!("  gravity {:?} {:?} {:?}\n  drag {:?}\n", d.gravity.x, d.gravity.y, d.gravity.z, d.drag);
            o += &format!("  size {:?} {:?}\n", d.size.min, d.size.max);
            if !d.size_curve.pts.is_empty() {
                o += "  size_curve";
                for (t, v) in &d.size_curve.pts {
                    o += &format!(" {t:?}:{v:?}");
                }
                o += "\n";
            }
            o += &format!("  color {:?} {:?} {:?} {:?}\n", d.color[0], d.color[1], d.color[2], d.color[3]);
            if !d.color_curve.pts.is_empty() {
                o += "  color_curve";
                for (t, c) in &d.color_curve.pts {
                    o += &format!(" {t:?}:{:?},{:?},{:?},{:?}", c[0], c[1], c[2], c[3]);
                }
                o += "\n";
            }
            o += &format!("  rot {:?} {:?}\n  spin {:?} {:?}\n", d.rot.min, d.rot.max, d.spin.min, d.spin.max);
            o += &format!("  blend {}\n", if d.blend == Blend::Additive { "additive" } else { "alpha" });
            if let Some(t) = &d.texture {
                o += &format!("  texture {t}\n");
            }
            o += &format!("  atlas {} {} {}\n", d.atlas.0, d.atlas.1, if d.frame_mode == FrameMode::OverLife { "life" } else { "random" });
            o += &format!("  stretch {:?}\n  max {}\n  space {}\n", d.stretch, d.max, if d.space == Space::Local { "local" } else { "world" });
            if let Some((t, n)) = &d.on_death {
                o += &format!("  on_death {t} {n}\n");
            }
            o += "end\n";
        }
        o
    }
}

fn strip(l: &str) -> &str {
    l.split('#').next().unwrap_or("").trim()
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 64 && !n.contains("..") && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/'))
}

fn num(s: &str, what: &str) -> Result<f32, String> {
    match s.parse::<f32>() {
        Ok(v) if v.is_finite() => Ok(v),
        _ => Err(format!("`{what}`: número inválido `{s}`")),
    }
}
fn uint(s: &str, what: &str) -> Result<u32, String> {
    s.parse::<u32>().map_err(|_| format!("`{what}`: entero inválido `{s}`"))
}
fn nums<const N: usize>(a: &[&str], k: &str) -> Result<[f32; N], String> {
    if a.len() != N {
        return Err(format!("`{k}` espera {N} valores y recibió {}", a.len()));
    }
    let mut o = [0.0; N];
    for (i, s) in a.iter().enumerate() {
        o[i] = num(s, k)?;
    }
    Ok(o)
}
fn range(a: &[&str], k: &str) -> Result<Range, String> {
    match a.len() {
        1 => Ok(Range::one(num(a[0], k)?)),
        2 => {
            let (x, y) = (num(a[0], k)?, num(a[1], k)?);
            if y < x {
                return Err(format!("`{k}`: el máximo {y} es menor que el mínimo {x}"));
            }
            Ok(Range { min: x, max: y })
        }
        n => Err(format!("`{k}` espera 1 o 2 valores y recibió {n}")),
    }
}
fn flag(a: &[&str], k: &str) -> Result<bool, String> {
    match a {
        ["1"] | ["true"] => Ok(true),
        ["0"] | ["false"] => Ok(false),
        _ => Err(format!("`{k}` espera 0 o 1")),
    }
}
fn curve_pts<T>(a: &[&str], k: &str, mut val: impl FnMut(&str) -> Result<T, String>) -> Result<Vec<(f32, T)>, String> {
    if a.is_empty() || a.len() > MAX_CURVE {
        return Err(format!("`{k}` necesita de 1 a {MAX_CURVE} puntos `t:valor`"));
    }
    let mut pts: Vec<(f32, T)> = Vec::new();
    for p in a {
        let (t, v) = p.split_once(':').ok_or_else(|| format!("`{k}`: se esperaba `t:valor` y llegó `{p}`"))?;
        let t = num(t, k)?;
        if !(0.0..=1.0).contains(&t) {
            return Err(format!("`{k}`: t={t} fuera de 0..1"));
        }
        if pts.last().is_some_and(|l| t <= l.0) {
            return Err(format!("`{k}`: los t deben ser estrictamente crecientes"));
        }
        pts.push((t, val(v)?));
    }
    Ok(pts)
}

fn field(d: &mut EffectDef, k: &str, a: &[&str]) -> Result<(), String> {
    match k {
        "shape" => {
            d.shape = match a {
                ["point"] => Shape::Point,
                ["box", x, y, z] => Shape::Box(Vec3::from(nums::<3>(&[x, y, z], "shape box")?)),
                ["sphere", r] => Shape::Sphere { radius: num(r, "shape sphere")?, shell: false },
                ["sphere", r, "shell"] => Shape::Sphere { radius: num(r, "shape sphere")?, shell: true },
                ["cone", an, r] => Shape::Cone { angle: num(an, "shape cone")?, radius: num(r, "shape cone")? },
                _ => return Err("`shape`: point | box SX SY SZ | sphere R [shell] | cone ANGULO RADIO".into()),
            }
        }
        "rate" => d.rate = nums::<1>(a, k)?[0],
        "burst" => {
            let [t, c] = a else { return Err("`burst` espera TIEMPO CANTIDAD".into()) };
            if d.bursts.len() >= MAX_BURSTS {
                return Err(format!("demasiadas ráfagas (máx. {MAX_BURSTS})"));
            }
            d.bursts.push((num(t, k)?, uint(c, k)?));
            d.bursts.sort_by(|x, y| x.0.total_cmp(&y.0));
        }
        "duration" => d.duration = nums::<1>(a, k)?[0],
        "loop" => d.looping = flag(a, k)?,
        "life" => d.life = range(a, k)?,
        "speed" => d.speed = range(a, k)?,
        "dir" => d.dir = Vec3::from(nums::<3>(a, k)?),
        "spread" => d.spread = nums::<1>(a, k)?[0],
        "radial" => d.radial = flag(a, k)?,
        "gravity" => d.gravity = Vec3::from(nums::<3>(a, k)?),
        "drag" => d.drag = nums::<1>(a, k)?[0],
        "size" => d.size = range(a, k)?,
        "size_curve" => d.size_curve.pts = curve_pts(a, k, |v| num(v, "size_curve"))?,
        "color" => d.color = nums::<4>(a, k)?,
        "color_curve" => {
            d.color_curve.pts = curve_pts(a, k, |v| {
                let p: Vec<&str> = v.split(',').collect();
                nums::<4>(&p, "color_curve")
            })?
        }
        "rot" => d.rot = range(a, k)?,
        "spin" => d.spin = range(a, k)?,
        "blend" => {
            d.blend = match a {
                ["alpha"] => Blend::Alpha,
                ["additive"] => Blend::Additive,
                _ => return Err("`blend`: alpha | additive".into()),
            }
        }
        "texture" => {
            let [t] = a else { return Err("`texture` espera un nombre".into()) };
            if !valid_name(t) {
                return Err(format!("`texture`: nombre inválido `{t}`"));
            }
            d.texture = Some(t.to_string());
        }
        "atlas" => {
            let (c, r, m) = match a {
                [c, r] => (c, r, "random"),
                [c, r, m] => (c, r, *m),
                _ => return Err("`atlas` espera COLUMNAS FILAS [random|life]".into()),
            };
            d.atlas = (uint(c, k)?, uint(r, k)?);
            d.frame_mode = match m {
                "random" => FrameMode::Random,
                "life" => FrameMode::OverLife,
                _ => return Err(format!("`atlas`: modo `{m}` desconocido (random | life)")),
            };
        }
        "stretch" => d.stretch = nums::<1>(a, k)?[0],
        "max" => d.max = uint(a.first().copied().filter(|_| a.len() == 1).ok_or("`max` espera 1 entero")?, k)?,
        "space" => {
            d.space = match a {
                ["world"] => Space::World,
                ["local"] => Space::Local,
                _ => return Err("`space`: world | local".into()),
            }
        }
        "on_death" => {
            d.on_death = match a {
                [t] => Some((t.to_string(), 1)),
                [t, n] => Some((t.to_string(), uint(n, k)?)),
                _ => return Err("`on_death` espera EFECTO [N]".into()),
            }
        }
        _ => return Err(format!("clave desconocida `{k}`")),
    }
    Ok(())
}

/// Límites de un efecto (también se aplica a los construidos por código).
pub fn check(d: &EffectDef) -> Result<(), String> {
    let fin3 = |v: Vec3| v.is_finite();
    if !(0.0..=MAX_RATE).contains(&d.rate) {
        return Err(format!("rate {} fuera de 0..{MAX_RATE}", d.rate));
    }
    if d.bursts.iter().any(|&(t, c)| !(t >= 0.0) || c > MAX_BURST) {
        return Err(format!("ráfaga inválida (tiempo >= 0, cantidad <= {MAX_BURST})"));
    }
    if d.duration != 0.0 && !(0.01..=86_400.0).contains(&d.duration) {
        return Err("duration debe ser 0 (sin fin) o estar en 0.01..86400".into());
    }
    if d.bursts.iter().any(|&(t, _)| d.duration > 0.0 && t >= d.duration) {
        return Err("hay una ráfaga en o después de `duration`".into());
    }
    if !(d.life.min > 0.0 && d.life.max <= 3600.0) {
        return Err("life debe estar en 0..3600 (mínimo > 0)".into());
    }
    if d.speed.min < 0.0 || d.speed.max > 1e4 {
        return Err("speed debe estar en 0..10000".into());
    }
    if d.size.min < 0.0 || d.size.max > 1e3 {
        return Err("size debe estar en 0..1000".into());
    }
    if !fin3(d.dir) || d.dir.length() < 1e-6 {
        return Err("dir no puede ser cero".into());
    }
    if !fin3(d.gravity) || !(0.0..=1e3).contains(&d.drag) || !(0.0..=180.0).contains(&d.spread) || !(0.0..=1e3).contains(&d.stretch) {
        return Err("gravity/drag/spread/stretch fuera de rango (drag 0..1000, spread 0..180, stretch 0..1000)".into());
    }
    if d.color.iter().any(|c| !c.is_finite()) {
        return Err("color no finito".into());
    }
    match d.shape {
        Shape::Box(s) if s.min_element() < 0.0 || s.max_element() > 1e4 => return Err("shape box fuera de rango".into()),
        Shape::Sphere { radius, .. } if !(0.0..=1e4).contains(&radius) => return Err("shape sphere fuera de rango".into()),
        Shape::Cone { angle, radius } if !(0.0..=180.0).contains(&angle) || !(0.0..=1e4).contains(&radius) => return Err("shape cone fuera de rango".into()),
        _ => {}
    }
    if d.max == 0 || d.max > MAX_LIVE {
        return Err(format!("max debe estar en 1..{MAX_LIVE}"));
    }
    if d.atlas.0 == 0 || d.atlas.1 == 0 || d.atlas.0 > MAX_ATLAS || d.atlas.1 > MAX_ATLAS {
        return Err(format!("atlas debe estar en 1..{MAX_ATLAS} por eje"));
    }
    if let Some((_, n)) = &d.on_death {
        if *n == 0 || *n > 64 {
            return Err("on_death: N debe estar en 1..64".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = "particles 1\n# comentario\neffect humo\n shape sphere 0.2 shell\n rate 12\n burst 0.5 30\n burst 0 5\n duration 4\n loop 1\n life 1.5 2.5\n speed 0.3 0.6\n dir 0 1 0\n spread 10\n gravity 0 0.3 0\n drag 0.5\n size 0.2 0.3\n size_curve 0:0.4 1:1.6\n color 1 1 1 0.6\n color_curve 0:1,1,1,0 0.2:1,1,1,1 1:1,1,1,0\n rot 0 360\n spin -30 30\n blend additive\n texture fx/humo\n atlas 4 2 life\n stretch 0.1\n max 500\n space local\n on_death chispa 2\nend\neffect chispa\n shape cone 30 0.1\nend\n";

    #[test]
    fn lee_completo() {
        let l = Library::parse(FULL).unwrap();
        let h = l.get("humo").unwrap();
        assert_eq!(h.shape, Shape::Sphere { radius: 0.2, shell: true });
        assert_eq!(h.bursts, vec![(0.0, 5), (0.5, 30)]);
        assert!(h.looping && h.blend == Blend::Additive && h.space == Space::Local);
        assert_eq!(h.atlas, (4, 2));
        assert_eq!(h.frame_mode, FrameMode::OverLife);
        assert_eq!(h.on_death, Some(("chispa".into(), 2)));
        assert_eq!(l.get("chispa").unwrap().shape, Shape::Cone { angle: 30.0, radius: 0.1 });
        assert_eq!(l.names().collect::<Vec<_>>(), ["chispa", "humo"]);
    }

    #[test]
    fn ida_y_vuelta() {
        let l = Library::parse(FULL).unwrap();
        let t = l.to_text();
        let l2 = Library::parse(&t).unwrap();
        assert_eq!(l, l2);
        assert_eq!(t, l2.to_text());
    }

    fn err(src: &str) -> String {
        Library::parse(src).unwrap_err()
    }

    #[test]
    fn cabecera() {
        assert!(err("").contains("cabecera"));
        assert!(err("hola\n").contains("cabecera"));
        assert!(err("particles 2\n").contains("versión"));
        assert!(Library::parse("particles 1\n").unwrap().effects.is_empty());
    }

    #[test]
    fn errores_con_linea() {
        assert!(err("particles 1\neffect a\n rate x\nend\n").contains("línea 3"));
        assert!(err("particles 1\neffect a\n foo 1\nend\n").contains("clave desconocida"));
        assert!(err("particles 1\nrate 1\n").contains("fuera de un `effect`"));
        assert!(err("particles 1\neffect a\n rate 1\n").contains("no termina"));
        assert!(err("particles 1\neffect a\neffect b\nend\n").contains("falta `end`"));
        assert!(err("particles 1\neffect a\nend\neffect a\nend\n").contains("repetido"));
        assert!(err("particles 1\neffect\nend\n").contains("nombre"));
        assert!(err("particles 1\neffect a b\nend\n").contains("nombre"));
        assert!(err("particles 1\neffect a\n shape torus\nend\n").contains("shape"));
    }

    #[test]
    fn valores_corruptos() {
        for bad in [
            " rate nan", " rate inf", " rate -1", " rate 1e9", " life 0", " life 2 1", " life -1", " size -1", " dir 0 0 0",
            " max 0", " max 99999999", " atlas 0 1", " atlas 1000 1", " atlas 2 2 raro", " burst 1", " burst 1 99999999",
            " duration 0.0001", " size_curve 1:1 0:2", " size_curve 2:1", " size_curve x", " color_curve 0:1,1,1", " color 1 1 1",
            " spread 200", " drag -1", " on_death x 0", " space marte", " blend mult", " texture ../x", " loop 2", " burst -1 3",
            " duration 1\n burst 2 3", " shape box -1 1 1", " shape sphere nan",
        ] {
            let src = format!("particles 1\neffect a\n{bad}\nend\n");
            assert!(Library::parse(&src).is_err(), "debía fallar: {bad:?}");
        }
    }

    #[test]
    fn subemisores() {
        assert!(err("particles 1\neffect a\n on_death b\nend\n").contains("no existe"));
        assert!(err("particles 1\neffect a\n on_death b\nend\neffect b\n on_death a\nend\n").contains("ciclo"));
        assert!(err("particles 1\neffect a\n on_death a\nend\n").contains("ciclo"));
        assert!(Library::parse("particles 1\neffect a\n on_death b\nend\neffect b\nend\n").is_ok());
    }

    #[test]
    fn entrada_basura_no_entra_en_panico() {
        let basura = ["\u{0}\u{1}\u{2}", "particles 1\neffect \u{ffff}\n", "particles 1\n end\n", "particles 1\neffect a\n rate\nend\n", "particles 1\neffect a\n color_curve :\nend\n", "particles 1\neffect a\n shape box 1 2\nend\n", "particles 1\neffect a\n max\nend\n"];
        for b in basura {
            let _ = Library::parse(b);
        }
        for cut in 0..FULL.len() {
            if FULL.is_char_boundary(cut) {
                let _ = Library::parse(&FULL[..cut]);
            }
        }
    }

    #[test]
    fn curvas() {
        let c = Curve { pts: vec![(0.0, 0.0f32), (0.5, 1.0), (1.0, 0.0)] };
        assert_eq!(c.sample(-1.0), 0.0);
        assert!((c.sample(0.25) - 0.5).abs() < 1e-6);
        assert_eq!(c.sample(0.5), 1.0);
        assert_eq!(c.sample(2.0), 0.0);
        assert_eq!(Curve::<f32>::default().sample(0.3), 1.0);
        assert_eq!(Curve::<[f32; 4]>::default().sample(0.3), [1.0; 4]);
        let d = Curve { pts: vec![(0.2, 3.0f32)] };
        assert_eq!(d.sample(0.0), 3.0);
        assert_eq!(d.sample(0.9), 3.0);
    }
}
