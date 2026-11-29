//! WAV (RIFF): lectura de PCM 8/16/24/32 bits y float 32/64 (incluye WAVE_FORMAT_EXTENSIBLE),
//! lectura en streaming sobre `Read + Seek` y escritura de WAV PCM16 o float32.
//!
//! Decodificador propio en std (sin dependencias).
use crate::source::{Sound, Source};
use crate::{AudioError, Result};
use std::io::{Read, Seek, SeekFrom, Write};

/// Cabecera interpretada de un WAV.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WavInfo {
    /// Canales.
    pub channels: u16,
    /// Frecuencia de muestreo.
    pub rate: u32,
    /// Bits por muestra.
    pub bits: u16,
    /// True si es float IEEE.
    pub float: bool,
    /// Offset de los datos en el archivo.
    pub data_offset: u64,
    /// Bytes de datos.
    pub data_len: u64,
}
impl WavInfo {
    /// Bytes por frame.
    pub fn block_align(&self) -> usize {
        self.channels as usize * (self.bits as usize / 8)
    }
    /// Frames totales.
    pub fn frames(&self) -> u64 {
        self.data_len / self.block_align().max(1) as u64
    }
}

fn fmt_err(s: &str) -> AudioError {
    AudioError::Format(format!("wav: {s}"))
}

/// Lee la cabecera y deja el lector en cualquier posicion.
pub fn parse_header<R: Read + Seek>(r: &mut R) -> Result<WavInfo> {
    let total = r.seek(SeekFrom::End(0))?;
    r.seek(SeekFrom::Start(0))?;
    let mut h = [0u8; 12];
    r.read_exact(&mut h).map_err(|_| fmt_err("archivo demasiado corto"))?;
    if &h[0..4] != b"RIFF" || &h[8..12] != b"WAVE" {
        return Err(fmt_err("no es RIFF/WAVE"));
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    loop {
        let mut ch = [0u8; 8];
        if r.read_exact(&mut ch).is_err() {
            return Err(fmt_err("falta el chunk data"));
        }
        let size = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) as u64;
        let pos = r.stream_position()?;
        match &ch[0..4] {
            b"fmt " => {
                if size < 16 {
                    return Err(fmt_err("chunk fmt corto"));
                }
                let mut b = vec![0u8; size.min(64) as usize];
                r.read_exact(&mut b).map_err(|_| fmt_err("chunk fmt truncado"))?;
                let mut tag = u16::from_le_bytes([b[0], b[1]]);
                let channels = u16::from_le_bytes([b[2], b[3]]);
                let rate = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
                let bits = u16::from_le_bytes([b[14], b[15]]);
                if tag == 0xFFFE && b.len() >= 26 {
                    tag = u16::from_le_bytes([b[24], b[25]]);
                }
                fmt = Some((tag, channels, rate, bits));
            }
            b"data" => {
                let (tag, channels, rate, bits) = fmt.ok_or_else(|| fmt_err("data antes de fmt"))?;
                let float = match (tag, bits) {
                    (1, 8 | 16 | 24 | 32) => false,
                    (3, 32 | 64) => true,
                    _ => return Err(fmt_err(&format!("formato no soportado (tag {tag}, {bits} bits)"))),
                };
                if channels == 0 || rate == 0 {
                    return Err(fmt_err("canales o frecuencia a cero"));
                }
                let avail = total.saturating_sub(pos);
                let len = if size == 0 || size > avail { avail } else { size };
                return Ok(WavInfo { channels, rate, bits, float, data_offset: pos, data_len: len });
            }
            _ => {}
        }
        // Los chunks se alinean a par.
        r.seek(SeekFrom::Start(pos + size + (size & 1)))?;
    }
}

/// Convierte bytes crudos (frames completos) a f32 intercalado.
pub fn decode_samples(info: &WavInfo, bytes: &[u8], out: &mut Vec<f32>) {
    let w = info.bits as usize / 8;
    for s in bytes.chunks_exact(w) {
        let v = match (info.float, info.bits) {
            (false, 8) => (s[0] as f32 - 128.0) / 128.0,
            (false, 16) => i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0,
            (false, 24) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
            (false, _) => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
            (true, 32) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
            (true, _) => f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]) as f32,
        };
        out.push(v);
    }
}

/// Decodifica un WAV completo en memoria.
pub fn decode(bytes: &[u8]) -> Result<Sound> {
    let mut c = std::io::Cursor::new(bytes);
    let info = parse_header(&mut c)?;
    let start = info.data_offset as usize;
    let end = start + (info.data_len as usize / info.block_align() * info.block_align());
    let mut data = Vec::with_capacity((end - start) / (info.bits as usize / 8));
    decode_samples(&info, &bytes[start..end], &mut data);
    Ok(Sound::from_samples(info.channels, info.rate, data))
}

/// Lee un WAV de disco a memoria.
pub fn load_file(path: &std::path::Path) -> Result<Sound> {
    decode(&std::fs::read(path)?)
}

