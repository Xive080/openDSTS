//! Comprobaciones puras del visor de mapas (sin GPU): validación del `.dmap`, búsqueda de huecos y suelo bajo un punto.
//!
//! * [`validate`]: entidades sin modelo, rutas glTF inexistentes, triggers sin evento, spawns sin suelo, colisiones vacías...
//!   Devuelve [`Issue`]s ordenadas por gravedad; [`report`] las vuelca como texto (panel y `--report fichero.txt`).
//! * [`find_gaps`]: lanza rayos hacia abajo en una cuadrícula sobre el mapa y agrupa las celdas que no golpean nada
//!   y que están RODEADAS de suelo (huecos por los que el jugador caería). Las zonas abiertas hacia el borde de la
//!   cuadrícula (el exterior del mapa) no cuentan; un hueco más fino que el paso de la cuadrícula puede escaparse.
//! * [`ground_below`]: distancia y normal del suelo bajo un punto.
//!
//! Todo trabaja con los tipos de `world::math` / `collide` (no con glam) para poder probarse sin renderizador.

use collide::{Ray, TriSource};
use std::path::Path;
use world::math::Vec3;
use world::{Kind, Shape, World};

/// Gravedad de un hallazgo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sev {
    Error,
    Warn,
    Info,
}
impl Sev {
    pub fn tag(self) -> &'static str {
        match self {
            Sev::Error => "ERROR",
            Sev::Warn => "AVISO",
            Sev::Info => "INFO",
        }
    }
}

/// Un hallazgo de la validación.
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub sev: Sev,
    /// Entidad afectada (si la hay).
    pub entity: Option<String>,
    pub msg: String,
}

/// Datos que necesita [`validate`].
pub struct CheckInput<'a> {
    pub world: &'a World,
    /// Directorio del `.dmap` (las rutas de modelo son relativas a él).
    pub base: &'a Path,
    pub has_gamedata: bool,
    /// Colisión del mapa (para comprobar el suelo bajo los spawns); `None` = no disponible.
    pub col: Option<&'a dyn TriSource>,
    pub col_tris: usize,
    pub col_models: usize,
    /// Avisos de carga del renderizador (`MapScene::warnings`).
    pub warnings: &'a [String],
    /// (nombre, posición en mundo) de los spawns.
    pub spawns: &'a [(String, Vec3)],
}

/// Tipos `custom` que el motor interpreta (`proc:*`) y los que no se dibujan pero sí significan algo.
const PROC_KINDS: [&str; 12] = ["terrain", "plateau", "pond", "path", "patch", "keepout", "box", "roof", "arch", "cyl", "panel", "scatter"];
const DATA_ONLY: [&str; 1] = ["emitter"];

fn exists(base: &Path, p: &str) -> bool {
    base.join(p).exists()
}

