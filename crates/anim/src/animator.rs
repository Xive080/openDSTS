//! Ejecución del grafo: parámetros, máquina de estados por capa, crossfade, eventos y root motion.
use crate::blend::{weights_1d, weights_2d};
use crate::graph::*;
use crate::pose::{apply_additive, apply_override, blend_many, quat_inv, quat_norm, slerp};
use crate::{quat_mul, AnimError, Clip, Pose, Quat, Skeleton, Vec3};
use std::collections::HashMap;

/// Evento de animación disparado al cruzar su tiempo.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimEvent {
    pub layer: usize,
    pub state: String,
    pub name: String,
}

/// Movimiento de la raíz en este paso, en el espacio local del clip (el juego lo orienta con el personaje).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RootMotion {
    pub translation: Vec3,
    pub rotation: Quat,
}
impl RootMotion {
    pub const NONE: RootMotion = RootMotion { translation: [0.0; 3], rotation: [0.0, 0.0, 0.0, 1.0] };
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepResult {
    pub events: Vec<AnimEvent>,
    /// Solo de la capa 0.
    pub root: RootMotion,
}

enum BMotion {
    Clip(usize),
    B1 { param: usize, keys: Vec<f32>, clips: Vec<usize> },
    B2 { px: usize, py: usize, pts: Vec<[f32; 2]>, clips: Vec<usize> },
}
struct BState {
    motion: BMotion,
    speed_param: Option<usize>,
}
struct BTrans {
    from: Option<usize>,
    to: usize,
    dur: f32,
    exit: Option<f32>,
    conds: Vec<(usize, Op, f32)>,
}
struct BLayer {
    mask: Option<Vec<f32>>,
    default: usize,
    states: Vec<BState>,
    trans: Vec<BTrans>,
}

#[derive(Clone, Copy)]
struct StateRt {
    state: usize,
    /// Tiempo normalizado [0, 1].
    nt: f32,
    fresh: bool,
}
impl StateRt {
    fn new(state: usize) -> Self {
        StateRt { state, nt: 0.0, fresh: true }
    }
}
#[derive(Clone, Copy)]
struct TransRt {
    to: StateRt,
    elapsed: f32,
    duration: f32,
}
#[derive(Clone, Copy)]
struct LayerRt {
    cur: StateRt,
    trans: Option<TransRt>,
}

pub struct Animator {
    graph: Graph,
    skeleton: Skeleton,
    clips: Vec<Clip>,
    layers: Vec<BLayer>,
    pnames: HashMap<String, usize>,
    params: Vec<f32>,
    rt: Vec<LayerRt>,
    layer_w: Vec<f32>,
    root_joint: usize,
    pose: Vec<Pose>,
}

impl Animator {
    /// Enlaza el grafo con el esqueleto y la biblioteca de clips; todo nombre inexistente es un error.
    pub fn new(graph: Graph, skeleton: Skeleton, clips: Vec<Clip>) -> Result<Animator, AnimError> {
        graph.validate()?;
        if skeleton.is_empty() {
            return Err(AnimError::new("esqueleto vacío"));
        }
        let root_joint = match &graph.root {
            Some(r) => skeleton.index(r).ok_or_else(|| AnimError::new(format!("hueso raíz '{r}' no existe en el esqueleto")))?,
            None => 0,
        };
        let pnames: HashMap<String, usize> = graph.params.iter().enumerate().map(|(i, p)| (p.name.clone(), i)).collect();
        let clip_ix = |n: &str| clips.iter().position(|c| c.name == n).ok_or_else(|| AnimError::new(format!("clip '{n}' no está en la biblioteca")));
        let pix = |n: &str| pnames[n]; // validate() ya comprobó que existen
        let mut layers = vec![];
        for l in &graph.layers {
            let six = |n: &str| l.states.iter().position(|s| s.name == n).unwrap_or(0);
            let mut states = vec![];
            for s in &l.states {
                let motion = match &s.motion {
                    Motion::Clip(c) => BMotion::Clip(clip_ix(c)?),
                    Motion::Blend1D { param, entries } => BMotion::B1 {
                        param: pix(param),
                        keys: entries.iter().map(|e| e.0).collect(),
                        clips: entries.iter().map(|e| clip_ix(&e.1)).collect::<Result<_, _>>()?,
                    },
                    Motion::Blend2D { px, py, entries } => BMotion::B2 {
                        px: pix(px),
                        py: pix(py),
                        pts: entries.iter().map(|e| e.0).collect(),
                        clips: entries.iter().map(|e| clip_ix(&e.1)).collect::<Result<_, _>>()?,
                    },
                };
                states.push(BState { motion, speed_param: s.speed_param.as_deref().map(pix) });
            }
            let trans = l
                .transitions
                .iter()
                .map(|t| BTrans { from: t.from.as_deref().map(six), to: six(&t.to), dur: t.duration, exit: t.exit_time, conds: t.conditions.iter().map(|c| (pix(&c.param), c.op, c.value)).collect() })
                .collect();
            let mask = if l.mask.is_empty() { None } else { Some(skeleton.mask(&l.mask)?) };
            layers.push(BLayer { mask, default: six(&l.default_state), states, trans });
        }
        let rt = layers.iter().map(|l| LayerRt { cur: StateRt::new(l.default), trans: None }).collect();
        let layer_w = graph.layers.iter().map(|l| l.weight).collect();
        let params = graph.params.iter().map(|p| p.default).collect();
        let mut a = Animator { graph, skeleton, clips, layers, pnames, params, rt, layer_w, root_joint, pose: vec![] };
        a.pose = a.compose();
        Ok(a)
    }

