//! Formato de mapa `.dmap` (texto legible y diffeable) y su carga/guardado.
//!
//! Formato: una directiva por línea, `#` comenta. Cabecera `dmap 1`; entorno
//! (`name`, `camera`, `sky`, `fog`, `sun`, `ambient`); y bloques
//! `entity NOMBRE TIPO [args]` cuyas líneas siguientes van sangradas.
//! `to_string()` produce la forma canónica (los comentarios no se conservan).
pub mod camera_zone;
pub mod math;

use math::{Mat4, Quat, Vec3};
use std::collections::HashMap;
use std::fmt::{self, Write as _};

/// Versión del formato.
pub const FORMAT_VERSION: u32 = 1;

/// Error de parseo/validación con línea (0 = sin línea, p. ej. mundo construido por código).
#[derive(Clone, Debug, PartialEq)]
pub struct MapError {
    pub line: usize,
    pub msg: String,
}
impl fmt::Display for MapError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.line == 0 { write!(f, "{}", self.msg) } else { write!(f, "línea {}: {}", self.line, self.msg) }
    }
}
impl std::error::Error for MapError {}

/// Niebla lineal (near..far) con densidad exponencial opcional (0 = off).
#[derive(Clone, Debug, PartialEq)]
pub struct Fog {
    pub color: Vec3,
    pub near: f32,
    pub far: f32,
    pub density: f32,
}
/// Luz direccional; `dir` apunta HACIA la luz (como en claro.txt).
#[derive(Clone, Debug, PartialEq)]
pub struct Sun {
    pub dir: Vec3,
    pub color: Vec3,
    pub intensity: f32,
}
/// Luz ambiente hemisférica.
#[derive(Clone, Debug, PartialEq)]
pub struct Ambient {
    pub sky: Vec3,
    pub ground: Vec3,
}
/// Entorno del mapa.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Environment {
    pub sky: Vec3,
    pub fog: Option<Fog>,
    pub sun: Option<Sun>,
    pub ambient: Option<Ambient>,
    /// `look exposición saturación contraste bloom`: gradación por mapa (equivale a --exposure/--saturation/--contrast/--bloom; la línea de órdenes manda).
    pub look: Option<[f32; 4]>,
    /// Quinto número opcional de `look`: máscara de calidad del motor (1 = SSAO, 2 = IBL del cielo, 4 = sombras suaves, 8 = tonemap filmic + gradación de la foto, 16 = follaje aclarado en cascadas lejanas; 31 = todo).
    /// Sin él (0) el mapa se ve como siempre. Equivale a `--quality N`.
    pub look_quality: u32,
}
/// Cámara inicial: yaw, pitch (grados), distancia, fov (grados) y objetivo.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
    pub fov: f32,
    pub target: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightKind {
    Point,
    Spot,
}
/// Forma de un collider; `Mesh` es una referencia a malla simplificada.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Box(Vec3),
    Sphere(f32),
    Mesh(String),
}

/// Tipo de entidad.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Ruta a .glb/.gltf (relativa al mapa) o `game:nombre.geom`; solo referencia.
    Model { path: String },
    Light { kind: LightKind, color: Vec3, intensity: f32, radius: f32, angle: f32 },
    /// Punto de aparición del jugador (el nombre de la entidad lo identifica).
    Spawn,
    /// Caja (semi-extensiones locales) que emite un evento.
    Trigger { half: Vec3, event: String },
    Collider(Shape),
    /// Tipo extensible que interpreta el motor (terreno, `proc:box`...); datos en `props`.
    Custom { tag: String },
}
impl Kind {
    pub fn tag(&self) -> &str {
        match self {
            Kind::Model { .. } => "model",
            Kind::Light { .. } => "light",
            Kind::Spawn => "spawn",
            Kind::Trigger { .. } => "trigger",
            Kind::Collider(_) => "collider",
            Kind::Custom { .. } => "custom",
        }
    }
}

/// Animación glTF de una entidad `model`: `anim CLIP [VELOCIDAD] [loop|once]`.
/// `clip` es el nombre de la animación del archivo (sin espacios) o su índice; "*" = la primera.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelAnim {
    pub clip: String,
    /// Multiplicador del tiempo (1 = normal; negativo = al revés).
    pub speed: f32,
    pub looped: bool,
}

