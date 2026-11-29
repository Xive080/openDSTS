//! Conexión mínima del crate `events` con el juego (solo con la feature `events`).
//!
//! `--events guion.ev` carga un guion de eventos y lo vigila (recarga en caliente). Los
//! `event` de los triggers del mapa (`Game::update`) disparan `when trigger NOMBRE`; cada
//! paso se vacían los cambios de `state` para los `when change` y se avanza el ejecutor.
//! Sin interfaz propia todavía: el anfitrión imprime diálogos por consola, elige siempre
//! la primera opción y registra los comandos del juego como no implementados.
//! Sin la feature o sin `--events` el comportamiento del juego no cambia.
use events::{drive, reload_if_changed, Ctx, EventHost, Reload, Reply, Runner, Script, ValidateOpts, Watcher, WhenKind};
use state::{Inventory, Store};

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
    pub runner: Runner,
    watcher: Watcher,
    host: LogHost,
}
impl EventGlue {
    /// Carga el guion de `path`; `Err` si no se lee, no parsea o no valida.
    pub fn open(path: &str, map_name: &str) -> Result<EventGlue, String> {
        let mut g = EventGlue { script: Script::default(), store: Store::new(), inv: Inventory::new(), runner: Runner::new(), watcher: Watcher::new(path), host: LogHost };
        match reload_if_changed(&mut g.watcher, &mut g.script, &mut g.runner, &ValidateOpts::default()) {
            Reload::Failed(e) => return Err(e),
            _ => {}
        }
        g.script.apply_defines(&mut g.store)?;
        g.fire(WhenKind::Enter, map_name);
        Ok(g)
    }
    /// Dispara `when KIND NAME`.
    pub fn fire(&mut self, kind: WhenKind, name: &str) {
        self.runner.fire(&self.script, kind, name, &self.store, &self.inv);
    }
    /// Un trigger del mapa (su `event`) se disparó.
    pub fn on_trigger(&mut self, event: &str) { self.fire(WhenKind::Trigger, event) }
    /// Recarga si cambió el fichero, reacciona a cambios de estado y avanza `dt` segundos.
    pub fn tick(&mut self, dt: f64) {
        let opts = ValidateOpts::with_store(&self.store);
        match reload_if_changed(&mut self.watcher, &mut self.script, &mut self.runner, &opts) {
            Reload::Unchanged => {}
            Reload::Loaded { compatible, reason } => {
                println!("[evento] guion recargado{}", if compatible { String::new() } else { format!(" (eventos en curso abortados: {reason})") });
                if let Err(e) = self.script.apply_defines(&mut self.store) {
                    println!("[evento] AVISO: {e}");
                }
            }
            Reload::Failed(e) => println!("[evento] recarga rechazada: {e}"),
        }
        self.runner.react(&self.script, &mut self.store, &mut self.inv);
        if let Err(e) = drive(&mut self.runner, &self.script, &mut Ctx { store: &mut self.store, inv: &mut self.inv }, &mut self.host, dt) {
            println!("[evento] error del anfitrión: {e}");
            self.runner.abort();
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
}