    // ---- parámetros ----
    fn pidx(&self, name: &str) -> Result<usize, AnimError> {
        self.pnames.get(name).copied().ok_or_else(|| AnimError::new(format!("parámetro '{name}' no existe")))
    }
    pub fn set_float(&mut self, name: &str, v: f32) -> Result<(), AnimError> {
        let i = self.pidx(name)?;
        if !v.is_finite() {
            return Err(AnimError::new(format!("valor no finito para '{name}'")));
        }
        match self.graph.params[i].kind {
            ParamKind::Float => self.params[i] = v,
            ParamKind::Int => self.params[i] = v.round(),
            _ => return Err(AnimError::new(format!("'{name}' no es float ni int"))),
        }
        Ok(())
    }
    pub fn set_bool(&mut self, name: &str, v: bool) -> Result<(), AnimError> {
        let i = self.pidx(name)?;
        if self.graph.params[i].kind != ParamKind::Bool {
            return Err(AnimError::new(format!("'{name}' no es bool")));
        }
        self.params[i] = v as u8 as f32;
        Ok(())
    }
    pub fn trigger(&mut self, name: &str) -> Result<(), AnimError> {
        let i = self.pidx(name)?;
        if self.graph.params[i].kind != ParamKind::Trigger {
            return Err(AnimError::new(format!("'{name}' no es trigger")));
        }
        self.params[i] = 1.0;
        Ok(())
    }
    pub fn get(&self, name: &str) -> Option<f32> {
        self.pnames.get(name).map(|&i| self.params[i])
    }
    pub fn set_layer_weight(&mut self, layer: &str, w: f32) -> Result<(), AnimError> {
        let i = self.graph.layers.iter().position(|l| l.name == layer).ok_or_else(|| AnimError::new(format!("capa '{layer}' no existe")))?;
        if !w.is_finite() {
            return Err(AnimError::new("peso no finito"));
        }
        self.layer_w[i] = w.clamp(0.0, 1.0);
        Ok(())
    }
    /// Corte directo a un estado de una capa (sin mezcla), reiniciando su tiempo.
    pub fn force_state(&mut self, layer: usize, state: &str) -> Result<(), AnimError> {
        let l = self.graph.layers.get(layer).ok_or_else(|| AnimError::new("capa inexistente"))?;
        let s = l.states.iter().position(|s| s.name == state).ok_or_else(|| AnimError::new(format!("estado '{state}' no existe")))?;
        self.rt[layer] = LayerRt { cur: StateRt::new(s), trans: None };
        self.pose = self.compose();
        Ok(())
    }

