//! Zonas de cámara dentro del `.dmap`, SIN formato nuevo: son propiedades (`prop`) de un trigger y entidades
//! `custom camera` opcionales como posiciones reutilizables. Este módulo solo parsea, valida y da la forma canónica;
//! quien construye la cámara real es la aplicación (este crate no conoce la cámara).
//!
//! ```text
//! entity sala_alta trigger
//!   half 4 2 4
//!   prop camera sala_alta          # nombre de la zona (activa la zona)
//!   prop camera_mode fixed         # fixed (por defecto) | side | iso | third | first | orbit
//!   prop camera_pos 0 6 10         # "x y z" o nombre de una entidad `custom camera`
//!   prop camera_target 0 1 0       # "x y z" o nombre de entidad (sin él, el frente de la entidad cámara)
//!   prop camera_fov 50             # grados (opcional)
//!   prop camera_blend 1.2          # segundos de transición (0 = corte; por defecto 0.8)
//!   prop camera_ortho 8            # alto visible en metros (solo side/iso)
//!   prop camera_priority 2         # entero; con zonas solapadas gana la mayor (empate: la primera del mapa)
//!
//! entity vista_a custom camera     # posición reutilizable: pos/rot de la entidad, mira hacia su -Z
//!   pos 0 6 10
//!   prop fov 50
//! ```
use crate::{Kind, World};

/// Modo de cámara pedido por la zona.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneMode {
    Fixed,
    Side,
    Iso,
    Third,
    First,
    Orbit,
}
impl ZoneMode {
    pub fn parse(s: &str) -> Option<ZoneMode> {
        Some(match s {
            "fixed" | "fixed_zone" | "fija" => ZoneMode::Fixed,
            "side" | "lateral" => ZoneMode::Side,
            "iso" | "isometric" | "isometrica" => ZoneMode::Iso,
            "third" | "third_person" => ZoneMode::Third,
            "first" | "first_person" => ZoneMode::First,
            "orbit" => ZoneMode::Orbit,
            _ => return None,
        })
    }
    /// Nombre canónico.
    pub fn name(self) -> &'static str {
        match self {
            ZoneMode::Fixed => "fixed",
            ZoneMode::Side => "side",
            ZoneMode::Iso => "iso",
            ZoneMode::Third => "third",
            ZoneMode::First => "first",
            ZoneMode::Orbit => "orbit",
        }
    }
}

/// Un punto escrito en el mapa: coordenadas o nombre de entidad.
#[derive(Clone, Debug, PartialEq)]
pub enum PointRef {
    Point([f32; 3]),
    Entity(String),
}
impl PointRef {
    fn parse(s: &str) -> Result<PointRef, String> {
        let t: Vec<&str> = s.split_whitespace().collect();
        match t.len() {
            1 => Ok(PointRef::Entity(t[0].to_string())),
            3 => {
                let v: Result<Vec<f32>, _> = t.iter().map(|x| x.parse::<f32>()).collect();
                match v {
                    Ok(v) if v.iter().all(|x| x.is_finite()) => Ok(PointRef::Point([v[0], v[1], v[2]])),
                    _ => Err(format!("'{s}' no son tres números finitos")),
                }
            }
            _ => Err(format!("'{s}': se esperaba 'x y z' o el nombre de una entidad")),
        }
    }
    fn text(&self) -> String {
        match self {
            PointRef::Point(p) => format!("{} {} {}", p[0], p[1], p[2]),
            PointRef::Entity(n) => n.clone(),
        }
    }
}

/// Zona de cámara declarada en un trigger.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraZoneDef {
    /// Entidad trigger que delimita la zona.
    pub trigger: String,
    /// Nombre de la zona (valor de `prop camera`); `camera_zone NOMBRE` la usa desde los eventos.
    pub name: String,
    pub mode: ZoneMode,
    pub pos: Option<PointRef>,
    pub target: Option<PointRef>,
    /// Grados.
    pub fov_deg: Option<f32>,
    pub blend: f32,
    pub ortho: Option<f32>,
    pub priority: i32,
}
/// Transición por defecto de una zona (s).
pub const DEFAULT_BLEND: f32 = 0.8;

/// Datos ya resueltos de una zona (entidades sustituidas por posiciones de mundo).
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedZone {
    pub pos: Option<[f32; 3]>,
    pub target: Option<[f32; 3]>,
    pub fov_deg: Option<f32>,
}

/// Posición reutilizable: entidad `custom camera`.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraPoint {
    pub name: String,
    pub pos: [f32; 3],
    /// Un punto 5 m por delante (hacia -Z local de la entidad).
    pub target: [f32; 3],
    pub fov_deg: Option<f32>,
}