/// Valida el mapa; el resultado va ordenado por gravedad (estable respecto al orden de las entidades).
pub fn validate(c: &CheckInput) -> Vec<Issue> {
    let mut out: Vec<Issue> = Vec::new();
    let mut add = |sev: Sev, e: Option<&str>, msg: String| out.push(Issue { sev, entity: e.map(String::from), msg });
    for e in &c.world.entities {
        let n = Some(e.name.as_str());
        match &e.kind {
            Kind::Model { path } => {
                if path.trim().is_empty() {
                    add(Sev::Error, n, "entidad `model` sin modelo (ruta vacía)".into());
                } else if let Some(g) = path.strip_prefix("game:") {
                    if !c.has_gamedata {
                        add(Sev::Info, n, format!("`game:{g}` no se puede comprobar sin --gamedata"));
                    }
                } else if !exists(c.base, path) {
                    add(Sev::Error, n, format!("ruta glTF inexistente: {path}"));
                } else if !["glb", "gltf", "obj"].contains(&Path::new(path).extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase().as_str()) {
                    add(Sev::Warn, n, format!("extensión de modelo inesperada: {path}"));
                }
            }
            Kind::Custom { tag } => match tag.strip_prefix("proc:") {
                Some(k) if PROC_KINDS.contains(&k) => {
                    if k == "scatter" {
                        if let Some(m) = e.prop("args").and_then(|a| a.split_whitespace().next()) {
                            if !m.starts_with("game:") && !exists(c.base, m) {
                                add(Sev::Error, n, format!("scatter: modelo inexistente: {m}"));
                            }
                        }
                    }
                }
                Some(k) => add(Sev::Warn, n, format!("`proc:{k}` desconocido: la entidad no tiene modelo")),
                None if DATA_ONLY.contains(&tag.as_str()) => {}
                None => add(Sev::Warn, n, format!("`custom {tag}` sin intérprete en el motor (sin modelo)")),
            },
            Kind::Trigger { half, event } => {
                if event.trim().is_empty() {
                    add(Sev::Warn, n, "trigger sin evento".into());
                }
                if half.x <= 0.0 || half.y <= 0.0 || half.z <= 0.0 {
                    add(Sev::Error, n, "trigger con una dimensión nula o negativa".into());
                }
            }
            Kind::Collider(Shape::Box(h)) if h.x <= 0.0 || h.y <= 0.0 || h.z <= 0.0 => add(Sev::Error, n, "collider box con una dimensión nula o negativa".into()),
            Kind::Collider(Shape::Sphere(r)) if *r <= 0.0 => add(Sev::Error, n, "collider sphere con radio nulo o negativo".into()),
            Kind::Collider(Shape::Mesh(p)) if !p.starts_with("game:") && !exists(c.base, p) => add(Sev::Error, n, format!("collider mesh inexistente: {p}")),
            Kind::Light { intensity, radius, .. } if *radius <= 0.0 || *intensity <= 0.0 => add(Sev::Warn, n, "luz sin efecto (radio o intensidad <= 0)".into()),
            _ => {}
        }
    }
    if c.spawns.is_empty() {
        add(Sev::Warn, None, "el mapa no tiene ningún spawn".into());
    }
    if c.col_tris == 0 && c.col_models == 0 {
        add(Sev::Warn, None, "colisiones vacías: el jugador atravesaría todo".into());
    } else if let Some(col) = c.col {
        for (name, p) in c.spawns {
            match ground_below(col, *p + Vec3::Y * 0.5, 200.0) {
                None => add(Sev::Warn, Some(name), "spawn fuera del suelo: no hay colisión debajo".into()),
                Some((d, _)) if d - 0.5 > 1.0 => add(Sev::Warn, Some(name), format!("spawn flotando a {:.2} m del suelo", d - 0.5)),
                _ => {}
            }
        }
    }
    for w in c.warnings {
        add(Sev::Warn, None, format!("carga: {w}"));
    }
    out.sort_by_key(|i| i.sev);
    out
}

/// Informe de texto (una línea por hallazgo y un resumen).
pub fn report(name: &str, issues: &[Issue]) -> String {
    let count = |s: Sev| issues.iter().filter(|i| i.sev == s).count();
    let mut t = format!("Informe del mapa '{name}': {} errores, {} avisos, {} notas\n", count(Sev::Error), count(Sev::Warn), count(Sev::Info));
    for i in issues {
        match &i.entity {
            Some(e) => t += &format!("[{}] {e}: {}\n", i.sev.tag(), i.msg),
            None => t += &format!("[{}] {}\n", i.sev.tag(), i.msg),
        }
    }
    if issues.is_empty() {
        t += "sin hallazgos\n";
    }
    t
}

/// Suelo bajo `p`: (distancia hasta él, normal). Rayo hacia -Y de hasta `max` metros.
pub fn ground_below(col: &(impl TriSource + ?Sized), p: Vec3, max: f32) -> Option<(f32, Vec3)> {
    col.raycast(&Ray { origin: p, dir: Vec3::new(0.0, -1.0, 0.0) }, max).map(|h| (h.t, h.normal))
}

/// Un hueco: región conexa de celdas sin suelo rodeada de suelo.
#[derive(Debug, Clone, PartialEq)]
pub struct Gap {
    /// Centro (Y = media del suelo vecino).
    pub center: Vec3,
    pub cells: usize,
    pub min: Vec3,
    pub max: Vec3,
    pub step: f32,
}

