//! Mezclador: voces con volumen, tono (pitch), panoramica, prioridad, pausa, fundidos y
//! posicion 3D opcional, sumadas a un buffer f32 estereo intercalado.
//!
//! `Mixer::render` es puro y determinista: no toca el reloj ni hilos; el tiempo avanza
//! solo con los frames renderizados. Las ganancias de bus y de voz se interpolan
//! linealmente dentro del bloque (fundidos exactos); los parametros 3D se fijan al
//! inicio de cada bloque (renderiza bloques pequenos, p. ej. 256-1024 frames, en uso real).
use crate::bus::{BusId, Buses, Ramp};
use crate::source::{LoopPoints, Reader, Source};
use crate::spatial::{self, DistanceParams, Listener};

/// Identificador de una voz en reproduccion. `NONE` = no se pudo reproducir.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceHandle(pub u64);
impl VoiceHandle {
    /// Manejador invalido.
    pub const NONE: VoiceHandle = VoiceHandle(0);
    /// True si no es `NONE`.
    pub fn is_valid(&self) -> bool {
        self.0 != 0
    }
}

/// Posicion 3D de una voz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialSource {
    /// Posicion.
    pub position: [f32; 3],
    /// Velocidad (Doppler).
    pub velocity: [f32; 3],
    /// Distancia y filtro.
    pub params: DistanceParams,
    /// Aplicar Doppler.
    pub doppler: bool,
}

/// Parametros iniciales de una voz.
#[derive(Clone, Copy, Debug)]
pub struct VoiceParams {
    /// Bus de salida.
    pub bus: BusId,
    /// Volumen propio.
    pub volume: f32,
    /// Tono: 1 = original, 2 = octava arriba.
    pub pitch: f32,
    /// Panoramica -1..1 (ignorada si hay `spatial`).
    pub pan: f32,
    /// Prioridad (mayor gana al robar voces).
    pub priority: i32,
    /// Bucle.
    pub looping: Option<LoopPoints>,
    /// Entrada con fundido (segundos; 0 = directa).
    pub fade_in: f32,
    /// Posicion 3D.
    pub spatial: Option<SpatialSource>,
}
impl VoiceParams {
    /// Parametros por defecto en un bus.
    pub fn new(bus: BusId) -> Self {
        VoiceParams { bus, volume: 1.0, pitch: 1.0, pan: 0.0, priority: 0, looping: None, fade_in: 0.0, spatial: None }
    }
}

struct Voice {
    id: u64,
    age: u64,
    reader: Reader,
    bus: BusId,
    gain: Ramp,
    pitch: f32,
    pan: f32,
    priority: i32,
    paused: bool,
    stopping: bool,
    finished: bool,
    spatial: Option<SpatialSource>,
    lp: [f32; 2],
    cur: [f32; 2],
    next: Option<[f32; 2]>,
    frac: f64,
}

/// El mezclador.
pub struct Mixer {
    rate: u32,
    max_voices: usize,
    buses: Buses,
    listener: Listener,
    voices: Vec<Voice>,
    next_id: u64,
    /// Escala del efecto Doppler (0 lo desactiva globalmente; 1 = fisico).
    pub doppler_scale: f32,
}

