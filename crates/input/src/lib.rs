//! Entrada abstracta: teclado, raton y mando (gilrs, opcional) -> acciones y ejes.
//! No depende de winit: la aplicacion traduce sus eventos a `Key`.

use std::collections::HashSet;

pub mod remap;
pub use remap::{ActionDef, ActionMap, BindOutcome, Capture, CaptureState, Device, PadAxis, PadButton, Source};

/// Teclas que el motor entiende (independiente del sistema de ventanas).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    W,
    A,
    S,
    D,
    Space,
    Shift,
    E,
    Up,
    Down,
    Left,
    Right,
    Enter,
    Backspace,
    /// Cancelar de la interfaz (la aplicacion puede reservar Escape para salir).
    X,
    Q,
    R,
    F,
    C,
    V,
    Z,
    Tab,
    Escape,
    Ctrl,
    Alt,
    N1,
    N2,
    N3,
    N4,
}

/// Acciones abstractas de la interfaz (menus, dialogos, pantallas). Se obtienen con [`UiNav`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiAction {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Cancel,
}

/// Acciones abstractas con estado "mantenida".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Jump,
    /// Camara libre: bajar.
    Descend,
    Run,
    Interact,
}

/// Teclas asociadas a cada direccion / accion.
#[derive(Clone, Debug)]
pub struct Bindings {
    pub forward: Vec<Key>,
    pub back: Vec<Key>,
    pub left: Vec<Key>,
    pub right: Vec<Key>,
    pub actions: Vec<(Action, Key)>,
}

impl Default for Bindings {
    fn default() -> Self {
        Bindings {
            forward: vec![Key::W],
            back: vec![Key::S],
            left: vec![Key::A],
            right: vec![Key::D],
            actions: vec![(Action::Jump, Key::Space), (Action::Descend, Key::Shift), (Action::Interact, Key::E)],
        }
    }
}

/// Zona muerta radial con reescalado: 0 dentro de `dz`, 1 en el borde.
pub fn deadzone(x: f32, y: f32, dz: f32) -> (f32, f32) {
    let m = (x * x + y * y).sqrt();
    if m <= dz || m <= 1e-6 {
        return (0.0, 0.0);
    }
    let s = ((m - dz) / (1.0 - dz)).min(1.0) / m;
    (x * s, y * s)
}

/// Curva de respuesta: `expo` = 1 lineal, 2 cuadratica (mas fina cerca del centro).
pub fn curve(v: f32, expo: f32) -> f32 {
    v.signum() * v.abs().powf(expo)
}

/// Valores de ejes ya combinados, listos para el juego.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Axes {
    /// Adelante (+) / atras (-).
    pub move_y: f32,
    /// Derecha (+) / izquierda (-).
    pub move_x: f32,
    /// Camara libre: subir (+) / bajar (-).
    pub vertical: f32,
}

#[derive(Default)]
struct Pad {
    lx: f32,
    ly: f32,
    rx: f32,
    ry: f32,
    jump: bool,
    run: bool,
    interact: bool,
    descend: bool,
    /// Cruceta: arriba, abajo, izquierda, derecha.
    dpad: [bool; 4],
    /// Confirmar / cancelar de la interfaz (botones sur / este).
    confirm: bool,
    cancel: bool,
}

pub struct Input {
    pub bindings: Bindings,
    pub deadzone: f32,
    pub move_expo: f32,
    pub look_expo: f32,
    /// Velocidad de giro de camara con el stick a tope (rad/s).
    pub look_speed: f32,
    keys: HashSet<Key>,
    pad: Pad,
    pad_buttons: HashSet<PadButton>,
    pad_axes: [f32; 4],
    #[cfg(feature = "gamepad")]
    gilrs: Option<gilrs::Gilrs>,
}

impl Default for Input {
    fn default() -> Self {
        Self::new()
    }
}

impl Input {
    pub fn new() -> Self {
        Input {
            bindings: Bindings::default(),
            deadzone: 0.15,
            move_expo: 1.0,
            look_expo: 2.0,
            look_speed: 2.6,
            keys: HashSet::new(),
            pad: Pad::default(),
            pad_buttons: HashSet::new(),
            pad_axes: [0.0; 4],
            #[cfg(feature = "gamepad")]
            gilrs: gilrs::Gilrs::new().ok(),
        }
    }

    pub fn set_key(&mut self, k: Key, down: bool) {
        if down {
            self.keys.insert(k);
        } else {
            self.keys.remove(&k);
        }
    }

    /// Fija un boton del mando por su nombre generico (backends y pruebas; `poll` lo hace con gilrs).
    pub fn set_pad_button(&mut self, b: PadButton, down: bool) {
        if down {
            self.pad_buttons.insert(b);
        } else {
            self.pad_buttons.remove(&b);
        }
    }

