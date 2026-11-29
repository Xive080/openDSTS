//! API de alto nivel orientada a eventos: registro de sonidos por id de texto, `play`
//! con `PlayOpts`, musica con fundido/crossfade, buses por nombre y oyente.
//!
//! El motor no abre dispositivos: el juego (o un backend) llama a `render` por bloques.
//! `AudioEngine` es `Send`; para usarlo desde un hilo de audio real, envuelvelo en
//! `Arc<Mutex<_>>` en la capa de integracion.
use crate::bus::{BusId, MASTER};
use crate::mixer::{Mixer, SpatialSource, VoiceHandle, VoiceParams};
use crate::source::{LoopPoints, Sound, Source, StreamFactory};
use crate::spatial::{DistanceParams, Listener};
use crate::wav::{self, WavStream};
use crate::{AudioError, Result};
use std::collections::HashMap;
use std::path::PathBuf;

/// Opciones de reproduccion de un sonido.
#[derive(Clone, Debug)]
pub struct PlayOpts {
    /// Nombre del bus (por defecto `effects`).
    pub bus: Option<String>,
    /// Volumen de la voz.
    pub volume: f32,
    /// Tono (1 = original).
    pub pitch: f32,
    /// Panoramica -1..1 (sin posicion 3D).
    pub pan: f32,
    /// Prioridad para el limite de voces.
    pub priority: i32,
    /// Repetir en bucle.
    pub looping: bool,
    /// Puntos de bucle; si `None` usa los del sonido o todo el sonido.
    pub loop_points: Option<LoopPoints>,
    /// Entrada con fundido (s).
    pub fade_in: f32,
    /// Posicion 3D: la voz pasa a ser posicional.
    pub position: Option<[f32; 3]>,
    /// Velocidad de la fuente (Doppler).
    pub velocity: [f32; 3],
    /// Distancia/filtro 3D (por defecto `DistanceParams::default()`).
    pub distance: Option<DistanceParams>,
    /// Aplicar Doppler a esta voz.
    pub doppler: bool,
}
impl Default for PlayOpts {
    fn default() -> Self {
        PlayOpts { bus: None, volume: 1.0, pitch: 1.0, pan: 0.0, priority: 0, looping: false, loop_points: None, fade_in: 0.0, position: None, velocity: [0.0; 3], distance: None, doppler: false }
    }
}

enum Entry {
    Memory(Sound),
    Stream(StreamFactory),
}

/// Motor de audio completo.
pub struct AudioEngine {
    pub(crate) mixer: Mixer,
    sounds: HashMap<String, Entry>,
    music: Option<(String, VoiceHandle)>,
}

impl AudioEngine {
    /// Crea el motor a `sample_rate` Hz con un maximo de voces.
    pub fn new(sample_rate: u32, max_voices: usize) -> AudioEngine {
        AudioEngine { mixer: Mixer::new(sample_rate, max_voices), sounds: HashMap::new(), music: None }
    }
    /// Frecuencia de salida.
    pub fn sample_rate(&self) -> u32 {
        self.mixer.sample_rate()
    }
    /// Acceso al mezclador.
    pub fn mixer(&self) -> &Mixer {
        &self.mixer
    }
    /// Acceso mutable al mezclador.
    pub fn mixer_mut(&mut self) -> &mut Mixer {
        &mut self.mixer
    }