    // ---- consulta ----
    pub fn state_name(&self, layer: usize) -> Option<&str> {
        let rt = self.rt.get(layer)?;
        Some(&self.graph.layers[layer].states[rt.cur.state].name)
    }
    /// Estado destino de la mezcla en curso.
    pub fn transitioning_to(&self, layer: usize) -> Option<&str> {
        let t = self.rt.get(layer)?.trans?;
        Some(&self.graph.layers[layer].states[t.to.state].name)
    }
    pub fn normalized_time(&self, layer: usize) -> Option<f32> {
        self.rt.get(layer).map(|r| r.cur.nt)
    }
    pub fn pose(&self) -> &[Pose] {
        &self.pose
    }
    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    // ---- evaluación ----
    fn clip_weights(&self, m: &BMotion) -> Vec<(usize, f32)> {
        match m {
            BMotion::Clip(c) => vec![(*c, 1.0)],
            BMotion::B1 { param, keys, clips } => weights_1d(keys, self.params[*param]).into_iter().map(|(i, w)| (clips[i], w)).collect(),
            BMotion::B2 { px, py, pts, clips } => weights_2d(pts, [self.params[*px], self.params[*py]]).into_iter().enumerate().filter(|(_, w)| *w > 0.0).map(|(i, w)| (clips[i], w)).collect(),
        }
    }
    fn motion_duration(&self, m: &BMotion) -> f32 {
        self.clip_weights(m).iter().map(|(c, w)| self.clips[*c].duration * w).sum()
    }
    fn root_at(&self, m: &BMotion, nt: f32) -> (Vec3, Quat) {
        let rest = self.skeleton.rest[self.root_joint];
        let ps: Vec<Vec<Pose>> = self.clip_weights(m).iter().map(|(c, _)| vec![self.clips[*c].sample_joint(self.root_joint, nt * self.clips[*c].duration, &rest)]).collect();
        let ws = self.clip_weights(m);
        let items: Vec<(f32, &[Pose])> = ws.iter().zip(&ps).map(|((_, w), p)| (*w, p.as_slice())).collect();
        let b = blend_many(&items);
        b.first().map_or((rest.trans, rest.quat), |p| (p.trans, p.quat))
    }
    fn eval_state(&self, li: usize, st: usize, nt: f32) -> Vec<Pose> {
        let bs = &self.layers[li].states[st];
        let ws = self.clip_weights(&bs.motion);
        let ps: Vec<Vec<Pose>> = ws.iter().map(|(c, _)| self.clips[*c].sample(nt * self.clips[*c].duration, &self.skeleton.rest)).collect();
        let items: Vec<(f32, &[Pose])> = ws.iter().zip(&ps).map(|((_, w), p)| (*w, p.as_slice())).collect();
        let mut out = blend_many(&items);
        if out.is_empty() {
            out = self.skeleton.rest.clone();
        }
        if self.graph.layers[li].states[st].root_motion {
            let (t, q) = self.root_at(&bs.motion, 0.0);
            out[self.root_joint].trans = t;
            out[self.root_joint].quat = q;
        }
        out
    }
    fn eval_layer(&self, li: usize, zero: bool) -> Vec<Pose> {
        let rt = &self.rt[li];
        let nt = |s: &StateRt| if zero { 0.0 } else { s.nt };
        let a = self.eval_state(li, rt.cur.state, nt(&rt.cur));
        match &rt.trans {
            Some(t) => {
                let b = self.eval_state(li, t.to.state, nt(&t.to));
                let w = if t.duration > 0.0 { (t.elapsed / t.duration).clamp(0.0, 1.0) } else { 1.0 };
                blend_many(&[(1.0 - w, &a), (w, &b)])
            }
            None => a,
        }
    }
    fn compose(&self) -> Vec<Pose> {
        let mut out = self.eval_layer(0, false);
        for li in 1..self.layers.len() {
            let w = self.layer_w[li];
            if w <= 0.0 {
                continue;
            }
            let lp = self.eval_layer(li, false);
            let mask = self.layers[li].mask.as_deref();
            match self.graph.layers[li].additive {
                Some(AdditiveRef::Rest) => apply_additive(&mut out, &lp, &self.skeleton.rest, w, mask),
                Some(AdditiveRef::First) => {
                    let r = self.eval_layer(li, true);
                    apply_additive(&mut out, &lp, &r, w, mask);
                }
                None => apply_override(&mut out, &lp, w, mask),
            }
        }
        out
    }

