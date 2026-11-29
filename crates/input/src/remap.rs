//! Remapeo de controles: accion -> varias fuentes (tecla, boton o eje de mando), con perfiles de teclado y mando,
//! deteccion de conflictos (por contexto), captura de la siguiente pulsacion y restauracion por defecto.
//!
//! Las acciones las define el juego (identificadores de texto); el motor no conoce ninguna salvo las de
//! [`ActionMap::standard`], que son las que entiende [`ActionMap::apply_to`] para el [`crate::Bindings`] heredado.
//! Las fuentes se escriben `key:W`, `pad:South`, `axis:LeftY+` (ver [`Source`]) para guardarlas en texto.

use crate::{Action, Bindings, Key};
use std::fmt;
use std::str::FromStr;

/// Perfil de dispositivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Device {
    Keyboard,
    Gamepad,
}
impl Device {
    pub fn name(self) -> &'static str {
        match self {
            Device::Keyboard => "kb",
            Device::Gamepad => "pad",
        }
    }
    pub fn from_name(s: &str) -> Option<Device> {
        match s {
            "kb" => Some(Device::Keyboard),
            "pad" => Some(Device::Gamepad),
            _ => None,
        }
    }
}

/// Botones genericos de mando (nombres independientes del fabricante).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadButton {
    South,
    East,
    West,
    North,
    LeftBumper,
    RightBumper,
    LeftTrigger,
    RightTrigger,
    Select,
    Start,
    LeftStick,
    RightStick,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
}
impl PadButton {
    pub const ALL: [PadButton; 16] = [
        PadButton::South,
        PadButton::East,
        PadButton::West,
        PadButton::North,
        PadButton::LeftBumper,
        PadButton::RightBumper,
        PadButton::LeftTrigger,
        PadButton::RightTrigger,
        PadButton::Select,
        PadButton::Start,
        PadButton::LeftStick,
        PadButton::RightStick,
        PadButton::DPadUp,
        PadButton::DPadDown,
        PadButton::DPadLeft,
        PadButton::DPadRight,
    ];
    pub fn name(self) -> &'static str {
        match self {
            PadButton::South => "South",
            PadButton::East => "East",
            PadButton::West => "West",
            PadButton::North => "North",
            PadButton::LeftBumper => "LeftBumper",
            PadButton::RightBumper => "RightBumper",
            PadButton::LeftTrigger => "LeftTrigger",
            PadButton::RightTrigger => "RightTrigger",
            PadButton::Select => "Select",
            PadButton::Start => "Start",
            PadButton::LeftStick => "LeftStick",
            PadButton::RightStick => "RightStick",
            PadButton::DPadUp => "DPadUp",
            PadButton::DPadDown => "DPadDown",
            PadButton::DPadLeft => "DPadLeft",
            PadButton::DPadRight => "DPadRight",
        }
    }
    pub fn from_name(s: &str) -> Option<PadButton> {
        Self::ALL.iter().copied().find(|b| b.name() == s)
    }
    #[cfg(feature = "gamepad")]
    pub(crate) fn from_gilrs(b: gilrs::Button) -> Option<PadButton> {
        use gilrs::Button as B;
        Some(match b {
            B::South => PadButton::South,
            B::East => PadButton::East,
            B::West => PadButton::West,
            B::North => PadButton::North,
            B::LeftTrigger => PadButton::LeftBumper,
            B::RightTrigger => PadButton::RightBumper,
            B::LeftTrigger2 => PadButton::LeftTrigger,
            B::RightTrigger2 => PadButton::RightTrigger,
            B::Select => PadButton::Select,
            B::Start => PadButton::Start,
            B::LeftThumb => PadButton::LeftStick,
            B::RightThumb => PadButton::RightStick,
            B::DPadUp => PadButton::DPadUp,
            B::DPadDown => PadButton::DPadDown,
            B::DPadLeft => PadButton::DPadLeft,
            B::DPadRight => PadButton::DPadRight,
            _ => return None,
        })
    }
}