    /// Fija un eje del mando (-1..1; los gatillos 0..1).
    pub fn set_pad_axis(&mut self, a: PadAxis, v: f32) {
        self.pad_axes[a.index()] = v.clamp(-1.0, 1.0);
    }

    /// Valor 0..1 de una fuente: tecla/boton = 0 o 1; eje = magnitud en su sentido (con zona muerta del eje).
    pub fn source_value(&self, s: Source) -> f32 {
        match s {
            Source::Key(k) => self.keys.contains(&k) as i32 as f32,
            Source::Pad(b) => self.pad_buttons.contains(&b) as i32 as f32,
            Source::Axis(a, pos) => {
                let v = self.pad_axes[a.index()] * if pos { 1.0 } else { -1.0 };
                if v <= self.deadzone {
                    0.0
                } else {
                    ((v - self.deadzone) / (1.0 - self.deadzone)).min(1.0)
                }
            }
        }
    }

    /// Todas las fuentes mantenidas ahora, en orden estable (teclas, botones, ejes por encima de 0,5).
    pub fn held_sources(&self) -> Vec<Source> {
        let mut v: Vec<Source> = self.keys.iter().map(|&k| Source::Key(k)).chain(self.pad_buttons.iter().map(|&b| Source::Pad(b))).collect();
        for a in PadAxis::ALL {
            for pos in [true, false] {
                if self.pad_axes[a.index()] * if pos { 1.0 } else { -1.0 } > 0.5 {
                    v.push(Source::Axis(a, pos));
                }
            }
        }
        v.sort_by_key(|s| s.to_string());
        v
    }

    /// Valor 0..1 de una accion del mapa para un dispositivo (el maximo de sus fuentes).
    pub fn action_value(&self, map: &ActionMap, dev: Device, id: &str) -> f32 {
        map.sources(dev, id).iter().map(|&s| self.source_value(s)).fold(0.0, f32::max)
    }

    /// ¿Esta mantenida la accion del mapa en cualquiera de los dos perfiles?
    pub fn action_down(&self, map: &ActionMap, id: &str) -> bool {
        [Device::Keyboard, Device::Gamepad].iter().any(|&d| self.action_value(map, d, id) > 0.5)
    }

    fn any(&self, ks: &[Key]) -> bool {
        ks.iter().any(|k| self.keys.contains(k))
    }

    pub fn held(&self, a: Action) -> bool {
        let kb = self.bindings.actions.iter().any(|&(x, k)| x == a && self.keys.contains(&k));
        kb || match a {
            Action::Jump => self.pad.jump,
            Action::Run => self.pad.run,
            Action::Interact => self.pad.interact,
            Action::Descend => self.pad.descend,
        }
    }

    /// Hay un mando conectado y con backend disponible.
    pub fn has_gamepad(&self) -> bool {
        #[cfg(feature = "gamepad")]
        {
            return self.gilrs.as_ref().is_some_and(|g| g.gamepads().next().is_some());
        }
        #[allow(unreachable_code)]
        false
    }

    /// Procesa los eventos pendientes del mando. Llamar una vez por fotograma.
    pub fn poll(&mut self) {
        #[cfg(feature = "gamepad")]
        if let Some(g) = self.gilrs.as_mut() {
            use gilrs::{Axis, Button, EventType};
            while let Some(ev) = g.next_event() {
                match ev.event {
                    EventType::AxisChanged(a, v, _) => {
                        let pa = match a {
                            Axis::LeftStickX => Some(PadAxis::LeftX),
                            Axis::LeftStickY => Some(PadAxis::LeftY),
                            Axis::RightStickX => Some(PadAxis::RightX),
                            Axis::RightStickY => Some(PadAxis::RightY),
                            _ => None,
                        };
                        if let Some(pa) = pa {
                            self.pad_axes[pa.index()] = v;
                        }
                    }
                    EventType::ButtonPressed(b, _) | EventType::ButtonReleased(b, _) => {
                        if let Some(pb) = PadButton::from_gilrs(b) {
                            if matches!(ev.event, EventType::ButtonPressed(..)) {
                                self.pad_buttons.insert(pb);
                            } else {
                                self.pad_buttons.remove(&pb);
                            }
                        }
                    }
                    EventType::Disconnected => {
                        self.pad_buttons.clear();
                        self.pad_axes = [0.0; 4];
                    }
                    _ => {}
                }
                match ev.event {
                    EventType::AxisChanged(a, v, _) => match a {
                        Axis::LeftStickX => self.pad.lx = v,
                        Axis::LeftStickY => self.pad.ly = v,
                        Axis::RightStickX => self.pad.rx = v,
                        Axis::RightStickY => self.pad.ry = v,
                        _ => {}
                    },
                    EventType::ButtonPressed(b, _) | EventType::ButtonReleased(b, _) => {
                        let d = matches!(ev.event, EventType::ButtonPressed(..));
                        match b {
                            Button::South => {
                                self.pad.jump = d;
                                self.pad.confirm = d;
                            }
                            Button::East => {
                                self.pad.interact = d;
                                self.pad.cancel = d;
                            }
                            Button::West => self.pad.interact = d,
                            Button::DPadUp => self.pad.dpad[0] = d,
                            Button::DPadDown => self.pad.dpad[1] = d,
                            Button::DPadLeft => self.pad.dpad[2] = d,
                            Button::DPadRight => self.pad.dpad[3] = d,
                            Button::LeftTrigger | Button::LeftTrigger2 | Button::RightTrigger2 => self.pad.run = d,
                            Button::RightTrigger => self.pad.descend = d,
                            _ => {}
                        }
                    }
                    EventType::Disconnected => self.pad = Pad::default(),
                    _ => {}
                }
            }
        }
    }