    fn cond_ok(&self, c: &(usize, Op, f32)) -> bool {
        let v = self.params[c.0];
        match c.1 {
            Op::Gt => v > c.2,
            Op::Lt => v < c.2,
            Op::Ge => v >= c.2,
            Op::Le => v <= c.2,
            Op::Eq => (v - c.2).abs() < 1e-6,
            Op::Ne => (v - c.2).abs() >= 1e-6,
            Op::True => v != 0.0,
            Op::False => v == 0.0,
        }
    }

    /// Avanza un estado `dt` segundos: tiempo, eventos y root motion (acumulado en `root` si se pide).
    fn advance(&self, li: usize, s: &mut StateRt, dt: f32, events: &mut Vec<AnimEvent>, root: Option<&mut (Vec3, Quat)>) {
        let (bs, def) = (&self.layers[li].states[s.state], &self.graph.layers[li].states[s.state]);
        let d = self.motion_duration(&bs.motion);
        let rate = def.speed * bs.speed_param.map_or(1.0, |p| self.params[p]);
        let adv = if d > 1e-6 { dt * rate / d } else { 0.0 };
        let u0 = s.nt;
        let u1 = u0 + adv;
        let lo = if s.fresh { u0 - 1e-6 } else { u0 };
        s.fresh = false;
        if adv > 0.0 {
            let hi = if def.looped { u1 } else { u1.min(1.0) };
            let k0 = u0.floor() as i64;
            let k1 = (hi.floor() as i64).min(k0 + 64);
            for k in k0..=k1 {
                for e in &def.events {
                    let t = e.time + k as f32;
                    if t > lo && t <= hi {
                        events.push(AnimEvent { layer: li, state: def.name.clone(), name: e.name.clone() });
                    }
                }
            }
            if def.root_motion {
                if let Some(acc) = root {
                    let mut cur = u0;
                    let mut guard = 0;
                    while cur < hi - 1e-7 && guard < 64 {
                        let base = cur.floor();
                        let next = hi.min(base + 1.0);
                        let (ta, qa) = self.root_at(&bs.motion, cur - base);
                        let (tb, qb) = self.root_at(&bs.motion, next - base);
                        for k in 0..3 {
                            acc.0[k] += tb[k] - ta[k];
                        }
                        acc.1 = quat_norm(quat_mul(quat_mul(qb, quat_inv(qa)), acc.1));
                        cur = next;
                        guard += 1;
                    }
                }
            }
        }
        s.nt = if def.looped { u1.rem_euclid(1.0) } else { u1.clamp(0.0, 1.0) };
    }

