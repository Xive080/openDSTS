//! Sintaxis de los comandos de cámara de los guiones (`camera`, `camera_zone`, `camera_shake`...).
//!
//! El crate no sabe qué es una cámara: solo da la gramática de los comandos y los convierte en [`CameraCmd`]
//! (datos), para que el anfitrión del juego los ejecute y el validador ([`crate::validate`]) detecte antes de jugar
//! los nombres mal escritos, los argumentos que faltan y los números inválidos.
//!
//! ```text
//! camera MODO [blend]          third|first|fixed|side|iso|orbit; transición en segundos (por defecto 0.8)
//! camera_zone ZONA|off [blend] entra en una zona de cámara del mapa (off = vuelve a la cámara de juego)
//! camera_cut                   el cambio en curso termina ya y el siguiente es un corte
//! camera_push MODO [blend]     como camera, guardando el modo actual
//! camera_pop [blend]           vuelve al modo guardado por camera_push
//! camera_shake I [dur]         temblor de intensidad I (m) que dura dur s (0.6 por defecto)
//! camera_fov F|off [blend]     FOV vertical en grados (off = el del modo)
//! camera_look ENTIDAD [blend]  mira a una entidad del mapa; también camera_look x y z [blend]
//! camera_look_off [blend]      deja de mirar
//! camera_path NOMBRE [vel]     recorre una ruta con nombre (--cam-paths); vel multiplica la velocidad
//! camera_wait                  espera a que acabe la transición o la ruta; luego el guion sigue
//! camera_roll GRADOS [blend]   inclina la cámara (0 la endereza)
//! ```
use crate::{Cmd, Script};

/// Nombres de los comandos de cámara.
pub const CAMERA_COMMANDS: [&str; 12] = [
    "camera", "camera_zone", "camera_cut", "camera_push", "camera_pop", "camera_shake", "camera_fov", "camera_look", "camera_look_off", "camera_path",
    "camera_wait", "camera_roll",
];
/// Modos aceptados por `camera` y `camera_push`.
pub const CAMERA_MODES: [&str; 6] = ["third", "first", "fixed", "side", "iso", "orbit"];

/// Un objetivo de mirada.
#[derive(Clone, Debug, PartialEq)]
pub enum LookTarget {
    Entity(String),
    Point([f32; 3]),
}

/// Comando de cámara ya interpretado.
#[derive(Clone, Debug, PartialEq)]
pub enum CameraCmd {
    Mode { mode: String, blend: Option<f32> },
    Zone { zone: Option<String>, blend: Option<f32> },
    Cut,
    Push { mode: String, blend: Option<f32> },
    Pop { blend: Option<f32> },
    Shake { intensity: f32, duration: f32 },
    Fov { deg: Option<f32>, blend: Option<f32> },
    Look { target: LookTarget, blend: Option<f32> },
    LookOff { blend: Option<f32> },
    Path { name: String, speed: f32 },
    Wait,
    Roll { deg: f32, blend: Option<f32> },
}

/// ¿Es `name` un comando de cámara?
pub fn is_camera_command(name: &str) -> bool {
    CAMERA_COMMANDS.contains(&name)
}

fn num(s: &str, what: &str) -> Result<f32, String> {
    s.parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{what} no es un número: '{s}'"))
}
fn blend(a: Option<&String>) -> Result<Option<f32>, String> {
    match a {
        None => Ok(None),
        Some(s) => {
            let b = num(s, "el tiempo de transición")?;
            if b < 0.0 { Err("el tiempo de transición no puede ser negativo".into()) } else { Ok(Some(b)) }
        }
    }
}
fn mode(a: &str) -> Result<String, String> {
    let canon = match a {
        "third_person" => "third",
        "first_person" => "first",
        "fixed_zone" => "fixed",
        "lateral" => "side",
        "isometric" => "iso",
        x => x,
    };
    if CAMERA_MODES.contains(&canon) { Ok(canon.to_string()) } else { Err(format!("modo de cámara desconocido '{a}' ({})", CAMERA_MODES.join("|"))) }
}
fn arity(name: &str, a: &[String], lo: usize, hi: usize, uso: &str) -> Result<(), String> {
    if a.len() < lo || a.len() > hi { Err(format!("{name}: uso: {uso}")) } else { Ok(()) }
}