/// Entidad del mapa.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    pub name: String,
    pub parent: Option<String>,
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
    pub kind: Kind,
    /// Animación glTF (solo entidades `model` con archivo .glb/.gltf).
    pub anim: Option<ModelAnim>,
    /// Propiedades libres clave=valor, en orden.
    pub props: Vec<(String, String)>,
}
impl Entity {
    pub fn new(name: &str, kind: Kind) -> Entity {
        Entity { name: name.into(), parent: None, pos: Vec3::ZERO, rot: Quat::IDENTITY, scale: Vec3::ONE, kind, anim: None, props: vec![] }
    }
    pub fn local_matrix(&self) -> Mat4 {
        Mat4::from_trs(self.pos, self.rot, self.scale)
    }
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    /// Propiedad numérica.
    pub fn prop_f32(&self, key: &str) -> Option<f32> {
        self.prop(key)?.parse().ok()
    }
}

/// Un mapa completo.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct World {
    pub name: String,
    pub env: Environment,
    pub camera: Option<Camera>,
    pub entities: Vec<Entity>,
}

fn nums(args: &[&str], n: usize, line: usize, what: &str) -> Result<Vec<f32>, MapError> {
    if args.len() != n {
        return Err(err(line, format!("'{what}' espera {n} números y hay {}", args.len())));
    }
    args.iter()
        .map(|a| match a.parse::<f32>() {
            Ok(v) if v.is_finite() => Ok(v),
            _ => Err(err(line, format!("'{a}' no es un número válido en '{what}'"))),
        })
        .collect()
}
fn err(line: usize, msg: String) -> MapError {
    MapError { line, msg }
}
fn v3(a: &[f32]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}
fn put3(s: &mut String, v: Vec3) {
    let _ = write!(s, " {} {} {}", v.x, v.y, v.z);
}

impl World {
    /// Lee un mapa `.dmap`; valida y devuelve el primer error con línea.
    pub fn parse(src: &str) -> Result<World, MapError> {
        let mut w = World::default();
        let mut lines_of: Vec<usize> = vec![];
        let mut seen_header = false;
        let mut cur: Option<usize> = None;
        for (i, raw) in src.lines().enumerate() {
            let ln = i + 1;
            let t = raw.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let indented = raw.starts_with(' ') || raw.starts_with('\t');
            let (key, rest) = match t.split_once(char::is_whitespace) {
                Some((k, r)) => (k, r.trim()),
                None => (t, ""),
            };
            let args: Vec<&str> = rest.split_whitespace().collect();
            if !seen_header {
                if key != "dmap" || indented {
                    return Err(err(ln, "el archivo debe empezar con 'dmap 1'".into()));
                }
                if args != [FORMAT_VERSION.to_string().as_str()] {
                    return Err(err(ln, format!("versión no soportada '{rest}' (se espera {FORMAT_VERSION})")));
                }
                seen_header = true;
                continue;
            }
            if indented {
                let Some(ei) = cur else { return Err(err(ln, "línea sangrada fuera de una entidad".into())) };
                parse_body(&mut w.entities[ei], key, rest, &args, ln)?;
                continue;
            }
            cur = None;
            match key {
                "name" => {
                    if rest.is_empty() {
                        return Err(err(ln, "'name' sin valor".into()));
                    }
                    w.name = rest.into();
                }
                "camera" => {
                    let a = nums(&args, 7, ln, "camera")?;
                    w.camera = Some(Camera { yaw: a[0], pitch: a[1], dist: a[2], fov: a[3], target: Vec3::new(a[4], a[5], a[6]) });
                }
                "sky" => w.env.sky = v3(&nums(&args, 3, ln, "sky")?),
                "fog" => {
                    if args.len() != 5 && args.len() != 6 {
                        return Err(err(ln, "'fog' espera r g b near far [densidad]".into()));
                    }
                    let a = nums(&args, args.len(), ln, "fog")?;
                    w.env.fog = Some(Fog { color: v3(&a), near: a[3], far: a[4], density: a.get(5).copied().unwrap_or(0.0) });
                }
                "sun" => {
                    if args.len() != 4 && args.len() != 7 {
                        return Err(err(ln, "'sun' espera dx dy dz intensidad [r g b]".into()));
                    }
                    let a = nums(&args, args.len(), ln, "sun")?;
                    let color = if a.len() == 7 { Vec3::new(a[4], a[5], a[6]) } else { Vec3::ONE };
                    w.env.sun = Some(Sun { dir: v3(&a), intensity: a[3], color });
                }
                "look" => {
                    let a = nums(&args, args.len().clamp(4, 5), ln, "look")?;
                    w.env.look = Some([a[0], a[1], a[2], a[3]]);
                    w.env.look_quality = a.get(4).map_or(0, |q| q.max(0.0) as u32);
                }
                "ambient" => {
                    let a = nums(&args, 6, ln, "ambient")?;
                    w.env.ambient = Some(Ambient { sky: v3(&a), ground: Vec3::new(a[3], a[4], a[5]) });
                }
                "entity" => {
                    if args.len() < 2 {
                        return Err(err(ln, "'entity' espera NOMBRE TIPO [args]".into()));
                    }
                    let kind = parse_kind(args[1], &args[2..], ln)?;
                    w.entities.push(Entity::new(args[0], kind));
                    lines_of.push(ln);
                    cur = Some(w.entities.len() - 1);
                }
                _ => return Err(err(ln, format!("directiva desconocida '{key}'"))),
            }
        }
        if !seen_header {
            return Err(err(1, "archivo vacío: falta 'dmap 1'".into()));
        }
        if let Some((i, msg)) = w.check().into_iter().next() {
            return Err(err(lines_of[i], msg));
        }
        Ok(w)
    }

