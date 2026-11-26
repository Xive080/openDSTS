//! Luces puntuales y focos (Forward+ simple): datos para la GPU y reparto por tiles de pantalla en CPU.
//!
//! Atenuación: inverse-square con ventana de radio, `win = saturate(1 - (d/r)^4)^2 / (d^2 + 0.25)`, de modo que la
//! luz llega exactamente a 0 en `radius`. La intensidad está en las mismas unidades que el sol HDR del motor
//! (radiancia a 1 m = `color * intensity`; el sol por defecto vale ~4.3). Los focos añaden un cono suave
//! (`smoothstep` entre el coseno exterior y el interior).
//!
//! Reparto: la pantalla se divide en tiles de `TILE` px; cada luz se proyecta (AABB de su esfera) y se añade a la lista
//! de los tiles que toca. El shader lee `ranges[tile] = (inicio, cantidad)` y recorre solo esas luces.

use glam::{Mat4, Vec3, Vec4};

/// Máximo de luces por fotograma (el resto se descarta; las más intensas no se priorizan, se corta la lista).
pub const MAX_LIGHTS: usize = 256;
/// Lado del tile de pantalla en píxeles.
pub const TILE: u32 = 16;

/// Tipo de luz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightType {
    Point,
    Spot,
}

/// Una luz del mundo (coordenadas de mundo, color lineal).
#[derive(Debug, Clone, Copy)]
pub struct Light {
    pub kind: LightType,
    pub pos: Vec3,
    pub color: Vec3,
    pub intensity: f32,
    pub radius: f32,
    /// Dirección de apuntado (solo foco), unitaria.
    pub dir: Vec3,
    /// Semiángulos del cono en grados (solo foco): pleno brillo hasta `inner`, cero en `outer`.
    pub inner_deg: f32,
    pub outer_deg: f32,
}

impl Light {
    pub fn point(pos: Vec3, color: Vec3, intensity: f32, radius: f32) -> Self {
        Light { kind: LightType::Point, pos, color, intensity, radius: radius.max(1e-3), dir: -Vec3::Y, inner_deg: 0.0, outer_deg: 0.0 }
    }
    pub fn spot(pos: Vec3, dir: Vec3, color: Vec3, intensity: f32, radius: f32, inner_deg: f32, outer_deg: f32) -> Self {
        let outer = outer_deg.clamp(1.0, 89.0);
        Light { kind: LightType::Spot, pos, color, intensity, radius: radius.max(1e-3), dir: dir.normalize_or(-Vec3::Y), inner_deg: inner_deg.clamp(0.0, outer), outer_deg: outer }
    }
    pub(crate) fn to_gpu(&self) -> LightGpu {
        let (co, ci) = (self.outer_deg.to_radians().cos(), self.inner_deg.to_radians().cos());
        let c = self.color * self.intensity;
        LightGpu {
            pos_r: [self.pos.x, self.pos.y, self.pos.z, self.radius],
            color: [c.x, c.y, c.z, (self.kind == LightType::Spot) as u32 as f32],
            dir_cos: [self.dir.x, self.dir.y, self.dir.z, co],
            extra: [1.0 / (ci - co).max(1e-3), 0.0, 0.0, 0.0],
        }
    }
}

/// Registro de luz para el storage buffer (debe coincidir con `Light` de `shader.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct LightGpu {
    /// xyz posición, w radio.
    pos_r: [f32; 4],
    /// rgb color*intensidad, w = 1 si es foco.
    color: [f32; 4],
    /// xyz dirección del foco, w coseno del ángulo exterior.
    dir_cos: [f32; 4],
    /// x = 1 / (cos interior - cos exterior).
    extra: [f32; 4],
}

/// Resultado del reparto por tiles.
#[derive(Debug, Clone, Default)]
pub struct TileGrid {
    pub tiles_x: u32,
    pub tiles_y: u32,
    /// Por tile (fila-mayor): `[inicio, cantidad]` en `indices`.
    pub ranges: Vec<[u32; 2]>,
    /// Índices de luz concatenados.
    pub indices: Vec<u32>,
}

