//! Entrada abstracta: teclado, raton y mando (gilrs, opcional) -> acciones y ejes.
//! No depende de winit: la aplicacion traduce sus eventos a `Key`.

use std::collections::HashSet;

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
                            Button::South => self.pad.jump = d,
                            Button::West | Button::East => self.pad.interact = d,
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
}