/// Cuadrícula de rayos hacia abajo sobre `[min,max]` (XZ) cada `step` metros (máx. 256 x 256 celdas).
pub fn find_gaps(col: &(impl TriSource + ?Sized), min: Vec3, max: Vec3, step: f32) -> Vec<Gap> {
    let mut step = step.max(0.05);
    while ((max.x - min.x) / step).ceil() > 256.0 || ((max.z - min.z) / step).ceil() > 256.0 {
        step *= 1.5;
    }
    let nx = (((max.x - min.x) / step).ceil() as usize).max(1);
    let nz = (((max.z - min.z) / step).ceil() as usize).max(1);
    let top = max.y + 1.0;
    let reach = (max.y - min.y) + 2.0;
    let mut hit: Vec<Option<f32>> = Vec::with_capacity(nx * nz);
    for iz in 0..nz {
        for ix in 0..nx {
            let (x, z) = (min.x + (ix as f32 + 0.5) * step, min.z + (iz as f32 + 0.5) * step);
            hit.push(col.raycast(&Ray { origin: Vec3::new(x, top, z), dir: Vec3::new(0.0, -1.0, 0.0) }, reach).map(|h| top - h.t));
        }
    }
    let at = |ix: usize, iz: usize| hit[iz * nx + ix];
    let mut seen = vec![false; nx * nz];
    let mut gaps = Vec::new();
    for s in 0..nx * nz {
        if hit[s].is_some() || seen[s] {
            continue;
        }
        // relleno 8-conexo de las celdas sin golpe; si toca el borde, es exterior y se descarta
        let (mut stack, mut cells, mut border) = (vec![s], Vec::new(), false);
        seen[s] = true;
        while let Some(i) = stack.pop() {
            let (ix, iz) = (i % nx, i / nx);
            cells.push((ix, iz));
            if ix == 0 || iz == 0 || ix + 1 == nx || iz + 1 == nz {
                border = true;
            }
            for dz in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (jx, jz) = (ix as i32 + dx, iz as i32 + dz);
                    if jx < 0 || jz < 0 || jx >= nx as i32 || jz >= nz as i32 {
                        continue;
                    }
                    let j = jz as usize * nx + jx as usize;
                    if hit[j].is_none() && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        if border {
            continue;
        }
        let (mut lo, mut hi) = (Vec3::new(f32::MAX, 0.0, f32::MAX), Vec3::new(f32::MIN, 0.0, f32::MIN));
        let (mut sum, mut n) = (0.0f32, 0u32);
        for &(ix, iz) in &cells {
            let (x0, z0) = (min.x + ix as f32 * step, min.z + iz as f32 * step);
            lo = lo.min(Vec3::new(x0, 0.0, z0));
            hi = hi.max(Vec3::new(x0 + step, 0.0, z0 + step));
            for (dx, dz) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let (jx, jz) = (ix as i32 + dx, iz as i32 + dz);
                if jx >= 0 && jz >= 0 && (jx as usize) < nx && (jz as usize) < nz {
                    if let Some(y) = at(jx as usize, jz as usize) {
                        sum += y;
                        n += 1;
                    }
                }
            }
        }
        let y = if n > 0 { sum / n as f32 } else { min.y };
        lo.y = y;
        hi.y = y;
        gaps.push(Gap { center: Vec3::new((lo.x + hi.x) * 0.5, y, (lo.z + hi.z) * 0.5), cells: cells.len(), min: lo, max: hi, step });
    }
    gaps.sort_by(|a, b| b.cells.cmp(&a.cells));
    gaps
}

#[cfg(test)]
mod tests {
    use super::*;
    use collide::mesh::push_box;
    use collide::{Aabb, TriMesh};

    fn suelo_con_agujero() -> TriMesh {
        // losas alrededor de un agujero de 4x4 en el centro de un suelo de 20x20
        let (mut p, mut i) = (vec![], vec![]);
        let v = Vec3::new;
        for (a, b) in [((-10.0, -10.0), (10.0, -2.0)), ((-10.0, 2.0), (10.0, 10.0)), ((-10.0, -2.0), (-2.0, 2.0)), ((2.0, -2.0), (10.0, 2.0))] {
            push_box(&mut p, &mut i, &Aabb::new(v(a.0, -1.0, a.1), v(b.0, 0.0, b.1)));
        }
        TriMesh::new(&p, &i)
    }

