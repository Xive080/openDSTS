//! Fuentes de audio: sonidos en memoria (`Sound`, `MemorySource`) y el trait `Source`
//! para streaming (musica larga, decodificadores). Incluye los puntos de bucle.
use std::sync::Arc;

/// Puntos de bucle en frames de la fuente. Al llegar a `end` (o al final si es `None`)
/// la reproduccion salta a `start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopPoints {
    /// Frame al que se vuelve.
    pub start: u64,
    /// Frame (exclusivo) donde se corta; `None` = final de la fuente.
    pub end: Option<u64>,
}

/// Muestras intercaladas f32 en memoria.
#[derive(Debug)]
pub struct SoundData {
    channels: u16,
    rate: u32,
    samples: Vec<f32>,
}

/// Sonido en memoria, compartible entre voces.
#[derive(Clone, Debug)]
pub struct Sound {
    data: Arc<SoundData>,
    /// Bucle por defecto del sonido (se puede reemplazar al reproducir).
    pub loop_points: Option<LoopPoints>,
}
impl Sound {
    /// Crea desde muestras intercaladas. Canales >= 1; los sobrantes de >2 se ignoran al mezclar.
    pub fn from_samples(channels: u16, rate: u32, samples: Vec<f32>) -> Sound {
        let channels = channels.max(1);
        let n = samples.len() / channels as usize * channels as usize;
        let mut samples = samples;
        samples.truncate(n);
        Sound { data: Arc::new(SoundData { channels, rate: rate.max(1), samples }), loop_points: None }
    }
    /// Tono senoidal mono sintetico (para tests y pruebas).
    pub fn sine(freq: f32, secs: f32, rate: u32, amp: f32) -> Sound {
        let n = (secs * rate as f32) as usize;
        let s = (0..n).map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin()).collect();
        Sound::from_samples(1, rate, s)
    }
    /// Valor constante mono (util en tests de mezcla).
    pub fn constant(v: f32, frames: usize, rate: u32) -> Sound {
        Sound::from_samples(1, rate, vec![v; frames])
    }
    /// Define el bucle por defecto.
    pub fn with_loop(mut self, start: u64, end: Option<u64>) -> Sound {
        self.loop_points = Some(LoopPoints { start, end });
        self
    }
    /// Canales.
    pub fn channels(&self) -> u16 {
        self.data.channels
    }
    /// Frecuencia de muestreo.
    pub fn rate(&self) -> u32 {
        self.data.rate
    }
    /// Frames totales.
    pub fn frames(&self) -> u64 {
        (self.data.samples.len() / self.data.channels as usize) as u64
    }
    /// Muestras intercaladas.
    pub fn samples(&self) -> &[f32] {
        &self.data.samples
    }
    /// Nueva fuente para una voz.
    pub fn source(&self) -> Box<dyn Source> {
        Box::new(MemorySource { data: self.data.clone(), pos: 0 })
    }
}

/// Origen de muestras para una voz. Entrega frames intercalados de `channels()` canales.
pub trait Source: Send {
    /// Canales de la fuente.
    fn channels(&self) -> u16;
    /// Frecuencia propia de la fuente.
    fn sample_rate(&self) -> u32;
    /// Lee hasta `max_frames` frames en `out`; devuelve cuantos leyo (0 = fin).
    fn read(&mut self, out: &mut [f32], max_frames: usize) -> usize;
    /// Coloca la lectura en un frame; false si no se puede.
    fn seek(&mut self, frame: u64) -> bool;
    /// Frames totales si se conocen.
    fn len_frames(&self) -> Option<u64> {
        None
    }
}

/// Fuente sobre un `Sound` en memoria.
pub struct MemorySource {
    data: Arc<SoundData>,
    pos: usize,
}
impl Source for MemorySource {
    fn channels(&self) -> u16 {
        self.data.channels
    }
    fn sample_rate(&self) -> u32 {
        self.data.rate
    }
    fn read(&mut self, out: &mut [f32], max_frames: usize) -> usize {
        let c = self.data.channels as usize;
        let total = self.data.samples.len() / c;
        let n = max_frames.min(total.saturating_sub(self.pos)).min(out.len() / c);
        out[..n * c].copy_from_slice(&self.data.samples[self.pos * c..(self.pos + n) * c]);
        self.pos += n;
        n
    }
    fn seek(&mut self, frame: u64) -> bool {
        self.pos = (frame as usize).min(self.data.samples.len() / self.data.channels as usize);
        true
    }
    fn len_frames(&self) -> Option<u64> {
        Some((self.data.samples.len() / self.data.channels as usize) as u64)
    }
}

