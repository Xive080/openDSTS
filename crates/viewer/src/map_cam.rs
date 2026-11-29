//! Zonas de cámara de un `.dmap` para el visor de mapas: lectura de props, pose, dibujo y validación (sin GPU).
//!
//! Formato (props crudas de la entidad; si `world` lo tipa más adelante basta con cambiar [`Zone::from_entity`]):
//! * `prop camera NOMBRE`: marca la entidad como zona de cámara (vale cualquier `camera_*` aunque falte esta).
//! * `prop camera_mode MODO`: `third_person`, `first_person`, `fixed_zone` (alias `fixed`), `rail`, `side`,
//!   `isometric` (alias `iso`), `orbit`, `path`. Sin él `world::camera_zone` asume `fixed`; aquí se avisa y se previsualiza como fija.
//! * `prop camera_pos X Y Z` y `camera_target X Y Z` (o el nombre de una entidad): en coordenadas de MUNDO
//!   (fija/raíl: posición y punto mirado; órbita: `camera_target` es el centro). `camera_fov` en grados, `camera_blend` en segundos (transición al entrar,
//!   0,8 por defecto), `camera_ortho` alto visible en metros (lateral/isométrica), `camera_priority` entero (0).
//! * El volumen de la zona es la caja del `trigger`; en otras entidades solo cuenta su posición.
//!
//! Cada zona se evalúa creando su modo de `camera`, con un objetivo quieto en el suelo del centro de la caja
//! ([`Zone::pose`]). De esa pose salen el tronco de visión ([`frustum_lines`]) y las comprobaciones de [`check`]:
//! sin modo, modo desconocido, props mal escritas, solape con la misma prioridad y cámara dentro de una pared.
//! Límite: «dentro de una pared» solo detecta muros de menos de 1,2 m de grosor (rayos opuestos de 0,6 m).

use super::check::{Issue, Sev};
use engine_camera::{CameraCollider, CameraCtx, CameraMode, CameraPose, FixedZone, Isometric, Orbit, RailCamera, Side, SideProjection, ThirdPerson};
use collide::{Ray, TriSource};
use glam::{Mat4, Quat, Vec3};
use world::{Entity, Kind};

/// Transición por defecto (s) cuando la zona no trae `camera_blend`.
pub const DEFAULT_BLEND: f32 = 0.8;
/// Alcance (m) de los rayos opuestos que detectan una cámara dentro de un muro.
const WALL_REACH: f32 = 0.6;

/// Nombre canónico de un modo (acepta alias, mayúsculas y guiones). `None` si no existe.
pub fn canonical_mode(raw: &str) -> Option<&'static str> {
    let k = raw.trim().to_lowercase().replace(['-', ' '], "_");
    Some(match k.as_str() {
        "third_person" | "third" | "thirdperson" => "third_person",
        "first_person" | "first" | "firstperson" => "first_person",
        "fixed_zone" | "fixed" | "fixedzone" | "fija" => "fixed_zone",
        "rail" | "rail_camera" => "rail",
        "side" | "lateral" | "side_scroller" => "side",
        "isometric" | "iso" | "isometrica" | "tactical" => "isometric",
        "orbit" | "orbital" => "orbit",
        "path" => "path",
        _ => return None,
    })
}

/// `x y z` (o con comas) o el nombre de una entidad (p. ej. una `custom camera`), que `resolve` traduce a su posición.
fn parse_point(s: &str, resolve: &dyn Fn(&str) -> Option<Vec3>) -> Option<Vec3> {
    let t: Vec<&str> = s.split(|c: char| c.is_whitespace() || c == ',').filter(|x| !x.is_empty()).collect();
    match t.len() {
        1 => resolve(t[0]),
        3 => {
            let v: Vec<f32> = t.iter().map(|x| x.parse().ok()).collect::<Option<_>>()?;
            v.iter().all(|x| x.is_finite()).then(|| Vec3::new(v[0], v[1], v[2]))
        }
        _ => None,
    }
}

