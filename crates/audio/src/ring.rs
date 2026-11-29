//! Cola de muestras entre el hilo del juego (que renderiza el motor) y el hilo de audio de un dispositivo.
//!
//! El motor produce estéreo f32 intercalado con `push`; la devolución de llamada del dispositivo lo consume con
//! `pop_into`, que rellena con silencio si faltan muestras (se cuenta como `underruns`) y reparte los dos canales
//! en la disposición de `channels` del dispositivo. Está separada de `device` para poder probarla sin sonido real.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Inner {
    q: VecDeque<f32>,
    underruns: u64,
}

/// Cola compartida (se clona para dar un extremo a cada hilo).
#[derive(Clone, Default)]
pub struct RingQueue {
    inner: Arc<Mutex<Inner>>,
}

impl RingQueue {
    /// Cola vacía.
    pub fn new() -> Self {
        Self::default()
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Añade muestras estéreo intercaladas.
    pub fn push(&self, samples: &[f32]) {
        self.lock().q.extend(samples.iter().copied());
    }
    /// Frames estéreo pendientes de consumir.
    pub fn buffered_frames(&self) -> usize {
        self.lock().q.len() / 2
    }
    /// Veces que el consumidor se quedó sin datos.
    pub fn underruns(&self) -> u64 {
        self.lock().underruns
    }
    /// Descarta lo pendiente.
    pub fn clear(&self) {
        self.lock().q.clear();
    }
    /// Rellena `out` (`channels` canales intercalados). Con 1 canal mezcla L y R; con más de 2, los extra quedan en
    /// silencio. Si falta audio completa con ceros y anota un `underrun`.
    pub fn pop_into(&self, out: &mut [f32], channels: usize) {
        let ch = channels.max(1);
        let mut g = self.lock();
        let mut short = false;
        for frame in out.chunks_mut(ch) {
            let (l, r) = match (g.q.pop_front(), g.q.pop_front()) {
                (Some(l), Some(r)) => (l, r),
                _ => {
                    short = true;
                    (0.0, 0.0)
                }
            };
            match frame.len() {
                1 => frame[0] = 0.5 * (l + r),
                _ => {
                    frame[0] = l;
                    frame[1] = r;
                    for x in &mut frame[2..] {
                        *x = 0.0;
                    }
                }
            }
        }
        if short {
            g.underruns += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn estereo_directo_y_silencio_al_vaciarse() {
        let q = RingQueue::new();
        q.push(&[0.1, 0.2, 0.3, 0.4]);
        assert_eq!(q.buffered_frames(), 2);
        let mut o = [9.0; 6];
        q.pop_into(&mut o, 2);
        assert_eq!(o, [0.1, 0.2, 0.3, 0.4, 0.0, 0.0]);
        assert_eq!(q.underruns(), 1);
        assert_eq!(q.buffered_frames(), 0);
    }
    #[test]
    fn mono_mezcla_y_multicanal_deja_extras_a_cero() {
        let q = RingQueue::new();
        q.push(&[1.0, 0.0, 0.5, 0.5]);
        let mut m = [9.0; 2];
        q.pop_into(&mut m, 1);
        assert_eq!(m, [0.5, 0.5]);
        q.push(&[0.25, 0.75]);
        let mut c = [9.0; 4];
        q.pop_into(&mut c, 4);
        assert_eq!(c, [0.25, 0.75, 0.0, 0.0]);
        assert_eq!(q.underruns(), 0);
    }
    #[test]
    fn clones_comparten_cola() {
        let a = RingQueue::new();
        let b = a.clone();
        a.push(&[1.0, 1.0]);
        assert_eq!(b.buffered_frames(), 1);
        b.clear();
        assert_eq!(a.buffered_frames(), 0);
    }
}
