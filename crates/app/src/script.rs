//! Guion de entrada simulada para `--script`. Sintaxis: órdenes separadas por `;`.
//!
//! * `w@0-2`: mantener la tecla (`w a s d e space up down enter x`; `enter`/`x` solo afectan a la interfaz; `e` es la acción de interactuar) entre los segundos 0 y 2.
//! * `yaw@1=90`, `pitch@1=-10`: girar la cámara esos grados en el segundo 1 (un solo golpe).
//! * `f1@3`, `f2@3`, `f3@3` (inspector), `f7@3` (cámara libre), `f10@3` (pantalla de opciones, con `--settings`): pulsar la tecla de función en el segundo 3.

use crate::game::Input;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Hold { key: String, t0: f32, t1: f32 },
    Look { t: f32, dyaw: f32, dpitch: f32 },
    Press { key: String, t: f32 },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Script(pub Vec<Event>);

fn num(s: &str) -> Result<f32, String> {
    s.trim().parse::<f32>().map_err(|_| format!("número inválido `{s}`"))
}

impl Script {
    pub fn parse(src: &str) -> Result<Script, String> {
        let mut out = Vec::new();
        for cmd in src.split(';').map(str::trim).filter(|c| !c.is_empty()) {
            let (key, rest) = cmd.split_once('@').ok_or(format!("`{cmd}`: falta `@`"))?;
            let key = key.trim().to_lowercase();
            match key.as_str() {
                "yaw" | "pitch" => {
                    let (t, v) = rest.split_once('=').ok_or(format!("`{cmd}`: use {key}@t=grados"))?;
                    let (t, v) = (num(t)?, num(v)?.to_radians());
                    out.push(if key == "yaw" { Event::Look { t, dyaw: v, dpitch: 0.0 } } else { Event::Look { t, dyaw: 0.0, dpitch: v } });
                }
                "f1" | "f2" | "f3" | "f7" | "f10" => out.push(Event::Press { key, t: num(rest)? }),
                "w" | "a" | "s" | "d" | "e" | "space" | "up" | "down" | "enter" | "x" => {
                    let (a, b) = rest.split_once('-').ok_or(format!("`{cmd}`: use {key}@inicio-fin"))?;
                    let (t0, t1) = (num(a)?, num(b)?);
                    if t1 < t0 {
                        return Err(format!("`{cmd}`: fin antes del inicio"));
                    }
                    out.push(Event::Hold { key, t0, t1 });
                }
                _ => return Err(format!("`{cmd}`: tecla desconocida `{key}`")),
            }
        }
        Ok(Script(out))
    }

    /// Entrada mantenida en el instante `t` (segundos).
    pub fn held(&self, t: f32) -> Input {
        let on = |k: &str| self.0.iter().any(|e| matches!(e, Event::Hold { key, t0, t1 } if key == k && t >= *t0 && t < *t1));
        let ax = |p: &str, n: &str| on(p) as i32 as f32 - on(n) as i32 as f32;
        Input { fwd: ax("w", "s"), right: ax("d", "a"), up: ax("up", "down"), jump: on("space"), interact: on("e") }
    }

    /// Teclas de la interfaz mantenidas en `t` como un `input::Input` (para el crate `ui`: confirmar = e/space/enter,
    /// cancelar = x, arriba/abajo = up/down o w/s).
    pub fn ui_input(&self, t: f32) -> input::Input {
        let on = |k: &str| self.0.iter().any(|e| matches!(e, Event::Hold { key, t0, t1 } if key == k && t >= *t0 && t < *t1));
        let mut i = input::Input::new();
        for (name, k) in [("w", input::Key::W), ("a", input::Key::A), ("s", input::Key::S), ("d", input::Key::D), ("e", input::Key::E), ("space", input::Key::Space), ("up", input::Key::Up), ("down", input::Key::Down), ("enter", input::Key::Enter), ("x", input::Key::X)] {
            i.set_key(k, on(name));
        }
        i
    }

    /// Giros de cámara (yaw, pitch en radianes) y teclas de función con `t0 <= t < t1`.
    pub fn instant(&self, t0: f32, t1: f32) -> (f32, f32, Vec<String>) {
        // tolerancia para que un evento en el límite exacto de un fotograma no se pierda por redondeo de f32
        let (t0, t1) = (t0 - 1e-4, t1 - 1e-4);
        let (mut y, mut p, mut keys) = (0.0, 0.0, vec![]);
        for e in &self.0 {
            match e {
                Event::Look { t, dyaw, dpitch } if *t >= t0 && *t < t1 => {
                    y += dyaw;
                    p += dpitch;
                }
                Event::Press { key, t } if *t >= t0 && *t < t1 => keys.push(key.clone()),
                _ => {}
            }
        }
        (y, p, keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_y_muestrea() {
        let s = Script::parse("w@0-2; space@1-1.1; yaw@0.5=90; f3@1").unwrap();
        assert_eq!(s.0.len(), 4);
        assert_eq!(s.held(0.5).fwd, 1.0);
        assert!(!s.held(0.5).jump && s.held(1.05).jump);
        assert_eq!(s.held(2.5).fwd, 0.0);
        let (y, _, k) = s.instant(0.0, 1.0);
        assert!((y - std::f32::consts::FRAC_PI_2).abs() < 1e-5 && k.is_empty());
        assert_eq!(s.instant(1.0, 2.0).2, vec!["f3".to_string()]);
    }

    #[test]
    fn teclas_de_interfaz_del_guion() {
        let s = Script::parse("enter@1-1.1; x@2-2.1; down@3-4").unwrap();
        assert!(s.ui_input(1.05).ui_held(input::UiAction::Confirm));
        assert!(!s.ui_input(1.5).ui_held(input::UiAction::Confirm));
        assert!(s.ui_input(2.05).ui_held(input::UiAction::Cancel));
        assert!(s.ui_input(3.5).ui_held(input::UiAction::Down));
    }

    #[test]
    fn evento_en_el_limite_de_un_fotograma_no_se_pierde() {
        let s = Script::parse("f3@0.1; yaw@0.5=10").unwrap();
        let dt = 1.0 / 60.0;
        let n: usize = (0..60).map(|f| s.instant(f as f32 * dt, f as f32 * dt + dt).2.len()).sum();
        assert_eq!(n, 1);
        let looks: usize = (0..60).filter(|&f| s.instant(f as f32 * dt, f as f32 * dt + dt).0 != 0.0).count();
        assert_eq!(looks, 1);
    }

    #[test]
    fn errores() {
        assert!(Script::parse("q@0-1").is_err());
        assert!(Script::parse("w@2-1").is_err());
        assert!(Script::parse("w").is_err());
        assert!(Script::parse("yaw@1").is_err());
    }
}