/// Una zona de cámara leída de las props de una entidad.
#[derive(Debug, Clone)]
pub struct Zone {
    pub name: String,
    pub entity: String,
    /// Modo canónico (`None` = falta o es desconocido; ver `mode_raw`).
    pub mode: Option<&'static str>,
    pub mode_raw: Option<String>,
    pub pos: Option<Vec3>,
    pub target: Option<Vec3>,
    /// Grados.
    pub fov: Option<f32>,
    pub blend: f32,
    pub ortho: Option<f32>,
    pub priority: i32,
    /// Centro del volumen (mundo) y, si es un trigger, sus semiejes y rotación.
    pub center: Vec3,
    pub half: Option<Vec3>,
    pub rot: Quat,
    /// Props mal escritas (se avisan en la validación).
    pub bad: Vec<String>,
}

impl Zone {
    /// `Some` si la entidad declara una zona de cámara. `x` es su matriz de mundo.
    pub fn from_entity(e: &Entity, x: &Mat4, resolve: &dyn Fn(&str) -> Option<Vec3>) -> Option<Zone> {
        if !e.props.iter().any(|(k, _)| k == "camera" || k.starts_with("camera_")) {
            return None;
        }
        let (s, rot, center) = x.to_scale_rotation_translation();
        let half = match &e.kind {
            Kind::Trigger { half, .. } => Some(Vec3::new(half.x, half.y, half.z) * s),
            _ => None,
        };
        let mut z = Zone {
            name: e.prop("camera").map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&e.name).to_string(),
            entity: e.name.clone(),
            mode: None,
            mode_raw: None,
            pos: None,
            target: None,
            fov: None,
            blend: DEFAULT_BLEND,
            ortho: None,
            priority: 0,
            center,
            half,
            rot: if half.is_some() { rot } else { Quat::IDENTITY },
            bad: Vec::new(),
        };
        if let Some(m) = e.prop("camera_mode") {
            z.mode_raw = Some(m.trim().to_string());
            z.mode = canonical_mode(m);
        }
        for (key, slot) in [("camera_pos", 0), ("camera_target", 1)] {
            if let Some(v) = e.prop(key) {
                match parse_point(v, resolve) {
                    Some(p) => {
                        if slot == 0 {
                            z.pos = Some(p)
                        } else {
                            z.target = Some(p)
                        }
                    }
                    None => z.bad.push(format!("{key} `{v}` no es `x y z` ni una entidad")),
                }
            }
        }
        let mut num = |key: &str| -> Option<f32> {
            let v = e.prop(key)?;
            match v.trim().parse::<f32>() {
                Ok(n) if n.is_finite() => Some(n),
                _ => {
                    z.bad.push(format!("{key} `{v}` no es un numero"));
                    None
                }
            }
        };
        let (fov, blend, ortho) = (num("camera_fov"), num("camera_blend"), num("camera_ortho"));
        z.fov = fov;
        z.ortho = ortho;
        if let Some(b) = blend {
            z.blend = b.max(0.0);
        }
        if let Some(v) = e.prop("camera_priority") {
            match v.trim().parse::<i32>() {
                Ok(p) => z.priority = p,
                Err(_) => z.bad.push(format!("camera_priority `{v}` no es un entero")),
            }
        }
        Some(z)
    }

    /// Pies del objetivo simulado: suelo del centro de la caja (o la posición de la entidad).
    pub fn feet(&self) -> Vec3 {
        self.center - Vec3::Y * self.half.map_or(0.0, |h| h.y)
    }

    /// Modo que se usa de verdad: el escrito, o `fixed_zone` si falta `camera_mode` (como asume `world`). `None` si es desconocido.
    pub fn effective_mode(&self) -> Option<&'static str> {
        match (&self.mode, &self.mode_raw) {
            (Some(m), _) => Some(m),
            (None, None) => Some("fixed_zone"),
            _ => None,
        }
    }

    /// Crea el modo configurado con las props (`None` sin modo válido).
    pub fn build_mode(&self) -> Option<Box<dyn CameraMode>> {
        let mut m = engine_camera::modes::builtin(self.effective_mode()?)?;
        let fov = self.fov.filter(|f| (1.0..170.0).contains(f)).map(f32::to_radians);
        let c = self.center + Vec3::Y * 1.0;
        let any = m.as_any_mut();
        if let Some(f) = any.downcast_mut::<FixedZone>() {
            f.position = self.pos.unwrap_or(c + Vec3::new(0.0, 2.0, 6.0));
            f.target = self.target.unwrap_or(c);
            f.fov_y = fov.unwrap_or(f.fov_y);
        } else if let Some(r) = any.downcast_mut::<RailCamera>() {
            r.points = match (self.pos, self.target) {
                (Some(a), Some(b)) => vec![a, b],
                _ => vec![c + Vec3::new(-3.0, 2.0, 6.0), c + Vec3::new(3.0, 2.0, 6.0)],
            };
            r.fov_y = fov.unwrap_or(r.fov_y);
        } else if let Some(s) = any.downcast_mut::<Side>() {
            s.plane_point = c;
            s.projection = match (self.ortho, fov) {
                (Some(h), _) if h > 0.0 => SideProjection::Orthographic { height: h },
                (_, Some(f)) => SideProjection::Perspective { fov_y: f },
                _ => s.projection,
            };
        } else if let Some(i) = any.downcast_mut::<Isometric>() {
            if let Some(h) = self.ortho.filter(|h| *h > 0.0) {
                i.ortho_height = Some(h);
            } else if let Some(f) = fov {
                i.ortho_height = None;
                i.fov_y = f;
            }
        } else if let Some(o) = any.downcast_mut::<Orbit>() {
            o.center = self.target.unwrap_or(c);
            o.fov_y = fov.unwrap_or(o.fov_y);
            if let Some(p) = self.pos {
                let d = p - o.center;
                if d.length() > 0.1 {
                    o.distance = d.length();
                    o.yaw = (-d.x).atan2(-d.z) + std::f32::consts::PI;
                    o.pitch = -(d.y / d.length()).clamp(-1.0, 1.0).asin();
                }
            }
        } else if let Some(t) = any.downcast_mut::<ThirdPerson>() {
            t.fov_y = fov.unwrap_or(t.fov_y);
        } else if let Some(p) = any.downcast_mut::<engine_camera::FirstPerson>() {
            p.fov_y = fov.unwrap_or(p.fov_y);
        }
        Some(m)
    }

    /// Pose estable del modo con el objetivo quieto en [`Zone::feet`]. `None` sin modo o con pose no finita.
    pub fn pose(&self, col: &dyn CameraCollider) -> Option<CameraPose> {
        let mut m = self.build_mode()?;
        let ctx = CameraCtx::at(self.feet(), col);
        m.snap(&ctx);
        let p = m.update(&ctx, 0.0);
        p.is_finite().then_some(p)
    }

    /// ¿Está `p` dentro de la caja del trigger? (`false` si la zona no tiene caja).
    pub fn contains(&self, p: Vec3) -> bool {
        self.half.is_some_and(|h| {
            let l = self.rot.inverse() * (p - self.center);
            l.x.abs() <= h.x && l.y.abs() <= h.y && l.z.abs() <= h.z
        })
    }

    /// Las 12 aristas de la caja (vacío sin caja).
    pub fn box_edges(&self) -> Vec<(Vec3, Vec3)> {
        let Some(h) = self.half else { return Vec::new() };
        let c: Vec<Vec3> = (0..8).map(|i| self.center + self.rot * Vec3::new(if i & 1 == 0 { -h.x } else { h.x }, if i & 2 == 0 { -h.y } else { h.y }, if i & 4 == 0 { -h.z } else { h.z })).collect();
        [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)].iter().map(|&(a, b)| (c[a], c[b])).collect()
    }

    /// Una línea de texto con las propiedades (para el panel y el informe).
    pub fn summary(&self) -> String {
        let f = |v: Option<Vec3>| v.map_or("-".to_string(), |v| format!("{:.1} {:.1} {:.1}", v.x, v.y, v.z));
        format!(
            "{} (entidad {}) modo={} prio={} blend={:.2}s fov={} ortho={} pos={} target={}",
            self.name,
            self.entity,
            self.mode.map(str::to_string).or_else(|| self.mode_raw.as_ref().map(|r| format!("{r}?"))).unwrap_or_else(|| "(sin modo)".into()),
            self.priority,
            self.blend,
            self.fov.map_or("-".to_string(), |v| format!("{v:.0}")),
            self.ortho.map_or("-".to_string(), |v| format!("{v:.1}")),
            f(self.pos),
            f(self.target),
        )
    }
}