/// Ejes analogicos de los sticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
}
impl PadAxis {
    pub const ALL: [PadAxis; 4] = [PadAxis::LeftX, PadAxis::LeftY, PadAxis::RightX, PadAxis::RightY];
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn name(self) -> &'static str {
        match self {
            PadAxis::LeftX => "LeftX",
            PadAxis::LeftY => "LeftY",
            PadAxis::RightX => "RightX",
            PadAxis::RightY => "RightY",
        }
    }
}

/// Algo que se puede asignar a una accion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Key(Key),
    Pad(PadButton),
    /// Un eje en un sentido (`true` = positivo).
    Axis(PadAxis, bool),
}

impl Source {
    pub fn device(self) -> Device {
        match self {
            Source::Key(_) => Device::Keyboard,
            _ => Device::Gamepad,
        }
    }
    /// Nombre legible corto para la interfaz (p. ej. `W`, `A / Sur`).
    pub fn label(self) -> String {
        match self {
            Source::Key(k) => key_name(k).to_string(),
            Source::Pad(b) => b.name().to_string(),
            Source::Axis(a, p) => format!("{}{}", a.name(), if p { "+" } else { "-" }),
        }
    }
    /// Fuentes reservadas para cancelar una captura.
    pub fn is_reserved(self) -> bool {
        matches!(self, Source::Key(Key::Escape) | Source::Pad(PadButton::Start))
    }
}
impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Source::Key(k) => write!(f, "key:{}", key_name(*k)),
            Source::Pad(b) => write!(f, "pad:{}", b.name()),
            Source::Axis(a, p) => write!(f, "axis:{}{}", a.name(), if *p { '+' } else { '-' }),
        }
    }
}
impl FromStr for Source {
    type Err = String;
    fn from_str(s: &str) -> Result<Source, String> {
        let (kind, rest) = s.split_once(':').ok_or_else(|| format!("fuente '{s}' sin tipo (key:/pad:/axis:)"))?;
        match kind {
            "key" => KEYS.iter().find(|(n, _)| *n == rest).map(|&(_, k)| Source::Key(k)).ok_or_else(|| format!("tecla desconocida '{rest}'")),
            "pad" => PadButton::from_name(rest).map(Source::Pad).ok_or_else(|| format!("boton desconocido '{rest}'")),
            "axis" => {
                let (name, pos) = match rest.chars().last() {
                    Some('+') => (&rest[..rest.len() - 1], true),
                    Some('-') => (&rest[..rest.len() - 1], false),
                    _ => return Err(format!("eje '{rest}' sin signo (+/-)")),
                };
                PadAxis::ALL.iter().copied().find(|a| a.name() == name).map(|a| Source::Axis(a, pos)).ok_or_else(|| format!("eje desconocido '{name}'"))
            }
            _ => Err(format!("tipo de fuente desconocido '{kind}'")),
        }
    }
}

const KEYS: &[(&str, Key)] = &[
    ("W", Key::W),
    ("A", Key::A),
    ("S", Key::S),
    ("D", Key::D),
    ("Space", Key::Space),
    ("Shift", Key::Shift),
    ("E", Key::E),
    ("Up", Key::Up),
    ("Down", Key::Down),
    ("Left", Key::Left),
    ("Right", Key::Right),
    ("Enter", Key::Enter),
    ("Backspace", Key::Backspace),
    ("X", Key::X),
    ("Q", Key::Q),
    ("R", Key::R),
    ("F", Key::F),
    ("C", Key::C),
    ("V", Key::V),
    ("Z", Key::Z),
    ("Tab", Key::Tab),
    ("Escape", Key::Escape),
    ("Ctrl", Key::Ctrl),
    ("Alt", Key::Alt),
    ("1", Key::N1),
    ("2", Key::N2),
    ("3", Key::N3),
    ("4", Key::N4),
];

/// Nombre estable de una tecla (el que se guarda en texto).
pub fn key_name(k: Key) -> &'static str {
    KEYS.iter().find(|&&(_, x)| x == k).map(|&(n, _)| n).unwrap_or("?")
}