/// Fabrica de fuentes en streaming: cada reproduccion crea una nueva.
pub type StreamFactory = Box<dyn Fn() -> Option<Box<dyn Source>> + Send + Sync>;

const CHUNK: usize = 1024;

/// Lector con bucle: entrega frames estereo uno a uno desde una `Source`.
pub(crate) struct Reader {
    src: Box<dyn Source>,
    chans: usize,
    buf: Vec<f32>,
    buf_frames: usize,
    buf_pos: usize,
    pos: u64,
    looping: Option<LoopPoints>,
}
impl Reader {
    pub fn new(src: Box<dyn Source>, looping: Option<LoopPoints>) -> Reader {
        let chans = src.channels().max(1) as usize;
        Reader { src, chans, buf: vec![0.0; CHUNK * chans], buf_frames: 0, buf_pos: 0, pos: 0, looping }
    }
    pub fn rate(&self) -> u32 {
        self.src.sample_rate()
    }
    fn seek(&mut self, f: u64) -> bool {
        self.buf_frames = 0;
        self.buf_pos = 0;
        self.pos = f;
        self.src.seek(f)
    }
    fn refill(&mut self) -> bool {
        let mut limit = CHUNK;
        if let Some(LoopPoints { end: Some(e), .. }) = self.looping {
            limit = limit.min(e.saturating_sub(self.pos) as usize);
        }
        let n = if limit == 0 { 0 } else { self.src.read(&mut self.buf, limit) };
        self.buf_frames = n;
        self.buf_pos = 0;
        n > 0
    }
    /// Siguiente frame estereo, o `None` al terminar (sin bucle).
    pub fn next(&mut self) -> Option<[f32; 2]> {
        if self.buf_pos >= self.buf_frames && !self.refill() {
            let lp = self.looping?;
            if !self.seek(lp.start) || !self.refill() {
                return None;
            }
        }
        let i = self.buf_pos * self.chans;
        let l = self.buf[i];
        let r = if self.chans > 1 { self.buf[i + 1] } else { l };
        self.buf_pos += 1;
        self.pos += 1;
        Some([l, r])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loop_with_start() {
        let s = Sound::from_samples(1, 100, (0..10).map(|i| i as f32).collect());
        let mut r = Reader::new(s.source(), Some(LoopPoints { start: 4, end: None }));
        let v: Vec<f32> = (0..16).map(|_| r.next().unwrap()[0]).collect();
        assert_eq!(v, vec![0., 1., 2., 3., 4., 5., 6., 7., 8., 9., 4., 5., 6., 7., 8., 9.]);
    }
    #[test]
    fn loop_with_end_and_oneshot() {
        let s = Sound::from_samples(1, 100, (0..10).map(|i| i as f32).collect());
        let mut r = Reader::new(s.source(), Some(LoopPoints { start: 2, end: Some(5) }));
        let v: Vec<f32> = (0..9).map(|_| r.next().unwrap()[0]).collect();
        assert_eq!(v, vec![0., 1., 2., 3., 4., 2., 3., 4., 2.]);
        let mut r = Reader::new(s.source(), None);
        assert_eq!((0..10).filter_map(|_| r.next()).count(), 10);
        assert!(r.next().is_none());
    }
    #[test]
    fn stereo_and_mono_expand() {
        let s = Sound::from_samples(2, 100, vec![1., 2., 3., 4.]);
        let mut r = Reader::new(s.source(), None);
        assert_eq!(r.next(), Some([1., 2.]));
        let m = Sound::from_samples(1, 100, vec![5.]);
        assert_eq!(Reader::new(m.source(), None).next(), Some([5., 5.]));
    }
}