/// Tronco de visión como líneas: pirámide (o caja si es ortográfica) hasta `depth` metros, con un plano cercano pequeño.
pub fn frustum_lines(p: &CameraPose, aspect: f32, depth: f32) -> Vec<(Vec3, Vec3)> {
    let q = p.rotation();
    let (f, r, u) = (q * -Vec3::Z, q * Vec3::X, q * Vec3::Y);
    let d = depth.min(p.far).max(p.near * 2.0);
    let rect = |dist: f32, hh: f32| -> [Vec3; 4] {
        let hw = hh * aspect;
        let c = p.eye + f * dist;
        [c - r * hw - u * hh, c + r * hw - u * hh, c + r * hw + u * hh, c - r * hw + u * hh]
    };
    let (near_r, far_r, apex) = match p.ortho_height {
        Some(h) => (rect(0.0, h * 0.5), rect(d, h * 0.5), false),
        None => {
            let t = (p.fov_y * 0.5).tan();
            (rect(d * 0.12, d * 0.12 * t), rect(d, d * t), true)
        }
    };
    let mut out = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        out.push((near_r[i], near_r[j]));
        out.push((far_r[i], far_r[j]));
        out.push((if apex { p.eye } else { near_r[i] }, far_r[i]));
    }
    if apex {
        for c in near_r {
            out.push((p.eye, c));
        }
    }
    out
}