/// Entidades `custom camera` del mapa con su transformación de mundo.
pub fn camera_points(w: &World) -> Vec<CameraPoint> {
    let mut v = Vec::new();
    for e in &w.entities {
        if !matches!(&e.kind, Kind::Custom { tag } if tag == "camera") {
            continue;
        }
        let Some(m) = w.world_matrix(&e.name) else { continue };
        let pos = [m.0[12], m.0[13], m.0[14]];
        let f = crate::math::Vec3::new(-m.0[8], -m.0[9], -m.0[10]).normalize();
        let f = if f == crate::math::Vec3::ZERO { crate::math::Vec3::new(0.0, 0.0, -1.0) } else { f };
        v.push(CameraPoint {
            name: e.name.clone(),
            pos,
            target: [pos[0] + f.x * 5.0, pos[1] + f.y * 5.0, pos[2] + f.z * 5.0],
            fov_deg: e.prop_f32("fov"),
        });
    }
    v
}

impl CameraZoneDef {
    /// Propiedades en forma canónica (orden fijo; omite las que valen lo de por defecto salvo `camera`).
    pub fn props(&self) -> Vec<(String, String)> {
        let mut p = vec![("camera".to_string(), self.name.clone())];
        if self.mode != ZoneMode::Fixed {
            p.push(("camera_mode".into(), self.mode.name().into()));
        }
        if let Some(x) = &self.pos {
            p.push(("camera_pos".into(), x.text()));
        }
        if let Some(x) = &self.target {
            p.push(("camera_target".into(), x.text()));
        }
        if let Some(f) = self.fov_deg {
            p.push(("camera_fov".into(), f.to_string()));
        }
        if self.blend != DEFAULT_BLEND {
            p.push(("camera_blend".into(), self.blend.to_string()));
        }
        if let Some(o) = self.ortho {
            p.push(("camera_ortho".into(), o.to_string()));
        }
        if self.priority != 0 {
            p.push(("camera_priority".into(), self.priority.to_string()));
        }
        p
    }

    /// Resuelve entidades a posiciones. Error si una entidad nombrada no existe o no tiene transformación.
    pub fn resolve(&self, w: &World) -> Result<ResolvedZone, String> {
        let pts = camera_points(w);
        let find = |n: &str| pts.iter().find(|p| p.name == n);
        let point_of = |n: &str| -> Result<[f32; 3], String> {
            if let Some(c) = find(n) {
                return Ok(c.pos);
            }
            let m = w.world_matrix(n).ok_or_else(|| format!("la entidad '{n}' no existe"))?;
            Ok([m.0[12], m.0[13], m.0[14]])
        };
        let mut fov = self.fov_deg;
        let pos = match &self.pos {
            Some(PointRef::Point(p)) => Some(*p),
            Some(PointRef::Entity(n)) => {
                if fov.is_none() {
                    fov = find(n).and_then(|c| c.fov_deg);
                }
                Some(point_of(n)?)
            }
            None => None,
        };
        let target = match &self.target {
            Some(PointRef::Point(p)) => Some(*p),
            Some(PointRef::Entity(n)) => Some(point_of(n)?),
            // sin objetivo, si la posición es una entidad `camera`, se mira por donde ella mira
            None => match &self.pos {
                Some(PointRef::Entity(n)) => find(n).map(|c| c.target),
                _ => None,
            },
        };
        Ok(ResolvedZone { pos, target, fov_deg: fov })
    }
}

fn num(s: &str, what: &str) -> Result<f32, String> {
    s.trim().parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{what}: '{s}' no es un número"))
}

fn parse_one(w: &World, e: &crate::Entity, name: &str) -> Result<CameraZoneDef, String> {
    if name.is_empty() || name.contains(char::is_whitespace) {
        return Err("el nombre de zona (prop camera) no puede estar vacío ni tener espacios".into());
    }
    let mode = match e.prop("camera_mode") {
        Some(m) => ZoneMode::parse(m.trim()).ok_or_else(|| format!("camera_mode '{m}' desconocido (fixed|side|iso|third|first|orbit)"))?,
        None => ZoneMode::Fixed,
    };
    let pos = e.prop("camera_pos").map(PointRef::parse).transpose().map_err(|x| format!("camera_pos: {x}"))?;
    let target = e.prop("camera_target").map(PointRef::parse).transpose().map_err(|x| format!("camera_target: {x}"))?;
    let fov_deg = match e.prop("camera_fov") {
        Some(s) => {
            let f = num(s, "camera_fov")?;
            if !(1.0..=170.0).contains(&f) {
                return Err(format!("camera_fov {f} fuera de 1..170 grados"));
            }
            Some(f)
        }
        None => None,
    };
    let blend = match e.prop("camera_blend") {
        Some(s) => {
            let b = num(s, "camera_blend")?;
            if b < 0.0 {
                return Err("camera_blend negativo".into());
            }
            b
        }
        None => DEFAULT_BLEND,
    };
    let ortho = match e.prop("camera_ortho") {
        Some(s) => {
            let o = num(s, "camera_ortho")?;
            if o <= 0.0 {
                return Err("camera_ortho debe ser > 0".into());
            }
            Some(o)
        }
        None => None,
    };
    let priority = match e.prop("camera_priority") {
        Some(s) => s.trim().parse::<i32>().map_err(|_| format!("camera_priority: '{s}' no es un entero"))?,
        None => 0,
    };
    if mode == ZoneMode::Fixed && pos.is_none() {
        return Err("una zona fixed necesita camera_pos".into());
    }
    let d = CameraZoneDef { trigger: e.name.clone(), name: name.to_string(), mode, pos, target, fov_deg, blend, ortho, priority };
    d.resolve(w)?;
    Ok(d)
}