/// Fuente en streaming: lee del lector por tandas (musica larga sin cargarla entera).
pub struct WavStream<R: Read + Seek + Send> {
    r: R,
    info: WavInfo,
    pos: u64,
    scratch: Vec<u8>,
}
impl<R: Read + Seek + Send> WavStream<R> {
    /// Abre y valida la cabecera.
    pub fn open(mut r: R) -> Result<Self> {
        let info = parse_header(&mut r)?;
        r.seek(SeekFrom::Start(info.data_offset))?;
        Ok(WavStream { r, info, pos: 0, scratch: Vec::new() })
    }
    /// Cabecera.
    pub fn info(&self) -> WavInfo {
        self.info
    }
}
impl<R: Read + Seek + Send> Source for WavStream<R> {
    fn channels(&self) -> u16 {
        self.info.channels
    }
    fn sample_rate(&self) -> u32 {
        self.info.rate
    }
    fn len_frames(&self) -> Option<u64> {
        Some(self.info.frames())
    }
    fn read(&mut self, out: &mut [f32], max_frames: usize) -> usize {
        let ba = self.info.block_align();
        let want = max_frames.min((self.info.frames() - self.pos) as usize).min(out.len() / self.info.channels as usize);
        if want == 0 {
            return 0;
        }
        self.scratch.resize(want * ba, 0);
        let mut got = 0;
        while got < self.scratch.len() {
            match self.r.read(&mut self.scratch[got..]) {
                Ok(0) | Err(_) => break,
                Ok(n) => got += n,
            }
        }
        let frames = got / ba;
        let mut v = Vec::with_capacity(frames * self.info.channels as usize);
        decode_samples(&self.info, &self.scratch[..frames * ba], &mut v);
        out[..v.len()].copy_from_slice(&v);
        self.pos += frames as u64;
        frames
    }
    fn seek(&mut self, frame: u64) -> bool {
        let f = frame.min(self.info.frames());
        if self.r.seek(SeekFrom::Start(self.info.data_offset + f * self.info.block_align() as u64)).is_ok() {
            self.pos = f;
            true
        } else {
            false
        }
    }
}

/// Escribe la cabecera WAV de 44 bytes.
pub fn write_header<W: Write>(w: &mut W, channels: u16, rate: u32, float: bool, data_len: u32) -> std::io::Result<()> {
    let bits: u16 = if float { 32 } else { 16 };
    let ba = channels * bits / 8;
    w.write_all(b"RIFF")?;
    w.write_all(&(36 + data_len).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&(if float { 3u16 } else { 1u16 }).to_le_bytes())?;
    w.write_all(&channels.to_le_bytes())?;
    w.write_all(&rate.to_le_bytes())?;
    w.write_all(&(rate * ba as u32).to_le_bytes())?;
    w.write_all(&ba.to_le_bytes())?;
    w.write_all(&bits.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_len.to_le_bytes())
}

/// Codifica muestras f32 a un WAV completo en memoria (PCM16 o float32).
pub fn encode(samples: &[f32], channels: u16, rate: u32, float: bool) -> Vec<u8> {
    let mut v = Vec::new();
    let w = if float { 4 } else { 2 };
    write_header(&mut v, channels, rate, float, (samples.len() * w) as u32).expect("vec");
    for &s in samples {
        push_sample(&mut v, s, float);
    }
    v
}

/// Anade una muestra codificada.
pub(crate) fn push_sample(v: &mut Vec<u8>, s: f32, float: bool) {
    if float {
        v.extend_from_slice(&s.to_le_bytes());
    } else {
        let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        v.extend_from_slice(&q.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_pcm16_and_float() {
        let s: Vec<f32> = (0..20).map(|i| (i as f32 / 10.0) - 1.0).collect();
        for float in [false, true] {
            let b = encode(&s, 2, 22050, float);
            let d = decode(&b).unwrap();
            assert_eq!((d.channels(), d.rate(), d.frames()), (2, 22050, 10));
            for (a, b) in s.iter().zip(d.samples()) {
                assert!((a - b).abs() < 1e-4);
            }
        }
    }
    #[test]
    fn rejects_garbage() {
        assert!(decode(b"nope").is_err());
        assert!(decode(&[0u8; 64]).is_err());
    }
    #[test]
    fn stream_reads_and_seeks() {
        let s: Vec<f32> = (0..100).map(|i| i as f32 / 200.0).collect();
        let b = encode(&s, 1, 8000, true);
        let mut st = WavStream::open(std::io::Cursor::new(b)).unwrap();
        let mut buf = [0f32; 30];
        assert_eq!(st.read(&mut buf, 30), 30);
        assert_eq!(buf[29], 29.0 / 200.0);
        assert!(st.seek(90));
        assert_eq!(st.read(&mut buf, 30), 10);
        assert_eq!(st.read(&mut buf, 30), 0);
    }
}