/// Rectángulo de tiles `[x0, x1) x [y0, y1)` que toca la esfera de la luz, o `None` si no se ve.
fn tile_rect(l: &Light, vp: &Mat4, w: u32, h: u32, tx: u32, ty: u32) -> Option<[u32; 4]> {
    let r = l.radius;
    let (mut lo, mut hi) = (Vec2f::MAX, Vec2f::MIN);
    let (mut front, mut behind) = (0, 0);
    for i in 0..8 {
        let o = Vec3::new(if i & 1 == 0 { -r } else { r }, if i & 2 == 0 { -r } else { r }, if i & 4 == 0 { -r } else { r });
        let c = *vp * Vec4::from((l.pos + o, 1.0));
        if c.w <= 1e-4 {
            behind += 1;
            continue;
        }
        front += 1;
        let (x, y) = ((c.x / c.w * 0.5 + 0.5) * w as f32, (0.5 - c.y / c.w * 0.5) * h as f32);
        lo = lo.min2(x, y);
        hi = hi.max2(x, y);
    }
    if front == 0 {
        return None;
    }
    if behind > 0 {
        return Some([0, tx, 0, ty]);
    }
    let t = TILE as f32;
    let (x0, x1) = ((lo.0 / t).floor().max(0.0), (hi.0 / t).floor().min(tx as f32 - 1.0));
    let (y0, y1) = ((lo.1 / t).floor().max(0.0), (hi.1 / t).floor().min(ty as f32 - 1.0));
    if x0 > x1 || y0 > y1 {
        return None;
    }
    Some([x0 as u32, x1 as u32 + 1, y0 as u32, y1 as u32 + 1])
}

/// Par (x, y) con mínimo/máximo por componente (evita depender de `Vec2` para esto).
#[derive(Clone, Copy)]
struct Vec2f(f32, f32);
impl Vec2f {
    const MAX: Vec2f = Vec2f(f32::MAX, f32::MAX);
    const MIN: Vec2f = Vec2f(f32::MIN, f32::MIN);
    fn min2(self, x: f32, y: f32) -> Vec2f {
        Vec2f(self.0.min(x), self.1.min(y))
    }
    fn max2(self, x: f32, y: f32) -> Vec2f {
        Vec2f(self.0.max(x), self.1.max(y))
    }
}

/// Reparte las luces en los tiles de una pantalla `w`x`h` vista con `vp` (columna-mayor, como `Camera::view_proj`).
pub fn bin_lights(lights: &[Light], vp: &Mat4, w: u32, h: u32) -> TileGrid {
    let (tx, ty) = (w.div_ceil(TILE), h.div_ceil(TILE));
    let rects: Vec<Option<[u32; 4]>> = lights.iter().map(|l| tile_rect(l, vp, w, h, tx, ty)).collect();
    let mut counts = vec![0u32; (tx * ty) as usize];
    for r in rects.iter().flatten() {
        for y in r[2]..r[3] {
            for x in r[0]..r[1] {
                counts[(y * tx + x) as usize] += 1;
            }
        }
    }
    let mut ranges = Vec::with_capacity(counts.len());
    let mut total = 0u32;
    for c in &counts {
        ranges.push([total, 0]);
        total += c;
    }
    let mut indices = vec![0u32; total as usize];
    for (i, r) in rects.iter().enumerate() {
        let Some(r) = r else { continue };
        for y in r[2]..r[3] {
            for x in r[0]..r[1] {
                let rg = &mut ranges[(y * tx + x) as usize];
                indices[(rg[0] + rg[1]) as usize] = i as u32;
                rg[1] += 1;
            }
        }
    }
    TileGrid { tiles_x: tx, tiles_y: ty, ranges, indices }
}

