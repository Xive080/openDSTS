//! Conexión mínima del crate `events` con el juego (solo con la feature `events`).
//!
//! `--events guion.ev` carga un guion de eventos y lo vigila (recarga en caliente). Los
//! `event` de los triggers del mapa (`Game::update`) disparan `when trigger NOMBRE`; cada
//! paso se vacían los cambios de `state` para los `when change` y se avanza el ejecutor.
//! Sin interfaz propia todavía: el anfitrión imprime diálogos por consola, elige siempre
//! la primera opción y registra los comandos del juego como no implementados.
//! Sin la feature o sin `--events` el comportamiento del juego no cambia.
//!
//! El guion, el `Store`, el inventario y el ejecutor viven en `EventGlue`, que la app conserva
//! al cambiar de mapa (`enter_map`): un evento en curso no se pierde. El estado se une al
//! guardado con `snapshot`/`restore`: variables e inventario van en `SaveData` y el ejecutor
//! en la sección `events` (registrada en un `state::Registry`), de modo que se puede guardar a
//! mitad de un evento y reanudarlo después, incluso en otro mapa.
use events::{drive, reload_if_changed, Ctx, EventHost, Reload, Reply, Runner, Script, ValidateOpts, Watcher, WhenKind};
use state::{Change, Inventory, ItemChange, Meta, Registry, SaveData, Store};
use std::cell::RefCell;
use std::rc::Rc;

/// Nombre de la sección de guardado del ejecutor de eventos.
pub const SECTION: &str = "events";
/// Nombre de la sección de guardado de la cámara.
pub const CAMERA_SECTION: &str = "camera";

/// Anfitrión que escribe en consola.
pub struct LogHost;
impl EventHost for LogHost {
    fn say(&mut self, _id: u64, who: &str, text: &str) -> Reply {
        println!("[evento] {}{text}", if who.is_empty() { String::new() } else { format!("{who}: ") });
        Reply::Done
    }
    fn choice(&mut self, _id: u64, prompt: &str, options: &[String]) -> Reply {
        println!("[evento] {prompt} {options:?} -> {}", options[0]);
        Reply::Choice(0)
    }
    fn command(&mut self, _id: u64, name: &str, args: &[String]) -> Reply {
        println!("[evento] comando del juego sin implementar: {name} {args:?}");
        Reply::Done
    }
    fn begin(&mut self, e: &str) { println!("[evento] inicio {e}") }
    fn end(&mut self, e: &str) { println!("[evento] fin {e}") }
    fn failed(&mut self, e: &str, line: usize, msg: &str) { println!("[evento] FALLO {e} (línea {line}): {msg}") }
}

