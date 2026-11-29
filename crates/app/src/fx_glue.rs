//! Efectos, navegación, parámetros de animación e idioma desde los guiones de eventos.
//!
//! `Fx` agrupa los subsistemas opcionales de una sesión (cada uno tras su feature: `particles`, `nav`, `i18n`) y
//! `FxHost` envuelve al anfitrión de eventos para ejecutar los comandos de `events::fx_cmds`:
//! `particles`, `particles_stop`, `npc_goto`, `anim_param` y `lang`. Sin la feature correspondiente el comando se
//! acepta y avisa (`AVISO`) en vez de fallar, de modo que el mismo guion sirve con cualquier compilación.
//!
//! Banderas (detrás del mapa):
//! - `--particles fichero.particles`: biblioteca de efectos (`particles 1`). Cualquier entidad con `prop particles
//!   NOMBRE` emite ese efecto desde su posición desde que carga el mapa.
//! - `--nav` / `--nav-debug`: hornea la rejilla de navegación del mapa; las entidades `custom npc` pasan a ser NPCs
//!   (cilindros provisionales) que `npc_goto` mueve por la malla. `--nav-debug` dibuja celdas bloqueadas (rojo) y de coste (amarillo).
//! - `--lang CODIGO` y `--strings DIR`: textos por clave (`say Quien $clave`), ver [`I18nHost`].
use events::fx_cmds::{parse_fx, FxAt, FxCmd, ParamVal};
use events::{Answer, EventHost, Reply};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

pub type FxLink = Rc<RefCell<Rc<RefCell<Fx>>>>;

/// Estado de efectos de una sesión.
#[derive(Default)]
pub struct Fx {
    pub errors: Vec<String>,
    ready: Vec<u64>,
    /// Posiciones de las entidades del mapa (fijas).
    pub positions: HashMap<String, [f32; 3]>,
    /// Animadores registrados por entidad; los parámetros sin animador se guardan en `params`.
    pub animators: HashMap<String, anim::Animator>,
    pub params: BTreeMap<(String, String), f32>,
    #[cfg(feature = "particles")]
    pub particles: Option<ParticlesState>,
    #[cfg(feature = "nav")]
    pub nav: Option<NavState>,
}