    /// Fija la cruceta (arriba, abajo, izquierda, derecha) y los botones confirmar/cancelar (pruebas y otros backends).
    pub fn set_pad_ui(&mut self, dpad: [bool; 4], confirm: bool, cancel: bool) {
        self.pad.dpad = dpad;
        self.pad.confirm = confirm;
        self.pad.cancel = cancel;
    }

    /// ¿Está mantenida ahora esta acción de interfaz? Teclado (flechas, W/A/S/D, Enter/Espacio/E = confirmar,
    /// Retroceso/X = cancelar), cruceta y stick izquierdo (por encima de 0,6).
    pub fn ui_held(&self, a: UiAction) -> bool {
        let k = |ks: &[Key]| self.any(ks);
        let (lx, ly) = (self.pad.lx, self.pad.ly);
        match a {
            UiAction::Up => k(&[Key::Up, Key::W]) || self.pad.dpad[0] || ly > 0.6,
            UiAction::Down => k(&[Key::Down, Key::S]) || self.pad.dpad[1] || ly < -0.6,
            UiAction::Left => k(&[Key::Left, Key::A]) || self.pad.dpad[2] || lx < -0.6,
            UiAction::Right => k(&[Key::Right, Key::D]) || self.pad.dpad[3] || lx > 0.6,
            UiAction::Confirm => k(&[Key::Enter, Key::Space, Key::E]) || self.pad.confirm,
            UiAction::Cancel => k(&[Key::Backspace, Key::X]) || self.pad.cancel,
        }
    }

    /// Fija el estado del mando a mano (pruebas y otros backends).
    pub fn set_pad_sticks(&mut self, left: (f32, f32), right: (f32, f32)) {
        (self.pad.lx, self.pad.ly) = left;
        (self.pad.rx, self.pad.ry) = right;
    }

    /// Ejes de movimiento: teclado (+-1) sumado al stick izquierdo, recortado a [-1, 1].
    pub fn axes(&self) -> Axes {
        let k = |p: &[Key], n: &[Key]| self.any(p) as i32 as f32 - self.any(n) as i32 as f32;
        let (lx, ly) = deadzone(self.pad.lx, self.pad.ly, self.deadzone);
        let b = &self.bindings;
        let up = self.held(Action::Jump) as i32 as f32 - self.held(Action::Descend) as i32 as f32;
        Axes {
            move_y: (k(&b.forward, &b.back) + curve(ly, self.move_expo)).clamp(-1.0, 1.0),
            move_x: (k(&b.right, &b.left) + curve(lx, self.move_expo)).clamp(-1.0, 1.0),
            vertical: up,
        }
    }

    /// Giro de camara (yaw, pitch) en radianes para este fotograma con el stick derecho.
    /// Mismo signo que el delta del raton: derecha/abajo positivos.
    pub fn look_delta(&self, dt: f32) -> (f32, f32) {
        let (rx, ry) = deadzone(self.pad.rx, self.pad.ry, self.deadzone);
        let s = self.look_speed * dt;
        (curve(rx, self.look_expo) * s, -curve(ry, self.look_expo) * s)
    }
}

const UI_ACTIONS: [UiAction; 6] = [UiAction::Up, UiAction::Down, UiAction::Left, UiAction::Right, UiAction::Confirm, UiAction::Cancel];

/// Navegacion de interfaz: convierte el estado mantenido en pulsaciones discretas. Una accion salta al pulsarse y,
/// si se mantiene, se repite tras `delay` segundos cada `rate` (solo las direcciones; confirmar/cancelar no repiten).
#[derive(Clone, Debug)]
pub struct UiNav {
    pub delay: f32,
    pub rate: f32,
    /// Por accion: segundos hasta la proxima repeticion, o `None` si no esta mantenida.
    timers: [Option<f32>; 6],
}

