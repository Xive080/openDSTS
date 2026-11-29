//! Carga de un mapa `world::World` (.dmap) en el renderizador: modelos glTF / del juego, primitivas `proc:*`,
//! terreno procedural, entorno, y los datos de juego (colisión, spawns, triggers).
//!
//! Interpretación de entidades:
//! * `model RUTA`: `.glb/.gltf` relativo al .dmap, o `game:nombre.geom` (busca en `patch` y `app_0`).
//!   Prop `snap ground` apoya el origen sobre el terreno. Prop `collide`: `col` (por defecto en glTF: solo nodos `COL_*`),
//!   `mesh` (todas las mallas del glTF) o `none` (por defecto en modelos del juego). Los nodos `Spawn_*` de un glTF
//!   crean puntos de aparición (frente = +Z glTF, ver docs/BLENDER.md).
//! * `custom proc:terrain|plateau|pond|path|patch|keepout`: los args son los de la orden del mismo nombre de
//!   `examples/scenes/claro.txt` (`terrain` lleva además 2-3 texturas). Siempre en coordenadas de mundo
//!   (la posición/rotación de la entidad se ignora). Se leen primero.
//! * `custom proc:box|roof|arch|cyl|panel`: prop `texture`, `args` = dimensiones + `r g b` opcional. Prop `collide no` las
//!   deja sin colisión (por defecto la tienen). `snap ground` ajusta Y al terreno.
//! * `custom proc:scatter`: args `modelo x0 z0 x1 z1 cantidad semilla escala_min escala_max` (expande con `scene::expand_scatter`,
//!   respeta los `keepout`). Sin colisión.
//! * `spawn`, `trigger`, `collider box|sphere|mesh`: datos de juego (no se dibujan).
//! * `light point|spot`: luces dinámicas (`MapScene::lights`). `color`, `intensity` (radiancia a 1 m; el sol ronda 4),
//!   `radius` (alcance con ventana suave), y en foco `angle` (semiángulo exterior, grados), prop `inner` (semiángulo
//!   interior, por defecto 0.75 x exterior) y la dirección: prop `dir x y z` (mundo) o, si no, el eje -Z local de la
//!   entidad (como Blender/glTF). Los nodos glTF `Light_*` con extras `color` [r,g,b], `intensity`, `radius` (y `angle`
//!   para un foco, que apunta a -Z del nodo) también crean luces.
//! * Entorno: `sky`->color de fondo, `fog` (near/far y densidad exponencial opcional), `sun` (dirección, intensidad; el color
//!   multiplica el sol HDR), `ambient`->hemisferio. La rotación/escala de padres se componen con `World::world_matrix`.
//!
//! Los ejes son los de glTF y los de `claro`: Y arriba, mano derecha, metros; no se convierte nada.

use crate::gltf_scene::{self, GltfInstance, GltfOptions};
use crate::proc::strip_to_tris;
use crate::scene::{self, CamDesc, Item, PrimKind};
use crate::terrain::{Plateau, Pond, Terrain};
use crate::{assets::Assets, Blend, Env, Instance, Light, Model, ProcMaterial, Renderer};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;
use std::path::Path;
use world::{math, Kind, Shape, World};

/// Punto de aparición; `yaw` en radianes (0 = mirando a +Z, positivo hacia +X).
#[derive(Debug, Clone)]
pub struct MapSpawn {
    pub name: String,
    pub pos: Vec3,
    pub yaw: f32,
}

/// Caja de evento orientada.
#[derive(Debug, Clone)]
pub struct MapTrigger {
    pub name: String,
    pub event: String,
    pub center: Vec3,
    /// Semi-extensiones en mundo (ya con la escala de la entidad).
    pub half: Vec3,
    pub rot: Quat,
}
impl MapTrigger {
    /// ¿Está el punto dentro de la caja?
    pub fn contains(&self, p: Vec3) -> bool {
        let l = self.rot.inverse() * (p - self.center);
        l.x.abs() <= self.half.x && l.y.abs() <= self.half.y && l.z.abs() <= self.half.z
    }
}