    /// Validación semántica de un mundo (p. ej. construido por código).
    pub fn validate(&self) -> Result<(), MapError> {
        match self.check().into_iter().next() {
            Some((i, msg)) => Err(err(0, format!("entidad #{i}: {msg}"))),
            None => Ok(()),
        }
    }

    /// Lista (índice de entidad, motivo) de problemas, en orden de entidad.
    fn check(&self) -> Vec<(usize, String)> {
        let mut out = vec![];
        let mut idx: HashMap<&str, usize> = HashMap::new();
        for (i, e) in self.entities.iter().enumerate() {
            if e.name.is_empty() || e.name.contains(char::is_whitespace) {
                out.push((i, format!("nombre inválido '{}' (sin espacios, no vacío)", e.name)));
            } else if idx.insert(&e.name, i).is_some() {
                out.push((i, format!("nombre duplicado '{}'", e.name)));
            }
            if e.scale.x == 0.0 || e.scale.y == 0.0 || e.scale.z == 0.0 {
                out.push((i, format!("'{}' tiene escala 0", e.name)));
            }
            if (e.rot.len() - 1.0).abs() > 1e-3 {
                out.push((i, format!("'{}' tiene un cuaternión no unitario", e.name)));
            }
            if let Kind::Light { intensity, radius, .. } = &e.kind {
                if *radius <= 0.0 || *intensity < 0.0 {
                    out.push((i, format!("luz '{}' con radio <= 0 o intensidad < 0", e.name)));
                }
            }
            if let Some(a) = &e.anim {
                if a.clip.is_empty() || a.clip.contains(char::is_whitespace) || !a.speed.is_finite() {
                    out.push((i, format!("'{}' tiene una animación inválida", e.name)));
                }
            }
            for (k, _) in &e.props {
                if k.is_empty() || k.contains(char::is_whitespace) {
                    out.push((i, format!("clave de propiedad inválida '{k}'")));
                }
            }
        }
        for (i, e) in self.entities.iter().enumerate() {
            let Some(p) = &e.parent else { continue };
            if !idx.contains_key(p.as_str()) {
                out.push((i, format!("el padre '{p}' de '{}' no existe", e.name)));
                continue;
            }
            let mut c = p.as_str();
            for _ in 0..=self.entities.len() {
                if c == e.name {
                    out.push((i, format!("ciclo de jerarquía en '{}'", e.name)));
                    break;
                }
                match idx.get(c).and_then(|&j| self.entities[j].parent.as_deref()) {
                    Some(n) if idx.contains_key(n) => c = n,
                    _ => break,
                }
            }
        }
        out.sort_by_key(|(i, _)| *i);
        out
    }

