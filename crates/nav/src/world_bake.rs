//! Bake desde un mapa `.dmap` (crate `world`, solo lectura).
//!
//! Son solidos: `collider box|sphere` (centrados en la entidad) y `custom proc:box` (salvo `prop collide no`; como en
//! el render, centrada en X/Z y con la base en la Y de la entidad), con la matriz de mundo (padres incluidos). Una entidad con `prop nav ignore` no cuenta. Un `trigger` con `prop navcost N` (0-9) anade coste
//! extra a las celdas bajo su caja; con `prop navcost block` las bloquea.
use crate::bake::{bake, BakeParams, Shape, ShapeSolids};
use crate::error::NavError;
use crate::grid::NavGrid;
use world::math::{Mat4, Quat, Vec3};
use world::{Entity, Kind, Shape as WShape, World};

/// Caja de semiextensiones `half` con su centro en `center` (espacio local de la entidad).
fn obb_of(world: &World, e: &Entity, half: Vec3, center: Vec3) -> Option<Shape> {
    let m = world.world_matrix(&e.name)? * Mat4::from_trs(center, Quat::default(), Vec3::ONE);
    let inv = m.inverse_affine()?;
    if !m.0.iter().chain(inv.0.iter()).all(|v| v.is_finite()) {
        return None;
    }
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for k in 0..8 {
        let c = Vec3::new(if k & 1 == 0 { -half.x } else { half.x }, if k & 2 == 0 { -half.y } else { half.y }, if k & 4 == 0 { -half.z } else { half.z });
        let p = m.transform_point(c);
        for (a, v) in [p.x, p.y, p.z].into_iter().enumerate() {
            lo[a] = lo[a].min(v);
            hi[a] = hi[a].max(v);
        }
    }
    Some(Shape::obb(inv.0, [half.x, half.y, half.z], lo, hi))
}

/// Extrae los solidos de un mapa.
pub fn world_solids(world: &World) -> ShapeSolids {
    let mut out = ShapeSolids::default();
    for e in &world.entities {
        if e.prop("nav") == Some("ignore") {
            continue;
        }
        let s = match &e.kind {
            Kind::Collider(WShape::Box(h)) if h.x > 0.0 && h.y > 0.0 && h.z > 0.0 => obb_of(world, e, *h, Vec3::ZERO),
            Kind::Collider(WShape::Sphere(r)) if *r > 0.0 => world.world_matrix(&e.name).and_then(|m| {
                let c = m.transform_point(Vec3::ZERO);
                let sc = e.scale.x.abs().max(e.scale.y.abs()).max(e.scale.z.abs());
                let r = r * sc;
                (c.x.is_finite() && c.y.is_finite() && c.z.is_finite() && r.is_finite()).then_some(Shape::Sphere { c: [c.x, c.y, c.z], r })
            }),
            Kind::Custom { tag } if tag == "proc:box" && e.prop("collide") != Some("no") => {
                let a: Vec<f32> = e.prop("args").unwrap_or("").split_whitespace().take(3).filter_map(|x| x.parse().ok()).collect();
                if a.len() == 3 && a.iter().all(|x| x.is_finite() && *x > 0.0) {
                    obb_of(world, e, Vec3::new(a[0] * 0.5, a[1] * 0.5, a[2] * 0.5), Vec3::new(0.0, a[1] * 0.5, 0.0))
                } else {
                    None
                }
            }
            _ => None,
        };
        out.shapes.extend(s);
    }
    out
}

/// Hornea la rejilla de un mapa ya leido.
pub fn bake_world(world: &World, p: &BakeParams) -> Result<NavGrid, NavError> {
    let solids = world_solids(world);
    let mut g = bake(&solids, p)?;
    g.name = world.name.split_whitespace().collect::<Vec<_>>().join("_");
    // zonas de coste
    for e in &world.entities {
        let (Kind::Trigger { half, .. }, Some(v)) = (&e.kind, e.prop("navcost")) else { continue };
        let Some(shape) = obb_of(world, e, *half, Vec3::ZERO) else { continue };
        let block = v == "block";
        let extra: u8 = if block {
            0
        } else {
            match v.parse::<u8>() {
                Ok(n) if n <= 9 => n,
                _ => return Err(NavError::Map(format!("entidad '{}': navcost '{v}' no valido (0-9 o block)", e.name))),
            }
        };
        for j in 0..g.height_cells() {
            for i in 0..g.width() {
                let c = g.center(i, j);
                if shape.span(c[0], c[1]).is_some() {
                    if block {
                        g.set_blocked(i, j, true);
                    } else {
                        g.set_weight(i, j, extra);
                    }
                }
            }
        }
    }
    Ok(g)
}