/// Entidad `model` glTF con animación (`anim` del .dmap): se muestrea cada fotograma en [`MapScene::animate`].
pub struct MapAnim {
    pub entity: String,
    /// Copia ligera de la escena (jerarquía, pieles y animaciones; sin mallas ni imágenes).
    pub scene: gltf::Scene,
    pub clip: Option<usize>,
    pub speed: f32,
    pub looped: bool,
    pub root: Mat4,
    /// Índice en `MapScene::models` de la malla 0 del archivo.
    pub base: usize,
    pub skinned: Vec<gltf_scene::SkinnedMesh>,
    /// Instancias rígidas (sin piel): posición en `MapScene::instances` y nodo que la mueve.
    pub rigid: Vec<(usize, GltfInstance)>,
}

/// Mapa cargado y subido a la GPU.
pub struct MapScene {
    pub name: String,
    /// Banderas equivalentes de la directiva `look` del .dmap (se añaden a la línea de órdenes solo si no las trae).
    pub look_args: Vec<String>,
    pub env: Env,
    pub camera: CamDesc,
    pub models: Vec<Model>,
    /// (índice en `models`, matriz de mundo).
    pub instances: Vec<(usize, Mat4)>,
    /// Modelos con huesos (índice en `models`): se dibujan sin matriz de instancia (la raíz va en la paleta).
    pub skinned_models: Vec<usize>,
    pub anims: Vec<MapAnim>,
    pub terrain: Option<Terrain>,
    pub spawns: Vec<MapSpawn>,
    pub triggers: Vec<MapTrigger>,
    /// Luces puntuales y focos (entidades `light` y nodos glTF `Light_*`).
    pub lights: Vec<Light>,
    /// Triángulos de colisión en mundo (terreno + primitivas + modelos/colliders marcados).
    pub col_positions: Vec<[f32; 3]>,
    pub col_indices: Vec<u32>,
    /// Modelos de colisión compartidos (espacio local): un BVH por modelo en el motor de colisión.
    pub col_models: Vec<(Vec<[f32; 3]>, Vec<u32>)>,
    /// Instancias de `col_models`: transformada de mundo por columnas `[columna][fila]`.
    pub col_instances: Vec<ColInstance>,
    /// Lo que no se pudo cargar o traducir.
    pub warnings: Vec<String>,
}

impl MapScene {
    /// Línea de órdenes + banderas de `look` del mapa para las claves que la línea de órdenes no trae.
    pub fn args_with_look(&self, cli: &[String]) -> Vec<String> {
        let mut a = cli.to_vec();
        for kv in self.look_args.chunks(2) {
            if !cli.iter().any(|x| x == &kv[0]) {
                a.extend(kv.iter().cloned());
            }
        }
        a
    }

    /// Instancias para `Renderer::render_scene`.
    pub fn render_instances(&self) -> Vec<Instance<'_>> {
        let rigid = self.instances.iter().map(|(i, m)| Instance { model: &self.models[*i], xf: Some(*m) });
        rigid.chain(self.skinned_models.iter().map(|i| Instance { model: &self.models[*i], xf: None })).collect()
    }

    /// Avanza las animaciones glTF del mapa al tiempo `t` (segundos): escribe paletas y matrices de las instancias rígidas.
    pub fn animate(&mut self, r: &Renderer, t: f32) {
        for a in &self.anims {
            let clip = a.clip.and_then(|c| a.scene.animations.get(c));
            let tt = match clip {
                Some(c) if a.looped => c.wrap_time(t * a.speed),
                Some(c) => (t * a.speed).clamp(0.0, c.duration),
                None => 0.0,
            };
            gltf_scene::pose_models(r, &a.scene, &mut self.models, a.base, &a.skinned, clip, tt, a.root);
            if !a.rigid.is_empty() {
                let list: Vec<GltfInstance> = a.rigid.iter().map(|(_, g)| g.clone()).collect();
                for ((k, _), m) in a.rigid.iter().zip(gltf_scene::pose_instances(&a.scene, &list, clip, tt, a.root)) {
                    self.instances[*k].1 = m;
                }
            }
        }
    }
    /// Altura del suelo (0 si no hay terreno).
    pub fn ground(&self, x: f32, z: f32) -> f32 {
        self.terrain.as_ref().map_or(0.0, |t| t.height(x, z))
    }
    /// Cámara del mapa (orbital, como en `render_scene`).
    pub fn camera(&self) -> crate::Camera {
        let c = self.camera;
        let (yaw, pitch) = (c.yaw.to_radians(), c.pitch.to_radians());
        let dir = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
        crate::Camera { eye: c.target + dir * c.dist, target: c.target, near: (c.dist * 0.02).max(0.1), far: c.dist * 6.0, fov_y: c.fov.to_radians(), projection: Default::default(), roll: 0.0 }
    }
}