impl Default for UiNav {
    fn default() -> Self {
        UiNav { delay: 0.4, rate: 0.09, timers: [None; 6] }
    }
}

impl UiNav {
    pub fn new() -> Self {
        Self::default()
    }

    /// Avanza `dt` segundos contra el estado actual de `input` y devuelve las acciones disparadas (en orden fijo).
    pub fn update(&mut self, input: &Input, dt: f32) -> Vec<UiAction> {
        let mut out = Vec::new();
        for (i, &a) in UI_ACTIONS.iter().enumerate() {
            if !input.ui_held(a) {
                self.timers[i] = None;
                continue;
            }
            let repeats = i < 4;
            match self.timers[i] {
                None => {
                    out.push(a);
                    self.timers[i] = Some(self.delay);
                }
                Some(t) if repeats => {
                    let mut t = t - dt;
                    while t <= 0.0 {
                        out.push(a);
                        t += self.rate.max(0.01);
                    }
                    self.timers[i] = Some(t);
                }
                Some(_) => {}
            }
        }
        out
    }

    /// Olvida lo mantenido: la proxima pulsacion vuelve a disparar al instante.
    pub fn reset(&mut self) {
        self.timers = [None; 6];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teclado_wasd() {
        let mut i = Input::new();
        assert_eq!(i.axes(), Axes::default());
        i.set_key(Key::W, true);
        i.set_key(Key::D, true);
        let a = i.axes();
        assert_eq!((a.move_y, a.move_x), (1.0, 1.0));
        i.set_key(Key::S, true);
        assert_eq!(i.axes().move_y, 0.0);
        i.set_key(Key::W, false);
        assert_eq!(i.axes().move_y, -1.0);
    }

    #[test]
    fn salto_y_bajar() {
        let mut i = Input::new();
        i.set_key(Key::Space, true);
        assert!(i.held(Action::Jump));
        assert_eq!(i.axes().vertical, 1.0);
        i.set_key(Key::Shift, true);
        assert_eq!(i.axes().vertical, 0.0);
    }

    #[test]
    fn zona_muerta_y_curva() {
        assert_eq!(deadzone(0.1, 0.05, 0.15), (0.0, 0.0));
        let (x, y) = deadzone(1.0, 0.0, 0.15);
        assert!((x - 1.0).abs() < 1e-6 && y == 0.0);
        let (x, _) = deadzone(0.575, 0.0, 0.15);
        assert!((x - 0.5).abs() < 1e-5);
        assert!((curve(-0.5, 2.0) + 0.25).abs() < 1e-6);
    }

    #[test]
    fn stick_mueve_y_mira() {
        let mut i = Input::new();
        i.set_pad_sticks((0.0, 1.0), (1.0, 0.0));
        assert_eq!(i.axes().move_y, 1.0);
        let (yaw, pitch) = i.look_delta(0.5);
        assert!(yaw > 0.0 && pitch == 0.0);
        i.set_pad_sticks((0.05, 0.05), (0.05, 0.0));
        assert_eq!(i.axes(), Axes::default());
        assert_eq!(i.look_delta(1.0), (0.0, 0.0));
    }

    #[test]
    fn ui_nav_pulsa_y_repite() {
        let mut i = Input::new();
        let mut n = UiNav::new();
        assert!(n.update(&i, 0.016).is_empty());
        i.set_key(Key::Down, true);
        assert_eq!(n.update(&i, 0.016), vec![UiAction::Down]);
        assert!(n.update(&i, 0.1).is_empty(), "antes del retardo no repite");
        assert!(n.update(&i, 0.2).is_empty());
        assert_eq!(n.update(&i, 0.15), vec![UiAction::Down], "tras el retardo repite");
        i.set_key(Key::Down, false);
        assert!(n.update(&i, 0.5).is_empty());
        i.set_key(Key::Down, true);
        assert_eq!(n.update(&i, 0.016), vec![UiAction::Down], "soltar y volver a pulsar vuelve a disparar");
    }

    #[test]
    fn ui_confirmar_no_repite_y_mando_cruceta() {
        let mut i = Input::new();
        let mut n = UiNav::new();
        i.set_key(Key::Enter, true);
        assert_eq!(n.update(&i, 0.0), vec![UiAction::Confirm]);
        assert!(n.update(&i, 2.0).is_empty());
        i.set_key(Key::Enter, false);
        i.set_pad_ui([true, false, false, false], false, true);
        assert_eq!(n.update(&i, 0.0), vec![UiAction::Up, UiAction::Cancel]);
        i.set_pad_ui([false; 4], false, false);
        i.set_pad_sticks((0.0, -0.9), (0.0, 0.0));
        assert_eq!(n.update(&i, 0.0), vec![UiAction::Down]);
    }
}