impl Fx {
    pub fn new(world: &world::World) -> Fx {
        let mut fx = Fx::default();
        for e in &world.entities {
            let m = world.world_matrix(&e.name).unwrap_or(e.local_matrix());
            fx.positions.insert(e.name.clone(), [m.0[12], m.0[13], m.0[14]]);
        }
        fx
    }
    pub fn take_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.errors)
    }
    pub fn take_ready(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.ready)
    }
    /// Posición actual de una entidad (un NPC manda sobre la del mapa).
    pub fn position_of(&self, name: &str) -> Option<[f32; 3]> {
        #[cfg(feature = "nav")]
        if let Some(p) = self.nav.as_ref().and_then(|n| n.npc_pos(name)) {
            return Some(p);
        }
        self.positions.get(name).copied()
    }
    /// Escribe un parámetro del grafo de animación de `entity`.
    pub fn set_param(&mut self, entity: &str, param: &str, v: &ParamVal) {
        if let Some(a) = self.animators.get_mut(entity) {
            let r = match v {
                ParamVal::Num(x) => a.set_float(param, *x),
                ParamVal::Bool(b) => a.set_bool(param, *b),
                ParamVal::Trigger => a.trigger(param),
            };
            if let Err(e) = r {
                self.errors.push(format!("anim_param {entity} {param}: {e}"));
            }
        } else if self.positions.contains_key(entity) || self.has_npc(entity) {
            let x = match v {
                ParamVal::Num(x) => *x,
                ParamVal::Bool(b) => *b as u8 as f32,
                ParamVal::Trigger => 1.0,
            };
            self.params.insert((entity.to_string(), param.to_string()), x);
        } else {
            self.errors.push(format!("anim_param: entidad desconocida '{entity}'"));
        }
    }
    fn has_npc(&self, _n: &str) -> bool {
        #[cfg(feature = "nav")]
        if let Some(n) = &self.nav {
            return n.npc_pos(_n).is_some();
        }
        false
    }
    /// Avanza partículas y NPCs `dt` segundos.
    #[allow(unused_variables)]
    pub fn update(&mut self, dt: f32) {
        for a in self.animators.values_mut() {
            a.update(dt);
        }
        #[cfg(feature = "nav")]
        if let Some(n) = &mut self.nav {
            let done = n.update(dt);
            self.ready.extend(done);
            let w = std::mem::take(&mut n.warnings);
            self.errors.extend(w);
        }
        #[cfg(feature = "particles")]
        if let Some(p) = &mut self.particles {
            p.sys.update(dt);
        }
    }
    fn exec(&mut self, id: u64, c: FxCmd) -> bool {
        match c {
            FxCmd::Particles { name, at } => {
                let pos = match &at {
                    FxAt::Point(p) => Some(*p),
                    FxAt::Origin => Some([0.0; 3]),
                    FxAt::Entity(e) => self.position_of(e),
                };
                match pos {
                    None => self.errors.push(format!("particles {name}: entidad desconocida")),
                    Some(_p) => {
                        #[cfg(feature = "particles")]
                        match &mut self.particles {
                            Some(s) => {
                                if let Err(e) = s.launch(&name, _p) {
                                    self.errors.push(format!("particles: {e}"));
                                }
                            }
                            None => self.errors.push("particles: no hay biblioteca (--particles fichero)".into()),
                        }
                        #[cfg(not(feature = "particles"))]
                        self.errors.push(format!("particles {name}: compilado sin la feature `particles`"));
                    }
                }
                false
            }
            FxCmd::ParticlesStop { name: _name } => {
                #[cfg(feature = "particles")]
                if let Some(s) = &mut self.particles {
                    s.stop(_name.as_deref());
                }
                false
            }
            FxCmd::Goto { entity: _entity, to: _to, wait: _wait } => {
                #[cfg(feature = "nav")]
                match &mut self.nav {
                    Some(n) => match n.goto(&_entity, _to, if _wait { Some(id) } else { None }) {
                        Ok(waiting) => return waiting,
                        Err(e) => self.errors.push(format!("npc_goto {_entity}: {e}")),
                    },
                    None => self.errors.push("npc_goto: sin navegación (--nav)".into()),
                }
                #[cfg(not(feature = "nav"))]
                self.errors.push("npc_goto: compilado sin la feature `nav`".into());
                let _ = id;
                false
            }
            FxCmd::AnimParam { entity, param, value } => {
                self.set_param(&entity, &param, &value);
                false
            }
            FxCmd::Lang { code } => {
                self.errors.push(format!("lang {code}: sin gestor de idioma"));
                false
            }
        }
    }
}

// ------------------------------------------------------------------ partículas

#[cfg(feature = "particles")]
pub struct ParticlesState {
    pub sys: particles::ParticleSystem,
    launched: Vec<(String, particles::Handle)>,
}
#[cfg(feature = "particles")]
impl ParticlesState {
    pub fn new(lib: particles::Library, seed: u64) -> ParticlesState {
        ParticlesState { sys: particles::ParticleSystem::new(lib, seed), launched: Vec::new() }
    }
    pub fn load(path: &str, seed: u64) -> Result<ParticlesState, String> {
        let src = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        Ok(Self::new(particles::Library::parse(&src).map_err(|e| format!("{path}: {e}"))?, seed))
    }
    pub fn launch(&mut self, name: &str, pos: [f32; 3]) -> Result<(), String> {
        let h = self.sys.spawn_at(name, glam::Vec3::from(pos))?;
        self.launched.retain(|(_, h)| self.sys.is_alive(*h));
        self.launched.push((name.to_string(), h));
        Ok(())
    }
    pub fn stop(&mut self, name: Option<&str>) {
        for (n, h) in &self.launched {
            if name.map_or(true, |x| x == n) {
                self.sys.stop(*h);
            }
        }
    }
    /// Lotes listos para `Renderer::set_particles`.
    pub fn render_batches(&self) -> Vec<render::ParticleBatch> {
        self.sys
            .batches()
            .into_iter()
            .map(|b| render::ParticleBatch {
                blend: match b.blend {
                    particles::Blend::Alpha => render::ParticleBlend::Alpha,
                    particles::Blend::Additive => render::ParticleBlend::Additive,
                },
                // las texturas por nombre las resuelve el juego; sin ellas se dibuja el disco suave
                texture: None,
                sprites: b
                    .sprites
                    .iter()
                    .map(|s| render::ParticleSprite { pos: s.pos, size: s.size, rot: s.rot, color: s.color, uv: s.uv, vel: s.vel, stretch: s.stretch })
                    .collect(),
            })
            .collect()
    }
}