/// Luz de prueba de carga: `n` puntuales cálidas/frías repartidas en `[-half, half]^2` a `ground(x, z) + 1.5` m.
/// Determinista (LCG).
pub fn stress_lights(n: usize, half: f32, ground: impl Fn(f32, f32) -> f32) -> Vec<Light> {
    let mut s = 0x9E3779B9u32;
    let mut rnd = move || {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        (s >> 8) as f32 / (1u32 << 24) as f32
    };
    (0..n)
        .map(|_| {
            let (x, z) = ((rnd() * 2.0 - 1.0) * half, (rnd() * 2.0 - 1.0) * half);
            let warm = rnd() < 0.6;
            let col = if warm { Vec3::new(1.0, 0.62 + 0.2 * rnd(), 0.30) } else { Vec3::new(0.35, 0.6 + 0.2 * rnd(), 1.0) };
            Light::point(Vec3::new(x, ground(x, z) + 1.5, z), col, 5.0 + 6.0 * rnd(), 5.0 + 4.0 * rnd())
        })
        .collect()
}

/// Atenuación de referencia (idéntica a la del shader) para pruebas.
pub fn attenuation(dist: f32, radius: f32) -> f32 {
    let x = (dist * dist) / (radius * radius);
    let win = (1.0 - x * x).clamp(0.0, 1.0);
    win * win / (dist * dist + 0.25)
}