/// Guion, estado y ejecutor de una sesión.
pub struct EventGlue {
    pub script: Script,
    pub store: Store,
    pub inv: Inventory,
    /// Compartido con `registry` para guardarlo como sección.
    pub runner: Rc<RefCell<Runner>>,
    registry: Registry,
    watcher: Watcher,
    host: Box<dyn EventHost>,
    /// Recibe los cambios de variables e inventario antes de que `when change` los consuma (p. ej. el HUD).
    pub observer: Option<Box<dyn FnMut(&[Change], &[ItemChange])>>,
}
impl EventGlue {
    /// Carga el guion de `path`; `Err` si no se lee, no parsea o no valida.
    pub fn open(path: &str, map_name: &str) -> Result<EventGlue, String> {
        Self::open_with(path, map_name, Box::new(LogHost))
    }
    /// Como `open` con otro anfitrión (la interfaz de diálogos del juego, o uno de pruebas).
    pub fn open_with(path: &str, map_name: &str, host: Box<dyn EventHost>) -> Result<EventGlue, String> {
        let runner = Rc::new(RefCell::new(Runner::new()));
        let mut registry = Registry::new();
        registry.register(SECTION, runner.clone()).map_err(|e| e.to_string())?;
        let mut g = EventGlue { script: Script::default(), store: Store::new(), inv: Inventory::new(), runner, registry, watcher: Watcher::new(path), host, observer: None };
        if let Reload::Failed(e) = reload_if_changed(&mut g.watcher, &mut g.script, &mut g.runner.borrow_mut(), &ValidateOpts::default()) {
            return Err(e);
        }
        g.script.apply_defines(&mut g.store)?;
        g.fire(WhenKind::Enter, map_name);
        Ok(g)
    }
    /// Une el estado de la cámara al guardado: la sección `camera` (modo, pila, zona, efectos). Se vuelve a llamar al
    /// cambiar de mapa con la cámara nueva (la anterior deja de guardarse).
    pub fn register_camera(&mut self, rig: Rc<RefCell<camera::CameraRig>>) {
        let mut reg = Registry::new();
        // el ejecutor primero; los nombres no chocan, así que no puede fallar
        let _ = reg.register(SECTION, self.runner.clone());
        let _ = reg.register(CAMERA_SECTION, rig);
        self.registry = reg;
    }
    /// Dispara `when KIND NAME`.
    pub fn fire(&mut self, kind: WhenKind, name: &str) {
        self.runner.borrow_mut().fire(&self.script, kind, name, &self.store, &self.inv);
    }
    /// El jugador pulsó la acción junto a algo interactuable (`when interact NOMBRE`).
    pub fn on_interact(&mut self, event: &str) { self.fire(WhenKind::Interact, event) }
    /// Se cargó otro mapa: dispara `when enter MAPA` sin tocar el evento en curso (queda en cola detrás).
    pub fn enter_map(&mut self, map_name: &str) { self.fire(WhenKind::Enter, map_name) }
    /// Foto del estado para guardar: variables, inventario y la sección `events`.
    pub fn snapshot(&self, version: u32, meta: Meta) -> SaveData {
        let mut d = SaveData::capture(version, meta, &self.store, &self.inv);
        self.registry.collect(&mut d);
        d
    }
    /// Restaura variables, inventario y ejecutor desde un guardado. Los eventos pendientes se
    /// reanudan en el siguiente `tick` (la solicitud en curso se vuelve a emitir al anfitrión).
    pub fn restore(&mut self, d: &SaveData) -> Result<(), String> {
        d.apply(&mut self.store, &mut self.inv).map_err(|e| e.to_string())?;
        let errs = self.registry.restore(d);
        match errs.first() {
            Some((n, e)) => Err(format!("sección '{n}': {e}")),
            None => Ok(()),
        }
    }
    /// Un trigger del mapa (su `event`) se disparó.
    pub fn on_trigger(&mut self, event: &str) { self.fire(WhenKind::Trigger, event) }
    /// Recarga si cambió el fichero, reacciona a cambios de estado y avanza `dt` segundos.
    pub fn tick(&mut self, dt: f64) {
        let opts = ValidateOpts::with_store(&self.store);
        match reload_if_changed(&mut self.watcher, &mut self.script, &mut self.runner.borrow_mut(), &opts) {
            Reload::Unchanged => {}
            Reload::Loaded { compatible, reason } => {
                println!("[evento] guion recargado{}", if compatible { String::new() } else { format!(" (eventos en curso abortados: {reason})") });
                if let Err(e) = self.script.apply_defines(&mut self.store) {
                    println!("[evento] AVISO: {e}");
                }
            }
            Reload::Failed(e) => println!("[evento] recarga rechazada: {e}"),
        }
        let (changes, items) = (self.store.drain_changes(), self.inv.drain_changes());
        if let Some(o) = self.observer.as_mut() {
            o(&changes, &items);
        }
        let mut keys: Vec<String> = changes.into_iter().map(|c| c.key).collect();
        keys.extend(items.into_iter().map(|c| format!("item.{}", c.id)));
        self.runner.borrow_mut().react_keys(&self.script, &keys, &self.store, &self.inv);
        let r = drive(&mut self.runner.borrow_mut(), &self.script, &mut Ctx { store: &mut self.store, inv: &mut self.inv }, self.host.as_mut(), dt);
        if let Err(e) = r {
            println!("[evento] error del anfitrión: {e}");
            self.runner.borrow_mut().abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trigger_del_mapa_dispara_el_evento() {
        let p = std::env::temp_dir().join(format!("glue_{}.ev", std::process::id()));
        std::fs::write(&p, "define var n 0\nevent e\n when trigger zona_a\n add var n 1\nevent m\n when enter mapa.dmap\n add var n 10\n").unwrap();
        let mut g = EventGlue::open(p.to_str().unwrap(), "mapa.dmap").unwrap();
        g.tick(0.016);
        assert_eq!(g.store.get_int("n"), Some(10));
        g.on_trigger("otra");
        g.on_trigger("zona_a");
        g.tick(0.016);
        assert_eq!(g.store.get_int("n"), Some(11));
        std::fs::remove_file(&p).ok();
        assert!(EventGlue::open("/no/existe.ev", "m").is_err());
    }

    const GUION: &str = "define var n 0\nevent largo\n when trigger inicio\n set var n 1\n wait 2\n add var n 10\n say \"fin\"\nevent mapa_b\n when enter b.dmap\n add var n 100\nevent tecla\n when interact cartel\n add var n 1000\n";
    fn guion(tag: &str) -> String {
        let p = std::env::temp_dir().join(format!("glue_{tag}_{}.ev", std::process::id()));
        std::fs::write(&p, GUION).unwrap();
        p.to_str().unwrap().to_string()
    }

    #[test]
    fn el_evento_sobrevive_al_cambio_de_mapa_y_al_guardado() {
        let p = guion("mapa");
        let mut g = EventGlue::open(&p, "a.dmap").unwrap();
        g.on_trigger("inicio");
        g.tick(0.5);
        assert_eq!(g.store.get_int("n"), Some(1));
        assert_eq!(g.runner.borrow().current(), Some("largo"));
        // cambio de mapa: la app conserva el glue y avisa; el evento sigue en curso
        g.enter_map("b.dmap");
        g.tick(0.5);
        assert_eq!(g.runner.borrow().current(), Some("largo"), "no se pierde el evento");
        // guardar a mitad de evento (texto completo, ida y vuelta por SaveData)
        let texto = g.snapshot(1, Meta::default()).to_string();
        assert!(texto.contains("section events"), "{texto}");
        // otra sesión (otro mapa) reanuda desde el guardado
        let mut h = EventGlue::open(&p, "b.dmap").unwrap();
        h.restore(&SaveData::parse(&texto).unwrap()).unwrap();
        assert_eq!(h.store.get_int("n"), Some(1));
        assert_eq!(h.runner.borrow().current(), Some("largo"));
        h.tick(1.2);
        assert_eq!(h.store.get_int("n"), Some(1), "aún espera");
        h.tick(1.0);
        // acabó la espera: suma 10 y dice "fin" (LogHost responde en el acto); luego corre mapa_b (100)
        assert_eq!(h.store.get_int("n"), Some(111));
        assert!(h.runner.borrow().is_idle());
        // el glue original, sin recargar, llega al mismo resultado
        g.tick(1.5);
        assert_eq!(g.store.get_int("n"), Some(111));
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn interactuar_dispara_when_interact() {
        let p = guion("interact");
        let mut g = EventGlue::open(&p, "a.dmap").unwrap();
        g.on_interact("otro");
        g.tick(0.016);
        assert_eq!(g.store.get_int("n"), Some(0));
        g.on_interact("cartel");
        g.tick(0.016);
        assert_eq!(g.store.get_int("n"), Some(1000));
        std::fs::remove_file(&p).ok();
    }
}