/// Definicion de una accion: identificador, etiqueta, contexto de conflictos y valores por defecto.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionDef {
    pub id: String,
    pub label: String,
    /// Dos acciones solo entran en conflicto si comparten contexto (p. ej. "juego" y "menu" pueden repetir tecla).
    pub context: String,
    pub kb: Vec<Source>,
    pub pad: Vec<Source>,
}
impl ActionDef {
    pub fn new(id: &str, label: &str, kb: &[Source], pad: &[Source]) -> ActionDef {
        ActionDef { id: id.into(), label: label.into(), context: String::new(), kb: kb.to_vec(), pad: pad.to_vec() }
    }
    pub fn context(mut self, c: &str) -> ActionDef {
        self.context = c.into();
        self
    }
}

/// Resultado de asignar una fuente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindOutcome {
    Added,
    /// Ya estaba asignada a esta accion.
    AlreadyBound,
    /// No se aplico: la fuente ya la usan estas acciones (usar [`ActionMap::bind_replace`] para quitarsela).
    Conflict(Vec<String>),
}

/// Errores de remapeo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemapError {
    UnknownAction(String),
    WrongDevice,
    /// Se alcanzo el maximo de fuentes por accion.
    Full,
}
impl fmt::Display for RemapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RemapError::UnknownAction(a) => write!(f, "accion desconocida '{a}'"),
            RemapError::WrongDevice => write!(f, "la fuente no es de este dispositivo"),
            RemapError::Full => write!(f, "la accion ya tiene el maximo de asignaciones"),
        }
    }
}
impl std::error::Error for RemapError {}

/// Mapa accion -> fuentes para cada perfil.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionMap {
    defs: Vec<ActionDef>,
    kb: Vec<Vec<Source>>,
    pad: Vec<Vec<Source>>,
    /// Maximo de fuentes por accion y perfil.
    pub max_sources: usize,
}

impl ActionMap {
    /// Crea el mapa con los valores por defecto de `defs`. Las fuentes por defecto de otro dispositivo o repetidas se descartan.
    pub fn new(defs: Vec<ActionDef>) -> ActionMap {
        let clean = |v: &[Source], d: Device| {
            let mut out: Vec<Source> = Vec::new();
            for &s in v {
                if s.device() == d && !out.contains(&s) {
                    out.push(s);
                }
            }
            out
        };
        let defs: Vec<ActionDef> = defs
            .into_iter()
            .map(|mut d| {
                d.kb = clean(&d.kb, Device::Keyboard);
                d.pad = clean(&d.pad, Device::Gamepad);
                d
            })
            .collect();
        let kb = defs.iter().map(|d| d.kb.clone()).collect();
        let pad = defs.iter().map(|d| d.pad.clone()).collect();
        ActionMap { defs, kb, pad, max_sources: 3 }
    }

    /// Acciones genericas de movimiento que entiende [`apply_to`](Self::apply_to).
    pub fn standard() -> ActionMap {
        use Source::{Axis, Key as K, Pad};
        ActionMap::new(vec![
            ActionDef::new("move_forward", "Avanzar", &[K(Key::W), K(Key::Up)], &[Axis(PadAxis::LeftY, true)]).context("juego"),
            ActionDef::new("move_back", "Retroceder", &[K(Key::S), K(Key::Down)], &[Axis(PadAxis::LeftY, false)]).context("juego"),
            ActionDef::new("move_left", "Izquierda", &[K(Key::A), K(Key::Left)], &[Axis(PadAxis::LeftX, false)]).context("juego"),
            ActionDef::new("move_right", "Derecha", &[K(Key::D), K(Key::Right)], &[Axis(PadAxis::LeftX, true)]).context("juego"),
            ActionDef::new("jump", "Saltar", &[K(Key::Space)], &[Pad(PadButton::South)]).context("juego"),
            ActionDef::new("descend", "Descender", &[K(Key::Shift)], &[Pad(PadButton::RightBumper)]).context("juego"),
            ActionDef::new("run", "Correr", &[K(Key::Ctrl)], &[Pad(PadButton::LeftTrigger)]).context("juego"),
            ActionDef::new("interact", "Interactuar", &[K(Key::E)], &[Pad(PadButton::West)]).context("juego"),
        ])
    }