    /// Un paso de `dt` segundos. `dt` negativo o no finito se ignora.
    pub fn update(&mut self, dt: f32) -> StepResult {
        let mut events = vec![];
        let mut root = RootMotion::NONE;
        if !dt.is_finite() || dt < 0.0 {
            return StepResult { events, root };
        }
        for li in 0..self.layers.len() {
            let mut rt = self.rt[li];
            let mut acc = ([0.0f32; 3], [0.0f32, 0.0, 0.0, 1.0]);
            if rt.trans.is_none() {
                if let Some(t) = self.layers[li].trans.iter().find(|t| self.fires(&rt, t)) {
                    let dur = t.dur;
                    for c in &t.conds {
                        if matches!(self.graph.params[c.0].kind, ParamKind::Trigger) {
                            self.params[c.0] = 0.0;
                        }
                    }
                    if dur > 0.0 {
                        rt.trans = Some(TransRt { to: StateRt::new(t.to), elapsed: 0.0, duration: dur });
                    } else {
                        rt.cur = StateRt::new(t.to);
                    }
                }
            }
            let mut cur = rt.cur;
            // el estado que sale aporta root motion hasta el final de la mezcla, ponderado por (1 - w)
            let (w_out, w_in) = match &rt.trans {
                Some(t) => {
                    let w = (t.elapsed / t.duration).clamp(0.0, 1.0);
                    (1.0 - w, w)
                }
                None => (1.0, 0.0),
            };
            let mut a = ([0.0f32; 3], [0.0f32, 0.0, 0.0, 1.0]);
            self.advance(li, &mut cur, dt, &mut events, (li == 0).then_some(&mut a));
            rt.cur = cur;
            if li == 0 {
                acc.0 = a.0.map(|x| x * w_out);
                acc.1 = slerp([0.0, 0.0, 0.0, 1.0], a.1, w_out);
            }
            if let Some(mut t) = rt.trans {
                let mut b = ([0.0f32; 3], [0.0f32, 0.0, 0.0, 1.0]);
                let mut to = t.to;
                self.advance(li, &mut to, dt, &mut events, (li == 0).then_some(&mut b));
                t.to = to;
                t.elapsed += dt;
                if li == 0 {
                    for k in 0..3 {
                        acc.0[k] += b.0[k] * w_in;
                    }
                    acc.1 = quat_norm(quat_mul(slerp([0.0, 0.0, 0.0, 1.0], b.1, w_in), acc.1));
                }
                if t.elapsed >= t.duration {
                    rt.cur = t.to;
                    rt.trans = None;
                } else {
                    rt.trans = Some(t);
                }
            }
            self.rt[li] = rt;
            if li == 0 {
                root = RootMotion { translation: acc.0, rotation: acc.1 };
            }
        }
        self.pose = self.compose();
        StepResult { events, root }
    }