/// Entidades con `prop particles NOMBRE`: `(entidad, efecto, posición)`.
pub fn particle_emitters(w: &world::World) -> Vec<(String, String, [f32; 3])> {
    w.entities
        .iter()
        .filter_map(|e| {
            let n = e.prop("particles")?;
            let m = w.world_matrix(&e.name).unwrap_or(e.local_matrix());
            Some((e.name.clone(), n.to_string(), [m.0[12], m.0[13], m.0[14]]))
        })
        .collect()
}

// ------------------------------------------------------------------ navegación

/// Segundos sin acercarse al destino antes de abandonar un `npc_goto`.
pub const DEFAULT_STALL_SECS: f32 = 5.0;

#[cfg(feature = "nav")]
pub struct Npc {
    pub name: String,
    pub yaw: f32,
    wait: Option<u64>,
    idx: usize,
    /// Mejor distancia al destino vista y segundos sin mejorarla.
    best: f32,
    stalled: f32,
}
#[cfg(feature = "nav")]
pub struct NavState {
    pub grid: nav::NavGrid,
    pf: nav::Pathfinder,
    pub crowd: nav::Crowd,
    pub npcs: Vec<Npc>,
    /// Segundos sin acercarse al destino tras los que un `npc_goto` se abandona (guion liberado con aviso).
    pub stall_secs: f32,
    /// Avisos pendientes (los recoge `Fx::update`).
    pub warnings: Vec<String>,
}
#[cfg(feature = "nav")]
impl NavState {
    /// Hornea el mapa y crea un agente por entidad `custom npc` (prop `speed` opcional en m/s).
    pub fn new(w: &world::World) -> Result<NavState, String> {
        let grid = nav::bake_world(w, &nav::BakeParams::default()).map_err(|e| e.to_string())?;
        let mut crowd = nav::Crowd::new();
        let mut npcs = Vec::new();
        for e in &w.entities {
            if !matches!(&e.kind, world::Kind::Custom { tag } if tag == "npc") {
                continue;
            }
            let m = w.world_matrix(&e.name).unwrap_or(e.local_matrix());
            let at = [m.0[12], m.0[13], m.0[14]];
            let at = grid.nearest_point(at, 8).unwrap_or(at);
            let speed = e.prop_f32("speed").filter(|v| v.is_finite() && *v > 0.0).unwrap_or(2.0);
            let idx = crowd.add(at, nav::AgentParams { max_speed: speed, ..Default::default() });
            npcs.push(Npc { name: e.name.clone(), yaw: 0.0, wait: None, idx, best: f32::INFINITY, stalled: 0.0 });
        }
        Ok(NavState { grid, pf: nav::Pathfinder::new(), crowd, npcs, stall_secs: DEFAULT_STALL_SECS, warnings: Vec::new() })
    }
    pub fn npc_pos(&self, name: &str) -> Option<[f32; 3]> {
        self.npcs.iter().find(|n| n.name == name).map(|n| self.crowd.agents[n.idx].pos)
    }
    /// Manda al NPC a `to`. `Ok(true)` si el guion debe esperar su llegada.
    pub fn goto(&mut self, name: &str, to: [f32; 3], wait: Option<u64>) -> Result<bool, String> {
        let k = self.npcs.iter().position(|n| n.name == name).ok_or_else(|| format!("'{name}' no es un NPC (entidad `custom npc`)"))?;
        // un goto nuevo suelta al guion que esperaba el anterior
        let idx = self.npcs[k].idx;
        let opts = nav::PathOpts { allow_partial: true, ..Default::default() };
        // un destino dentro de un obstaculo se proyecta al punto navegable mas cercano
        let to = if self.grid.is_walkable_at(to[0], to[2]) { to } else { self.grid.nearest_point(to, 32).ok_or_else(|| "destino sin punto navegable cercano".to_string())? };
        self.crowd.move_to(idx, to, &mut self.pf, &self.grid, &opts).map_err(|e| e.to_string())?;
        self.npcs[k].wait = wait;
        self.npcs[k].best = f32::INFINITY;
        self.npcs[k].stalled = 0.0;
        Ok(wait.is_some())
    }
    /// Avanza; devuelve los ids de `npc_goto` que terminaron (llegada o bloqueo).
    pub fn update(&mut self, dt: f32) -> Vec<u64> {
        let dt = dt.clamp(0.0, 0.1);
        self.crowd.update(dt, &self.grid);
        let mut done = Vec::new();
        for n in &mut self.npcs {
            let a = &mut self.crowd.agents[n.idx];
            if a.vel[0].abs() + a.vel[1].abs() > 0.05 {
                n.yaw = a.vel[0].atan2(a.vel[1]);
            }
            if matches!(a.state, nav::AgentState::Arrived | nav::AgentState::Blocked | nav::AgentState::Idle) {
                if let Some(id) = n.wait.take() {
                    done.push(id);
                }
            } else if n.wait.is_some() {
                // vigilante: sin acercarse al destino durante `stall_secs` se abandona
                let d = a.goal().map_or(0.0, |g| ((g[0] - a.pos[0]).powi(2) + (g[2] - a.pos[2]).powi(2)).sqrt());
                if d < n.best - 0.05 {
                    n.best = d;
                    n.stalled = 0.0;
                } else {
                    n.stalled += dt;
                }
                if n.stalled >= self.stall_secs {
                    a.stop();
                    self.warnings.push(format!("AVISO npc_goto {}: no avanza hacia el destino ({:.1} s); se detiene y el guion continua", n.name, self.stall_secs));
                    if let Some(id) = n.wait.take() {
                        done.push(id);
                    }
                }
            }
        }
        done
    }
    /// Celdas bloqueadas y su borde navegable (rojo) y celdas con coste (amarillo) para `--nav-debug`.
    pub fn debug_draw(&self) -> render::debug_draw::DebugDraw {
        use render::debug_draw::{RED, YELLOW};
        let g = &self.grid;
        let mut d = render::debug_draw::DebugDraw::new();
        for j in 0..g.height_cells() {
            for i in 0..g.width() {
                let p = g.center3(i, j);
                // las celdas bloqueadas quedan dentro de la geometría (tapadas): se marca también el borde navegable
                let border = !g.walkable(i, j)
                    || [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)].iter().any(|(di, dj)| {
                        let (a, b) = (i as i32 + di, j as i32 + dj);
                        a >= 0 && b >= 0 && !g.walkable(a as usize, b as usize) && (a as usize) < g.width() && (b as usize) < g.height_cells()
                    });
                if border {
                    d.cross(glam::Vec3::new(p[0], p[1] + 0.08, p[2]), 0.14, RED);
                } else if g.weight(i, j) > 0 {
                    d.cross(glam::Vec3::new(p[0], p[1] + 0.08, p[2]), 0.14, YELLOW);
                }
            }
        }
        d
    }
}