    pub fn defs(&self) -> &[ActionDef] {
        &self.defs
    }
    fn index(&self, id: &str) -> Option<usize> {
        self.defs.iter().position(|d| d.id == id)
    }
    fn list(&self, dev: Device) -> &Vec<Vec<Source>> {
        match dev {
            Device::Keyboard => &self.kb,
            Device::Gamepad => &self.pad,
        }
    }
    fn list_mut(&mut self, dev: Device) -> &mut Vec<Vec<Source>> {
        match dev {
            Device::Keyboard => &mut self.kb,
            Device::Gamepad => &mut self.pad,
        }
    }
    fn default_of(&self, i: usize, dev: Device) -> &Vec<Source> {
        match dev {
            Device::Keyboard => &self.defs[i].kb,
            Device::Gamepad => &self.defs[i].pad,
        }
    }

    /// Fuentes de una accion en un perfil (vacio si la accion no existe).
    pub fn sources(&self, dev: Device, id: &str) -> &[Source] {
        self.index(id).map(|i| self.list(dev)[i].as_slice()).unwrap_or(&[])
    }

    /// Acciones (distintas de `id`, del mismo contexto) que ya usan `src`.
    pub fn conflicts(&self, dev: Device, id: &str, src: Source) -> Vec<String> {
        let Some(me) = self.index(id) else { return vec![] };
        (0..self.defs.len())
            .filter(|&i| i != me && self.defs[i].context == self.defs[me].context && self.list(dev)[i].contains(&src))
            .map(|i| self.defs[i].id.clone())
            .collect()
    }

    /// Anade `src` a la accion. Si otra accion del mismo contexto la usa, no cambia nada y devuelve `Conflict`.
    pub fn bind(&mut self, dev: Device, id: &str, src: Source) -> Result<BindOutcome, RemapError> {
        let i = self.index(id).ok_or_else(|| RemapError::UnknownAction(id.into()))?;
        if src.device() != dev {
            return Err(RemapError::WrongDevice);
        }
        if self.list(dev)[i].contains(&src) {
            return Ok(BindOutcome::AlreadyBound);
        }
        let c = self.conflicts(dev, id, src);
        if !c.is_empty() {
            return Ok(BindOutcome::Conflict(c));
        }
        if self.list(dev)[i].len() >= self.max_sources {
            return Err(RemapError::Full);
        }
        self.list_mut(dev)[i].push(src);
        Ok(BindOutcome::Added)
    }

    /// Como [`bind`](Self::bind) pero quitando `src` de las acciones en conflicto. Devuelve las acciones afectadas.
    pub fn bind_replace(&mut self, dev: Device, id: &str, src: Source) -> Result<Vec<String>, RemapError> {
        let i = self.index(id).ok_or_else(|| RemapError::UnknownAction(id.into()))?;
        if src.device() != dev {
            return Err(RemapError::WrongDevice);
        }
        if !self.list(dev)[i].contains(&src) && self.list(dev)[i].len() >= self.max_sources {
            return Err(RemapError::Full);
        }
        let c = self.conflicts(dev, id, src);
        for other in &c {
            let j = self.index(other).unwrap();
            self.list_mut(dev)[j].retain(|&s| s != src);
        }
        if !self.list(dev)[i].contains(&src) {
            self.list_mut(dev)[i].push(src);
        }
        Ok(c)
    }

    /// Sustituye todas las fuentes de la accion por `src` (resolviendo conflictos como `bind_replace`).
    pub fn rebind(&mut self, dev: Device, id: &str, src: Source) -> Result<Vec<String>, RemapError> {
        let i = self.index(id).ok_or_else(|| RemapError::UnknownAction(id.into()))?;
        if src.device() != dev {
            return Err(RemapError::WrongDevice);
        }
        self.list_mut(dev)[i].clear();
        self.bind_replace(dev, id, src)
    }

