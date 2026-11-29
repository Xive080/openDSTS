//! Simulación CPU determinista: instancias de efecto con handle, emisión continua y por ráfagas,
//! integración (gravedad, arrastre, giro), curvas por vida y subemisores. Misma semilla + mismos `dt` = mismo resultado.
use crate::def::*;
use crate::rng::{basis, in_cone, Rng};
use glam::{Mat4, Vec3};
use std::collections::BTreeMap;

/// Tope de instancias de efecto vivas (incluye subemisores).
pub const MAX_INSTANCES: usize = 512;
/// Tope global de partículas vivas.
pub const MAX_PARTICLES: usize = 200_000;
/// Mayor `dt` que se simula de una vez; más se recorta (pausas, depuración).
pub const MAX_DT: f32 = 0.25;

/// Referencia a una instancia de efecto. Con generación: un handle viejo nunca toca otra instancia.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Handle {
    index: u32,
    gen: u32,
}

/// Un billboard listo para dibujar (espacio mundo). Mismo diseño que `render::ParticleSprite`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub pos: [f32; 3],
    pub size: f32,
    /// Rotación en radianes alrededor del eje de mirada.
    pub rot: f32,
    pub color: [f32; 4],
    /// Rectángulo del atlas `[u0, v0, u1, v1]`.
    pub uv: [f32; 4],
    pub vel: [f32; 3],
    /// 0 = billboard normal; > 0 = alargado según la velocidad.
    pub stretch: f32,
}

/// Sprites con el mismo modo de mezcla y textura.
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteBatch {
    pub blend: Blend,
    pub texture: Option<String>,
    pub sprites: Vec<Sprite>,
}

/// Lo mínimo que un juego necesita: lanzar un efecto, hacer que siga a algo y pararlo.
pub trait ParticleHost {
    fn spawn_effect(&mut self, name: &str, pos: Vec3) -> Result<Handle, String>;
    /// Mueve la instancia (seguir a un objeto). `false` si ya no existe.
    fn follow(&mut self, h: Handle, xf: Mat4) -> bool;
    /// Deja de emitir; las partículas vivas terminan su vida.
    fn stop_effect(&mut self, h: Handle) -> bool;
}

#[derive(Clone, Debug)]
struct P {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
    size: f32,
    rot: f32,
    spin: f32,
    frame: u32,
}

struct Inst {
    def: usize,
    xf: Mat4,
    time: f32,
    next_burst: usize,
    carry: f32,
    emitting: bool,
    ps: Vec<P>,
    rng: Rng,
}

pub struct ParticleSystem {
    lib: Library,
    names: Vec<String>,
    slots: Vec<Option<Inst>>,
    gens: Vec<u32>,
    free: Vec<usize>,
    seed: u64,
    counter: u64,
    live: usize,
}

impl ParticleSystem {
    pub fn new(lib: Library, seed: u64) -> ParticleSystem {
        let names = lib.names().map(str::to_string).collect();
        ParticleSystem { lib, names, slots: vec![], gens: vec![], free: vec![], seed, counter: 0, live: 0 }
    }
    pub fn library(&self) -> &Library { &self.lib }
    /// Partículas vivas en total.
    pub fn particle_count(&self) -> usize { self.live }
    /// Instancias de efecto vivas.
    pub fn instance_count(&self) -> usize { self.slots.iter().flatten().count() }

    /// Lanza `name` con la transformación `xf` (forma y direcciones locales del emisor).
    pub fn spawn(&mut self, name: &str, xf: Mat4) -> Result<Handle, String> {
        let def = self.names.iter().position(|n| n == name).ok_or_else(|| format!("efecto `{name}` desconocido"))?;
        if !xf.is_finite() {
            return Err("transformación no finita".into());
        }
        self.add(def, xf).ok_or_else(|| format!("demasiadas instancias de efecto (máx. {MAX_INSTANCES})"))
    }
    pub fn spawn_at(&mut self, name: &str, pos: Vec3) -> Result<Handle, String> {
        self.spawn(name, Mat4::from_translation(pos))
    }