// ------------------------------------------------------------------ anfitriones

/// Ejecuta los comandos de `events::fx_cmds`; el resto pasa al anfitrión interior.
pub struct FxHost<H: EventHost> {
    pub inner: H,
    link: FxLink,
}
impl<H: EventHost> FxHost<H> {
    pub fn new(inner: H, link: FxLink) -> Self {
        FxHost { inner, link }
    }
    fn fx(&self) -> Rc<RefCell<Fx>> {
        self.link.borrow().clone()
    }
}
impl<H: EventHost> EventHost for FxHost<H> {
    fn say(&mut self, id: u64, who: &str, text: &str) -> Reply {
        self.inner.say(id, who, text)
    }
    fn choice(&mut self, id: u64, prompt: &str, options: &[String]) -> Reply {
        self.inner.choice(id, prompt, options)
    }
    fn command(&mut self, id: u64, name: &str, args: &[String]) -> Reply {
        match parse_fx(name, args) {
            Ok(None) => self.inner.command(id, name, args),
            Ok(Some(FxCmd::Lang { code })) => {
                // `lang` lo atiende I18nHost (más afuera); si llega aquí no hay gestor
                self.fx().borrow_mut().errors.push(format!("lang {code}: sin textos (--strings DIR)"));
                Reply::Done
            }
            Ok(Some(c)) => {
                let fx = self.fx();
                let waits = fx.borrow_mut().exec(id, c);
                if waits { Reply::Later } else { Reply::Done }
            }
            Err(e) => {
                self.fx().borrow_mut().errors.push(e);
                Reply::Done
            }
        }
    }
    fn poll_answers(&mut self) -> Vec<(u64, Answer)> {
        let mut v = self.inner.poll_answers();
        v.extend(self.fx().borrow_mut().take_ready().into_iter().map(|id| (id, Answer::Done)));
        v
    }
    fn begin(&mut self, e: &str) {
        self.inner.begin(e)
    }
    fn end(&mut self, e: &str) {
        self.inner.end(e)
    }
    fn failed(&mut self, e: &str, l: usize, m: &str) {
        self.inner.failed(e, l, m)
    }
}