/// Adaptador de `TriSource` (colisión del mapa) a `CameraCollider`.
pub struct MapCollider<'a>(pub &'a dyn TriSource);
impl CameraCollider for MapCollider<'_> {
    fn raycast(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<f32> {
        let d = dir.normalize_or_zero();
        if d == Vec3::ZERO {
            return None;
        }
        let v = |a: Vec3| world::math::Vec3::new(a.x, a.y, a.z);
        self.0.raycast(&Ray { origin: v(origin), dir: v(d) }, max).map(|h| h.t)
    }
}

/// Solape de dos cajas orientadas (teorema del eje separador, 15 ejes).
pub fn boxes_overlap(a: &Zone, b: &Zone) -> bool {
    let (Some(ha), Some(hb)) = (a.half, b.half) else { return false };
    let ra = [a.rot * Vec3::X, a.rot * Vec3::Y, a.rot * Vec3::Z];
    let rb = [b.rot * Vec3::X, b.rot * Vec3::Y, b.rot * Vec3::Z];
    let (ea, eb) = (ha.to_array(), hb.to_array());
    let t = b.center - a.center;
    let mut axes: Vec<Vec3> = ra.iter().chain(rb.iter()).copied().collect();
    for x in ra {
        for y in rb {
            axes.push(x.cross(y));
        }
    }
    for ax in axes {
        if ax.length_squared() < 1e-8 {
            continue;
        }
        let ax = ax.normalize();
        let pa: f32 = (0..3).map(|i| ea[i] * ra[i].dot(ax).abs()).sum();
        let pb: f32 = (0..3).map(|i| eb[i] * rb[i].dot(ax).abs()).sum();
        if t.dot(ax).abs() > pa + pb {
            return false;
        }
    }
    true
}