    // --- registro ---
    /// Registra un sonido en memoria (reemplaza el anterior con ese id).
    pub fn register_sound(&mut self, id: &str, s: Sound) {
        self.sounds.insert(id.to_string(), Entry::Memory(s));
    }
    /// Registra una fuente en streaming (cada reproduccion llama a la fabrica).
    pub fn register_stream(&mut self, id: &str, f: StreamFactory) {
        self.sounds.insert(id.to_string(), Entry::Stream(f));
    }
    /// Decodifica un WAV en memoria y lo registra.
    pub fn register_wav_bytes(&mut self, id: &str, bytes: &[u8]) -> Result<()> {
        self.register_sound(id, wav::decode(bytes)?);
        Ok(())
    }
    /// Carga un WAV de disco a memoria y lo registra.
    pub fn register_wav_file(&mut self, id: &str, path: impl Into<PathBuf>) -> Result<()> {
        self.register_sound(id, wav::load_file(&path.into())?);
        Ok(())
    }
    /// Registra un WAV de disco para streaming (valida la cabecera ahora).
    pub fn register_wav_stream(&mut self, id: &str, path: impl Into<PathBuf>) -> Result<()> {
        let path: PathBuf = path.into();
        WavStream::open(std::fs::File::open(&path)?)?;
        self.register_stream(
            id,
            Box::new(move || {
                let f = std::fs::File::open(&path).ok()?;
                WavStream::open(f).ok().map(|s| Box::new(s) as Box<dyn Source>)
            }),
        );
        Ok(())
    }
    /// Decodifica un OGG Vorbis en memoria y lo registra (feature `ogg`).
    #[cfg(feature = "ogg")]
    pub fn register_ogg_bytes(&mut self, id: &str, bytes: &[u8]) -> Result<()> {
        self.register_sound(id, crate::ogg::decode(bytes)?);
        Ok(())
    }
    /// Registra un OGG Vorbis para streaming desde memoria comprimida (feature `ogg`).
    #[cfg(feature = "ogg")]
    pub fn register_ogg_stream(&mut self, id: &str, bytes: Vec<u8>) -> Result<()> {
        let data: std::sync::Arc<[u8]> = bytes.into();
        crate::ogg::OggStream::open(data.clone())?;
        self.register_stream(id, Box::new(move || crate::ogg::OggStream::open(data.clone()).ok().map(|s| Box::new(s) as Box<dyn Source>)));
        Ok(())
    }
    /// True si el id esta registrado.
    pub fn has_sound(&self, id: &str) -> bool {
        self.sounds.contains_key(id)
    }
    /// Quita un sonido del registro (las voces vivas siguen).
    pub fn unregister(&mut self, id: &str) -> bool {
        self.sounds.remove(id).is_some()
    }

    // --- buses ---
    /// Busca un bus por nombre.
    pub fn bus(&self, name: &str) -> Option<BusId> {
        self.mixer.buses().find(name)
    }
    /// Crea un bus hijo de `parent` (nombre).
    pub fn add_bus(&mut self, name: &str, parent: &str) -> Result<BusId> {
        let p = self.bus(parent).ok_or_else(|| AudioError::Id(format!("bus padre '{parent}' inexistente")))?;
        self.mixer.buses_mut().add(name, p)
    }
    /// Volumen de un bus por nombre; false si no existe.
    pub fn set_bus_volume(&mut self, name: &str, v: f32) -> bool {
        self.bus(name).map(|b| self.mixer.buses_mut().set_volume(b, v)).is_some()
    }
    /// Fundido de volumen de un bus.
    pub fn fade_bus(&mut self, name: &str, target: f32, secs: f32) -> bool {
        self.bus(name).map(|b| self.mixer.buses_mut().fade_to(b, target, secs)).is_some()
    }
    /// Silencia o reactiva un bus.
    pub fn set_bus_muted(&mut self, name: &str, m: bool) -> bool {
        self.bus(name).map(|b| self.mixer.buses_mut().set_muted(b, m)).is_some()
    }
    /// Volumen objetivo de un bus.
    pub fn bus_volume(&self, name: &str) -> Option<f32> {
        self.bus(name).map(|b| self.mixer.buses().volume(b))
    }