/// Lee un `.dmap` (texto) y lo hornea.
pub fn bake_dmap(src: &str, p: &BakeParams) -> Result<NavGrid, NavError> {
    let w = World::parse(src).map_err(|e| NavError::Map(e.to_string()))?;
    bake_world(&w, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::{PathOpts, Pathfinder};

    const MAP: &str = "dmap 1\nname patio de prueba\n\
entity suelo custom proc:box\n  pos 0 -1 0\n  prop args 20 1 20 0.4 0.5 0.4\n\
entity muro custom proc:box\n  pos 0 0 -2\n  prop args 1 3 16 0.8 0.8 0.8\n\
entity cajon collider box 1 1 1\n  pos 6 1 6\n\
entity bola collider sphere 1.5\n  pos -6 1.5 6\n\
entity lodo trigger\n  pos 6 0 -6\n  half 2 2 2\n  event nada\n  prop navcost 5\n\
entity vedado trigger\n  pos -6 0 -6\n  half 1 2 1\n  event nada\n  prop navcost block\n\
entity fantasma custom proc:box\n  pos 0 0 8\n  prop args 4 2 1\n  prop collide no\n";

    #[test]
    fn bake_de_un_dmap() {
        let g = bake_dmap(MAP, &BakeParams { agent_radius: 0.2, ..Default::default() }).unwrap();
        assert_eq!(g.name, "patio_de_prueba");
        assert!(g.is_walkable_at(5.0, 0.0));
        assert!(!g.is_walkable_at(0.0, -2.0), "muro");
        assert!(g.is_walkable_at(0.0, 8.0), "el muro termina en z=6 y el 'fantasma' no tiene colision");
        assert!(!g.is_walkable_at(6.0, 6.0), "cajon");
        assert!(!g.is_walkable_at(-6.0, 6.0), "esfera");
        let (i, j) = g.cell_at(6.0, -6.0).unwrap();
        assert_eq!(g.weight(i, j), 5);
        assert!(!g.is_walkable_at(-6.0, -6.0), "zona vedada");
    }
    #[test]
    fn la_ruta_rodea_el_muro() {
        let g = bake_dmap(MAP, &BakeParams::default()).unwrap();
        let p = Pathfinder::new().find(&g, [-5.0, 0.0, -2.0], [5.0, 0.0, -2.0], &PathOpts::default()).unwrap();
        assert!(p.points.iter().any(|q| q[2] > 6.0));
    }
    #[test]
    fn caja_rotada_y_con_padre() {
        let src = "dmap 1\nname r\n\
entity suelo custom proc:box\n  pos 0 -1 0\n  prop args 20 1 20\n\
entity grupo spawn\n  pos 4 0 0\n\
entity pared custom proc:box\n  parent grupo\n  pos 0 0 0\n  rot 0 0.3826834 0 0.9238795\n  prop args 6 3 0.5\n";
        let g = bake_dmap(src, &BakeParams { agent_radius: 0.0, ..Default::default() }).unwrap();
        // 45 grados sobre Y: el eje largo (x local) queda en la diagonal; el padre desplaza a x=4
        let a = !g.is_walkable_at(5.75, 1.75);
        let b = !g.is_walkable_at(5.75, -1.75);
        assert!(a != b, "solo una diagonal esta ocupada ({a},{b})");
        assert!(g.is_walkable_at(0.0, 0.0), "el origen del mundo esta libre");
        assert!(!g.is_walkable_at(4.25, -0.25), "el centro (padre + pos) esta ocupado");
    }
    #[test]
    fn errores_claros() {
        assert!(matches!(bake_dmap("basura", &BakeParams::default()), Err(NavError::Map(_))));
        let m = "dmap 1\nname x\nentity s custom proc:box\n  pos 0 -1 0\n  prop args 4 1 4\nentity t trigger\n  half 1 1 1\n  event e\n  prop navcost 12\n";
        let e = bake_dmap(m, &BakeParams::default()).unwrap_err();
        assert!(e.to_string().contains("navcost"), "{e}");
        // mapa sin solidos
        let e = bake_dmap("dmap 1\nname vacio\nentity s spawn\n", &BakeParams::default()).unwrap_err();
        assert!(matches!(e, NavError::Invalid(_)));
    }
    #[test]
    fn nav_ignore_y_args_malos() {
        let m = "dmap 1\nname x\nentity s custom proc:box\n  pos 0 -1 0\n  prop args 10 1 10\nentity f custom proc:box\n  pos 0 0 0\n  prop args 2 2 2\n  prop nav ignore\nentity g custom proc:box\n  pos 3 0 3\n  prop args 0 -2 abc\n";
        let g = bake_dmap(m, &BakeParams { agent_radius: 0.0, ..Default::default() }).unwrap();
        assert!(g.is_walkable_at(0.0, 0.0));
        assert!(g.is_walkable_at(3.0, 3.0));
    }
    #[test]
    fn ida_y_vuelta_de_texto_del_bake() {
        let g = bake_dmap(MAP, &BakeParams::default()).unwrap();
        let back = NavGrid::from_text(&g.to_text()).unwrap();
        assert_eq!(back, g);
    }
}
