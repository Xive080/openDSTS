//! Buses jerarquicos de volumen. Cada bus tiene volumen, silencio y fundido por tiempo;
//! la ganancia efectiva es el producto de la cadena hasta `master`.
//!
//! No hay buffers intermedios por bus (sin efectos por bus): el mezclador aplica la
//! ganancia efectiva a cada voz.
use crate::{AudioError, Result};

/// Rampa lineal de un valor en el tiempo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    from: f32,
    to: f32,
    elapsed: f32,
    dur: f32,
}
impl Ramp {
    /// Valor fijo.
    pub fn steady(v: f32) -> Ramp {
        Ramp { from: v, to: v, elapsed: 0.0, dur: 0.0 }
    }
    /// Rampa de `from` a `to` en `dur` segundos.
    pub fn new(from: f32, to: f32, dur: f32) -> Ramp {
        Ramp { from, to, elapsed: 0.0, dur: dur.max(0.0) }
    }
    /// Valor actual.
    pub fn value(&self) -> f32 {
        self.value_after(0.0)
    }
    /// Valor dentro de `dt` segundos.
    pub fn value_after(&self, dt: f32) -> f32 {
        let e = self.elapsed + dt;
        if self.dur <= 0.0 || e >= self.dur {
            self.to
        } else {
            self.from + (self.to - self.from) * (e / self.dur)
        }
    }
    /// Valor final.
    pub fn target(&self) -> f32 {
        self.to
    }
    /// Avanza `dt` segundos.
    pub fn advance(&mut self, dt: f32) {
        if self.elapsed < self.dur {
            self.elapsed += dt;
        }
    }
    /// True si la rampa ya llego al final.
    pub fn done(&self) -> bool {
        self.dur <= 0.0 || self.elapsed >= self.dur
    }
}

/// Identificador de bus (indice en `Buses`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BusId(pub(crate) usize);
/// El bus raiz.
pub const MASTER: BusId = BusId(0);

#[derive(Clone, Debug)]
struct Bus {
    name: String,
    parent: Option<usize>,
    volume: Ramp,
    muted: bool,
}

/// Arbol de buses. Por defecto: `master` y, colgando de el, `music`, `effects`, `voices`, `ambient`.
#[derive(Clone, Debug)]
pub struct Buses {
    nodes: Vec<Bus>,
}
impl Default for Buses {
    fn default() -> Self {
        let mut b = Buses { nodes: vec![Bus { name: "master".into(), parent: None, volume: Ramp::steady(1.0), muted: false }] };
        for n in ["music", "effects", "voices", "ambient"] {
            b.add(n, MASTER).expect("bus por defecto");
        }
        b
    }
}
impl Buses {
    /// Arbol por defecto.
    pub fn new() -> Buses {
        Buses::default()
    }
    /// Anade un bus hijo de `parent`. Nombre unico y sin espacios.
    pub fn add(&mut self, name: &str, parent: BusId) -> Result<BusId> {
        if name.is_empty() || name.chars().any(char::is_whitespace) {
            return Err(AudioError::Id(format!("nombre de bus no valido '{name}'")));
        }
        if self.find(name).is_some() {
            return Err(AudioError::Id(format!("bus repetido '{name}'")));
        }
        if parent.0 >= self.nodes.len() {
            return Err(AudioError::Id("bus padre inexistente".into()));
        }
        self.nodes.push(Bus { name: name.into(), parent: Some(parent.0), volume: Ramp::steady(1.0), muted: false });
        Ok(BusId(self.nodes.len() - 1))
    }
    /// Busca por nombre.
    pub fn find(&self, name: &str) -> Option<BusId> {
        self.nodes.iter().position(|b| b.name == name).map(BusId)
    }
    /// Nombre del bus.
    pub fn name(&self, id: BusId) -> &str {
        &self.nodes[id.0].name
    }
    /// Numero de buses.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    /// Nunca vacio (siempre existe master).
    pub fn is_empty(&self) -> bool {
        false
    }
    /// Ids de todos los buses en orden de creacion.
    pub fn ids(&self) -> Vec<BusId> {
        (0..self.nodes.len()).map(BusId).collect()
    }
    /// Fija el volumen (0..); cancela un fundido en curso.
    pub fn set_volume(&mut self, id: BusId, v: f32) {
        self.nodes[id.0].volume = Ramp::steady(v.max(0.0));
    }
    /// Volumen objetivo del bus (el final si hay fundido).
    pub fn volume(&self, id: BusId) -> f32 {
        self.nodes[id.0].volume.target()
    }
    /// Silencia o reactiva.
    pub fn set_muted(&mut self, id: BusId, m: bool) {
        self.nodes[id.0].muted = m;
    }
    /// Si esta silenciado.
    pub fn muted(&self, id: BusId) -> bool {
        self.nodes[id.0].muted
    }
    /// Fundido lineal desde el volumen actual hasta `target` en `secs` segundos.
    pub fn fade_to(&mut self, id: BusId, target: f32, secs: f32) {
        let cur = self.nodes[id.0].volume.value();
        self.nodes[id.0].volume = Ramp::new(cur, target.max(0.0), secs);
    }
    /// Ganancia efectiva ahora, o dentro de `dt` segundos.
    pub fn gain_after(&self, id: BusId, dt: f32) -> f32 {
        let mut g = 1.0;
        let mut cur = Some(id.0);
        while let Some(i) = cur {
            let b = &self.nodes[i];
            if b.muted {
                return 0.0;
            }
            g *= b.volume.value_after(dt);
            cur = b.parent;
        }
        g
    }
    /// Ganancia efectiva ahora.
    pub fn gain(&self, id: BusId) -> f32 {
        self.gain_after(id, 0.0)
    }
    /// Avanza los fundidos.
    pub fn advance(&mut self, dt: f32) {
        for b in &mut self.nodes {
            b.volume.advance(dt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hierarchy_multiplies() {
        let mut b = Buses::new();
        let m = b.find("music").unwrap();
        b.set_volume(MASTER, 0.5);
        b.set_volume(m, 0.5);
        assert!((b.gain(m) - 0.25).abs() < 1e-6);
        b.set_muted(MASTER, true);
        assert_eq!(b.gain(m), 0.0);
    }
    #[test]
    fn custom_bus_and_errors() {
        let mut b = Buses::new();
        let m = b.find("music").unwrap();
        let x = b.add("combat", m).unwrap();
        assert_eq!(b.name(x), "combat");
        assert!(b.add("combat", m).is_err());
        assert!(b.add("a b", m).is_err());
    }
    #[test]
    fn fade_is_linear() {
        let mut b = Buses::new();
        b.fade_to(MASTER, 0.0, 2.0);
        assert!((b.gain_after(MASTER, 0.5) - 0.75).abs() < 1e-6);
        b.advance(1.0);
        assert!((b.gain(MASTER) - 0.5).abs() < 1e-6);
        b.advance(1.5);
        assert_eq!(b.gain(MASTER), 0.0);
    }
}