    /// Entidad por nombre.
    pub fn entity(&self, name: &str) -> Option<&Entity> {
        self.entities.iter().find(|e| e.name == name)
    }
    /// Entidades por etiqueta de tipo (`model`, `light`, `spawn`, `trigger`, `collider`, `custom`).
    pub fn by_kind<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Entity> {
        self.entities.iter().filter(move |e| e.kind.tag() == tag)
    }
    /// Hijos directos de una entidad.
    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Entity> {
        self.entities.iter().filter(move |e| e.parent.as_deref() == Some(name))
    }
    /// Matriz de mundo (compone la cadena de padres).
    pub fn world_matrix(&self, name: &str) -> Option<Mat4> {
        let e = self.entity(name)?;
        let m = e.local_matrix();
        match &e.parent {
            Some(p) => Some(self.world_matrix(p)? * m),
            None => Some(m),
        }
    }
}

fn parse_kind(tag: &str, a: &[&str], ln: usize) -> Result<Kind, MapError> {
    let none = |k: Kind| if a.is_empty() { Ok(k) } else { Err(err(ln, format!("'{tag}' no admite argumentos en la cabecera"))) };
    match tag {
        "model" => match a {
            [p] => Ok(Kind::Model { path: (*p).into() }),
            _ => Err(err(ln, "'model' espera una ruta (sin espacios)".into())),
        },
        "light" => {
            let kind = match a {
                ["point"] => LightKind::Point,
                ["spot"] => LightKind::Spot,
                _ => return Err(err(ln, "'light' espera 'point' o 'spot'".into())),
            };
            Ok(Kind::Light { kind, color: Vec3::ONE, intensity: 1.0, radius: 10.0, angle: 45.0 })
        }
        "spawn" => none(Kind::Spawn),
        "trigger" => none(Kind::Trigger { half: Vec3::ONE, event: String::new() }),
        "collider" => match a {
            ["box", rest @ ..] => Ok(Kind::Collider(Shape::Box(v3(&nums(rest, 3, ln, "collider box")?)))),
            ["sphere", rest @ ..] => Ok(Kind::Collider(Shape::Sphere(nums(rest, 1, ln, "collider sphere")?[0]))),
            ["mesh", p] => Ok(Kind::Collider(Shape::Mesh((*p).into()))),
            _ => Err(err(ln, "'collider' espera 'box hx hy hz', 'sphere r' o 'mesh ruta'".into())),
        },
        "custom" => match a {
            [t] => Ok(Kind::Custom { tag: (*t).into() }),
            _ => Err(err(ln, "'custom' espera una etiqueta".into())),
        },
        _ => Err(err(ln, format!("tipo de entidad desconocido '{tag}'"))),
    }
}