    // --- voces ---
    fn make_source(&self, id: &str) -> Result<(Box<dyn Source>, Option<LoopPoints>)> {
        match self.sounds.get(id) {
            Some(Entry::Memory(s)) => Ok((s.source(), s.loop_points)),
            Some(Entry::Stream(f)) => f().map(|s| (s, None)).ok_or_else(|| AudioError::Format(format!("no se pudo abrir el stream '{id}'"))),
            None => Err(AudioError::Id(format!("sonido '{id}' no registrado"))),
        }
    }
    fn start(&mut self, id: &str, o: &PlayOpts, force_loop: bool) -> Result<VoiceHandle> {
        let (src, def_loop) = self.make_source(id)?;
        let bus = match &o.bus {
            Some(n) => self.bus(n).ok_or_else(|| AudioError::Id(format!("bus '{n}' inexistente")))?,
            None => self.bus("effects").unwrap_or(MASTER),
        };
        let looping = if o.looping || force_loop { Some(o.loop_points.or(def_loop).unwrap_or(LoopPoints { start: 0, end: None })) } else { None };
        let spatial = o.position.map(|p| SpatialSource { position: p, velocity: o.velocity, params: o.distance.unwrap_or_default(), doppler: o.doppler });
        Ok(self.mixer.play(src, VoiceParams { bus, volume: o.volume, pitch: o.pitch, pan: o.pan, priority: o.priority, looping, fade_in: o.fade_in, spatial }))
    }
    /// Reproduce un sonido; `Err` si el id o el bus no existen.
    pub fn try_play(&mut self, id: &str, o: &PlayOpts) -> Result<VoiceHandle> {
        self.start(id, o, false)
    }
    /// Reproduce un sonido. Devuelve `VoiceHandle::NONE` si falla o no hay voz libre.
    pub fn play(&mut self, id: &str, o: PlayOpts) -> VoiceHandle {
        self.try_play(id, &o).unwrap_or(VoiceHandle::NONE)
    }
    /// Detiene una voz con fundido (0 = inmediato).
    pub fn stop(&mut self, h: VoiceHandle, fade: f32) {
        self.mixer.stop(h, fade);
    }
    /// Pausa una voz.
    pub fn pause(&mut self, h: VoiceHandle) {
        self.mixer.pause(h);
    }
    /// Reanuda una voz.
    pub fn resume(&mut self, h: VoiceHandle) {
        self.mixer.resume(h);
    }
    /// True si la voz sigue sonando (o en pausa).
    pub fn is_playing(&self, h: VoiceHandle) -> bool {
        self.mixer.is_active(h)
    }
    /// Volumen de una voz con fundido opcional.
    pub fn set_voice_volume(&mut self, h: VoiceHandle, v: f32, fade: f32) {
        self.mixer.set_volume(h, v, fade);
    }
    /// Tono de una voz.
    pub fn set_voice_pitch(&mut self, h: VoiceHandle, p: f32) {
        self.mixer.set_pitch(h, p);
    }
    /// Posicion y velocidad 3D de una voz.
    pub fn set_voice_position(&mut self, h: VoiceHandle, pos: [f32; 3], vel: [f32; 3]) {
        self.mixer.set_position(h, pos, vel);
    }
    /// Cambia el oyente.
    pub fn set_listener(&mut self, l: Listener) {
        self.mixer.set_listener(l);
    }
    /// Detiene todo (musica incluida).
    pub fn stop_all(&mut self) {
        self.mixer.stop_all();
        self.music = None;
    }

    // --- musica ---
    /// Musica actual (id), si hay.
    pub fn current_music(&self) -> Option<&str> {
        match &self.music {
            Some((id, h)) if self.mixer.is_active(*h) => Some(id),
            _ => None,
        }
    }
    /// Empieza una musica en bucle sobre el bus `music`. Si ya suena, no hace nada; si
    /// suena otra, hace crossfade de `fade` segundos. Devuelve la voz.
    pub fn play_music(&mut self, id: &str, fade: f32) -> Result<VoiceHandle> {
        if let Some((cur, h)) = &self.music {
            if cur == id && self.mixer.is_active(*h) {
                return Ok(*h);
            }
        }
        let o = PlayOpts { bus: Some("music".into()), fade_in: fade.max(0.0), priority: i32::MAX, ..Default::default() };
        let h = self.start(id, &o, true)?;
        if let Some((_, old)) = self.music.take() {
            self.mixer.stop(old, fade);
        }
        self.music = Some((id.to_string(), h));
        Ok(h)
    }
    /// Detiene la musica con fundido de salida.
    pub fn stop_music(&mut self, fade: f32) {
        if let Some((_, h)) = self.music.take() {
            self.mixer.stop(h, fade);
        }
    }