/// Zonas de cámara de un mapa (triggers con `prop camera`). Los triggers inválidos se omiten con un aviso.
pub fn camera_zones(w: &World) -> (Vec<CameraZoneDef>, Vec<String>) {
    let (mut zones, mut warns): (Vec<CameraZoneDef>, Vec<String>) = (Vec::new(), Vec::new());
    for e in &w.entities {
        if !matches!(e.kind, Kind::Trigger { .. }) {
            continue;
        }
        let Some(name) = e.prop("camera") else { continue };
        match parse_one(w, e, name.trim()) {
            Ok(z) if zones.iter().any(|o| o.name == z.name) => warns.push(format!("zona de cámara '{}' repetida en '{}': se ignora", z.name, e.name)),
            Ok(z) => zones.push(z),
            Err(m) => warns.push(format!("zona de cámara en '{}': {m}", e.name)),
        }
    }
    (zones, warns)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAPA: &str = "dmap 1
name t
entity vista custom camera
  pos 0 6 10
  prop fov 50
entity z1 trigger
  half 4 2 4
  prop camera sala
  prop camera_pos vista
  prop camera_target 0 1 0
  prop camera_blend 1.5
  prop camera_priority 2
entity z2 trigger
  pos 20 0 0
  half 4 2 4
  prop camera lado
  prop camera_mode side
  prop camera_ortho 7
entity z3 trigger
  half 1 1 1
  prop camera mala
  prop camera_mode volar
entity z4 trigger
  half 1 1 1
  prop camera sin_pos
entity z5 trigger
  half 1 1 1
  prop camera sala
  prop camera_pos 1 2 3
entity z6 trigger
  half 1 1 1
  prop camera fantasma
  prop camera_pos nadie
";

    #[test]
    fn parsea_valida_y_avisa() {
        let w = World::parse(MAPA).unwrap();
        let (z, warns) = camera_zones(&w);
        assert_eq!(z.len(), 2, "{warns:?}");
        assert_eq!((z[0].name.as_str(), z[0].mode, z[0].priority, z[0].blend), ("sala", ZoneMode::Fixed, 2, 1.5));
        assert_eq!((z[1].mode, z[1].ortho), (ZoneMode::Side, Some(7.0)));
        assert_eq!(warns.len(), 4, "{warns:?}");
        assert!(warns.iter().any(|m| m.contains("volar")));
        assert!(warns.iter().any(|m| m.contains("necesita camera_pos")));
        assert!(warns.iter().any(|m| m.contains("repetida")));
        assert!(warns.iter().any(|m| m.contains("'nadie' no existe")));
    }

    #[test]
    fn entidad_camera_da_posicion_fov_y_frente() {
        let w = World::parse(MAPA).unwrap();
        let (z, _) = camera_zones(&w);
        let r = z[0].resolve(&w).unwrap();
        assert_eq!(r.pos, Some([0.0, 6.0, 10.0]));
        assert_eq!(r.fov_deg, Some(50.0));
        assert_eq!(r.target, Some([0.0, 1.0, 0.0]));
        // sin camera_target: mira por -Z de la entidad
        let w2 = World::parse(&MAPA.replace("  prop camera_target 0 1 0\n", "")).unwrap();
        let r2 = camera_zones(&w2).0[0].resolve(&w2).unwrap();
        let t = r2.target.unwrap();
        assert!((t[0]).abs() < 1e-5 && (t[1] - 6.0).abs() < 1e-5 && (t[2] - 5.0).abs() < 1e-5, "{t:?}");
    }

    #[test]
    fn forma_canonica_ida_y_vuelta() {
        let w = World::parse(MAPA).unwrap();
        let (z, _) = camera_zones(&w);
        for d in &z {
            // reescribe las props de la entidad con la forma canónica y reparsea
            let mut w2 = w.clone();
            let e = w2.entities.iter_mut().find(|e| e.name == d.trigger).unwrap();
            e.props = d.props();
            let s = w2.to_string();
            let w3 = World::parse(&s).unwrap();
            let (z3, warn) = camera_zones(&w3);
            assert_eq!(warn.len(), 4);
            assert_eq!(z3.iter().find(|x| x.trigger == d.trigger), Some(d), "{s}");
        }
        // idempotente: lo canónico se mantiene
        let d = &z[0];
        assert_eq!(d.props()[0], ("camera".to_string(), "sala".to_string()));
    }
}