    #[test]
    fn encuentra_el_agujero_central_y_no_el_exterior() {
        let m = suelo_con_agujero();
        let g = find_gaps(&m, Vec3::new(-12.0, -1.0, -12.0), Vec3::new(12.0, 1.0, 12.0), 1.0);
        assert_eq!(g.len(), 1, "{g:?}");
        let h = &g[0];
        assert!(h.center.x.abs() < 0.6 && h.center.z.abs() < 0.6, "{h:?}");
        assert!((14..=20).contains(&h.cells), "{}", h.cells);
        assert!(h.center.y.abs() < 0.1);
    }

    #[test]
    fn suelo_continuo_no_tiene_huecos() {
        let (mut p, mut i) = (vec![], vec![]);
        push_box(&mut p, &mut i, &Aabb::new(Vec3::new(-10.0, -1.0, -10.0), Vec3::new(10.0, 0.0, 10.0)));
        let m = TriMesh::new(&p, &i);
        assert!(find_gaps(&m, Vec3::new(-12.0, -1.0, -12.0), Vec3::new(12.0, 1.0, 12.0), 1.0).is_empty());
    }

    #[test]
    fn suelo_bajo_un_punto() {
        let m = suelo_con_agujero();
        let (d, n) = ground_below(&m, Vec3::new(5.0, 3.0, 5.0), 50.0).unwrap();
        assert!((d - 3.0).abs() < 1e-4 && n.y.abs() > 0.99);
        assert!(ground_below(&m, Vec3::new(0.0, 3.0, 0.0), 50.0).is_none());
    }

    fn mundo(src: &str) -> World {
        World::parse(src).unwrap()
    }

    #[test]
    fn valida_los_problemas_de_un_mapa_sintetico() {
        let mut w = mundo("dmap 1\nname t\n\nentity a model no_existe.glb\n\nentity z trigger\n\nentity s spawn\n  pos 50 5 50\n\nentity raro custom cosa\n\nentity c collider box 1 1 1\n\nentity p custom proc:zzz\n");
        w.entities.push(world::Entity::new("vacio", Kind::Model { path: String::new() }));
        w.entities.push(world::Entity::new("malo", Kind::Collider(Shape::Box(Vec3::new(0.0, 1.0, 1.0)))));
        let m = suelo_con_agujero();
        let spawns = vec![("s".to_string(), Vec3::new(50.0, 5.0, 50.0)), ("ok".to_string(), Vec3::new(5.0, 0.2, 5.0)), ("alto".to_string(), Vec3::new(5.0, 6.0, 5.0))];
        let issues = validate(&CheckInput { world: &w, base: Path::new("/nada"), has_gamedata: false, col: Some(&m), col_tris: 24, col_models: 0, warnings: &["fallo x".into()], spawns: &spawns });
        let has = |sev: Sev, ent: Option<&str>, frag: &str| issues.iter().any(|i| i.sev == sev && i.entity.as_deref() == ent && i.msg.contains(frag));
        assert!(has(Sev::Error, Some("a"), "inexistente"));
        assert!(has(Sev::Error, Some("vacio"), "sin modelo"));
        assert!(has(Sev::Warn, Some("z"), "sin evento"));
        assert!(has(Sev::Warn, Some("raro"), "sin intérprete"));
        assert!(has(Sev::Warn, Some("p"), "desconocido"));
        assert!(has(Sev::Error, Some("malo"), "dimensión"));
        assert!(has(Sev::Warn, Some("s"), "fuera del suelo"));
        assert!(has(Sev::Warn, Some("alto"), "flotando"));
        assert!(!issues.iter().any(|i| i.entity.as_deref() == Some("ok")));
        assert!(has(Sev::Warn, None, "carga: fallo x"));
        assert_eq!(issues[0].sev, Sev::Error, "los errores van primero");
        let t = report("t", &issues);
        assert!(t.starts_with("Informe del mapa 't': 3 errores"), "{t}");
        assert!(t.contains("[ERROR] a: ruta glTF inexistente"));
    }

    #[test]
    fn colisiones_vacias_y_sin_spawn() {
        let w = mundo("dmap 1\nname t\n");
        let i = validate(&CheckInput { world: &w, base: Path::new("."), has_gamedata: false, col: None, col_tris: 0, col_models: 0, warnings: &[], spawns: &[] });
        assert!(i.iter().any(|x| x.msg.contains("colisiones vacías")) && i.iter().any(|x| x.msg.contains("ningún spawn")));
        assert!(report("t", &[]).contains("sin hallazgos"));
    }
}
