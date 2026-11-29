//! Decodificacion OGG Vorbis con `lewton` (Rust puro, MIT/Apache-2.0). Solo con la feature `ogg`.
//!
//! `decode` lo carga entero a memoria; `OggStream` lo decodifica por tandas. El `seek` del
//! stream reabre y descarta frames (coste O(n)): suficiente para volver al inicio del bucle.
use crate::source::{Sound, Source};
use crate::{AudioError, Result};
use lewton::inside_ogg::OggStreamReader;
use std::io::Cursor;
use std::sync::Arc;

fn err(e: impl std::fmt::Display) -> AudioError {
    AudioError::Format(format!("ogg: {e}"))
}

/// Decodifica un OGG Vorbis completo a memoria.
pub fn decode(bytes: &[u8]) -> Result<Sound> {
    let mut r = OggStreamReader::new(Cursor::new(bytes)).map_err(err)?;
    let (ch, rate) = (r.ident_hdr.audio_channels as u16, r.ident_hdr.audio_sample_rate);
    let mut data = Vec::new();
    while let Some(p) = r.read_dec_packet_itl().map_err(err)? {
        data.extend(p.iter().map(|&s| s as f32 / 32768.0));
    }
    Ok(Sound::from_samples(ch, rate, data))
}

/// Fuente en streaming de un OGG Vorbis en memoria (comprimido).
pub struct OggStream {
    data: Arc<[u8]>,
    r: OggStreamReader<Cursor<Arc<[u8]>>>,
    pending: Vec<f32>,
    pend_pos: usize,
}
impl OggStream {
    /// Abre y valida las cabeceras.
    pub fn open(data: Arc<[u8]>) -> Result<Self> {
        let r = OggStreamReader::new(Cursor::new(data.clone())).map_err(err)?;
        Ok(OggStream { data, r, pending: Vec::new(), pend_pos: 0 })
    }
    fn fill(&mut self) -> bool {
        match self.r.read_dec_packet_itl() {
            Ok(Some(p)) => {
                self.pending = p.iter().map(|&s| s as f32 / 32768.0).collect();
                self.pend_pos = 0;
                true
            }
            _ => false,
        }
    }
}
impl Source for OggStream {
    fn channels(&self) -> u16 {
        self.r.ident_hdr.audio_channels as u16
    }
    fn sample_rate(&self) -> u32 {
        self.r.ident_hdr.audio_sample_rate
    }
    fn read(&mut self, out: &mut [f32], max_frames: usize) -> usize {
        let c = self.channels() as usize;
        let want = max_frames.min(out.len() / c);
        let mut got = 0;
        while got < want {
            if self.pend_pos >= self.pending.len() && !self.fill() {
                break;
            }
            let avail = (self.pending.len() - self.pend_pos) / c;
            let n = avail.min(want - got);
            out[got * c..(got + n) * c].copy_from_slice(&self.pending[self.pend_pos..self.pend_pos + n * c]);
            self.pend_pos += n * c;
            got += n;
        }
        got
    }
    fn seek(&mut self, frame: u64) -> bool {
        match OggStreamReader::new(Cursor::new(self.data.clone())) {
            Ok(r) => {
                self.r = r;
                self.pending.clear();
                self.pend_pos = 0;
                let mut skip = frame as usize;
                let c = self.channels() as usize;
                while skip > 0 {
                    if self.pend_pos >= self.pending.len() && !self.fill() {
                        break;
                    }
                    let n = ((self.pending.len() - self.pend_pos) / c).min(skip);
                    self.pend_pos += n * c;
                    skip -= n;
                }
                true
            }
            Err(_) => false,
        }
    }
}