/// Valida las zonas. `col` = colisión del mapa (sin ella se omiten las comprobaciones de pared).
pub fn check(zones: &[Zone], col: Option<&dyn TriSource>) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut add = |sev: Sev, z: &Zone, msg: String| out.push(Issue { sev, entity: Some(z.entity.clone()), msg });
    for z in zones {
        match (&z.mode, &z.mode_raw) {
            (None, None) => add(Sev::Warn, z, format!("zona de camara `{}` sin camera_mode (se asume fixed; conviene escribirlo)", z.name)),
            (None, Some(r)) => add(Sev::Error, z, format!("zona de camara `{}`: camera_mode `{r}` desconocido", z.name)),
            _ => {}
        }
        for b in &z.bad {
            add(Sev::Warn, z, format!("zona de camara `{}`: {b}", z.name));
        }
        if let Some(f) = z.fov.filter(|f| !(1.0..170.0).contains(f)) {
            add(Sev::Warn, z, format!("zona de camara `{}`: camera_fov {f} fuera de 1..170 grados (se ignora)", z.name));
        }
        if matches!(z.effective_mode(), Some("fixed_zone" | "rail")) && z.pos.is_none() {
            add(Sev::Warn, z, format!("zona de camara `{}`: el modo {} necesita camera_pos", z.name, z.effective_mode().unwrap_or("")));
        }
        if z.effective_mode() == Some("rail") && z.target.is_none() && z.pos.is_some() {
            add(Sev::Warn, z, format!("zona de camara `{}`: el raíl necesita camera_pos y camera_target (dos puntos)", z.name));
        }
        if z.half.is_none() {
            add(Sev::Info, z, format!("zona de camara `{}` sin caja (no es trigger): no se puede entrar en ella andando", z.name));
        }
    }
    for (i, a) in zones.iter().enumerate() {
        for b in &zones[i + 1..] {
            if a.entity != b.entity && a.priority == b.priority && boxes_overlap(a, b) {
                let sev = Sev::Warn;
                out.push(Issue { sev, entity: Some(a.entity.clone()), msg: format!("zona `{}` solapa con `{}` y ambas tienen prioridad {}: el motor se queda con la primera del mapa, conviene desempatar", a.name, b.name, a.priority) });
            }
        }
    }
    if let Some(col) = col {
        let mc = MapCollider(col);
        for z in zones {
            let Some(p) = z.pose(&mc) else { continue };
            let enclosed = [Vec3::X, Vec3::Y, Vec3::Z].iter().any(|ax| mc.raycast(p.eye, *ax, WALL_REACH).is_some() && mc.raycast(p.eye, -*ax, WALL_REACH).is_some());
            if enclosed {
                out.push(Issue { sev: Sev::Error, entity: Some(z.entity.clone()), msg: format!("camara de la zona `{}` dentro de una pared (rayos opuestos a menos de {WALL_REACH} m) en {:.1} {:.1} {:.1}", z.name, p.eye.x, p.eye.y, p.eye.z) });
                continue;
            }
            let to = p.target - p.eye;
            let dist = to.length();
            if dist > 0.5 {
                if let Some(t) = mc.raycast(p.eye, to / dist, dist) {
                    if t < p.near.max(0.3) {
                        out.push(Issue { sev: Sev::Warn, entity: Some(z.entity.clone()), msg: format!("camara de la zona `{}` pegada a una pared ({t:.2} m hasta la primera superficie hacia su objetivo)", z.name) });
                    }
                }
            }
        }
    }
    out
}