    /// Renderiza `frames` frames estereo en `out` (>= frames*2).
    pub fn render(&mut self, out: &mut [f32], frames: usize) {
        self.mixer.render(out, frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn eng() -> AudioEngine {
        let mut e = AudioEngine::new(1000, 8);
        e.register_sound("a", Sound::constant(0.5, 50, 1000));
        e.register_sound("m1", Sound::constant(1.0, 100, 1000));
        e.register_sound("m2", Sound::constant(1.0, 100, 1000).with_loop(10, None));
        e
    }
    #[test]
    fn play_unknown_and_known() {
        let mut e = eng();
        assert_eq!(e.play("zzz", PlayOpts::default()), VoiceHandle::NONE);
        assert!(e.try_play("zzz", &PlayOpts::default()).is_err());
        let h = e.play("a", PlayOpts { bus: Some("nobus".into()), ..Default::default() });
        assert!(!h.is_valid());
        let h = e.play("a", PlayOpts::default());
        assert!(e.is_playing(h));
        let mut o = vec![0.0; 120];
        e.render(&mut o, 60);
        assert!(!e.is_playing(h));
        assert!((o[0] - 0.5).abs() < 1e-6 && o[2 * 55] == 0.0);
    }
    #[test]
    fn bus_volume_scales() {
        let mut e = eng();
        assert!(e.set_bus_volume("effects", 0.5));
        assert!(!e.set_bus_volume("nope", 0.5));
        e.play("a", PlayOpts::default());
        let mut o = vec![0.0; 4];
        e.render(&mut o, 2);
        assert!((o[0] - 0.25).abs() < 1e-6);
    }
    #[test]
    fn music_crossfade() {
        let mut e = eng();
        e.play_music("m1", 0.0).unwrap();
        assert_eq!(e.current_music(), Some("m1"));
        let mut o = vec![0.0; 100];
        e.render(&mut o, 50);
        assert!((o[0] - 1.0).abs() < 1e-6);
        // Crossfade de 0.1 s (100 frames): suman 1.0 en todo momento.
        e.play_music("m2", 0.1).unwrap();
        assert_eq!(e.current_music(), Some("m2"));
        let mut o = vec![0.0; 200];
        e.render(&mut o, 100);
        for i in [0usize, 25, 50, 99] {
            assert!((o[i * 2] - 1.0).abs() < 1e-5, "frame {i} = {}", o[i * 2]);
        }
        assert_eq!(e.mixer().voice_count(), 1);
        e.stop_music(0.0);
        assert_eq!(e.current_music(), None);
    }
    #[test]
    fn music_loops_and_same_id_noop() {
        let mut e = eng();
        let h = e.play_music("m1", 0.0).unwrap();
        assert_eq!(e.play_music("m1", 1.0).unwrap(), h);
        let mut o = vec![0.0; 600];
        e.render(&mut o, 300); // mas que los 100 frames del sonido
        assert!((o[2 * 299] - 1.0).abs() < 1e-6);
    }
    #[test]
    fn custom_bus() {
        let mut e = eng();
        e.add_bus("combat", "music").unwrap();
        assert!(e.add_bus("x", "nope").is_err());
        e.set_bus_volume("music", 0.5);
        e.play("a", PlayOpts { bus: Some("combat".into()), ..Default::default() });
        let mut o = vec![0.0; 2];
        e.render(&mut o, 1);
        assert!((o[0] - 0.25).abs() < 1e-6);
    }
}
