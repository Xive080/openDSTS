//! Entrada de un fotograma del visor y guion de entrada simulada (`--script`).
//!
//! [`FrameInput`] resume lo que hace falta a cámaras y visores: teclas mantenidas y pulsadas (por nombre en minúsculas:
//! `w a s d q e shift ctrl space up down left right enter x`; pulsaciones sueltas: `f tab f3 g`), movimiento y botones
//! del ratón, rueda, posición del cursor y si está sobre el panel.
//!
//! Sintaxis del guion (órdenes separadas por `;`, tiempos en segundos):
//! * `w@0-2`: mantener la tecla entre 0 y 2 s (cualquiera de las mantenibles).
//! * `f@1`, `tab@2`, `f3@3`, `g@4`: pulsar una vez en ese instante.
//! * `drag@1=30,0`: arrastrar con el botón izquierdo (dx,dy en píxeles) en ese instante; `pan@1=30,0` con el derecho.
//! * `wheel@1=3`: girar la rueda 3 pasos (negativo = alejar).
//! * `click@1=40,60`: mover el cursor a esos píxeles y pulsar el botón izquierdo (para el panel).
//! * `type@1=hola`: teclear ese texto (campos de texto del panel); `backspace@1`, `delete@1`, `home@1`, `end@1` y `escape@1`
//!   son pulsaciones sueltas de edición (el texto no puede llevar `;`).

use std::collections::HashSet;

/// Entrada de un fotograma.
#[derive(Debug, Clone, Default)]
pub struct FrameInput {
    keys: HashSet<String>,
    /// Pulsaciones sueltas de este fotograma (`f`, `tab`, `f3`, ...).
    pub pressed: Vec<String>,
    pub mouse_delta: (f32, f32),
    pub left: bool,
    pub right: bool,
    pub middle: bool,
    pub wheel: f32,
    /// Cursor en píxeles de la ventana.
    pub cursor: (f32, f32),
    /// El botón izquierdo se pulsó en este fotograma.
    pub clicked: bool,
    /// El cursor está sobre el panel lateral (la cámara ignora ratón y rueda).
    pub over_panel: bool,
    /// Caracteres tecleados en este fotograma (para los campos de texto).
    pub typed: Vec<char>,
}

impl FrameInput {
    pub fn held(&self, k: &str) -> bool {
        self.keys.contains(k)
    }
    pub fn set_held(&mut self, k: &str, down: bool) {
        if down {
            self.keys.insert(k.to_string());
        } else {
            self.keys.remove(k);
        }
    }
    pub fn was_pressed(&self, k: &str) -> bool {
        self.pressed.iter().any(|p| p == k)
    }
    /// Copia sin teclas mantenidas ni pulsaciones (para la cámara mientras se edita un texto); conserva el ratón.
    pub fn without_keys(&self) -> FrameInput {
        FrameInput { keys: HashSet::new(), pressed: Vec::new(), typed: Vec::new(), ..self.clone() }
    }
    /// Olvida lo de un solo fotograma (pulsaciones, delta, rueda, clic, texto tecleado).
    pub fn end_frame(&mut self) {
        self.typed.clear();
        self.pressed.clear();
        self.mouse_delta = (0.0, 0.0);
        self.wheel = 0.0;
        self.clicked = false;
    }
}

const HOLD: [&str; 14] = ["w", "a", "s", "d", "q", "e", "shift", "ctrl", "space", "up", "down", "left", "right", "enter"];
const HOLD_X: [&str; 1] = ["x"];
const PRESS: [&str; 12] = ["f", "tab", "f3", "g", "escape", "backspace", "delete", "home", "end", "z", "y", "n"];

/// Una orden del guion.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Hold { key: String, t0: f32, t1: f32 },
    Press { key: String, t: f32 },
    Drag { t: f32, dx: f32, dy: f32, button: u8 },
    Wheel { t: f32, n: f32 },
    Click { t: f32, x: f32, y: f32 },
    Type { t: f32, text: String },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Script(pub Vec<Event>);

fn num(s: &str) -> Result<f32, String> {
    s.trim().parse::<f32>().map_err(|_| format!("número inválido `{s}`"))
}
fn pair(s: &str) -> Result<(f32, f32), String> {
    let (a, b) = s.split_once(',').ok_or(format!("`{s}`: use x,y"))?;
    Ok((num(a)?, num(b)?))
}

