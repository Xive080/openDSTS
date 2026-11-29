//! Backends de salida: el trait `AudioBackend` recibe f32 estereo intercalado. `NullBackend`
//! descarta el audio (tests, modo headless) y `WavFileBackend` lo escribe a un WAV para
//! verificar el resultado. Un backend de dispositivo real (cpal u otro) iria en otro crate
//! o tras una feature no por defecto.
use crate::engine::AudioEngine;
use crate::wav;
use crate::{AudioError, Result};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

/// Destino del audio renderizado.
pub trait AudioBackend {
    /// Frecuencia a la que espera los datos.
    fn sample_rate(&self) -> u32;
    /// Recibe muestras estereo intercaladas.
    fn write(&mut self, samples: &[f32]) -> Result<()>;
    /// Cierra/vacia el destino. Idempotente.
    fn finish(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Renderiza `frames` frames del motor en bloques de `block` frames y los entrega al backend.
pub fn pump<B: AudioBackend + ?Sized>(engine: &mut AudioEngine, backend: &mut B, frames: usize, block: usize) -> Result<()> {
    if backend.sample_rate() != engine.sample_rate() {
        return Err(AudioError::Format(format!("frecuencia distinta: motor {} Hz, backend {} Hz", engine.sample_rate(), backend.sample_rate())));
    }
    let block = block.max(1);
    let mut buf = vec![0.0f32; block * 2];
    let mut left = frames;
    while left > 0 {
        let n = left.min(block);
        engine.render(&mut buf, n);
        backend.write(&buf[..n * 2])?;
        left -= n;
    }
    Ok(())
}

/// Backend que descarta el audio pero lleva la cuenta (y una suma de verificacion).
#[derive(Debug)]
pub struct NullBackend {
    rate: u32,
    /// Frames recibidos.
    pub frames: u64,
    /// Pico absoluto visto.
    pub peak: f32,
    /// Hash FNV-1a de los bits de todas las muestras (para comparar renders).
    pub checksum: u64,
}
impl NullBackend {
    /// Crea uno a `rate` Hz.
    pub fn new(rate: u32) -> Self {
        NullBackend { rate, frames: 0, peak: 0.0, checksum: 0xcbf29ce484222325 }
    }
}
impl AudioBackend for NullBackend {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn write(&mut self, samples: &[f32]) -> Result<()> {
        self.frames += samples.len() as u64 / 2;
        for s in samples {
            self.peak = self.peak.max(s.abs());
            for b in s.to_bits().to_le_bytes() {
                self.checksum = (self.checksum ^ b as u64).wrapping_mul(0x100000001b3);
            }
        }
        Ok(())
    }
}

/// Formato de las muestras del WAV de salida.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavFormat {
    /// PCM 16 bits (se recorta a [-1, 1]).
    Pcm16,
    /// Float 32 bits (sin recorte).
    Float32,
}

/// Escribe el audio a un archivo WAV estereo. La cabecera se corrige en `finish` (o al soltarlo).
pub struct WavFileBackend {
    rate: u32,
    fmt: WavFormat,
    w: Option<BufWriter<std::fs::File>>,
    data_len: u32,
    scratch: Vec<u8>,
}
impl WavFileBackend {
    /// Crea el archivo y escribe una cabecera provisional.
    pub fn create(path: impl AsRef<Path>, rate: u32, fmt: WavFormat) -> Result<Self> {
        let mut w = BufWriter::new(std::fs::File::create(path)?);
        wav::write_header(&mut w, 2, rate, fmt == WavFormat::Float32, 0)?;
        Ok(WavFileBackend { rate, fmt, w: Some(w), data_len: 0, scratch: Vec::new() })
    }
    /// Frames escritos hasta ahora.
    pub fn frames(&self) -> u64 {
        self.data_len as u64 / if self.fmt == WavFormat::Float32 { 8 } else { 4 }
    }
}
impl AudioBackend for WavFileBackend {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn write(&mut self, samples: &[f32]) -> Result<()> {
        let w = self.w.as_mut().ok_or_else(|| AudioError::Format("WavFileBackend ya cerrado".into()))?;
        self.scratch.clear();
        for &s in samples {
            wav::push_sample(&mut self.scratch, s, self.fmt == WavFormat::Float32);
        }
        w.write_all(&self.scratch)?;
        self.data_len = self.data_len.saturating_add(self.scratch.len() as u32);
        Ok(())
    }
    fn finish(&mut self) -> Result<()> {
        if let Some(mut w) = self.w.take() {
            w.flush()?;
            let f = w.get_mut();
            f.seek(SeekFrom::Start(4))?;
            f.write_all(&(36 + self.data_len).to_le_bytes())?;
            f.seek(SeekFrom::Start(40))?;
            f.write_all(&self.data_len.to_le_bytes())?;
            f.flush()?;
        }
        Ok(())
    }
}
impl Drop for WavFileBackend {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::PlayOpts;
    use crate::source::Sound;

    fn engine() -> AudioEngine {
        let mut e = AudioEngine::new(8000, 8);
        e.register_sound("t", Sound::sine(440.0, 0.25, 8000, 0.5));
        e
    }
    #[test]
    fn null_backend_counts_and_is_deterministic() {
        let run = |block| {
            let mut e = engine();
            e.play("t", PlayOpts::default());
            let mut b = NullBackend::new(8000);
            pump(&mut e, &mut b, 4000, block).unwrap();
            (b.frames, b.peak, b.checksum)
        };
        let a = run(256);
        assert_eq!(a, run(256));
        assert_eq!(a.0, 4000);
        assert!(a.1 > 0.4 && a.1 <= 0.5);
        assert!(pump(&mut engine(), &mut NullBackend::new(44100), 10, 10).is_err());
    }
    #[test]
    fn wav_file_is_valid_and_matches() {
        let dir = std::env::temp_dir().join(format!("audio_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("out.wav");
        let mut e = engine();
        e.play("t", PlayOpts::default());
        let mut b = WavFileBackend::create(&path, 8000, WavFormat::Pcm16).unwrap();
        pump(&mut e, &mut b, 3000, 512).unwrap();
        b.finish().unwrap();
        b.finish().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 44 + 3000 * 4);
        let d = wav::decode(&bytes).unwrap();
        assert_eq!((d.channels(), d.rate(), d.frames()), (2, 8000, 3000));
        let mut r = engine();
        r.play("t", PlayOpts::default());
        let mut o = vec![0.0; 6000];
        r.render(&mut o, 3000);
        for (a, b) in o.iter().zip(d.samples()) {
            assert!((a - b).abs() < 1e-4);
        }
        assert!(d.samples().iter().any(|s| s.abs() > 0.3));
        std::fs::remove_dir_all(&dir).ok();
    }
}