/// Textos por clave: `say Quien $clave` y `choice` con `$clave` se traducen con el idioma activo antes de llegar a la
/// interfaz; `lang CODIGO` cambia el idioma.
#[cfg(feature = "i18n")]
pub struct I18nHost<H: EventHost> {
    pub inner: H,
    pub i18n: i18n::I18n,
    /// Sesion de efectos: aqui van los avisos (`[fx]`).
    pub link: FxLink,
}
#[cfg(feature = "i18n")]
impl<H: EventHost> I18nHost<H> {
    fn tr(&self, s: &str) -> String {
        use i18n::Translate;
        if let Some(k) = s.strip_prefix('$') {
            if !k.is_empty() && !k.starts_with('$') && self.i18n.with(|c| c.raw(k).is_none()) {
                let lang = self.i18n.active();
                let fx = self.link.borrow().clone();
                fx.borrow_mut().errors.push(format!("clave de texto inexistente: '{k}' (idioma {lang})"));
            }
        }
        self.i18n.resolve(s)
    }
}
#[cfg(feature = "i18n")]
impl<H: EventHost> EventHost for I18nHost<H> {
    fn say(&mut self, id: u64, who: &str, text: &str) -> Reply {
        let (who, text) = (self.tr(who), self.tr(text));
        self.inner.say(id, &who, &text)
    }
    fn choice(&mut self, id: u64, prompt: &str, options: &[String]) -> Reply {
        let o: Vec<String> = options.iter().map(|s| self.tr(s)).collect();
        let p = self.tr(prompt);
        self.inner.choice(id, &p, &o)
    }
    fn command(&mut self, id: u64, name: &str, args: &[String]) -> Reply {
        if let Ok(Some(FxCmd::Lang { code })) = parse_fx(name, args) {
            if let Err(e) = self.i18n.set_language(&code) {
                let fx = self.link.borrow().clone();
                fx.borrow_mut().errors.push(format!("lang {code}: {e}"));
            }
            return Reply::Done;
        }
        self.inner.command(id, name, args)
    }
    fn poll_answers(&mut self) -> Vec<(u64, Answer)> {
        self.inner.poll_answers()
    }
    fn begin(&mut self, e: &str) {
        self.inner.begin(e)
    }
    fn end(&mut self, e: &str) {
        self.inner.end(e)
    }
    fn failed(&mut self, e: &str, l: usize, m: &str) {
        self.inner.failed(e, l, m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use events::TestHost;

    const MAPA: &str = "dmap 1\nname t\nentity ana custom npc\n  pos 0 0 0\nentity suelo custom proc:box\n  prop args 20 0.2 20\n  pos 0 -0.2 0\nentity horno custom emitter\n  pos 3 0 3\n  prop particles humo\n";
    fn link() -> FxLink {
        let w = world::World::parse(MAPA).unwrap();
        Rc::new(RefCell::new(Rc::new(RefCell::new(Fx::new(&w)))))
    }
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    #[test]
    fn emisores_del_mapa() {
        let w = world::World::parse(MAPA).unwrap();
        assert_eq!(particle_emitters(&w), vec![("horno".to_string(), "humo".to_string(), [3.0, 0.0, 3.0])]);
    }
    #[test]
    fn comandos_ajenos_pasan_y_los_malos_se_anotan() {
        let l = link();
        let mut h = FxHost::new(TestHost::new(), l.clone());
        assert_eq!(h.command(1, "play", &s(&["x"])), Reply::Done);
        assert_eq!(h.inner.log, vec!["cmd play x"]);
        assert_eq!(h.command(2, "particles", &s(&["humo", "en", "nadie"])), Reply::Done);
        assert_eq!(h.command(3, "particles", &s(&["humo", "1"])), Reply::Done);
        let fx = l.borrow().clone();
        let e = fx.borrow_mut().take_errors();
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(e[0].contains("desconocida"));
    }
    #[test]
    fn parametros_de_animacion_sin_animador() {
        let l = link();
        let mut h = FxHost::new(TestHost::new(), l.clone());
        h.command(1, "anim_param", &s(&["ana", "vel", "1.5"]));
        h.command(2, "anim_param", &s(&["nadie", "vel", "1"]));
        let fx = l.borrow().clone();
        assert_eq!(fx.borrow().params.get(&("ana".to_string(), "vel".to_string())), Some(&1.5));
        assert_eq!(fx.borrow_mut().take_errors().len(), 1);
    }
    #[cfg(feature = "nav")]
    #[test]
    fn npc_goto_espera_y_llega() {
        let w = world::World::parse(MAPA).unwrap();
        let mut fx = Fx::new(&w);
        fx.nav = Some(NavState::new(&w).unwrap());
        let l: FxLink = Rc::new(RefCell::new(Rc::new(RefCell::new(fx))));
        let mut h = FxHost::new(TestHost::new(), l.clone());
        assert_eq!(h.command(7, "npc_goto", &s(&["ana", "5", "0", "5"])), Reply::Later);
        let fx = l.borrow().clone();
        assert!(fx.borrow_mut().take_errors().is_empty());
        let mut got = Vec::new();
        for _ in 0..1200 {
            fx.borrow_mut().update(1.0 / 60.0);
            got = h.poll_answers();
            if !got.is_empty() {
                break;
            }
        }
        assert_eq!(got.len(), 1);
        let p = fx.borrow().position_of("ana").unwrap();
        assert!((p[0] - 5.0).abs() < 0.6 && (p[2] - 5.0).abs() < 0.6, "{p:?}");
        // un NPC inexistente da error y no espera
        assert_eq!(h.command(8, "npc_goto", &s(&["zzz", "1", "0", "1"])), Reply::Done);
        assert_eq!(fx.borrow_mut().take_errors().len(), 1);
    }
    #[cfg(feature = "nav")]
    #[test]
    fn npc_goto_dentro_de_obstaculo_no_cuelga() {
        let mapa = "dmap 1\nname t\nentity ana custom npc\n  pos 0 0 0\nentity suelo custom proc:box\n  prop args 20 0.2 20\n  pos 0 -0.2 0\nentity muro custom proc:box\n  prop args 3 2 3\n  pos 0 0 0\n";
        let w = world::World::parse(mapa).unwrap();
        let mut fx = Fx::new(&w);
        fx.nav = Some(NavState::new(&w).unwrap());
        let l: FxLink = Rc::new(RefCell::new(Rc::new(RefCell::new(fx))));
        let mut h = FxHost::new(TestHost::new(), l.clone());
        let r = h.command(7, "npc_goto", &s(&["ana", "0", "0", "0"]));
        let fx = l.borrow().clone();
        if r == Reply::Later {
            let mut got = Vec::new();
            for _ in 0..(20.0 * 60.0) as usize {
                fx.borrow_mut().update(1.0 / 60.0);
                got = h.poll_answers();
                if !got.is_empty() {
                    break;
                }
            }
            assert_eq!(got.len(), 1, "el guion sigue colgado");
        }
    }
    #[cfg(feature = "particles")]
    #[test]
    fn particulas_lanzar_y_parar() {
        let lib = particles::Library::parse("particles 1\neffect humo\n  rate 20\n  life 1\nend\n").unwrap_or_else(|e| panic!("{e}"));
        let w = world::World::parse(MAPA).unwrap();
        let mut fx = Fx::new(&w);
        fx.particles = Some(ParticlesState::new(lib, 1));
        let l: FxLink = Rc::new(RefCell::new(Rc::new(RefCell::new(fx))));
        let mut h = FxHost::new(TestHost::new(), l.clone());
        h.command(1, "particles", &s(&["humo", "en", "horno"]));
        let fx = l.borrow().clone();
        assert!(fx.borrow_mut().take_errors().is_empty());
        fx.borrow_mut().update(0.5);
        assert!(fx.borrow().particles.as_ref().unwrap().sys.particle_count() > 0);
        h.command(2, "particles_stop", &s(&["humo"]));
        for _ in 0..40 {
            fx.borrow_mut().update(0.1);
        }
        assert_eq!(fx.borrow().particles.as_ref().unwrap().sys.particle_count(), 0);
    }
}
