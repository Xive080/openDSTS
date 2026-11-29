//! Backend de dispositivo real con cpal (feature `device`, NO por defecto).
//!
//! ATENCION: este módulo NO se ha compilado ni probado en la máquina de desarrollo (faltan pkg-config y las
//! cabeceras de ALSA, que exige alsa-sys). Está escrito contra la API de cpal 0.15; hay que verificarlo.
//!
//! Diseño: `DeviceBackend::open` abre la salida por defecto y arranca un flujo cuya devolución de llamada saca las
//! muestras de una [`RingQueue`]. El motor se crea con `backend.sample_rate()` (la frecuencia del dispositivo) y la
//! aplicación llama a `pump`/`top_up` cada fotograma: `top_up` renderiza lo necesario para mantener
//! `latency_frames` frames en cola. Sin datos, el dispositivo recibe silencio (y se cuenta el `underrun`).
use crate::backend::AudioBackend;
use crate::engine::AudioEngine;
use crate::ring::RingQueue;
use crate::{AudioError, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample};

fn err<E: std::fmt::Display>(what: &str, e: E) -> AudioError {
    AudioError::Format(format!("dispositivo de audio: {what}: {e}"))
}

/// Salida de audio a un dispositivo.
pub struct DeviceBackend {
    // el flujo se mantiene vivo mientras exista el backend
    _stream: cpal::Stream,
    queue: RingQueue,
    rate: u32,
    /// Frames que se intenta tener en cola (latencia).
    pub latency_frames: usize,
}

fn build<T>(device: &cpal::Device, cfg: &cpal::StreamConfig, queue: RingQueue) -> Result<cpal::Stream>
where
    T: SizedSample + cpal::FromSample<f32>,
{
    let ch = cfg.channels as usize;
    let mut scratch: Vec<f32> = Vec::new();
    device
        .build_output_stream(
            cfg,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                scratch.resize(data.len(), 0.0);
                queue.pop_into(&mut scratch, ch);
                for (d, s) in data.iter_mut().zip(scratch.iter()) {
                    *d = T::from_sample(*s);
                }
            },
            |e| eprintln!("audio: error del flujo: {e}"),
            None,
        )
        .map_err(|e| err("crear flujo", e))
}

impl DeviceBackend {
    /// Abre la salida por defecto con su configuración por defecto (lo normal es 44100/48000 Hz, 2 canales).
    pub fn open() -> Result<Self> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or_else(|| AudioError::Format("no hay dispositivo de salida de audio".into()))?;
        let sup = device.default_output_config().map_err(|e| err("configuración por defecto", e))?;
        let fmt = sup.sample_format();
        let cfg: cpal::StreamConfig = sup.into();
        let queue = RingQueue::new();
        let stream = match fmt {
            SampleFormat::F32 => build::<f32>(&device, &cfg, queue.clone())?,
            SampleFormat::I16 => build::<i16>(&device, &cfg, queue.clone())?,
            SampleFormat::U16 => build::<u16>(&device, &cfg, queue.clone())?,
            other => return Err(AudioError::Format(format!("formato de muestra no soportado: {other:?}"))),
        };
        stream.play().map_err(|e| err("arrancar flujo", e))?;
        let rate = cfg.sample_rate.0;
        Ok(DeviceBackend { _stream: stream, queue, rate, latency_frames: (rate as usize) / 10 })
    }
    /// Frames en cola ahora mismo.
    pub fn buffered_frames(&self) -> usize {
        self.queue.buffered_frames()
    }
    /// Veces que el dispositivo se quedó sin datos.
    pub fn underruns(&self) -> u64 {
        self.queue.underruns()
    }
    /// Renderiza lo necesario para volver a `latency_frames` en cola. Llamar una vez por fotograma.
    pub fn top_up(&mut self, engine: &mut AudioEngine) -> Result<()> {
        let have = self.queue.buffered_frames();
        if have < self.latency_frames {
            crate::backend::pump(engine, self, self.latency_frames - have, 512)?;
        }
        Ok(())
    }
}

impl AudioBackend for DeviceBackend {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn write(&mut self, samples: &[f32]) -> Result<()> {
        self.queue.push(samples);
        Ok(())
    }
    fn finish(&mut self) -> Result<()> {
        // deja que suene lo ya encolado (hasta ~2 s) antes de soltar el flujo
        for _ in 0..200 {
            if self.queue.buffered_frames() == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Ok(())
    }
}