impl Script {
    pub fn parse(src: &str) -> Result<Script, String> {
        let mut out = Vec::new();
        for cmd in src.split(';').map(str::trim).filter(|c| !c.is_empty()) {
            let (key, rest) = cmd.split_once('@').ok_or(format!("`{cmd}`: falta `@`"))?;
            let key = key.trim().to_lowercase();
            let k = key.as_str();
            let ev = match k {
                "type" => {
                    let (t, v) = rest.split_once('=').ok_or(format!("`{cmd}`: use type@t=texto"))?;
                    Event::Type { t: num(t)?, text: v.to_string() }
                }
                "drag" | "pan" | "wheel" | "click" => {
                    let (t, v) = rest.split_once('=').ok_or(format!("`{cmd}`: use {k}@t=valor"))?;
                    let t = num(t)?;
                    match k {
                        "wheel" => Event::Wheel { t, n: num(v)? },
                        "click" => {
                            let (x, y) = pair(v)?;
                            Event::Click { t, x, y }
                        }
                        _ => {
                            let (dx, dy) = pair(v)?;
                            Event::Drag { t, dx, dy, button: if k == "drag" { 0 } else { 1 } }
                        }
                    }
                }
                _ if PRESS.contains(&k) => Event::Press { key, t: num(rest)? },
                _ if HOLD.contains(&k) || HOLD_X.contains(&k) => {
                    let (a, b) = rest.split_once('-').ok_or(format!("`{cmd}`: use {k}@inicio-fin"))?;
                    let (t0, t1) = (num(a)?, num(b)?);
                    if t1 < t0 {
                        return Err(format!("`{cmd}`: fin antes del inicio"));
                    }
                    Event::Hold { key, t0, t1 }
                }
                _ => return Err(format!("`{cmd}`: orden desconocida `{k}`")),
            };
            out.push(ev);
        }
        Ok(Script(out))
    }

    /// Duración mínima que cubre el guion (último instante + 0,1 s).
    pub fn duration(&self) -> f32 {
        if self.0.is_empty() {
            return 0.0;
        }
        self.0.iter().map(|e| match e {
            Event::Hold { t1, .. } => *t1,
            Event::Press { t, .. } | Event::Drag { t, .. } | Event::Wheel { t, .. } | Event::Click { t, .. } | Event::Type { t, .. } => *t,
        }).fold(0.0, f32::max) + 0.1
    }

    /// Rellena `inp` con el estado en el intervalo [t, t+dt): teclas mantenidas en `t` y sucesos que caen dentro.
    pub fn apply(&self, t: f32, dt: f32, inp: &mut FrameInput) {
        // tolerancia de 0,1 ms: 6 fotogramas a 60 Hz no suman exactamente 0,1 en coma flotante
        let inside = |x: f32| x >= t - 1e-4 && x < t + dt - 1e-4;
        for e in &self.0 {
            match e {
                Event::Hold { key, t0, t1 } => inp.set_held(key, t >= *t0 && t < *t1),
                Event::Press { key, t: tt } if inside(*tt) => inp.pressed.push(key.clone()),
                Event::Drag { t: tt, dx, dy, button } if inside(*tt) => {
                    inp.mouse_delta.0 += dx;
                    inp.mouse_delta.1 += dy;
                    inp.left |= *button == 0;
                    inp.right |= *button == 1;
                }
                Event::Wheel { t: tt, n } if inside(*tt) => inp.wheel += n,
                Event::Click { t: tt, x, y } if inside(*tt) => {
                    inp.cursor = (*x, *y);
                    inp.clicked = true;
                }
                Event::Type { t: tt, text } if inside(*tt) => inp.typed.extend(text.chars()),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_todas_las_formas() {
        let s = Script::parse("w@0-2; f@1; drag@1=30,-4; pan@2=1,2; wheel@3=-2; click@4=40,60; tab@5; x@0-1").unwrap();
        assert_eq!(s.0.len(), 8);
        assert!(matches!(s.0[2], Event::Drag { button: 0, .. }));
        assert!(matches!(s.0[3], Event::Drag { button: 1, .. }));
        assert!((s.duration() - 5.1).abs() < 1e-5);
    }
    #[test]
    fn teclear_y_editar() {
        let s = Script::parse("type@0.5=hola mundo; backspace@1;end@1.2").unwrap();
        assert_eq!(s.0[0], Event::Type { t: 0.5, text: "hola mundo".into() });
        let mut i = FrameInput::default();
        s.apply(0.45, 0.1, &mut i);
        assert_eq!(i.typed.iter().collect::<String>(), "hola mundo");
        let c = i.without_keys();
        assert!(c.typed.is_empty());
        i.end_frame();
        assert!(i.typed.is_empty());
        assert!(Script::parse("type@1").is_err());
    }
    #[test]
    fn errores_claros() {
        for bad in ["w", "w@2-1", "zzz@1", "drag@1=3", "wheel@x=1", "click@1=1"] {
            assert!(Script::parse(bad).is_err(), "{bad}");
        }
        assert!(Script::parse("").unwrap().0.is_empty());
    }
    #[test]
    fn aplica_por_intervalos() {
        let s = Script::parse("w@0-1;f@0.5;drag@0.5=10,5;wheel@0.5=2;click@0.5=7,9").unwrap();
        let mut i = FrameInput::default();
        s.apply(0.0, 0.1, &mut i);
        assert!(i.held("w") && i.pressed.is_empty() && !i.left);
        i.end_frame();
        s.apply(0.45, 0.1, &mut i);
        assert!(i.was_pressed("f") && i.left && i.mouse_delta == (10.0, 5.0) && i.wheel == 2.0 && i.clicked && i.cursor == (7.0, 9.0));
        i.end_frame();
        i.left = false;
        s.apply(1.5, 0.1, &mut i);
        assert!(!i.held("w") && i.pressed.is_empty());
    }
}
