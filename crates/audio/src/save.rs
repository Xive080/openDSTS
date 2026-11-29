//! Estado de audio guardable: volumenes y silencio de los buses y la musica actual,
//! mediante `state::Persist` (texto). Se puede registrar en un `state::Registry`.
//!
//! Formato: `audio 1`, luego `bus NOMBRE VOLUMEN SILENCIO(0|1)` y `music ID` (opcional).
//! Los buses desconocidos al cargar se ignoran (tolerante a cambios del juego).
use crate::engine::AudioEngine;
use state::text::{quote, tokens};
use state::Persist;

/// Instantanea del estado de audio.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioSave {
    /// (nombre del bus, volumen, silenciado).
    pub buses: Vec<(String, f32, bool)>,
    /// Musica en curso.
    pub music: Option<String>,
}

impl AudioSave {
    /// Interpreta el texto guardado.
    pub fn parse(text: &str) -> Result<AudioSave, String> {
        let mut s = AudioSave::default();
        let mut header = false;
        for (i, line) in text.lines().enumerate() {
            let toks = tokens(line, i + 1).map_err(|e| e.to_string())?;
            let w: Vec<&str> = toks.iter().map(|t| t.text.as_str()).collect();
            match w.as_slice() {
                [] => {}
                ["audio", "1"] => header = true,
                ["audio", v] => return Err(format!("version de audio no soportada: {v}")),
                ["bus", name, vol, mute] => {
                    let v: f32 = vol.parse().map_err(|_| format!("linea {}: volumen no valido '{vol}'", i + 1))?;
                    s.buses.push((name.to_string(), v, *mute == "1"));
                }
                ["music", id] => s.music = Some(id.to_string()),
                _ => return Err(format!("linea {}: no se entiende '{line}'", i + 1)),
            }
        }
        if !header {
            return Err("falta la cabecera 'audio 1'".into());
        }
        Ok(s)
    }
    /// Escribe el texto.
    pub fn to_text(&self) -> String {
        let mut t = String::from("audio 1\n");
        for (n, v, m) in &self.buses {
            t += &format!("bus {} {} {}\n", quote(n), v, *m as u8);
        }
        if let Some(m) = &self.music {
            t += &format!("music {}\n", quote(m));
        }
        t
    }
}

impl Persist for AudioSave {
    fn save_text(&self) -> String {
        self.to_text()
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        *self = AudioSave::parse(text)?;
        Ok(())
    }
}

impl AudioEngine {
    /// Captura volumenes, silencios y musica actual.
    pub fn snapshot(&self) -> AudioSave {
        let b = self.mixer().buses();
        AudioSave {
            buses: b.ids().into_iter().map(|id| (b.name(id).to_string(), b.volume(id), b.muted(id))).collect(),
            music: self.current_music().map(str::to_string),
        }
    }
    /// Aplica un estado: buses por nombre y musica (con fundido `fade`; si la musica no esta
    /// registrada devuelve `Err` tras aplicar los buses).
    pub fn restore(&mut self, s: &AudioSave, fade: f32) -> crate::Result<()> {
        for (n, v, m) in &s.buses {
            self.set_bus_volume(n, *v);
            self.set_bus_muted(n, *m);
        }
        match &s.music {
            Some(id) => self.play_music(id, fade).map(|_| ()),
            None => {
                self.stop_music(fade);
                Ok(())
            }
        }
    }
}

impl Persist for AudioEngine {
    fn save_text(&self) -> String {
        self.snapshot().to_text()
    }
    fn load_text(&mut self, text: &str) -> Result<(), String> {
        let s = AudioSave::parse(text)?;
        self.restore(&s, 0.0).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Sound;

    fn eng() -> AudioEngine {
        let mut e = AudioEngine::new(1000, 8);
        e.register_sound("tema 1", Sound::constant(1.0, 10, 1000));
        e
    }
    #[test]
    fn save_and_load_roundtrip() {
        let mut a = eng();
        a.set_bus_volume("music", 0.3);
        a.set_bus_volume("master", 0.123456);
        a.set_bus_muted("effects", true);
        a.play_music("tema 1", 0.0).unwrap();
        let txt = a.save_text();
        let mut b = eng();
        b.load_text(&txt).unwrap();
        assert_eq!(b.snapshot(), a.snapshot());
        assert_eq!(b.current_music(), Some("tema 1"));
        assert_eq!(b.bus_volume("master"), Some(0.123456));
        assert_eq!(b.save_text(), txt);
    }
    #[test]
    fn persist_registry_and_errors() {
        let mut s = AudioSave::default();
        assert!(s.load_text("bus a 1 0").is_err());
        assert!(s.load_text("audio 2").is_err());
        assert!(s.load_text("audio 1\nbus x abc 0").is_err());
        s.load_text("audio 1\nbus desconocido 0.5 0\nmusic zz\n").unwrap();
        let mut e = eng();
        // Bus desconocido ignorado; musica no registrada -> Err.
        assert!(e.restore(&s, 0.0).is_err());
    }
}