/// Interpreta `name args`. `Ok(None)` si no es un comando de cámara; `Err` si lo es pero está mal escrito.
pub fn parse_camera(name: &str, a: &[String]) -> Result<Option<CameraCmd>, String> {
    if !is_camera_command(name) {
        return Ok(None);
    }
    let c = match name {
        "camera" => {
            arity(name, a, 1, 2, "camera MODO [blend]")?;
            CameraCmd::Mode { mode: mode(&a[0])?, blend: blend(a.get(1))? }
        }
        "camera_push" => {
            arity(name, a, 1, 2, "camera_push MODO [blend]")?;
            CameraCmd::Push { mode: mode(&a[0])?, blend: blend(a.get(1))? }
        }
        "camera_zone" => {
            arity(name, a, 1, 2, "camera_zone ZONA|off [blend]")?;
            CameraCmd::Zone { zone: (a[0] != "off").then(|| a[0].clone()), blend: blend(a.get(1))? }
        }
        "camera_cut" => {
            arity(name, a, 0, 0, "camera_cut")?;
            CameraCmd::Cut
        }
        "camera_pop" => {
            arity(name, a, 0, 1, "camera_pop [blend]")?;
            CameraCmd::Pop { blend: blend(a.first())? }
        }
        "camera_shake" => {
            arity(name, a, 1, 2, "camera_shake INTENSIDAD [duración]")?;
            let intensity = num(&a[0], "la intensidad")?;
            let duration = a.get(1).map_or(Ok(0.6), |s| num(s, "la duración"))?;
            if intensity < 0.0 || duration <= 0.0 {
                return Err("camera_shake: intensidad >= 0 y duración > 0".into());
            }
            if intensity > 5.0 || duration > 60.0 {
                return Err("camera_shake: intensidad <= 5 m y duración <= 60 s".into());
            }
            CameraCmd::Shake { intensity, duration }
        }
        "camera_fov" => {
            arity(name, a, 1, 2, "camera_fov GRADOS|off [blend]")?;
            if a[0] == "off" {
                CameraCmd::Fov { deg: None, blend: blend(a.get(1))? }
            } else {
                let f = num(&a[0], "el FOV")?;
                if !(1.0..=170.0).contains(&f) {
                    return Err(format!("camera_fov: {f} fuera de 1..170 grados"));
                }
                CameraCmd::Fov { deg: Some(f), blend: blend(a.get(1))? }
            }
        }
        "camera_look" => {
            arity(name, a, 1, 4, "camera_look ENTIDAD [blend] | camera_look x y z [blend]")?;
            // un nombre no se parece a un número: 3 o 4 argumentos con x y z numéricos = punto
            if a.len() >= 3 {
                let p = [num(&a[0], "x")?, num(&a[1], "y")?, num(&a[2], "z")?];
                CameraCmd::Look { target: LookTarget::Point(p), blend: blend(a.get(3))? }
            } else {
                if a[0].parse::<f32>().is_ok() {
                    return Err("camera_look: con coordenadas hacen falta tres (x y z)".into());
                }
                CameraCmd::Look { target: LookTarget::Entity(a[0].clone()), blend: blend(a.get(1))? }
            }
        }
        "camera_look_off" => {
            arity(name, a, 0, 1, "camera_look_off [blend]")?;
            CameraCmd::LookOff { blend: blend(a.first())? }
        }
        "camera_path" => {
            arity(name, a, 1, 2, "camera_path NOMBRE [velocidad]")?;
            let speed = a.get(1).map_or(Ok(1.0), |s| num(s, "la velocidad"))?;
            if speed <= 0.0 {
                return Err("camera_path: la velocidad debe ser > 0".into());
            }
            CameraCmd::Path { name: a[0].clone(), speed }
        }
        "camera_wait" => {
            arity(name, a, 0, 0, "camera_wait")?;
            CameraCmd::Wait
        }
        "camera_roll" => {
            arity(name, a, 1, 2, "camera_roll GRADOS [blend]")?;
            let deg = num(&a[0], "los grados")?;
            if deg.abs() > 180.0 {
                return Err(format!("camera_roll: {deg} fuera de -180..180 grados"));
            }
            CameraCmd::Roll { deg, blend: blend(a.get(1))? }
        }
        _ => unreachable!(),
    };
    Ok(Some(c))
}

