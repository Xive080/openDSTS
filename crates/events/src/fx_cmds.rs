//! Sintaxis de los comandos de efectos, navegación, animación e idioma de los guiones.
//!
//! Igual que `camera_cmds`: el crate solo da la gramática y la validación; el anfitrión del juego los ejecuta.
//!
//! ```text
//! particles NOMBRE [en ENTIDAD | x y z]   lanza un efecto de partículas (en una entidad del mapa o en un punto)
//! particles_stop [NOMBRE]                 deja de emitir ese efecto (sin nombre: todos los lanzados por guion)
//! npc_goto ENTIDAD x y z [nowait]           mueve un NPC por la malla de navegación; el guion espera a que llegue
//!                                         (o a que se bloquee) salvo con `nowait`
//! anim_param ENTIDAD PARAM VALOR          parámetro del grafo de animación: número, true|false o `trigger`
//! lang CODIGO                             cambia el idioma de los textos
//! ```
use crate::{Cmd, Script};

/// Nombres de los comandos de este módulo.
pub const FX_COMMANDS: [&str; 5] = ["particles", "particles_stop", "npc_goto", "anim_param", "lang"];

/// Dónde se lanza un efecto.
#[derive(Clone, Debug, PartialEq)]
pub enum FxAt {
    /// En la posición actual de una entidad del mapa o NPC.
    Entity(String),
    Point([f32; 3]),
    /// Sin lugar: el origen del mapa.
    Origin,
}

/// Valor de un parámetro de animación.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamVal {
    Num(f32),
    Bool(bool),
    Trigger,
}

/// Comando ya interpretado.
#[derive(Clone, Debug, PartialEq)]
pub enum FxCmd {
    Particles { name: String, at: FxAt },
    ParticlesStop { name: Option<String> },
    Goto { entity: String, to: [f32; 3], wait: bool },
    AnimParam { entity: String, param: String, value: ParamVal },
    Lang { code: String },
}

pub fn is_fx_command(name: &str) -> bool {
    FX_COMMANDS.contains(&name)
}

fn num(s: &str, what: &str) -> Result<f32, String> {
    s.parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{what} no es un número: '{s}'"))
}
fn ident(s: &str, what: &str) -> Result<String, String> {
    if s.is_empty() || s.chars().any(|c| c.is_control() || c.is_whitespace()) {
        Err(format!("{what} inválido: '{s}'"))
    } else {
        Ok(s.to_string())
    }
}
fn point(a: &[String], what: &str) -> Result<[f32; 3], String> {
    Ok([num(&a[0], what)?, num(&a[1], what)?, num(&a[2], what)?])
}

/// Interpreta `name args`. `Ok(None)` si no es de este módulo; `Err` si lo es pero está mal escrito.
pub fn parse_fx(name: &str, a: &[String]) -> Result<Option<FxCmd>, String> {
    if !is_fx_command(name) {
        return Ok(None);
    }
    let c = match name {
        "particles" => {
            let uso = "particles NOMBRE [en ENTIDAD | x y z]";
            let n = ident(a.first().ok_or(format!("particles: uso: {uso}"))?, "el nombre del efecto")?;
            let at = match a.len() {
                1 => FxAt::Origin,
                3 if a[1] == "en" => FxAt::Entity(ident(&a[2], "la entidad")?),
                4 => FxAt::Point(point(&a[1..], "la coordenada")?),
                _ => return Err(format!("particles: uso: {uso}")),
            };
            FxCmd::Particles { name: n, at }
        }
        "particles_stop" => match a.len() {
            0 => FxCmd::ParticlesStop { name: None },
            1 => FxCmd::ParticlesStop { name: Some(ident(&a[0], "el nombre del efecto")?) },
            _ => return Err("particles_stop: uso: particles_stop [NOMBRE]".into()),
        },
        "npc_goto" => {
            let uso = "npc_goto ENTIDAD x y z [nowait]";
            if a.len() < 4 || a.len() > 5 {
                return Err(format!("npc_goto: uso: {uso}"));
            }
            let wait = match a.get(4).map(|s| s.as_str()) {
                None => true,
                Some("nowait") => false,
                Some(x) => return Err(format!("npc_goto: '{x}' no es 'nowait' (uso: {uso})")),
            };
            FxCmd::Goto { entity: ident(&a[0], "la entidad")?, to: point(&a[1..4], "la coordenada")?, wait }
        }
        "anim_param" => {
            if a.len() != 3 {
                return Err("anim_param: uso: anim_param ENTIDAD PARAM VALOR".into());
            }
            let value = match a[2].as_str() {
                "true" => ParamVal::Bool(true),
                "false" => ParamVal::Bool(false),
                "trigger" => ParamVal::Trigger,
                s => ParamVal::Num(num(s, "el valor")?),
            };
            FxCmd::AnimParam { entity: ident(&a[0], "la entidad")?, param: ident(&a[1], "el parámetro")?, value }
        }
        _ => {
            if a.len() != 1 {
                return Err("lang: uso: lang CODIGO".into());
            }
            FxCmd::Lang { code: ident(&a[0], "el idioma")? }
        }
    };
    Ok(Some(c))
}