impl Mixer {
    /// Crea un mezclador a `sample_rate` Hz con un limite de voces.
    pub fn new(sample_rate: u32, max_voices: usize) -> Mixer {
        Mixer { rate: sample_rate.max(1), max_voices: max_voices.max(1), buses: Buses::new(), listener: Listener::default(), voices: Vec::new(), next_id: 1, doppler_scale: 1.0 }
    }
    /// Frecuencia de salida.
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }
    /// Buses.
    pub fn buses(&self) -> &Buses {
        &self.buses
    }
    /// Buses (mutable).
    pub fn buses_mut(&mut self) -> &mut Buses {
        &mut self.buses
    }
    /// Oyente actual.
    pub fn listener(&self) -> &Listener {
        &self.listener
    }
    /// Cambia el oyente.
    pub fn set_listener(&mut self, l: Listener) {
        self.listener = l;
    }
    /// Limite de voces.
    pub fn max_voices(&self) -> usize {
        self.max_voices
    }
    /// Voces vivas (incluye en pausa).
    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Inicia una voz. Si se alcanza el limite roba la de menor prioridad (la mas antigua
    /// entre iguales) siempre que su prioridad sea <= a la nueva; si no, devuelve `NONE`.
    pub fn play(&mut self, src: Box<dyn Source>, p: VoiceParams) -> VoiceHandle {
        if self.voices.len() >= self.max_voices {
            let victim = self.voices.iter().enumerate().min_by_key(|(_, v)| (v.priority, v.age)).map(|(i, v)| (i, v.priority));
            match victim {
                Some((i, pr)) if pr <= p.priority => {
                    self.voices.remove(i);
                }
                _ => return VoiceHandle::NONE,
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        let mut reader = Reader::new(src, p.looping);
        let cur = reader.next();
        let next = if cur.is_some() { reader.next() } else { None };
        let vol = p.volume.max(0.0);
        let gain = if p.fade_in > 0.0 { Ramp::new(0.0, vol, p.fade_in) } else { Ramp::steady(vol) };
        self.voices.push(Voice {
            id,
            age: id,
            reader,
            bus: p.bus,
            gain,
            pitch: p.pitch.max(0.0),
            pan: p.pan,
            priority: p.priority,
            paused: false,
            stopping: false,
            finished: cur.is_none(),
            spatial: p.spatial,
            lp: [0.0; 2],
            cur: cur.unwrap_or([0.0; 2]),
            next,
            frac: 0.0,
        });
        VoiceHandle(id)
    }

    fn voice(&mut self, h: VoiceHandle) -> Option<&mut Voice> {
        self.voices.iter_mut().find(|v| v.id == h.0 && !v.finished)
    }
    /// True si la voz sigue viva.
    pub fn is_active(&self, h: VoiceHandle) -> bool {
        h.is_valid() && self.voices.iter().any(|v| v.id == h.0 && !v.finished)
    }
    /// True si la voz esta en pausa.
    pub fn is_paused(&self, h: VoiceHandle) -> bool {
        self.voices.iter().any(|v| v.id == h.0 && v.paused)
    }
    /// Detiene con fundido de salida (0 = inmediato).
    pub fn stop(&mut self, h: VoiceHandle, fade: f32) {
        if let Some(v) = self.voice(h) {
            if fade <= 0.0 {
                v.finished = true;
            } else {
                let cur = v.gain.value();
                v.gain = Ramp::new(cur, 0.0, fade);
                v.stopping = true;
            }
        }
    }
    /// Detiene todas las voces.
    pub fn stop_all(&mut self) {
        self.voices.clear();
    }
    /// Pausa.
    pub fn pause(&mut self, h: VoiceHandle) {
        if let Some(v) = self.voice(h) {
            v.paused = true;
        }
    }
    /// Reanuda.
    pub fn resume(&mut self, h: VoiceHandle) {
        if let Some(v) = self.voice(h) {
            v.paused = false;
        }
    }
    /// Volumen de la voz, con fundido opcional.
    pub fn set_volume(&mut self, h: VoiceHandle, vol: f32, fade: f32) {
        if let Some(v) = self.voice(h) {
            let cur = v.gain.value();
            v.gain = if fade > 0.0 { Ramp::new(cur, vol.max(0.0), fade) } else { Ramp::steady(vol.max(0.0)) };
        }
    }
    /// Tono de la voz.
    pub fn set_pitch(&mut self, h: VoiceHandle, pitch: f32) {
        if let Some(v) = self.voice(h) {
            v.pitch = pitch.max(0.0);
        }
    }
    /// Panoramica de la voz (sin 3D).
    pub fn set_pan(&mut self, h: VoiceHandle, pan: f32) {
        if let Some(v) = self.voice(h) {
            v.pan = pan.clamp(-1.0, 1.0);
        }
    }
    /// Posicion y velocidad 3D de la voz (la hace posicional si no lo era, con parametros por defecto).
    pub fn set_position(&mut self, h: VoiceHandle, position: [f32; 3], velocity: [f32; 3]) {
        if let Some(v) = self.voice(h) {
            match &mut v.spatial {
                Some(s) => {
                    s.position = position;
                    s.velocity = velocity;
                }
                None => v.spatial = Some(SpatialSource { position, velocity, params: DistanceParams::default(), doppler: false }),
            }
        }
    }

    /// Renderiza `frames` frames estereo intercalados en `out` (se sobrescribe).
    /// `out` debe tener al menos `frames * 2` elementos.
    pub fn render(&mut self, out: &mut [f32], frames: usize) {
        let n = frames * 2;
        assert!(out.len() >= n, "buffer corto: {} < {}", out.len(), n);
        out[..n].fill(0.0);
        let dt = frames as f32 / self.rate as f32;
        let rate = self.rate as f64;
        let inv = 1.0 / frames.max(1) as f32;
        for v in self.voices.iter_mut().filter(|v| !v.paused && !v.finished) {
            let bg0 = self.buses.gain(v.bus);
            let bg1 = self.buses.gain_after(v.bus, dt);
            let g0 = bg0 * v.gain.value();
            let g1 = bg1 * v.gain.value_after(dt);
            let (mut sg, mut pan, mut coeff, mut dop) = (1.0, v.pan, 1.0, 1.0);
            if let Some(s) = &v.spatial {
                let scale = if s.doppler { self.doppler_scale } else { 0.0 };
                let r = spatial::compute(&self.listener, &s.params, s.position, s.velocity, scale);
                sg = r.gain;
                pan = r.pan;
                coeff = spatial::lowpass_coeff(r.cutoff_hz, self.rate);
                dop = r.pitch_factor;
            }
            let (pl, pr) = spatial::pan_gains(pan);
            let step = v.pitch as f64 * dop as f64 * v.reader.rate() as f64 / rate;
            for i in 0..frames {
                if v.finished {
                    break;
                }
                let f = v.frac as f32;
                let nx = v.next.unwrap_or(v.cur);
                let mut s = [v.cur[0] + (nx[0] - v.cur[0]) * f, v.cur[1] + (nx[1] - v.cur[1]) * f];
                if coeff < 1.0 {
                    for c in 0..2 {
                        v.lp[c] += coeff * (s[c] - v.lp[c]);
                        s[c] = v.lp[c];
                    }
                }
                let g = (g0 + (g1 - g0) * (i as f32 * inv)) * sg;
                out[i * 2] += s[0] * g * pl;
                out[i * 2 + 1] += s[1] * g * pr;
                v.frac += step;
                while v.frac >= 1.0 {
                    v.frac -= 1.0;
                    match v.next {
                        Some(nx) => {
                            v.cur = nx;
                            v.next = v.reader.next();
                        }
                        None => {
                            v.finished = true;
                            break;
                        }
                    }
                }
            }
            v.gain.advance(dt);
            if v.stopping && v.gain.done() {
                v.finished = true;
            }
        }
        self.buses.advance(dt);
        self.voices.retain(|v| !v.finished);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::MASTER;
    use crate::source::Sound;

    fn mixer() -> Mixer {
        Mixer::new(1000, 8)
    }
    fn fx(m: &Mixer) -> BusId {
        m.buses().find("effects").unwrap()
    }

    #[test]
    fn two_sources_sum() {
        let mut m = mixer();
        let b = fx(&m);
        m.play(Sound::constant(0.25, 100, 1000).source(), VoiceParams::new(b));
        m.play(Sound::constant(0.5, 100, 1000).source(), VoiceParams::new(b));
        let mut o = vec![0.0; 20];
        m.render(&mut o, 10);
        assert!(o.iter().all(|&x| (x - 0.75).abs() < 1e-6));
    }

    #[test]
    fn linear_fade_in_and_bus_fade() {
        let mut m = mixer();
        let b = fx(&m);
        let mut p = VoiceParams::new(b);
        p.fade_in = 0.1; // 100 frames
        m.play(Sound::constant(1.0, 1000, 1000).with_loop(0, None).source(), p);
        let mut o = vec![0.0; 200];
        m.render(&mut o, 100);
        for i in 0..100 {
            assert!((o[i * 2] - i as f32 / 100.0).abs() < 1e-5, "frame {i}");
        }
        // Fundido de bus a 0 en 0.05 s (50 frames) renderizado en un bloque de 50 frames.
        m.buses_mut().fade_to(MASTER, 0.0, 0.05);
        let mut o = vec![0.0; 100];
        m.render(&mut o, 50);
        assert!((o[0] - 1.0).abs() < 1e-5);
        assert!((o[25 * 2] - 0.5).abs() < 1e-5);
        m.render(&mut o, 50);
        assert!(o.iter().all(|&x| x.abs() < 1e-6));
    }

    #[test]
    fn stop_with_fade_ends_voice() {
        let mut m = mixer();
        let h = m.play(Sound::constant(1.0, 10000, 1000).source(), VoiceParams::new(fx(&m)));
        m.stop(h, 0.01);
        let mut o = vec![0.0; 40];
        m.render(&mut o, 20);
        assert!(!m.is_active(h));
        assert_eq!(m.voice_count(), 0);
    }

    #[test]
    fn oneshot_length_and_loop_start() {
        let mut m = mixer();
        let b = fx(&m);
        let s = Sound::from_samples(1, 1000, (1..=6).map(|i| i as f32).collect());
        let h = m.play(s.source(), VoiceParams::new(b));
        let mut o = vec![0.0; 20];
        m.render(&mut o, 10);
        let l: Vec<f32> = o.iter().step_by(2).copied().collect();
        assert_eq!(l, vec![1., 2., 3., 4., 5., 6., 0., 0., 0., 0.]);
        assert!(!m.is_active(h));
        let mut p = VoiceParams::new(b);
        p.looping = Some(LoopPoints { start: 3, end: None });
        m.play(s.source(), p);
        m.render(&mut o, 10);
        let l: Vec<f32> = o.iter().step_by(2).copied().collect();
        assert_eq!(l, vec![1., 2., 3., 4., 5., 6., 4., 5., 6., 4.]);
    }

    #[test]
    fn pitch_doubles_speed() {
        let mut m = mixer();
        let s = Sound::from_samples(1, 1000, (0..8).map(|i| i as f32).collect());
        let mut p = VoiceParams::new(fx(&m));
        p.pitch = 2.0;
        m.play(s.source(), p);
        let mut o = vec![0.0; 10];
        m.render(&mut o, 5);
        let l: Vec<f32> = o.iter().step_by(2).copied().collect();
        assert_eq!(l, vec![0., 2., 4., 6., 0.]);
    }

    #[test]
    fn voice_limit_with_priority() {
        let mut m = Mixer::new(1000, 2);
        let b = fx(&m);
        let long = || Sound::constant(1.0, 10000, 1000).source();
        let mut p = VoiceParams::new(b);
        p.priority = 5;
        let a = m.play(long(), p);
        p.priority = 1;
        let low = m.play(long(), p);
        // Menor prioridad que todas: rechazada.
        p.priority = 0;
        assert_eq!(m.play(long(), p), VoiceHandle::NONE);
        // Mayor que la mas baja: roba esa.
        p.priority = 3;
        let mid = m.play(long(), p);
        assert!(mid.is_valid());
        assert!(m.is_active(a) && !m.is_active(low) && m.is_active(mid));
        assert_eq!(m.voice_count(), 2);
    }

    #[test]
    fn pan_and_pause() {
        let mut m = mixer();
        let mut p = VoiceParams::new(fx(&m));
        p.pan = 1.0;
        let h = m.play(Sound::constant(1.0, 100, 1000).source(), p);
        let mut o = vec![0.0; 8];
        m.render(&mut o, 4);
        assert_eq!((o[0], o[1]), (0.0, 1.0));
        m.pause(h);
        m.render(&mut o, 4);
        assert!(o.iter().all(|&x| x == 0.0));
        m.resume(h);
        m.render(&mut o, 4);
        assert_eq!(o[1], 1.0);
    }

    #[test]
    fn spatial_attenuates_and_pans() {
        let mut m = mixer();
        let mut p = VoiceParams::new(fx(&m));
        p.spatial = Some(SpatialSource {
            position: [4.0, 0.0, 0.0],
            velocity: [0.0; 3],
            params: DistanceParams { model: crate::DistanceModel::Inverse, min: 1.0, max: 100.0, rolloff: 1.0, lowpass_near_hz: 30000.0, lowpass_far_hz: 30000.0 },
            doppler: false,
        });
        m.play(Sound::constant(1.0, 100, 1000).source(), p);
        let mut o = vec![0.0; 8];
        m.render(&mut o, 4);
        assert_eq!(o[0], 0.0);
        assert!((o[1] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn deterministic() {
        let run = || {
            let mut m = mixer();
            let mut p = VoiceParams::new(fx(&m));
            p.pitch = 1.37;
            p.looping = Some(LoopPoints { start: 10, end: Some(400) });
            m.play(Sound::sine(30.0, 0.5, 1000, 0.8).source(), p);
            let mut all = Vec::new();
            for _ in 0..7 {
                let mut o = vec![0.0; 2 * 123];
                m.render(&mut o, 123);
                all.extend(o);
            }
            all
        };
        assert_eq!(run(), run());
    }
}