/// Sección del informe `--report` con las zonas y sus propiedades. Los avisos van en las secciones normales.
pub fn report_section(zones: &[Zone]) -> String {
    let mut t = format!("Zonas de camara: {}\n", zones.len());
    for z in zones {
        t += &format!("  {}\n", z.summary());
        if let Some(h) = z.half {
            t += &format!("    caja centro {:.1} {:.1} {:.1} mitad {:.1} {:.1} {:.1}\n", z.center.x, z.center.y, z.center.z, h.x, h.y, h.z);
        }
    }
    if zones.is_empty() {
        t += "  (ninguna)\n";
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_camera::NoCollider;
    use world::World;

    const MAPA: &str = "dmap 1\nname t\n\nentity za trigger\n  pos 0 1 0\n  half 2 1 2\n  event e\n  prop camera pasillo\n  prop camera_mode fixed\n  prop camera_pos 0 3 8\n  prop camera_target 0 1 0\n  prop camera_fov 50\n  prop camera_blend 1.5\n  prop camera_priority 2\n\nentity zb trigger\n  pos 3 1 0\n  half 2 1 2\n  event e\n  prop camera lateral_b\n  prop camera_mode side\n  prop camera_ortho 9\n  prop camera_priority 2\n\nentity zc custom cam\n  pos 20 0 0\n  prop camera sola\n";

    fn zonas(src: &str) -> Vec<Zone> {
        let w = World::parse(src).unwrap();
        w.entities.iter().filter_map(|e| Zone::from_entity(e, &Mat4::from_cols_array(&w.world_matrix(&e.name).unwrap().0), &|n| w.entities.iter().find(|x| x.name == n).map(|x| Vec3::new(x.pos.x, x.pos.y, x.pos.z)))).collect()
    }

    #[test]
    fn lee_las_props_y_los_alias() {
        let z = zonas(MAPA);
        assert_eq!(z.len(), 3);
        assert_eq!((z[0].name.as_str(), z[0].mode, z[0].priority, z[0].blend, z[0].fov), ("pasillo", Some("fixed_zone"), 2, 1.5, Some(50.0)));
        assert_eq!(z[0].pos, Some(Vec3::new(0.0, 3.0, 8.0)));
        assert_eq!((z[1].mode, z[1].ortho), (Some("side"), Some(9.0)));
        assert!(z[2].mode.is_none() && z[2].effective_mode() == Some("fixed_zone") && z[2].half.is_none() && z[2].blend == DEFAULT_BLEND);
        assert_eq!(canonical_mode("Third-Person"), Some("third_person"));
        assert_eq!(canonical_mode("zzz"), None);
    }

    #[test]
    fn la_pose_sale_del_modo_y_respeta_pos_y_fov() {
        let z = zonas(MAPA);
        let p = z[0].pose(&NoCollider).unwrap();
        assert!((p.eye - Vec3::new(0.0, 3.0, 8.0)).length() < 1e-3);
        assert!((p.fov_y.to_degrees() - 50.0).abs() < 1e-3);
        let l = z[1].pose(&NoCollider).unwrap();
        assert_eq!(l.ortho_height, Some(9.0));
        assert!(z[2].pose(&NoCollider).is_some(), "sin modo se previsualiza como fija");
        let mut malo = z[2].clone();
        malo.mode_raw = Some("zzz".into());
        assert!(malo.pose(&NoCollider).is_none(), "modo desconocido: sin pose");
    }

    #[test]
    fn todos_los_modos_dan_una_pose_finita() {
        for m in ["third_person", "first_person", "fixed_zone", "rail", "side", "isometric", "orbit", "path"] {
            let src = format!("dmap 1\nname t\n\nentity z trigger\n  pos 1 1 1\n  half 1 1 1\n  event e\n  prop camera_mode {m}\n");
            let z = &zonas(&src)[0];
            let p = z.pose(&NoCollider);
            assert!(m == "path" || p.is_some_and(|p| p.is_finite()), "{m}: {p:?}");
        }
    }

    #[test]
    fn el_tronco_es_una_piramide_o_una_caja() {
        let z = zonas(MAPA);
        let p = z[0].pose(&NoCollider).unwrap();
        let l = frustum_lines(&p, 16.0 / 9.0, 5.0);
        assert_eq!(l.len(), 16);
        // todas las puntas lejanas quedan a 5 m del ojo por el eje
        let far_pts: Vec<Vec3> = l.iter().map(|x| x.1).filter(|q| (*q - p.eye).dot(p.forward()) > 4.9).collect();
        assert!(far_pts.len() >= 4);
        let o = frustum_lines(&z[1].pose(&NoCollider).unwrap(), 1.0, 5.0);
        assert_eq!(o.len(), 12, "ortografica: sin vertice");
    }

    #[test]
    fn solape_de_cajas_con_giro() {
        let z = zonas(MAPA);
        assert!(boxes_overlap(&z[0], &z[1]), "se tocan 1 m");
        let mut b = z[1].clone();
        b.center.x = 10.0;
        assert!(!boxes_overlap(&z[0], &b));
        b.center = Vec3::new(2.6, 1.0, 2.6);
        b.rot = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4);
        b.half = Some(Vec3::new(1.0, 1.0, 1.0));
        assert!(boxes_overlap(&z[0], &b));
        b.center = Vec3::new(4.2, 1.0, 4.2);
        assert!(!boxes_overlap(&z[0], &b), "la esquina girada no alcanza");
    }

    #[test]
    fn validacion_sin_modo_solape_y_props_malas() {
        let mut src = MAPA.to_string();
        src += "\nentity zd trigger\n  pos 50 1 0\n  half 1 1 1\n  event e\n  prop camera_mode volador\n  prop camera_fov mucho\n  prop camera_pos 1 2\n";
        let z = zonas(&src);
        let i = check(&z, None);
        let has = |s: &str| i.iter().any(|x| x.msg.contains(s));
        assert!(has("sin camera_mode"), "{i:?}");
        assert!(has("desconocido") && has("camera_fov `mucho`") && has("camera_pos `1 2`"), "{i:?}");
        assert!(has("solapa con") && has("prioridad 2"), "{i:?}");
        assert!(i.iter().any(|x| x.sev == Sev::Error && x.msg.contains("volador")));
        // otra prioridad: ya no avisa
        let mut z2 = z.clone();
        z2[1].priority = 3;
        assert!(!check(&z2, None).iter().any(|x| x.msg.contains("solapa")));
    }

    struct Muro;
    impl TriSource for Muro {
        fn tris_in(&self, _: &collide::Aabb, _: &mut Vec<[world::math::Vec3; 3]>) {}
        fn raycast(&self, r: &Ray, max: f32) -> Option<collide::Hit> {
            // losa gruesa 0,5 m en el plano x in [-0,25, 0,25]
            let t = if r.dir.x.abs() > 1e-6 { (0.25 * r.dir.x.signum() - r.origin.x) / r.dir.x } else { return None };
            (t >= 0.0 && t <= max).then(|| collide::Hit { t, point: r.at(t), normal: world::math::Vec3::new(1.0, 0.0, 0.0), tri: 0 })
        }
    }

    #[test]
    fn camara_dentro_de_una_pared_por_raycast() {
        let src = "dmap 1\nname t\n\nentity z trigger\n  pos 0 1 0\n  half 1 1 1\n  event e\n  prop camera_mode fixed\n  prop camera_pos 0 2 0\n  prop camera_target 5 2 0\n";
        let z = zonas(src);
        let i = check(&z, Some(&Muro));
        assert!(i.iter().any(|x| x.sev == Sev::Error && x.msg.contains("dentro de una pared")), "{i:?}");
        let src2 = src.replace("camera_pos 0 2 0", "camera_pos 3 2 0");
        let i2 = check(&zonas(&src2), Some(&Muro));
        assert!(!i2.iter().any(|x| x.msg.contains("pared")), "{i2:?}");
    }

    #[test]
    fn informe_lista_las_zonas() {
        let t = report_section(&zonas(MAPA));
        assert!(t.contains("Zonas de camara: 3") && t.contains("pasillo") && t.contains("prio=2") && t.contains("(sin modo)"), "{t}");
        assert!(report_section(&[]).contains("(ninguna)"));
    }
}
