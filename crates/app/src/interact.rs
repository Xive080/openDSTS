//! Fuente de interacción: tecla o botón de acción cerca de una entidad interactuable del mapa.
//!
//! No hay formato nuevo: una entidad `trigger` del `.dmap` con `prop interact true` es
//! interactuable en lugar de dispararse al entrar. Su `event` es el nombre que recibe
//! `when interact NOMBRE`, y `prop reach M` (por defecto 0.75) ensancha la caja M metros
//! para poder pulsar la acción un poco antes de pisarla.
//!
//! ```text
//! entity mostrador trigger
//!   pos 4 1 0
//!   half 1 1 0.5
//!   event tienda
//!   prop interact true
//!   prop reach 1.0
//! ```
//!
//! [`split_triggers`] separa los triggers normales (que van a [`crate::game::Game`]) de los
//! interactuables; [`nearest`] elige el más cercano al cuerpo del jugador y [`Edge`] convierte
//! la tecla mantenida en una pulsación (flanco), para que mantenerla no repita el evento.
use glam::Vec3;
use render::map::MapTrigger;
use world::{Kind, World};

/// Alcance por defecto (m) añadido a cada lado de la caja.
pub const DEFAULT_REACH: f32 = 0.75;

/// Entidad con la que se puede interactuar.
#[derive(Debug, Clone)]
pub struct Interactable {
    /// Caja ya ensanchada con el alcance.
    pub area: MapTrigger,
}

fn is_interactive(w: &World, name: &str) -> Option<f32> {
    let e = w.entity(name)?;
    if !matches!(e.kind, Kind::Trigger { .. }) {
        return None;
    }
    let on = matches!(e.prop("interact"), Some("true" | "1" | "yes" | "si" | "sí"));
    on.then(|| e.prop_f32("reach").filter(|r| r.is_finite() && *r >= 0.0).unwrap_or(DEFAULT_REACH))
}

/// Separa `triggers` (los del mapa cargado) en normales e interactuables según el mundo `w`.
pub fn split_triggers(w: &World, triggers: &[MapTrigger]) -> (Vec<MapTrigger>, Vec<Interactable>) {
    let (mut normal, mut inter) = (Vec::new(), Vec::new());
    for t in triggers {
        match is_interactive(w, &t.name) {
            Some(reach) => {
                let mut area = t.clone();
                area.half += Vec3::splat(reach);
                inter.push(Interactable { area });
            }
            None => normal.push(t.clone()),
        }
    }
    (normal, inter)
}

/// El interactuable más cercano (por su centro) que contiene `body`, si hay alguno.
pub fn nearest<'a>(items: &'a [Interactable], body: Vec3) -> Option<&'a Interactable> {
    items
        .iter()
        .filter(|i| i.area.contains(body))
        .min_by(|a, b| (a.area.center - body).length_squared().total_cmp(&(b.area.center - body).length_squared()))
}

/// Detector de flanco: `true` solo en el fotograma en que la tecla pasa de suelta a pulsada.
#[derive(Debug, Default, Clone, Copy)]
pub struct Edge {
    prev: bool,
}
impl Edge {
    pub fn pressed(&mut self, now: bool) -> bool {
        let r = now && !self.prev;
        self.prev = now;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;

    fn trig(name: &str, event: &str, c: Vec3) -> MapTrigger {
        MapTrigger { name: name.into(), event: event.into(), center: c, half: Vec3::new(1.0, 1.0, 0.5), rot: Quat::IDENTITY }
    }
    const SRC: &str = "dmap 1\nname t\n\nentity zona trigger\n  pos 0 1 0\n  half 1 1 0.5\n  event entrada\n\nentity mostrador trigger\n  pos 10 1 0\n  half 1 1 0.5\n  event tienda\n  prop interact true\n  prop reach 1.0\n\nentity cerca trigger\n  pos 10 1 1\n  half 0.2 1 0.2\n  event cartel\n  prop interact yes\n";
    fn mundo() -> (World, Vec<MapTrigger>) {
        let w = World::parse(SRC).unwrap();
        let t = vec![trig("zona", "entrada", Vec3::new(0.0, 1.0, 0.0)), trig("mostrador", "tienda", Vec3::new(10.0, 1.0, 0.0)), trig("cerca", "cartel", Vec3::new(10.0, 1.0, 1.0))];
        (w, t)
    }

    #[test]
    fn separa_normales_de_interactuables() {
        let (w, t) = mundo();
        let (n, i) = split_triggers(&w, &t);
        assert_eq!(n.iter().map(|x| x.event.as_str()).collect::<Vec<_>>(), ["entrada"]);
        assert_eq!(i.iter().map(|x| x.area.event.as_str()).collect::<Vec<_>>(), ["tienda", "cartel"]);
        // el alcance ensancha la caja: 0.5 + 1.0 en z para el mostrador
        assert!((i[0].area.half.z - 1.5).abs() < 1e-6);
        // sin prop reach vale el alcance por defecto
        assert!((i[1].area.half.x - (1.0 + DEFAULT_REACH)).abs() < 1e-6);
    }

    #[test]
    fn el_mas_cercano_dentro_del_alcance() {
        let (w, t) = mundo();
        let (_, i) = split_triggers(&w, &t);
        assert!(nearest(&i, Vec3::new(0.0, 0.9, 0.0)).is_none(), "lejos de todo");
        // 1,4 m de z del centro del mostrador: fuera de la caja original (0.5) pero dentro del alcance
        assert_eq!(nearest(&i, Vec3::new(10.0, 1.0, -1.4)).map(|x| x.area.event.as_str()), Some("tienda"));
        // donde se solapan gana el de centro más cercano
        assert_eq!(nearest(&i, Vec3::new(10.0, 1.0, 0.9)).map(|x| x.area.event.as_str()), Some("cartel"));
        assert_eq!(nearest(&i, Vec3::new(10.0, 1.0, 0.1)).map(|x| x.area.event.as_str()), Some("tienda"));
    }

    #[test]
    fn mantener_la_tecla_no_repite() {
        let mut e = Edge::default();
        let v: Vec<bool> = [false, true, true, true, false, true].iter().map(|&k| e.pressed(k)).collect();
        assert_eq!(v, [false, true, false, false, false, true]);
    }

    #[test]
    fn el_mapa_con_interact_vuelve_a_la_forma_canonica() {
        let (w, _) = mundo();
        let w2 = World::parse(&w.to_string()).unwrap();
        assert_eq!(w2.entity("mostrador").unwrap().prop("interact"), Some("true"));
        assert_eq!(w2.entity("mostrador").unwrap().prop_f32("reach"), Some(1.0));
        assert_eq!(w2.to_string(), w.to_string());
    }
}