fn g3(v: math::Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}
fn gm(m: &math::Mat4) -> Mat4 {
    Mat4::from_cols_array(&m.0)
}

/// Números de un prop `args`; el texto que no sea número se devuelve en el segundo vector.
fn args_of(e: &world::Entity) -> Vec<&str> {
    e.prop("args").unwrap_or("").split_whitespace().collect()
}
fn nums(a: &[&str]) -> Result<Vec<f32>, String> {
    a.iter().map(|s| s.parse::<f32>().map_err(|_| format!("número inválido `{s}`"))).collect()
}

/// Caja (12 triángulos) con semi-extensiones `h`, transformada por `m`.
pub fn box_triangles(h: Vec3, m: Mat4) -> (Vec<[f32; 3]>, Vec<u32>) {
    let pos: Vec<[f32; 3]> = (0..8).map(|i| m.transform_point3(Vec3::new(if i & 1 == 0 { -h.x } else { h.x }, if i & 2 == 0 { -h.y } else { h.y }, if i & 4 == 0 { -h.z } else { h.z })).to_array()).collect();
    const F: [[u32; 4]; 6] = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let idx = F.iter().flat_map(|f| [f[0], f[1], f[2], f[0], f[2], f[3]]).collect();
    (pos, idx)
}

/// Esfera UV de baja resolución (colisión).
fn sphere_triangles(r: f32, m: Mat4) -> (Vec<[f32; 3]>, Vec<u32>) {
    let (nu, nv) = (16u32, 8u32);
    let mut pos = Vec::new();
    for j in 0..=nv {
        let th = std::f32::consts::PI * j as f32 / nv as f32;
        for i in 0..nu {
            let ph = std::f32::consts::TAU * i as f32 / nu as f32;
            pos.push(m.transform_point3(Vec3::new(th.sin() * ph.cos(), th.cos(), th.sin() * ph.sin()) * r).to_array());
        }
    }
    let mut idx = Vec::new();
    for j in 0..nv {
        for i in 0..nu {
            let (a, b) = (j * nu + i, j * nu + (i + 1) % nu);
            let (c, d) = (a + nu, b + nu);
            idx.extend([a, b, c, b, d, c]);
        }
    }
    (pos, idx)
}

/// Sube (una sola vez) un `.geom` del juego y devuelve su índice en `models`.
fn game_model(r: &mut Renderer, assets: &mut Assets, cache: &mut HashMap<String, Option<usize>>, models: &mut Vec<Model>, name: &str) -> Option<usize> {
    if let Some(&i) = cache.get(name) {
        return i;
    }
    let idx = assets.read(name).and_then(|d| {
        let g = geom::Geom::parse(&d)?;
        let md = r.load_model(&g, assets);
        if !md.textures_missing.is_empty() {
            println!("{name}: sin textura {:?}", md.textures_missing);
        }
        models.push(md);
        Some(models.len() - 1)
    });
    cache.insert(name.to_string(), idx);
    idx
}

/// Instancia de un modelo de colisión compartido.
#[derive(Clone, Debug)]
pub struct ColInstance {
    pub model: usize,
    pub to_world: [[f32; 4]; 4],
    pub id: u32,
}

/// Registra (con caché por `key`) la geometría local de un glTF para colisión; None si queda vacía.
fn col_model(models: &mut Vec<(Vec<[f32; 3]>, Vec<u32>)>, cache: &mut HashMap<String, Option<usize>>, key: String, sc: &gltf::Scene, pick: impl FnMut(&str) -> bool) -> Option<usize> {
    *cache.entry(key).or_insert_with(|| {
        let g = gltf_scene::world_triangles(sc, Mat4::IDENTITY, pick);
        if g.1.is_empty() {
            return None;
        }
        models.push(g);
        Some(models.len() - 1)
    })
}