    fn add(&mut self, def: usize, xf: Mat4) -> Option<Handle> {
        if self.instance_count() >= MAX_INSTANCES {
            return None;
        }
        self.counter += 1;
        let rng = Rng::new(self.seed.wrapping_add(self.counter.wrapping_mul(0xD1B5_4A32_D192_ED03)));
        let inst = Inst { def, xf, time: 0.0, next_burst: 0, carry: 0.0, emitting: true, ps: vec![], rng };
        let i = match self.free.pop() {
            Some(i) => {
                self.slots[i] = Some(inst);
                i
            }
            None => {
                self.slots.push(Some(inst));
                self.gens.push(0);
                self.slots.len() - 1
            }
        };
        Some(Handle { index: i as u32, gen: self.gens[i] })
    }

    fn inst(&mut self, h: Handle) -> Option<&mut Inst> {
        let i = h.index as usize;
        if self.gens.get(i) == Some(&h.gen) { self.slots[i].as_mut() } else { None }
    }
    pub fn is_alive(&self, h: Handle) -> bool {
        let i = h.index as usize;
        self.gens.get(i) == Some(&h.gen) && self.slots[i].is_some()
    }
    /// ¿Sigue emitiendo? (`false` tras `stop` o al acabar `duration`.)
    pub fn is_emitting(&self, h: Handle) -> bool {
        self.is_alive(h) && self.slots[h.index as usize].as_ref().is_some_and(|i| i.emitting)
    }
    pub fn set_transform(&mut self, h: Handle, xf: Mat4) -> bool {
        match self.inst(h) {
            Some(i) if xf.is_finite() => {
                i.xf = xf;
                true
            }
            _ => false,
        }
    }
    /// Deja de emitir; la instancia desaparece cuando mueran sus partículas.
    pub fn stop(&mut self, h: Handle) -> bool {
        self.inst(h).map(|i| i.emitting = false).is_some()
    }
    /// Elimina la instancia y sus partículas al instante.
    pub fn kill(&mut self, h: Handle) -> bool {
        if !self.is_alive(h) {
            return false;
        }
        self.release(h.index as usize);
        true
    }
    pub fn clear(&mut self) {
        for i in 0..self.slots.len() {
            if self.slots[i].is_some() {
                self.release(i);
            }
        }
    }
    fn release(&mut self, i: usize) {
        if let Some(inst) = self.slots[i].take() {
            self.live -= inst.ps.len();
            self.gens[i] = self.gens[i].wrapping_add(1);
            self.free.push(i);
        }
    }

    /// Avanza `dt` segundos (se recorta a [`MAX_DT`]; negativos y no finitos se ignoran).
    pub fn update(&mut self, dt: f32) {
        if !(dt > 0.0) || !dt.is_finite() {
            return;
        }
        let dt = dt.min(MAX_DT);
        let mut children: Vec<(usize, Vec3)> = vec![];
        for i in 0..self.slots.len() {
            let Some(mut inst) = self.slots[i].take() else { continue };
            let def = &self.lib.effects[&self.names[inst.def]];
            self.live -= inst.ps.len();
            let room = MAX_PARTICLES.saturating_sub(self.live);
            step_inst(&mut inst, def, dt, room, &self.names, &self.lib, &mut children);
            self.live += inst.ps.len();
            if !inst.emitting && inst.ps.is_empty() {
                self.gens[i] = self.gens[i].wrapping_add(1);
                self.free.push(i);
            } else {
                self.slots[i] = Some(inst);
            }
        }
        for (def, pos) in children {
            let _ = self.add(def, Mat4::from_translation(pos));
        }
    }