/// Errores de sintaxis de los comandos de cámara de un guion: `(evento, línea, mensaje)`.
pub fn check_script(sc: &Script) -> Vec<(String, usize, String)> {
    let mut out = Vec::new();
    for e in &sc.events {
        for i in &e.body {
            if let Cmd::Game { name, args } = &i.cmd {
                let a: Vec<String> = args.iter().map(|t| t.text.clone()).collect();
                if let Err(m) = parse_camera(name, &a) {
                    out.push((e.name.clone(), i.line, m));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    #[test]
    fn interpreta_los_doce_comandos() {
        let p = |n: &str, a: &[&str]| parse_camera(n, &s(a)).unwrap().unwrap();
        assert_eq!(p("camera", &["third_person", "1.5"]), CameraCmd::Mode { mode: "third".into(), blend: Some(1.5) });
        assert_eq!(p("camera_zone", &["off"]), CameraCmd::Zone { zone: None, blend: None });
        assert_eq!(p("camera_zone", &["sala", "2"]), CameraCmd::Zone { zone: Some("sala".into()), blend: Some(2.0) });
        assert_eq!(p("camera_cut", &[]), CameraCmd::Cut);
        assert_eq!(p("camera_push", &["iso"]), CameraCmd::Push { mode: "iso".into(), blend: None });
        assert_eq!(p("camera_pop", &[]), CameraCmd::Pop { blend: None });
        assert_eq!(p("camera_shake", &["0.3"]), CameraCmd::Shake { intensity: 0.3, duration: 0.6 });
        assert_eq!(p("camera_fov", &["40", "1"]), CameraCmd::Fov { deg: Some(40.0), blend: Some(1.0) });
        assert_eq!(p("camera_look", &["npc", "0.5"]), CameraCmd::Look { target: LookTarget::Entity("npc".into()), blend: Some(0.5) });
        assert_eq!(p("camera_look", &["1", "2", "3"]), CameraCmd::Look { target: LookTarget::Point([1.0, 2.0, 3.0]), blend: None });
        assert_eq!(p("camera_look_off", &[]), CameraCmd::LookOff { blend: None });
        assert_eq!(p("camera_path", &["intro", "2"]), CameraCmd::Path { name: "intro".into(), speed: 2.0 });
        assert_eq!(p("camera_wait", &[]), CameraCmd::Wait);
        assert_eq!(p("camera_roll", &["-10"]), CameraCmd::Roll { deg: -10.0, blend: None });
        assert_eq!(parse_camera("play", &s(&["x"])), Ok(None));
    }
    #[test]
    fn rechaza_lo_mal_escrito() {
        for (n, a) in [("camera", vec![]), ("camera", vec!["volar"]), ("camera", vec!["third", "-1"]), ("camera_shake", vec!["x"]), ("camera_fov", vec!["500"]), ("camera_shake", vec!["1e30"]), ("camera_roll", vec!["1e30"]), ("camera_look", vec!["1", "2"]), ("camera_wait", vec!["ya"]), ("camera_path", vec!["a", "0"]), ("camera_roll", vec![])] {
            assert!(parse_camera(n, &s(&a)).is_err(), "{n} {a:?}");
        }
    }
    #[test]
    fn el_validador_reconoce_los_comandos_de_camara() {
        let src = "event e\n when trigger t\n camera third 1\n camera_shake 0.2 1\n camera_wait\n camera volar\n camera_fov 999\n play x\n";
        let sc = Script::parse(src).unwrap();
        let issues = crate::validate(&sc, &crate::ValidateOpts::default());
        let errs: Vec<_> = issues.iter().filter(|i| i.error).collect();
        assert_eq!(errs.len(), 2, "{issues:?}");
        assert_eq!(errs[0].line, 6);
        assert!(errs[0].msg.contains("volar") && errs[1].msg.contains("999"));
        assert_eq!(check_script(&sc).len(), 2);
        // con lista cerrada de comandos del anfitrión, los de cámara siguen siendo válidos y `play` no
        let mut o = crate::ValidateOpts::default();
        o.commands = Some(Default::default());
        let m = crate::validate(&Script::parse("event e\n when trigger t\n camera_wait\n play x\n").unwrap(), &o);
        assert_eq!(m.iter().filter(|i| i.error).count(), 1, "{m:?}");
    }
}