/// Factor de cono de un foco (idéntico al shader): `cd` = coseno entre el eje y la dirección a la luz.
pub fn cone_factor(cd: f32, cos_outer: f32, cos_inner: f32) -> f32 {
    let t = ((cd - cos_outer) / (cos_inner - cos_outer).max(1e-3)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Opciones de línea de órdenes de luces y postproceso (comunes a los ejemplos y a `app`).
///
/// `--no-bloom`, `--bloom x`, `--bloom-threshold x`, `--saturation x`, `--contrast x`, `--tint r,g,b` (ver `Post`),
/// `--no-lights` (sin luces dinámicas), `--no-tiles` (lista global en vez de tiles), `--night` (modo noche),
/// `--lights N` (N luces de prueba de carga), `--lamp x,y,z,intensidad,radio[,r,g,b]` y
/// `--spot x,y,z,dx,dy,dz,intensidad,radio,interior,exterior[,r,g,b]` (repetibles).
#[derive(Debug, Clone)]
pub struct FrameOpts {
    pub post: crate::Post,
    pub lights_on: bool,
    pub tiles: bool,
    pub night: bool,
    pub stress: usize,
    pub extra: Vec<Light>,
}

impl FrameOpts {
    pub fn from_cli(a: &[String]) -> Self {
        let mut post = crate::Post::default();
        post.apply_cli(a);
        let has = |k: &str| a.iter().any(|x| x == k);
        let nums = |s: &str| s.split(',').filter_map(|x| x.parse::<f32>().ok()).collect::<Vec<f32>>();
        let mut extra = Vec::new();
        for (i, k) in a.iter().enumerate() {
            let Some(v) = a.get(i + 1).map(|s| nums(s)) else { continue };
            let col = |n: usize| if v.len() >= n + 3 { Vec3::new(v[n], v[n + 1], v[n + 2]) } else { Vec3::new(1.0, 0.8, 0.55) };
            match k.as_str() {
                "--lamp" if v.len() >= 5 => extra.push(Light::point(Vec3::new(v[0], v[1], v[2]), col(5), v[3], v[4])),
                "--spot" if v.len() >= 10 => extra.push(Light::spot(Vec3::new(v[0], v[1], v[2]), Vec3::new(v[3], v[4], v[5]), col(10), v[6], v[7], v[8], v[9])),
                _ => {}
            }
        }
        let stress = a.iter().position(|x| x == "--lights").and_then(|i| a.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(0);
        FrameOpts { post, lights_on: !has("--no-lights"), tiles: !has("--no-tiles"), night: has("--night"), stress, extra }
    }

    /// Luces finales: las del mapa + las de la línea de órdenes + las de carga (`half` = semi-lado del reparto).
    pub fn collect(&self, base: &[Light], half: f32, ground: impl Fn(f32, f32) -> f32) -> Vec<Light> {
        if !self.lights_on {
            return Vec::new();
        }
        let mut v = base.to_vec();
        v.extend(&self.extra);
        v.extend(stress_lights(self.stress, half, ground));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Mat4 {
        Mat4::perspective_rh(1.0, 16.0 / 9.0, 0.1, 100.0) * Mat4::look_at_rh(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y)
    }

    #[test]
    fn atenuacion_cae_a_cero_en_el_radio() {
        assert!(attenuation(0.5, 8.0) > attenuation(2.0, 8.0));
        assert_eq!(attenuation(8.0, 8.0), 0.0);
        assert_eq!(attenuation(20.0, 8.0), 0.0);
        // lejos del radio sigue ~ 1/d^2
        let (a, b) = (attenuation(1.0, 100.0), attenuation(2.0, 100.0));
        assert!((a / b - (4.25 / 1.25)).abs() < 0.05);
    }

    #[test]
    fn cono_suave() {
        let (co, ci) = (30f32.to_radians().cos(), 20f32.to_radians().cos());
        assert_eq!(cone_factor(1.0, co, ci), 1.0);
        assert_eq!(cone_factor(co - 0.01, co, ci), 0.0);
        let m = cone_factor((co + ci) * 0.5, co, ci);
        assert!((m - 0.5).abs() < 1e-4);
    }

    #[test]
    fn tiles_cubren_la_luz_central_y_descartan_las_de_detras() {
        let (w, h) = (1280, 720);
        let centro = Light::point(Vec3::ZERO, Vec3::ONE, 1.0, 1.0);
        let detras = Light::point(Vec3::new(0.0, 0.0, 30.0), Vec3::ONE, 1.0, 2.0);
        let g = bin_lights(&[centro, detras], &cam(), w, h);
        assert_eq!((g.tiles_x, g.tiles_y), (80, 45));
        let c = g.ranges[(22 * 80 + 40) as usize];
        assert_eq!(c[1], 1);
        assert_eq!(g.indices[c[0] as usize], 0);
        // esquina: vacía; y la luz de detrás no aparece en ninguna parte
        assert_eq!(g.ranges[0][1], 0);
        assert!(!g.indices.contains(&1));
        // la suma de cantidades = longitud de indices
        assert_eq!(g.ranges.iter().map(|r| r[1] as usize).sum::<usize>(), g.indices.len());
    }

    #[test]
    fn luz_gigante_cubre_toda_la_pantalla() {
        let g = bin_lights(&[Light::point(Vec3::new(0.0, 0.0, 9.0), Vec3::ONE, 1.0, 50.0)], &cam(), 640, 360);
        assert!(g.ranges.iter().all(|r| r[1] == 1));
    }

    #[test]
    fn estres_determinista_y_dentro_del_rango() {
        let a = stress_lights(64, 40.0, |_, _| 0.0);
        let b = stress_lights(64, 40.0, |_, _| 0.0);
        assert_eq!(a.len(), 64);
        assert!(a.iter().zip(&b).all(|(x, y)| x.pos == y.pos) && a.iter().all(|l| l.pos.x.abs() <= 40.0 && l.pos.y == 1.5));
    }

    #[test]
    fn opciones_cli() {
        let a: Vec<String> = "--night --lamp 1,2,3,8,6 --spot 0,3,0,0,-1,0,10,12,15,30,1,0,0 --lights 5 --no-tiles".split(' ').map(String::from).collect();
        let o = FrameOpts::from_cli(&a);
        assert!(o.night && !o.tiles && o.lights_on && o.extra.len() == 2 && o.stress == 5);
        assert_eq!(o.extra[1].kind, LightType::Spot);
        assert_eq!(o.collect(&[], 10.0, |_, _| 0.0).len(), 7);
        let off = FrameOpts::from_cli(&["--no-lights".into()]);
        assert!(off.collect(&o.extra, 1.0, |_, _| 0.0).is_empty());
    }

    #[test]
    fn registro_gpu_tiene_64_bytes() {
        assert_eq!(std::mem::size_of::<LightGpu>(), 64);
        let l = Light::spot(Vec3::ZERO, Vec3::new(0.0, -2.0, 0.0), Vec3::ONE, 3.0, 10.0, 20.0, 30.0).to_gpu();
        assert_eq!(l.color[3], 1.0);
        assert!((l.dir_cos[1] + 1.0).abs() < 1e-6);
    }
}