    /// Sprites agrupados por (mezcla, textura), en orden estable (mezcla, nombre de textura) y, dentro de cada grupo, por
    /// instancia (orden de creación de huecos) y partícula (orden de emisión). Nada depende de punteros.
    pub fn batches(&self) -> Vec<SpriteBatch> {
        let mut m: BTreeMap<(Blend, Option<String>), Vec<Sprite>> = BTreeMap::new();
        for inst in self.slots.iter().flatten() {
            let def = &self.lib.effects[&self.names[inst.def]];
            if inst.ps.is_empty() {
                continue;
            }
            let out = m.entry((def.blend, def.texture.clone())).or_default();
            let n = def.atlas.0 * def.atlas.1;
            for p in &inst.ps {
                let t = (p.age / p.life).clamp(0.0, 1.0);
                let k = def.color_curve.sample(t);
                let color = [0, 1, 2, 3].map(|c| def.color[c] * k[c]);
                let frame = match def.frame_mode {
                    FrameMode::Random => p.frame,
                    FrameMode::OverLife => ((t * n as f32) as u32).min(n - 1),
                };
                let (cols, rows) = (def.atlas.0 as f32, def.atlas.1 as f32);
                let (c, r) = ((frame % def.atlas.0) as f32, (frame / def.atlas.0) as f32);
                let (pos, vel) = match def.space {
                    Space::World => (p.pos, p.vel),
                    Space::Local => (inst.xf.transform_point3(p.pos), inst.xf.transform_vector3(p.vel)),
                };
                let stretch = if def.stretch > 0.0 { def.stretch } else { 0.0 };
                out.push(Sprite {
                    pos: pos.to_array(),
                    size: p.size * def.size_curve.sample(t),
                    rot: p.rot.to_radians(),
                    color,
                    uv: [c / cols, r / rows, (c + 1.0) / cols, (r + 1.0) / rows],
                    vel: vel.to_array(),
                    stretch,
                });
            }
        }
        m.into_iter().map(|((blend, texture), sprites)| SpriteBatch { blend, texture, sprites }).collect()
    }
}

impl ParticleHost for ParticleSystem {
    fn spawn_effect(&mut self, name: &str, pos: Vec3) -> Result<Handle, String> { self.spawn_at(name, pos) }
    fn follow(&mut self, h: Handle, xf: Mat4) -> bool { self.set_transform(h, xf) }
    fn stop_effect(&mut self, h: Handle) -> bool { self.stop(h) }
}

fn step_inst(inst: &mut Inst, def: &EffectDef, dt: f32, mut room: usize, names: &[String], lib: &Library, children: &mut Vec<(usize, Vec3)>) {
    // 1) partículas existentes
    let decay = (-def.drag * dt).exp();
    let mut dead: Vec<Vec3> = vec![];
    inst.ps.retain_mut(|p| {
        if advance(p, def, dt, decay) {
            true
        } else {
            dead.push(p.pos);
            false
        }
    });
    queue_children(inst, def, &dead, names, lib, children);
    // `room` excluye a esta instancia: las que ya tiene tambien cuentan contra el tope global
    room = room.saturating_sub(inst.ps.len());
    // 2) emisión nueva (con edad parcial para que no salgan a golpes)
    if inst.emitting {
        let mut fresh: Vec<(f32, bool)> = vec![]; // (edad al final del paso)
        let (mut t, mut left, mut off) = (inst.time, dt, 0.0f32);
        let mut guard = 0;
        while left > 0.0 && inst.emitting && guard < 1000 {
            guard += 1;
            let end = if def.duration > 0.0 { def.duration } else { f32::INFINITY };
            let seg = left.min(end - t).max(0.0);
            // ráfagas dentro de [t, t+seg)
            while let Some(&(bt, n)) = def.bursts.get(inst.next_burst) {
                if bt >= t + seg && !(seg == 0.0 && bt == t) {
                    break;
                }
                inst.next_burst += 1;
                for _ in 0..n {
                    fresh.push((dt - (off + (bt - t).max(0.0)), false));
                }
            }
            if def.rate > 0.0 && seg > 0.0 {
                let c0 = inst.carry;
                let total = c0 + def.rate * seg;
                let n = total.floor();
                for j in 1..=(n as u32) {
                    fresh.push((dt - (off + ((j as f32 - c0) / def.rate).clamp(0.0, seg)), true));
                }
                inst.carry = total - n;
            }
            t += seg;
            off += seg;
            left -= seg;
            if def.duration > 0.0 && t >= def.duration - 1e-6 {
                if def.looping {
                    t = 0.0;
                    inst.next_burst = 0;
                } else {
                    inst.emitting = false;
                }
            }
            if seg == 0.0 && left > 0.0 && !def.looping {
                break;
            }
        }
        inst.time = t;
        // sin tasa continua ni bucle, cuando se han disparado todas las ráfagas no queda nada que emitir
        if def.rate <= 0.0 && !def.looping && inst.next_burst >= def.bursts.len() {
            inst.emitting = false;
        }
        let free = (def.max as usize).saturating_sub(inst.ps.len()).min(room);
        for (age, _) in fresh.into_iter().take(free) {
            let mut p = spawn_particle(inst, def);
            let age = age.clamp(0.0, p.life);
            if age > 0.0 {
                let alive = advance(&mut p, def, age, (-def.drag * age).exp());
                if !alive {
                    let pos = p.pos;
                    queue_children(inst, def, &[pos], names, lib, children);
                    continue;
                }
            }
            inst.ps.push(p);
            room = room.saturating_sub(1);
        }
    }
}