    fn fires(&self, rt: &LayerRt, t: &BTrans) -> bool {
        if let Some(f) = t.from {
            if f != rt.cur.state {
                return false;
            }
        } else if t.to == rt.cur.state {
            return false;
        }
        if t.exit.is_some_and(|x| rt.cur.nt < x) {
            return false;
        }
        t.conds.iter().all(|c| self.cond_ok(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{Interp, JointTrack, Track};
    use crate::text::parse;

    /// Esqueleto root -> spine -> armL / armR, sin rotaciones de reposo.
    pub fn skel() -> Skeleton {
        let names = ["root", "spine", "armL", "armR"].map(String::from).to_vec();
        Skeleton::new(names, vec![None, Some(0), Some(1), Some(1)], vec![Pose::IDENTITY; 4]).unwrap()
    }
    /// Clip que mueve la traslación X de la junta `j` de `a` a `b` en `dur` segundos.
    pub fn slide(name: &str, j: usize, a: f32, b: f32, dur: f32) -> Clip {
        let t = Track::<3>::new(Interp::Linear, vec![0.0, dur], vec![[a, 0.0, 0.0], [b, 0.0, 0.0]]).unwrap();
        Clip::new(name, vec![JointTrack { joint: j, trans: Some(t), ..Default::default() }])
    }
    fn lib() -> Vec<Clip> {
        vec![slide("idle", 1, 0.0, 0.0, 1.0), slide("walk", 1, 10.0, 10.0, 1.0), slide("run", 1, 20.0, 20.0, 0.5), slide("hop", 1, 0.0, 4.0, 1.0), slide("wave", 2, 0.0, 6.0, 1.0), slide("move", 0, 0.0, 8.0, 2.0)]
    }
    fn spine_x(a: &Animator) -> f32 {
        a.pose()[1].trans[0]
    }
    const G: &str = "animgraph 1
param speed float 0
param jump trigger
param on bool false
layer base
  default idle
  state idle clip idle loop
  state move blend1d speed loop
    at 0 idle
    at 1 walk
    at 2 run
  state hop clip hop once
    event 0.5 mid
    event 1 end
  transition idle move dur 1 when speed > 0.1
  transition move idle dur 0.5 when speed <= 0.1
  transition any hop dur 0 when jump
  transition hop idle dur 0.25 exit 1
";
    fn anim(g: &str) -> Animator {
        Animator::new(parse(g).unwrap(), skel(), lib()).unwrap()
    }

    #[test]
    fn blend1d_interpola() {
        let mut a = anim(G);
        a.force_state(0, "move").unwrap();
        a.set_float("speed", 0.5).unwrap();
        a.update(0.0);
        assert!((spine_x(&a) - 5.0).abs() < 1e-4, "{}", spine_x(&a));
        a.set_float("speed", 1.5).unwrap();
        a.update(0.0);
        assert!((spine_x(&a) - 15.0).abs() < 1e-4);
        a.set_float("speed", 9.0).unwrap();
        a.update(0.0);
        assert!((spine_x(&a) - 20.0).abs() < 1e-4);
    }

    #[test]
    fn crossfade_lineal_con_estados_avanzando() {
        let mut a = anim(G);
        a.set_float("speed", 1.0).unwrap();
        a.update(0.0); // dispara la transición (dur 1)
        assert_eq!(a.state_name(0), Some("idle"));
        assert_eq!(a.transitioning_to(0), Some("move"));
        a.update(0.25);
        // peso 0.0 al inicio del paso; 0.25 tras él: idle=0, move(walk)=10 -> 2.5
        assert!((spine_x(&a) - 2.5).abs() < 1e-3, "{}", spine_x(&a));
        a.update(0.5);
        assert!((spine_x(&a) - 7.5).abs() < 1e-3, "{}", spine_x(&a));
        a.update(0.5);
        assert_eq!(a.state_name(0), Some("move"));
        assert_eq!(a.transitioning_to(0), None);
        assert!((spine_x(&a) - 10.0).abs() < 1e-3);
    }

    #[test]
    fn transicion_de_corte_y_trigger_se_consume() {
        let mut a = anim(G);
        a.trigger("jump").unwrap();
        a.update(0.1);
        assert_eq!(a.state_name(0), Some("hop"));
        assert_eq!(a.get("jump"), Some(0.0));
        a.update(0.1);
        assert_eq!(a.state_name(0), Some("hop")); // no se redispara
    }

    #[test]
    fn exit_time_y_once_se_queda_en_el_final() {
        let mut a = anim(G);
        a.trigger("jump").unwrap();
        a.update(0.0);
        a.update(0.9);
        assert_eq!(a.state_name(0), Some("hop"));
        assert!((a.normalized_time(0).unwrap() - 0.9).abs() < 1e-5);
        a.update(0.5); // nt se sujeta a 1 -> en el siguiente paso dispara la salida
        assert_eq!(a.normalized_time(0), Some(1.0));
        a.update(0.0);
        assert_eq!(a.transitioning_to(0), Some("idle"));
        a.update(0.3);
        assert_eq!(a.state_name(0), Some("idle"));
    }

    #[test]
    fn eventos_una_vez_y_en_bucle() {
        let mut a = anim(G);
        a.trigger("jump").unwrap();
        a.update(0.0);
        let r = a.update(0.4);
        assert!(r.events.is_empty());
        let r = a.update(0.2);
        assert_eq!(r.events.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["mid"]);
        let r = a.update(0.5);
        assert_eq!(r.events.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["end"]);
        let r = a.update(0.5);
        assert!(r.events.iter().all(|e| e.name != "end"), "end no se repite en un once");
        // bucle: evento en 0.5 dispara una vez por vuelta, incluso con un paso que da 2 vueltas
        let g = "animgraph 1\nlayer l\n  state a clip idle loop\n    event 0.5 tick\n    event 0 start\n";
        let mut b = anim(g);
        let r = b.update(0.0);
        assert_eq!(r.events.len(), 0 + r.events.iter().filter(|e| e.name == "start").count());
        let r = b.update(2.2);
        let ticks = r.events.iter().filter(|e| e.name == "tick").count();
        assert_eq!(ticks, 2, "{:?}", r.events);
    }

    #[test]
    fn evento_en_cero_dispara_al_entrar() {
        let g = "animgraph 1\nlayer l\n  state a clip idle once\n    event 0 go\n";
        let mut b = anim(g);
        let r = b.update(0.1);
        assert_eq!(r.events.len(), 1);
        assert!(b.update(0.1).events.is_empty());
    }

    #[test]
    fn velocidad_y_speed_param() {
        let g = "animgraph 1\nparam s float 2\nlayer l\n  state a clip hop loop speed 0.5 speed_param s\n";
        let mut b = anim(g);
        b.update(0.5); // 0.5 * 2 = 1 vuelta por segundo -> nt 0.5
        assert!((b.normalized_time(0).unwrap() - 0.5).abs() < 1e-5);
        assert!((spine_x(&b) - 2.0).abs() < 1e-4);
    }

    #[test]
    fn capa_con_mascara_override() {
        let g = "animgraph 1\nlayer base\n  state a clip walk loop\nlayer top mask armL\n  state w clip wave loop\n";
        let mut b = anim(g);
        b.update(0.5);
        assert!((b.pose()[2].trans[0] - 3.0).abs() < 1e-4); // armL = wave(0.5)
        assert!((spine_x(&b) - 10.0).abs() < 1e-4); // spine intacta
        b.set_layer_weight("top", 0.0).unwrap();
        b.update(0.0);
        assert_eq!(b.pose()[2].trans[0], 0.0);
        b.set_layer_weight("top", 0.5).unwrap();
        b.update(0.0);
        assert!((b.pose()[2].trans[0] - 1.5).abs() < 1e-4);
    }

    #[test]
    fn capa_aditiva_first_y_rest() {
        let g = "animgraph 1\nlayer base\n  state a clip walk loop\nlayer add additive first\n  state w clip wave once\n";
        let mut b = anim(g);
        b.update(0.5);
        // wave(0.5)=3 menos wave(0)=0 -> suma 3 sobre armL de la base (0)
        assert!((b.pose()[2].trans[0] - 3.0).abs() < 1e-4);
        let g = "animgraph 1\nlayer base\n  state a clip walk loop\nlayer add additive rest weight 0.5\n  state w clip wave once\n";
        let mut b = anim(g);
        b.update(1.0);
        assert!((b.pose()[2].trans[0] - 3.0).abs() < 1e-4); // (6 - 0) * 0.5
    }

    #[test]
    fn root_motion_acumula_y_fija_la_raiz() {
        let g = "animgraph 1\nlayer l\n  state m clip move loop root_motion\n";
        let mut b = anim(g);
        let r = b.update(0.5); // move: 0 -> 8 en 2 s => 2 unidades
        assert!((r.root.translation[0] - 2.0).abs() < 1e-4, "{:?}", r.root);
        assert_eq!(b.pose()[0].trans[0], 0.0); // raíz fija al primer instante
        let r = b.update(2.0); // cruza el bucle: 6 unidades restantes + 2 de la vuelta siguiente... = 8 por 2 s
        assert!((r.root.translation[0] - 8.0).abs() < 1e-3, "{:?}", r.root);
        // sin root_motion el hueso raíz se mueve y no hay delta
        let g = "animgraph 1\nlayer l\n  state m clip move loop\n";
        let mut b = anim(g);
        let r = b.update(0.5);
        assert_eq!(r.root, RootMotion::NONE);
        assert!((b.pose()[0].trans[0] - 2.0).abs() < 1e-4);
    }

    #[test]
    fn root_motion_con_rotacion() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let rot = Track::<4>::new(Interp::Linear, vec![0.0, 1.0], vec![[0.0, 0.0, 0.0, 1.0], [0.0, h, 0.0, h]]).unwrap();
        let c = Clip::new("giro", vec![JointTrack { joint: 0, rot: Some(rot), ..Default::default() }]);
        let g = parse("animgraph 1\nlayer l\n  state m clip giro once root_motion\n").unwrap();
        let mut a = Animator::new(g, skel(), vec![c]).unwrap();
        let r = a.update(1.0);
        assert!((r.root.rotation[1] - h).abs() < 1e-4, "{:?}", r.root);
        assert!((a.pose()[0].quat[3] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn blend2d_en_estado() {
        let g = "animgraph 1\nparam x float\nparam y float\nlayer l\n  state s blend2d x y\n    at 0 0 idle\n    at 1 0 walk\n    at 0 1 run\n";
        let mut a = anim(g);
        a.set_float("x", 1.0).unwrap();
        a.update(0.0);
        assert!((spine_x(&a) - 10.0).abs() < 1e-3);
        a.set_float("x", 0.0).unwrap();
        a.set_float("y", 1.0).unwrap();
        a.update(0.0);
        assert!((spine_x(&a) - 20.0).abs() < 1e-3);
    }

    #[test]
    fn errores_de_enlace_y_de_uso() {
        let mk = |g: &str| Animator::new(parse(g).unwrap(), skel(), lib());
        assert!(mk("animgraph 1\nlayer l\n  state a clip nada\n").is_err());
        assert!(mk("animgraph 1\nroot cola\nlayer l\n  state a clip idle\n").is_err());
        assert!(mk("animgraph 1\nlayer l mask hombro\n  state a clip idle\n").is_err());
        assert!(Animator::new(parse("animgraph 1\nlayer l\n  state a clip idle\n").unwrap(), Skeleton::new(vec![], vec![], vec![]).unwrap(), lib()).is_err());
        let mut a = anim(G);
        assert!(a.set_float("nada", 1.0).is_err());
        assert!(a.set_float("speed", f32::NAN).is_err());
        assert!(a.set_float("jump", 1.0).is_err());
        assert!(a.set_bool("speed", true).is_err());
        assert!(a.trigger("on").is_err());
        assert!(a.set_layer_weight("zz", 1.0).is_err());
        assert!(a.force_state(0, "zz").is_err());
        assert!(a.force_state(7, "idle").is_err());
        let p = a.pose().to_vec();
        a.update(-1.0);
        a.update(f32::NAN);
        assert_eq!(a.pose(), &p[..]);
    }

    #[test]
    fn clip_vacio_o_duracion_cero_no_rompe() {
        let c = Clip::new("quieto", vec![]);
        let g = parse("animgraph 1\nlayer l\n  state a clip quieto loop\n    event 0.5 e\n").unwrap();
        let mut a = Animator::new(g, skel(), vec![c]).unwrap();
        let r = a.update(1.0);
        assert!(r.events.is_empty());
        assert_eq!(a.pose().len(), 4);
    }

    #[test]
    fn dt_enorme_no_se_cuelga() {
        let g = "animgraph 1\nlayer l\n  state a clip idle loop\n    event 0.5 t\n";
        let mut a = anim(g);
        let r = a.update(1.0e9);
        assert!(r.events.len() <= 66);
    }
}