fn parse_body(e: &mut Entity, key: &str, rest: &str, a: &[&str], ln: usize) -> Result<(), MapError> {
    match key {
        "parent" => match a {
            [p] => e.parent = Some((*p).into()),
            _ => return Err(err(ln, "'parent' espera un nombre".into())),
        },
        "pos" => e.pos = v3(&nums(a, 3, ln, "pos")?),
        "rot" => {
            let q = nums(a, 4, ln, "rot")?;
            e.rot = Quat::new(q[0], q[1], q[2], q[3]);
        }
        "euler" => {
            let q = nums(a, 3, ln, "euler")?;
            e.rot = Quat::from_euler(q[0].to_radians(), q[1].to_radians(), q[2].to_radians());
        }
        "scale" => {
            e.scale = if a.len() == 1 { Vec3::ONE * nums(a, 1, ln, "scale")?[0] } else { v3(&nums(a, 3, ln, "scale")?) }
        }
        "anim" => {
            if !matches!(e.kind, Kind::Model { .. }) {
                return Err(err(ln, format!("'anim' solo vale en entidades 'model', no en '{}'", e.kind.tag())));
            }
            let usage = || err(ln, "'anim' espera CLIP [velocidad] [loop|once]".into());
            let Some((clip, rest)) = a.split_first() else { return Err(usage()) };
            let (mut speed, mut looped) = (1.0f32, true);
            for x in rest {
                match *x {
                    "loop" => looped = true,
                    "once" => looped = false,
                    n => match n.parse::<f32>() {
                        Ok(v) if v.is_finite() => speed = v,
                        _ => return Err(err(ln, format!("'{n}' no es velocidad ni loop|once en 'anim'"))),
                    },
                }
            }
            e.anim = Some(ModelAnim { clip: (*clip).into(), speed, looped });
        }
        "prop" => {
            let (k, v) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            if k.is_empty() {
                return Err(err(ln, "'prop' espera clave y valor".into()));
            }
            e.props.push((k.into(), v.trim().into()));
        }
        _ => {
            let tag = e.kind.tag().to_string();
            let bad = || err(ln, format!("clave '{key}' no válida para una entidad '{tag}'"));
            match (&mut e.kind, key) {
                (Kind::Light { color, .. }, "color") => *color = v3(&nums(a, 3, ln, "color")?),
                (Kind::Light { intensity, .. }, "intensity") => *intensity = nums(a, 1, ln, "intensity")?[0],
                (Kind::Light { radius, .. }, "radius") => *radius = nums(a, 1, ln, "radius")?[0],
                (Kind::Light { angle, kind: LightKind::Spot, .. }, "angle") => *angle = nums(a, 1, ln, "angle")?[0],
                (Kind::Trigger { half, .. }, "half") => *half = v3(&nums(a, 3, ln, "half")?),
                (Kind::Trigger { event, .. }, "event") => match a {
                    [ev] => *event = (*ev).into(),
                    _ => return Err(err(ln, "'event' espera un nombre".into())),
                },
                _ => return Err(bad()),
            }
        }
    }
    Ok(())
}