    /// Quita una fuente de la accion. `true` si estaba.
    pub fn unbind(&mut self, dev: Device, id: &str, src: Source) -> bool {
        let Some(i) = self.index(id) else { return false };
        let l = &mut self.list_mut(dev)[i];
        let n = l.len();
        l.retain(|&s| s != src);
        l.len() != n
    }

    pub fn clear(&mut self, dev: Device, id: &str) {
        if let Some(i) = self.index(id) {
            self.list_mut(dev)[i].clear();
        }
    }

    /// Restaura una accion a su valor por defecto.
    pub fn reset(&mut self, dev: Device, id: &str) {
        if let Some(i) = self.index(id) {
            let d = self.default_of(i, dev).clone();
            self.list_mut(dev)[i] = d;
        }
    }

    /// Restaura todo un perfil.
    pub fn reset_all(&mut self, dev: Device) {
        for i in 0..self.defs.len() {
            let d = self.default_of(i, dev).clone();
            self.list_mut(dev)[i] = d;
        }
    }

    /// ¿Coincide todo el perfil con los valores por defecto?
    pub fn is_default(&self, dev: Device) -> bool {
        (0..self.defs.len()).all(|i| self.list(dev)[i] == *self.default_of(i, dev))
    }

    /// Acciones con alguna fuente repetida dentro de su contexto (por ejemplo tras cargar un fichero editado a mano).
    pub fn all_conflicts(&self, dev: Device) -> Vec<(String, String, Source)> {
        let mut out = Vec::new();
        for i in 0..self.defs.len() {
            for j in i + 1..self.defs.len() {
                if self.defs[i].context != self.defs[j].context {
                    continue;
                }
                for &s in &self.list(dev)[i] {
                    if self.list(dev)[j].contains(&s) {
                        out.push((self.defs[i].id.clone(), self.defs[j].id.clone(), s));
                    }
                }
            }
        }
        out
    }

    /// Lineas `bind ID kb|pad FUENTES...` de lo que difiere del valor por defecto (sin cabecera).
    pub fn to_lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        for dev in [Device::Keyboard, Device::Gamepad] {
            for i in 0..self.defs.len() {
                if self.list(dev)[i] != *self.default_of(i, dev) {
                    let mut l = format!("bind {} {}", self.defs[i].id, dev.name());
                    for s in &self.list(dev)[i] {
                        l.push(' ');
                        l.push_str(&s.to_string());
                    }
                    out.push(l);
                }
            }
        }
        out
    }

    /// Aplica una linea `bind` (las palabras ya separadas, sin `bind`). Devuelve el error en texto.
    pub fn apply_bind(&mut self, words: &[&str]) -> Result<(), String> {
        let [id, dev, rest @ ..] = words else { return Err("bind necesita ID y dispositivo".into()) };
        let i = self.index(id).ok_or_else(|| format!("accion desconocida '{id}'"))?;
        let dev = Device::from_name(dev).ok_or_else(|| format!("dispositivo desconocido '{dev}' (kb|pad)"))?;
        let mut v: Vec<Source> = Vec::new();
        for w in rest {
            let s: Source = w.parse()?;
            if s.device() != dev {
                return Err(format!("'{w}' no es del perfil {}", dev.name()));
            }
            if !v.contains(&s) {
                v.push(s);
            }
        }
        if v.len() > self.max_sources {
            return Err(format!("mas de {} asignaciones para '{id}'", self.max_sources));
        }
        self.list_mut(dev)[i] = v;
        Ok(())
    }

    /// Vuelca el perfil de teclado en el [`Bindings`] heredado de [`crate::Input`] usando los ids de [`standard`](Self::standard).
    pub fn apply_to(&self, b: &mut Bindings) {
        let keys = |id: &str| -> Vec<Key> { self.sources(Device::Keyboard, id).iter().filter_map(|s| if let Source::Key(k) = s { Some(*k) } else { None }).collect() };
        b.forward = keys("move_forward");
        b.back = keys("move_back");
        b.left = keys("move_left");
        b.right = keys("move_right");
        b.actions.clear();
        for (id, a) in [("jump", Action::Jump), ("descend", Action::Descend), ("run", Action::Run), ("interact", Action::Interact)] {
            for k in keys(id) {
                b.actions.push((a, k));
            }
        }
    }
}