struct Col {
    pos: Vec<[f32; 3]>,
    idx: Vec<u32>,
}
impl Col {
    fn add(&mut self, (p, i): (Vec<[f32; 3]>, Vec<u32>)) {
        let base = self.pos.len() as u32;
        self.pos.extend(p);
        self.idx.extend(i.into_iter().map(|x| x + base));
    }
}

/// Carga el mapa. `base_dir` resuelve las rutas de los glTF. Los fallos parciales van a `warnings`.
pub fn load_map(r: &mut Renderer, assets: &mut Assets, w: &World, base_dir: &Path) -> MapScene {
    let mut warnings: Vec<String> = Vec::new();
    // --- entorno
    let mut env = Env { clear: g3(w.env.sky).to_array(), ..Env::default() };
    if let Some(f) = &w.env.fog {
        env.fog_color = g3(f.color).to_array();
        env.fog_start = f.near;
        env.fog_end = f.far;
        if f.density > 0.0 {
            // niebla exponencial uniforme (sin caída con la altura) en lugar de la de altura por defecto
            env.lighting.height_density = f.density;
            env.lighting.height_falloff = 0.0;
        }
    }
    if let Some(s) = &w.env.sun {
        env.light_dir = [s.dir.x, s.dir.y, s.dir.z, s.intensity];
        if s.color != math::Vec3::ONE {
            for k in 0..3 {
                env.lighting.sun_color[k] *= [s.color.x, s.color.y, s.color.z][k];
            }
        }
    }
    if let Some(a) = &w.env.ambient {
        env.sky = g3(a.sky).to_array();
        env.ground = g3(a.ground).to_array();
    }
    let camera = w.camera.as_ref().map_or(CamDesc { yaw: 20.0, pitch: 50.0, dist: 60.0, fov: 40.0, target: Vec3::ZERO }, |c| CamDesc { yaw: c.yaw, pitch: c.pitch, dist: c.dist, fov: c.fov, target: g3(c.target) });

    // --- terreno y sus modificadores (primera pasada)
    let mut terrain: Option<Terrain> = None;
    let mut tex: [String; 3] = ["grass_01_c".into(), "soil_01_c".into(), "soil_01_c".into()];
    let mut keepouts: Vec<[f32; 3]> = Vec::new();
    for e in &w.entities {
        if let Kind::Custom { tag } = &e.kind {
            if tag == "proc:terrain" {
                let a = args_of(e);
                match nums(&a[..a.len().min(5)]) {
                    Ok(v) if v.len() == 5 && a.len() >= 7 => {
                        terrain = Some(Terrain::new(v[0], v[1] as usize, v[2] as u32, v[3], v[4]));
                        tex = [a[5].into(), a[6].into(), a.get(7).unwrap_or(&a[6]).to_string()];
                    }
                    _ => warnings.push(format!("{}: proc:terrain necesita `mitad res semilla amp tile tex1 tex2 [tex3]`", e.name)),
                }
            }
        }
    }
    for e in &w.entities {
        let Kind::Custom { tag } = &e.kind else { continue };
        let Some(sub) = tag.strip_prefix("proc:") else { continue };
        if !matches!(sub, "plateau" | "pond" | "path" | "patch" | "keepout") {
            continue;
        }
        let v = match nums(&args_of(e)) {
            Ok(v) => v,
            Err(m) => {
                warnings.push(format!("{}: {m}", e.name));
                continue;
            }
        };
        if sub == "keepout" {
            if v.len() >= 3 { keepouts.push([v[0], v[1], v[2]]) } else { warnings.push(format!("{}: keepout = x z radio", e.name)) }
            continue;
        }
        let Some(t) = terrain.as_mut() else {
            warnings.push(format!("{}: `{tag}` sin proc:terrain; se ignora", e.name));
            continue;
        };
        match (sub, v.len()) {
            ("pond", n) if n >= 6 => t.pond = Some(Pond { cx: v[0], cz: v[1], rx: v[2], rz: v[3], depth: v[4], level: v[5] }),
            ("plateau", n) if n >= 6 => t.plateaus.push(Plateau { x0: v[0], z0: v[1], x1: v[2], z1: v[3], h: v[4], edge: v[5] }),
            ("path", n) if n >= 5 && n % 2 == 1 => {
                t.path_width = v[0];
                t.path = v[1..].chunks(2).map(|c| [c[0], c[1]]).collect();
            }
            ("patch", n) if n >= 3 => t.patches.push([v[0], v[1], v[2]]),
            _ => warnings.push(format!("{}: argumentos inválidos para `{tag}`", e.name)),
        }
    }

    let mut models: Vec<Model> = Vec::new();
    let mut instances: Vec<(usize, Mat4)> = Vec::new();
    let mut skinned_models: Vec<usize> = Vec::new();
    let mut anims: Vec<MapAnim> = Vec::new();
    let mut col = Col { pos: vec![], idx: vec![] };
    let mut col_models: Vec<(Vec<[f32; 3]>, Vec<u32>)> = Vec::new();
    let mut col_cache: HashMap<String, Option<usize>> = HashMap::new();
    let mut col_instances: Vec<ColInstance> = Vec::new();
    let ground = |x: f32, z: f32| terrain.as_ref().map_or(0.0, |t| t.height(x, z));

    if let Some(t) = &terrain {
        let (v, idx) = t.build();
        col.add((v.iter().map(|x| x.pos).collect(), strip_to_tris(&idx).into_iter().flatten().collect()));
        let mat = ProcMaterial { textures: tex.clone().map(Some), terrain: true, ..Default::default() };
        models.push(r.upload_mesh(assets, v, &idx, &mat));
        instances.push((models.len() - 1, Mat4::IDENTITY));
        if let Some((v, idx)) = t.water_mesh() {
            let mat = ProcMaterial { color: [0.10, 0.30, 0.42, 0.78], blend: Blend::Alpha, ..Default::default() };
            models.push(r.upload_mesh(assets, v, &idx, &mat));
            instances.push((models.len() - 1, Mat4::IDENTITY));
        }
    }

    // --- segunda pasada: el resto de entidades, en orden
    let skip_prev = r.skip_untextured;
    r.skip_untextured = true; // mallas auxiliares sin textura del juego (hide_*, volúmenes)
    let mut game_cache: HashMap<String, Option<usize>> = HashMap::new();
    let mut gltf_cache: HashMap<String, Option<(usize, Vec<GltfInstance>, gltf::Scene)>> = HashMap::new();
    let (mut spawns, mut triggers) = (Vec::new(), Vec::new());
    let mut lights: Vec<Light> = Vec::new();
    // la matriz de mundo de la entidad; `snap ground` sustituye la Y del origen por la altura del terreno
    let place = |e: &world::Entity| -> Mat4 {
        let mut m = gm(&w.world_matrix(&e.name).unwrap_or(e.local_matrix()));
        if e.prop("snap") == Some("ground") {
            m.w_axis.y = ground(m.w_axis.x, m.w_axis.z);
        }
        m
    };
    for e in &w.entities {
        match &e.kind {
            Kind::Model { path } => {
                let m = place(e);
                let collide = e.prop("collide");
                if let Some(name) = path.strip_prefix("game:") {
                    let idx = game_model(r, assets, &mut game_cache, &mut models, name);
                    match idx {
                        Some(i) => instances.push((i, m)),
                        None => warnings.push(format!("{}: {name} no existe en los .mvgl", e.name)),
                    }
                    if matches!(collide, Some("mesh") | Some("col")) {
                        warnings.push(format!("{}: collide en modelos del juego no implementado", e.name));
                    }
                } else {
                    let full = base_dir.join(path);
                    let mut key = full.to_string_lossy().to_string();
                    if e.anim.is_some() {
                        // las entidades animadas no comparten modelo: cada una lleva su paleta
                        key = format!("{key}#anim#{}", e.name);
                    }
                    let ent = gltf_cache.entry(key).or_insert_with(|| match gltf::Gltf::load(&full) {
                        Ok(sc) => {
                            let gmod = r.load_gltf(&sc, GltfOptions::default());
                            let base = models.len();
                            models.extend(gmod.meshes);
                            Some((base, gmod.instances, sc))
                        }
                        Err(err) => {
                            warnings.push(format!("{}: {}: {err}", e.name, full.display()));
                            None
                        }
                    });
                    let Some((base, insts, sc)) = ent else { continue };
                    let mut rigid = Vec::new();
                    for gi in insts.iter() {
                        if gi.skin.is_some() && e.anim.is_some() {
                            skinned_models.push(*base + gi.mesh);
                        } else {
                            if e.anim.is_some() {
                                rigid.push((instances.len(), gi.clone()));
                            }
                            instances.push((*base + gi.mesh, m * gi.xf));
                        }
                    }
                    if let Some(an) = &e.anim {
                        let clip = match an.clip.as_str() {
                            "*" => (!sc.animations.is_empty()).then_some(0),
                            c => sc.animations.iter().position(|x| x.name == c).or_else(|| c.parse::<usize>().ok().filter(|&i| i < sc.animations.len())),
                        };
                        if clip.is_none() {
                            warnings.push(format!("{}: animación '{}' no existe en {}", e.name, an.clip, full.display()));
                        }
                        let skinned: Vec<gltf_scene::SkinnedMesh> = insts.iter().filter_map(|g| g.skin.map(|s| gltf_scene::SkinnedMesh { mesh: g.mesh, skin: s, bind_aabb: models[*base + g.mesh].caster_aabb })).collect();
                        let lite = gltf::Scene { nodes: sc.nodes.clone(), roots: sc.roots.clone(), skins: sc.skins.clone(), animations: sc.animations.clone(), matrices_transposed: sc.matrices_transposed, ..Default::default() };
                        anims.push(MapAnim { entity: e.name.clone(), scene: lite, clip, speed: an.speed, looped: an.looped, root: m, base: *base, skinned, rigid });
                    }
                    let shared = match collide {
                        Some("none") => None,
                        Some("mesh") => col_model(&mut col_models, &mut col_cache, format!("{}|mesh", full.display()), sc, |_| true),
                        _ => col_model(&mut col_models, &mut col_cache, format!("{}|col", full.display()), sc, gltf_scene::is_collision_name),
                    };
                    if let Some(model) = shared {
                        let id = col_instances.len() as u32;
                        col_instances.push(ColInstance { model, to_world: m.to_cols_array_2d(), id });
                    }
                    for n in sc.nodes.iter().filter(|n| n.name.starts_with("Spawn_")) {
                        let nm = m * Mat4::from_cols_array_2d(&n.world);
                        let f = nm.transform_vector3(Vec3::Z);
                        spawns.push(MapSpawn { name: format!("{}/{}", e.name, n.name), pos: nm.w_axis.truncate(), yaw: f.x.atan2(f.z) });
                    }
                    for n in sc.nodes.iter().filter(|n| n.name.starts_with("Light_")) {
                        let nm = m * Mat4::from_cols_array_2d(&n.world);
                        let ex = n.extras.as_ref();
                        let num = |k: &str, d: f32| ex.and_then(|v| v.get(k)).and_then(|x| x.as_f64()).map_or(d, |x| x as f32);
                        let col = ex.and_then(|v| v.get("color")).and_then(|c| c.as_array()).map_or(Vec3::ONE, |c| {
                            let g = |i: usize| c.get(i).and_then(|x| x.as_f64()).unwrap_or(1.0) as f32;
                            Vec3::new(g(0), g(1), g(2))
                        });
                        let (pos, radius, intensity) = (nm.w_axis.truncate(), num("radius", 10.0), num("intensity", 1.0));
                        let angle = num("angle", 0.0);
                        lights.push(if angle > 0.0 { Light::spot(pos, nm.transform_vector3(-Vec3::Z), col, intensity, radius, num("inner", angle * 0.75), angle) } else { Light::point(pos, col, intensity, radius) });
                    }
                }
            }
            Kind::Custom { tag } => {
                let Some(sub) = tag.strip_prefix("proc:") else {
                    // `custom emitter`: punto sin geometría que usan otras capas (p. ej. audio con `prop sound`)
                    if tag == "emitter" {
                        continue;
                    }
                    warnings.push(format!("{}: tipo custom `{tag}` desconocido; se ignora", e.name));
                    continue;
                };
                let kind = match sub {
                    "box" => Some((PrimKind::Box, 3)),
                    "roof" => Some((PrimKind::Roof, 4)),
                    "arch" => Some((PrimKind::Arch, 3)),
                    "cyl" => Some((PrimKind::Cyl, 2)),
                    "panel" => Some((PrimKind::Panel, 3)),
                    _ => None,
                };
                if let Some((kind, nd)) = kind {
                    let v = match nums(&args_of(e)) {
                        Ok(v) if v.len() >= nd => v,
                        _ => {
                            warnings.push(format!("{}: `{tag}` necesita {nd} dimensiones [+ r g b]", e.name));
                            continue;
                        }
                    };
                    let color = if v.len() >= nd + 3 { [v[nd], v[nd + 1], v[nd + 2], 1.0] } else { [1.0; 4] };
                    let mb = scene::prim_mesh(kind, &v[..nd]);
                    let Ok(strip) = mb.to_strip() else {
                        warnings.push(format!("{}: primitiva demasiado grande", e.name));
                        continue;
                    };
                    let mat = ProcMaterial { textures: [e.prop("texture").map(String::from), None, None], color, ..Default::default() };
                    let m = place(e);
                    if e.prop("collide") != Some("no") {
                        col.add((mb.verts.iter().map(|x| m.transform_point3(Vec3::from(x.pos)).to_array()).collect(), mb.tris.iter().flatten().copied().collect()));
                    }
                    let md = r.upload_mesh(assets, mb.verts, &strip, &mat);
                    if !md.textures_missing.is_empty() {
                        warnings.push(format!("{}: textura {:?} no encontrada", e.name, md.textures_missing));
                    }
                    models.push(md);
                    instances.push((models.len() - 1, m));
                } else if sub == "scatter" {
                    let a = args_of(e);
                    let v = nums(a.get(1..).unwrap_or(&[]));
                    match (a.first(), v) {
                        (Some(name), Ok(v)) if v.len() >= 8 => {
                            let it = Item::Scatter { name: name.to_string(), x0: v[0], z0: v[1], x1: v[2], z1: v[3], count: v[4] as usize, seed: v[5] as u32, smin: v[6], smax: v[7] };
                            let pts = scene::expand_scatter(terrain.as_ref(), &keepouts, &it);
                            println!("scatter {name}: {} instancias", pts.len());
                            let idx = game_model(r, assets, &mut game_cache, &mut models, name);
                            match idx {
                                Some(i) => {
                                    for (x, z, rot, s) in pts {
                                        instances.push((i, Mat4::from_scale_rotation_translation(Vec3::splat(s), Quat::from_rotation_y(rot.to_radians()), Vec3::new(x, ground(x, z), z))));
                                    }
                                }
                                None => warnings.push(format!("{}: {name} no existe en los .mvgl", e.name)),
                            }
                        }
                        _ => warnings.push(format!("{}: proc:scatter = modelo x0 z0 x1 z1 cantidad semilla smin smax", e.name)),
                    }
                } else if !matches!(sub, "terrain" | "plateau" | "pond" | "path" | "patch" | "keepout") {
                    warnings.push(format!("{}: `{tag}` no soportado; se ignora", e.name));
                }
            }
            Kind::Light { kind, color, intensity, radius, angle } => {
                let m = place(e);
                let pos = m.w_axis.truncate();
                let col = g3(*color);
                lights.push(match kind {
                    world::LightKind::Point => Light::point(pos, col, *intensity, *radius),
                    world::LightKind::Spot => {
                        let dir = match nums(&e.prop("dir").unwrap_or("").split_whitespace().collect::<Vec<_>>()) {
                            Ok(v) if v.len() == 3 => Vec3::new(v[0], v[1], v[2]),
                            _ => m.transform_vector3(-Vec3::Z),
                        };
                        let inner = e.prop("inner").and_then(|s| s.parse().ok()).unwrap_or(angle * 0.75);
                        Light::spot(pos, dir, col, *intensity, *radius, inner, *angle)
                    }
                });
            }
            Kind::Spawn => {
                let m = place(e);
                let f = m.transform_vector3(Vec3::Z);
                spawns.push(MapSpawn { name: e.name.clone(), pos: m.w_axis.truncate(), yaw: f.x.atan2(f.z) });
            }
            Kind::Trigger { half, event } => {
                let m = place(e);
                let (s, q, t) = m.to_scale_rotation_translation();
                triggers.push(MapTrigger { name: e.name.clone(), event: event.clone(), center: t, half: g3(*half) * s, rot: q });
            }
            Kind::Collider(shape) => {
                let m = place(e);
                match shape {
                    Shape::Box(h) => col.add(box_triangles(g3(*h), m)),
                    Shape::Sphere(rad) => col.add(sphere_triangles(*rad, m)),
                    Shape::Mesh(p) => match gltf::Gltf::load(base_dir.join(p)) {
                        Ok(sc) => {
                            if let Some(model) = col_model(&mut col_models, &mut col_cache, format!("{}|mesh", base_dir.join(p).display()), &sc, |_| true) {
                                let id = col_instances.len() as u32;
                                col_instances.push(ColInstance { model, to_world: m.to_cols_array_2d(), id });
                            }
                        }
                        Err(err) => warnings.push(format!("{}: collider mesh {p}: {err}", e.name)),
                    },
                }
            }
        }
    }
    r.skip_untextured = skip_prev;
    let mut look_args: Vec<String> = w.env.look.map_or(Vec::new(), |l| vec!["--exposure".into(), l[0].to_string(), "--saturation".into(), l[1].to_string(), "--contrast".into(), l[2].to_string(), "--bloom".into(), l[3].to_string()]);
    if w.env.look.is_some() && w.env.look_quality != 0 {
        look_args.extend(["--quality".into(), w.env.look_quality.to_string()]);
    }
    let mut ms = MapScene { name: w.name.clone(), look_args, env, camera, models, instances, skinned_models, anims, terrain, spawns, triggers, lights, col_positions: col.pos, col_indices: col.idx, col_models, col_instances, warnings };
    ms.animate(r, 0.0);
    ms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caja_tiene_12_triangulos_y_respeta_la_matriz() {
        let (p, i) = box_triangles(Vec3::new(1.0, 2.0, 3.0), Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)));
        assert_eq!((p.len(), i.len()), (8, 36));
        assert!(p.iter().all(|v| v[0] >= 9.0 && v[0] <= 11.0 && v[1].abs() <= 2.0));
    }

    #[test]
    fn luces_del_dmap() {
        let w = World::parse("dmap 1\nname t\nfog 0.5 0.5 0.5 10 50 0.02\n\nentity l light point\n  pos 1 2 3\n  color 1 0.5 0.25\n  intensity 7\n  radius 5\n\nentity f light spot\n  prop dir 0 0 -2\n  angle 30\n  prop inner 10\n").unwrap();
        let mut r = match Renderer::new() {
            Ok(r) => r,
            Err(_) => return, // sin GPU (CI)
        };
        let mut a = Assets::open_gamedata("/nonexistent").unwrap();
        let m = load_map(&mut r, &mut a, &w, Path::new("."));
        assert_eq!(m.lights.len(), 2);
        assert_eq!((m.lights[0].pos, m.lights[0].intensity, m.lights[0].radius), (Vec3::new(1.0, 2.0, 3.0), 7.0, 5.0));
        assert_eq!((m.lights[1].dir, m.lights[1].inner_deg, m.lights[1].outer_deg), (-Vec3::Z, 10.0, 30.0));
        assert_eq!((m.env.lighting.height_density, m.env.lighting.height_falloff), (0.02, 0.0));
    }

    #[test]
    fn trigger_orientado() {
        let t = MapTrigger { name: "t".into(), event: "e".into(), center: Vec3::new(5.0, 0.0, 0.0), half: Vec3::new(2.0, 1.0, 0.5), rot: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2) };
        // girado 90 grados: la semi-extensión larga (2) apunta a lo largo de Z
        assert!(t.contains(Vec3::new(5.0, 0.0, 1.5)));
        assert!(!t.contains(Vec3::new(6.5, 0.0, 0.0)));
    }

    #[test]
    fn esfera_colision_dentro_del_radio() {
        let (p, i) = sphere_triangles(2.0, Mat4::IDENTITY);
        assert!(!i.is_empty() && p.iter().all(|v| (Vec3::from(*v).length() - 2.0).abs() < 1e-4));
    }
}