fn queue_children(inst: &Inst, def: &EffectDef, dead: &[Vec3], names: &[String], _lib: &Library, children: &mut Vec<(usize, Vec3)>) {
    let Some((target, n)) = &def.on_death else { return };
    let Some(ti) = names.iter().position(|x| x == target) else { return };
    for &pos in dead {
        let w = if def.space == Space::Local { inst.xf.transform_point3(pos) } else { pos };
        for _ in 0..*n {
            if children.len() >= MAX_INSTANCES {
                return;
            }
            children.push((ti, w));
        }
    }
}

/// Integra una partícula `dt`; `false` si ha cumplido su vida.
fn advance(p: &mut P, def: &EffectDef, dt: f32, decay: f32) -> bool {
    p.vel += def.gravity * dt;
    p.vel *= decay;
    p.pos += p.vel * dt;
    p.rot += p.spin * dt;
    p.age += dt;
    p.age < p.life
}

fn spawn_particle(inst: &mut Inst, def: &EffectDef) -> P {
    let rng = &mut inst.rng;
    let axis = def.dir.normalize_or(Vec3::Y);
    let (local_pos, dir) = match def.shape {
        Shape::Point => (Vec3::ZERO, None),
        Shape::Box(s) => (Vec3::new(rng.range(-0.5, 0.5), rng.range(-0.5, 0.5), rng.range(-0.5, 0.5)) * s, None),
        Shape::Sphere { radius, shell } => (if shell { rng.unit() } else { rng.in_sphere() } * radius, None),
        Shape::Cone { angle, radius } => {
            let (u, v) = basis(axis);
            let (x, y) = rng.in_disc();
            (u * (x * radius) + v * (y * radius), Some(in_cone(rng, axis, angle.to_radians())))
        }
    };
    let dir = match dir {
        Some(d) => d,
        None if def.radial => {
            if local_pos.length() > 1e-6 { local_pos.normalize() } else { rng.unit() }
        }
        None => in_cone(rng, axis, def.spread.to_radians()),
    };
    let speed = rng.range(def.speed.min, def.speed.max);
    let (lpos, lvel) = (local_pos, dir * speed);
    let (pos, vel) = match def.space {
        Space::World => (inst.xf.transform_point3(lpos), inst.xf.transform_vector3(lvel)),
        Space::Local => (lpos, lvel),
    };
    let n = def.atlas.0 * def.atlas.1;
    P {
        pos,
        vel,
        age: 0.0,
        life: rng.range(def.life.min, def.life.max).max(1e-3),
        size: rng.range(def.size.min, def.size.max),
        rot: rng.range(def.rot.min, def.rot.max),
        spin: rng.range(def.spin.min, def.spin.max),
        frame: rng.below(n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sys(txt: &str) -> ParticleSystem {
        ParticleSystem::new(Library::parse(&format!("particles 1\n{txt}")).unwrap(), 42)
    }
    fn run(s: &mut ParticleSystem, secs: f32, dt: f32) {
        for _ in 0..(secs / dt).round() as usize {
            s.update(dt);
        }
    }
    const RATE: &str = "effect a\n rate 100\n life 1\nend\n";

    #[test]
    fn continuo_cuenta_aproximada() {
        let mut s = sys(RATE);
        let h = s.spawn_at("a", Vec3::ZERO).unwrap();
        run(&mut s, 0.5, 1.0 / 60.0);
        // 100/s durante 0,5 s con vida 1 s: ~50 vivas
        assert!((48..=52).contains(&s.particle_count()), "{}", s.particle_count());
        run(&mut s, 2.0, 1.0 / 60.0);
        assert!((98..=102).contains(&s.particle_count()), "{}", s.particle_count());
        assert!(s.is_alive(h) && s.is_emitting(h));
    }

    #[test]
    fn independiente_del_dt() {
        let cuenta = |dt| {
            let mut s = sys(RATE);
            s.spawn_at("a", Vec3::ZERO).unwrap();
            run(&mut s, 3.0, dt);
            s.particle_count() as i32
        };
        assert!((cuenta(1.0 / 30.0) - cuenta(1.0 / 144.0)).abs() <= 2);
    }

    #[test]
    fn rafaga_unica_y_fin() {
        let mut s = sys("effect b\n burst 0 20\n life 0.5\n duration 1\nend\n");
        let h = s.spawn_at("b", Vec3::ZERO).unwrap();
        s.update(0.016);
        assert_eq!(s.particle_count(), 20);
        run(&mut s, 1.5, 0.016);
        assert_eq!(s.particle_count(), 0);
        assert!(!s.is_alive(h), "al acabar la emisión y morir todo, la instancia se libera");
    }

    #[test]
    fn rafaga_en_tiempo() {
        let mut s = sys("effect b\n burst 0.3 7\n life 5\nend\n");
        s.spawn_at("b", Vec3::ZERO).unwrap();
        run(&mut s, 0.25, 0.05);
        assert_eq!(s.particle_count(), 0);
        run(&mut s, 0.1, 0.05);
        assert_eq!(s.particle_count(), 7);
        run(&mut s, 2.0, 0.05);
        assert_eq!(s.particle_count(), 7, "una ráfaga no se repite sin loop");
    }

    #[test]
    fn bucle_repite_rafagas() {
        let mut s = sys("effect b\n burst 0 10\n life 100\n duration 1\n loop 1\nend\n");
        s.spawn_at("b", Vec3::ZERO).unwrap();
        run(&mut s, 3.5, 0.05);
        assert_eq!(s.particle_count(), 40);
    }

    #[test]
    fn parar_deja_morir() {
        let mut s = sys(RATE);
        let h = s.spawn_at("a", Vec3::ZERO).unwrap();
        run(&mut s, 1.0, 0.02);
        assert!(s.stop(h));
        let n = s.particle_count();
        s.update(0.02);
        assert!(s.particle_count() <= n);
        assert!(!s.is_emitting(h) && s.is_alive(h));
        run(&mut s, 1.5, 0.02);
        assert_eq!(s.particle_count(), 0);
        assert!(!s.is_alive(h));
        assert!(!s.stop(h) && !s.kill(h) && !s.set_transform(h, Mat4::IDENTITY));
    }

    #[test]
    fn kill_y_generacion() {
        let mut s = sys(RATE);
        let h1 = s.spawn_at("a", Vec3::ZERO).unwrap();
        run(&mut s, 0.3, 0.02);
        assert!(s.kill(h1));
        assert_eq!(s.particle_count(), 0);
        let h2 = s.spawn_at("a", Vec3::ZERO).unwrap();
        assert_ne!(h1, h2);
        assert!(!s.is_alive(h1) && s.is_alive(h2));
        assert!(!s.stop(h1), "un handle viejo no puede parar la instancia nueva");
        assert!(s.is_emitting(h2));
    }

    #[test]
    fn seguir_transform() {
        let mut s = sys("effect a\n rate 200\n life 10\n space local\nend\n");
        let h = s.spawn_at("a", Vec3::ZERO).unwrap();
        run(&mut s, 0.2, 0.02);
        s.follow(h, Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0)));
        let b = s.batches();
        assert!(b[0].sprites.iter().all(|p| (p.pos[0] - 5.0).abs() < 1e-4), "en espacio local todo sigue al emisor");
        let mut w = sys("effect a\n rate 200\n life 10\nend\n");
        let h = w.spawn_at("a", Vec3::ZERO).unwrap();
        run(&mut w, 0.2, 0.02);
        w.follow(h, Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0)));
        assert!(w.batches()[0].sprites.iter().all(|p| p.pos[0].abs() < 1e-4), "en mundo lo ya emitido se queda");
        run(&mut w, 0.1, 0.02);
        assert!(w.batches()[0].sprites.iter().any(|p| (p.pos[0] - 5.0).abs() < 1e-4));
    }

    #[test]
    fn determinista_por_semilla() {
        let lib = "effect a\n shape sphere 1\n rate 80\n speed 1 3\n spread 40\n life 0.5 2\n size 0.1 0.4\n rot 0 360\n spin -90 90\n gravity 0 -9.8 0\nend\n";
        let go = |seed| {
            let mut s = ParticleSystem::new(Library::parse(&format!("particles 1\n{lib}")).unwrap(), seed);
            s.spawn_at("a", Vec3::ONE).unwrap();
            run(&mut s, 1.7, 1.0 / 60.0);
            s.batches()
        };
        assert_eq!(go(5), go(5));
        assert_ne!(go(5), go(6));
    }

    #[test]
    fn gravedad_y_arrastre() {
        let mut s = sys("effect g\n burst 0 1\n life 10\n speed 0\n gravity 0 -10 0\nend\n");
        s.spawn_at("g", Vec3::ZERO).unwrap();
        run(&mut s, 1.0, 0.01);
        let y = s.batches()[0].sprites[0].pos[1];
        assert!((-5.6..=-4.4).contains(&y), "y={y}");
        let mut d = sys("effect g\n burst 0 1\n life 10\n speed 10\n dir 1 0 0\n drag 5\nend\n");
        d.spawn_at("g", Vec3::ZERO).unwrap();
        run(&mut d, 3.0, 0.01);
        let x = d.batches()[0].sprites[0].pos[0];
        assert!((1.8..=2.1).contains(&x), "con drag 5 el recorrido tiende a v0/drag = 2, x={x}");
    }

    #[test]
    fn formas() {
        let en = |shape: &str, f: &dyn Fn(Vec3) -> bool| {
            let mut s = sys(&format!("effect a\n shape {shape}\n burst 0 300\n life 9\nend\n"));
            s.spawn_at("a", Vec3::ZERO).unwrap();
            s.update(0.01);
            let b = s.batches();
            assert_eq!(b[0].sprites.len(), 300);
            assert!(b[0].sprites.iter().all(|p| f(Vec3::from(p.pos))), "{shape}");
        };
        en("point", &|p| p.length() < 1e-5);
        en("box 2 4 6", &|p| p.x.abs() <= 1.0001 && p.y.abs() <= 2.0001 && p.z.abs() <= 3.0001);
        en("sphere 2", &|p| p.length() <= 2.0001);
        en("sphere 2 shell", &|p| (p.length() - 2.0).abs() < 1e-3);
        en("cone 30 0.5", &|p| p.y.abs() < 1e-3 && p.length() <= 0.5001);
    }

    #[test]
    fn velocidad_cono_y_radial() {
        let mut s = sys("effect a\n shape cone 20 0\n burst 0 200\n speed 2\n life 9\nend\n");
        s.spawn_at("a", Vec3::ZERO).unwrap();
        s.update(1e-4);
        for p in &s.batches()[0].sprites {
            let v = Vec3::from(p.vel);
            assert!((v.length() - 2.0).abs() < 1e-3);
            assert!(v.normalize().dot(Vec3::Y) >= 20f32.to_radians().cos() - 1e-3);
        }
        let mut r = sys("effect a\n shape sphere 1 shell\n radial 1\n burst 0 100\n speed 1\n life 9\nend\n");
        r.spawn_at("a", Vec3::ZERO).unwrap();
        r.update(1e-4);
        for p in &r.batches()[0].sprites {
            assert!(Vec3::from(p.pos).normalize().dot(Vec3::from(p.vel).normalize()) > 0.999);
        }
    }

    #[test]
    fn transform_rota_emision() {
        let mut s = sys("effect a\n burst 0 10\n speed 1\n dir 0 1 0\n life 9\nend\n");
        let xf = Mat4::from_rotation_z(-std::f32::consts::FRAC_PI_2); // Y local -> +X
        s.spawn("a", xf).unwrap();
        s.update(1e-4);
        for p in &s.batches()[0].sprites {
            assert!(p.vel[0] > 0.99 && p.vel[1].abs() < 1e-3);
        }
    }

    #[test]
    fn curvas_en_sprites() {
        let mut s = sys("effect a\n burst 0 1\n life 1\n size 1\n size_curve 0:0 1:2\n color 1 1 1 1\n color_curve 0:1,1,1,0 1:1,1,1,1\nend\n");
        s.spawn_at("a", Vec3::ZERO).unwrap();
        run(&mut s, 0.5, 0.01);
        let p = s.batches()[0].sprites[0];
        assert!((p.size - 1.0).abs() < 0.05, "{}", p.size);
        assert!((p.color[3] - 0.5).abs() < 0.05);
    }

    #[test]
    fn atlas_uv() {
        let mut s = sys("effect a\n burst 0 50\n life 9\n atlas 2 2 random\nend\n");
        s.spawn_at("a", Vec3::ZERO).unwrap();
        s.update(0.01);
        let mut vistos = std::collections::BTreeSet::new();
        for p in &s.batches()[0].sprites {
            assert!(p.uv[2] - p.uv[0] == 0.5 && p.uv[3] - p.uv[1] == 0.5);
            vistos.insert(((p.uv[0] * 2.0) as u32, (p.uv[1] * 2.0) as u32));
        }
        assert_eq!(vistos.len(), 4);
        let mut l = sys("effect a\n burst 0 1\n life 1\n atlas 4 1 life\nend\n");
        l.spawn_at("a", Vec3::ZERO).unwrap();
        l.update(0.01);
        assert_eq!(l.batches()[0].sprites[0].uv[0], 0.0);
        run(&mut l, 0.8, 0.01);
        assert_eq!(l.batches()[0].sprites[0].uv[0], 0.75);
    }

    #[test]
    fn lotes_ordenados_y_estables() {
        let mut s = sys("effect z\n burst 0 2\n life 9\n blend additive\n texture b\nend\neffect y\n burst 0 2\n life 9\n texture a\nend\neffect x\n burst 0 2\n life 9\nend\neffect w\n burst 0 2\n life 9\n texture a\nend\n");
        for n in ["z", "y", "x", "w"] {
            s.spawn_at(n, Vec3::ZERO).unwrap();
        }
        s.update(0.01);
        let b = s.batches();
        let claves: Vec<_> = b.iter().map(|x| (x.blend, x.texture.clone(), x.sprites.len())).collect();
        assert_eq!(claves, vec![(Blend::Alpha, None, 2), (Blend::Alpha, Some("a".into()), 4), (Blend::Additive, Some("b".into()), 2)]);
        assert_eq!(s.batches(), b);
    }

    #[test]
    fn subemisor_al_morir() {
        let mut s = sys("effect padre\n burst 0 3\n life 0.2\n on_death hijo 2\nend\neffect hijo\n burst 0 5\n life 0.3\nend\n");
        s.spawn_at("padre", Vec3::ZERO).unwrap();
        run(&mut s, 0.19, 0.01);
        assert_eq!(s.instance_count(), 1);
        run(&mut s, 0.03, 0.01);
        assert_eq!(s.instance_count(), 6, "3x2 hijos; el padre ya se liberó");
        run(&mut s, 0.02, 0.01);
        assert_eq!(s.particle_count(), 30);
        run(&mut s, 1.0, 0.01);
        assert_eq!(s.instance_count(), 0);
    }

    #[test]
    fn topes() {
        let mut s = sys("effect a\n rate 20000\n life 100\n max 50\nend\n");
        s.spawn_at("a", Vec3::ZERO).unwrap();
        run(&mut s, 1.0, 0.05);
        assert_eq!(s.particle_count(), 50);
        let mut m = sys(RATE);
        for _ in 0..MAX_INSTANCES {
            m.spawn_at("a", Vec3::ZERO).unwrap();
        }
        assert!(m.spawn_at("a", Vec3::ZERO).unwrap_err().contains("demasiadas"));
        m.clear();
        assert_eq!(m.instance_count(), 0);
        assert!(m.spawn_at("a", Vec3::ZERO).is_ok());
    }

    #[test]
    fn hijos_on_death_respetan_el_tope() {
        let mut s = sys("effect a
 rate 20000
 life 2
 max 100000
 on_death b 5
end
effect b
 burst 0 20
 life 3
end
");
        for _ in 0..100 {
            s.spawn_at("a", Vec3::ZERO).unwrap();
        }
        let mut peak = 0;
        for _ in 0..(8.0 / 0.05) as usize {
            s.update(0.05);
            peak = peak.max(s.particle_count());
        }
        assert!(peak <= MAX_PARTICLES, "pico {peak}");
        assert!(peak > 100_000);
    }

    #[test]
    fn entradas_invalidas() {
        let mut s = sys(RATE);
        assert!(s.spawn_at("nope", Vec3::ZERO).unwrap_err().contains("desconocido"));
        assert!(s.spawn("a", Mat4::from_translation(Vec3::new(f32::NAN, 0.0, 0.0))).is_err());
        let h = s.spawn_at("a", Vec3::ZERO).unwrap();
        assert!(!s.set_transform(h, Mat4::from_scale(Vec3::splat(f32::INFINITY))));
        for dt in [f32::NAN, -1.0, 0.0, f32::INFINITY] {
            s.update(dt);
        }
        assert_eq!(s.particle_count(), 0);
        s.update(100.0); // se recorta a MAX_DT
        assert!(s.particle_count() <= 30);
        assert!(s.batches().iter().all(|b| b.sprites.iter().all(|p| p.pos.iter().all(|v| v.is_finite()))));
    }

    #[test]
    fn host_trait() {
        fn lanza(h: &mut dyn ParticleHost) -> Handle {
            let a = h.spawn_effect("a", Vec3::X).unwrap();
            assert!(h.follow(a, Mat4::from_translation(Vec3::Y)));
            assert!(h.stop_effect(a));
            a
        }
        let mut s = sys(RATE);
        let h = lanza(&mut s);
        assert!(s.is_alive(h));
    }
}