/// Nombres de efectos y de entidades usados por el guion (para que el juego compruebe que existen).
pub fn used_names(sc: &Script) -> (Vec<String>, Vec<String>) {
    let (mut fx, mut ents) = (Vec::new(), Vec::new());
    for e in &sc.events {
        for i in &e.body {
            if let Cmd::Game { name, args } = &i.cmd {
                let a: Vec<String> = args.iter().map(|t| t.text.clone()).collect();
                match parse_fx(name, &a) {
                    Ok(Some(FxCmd::Particles { name, at })) => {
                        fx.push(name);
                        if let FxAt::Entity(e) = at {
                            ents.push(e);
                        }
                    }
                    Ok(Some(FxCmd::ParticlesStop { name: Some(n) })) => fx.push(n),
                    Ok(Some(FxCmd::Goto { entity, .. })) | Ok(Some(FxCmd::AnimParam { entity, .. })) => ents.push(entity),
                    _ => {}
                }
            }
        }
    }
    fx.sort();
    fx.dedup();
    ents.sort();
    ents.dedup();
    (fx, ents)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    #[test]
    fn particles_formas() {
        assert_eq!(parse_fx("particles", &s(&["humo"])).unwrap(), Some(FxCmd::Particles { name: "humo".into(), at: FxAt::Origin }));
        assert_eq!(parse_fx("particles", &s(&["humo", "en", "antorcha"])).unwrap(), Some(FxCmd::Particles { name: "humo".into(), at: FxAt::Entity("antorcha".into()) }));
        assert_eq!(parse_fx("particles", &s(&["humo", "1", "2", "3"])).unwrap(), Some(FxCmd::Particles { name: "humo".into(), at: FxAt::Point([1.0, 2.0, 3.0]) }));
        assert!(parse_fx("particles", &s(&[])).is_err());
        assert!(parse_fx("particles", &s(&["humo", "1", "2"])).is_err());
        assert!(parse_fx("particles", &s(&["humo", "1", "2", "x"])).is_err());
        assert!(parse_fx("particles", &s(&["humo", "1", "2", "NaN"])).is_err());
        assert!(parse_fx("particles", &s(&["humo", "a", "b"])).is_err());
    }
    #[test]
    fn goto_y_resto() {
        assert_eq!(parse_fx("npc_goto", &s(&["npc", "1", "0", "-2"])).unwrap(), Some(FxCmd::Goto { entity: "npc".into(), to: [1.0, 0.0, -2.0], wait: true }));
        assert!(matches!(parse_fx("npc_goto", &s(&["npc", "1", "0", "-2", "nowait"])).unwrap(), Some(FxCmd::Goto { wait: false, .. })));
        assert!(parse_fx("npc_goto", &s(&["npc", "1", "0", "-2", "ya"])).is_err());
        assert!(parse_fx("npc_goto", &s(&["npc", "1", "0"])).is_err());
        assert!(parse_fx("npc_goto", &s(&["npc", "inf", "0", "1"])).is_err());
        assert_eq!(parse_fx("particles_stop", &s(&[])).unwrap(), Some(FxCmd::ParticlesStop { name: None }));
        assert!(parse_fx("particles_stop", &s(&["a", "b"])).is_err());
        assert_eq!(parse_fx("anim_param", &s(&["e", "vel", "2.5"])).unwrap(), Some(FxCmd::AnimParam { entity: "e".into(), param: "vel".into(), value: ParamVal::Num(2.5) }));
        assert!(matches!(parse_fx("anim_param", &s(&["e", "p", "trigger"])).unwrap(), Some(FxCmd::AnimParam { value: ParamVal::Trigger, .. })));
        assert!(parse_fx("anim_param", &s(&["e", "p"])).is_err());
        assert!(parse_fx("anim_param", &s(&["e", "p", "mucho"])).is_err());
        assert_eq!(parse_fx("lang", &s(&["es"])).unwrap(), Some(FxCmd::Lang { code: "es".into() }));
        assert!(parse_fx("lang", &s(&[])).is_err());
        assert_eq!(parse_fx("otro", &s(&[])).unwrap(), None);
    }
    #[test]
    fn nombres_usados() {
        let sc = Script::parse("event e\n when trigger t\n particles humo en horno\n npc_goto ana 1 0 1\n particles_stop humo\n").unwrap();
        let (fx, ents) = used_names(&sc);
        assert_eq!(fx, vec!["humo"]);
        assert_eq!(ents, vec!["ana", "horno"]);
    }
}