/// Estado de una captura.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureState {
    Waiting,
    /// Se pulso esta fuente; `conflicts` son las acciones que ya la usan (la captura no cambia el mapa).
    Captured { source: Source, conflicts: Vec<String> },
    /// Se pulso una fuente reservada (Escape / Start).
    Cancelled,
}

/// Captura de la siguiente pulsacion. Ignora lo que ya estaba pulsado al empezar hasta que se suelte
/// (asi la pulsacion que abrio la captura no se asigna a si misma).
#[derive(Clone, Debug)]
pub struct Capture {
    pub action: String,
    pub device: Device,
    ignore: Vec<Source>,
    state: CaptureState,
}
impl Capture {
    pub fn begin(action: &str, device: Device, held: &[Source]) -> Capture {
        Capture { action: action.into(), device, ignore: held.to_vec(), state: CaptureState::Waiting }
    }
    pub fn state(&self) -> &CaptureState {
        &self.state
    }
    /// Avanza con lo mantenido ahora. Una vez resuelta devuelve siempre el mismo resultado.
    pub fn update(&mut self, held: &[Source], map: &ActionMap) -> CaptureState {
        if self.state != CaptureState::Waiting {
            return self.state.clone();
        }
        self.ignore.retain(|s| held.contains(s));
        let pick = held.iter().copied().find(|s| s.device() == self.device && !self.ignore.contains(s));
        if let Some(s) = pick {
            self.state = if s.is_reserved() { CaptureState::Cancelled } else { CaptureState::Captured { source: s, conflicts: map.conflicts(self.device, &self.action, s) } };
        }
        self.state.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Input;

    fn k(x: Key) -> Source {
        Source::Key(x)
    }

    #[test]
    fn nombres_de_fuente_ida_y_vuelta() {
        for (n, key) in KEYS {
            let s = Source::Key(*key);
            assert_eq!(s.to_string(), format!("key:{n}"));
            assert_eq!(s.to_string().parse::<Source>().unwrap(), s);
        }
        for b in PadButton::ALL {
            assert_eq!(Source::Pad(b).to_string().parse::<Source>().unwrap(), Source::Pad(b));
        }
        for a in PadAxis::ALL {
            for p in [true, false] {
                assert_eq!(Source::Axis(a, p).to_string().parse::<Source>().unwrap(), Source::Axis(a, p));
            }
        }
        for mal in ["", "W", "key:", "key:Nope", "pad:x", "axis:LeftY", "axis:Zz+", "joy:A", "key:w"] {
            assert!(mal.parse::<Source>().is_err(), "{mal}");
        }
    }

    #[test]
    fn por_defecto_y_consulta() {
        let m = ActionMap::standard();
        assert_eq!(m.sources(Device::Keyboard, "jump"), &[k(Key::Space)]);
        assert_eq!(m.sources(Device::Gamepad, "jump"), &[Source::Pad(PadButton::South)]);
        assert!(m.sources(Device::Keyboard, "nada").is_empty());
        assert!(m.is_default(Device::Keyboard) && m.is_default(Device::Gamepad));
        assert!(m.to_lines().is_empty());
    }

    #[test]
    fn bind_conflicto_y_reemplazo() {
        let mut m = ActionMap::standard();
        assert_eq!(m.bind(Device::Keyboard, "jump", k(Key::F)).unwrap(), BindOutcome::Added);
        assert_eq!(m.bind(Device::Keyboard, "jump", k(Key::F)).unwrap(), BindOutcome::AlreadyBound);
        assert_eq!(m.bind(Device::Keyboard, "jump", k(Key::E)).unwrap(), BindOutcome::Conflict(vec!["interact".into()]));
        assert!(!m.sources(Device::Keyboard, "jump").contains(&k(Key::E)), "el conflicto no cambia nada");
        let quitadas = m.bind_replace(Device::Keyboard, "jump", k(Key::E)).unwrap();
        assert_eq!(quitadas, vec!["interact".to_string()]);
        assert!(m.sources(Device::Keyboard, "interact").is_empty());
        assert_eq!(m.sources(Device::Keyboard, "jump"), &[k(Key::Space), k(Key::F), k(Key::E)]);
        // maximo
        assert_eq!(m.bind(Device::Keyboard, "jump", k(Key::Q)), Err(RemapError::Full));
        assert_eq!(m.bind_replace(Device::Keyboard, "jump", k(Key::Q)), Err(RemapError::Full));
        assert!(m.all_conflicts(Device::Keyboard).is_empty());
    }

    #[test]
    fn errores_de_dispositivo_y_accion() {
        let mut m = ActionMap::standard();
        assert_eq!(m.bind(Device::Gamepad, "jump", k(Key::F)), Err(RemapError::WrongDevice));
        assert!(matches!(m.bind(Device::Keyboard, "zz", k(Key::F)), Err(RemapError::UnknownAction(_))));
        assert!(matches!(m.rebind(Device::Keyboard, "zz", k(Key::F)), Err(RemapError::UnknownAction(_))));
        assert!(!m.unbind(Device::Keyboard, "zz", k(Key::F)));
    }

    #[test]
    fn contextos_distintos_no_chocan() {
        let mut m = ActionMap::new(vec![
            ActionDef::new("a", "A", &[k(Key::E)], &[]).context("juego"),
            ActionDef::new("ok", "OK", &[], &[]).context("menu"),
            ActionDef::new("b", "B", &[], &[]).context("juego"),
        ]);
        assert_eq!(m.bind(Device::Keyboard, "ok", k(Key::E)).unwrap(), BindOutcome::Added);
        assert_eq!(m.bind(Device::Keyboard, "b", k(Key::E)).unwrap(), BindOutcome::Conflict(vec!["a".into()]));
    }

    #[test]
    fn rebind_unbind_reset() {
        let mut m = ActionMap::standard();
        m.rebind(Device::Keyboard, "move_forward", k(Key::Z)).unwrap();
        assert_eq!(m.sources(Device::Keyboard, "move_forward"), &[k(Key::Z)]);
        assert!(!m.is_default(Device::Keyboard) && m.is_default(Device::Gamepad));
        assert!(m.unbind(Device::Keyboard, "move_forward", k(Key::Z)));
        assert!(m.sources(Device::Keyboard, "move_forward").is_empty());
        m.reset(Device::Keyboard, "move_forward");
        assert_eq!(m.sources(Device::Keyboard, "move_forward"), &[k(Key::W), k(Key::Up)]);
        m.clear(Device::Keyboard, "jump");
        m.reset_all(Device::Keyboard);
        assert!(m.is_default(Device::Keyboard));
    }

    #[test]
    fn texto_ida_y_vuelta_y_errores() {
        let mut m = ActionMap::standard();
        m.rebind(Device::Keyboard, "jump", k(Key::Z)).unwrap();
        m.clear(Device::Gamepad, "interact");
        let lines = m.to_lines();
        assert_eq!(lines, vec!["bind jump kb key:Z", "bind interact pad"]);
        let mut n = ActionMap::standard();
        for l in &lines {
            let w: Vec<&str> = l.split_whitespace().skip(1).collect();
            n.apply_bind(&w).unwrap();
        }
        assert_eq!(n, m);
        let mut n = ActionMap::standard();
        for mal in [&["jump"][..], &["zz", "kb"], &["jump", "tv"], &["jump", "kb", "pad:South"], &["jump", "kb", "key:Nope"], &["jump", "kb", "key:A", "key:B", "key:C", "key:D"]] {
            assert!(n.apply_bind(mal).is_err(), "{mal:?}");
        }
        assert!(n.is_default(Device::Keyboard), "los errores no dejan cambios a medias");
    }

    #[test]
    fn apply_to_bindings_heredados() {
        let mut m = ActionMap::standard();
        m.rebind(Device::Keyboard, "move_forward", k(Key::Z)).unwrap();
        m.rebind(Device::Keyboard, "jump", k(Key::F)).unwrap();
        let mut inp = Input::new();
        m.apply_to(&mut inp.bindings);
        inp.set_key(Key::W, true);
        assert_eq!(inp.axes().move_y, 0.0, "W ya no avanza");
        inp.set_key(Key::Z, true);
        assert_eq!(inp.axes().move_y, 1.0);
        inp.set_key(Key::F, true);
        assert!(inp.held(Action::Jump));
        inp.set_key(Key::Ctrl, true);
        assert!(inp.held(Action::Run));
    }

    #[test]
    fn valores_de_accion_con_teclado_y_mando() {
        let m = ActionMap::standard();
        let mut i = Input::new();
        assert!(!i.action_down(&m, "jump"));
        i.set_pad_button(PadButton::South, true);
        assert!(i.action_down(&m, "jump"));
        assert_eq!(i.action_value(&m, Device::Keyboard, "jump"), 0.0);
        i.set_pad_axis(PadAxis::LeftY, 1.0);
        assert!((i.action_value(&m, Device::Gamepad, "move_forward") - 1.0).abs() < 1e-6);
        assert_eq!(i.action_value(&m, Device::Gamepad, "move_back"), 0.0);
        i.set_pad_axis(PadAxis::LeftY, -0.1);
        assert_eq!(i.action_value(&m, Device::Gamepad, "move_back"), 0.0, "zona muerta");
        i.set_pad_axis(PadAxis::LeftY, -0.575);
        assert!((i.action_value(&m, Device::Gamepad, "move_back") - 0.5).abs() < 1e-5);
    }

    #[test]
    fn captura_espera_soltar_y_toma_la_siguiente() {
        let m = ActionMap::standard();
        // Enter pulsado al abrir la captura: se ignora hasta soltarlo
        let mut c = Capture::begin("jump", Device::Keyboard, &[k(Key::Enter)]);
        assert_eq!(c.update(&[k(Key::Enter)], &m), CaptureState::Waiting);
        assert_eq!(c.update(&[], &m), CaptureState::Waiting);
        assert_eq!(c.update(&[Source::Pad(PadButton::South)], &m), CaptureState::Waiting, "otro perfil no cuenta");
        assert_eq!(c.update(&[k(Key::Enter)], &m), CaptureState::Captured { source: k(Key::Enter), conflicts: vec![] });
        // resuelta: no cambia
        assert!(matches!(c.update(&[k(Key::Q)], &m), CaptureState::Captured { source, .. } if source == k(Key::Enter)));
        // conflicto informado
        let mut c = Capture::begin("jump", Device::Keyboard, &[]);
        assert_eq!(c.update(&[k(Key::E)], &m), CaptureState::Captured { source: k(Key::E), conflicts: vec!["interact".into()] });
        // reservadas cancelan
        let mut c = Capture::begin("jump", Device::Keyboard, &[]);
        assert_eq!(c.update(&[k(Key::Escape)], &m), CaptureState::Cancelled);
        let mut c = Capture::begin("jump", Device::Gamepad, &[]);
        assert_eq!(c.update(&[Source::Pad(PadButton::Start)], &m), CaptureState::Cancelled);
        // ejes
        let mut c = Capture::begin("jump", Device::Gamepad, &[]);
        assert!(matches!(c.update(&[Source::Axis(PadAxis::RightX, false)], &m), CaptureState::Captured { .. }));
    }

    #[test]
    fn held_sources_desde_input() {
        let mut i = Input::new();
        i.set_key(Key::W, true);
        i.set_pad_button(PadButton::East, true);
        i.set_pad_axis(PadAxis::RightX, -0.9);
        i.set_pad_axis(PadAxis::LeftX, 0.3);
        let h = i.held_sources();
        assert_eq!(h.len(), 3);
        assert!(h.contains(&k(Key::W)) && h.contains(&Source::Pad(PadButton::East)) && h.contains(&Source::Axis(PadAxis::RightX, false)));
    }
}
