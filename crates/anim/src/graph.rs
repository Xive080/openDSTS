//! Datos del grafo de animación (parámetros, capas, estados, transiciones) y su validación.
use crate::AnimError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    Float,
    Int,
    Bool,
    /// Se activa con `trigger()` y se consume al disparar una transición que lo use.
    Trigger,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParamDef {
    pub name: String,
    pub kind: ParamKind,
    pub default: f32,
}

/// Qué reproduce un estado. Las entradas de mezcla nombran clips de la biblioteca.
#[derive(Debug, Clone, PartialEq)]
pub enum Motion {
    Clip(String),
    /// Entradas ordenadas por clave ascendente.
    Blend1D { param: String, entries: Vec<(f32, String)> },
    Blend2D { px: String, py: String, entries: Vec<([f32; 2], String)> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventDef {
    /// Tiempo normalizado [0, 1] dentro del estado.
    pub time: f32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub name: String,
    pub motion: Motion,
    pub looped: bool,
    pub speed: f32,
    pub speed_param: Option<String>,
    pub root_motion: bool,
    pub events: Vec<EventDef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Gt,
    Lt,
    Ge,
    Le,
    Eq,
    Ne,
    /// Parámetro bool/trigger verdadero.
    True,
    False,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cond {
    pub param: String,
    pub op: Op,
    pub value: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    /// None = desde cualquier estado ("any").
    pub from: Option<String>,
    pub to: String,
    /// Segundos de mezcla (0 = corte).
    pub duration: f32,
    /// Tiempo normalizado mínimo del estado origen para poder disparar.
    pub exit_time: Option<f32>,
    pub conditions: Vec<Cond>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdditiveRef {
    /// Diferencia respecto a la pose de reposo del esqueleto.
    Rest,
    /// Diferencia respecto al primer instante del mismo movimiento.
    First,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub name: String,
    pub weight: f32,
    pub additive: Option<AdditiveRef>,
    /// Especificaciones de máscara de huesos (vacío = todo el esqueleto).
    pub mask: Vec<String>,
    pub default_state: String,
    pub states: Vec<State>,
    pub transitions: Vec<Transition>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Graph {
    /// Hueso raíz para root motion (por defecto, la junta 0).
    pub root: Option<String>,
    pub params: Vec<ParamDef>,
    pub layers: Vec<Layer>,
}

impl Graph {
    pub fn param(&self, name: &str) -> Option<&ParamDef> {
        self.params.iter().find(|p| p.name == name)
    }

    /// Comprueba coherencia interna (referencias, rangos, duplicados). No mira clips ni esqueleto.
    pub fn validate(&self) -> Result<(), AnimError> {
        let e = |m: String| Err(AnimError::new(m));
        if self.layers.is_empty() {
            return e("el grafo no tiene capas".into());
        }
        for (i, p) in self.params.iter().enumerate() {
            if self.params[..i].iter().any(|q| q.name == p.name) {
                return e(format!("parámetro repetido '{}'", p.name));
            }
            if !p.default.is_finite() {
                return e(format!("parámetro '{}' con valor por defecto no finito", p.name));
            }
        }
        for (li, l) in self.layers.iter().enumerate() {
            let ctx = |m: &str| format!("capa '{}': {m}", l.name);
            if self.layers[..li].iter().any(|o| o.name == l.name) {
                return e(ctx("nombre de capa repetido"));
            }
            if li == 0 && l.additive.is_some() {
                return e(ctx("la primera capa no puede ser aditiva"));
            }
            if !l.weight.is_finite() || !(0.0..=1.0).contains(&l.weight) {
                return e(ctx("peso fuera de [0, 1]"));
            }
            if l.states.is_empty() {
                return e(ctx("sin estados"));
            }
            for (si, s) in l.states.iter().enumerate() {
                let sctx = |m: &str| format!("capa '{}', estado '{}': {m}", l.name, s.name);
                if l.states[..si].iter().any(|o| o.name == s.name) {
                    return e(sctx("nombre de estado repetido"));
                }
                if !s.speed.is_finite() {
                    return e(sctx("velocidad no finita"));
                }
                if let Some(p) = &s.speed_param {
                    if self.param(p).is_none() {
                        return e(sctx(&format!("speed_param '{p}' no existe")));
                    }
                }
                for ev in &s.events {
                    if !(0.0..=1.0).contains(&ev.time) || ev.name.is_empty() {
                        return e(sctx("evento con tiempo fuera de [0, 1] o sin nombre"));
                    }
                }
                match &s.motion {
                    Motion::Clip(_) => {}
                    Motion::Blend1D { param, entries } => {
                        if self.param(param).is_none() {
                            return e(sctx(&format!("parámetro '{param}' no existe")));
                        }
                        if entries.is_empty() {
                            return e(sctx("mezcla sin entradas"));
                        }
                        if entries.iter().any(|x| !x.0.is_finite()) || entries.windows(2).any(|w| w[1].0 <= w[0].0) {
                            return e(sctx("claves de mezcla 1D no finitas, repetidas o desordenadas"));
                        }
                    }
                    Motion::Blend2D { px, py, entries } => {
                        for p in [px, py] {
                            if self.param(p).is_none() {
                                return e(sctx(&format!("parámetro '{p}' no existe")));
                            }
                        }
                        if entries.is_empty() {
                            return e(sctx("mezcla sin entradas"));
                        }
                        if entries.iter().any(|x| !x.0[0].is_finite() || !x.0[1].is_finite()) {
                            return e(sctx("punto de mezcla 2D no finito"));
                        }
                    }
                }
            }
            if !l.states.iter().any(|s| s.name == l.default_state) {
                return e(ctx(&format!("estado por defecto '{}' no existe", l.default_state)));
            }
            for t in &l.transitions {
                let tctx = |m: &str| format!("capa '{}', transición a '{}': {m}", l.name, t.to);
                if !l.states.iter().any(|s| s.name == t.to) {
                    return e(tctx("destino inexistente"));
                }
                if let Some(f) = &t.from {
                    if !l.states.iter().any(|s| &s.name == f) {
                        return e(tctx(&format!("origen '{f}' inexistente")));
                    }
                }
                if !t.duration.is_finite() || t.duration < 0.0 {
                    return e(tctx("duración negativa o no finita"));
                }
                if t.exit_time.is_some_and(|x| !(0.0..=1.0).contains(&x)) {
                    return e(tctx("exit fuera de [0, 1]"));
                }
                for c in &t.conditions {
                    let Some(p) = self.param(&c.param) else { return e(tctx(&format!("parámetro '{}' no existe", c.param))) };
                    if !c.value.is_finite() {
                        return e(tctx("condición con valor no finito"));
                    }
                    if matches!(c.op, Op::True | Op::False) && !matches!(p.kind, ParamKind::Bool | ParamKind::Trigger) {
                        return e(tctx(&format!("'{}' no es bool ni trigger", c.param)));
                    }
                }
                if t.conditions.is_empty() && t.exit_time.is_none() {
                    return e(tctx("sin condiciones ni exit (dispararía en cada paso)"));
                }
            }
        }
        Ok(())
    }
}
