//! Descripción de escena en texto plano (una orden por línea, `#` comenta) y expansión de dispersiones.
//! Ver `examples/scenes/claro.txt` para todas las órdenes.

use crate::{proc::MeshBuilder, terrain::{Plateau, Pond, Terrain}, Env};
use glam::Vec3;

/// Coordenada vertical: `g` = sobre el suelo del terreno, o un valor absoluto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Y {
    Ground,
    Abs(f32),
}

/// Primitivas procedurales disponibles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimKind {
    /// `sx sy sz`
    Box,
    /// `w d rise overhang`: techo a dos aguas, cumbrera a lo largo de X.
    Roof,
    /// `w h len`: semicilindro con eje en Z.
    Arch,
    /// `radio altura`
    Cyl,
    /// `w d tilt_grados`: placa fina inclinada alrededor de X.
    Panel,
}

/// Malla de una primitiva con sus dimensiones (ver [`PrimKind`]); `dims` debe traer las que pide cada tipo.
pub fn prim_mesh(kind: PrimKind, d: &[f32]) -> MeshBuilder {
    match kind {
        PrimKind::Box => MeshBuilder::cuboid(d[0], d[1], d[2], 2.0),
        PrimKind::Roof => MeshBuilder::gable_roof(d[0], d[1], d[2], d[3], 2.0),
        PrimKind::Arch => MeshBuilder::arch(d[0], d[1], d[2], 2.0),
        PrimKind::Cyl => MeshBuilder::cylinder(d[0], d[1], 20, 2.0),
        PrimKind::Panel => MeshBuilder::cuboid(d[0], 0.06, d[1], 1.0).transform(glam::Mat4::from_rotation_x(d[2].to_radians())),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Model { name: String, x: f32, y: Y, z: f32, rot: f32, scale: f32 },
    Scatter { name: String, x0: f32, z0: f32, x1: f32, z1: f32, count: usize, seed: u32, smin: f32, smax: f32 },
    Prim { kind: PrimKind, tex: String, x: f32, y: Y, z: f32, rot: f32, dims: Vec<f32>, color: [f32; 3] },
}

#[derive(Debug, Clone, Copy)]
pub struct CamDesc {
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
    pub fov: f32,
    pub target: Vec3,
}

#[derive(Debug)]
pub struct SceneDesc {
    pub camera: CamDesc,
    pub env: Env,
    pub terrain: Option<Terrain>,
    /// Texturas del terreno: hierba, tierra, arena.
    pub terrain_tex: [String; 3],
    pub keepouts: Vec<[f32; 3]>,
    pub items: Vec<Item>,
}

fn nums(line: usize, t: &[&str]) -> Result<Vec<f32>, String> {
    t.iter().map(|s| s.parse::<f32>().map_err(|_| format!("línea {line}: número inválido `{s}`"))).collect()
}

fn ycoord(line: usize, s: &str) -> Result<Y, String> {
    if s == "g" {
        Ok(Y::Ground)
    } else {
        s.parse().map(Y::Abs).map_err(|_| format!("línea {line}: y inválida `{s}` (número o `g`)"))
    }
}

/// Interpreta el texto de la escena.
pub fn parse(text: &str) -> Result<SceneDesc, String> {
    let mut sc = SceneDesc {
        camera: CamDesc { yaw: 20.0, pitch: 50.0, dist: 60.0, fov: 40.0, target: Vec3::ZERO },
        env: Env::default(),
        terrain: None,
        terrain_tex: ["grass_01_c".into(), "soil_01_c".into(), "soil_01_c".into()],
        keepouts: vec![],
        items: vec![],
    };
    for (i, raw) in text.lines().enumerate() {
        let ln = i + 1;
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let t: Vec<&str> = line.split_whitespace().collect();
        let need = |n: usize| if t.len() < n + 1 { Err(format!("línea {ln}: `{}` necesita {n} argumentos", t[0])) } else { Ok(()) };
        match t[0] {
            "camera" => {
                need(7)?;
                let v = nums(ln, &t[1..8])?;
                sc.camera = CamDesc { yaw: v[0], pitch: v[1], dist: v[2], fov: v[3], target: Vec3::new(v[4], v[5], v[6]) };
            }
            "sky" => {
                need(3)?;
                let v = nums(ln, &t[1..4])?;
                sc.env.clear = [v[0], v[1], v[2]];
            }
            "fog" => {
                need(5)?;
                let v = nums(ln, &t[1..6])?;
                sc.env.fog_color = [v[0], v[1], v[2]];
                sc.env.fog_start = v[3];
                sc.env.fog_end = v[4];
            }
            "sun" => {
                need(4)?;
                let v = nums(ln, &t[1..5])?;
                sc.env.light_dir = [v[0], v[1], v[2], v[3]];
            }
            "hemi" => {
                need(6)?;
                let v = nums(ln, &t[1..7])?;
                sc.env.sky = [v[0], v[1], v[2]];
                sc.env.ground = [v[3], v[4], v[5]];
            }
            "terrain" => {
                need(8)?;
                let v = nums(ln, &t[1..6])?;
                sc.terrain = Some(Terrain::new(v[0], v[1] as usize, v[2] as u32, v[3], v[4]));
                sc.terrain_tex = [t[6].into(), t[7].into(), t[8.min(t.len() - 1)].into()];
            }
            "pond" | "plateau" | "path" | "patch" => {
                let tr = sc.terrain.as_mut().ok_or(format!("línea {ln}: `{}` antes de `terrain`", t[0]))?;
                match t[0] {
                    "pond" => {
                        need(6)?;
                        let v = nums(ln, &t[1..7])?;
                        tr.pond = Some(Pond { cx: v[0], cz: v[1], rx: v[2], rz: v[3], depth: v[4], level: v[5] });
                    }
                    "plateau" => {
                        need(6)?;
                        let v = nums(ln, &t[1..7])?;
                        tr.plateaus.push(Plateau { x0: v[0], z0: v[1], x1: v[2], z1: v[3], h: v[4], edge: v[5] });
                    }
                    "path" => {
                        need(5)?;
                        let v = nums(ln, &t[1..])?;
                        if v.len() % 2 == 0 {
                            return Err(format!("línea {ln}: `path` = ancho + pares x z"));
                        }
                        tr.path_width = v[0];
                        tr.path = v[1..].chunks(2).map(|c| [c[0], c[1]]).collect();
                    }
                    _ => {
                        need(3)?;
                        let v = nums(ln, &t[1..4])?;
                        tr.patches.push([v[0], v[1], v[2]]);
                    }
                }
            }
            "keepout" => {
                need(3)?;
                let v = nums(ln, &t[1..4])?;
                sc.keepouts.push([v[0], v[1], v[2]]);
            }
            "model" => {
                need(6)?;
                let v = nums(ln, &[t[2], t[4], t[5], t[6]])?;
                sc.items.push(Item::Model { name: t[1].into(), x: v[0], y: ycoord(ln, t[3])?, z: v[1], rot: v[2], scale: v[3] });
            }
            "scatter" => {
                need(9)?;
                let v = nums(ln, &t[2..10])?;
                sc.items.push(Item::Scatter { name: t[1].into(), x0: v[0], z0: v[1], x1: v[2], z1: v[3], count: v[4] as usize, seed: v[5] as u32, smin: v[6], smax: v[7] });
            }
            "box" | "roof" | "arch" | "cyl" | "panel" => {
                // <orden> textura x y z rotY dims... [r g b]
                let (kind, nd) = match t[0] {
                    "box" => (PrimKind::Box, 3),
                    "roof" => (PrimKind::Roof, 4),
                    "arch" => (PrimKind::Arch, 3),
                    "cyl" => (PrimKind::Cyl, 2),
                    _ => (PrimKind::Panel, 3),
                };
                need(5 + nd)?;
                if t.len() > 6 + nd + 3 { return Err(format!("línea {ln}: demasiados argumentos")); }
                let v = nums(ln, &[t[2], t[4], t[5]])?;
                let rest = nums(ln, &t[6..])?;
                let color = if rest.len() >= nd + 3 { [rest[nd], rest[nd + 1], rest[nd + 2]] } else { [1.0; 3] };
                sc.items.push(Item::Prim { kind, tex: t[1].into(), x: v[0], y: ycoord(ln, t[3])?, z: v[1], rot: v[2], dims: rest[..nd].to_vec(), color });
            }
            other => return Err(format!("línea {ln}: orden desconocida `{other}`")),
        }
    }
    Ok(sc)
}

/// Generador pseudoaleatorio xorshift32 (determinista).
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// Posiciones (x, z, rotación Y en grados, escala) de una dispersión: descarta agua, camino, orilla y keepouts.
pub fn expand_scatter(t: Option<&Terrain>, keepouts: &[[f32; 3]], it: &Item) -> Vec<(f32, f32, f32, f32)> {
    let Item::Scatter { x0, z0, x1, z1, count, seed, smin, smax, .. } = it else { return vec![] };
    let mut rng = Rng(seed.wrapping_mul(2_654_435_761).max(1));
    let mut out = Vec::new();
    for _ in 0..count * 30 {
        if out.len() >= *count {
            break;
        }
        let x = x0 + (x1 - x0) * rng.next();
        let z = z0 + (z1 - z0) * rng.next();
        let (rot, s) = (rng.next() * 360.0, smin + (smax - smin) * rng.next());
        if keepouts.iter().any(|k| (x - k[0]).hypot(z - k[1]) < k[2]) {
            continue;
        }
        if let Some(t) = t {
            let (dirt, sand) = t.splat(x, z);
            if t.is_wet(x, z) || dirt > 0.1 || sand > 0.25 {
                continue;
            }
        }
        out.push((x, z, rot, s));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_scene() {
        let s = parse("# hola\ncamera 10 50 60 40 0 0 0\nterrain 40 200 1 0.3 3 g d s\npath 2 0 0 5 5\nmodel treel01.geom 1 g 2 90 1.5\nbox wood 0 g 0 0 1 2 3 0.5 0.5 0.5\n").unwrap();
        assert_eq!(s.camera.dist, 60.0);
        assert_eq!(s.terrain.as_ref().unwrap().path.len(), 2);
        assert_eq!(s.items.len(), 2);
        assert!(matches!(&s.items[0], Item::Model { y: Y::Ground, scale, .. } if *scale == 1.5));
        assert!(matches!(&s.items[1], Item::Prim { kind: PrimKind::Box, color, .. } if *color == [0.5, 0.5, 0.5]));
    }

    #[test]
    fn reports_errors_with_line() {
        assert!(parse("pond 1 2 3 4 5 6").unwrap_err().contains("línea 1"));
        assert!(parse("\nfoo 1").unwrap_err().contains("línea 2"));
        assert!(parse("camera 1 2").is_err());
    }

    #[test]
    fn scatter_respects_keepout_and_is_deterministic() {
        let it = Item::Scatter { name: "a".into(), x0: -10.0, z0: -10.0, x1: 10.0, z1: 10.0, count: 50, seed: 3, smin: 1.0, smax: 2.0 };
        let a = expand_scatter(None, &[[0.0, 0.0, 5.0]], &it);
        assert_eq!(a, expand_scatter(None, &[[0.0, 0.0, 5.0]], &it));
        assert_eq!(a.len(), 50);
        assert!(a.iter().all(|p| p.0.hypot(p.1) >= 5.0 && (1.0..=2.0).contains(&p.3)));
    }
}