impl fmt::Display for World {
    /// Forma canónica `.dmap`.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut s = String::new();
        let _ = writeln!(s, "dmap {FORMAT_VERSION}");
        let _ = writeln!(s, "name {}", self.name);
        if let Some(c) = &self.camera {
            let _ = writeln!(s, "camera {} {} {} {} {} {} {}", c.yaw, c.pitch, c.dist, c.fov, c.target.x, c.target.y, c.target.z);
        }
        s.push_str("sky");
        put3(&mut s, self.env.sky);
        s.push('\n');
        if let Some(g) = &self.env.fog {
            s.push_str("fog");
            put3(&mut s, g.color);
            let _ = write!(s, " {} {}", g.near, g.far);
            if g.density != 0.0 {
                let _ = write!(s, " {}", g.density);
            }
            s.push('\n');
        }
        if let Some(u) = &self.env.sun {
            s.push_str("sun");
            put3(&mut s, u.dir);
            let _ = write!(s, " {}", u.intensity);
            if u.color != Vec3::ONE {
                put3(&mut s, u.color);
            }
            s.push('\n');
        }
        if let Some(a) = &self.env.ambient {
            s.push_str("ambient");
            put3(&mut s, a.sky);
            put3(&mut s, a.ground);
            s.push('\n');
        }
        if let Some(l) = &self.env.look {
            if self.env.look_quality != 0 {
                let _ = writeln!(s, "look {} {} {} {} {}", l[0], l[1], l[2], l[3], self.env.look_quality);
            } else {
                let _ = writeln!(s, "look {} {} {} {}", l[0], l[1], l[2], l[3]);
            }
        }
        for e in &self.entities {
            let _ = write!(s, "\nentity {} {}", e.name, e.kind.tag());
            match &e.kind {
                Kind::Model { path } => {
                    let _ = write!(s, " {path}");
                }
                Kind::Light { kind, .. } => s.push_str(if *kind == LightKind::Point { " point" } else { " spot" }),
                Kind::Collider(Shape::Box(h)) => {
                    s.push_str(" box");
                    put3(&mut s, *h);
                }
                Kind::Collider(Shape::Sphere(r)) => {
                    let _ = write!(s, " sphere {r}");
                }
                Kind::Collider(Shape::Mesh(p)) => {
                    let _ = write!(s, " mesh {p}");
                }
                Kind::Custom { tag } => {
                    let _ = write!(s, " {tag}");
                }
                Kind::Spawn | Kind::Trigger { .. } => {}
            }
            s.push('\n');
            if let Some(p) = &e.parent {
                let _ = writeln!(s, "  parent {p}");
            }
            if e.pos != Vec3::ZERO {
                s.push_str("  pos");
                put3(&mut s, e.pos);
                s.push('\n');
            }
            if e.rot != Quat::IDENTITY {
                let _ = writeln!(s, "  rot {} {} {} {}", e.rot.x, e.rot.y, e.rot.z, e.rot.w);
            }
            if e.scale != Vec3::ONE {
                s.push_str("  scale");
                put3(&mut s, e.scale);
                s.push('\n');
            }
            match &e.kind {
                Kind::Light { kind, color, intensity, radius, angle } => {
                    s.push_str("  color");
                    put3(&mut s, *color);
                    let _ = writeln!(s, "\n  intensity {intensity}\n  radius {radius}");
                    if *kind == LightKind::Spot {
                        let _ = writeln!(s, "  angle {angle}");
                    }
                }
                Kind::Trigger { half, event } => {
                    s.push_str("  half");
                    put3(&mut s, *half);
                    s.push('\n');
                    // un trigger sin evento (p. ej. solo zona de cámara) no escribe la línea: `event` vacío no se reparsea
                    if !event.is_empty() {
                        let _ = writeln!(s, "  event {event}");
                    }
                }
                _ => {}
            }
            if let Some(a) = &e.anim {
                let _ = writeln!(s, "  anim {} {} {}", a.clip, a.speed, if a.looped { "loop" } else { "once" });
            }
            for (k, v) in &e.props {
                let _ = writeln!(s, "  prop {k} {v}");
            }
        }
        f.write_str(&s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "dmap 1
name prueba
camera 0 46 50 42 2 0 -3
sky 0.1 0.2 0.3
fog 0.5 0.6 0.55 70 160 0.01
sun 0.45 0.85 0.35 0.9 1 0.9 0.8
ambient 0.6 0.7 0.8 0.3 0.3 0.2

entity inicio spawn
  pos 1 0 -2

entity casa model game:modelo_a.geom
  pos 3 0 4
  rot 0 0.7071068 0 0.7071068
  scale 2 2 2
  prop material madera vieja

entity lampara light point
  parent casa
  pos 0 2.5 0
  color 1 0.8 0.5
  intensity 3
  radius 8

entity foco light spot
  color 1 1 1
  intensity 2
  radius 20
  angle 30

entity puerta trigger
  half 1 1 0.5
  event abrir_puerta

entity suelo collider box 10 0.5 10
entity esfera collider sphere 2.5
entity malla collider mesh col/simple.glb
entity terreno custom terrain
  prop mitad 46
";

    #[test]
    fn look_con_cuatro_y_cinco_valores() {
        let w = World::parse("dmap 1\nlook 0.3 0.8 1 0.25\n").unwrap();
        assert_eq!((w.env.look, w.env.look_quality), (Some([0.3, 0.8, 1.0, 0.25]), 0));
        let w = World::parse("dmap 1\nname t\nlook 0.3 0.8 1 0.25 31\n").unwrap();
        assert_eq!((w.env.look, w.env.look_quality), (Some([0.3, 0.8, 1.0, 0.25]), 31));
        assert_eq!(World::parse(&w.to_string()).unwrap().env.look_quality, 31);
        assert!(World::parse("dmap 1\nlook 0.3 0.8 1 0.25 31 7\n").is_err());
        assert!(World::parse("dmap 1\nlook 0.3 0.8 1\n").is_err());
    }

    #[test]
    fn roundtrip_exacto() {
        let w = World::parse(SAMPLE).unwrap();
        let s = w.to_string();
        assert_eq!(World::parse(&s).unwrap(), w);
        assert_eq!(World::parse(&s).unwrap().to_string(), s);
        assert_eq!(w.entities.len(), 9);
    }

    #[test]
    fn consultas_y_jerarquia() {
        let w = World::parse(SAMPLE).unwrap();
        assert_eq!(w.by_kind("light").count(), 2);
        assert_eq!(w.children("casa").next().unwrap().name, "lampara");
        assert_eq!(w.entity("casa").unwrap().prop("material"), Some("madera vieja"));
        let p = w.world_matrix("lampara").unwrap().transform_point(Vec3::ZERO);
        assert!((p - Vec3::new(3.0, 5.0, 4.0)).len() < 1e-4, "{p:?}");
    }

    fn fails(src: &str, line: usize, frag: &str) {
        let e = World::parse(src).unwrap_err();
        assert_eq!(e.line, line, "{e}");
        assert!(e.msg.contains(frag), "{e}");
    }

    #[test]
    fn errores_legibles() {
        fails("name x\n", 1, "dmap 1");
        fails("dmap 1\nsky 1 2\n", 2, "3 números");
        fails("dmap 1\nsky 1 2 x\n", 2, "no es un número");
        fails("dmap 1\nbola\n", 2, "desconocida");
        fails("dmap 1\nentity a model\n", 2, "ruta");
        fails("dmap 1\nentity a spawn\n  color 1 1 1\n", 3, "no válida");
        fails("dmap 1\nentity a spawn\nentity a spawn\n", 3, "duplicado");
        fails("dmap 1\nentity a spawn\n  parent z\n", 2, "no existe");
        fails("dmap 1\nentity a spawn\n  parent b\nentity b spawn\n  parent a\n", 2, "ciclo");
        assert_eq!(World::parse("dmap 1\nsky 1 2\n").unwrap_err().to_string(), "línea 2: 'sky' espera 3 números y hay 2");
    }

    #[test]
    fn euler_y_validate() {
        let w = World::parse("dmap 1\nentity a spawn\n  euler 90 0 0\n").unwrap();
        let v = w.entities[0].rot.rotate(Vec3::new(1.0, 0.0, 0.0));
        assert!((v - Vec3::new(0.0, 0.0, -1.0)).len() < 1e-4);
        let mut w = w;
        w.entities[0].scale = Vec3::ZERO;
        assert!(w.validate().is_err());
    }
}

#[cfg(test)]
mod claro_test {
    use super::*;
    #[test]
    fn claro_dmap_es_canonico() {
        let src = include_str!("../examples/maps/claro.dmap");
        let w = World::parse(src).unwrap();
        assert_eq!(w.to_string(), src);
        assert!(w.entities.len() == 45 && w.env.fog.is_some() && w.by_kind("model").count() == 12 && w.by_kind("light").count() == 2);
    }

    #[test]
    fn anim_ida_y_vuelta() {
        let src = "dmap 1\nname a\n\nentity bicho model ../m/bicho.glb\n  pos 1 0 2\n  anim Walk 1.5 once\n  prop collide none\n\nentity otro model x.glb\n  anim 0\n";
        let w = World::parse(src).unwrap();
        assert_eq!(w.entity("bicho").unwrap().anim, Some(ModelAnim { clip: "Walk".into(), speed: 1.5, looped: false }));
        assert_eq!(w.entity("otro").unwrap().anim, Some(ModelAnim { clip: "0".into(), speed: 1.0, looped: true }));
        let again = World::parse(&w.to_string()).unwrap();
        assert_eq!(again, w);
        assert!(w.to_string().contains("  anim Walk 1.5 once\n"));
    }

    #[test]
    fn anim_errores() {
        let bad = |b: &str| World::parse(&format!("dmap 1\nentity e model x.glb\n  anim {b}\n")).is_err();
        assert!(bad(""));
        assert!(bad("Walk rapido"));
        assert!(bad("Walk NaN"));
        assert!(World::parse("dmap 1\nentity l light point\n  anim Walk\n").is_err());
    }
}
