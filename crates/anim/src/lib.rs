//! Decodificador de curvas `.anim` ('80AE') de esqueleto (formato inferido, Fase 52).
//! Los valores son DELTAS sobre la pose de reposo del 60SE (pista i = junta i).
//! Sin unsafe ni dependencias.

pub type Quat = [f32; 4]; // xyzw
pub type Vec3 = [f32; 3];

pub mod animator;
pub mod blend;
pub mod clip;
pub mod graph;
pub mod pose;
pub mod skeleton;
pub mod text;

pub use animator::{AnimEvent, Animator, RootMotion, StepResult};
pub use clip::{Clip, Interp, JointTrack, Track};
pub use graph::Graph;
pub use skeleton::Skeleton;

/// Error de animación con mensaje claro (formato, enlace o uso).
#[derive(Debug, Clone, PartialEq)]
pub struct AnimError(pub String);
impl AnimError {
    pub fn new(m: impl Into<String>) -> Self {
        AnimError(m.into())
    }
}
impl std::fmt::Display for AnimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for AnimError {}

impl Graph {
    /// Lee un `animgraph 1`.
    pub fn parse(text: &str) -> Result<Graph, AnimError> {
        text::parse(text)
    }
    /// Serializa a `animgraph 1`.
    pub fn to_text(&self) -> String {
        text::to_text(self)
    }
}

/// Orden de composición reposo/delta. CONFIRMED (Fase 53, RenderDoc): `RestDelta` es el correcto (error por hueso ~2e-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// q = reposo · delta
    RestDelta,
    /// q = delta · reposo
    DeltaRest,
}

/// Pose (rotación, traslación, escala) de una pista o junta.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub quat: Quat,
    pub trans: Vec3,
    pub scale: Vec3,
}

impl Pose {
    pub const IDENTITY: Pose = Pose { quat: [0.0, 0.0, 0.0, 1.0], trans: [0.0; 3], scale: [1.0; 3] };
}

/// Producto de Hamilton a·b (xyzw).
pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (a, b);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// Compone reposo y delta. Rotación según `order`; traslación = suma; escala = producto.
/// La traslación del delta bajo rotación de reposo sigue NO CONCLUYENTE (Fase 53).
pub fn compose(rest: &Pose, delta: &Pose, order: Order) -> Pose {
    let quat = match order {
        Order::RestDelta => quat_mul(rest.quat, delta.quat),
        Order::DeltaRest => quat_mul(delta.quat, rest.quat),
    };
    let mut trans = [0.0; 3];
    let mut scale = [0.0; 3];
    for i in 0..3 {
        trans[i] = rest.trans[i] + delta.trans[i];
        scale[i] = rest.scale[i] * delta.scale[i];
    }
    Pose { quat, trans, scale }
}

/// Cuaternión smallest-three de 48 bits (big-endian): bit47=0, 3 campos de 15 bits, 2 bits = índice omitido.
/// Campo v -> v·√2/32767 − √0.5; el omitido = √(1−Σ²).
pub fn dec_quat(b: &[u8]) -> Quat {
    let x = b[..6].iter().fold(0u64, |a, &c| (a << 8) | c as u64);
    let idx = (x & 3) as usize;
    let f = [(x >> 32) & 0x7fff, (x >> 17) & 0x7fff, (x >> 2) & 0x7fff];
    let c = std::f64::consts::SQRT_2 / 32767.0;
    let v = f.map(|a| a as f64 * c - 0.5f64.sqrt());
    let s = 1.0 - v.iter().map(|t| t * t).sum::<f64>();
    let w = if s > 0.0 { s.sqrt() } else { 0.0 };
    let mut q = [0.0f32; 4];
    let mut j = 0;
    for (i, o) in q.iter_mut().enumerate() {
        if i == idx {
            *o = w as f32;
        } else {
            *o = v[j] as f32;
            j += 1;
        }
    }
    q
}

fn u16le(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?))
}
fn u32le(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}
fn f32le(d: &[u8], o: usize) -> Option<f32> {
    Some(f32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}
fn vec3(d: &[u8], o: usize) -> Option<Vec3> {
    Some([f32le(d, o)?, f32le(d, o + 4)?, f32le(d, o + 8)?])
}
fn quat_at(d: &[u8], o: usize) -> Option<Quat> {
    Some(dec_quat(d.get(o..o + 6)?))
}
/// Puntero u32 relativo al propio campo (0 = ausente).
fn rel(d: &[u8], o: usize) -> Option<Option<usize>> {
    let v = u32le(d, o)? as usize;
    Some(if v == 0 { None } else { Some(o + v) })
}

/// Línea de tiempo de un canal: (frame, valor) ordenada por frame.
pub type Timeline<T> = Vec<(u32, T)>;

/// Animación de esqueleto decodificada.
#[derive(Debug, Clone)]
pub struct Anim {
    pub duration: f32,
    pub fps: f32,
    pub frames: u32,
    /// Nº de pistas (= juntas del 60SE).
    pub tracks: usize,
    /// `true` si las longitudes de todos los bloques cuadran byte a byte (decodificación exacta).
    pub exact: bool,
    /// Pistas con rotación/traslación/escala constante (no listadas = delta nulo) y su valor.
    pub rot_const: Vec<(u16, Quat)>,
    pub trans_const: Vec<(u16, Vec3)>,
    pub scale_const: Vec<(u16, Vec3)>,
    /// Pistas dinámicas y su línea de tiempo.
    pub rot_dyn: Vec<(u16, Timeline<Quat>)>,
    pub trans_dyn: Vec<(u16, Timeline<Vec3>)>,
    pub scale_dyn: Vec<(u16, Timeline<Vec3>)>,
    /// Campos de cabecera sin interpretar (@0x12, @0x14, @0x1c, @0x24...); != 0 suele indicar canales no soportados.
    pub extra_slots: [u16; 4],
}

struct Block {
    start: u32,
    irot: Vec<Quat>,
    itr: Vec<Vec3>,
    isc: Vec<Vec3>,
    krot: Vec<Timeline<Quat>>,
    ktr: Vec<Timeline<Vec3>>,
    ksc: Vec<Timeline<Vec3>>,
    ok: bool,
    end: usize,
}

fn read_list(d: &[u8], pos: &mut usize, n: usize, ntr: u16) -> Option<Vec<u16>> {
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        v.push(u16le(d, *pos)?);
        *pos += 2;
    }
    // relleno de centinelas (= nº de pistas), igual que el decodificador de referencia
    while n > 0 && u16le(d, *pos) == Some(ntr) {
        *pos += 2;
    }
    Some(v)
}

fn read_block(d: &[u8], chunks: &[(u16, u16)], starts: &[usize], i: usize, nd: usize, ne: usize, ns: usize) -> Option<Block> {
    let (s, n) = chunks[i];
    let n = n as usize;
    let o = starts[i];
    let (a1, b1, x1) = (u32le(d, o)? as usize, u32le(d, o + 4)? as usize, u32le(d, o + 8)? as usize);
    let (a2, b2, c2, d2) = (u32le(d, o + 16)? as usize, u32le(d, o + 20)? as usize, u32le(d, o + 24)? as usize, u32le(d, o + 28)? as usize);
    if !(a1 == 6 * nd && b1 == 12 * ne && x1 >= 12 * ns && x1 < 12 * ns + 16) {
        return None;
    }
    let mut p = o + 32;
    let irot = (0..nd).map(|j| quat_at(d, p + 6 * j)).collect::<Option<Vec<_>>>()?;
    p += a1;
    let itr = (0..ne).map(|j| vec3(d, p + 12 * j)).collect::<Option<Vec<_>>>()?;
    p += b1;
    let isc = (0..ns).map(|j| vec3(d, p + 12 * j)).collect::<Option<Vec<_>>>()?;
    p += x1;
    let nch = nd + ne + ns;
    let nbits = nch * n;
    let nb = nbits.div_ceil(8);
    let bm = d.get(p..p + nb)?;
    p += nb;
    let bit = |k: usize| (bm[k >> 3] >> (7 - (k & 7))) & 1 == 1;
    let mut kp = p;
    let (mut krot, mut ktr, mut ksc) = (vec![], vec![], vec![]);
    let mut nsk = 0;
    for ch in 0..nch {
        let mut rl = vec![];
        let mut vl = vec![];
        for k in 0..n {
            if !bit(ch * n + k) {
                continue;
            }
            let f = s as u32 + 1 + k as u32;
            if ch < nd {
                rl.push((f, quat_at(d, kp)?));
                kp += 6;
            } else {
                vl.push((f, vec3(d, kp)?));
                kp += 12;
            }
        }
        if ch < nd {
            krot.push(rl);
        } else if ch < nd + ne {
            ktr.push(vl);
        } else {
            nsk += vl.len();
            ksc.push(vl);
        }
    }
    let ok = kp - p == a2 + b2 + 12 * nsk && c2 >= 12 * nsk && c2 - 12 * nsk < 4;
    let end = kp + c2.saturating_sub(12 * nsk) + d2;
    Some(Block { start: s as u32, irot, itr, isc, krot, ktr, ksc, ok, end })
}

impl Anim {
    /// Analiza un `.anim`. `None` si la cabecera/bloques no son coherentes; `exact` indica longitudes exactas.
    pub fn parse(d: &[u8]) -> Option<Anim> {
        if d.get(..4)? != b"80AE" {
            return None;
        }
        let (duration, fps) = (f32le(d, 4)?, f32le(d, 8)?);
        let (ntr, frames) = (u16le(d, 0xe)?, u16le(d, 0x10)? as u32);
        let n = |o| u16le(d, o).map(|v| v as usize);
        let (rotc, trc, scc, rotd, trd, scd) = (n(0x16)?, n(0x18)?, n(0x1a)?, n(0x1e)?, n(0x20)?, n(0x22)?);
        let (p38, p3c, p40, p44, p48) = (rel(d, 0x38)?, rel(d, 0x3c)?, rel(d, 0x40)?, rel(d, 0x44)?, rel(d, 0x48)?);
        let mut pos = 0x60;
        let l_rotc = read_list(d, &mut pos, rotc, ntr)?;
        let l_trc = read_list(d, &mut pos, trc, ntr)?;
        let l_scc = read_list(d, &mut pos, scc, ntr)?;
        let l_rotd = read_list(d, &mut pos, rotd, ntr)?;
        let l_trd = read_list(d, &mut pos, trd, ntr)?;
        let l_scd = read_list(d, &mut pos, scd, ntr)?;
        let need = |c: usize, p: Option<usize>| if c > 0 && p.is_none() { None } else { Some(()) };
        need(rotc, p40)?;
        need(trc, p44)?;
        need(scc, p48)?;
        let rot_const = (0..rotc).map(|i| Some((l_rotc[i], quat_at(d, p40? + 6 * i)?))).collect::<Option<Vec<_>>>()?;
        let trans_const = (0..trc).map(|i| Some((l_trc[i], vec3(d, p44? + 12 * i)?))).collect::<Option<Vec<_>>>()?;
        let scale_const = (0..scc).map(|i| Some((l_scc[i], vec3(d, p48? + 12 * i)?))).collect::<Option<Vec<_>>>()?;

        let mut rot_dyn: Vec<(u16, Timeline<Quat>)> = l_rotd.iter().map(|&t| (t, vec![])).collect();
        let mut trans_dyn: Vec<(u16, Timeline<Vec3>)> = l_trd.iter().map(|&t| (t, vec![])).collect();
        let mut scale_dyn: Vec<(u16, Timeline<Vec3>)> = l_scd.iter().map(|&t| (t, vec![])).collect();
        let mut exact = true;
        if rotd + trd + scd > 0 {
            let (p38, p3c) = (p38?, p3c?);
            let mut chunks = vec![];
            let mut o = p3c;
            loop {
                let (s, c) = (u16le(d, o)?, u16le(d, o + 2)?);
                o += 4;
                chunks.push((s, c));
                if c == 0 || chunks.len() > 64 {
                    break;
                }
            }
            let starts = (0..chunks.len()).map(|i| u32le(d, p38 + 4 + 8 * i).map(|v| v as usize)).collect::<Option<Vec<_>>>()?;
            for i in 0..chunks.len() {
                let b = read_block(d, &chunks, &starts, i, rotd, trd, scd)?;
                exact &= b.ok && (i + 1 >= chunks.len() || b.end == starts[i + 1]);
                for j in 0..rotd {
                    rot_dyn[j].1.push((b.start, b.irot[j]));
                    rot_dyn[j].1.extend_from_slice(&b.krot[j]);
                }
                for j in 0..trd {
                    trans_dyn[j].1.push((b.start, b.itr[j]));
                    trans_dyn[j].1.extend_from_slice(&b.ktr[j]);
                }
                for j in 0..scd {
                    scale_dyn[j].1.push((b.start, b.isc[j]));
                    scale_dyn[j].1.extend_from_slice(&b.ksc[j]);
                }
            }
        }
        let extra_slots = [u16le(d, 0x12)?, u16le(d, 0x14)?, u16le(d, 0x1c)?, u16le(d, 0x24)?];
        Some(Anim { duration, fps, frames, tracks: ntr as usize, exact, rot_const, trans_const, scale_const, rot_dyn, trans_dyn, scale_dyn, extra_slots })
    }

    /// Delta (quat xyzw, traslación, escala) de la pista `track` en `frame` (puede ser fraccionario).
    /// Pistas no listadas = identidad/0/1.
    pub fn sample(&self, track: usize, frame: f32) -> (Quat, Vec3, Vec3) {
        let t = track as u16;
        fn find<T>(l: &[(u16, T)], t: u16) -> Option<usize> {
            l.iter().position(|e| e.0 == t)
        }
        let mut q = Pose::IDENTITY.quat;
        let mut tr = Pose::IDENTITY.trans;
        let mut sc = Pose::IDENTITY.scale;
        if let Some(i) = find(&self.rot_const, t) { q = self.rot_const[i].1 }
        if let Some(i) = find(&self.trans_const, t) { tr = self.trans_const[i].1 }
        if let Some(i) = find(&self.scale_const, t) { sc = self.scale_const[i].1 }
        if let Some(i) = find(&self.rot_dyn, t) { q = sample_tl(&self.rot_dyn[i].1, frame, nlerp) }
        if let Some(i) = find(&self.trans_dyn, t) { tr = sample_tl(&self.trans_dyn[i].1, frame, lerp3) }
        if let Some(i) = find(&self.scale_dyn, t) { sc = sample_tl(&self.scale_dyn[i].1, frame, lerp3) }
        (q, tr, sc)
    }

    /// Pose delta de todas las pistas en `frame`.
    pub fn deltas(&self, frame: f32) -> Vec<Pose> {
        (0..self.tracks)
            .map(|i| {
                let (quat, trans, scale) = self.sample(i, frame);
                Pose { quat, trans, scale }
            })
            .collect()
    }

    /// Pose completa por frame: reposo (juntas del 60SE) compuesto con el delta. Usa `Order::RestDelta` (CONFIRMED).
    pub fn pose(&self, rest: &[Pose], frame: f32, order: Order) -> Vec<Pose> {
        rest.iter().enumerate().map(|(i, r)| {
            let (quat, trans, scale) = self.sample(i, frame);
            compose(r, &Pose { quat, trans, scale }, order)
        }).collect()
    }
}

fn nlerp(a: Quat, mut b: Quat, t: f32) -> Quat {
    if a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>() < 0.0 {
        b = b.map(|x| -x);
    }
    let mut q = [0.0; 4];
    for i in 0..4 {
        q[i] = a[i] + (b[i] - a[i]) * t;
    }
    let n = q.iter().map(|x| x * x).sum::<f32>().sqrt();
    let n = if n == 0.0 { 1.0 } else { n };
    q.map(|x| x / n)
}

fn lerp3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn sample_tl<T: Copy>(tl: &[(u32, T)], f: f32, lerp: fn(T, T, f32) -> T) -> T {
    let Some(first) = tl.first() else { unreachable!("línea de tiempo vacía") };
    if f <= first.0 as f32 {
        return first.1;
    }
    for w in tl.windows(2) {
        let ((f0, v0), (f1, v1)) = (w[0], w[1]);
        if f0 as f32 <= f && f <= f1 as f32 {
            return lerp(v0, v1, if f1 > f0 { (f - f0 as f32) / (f1 - f0) as f32 } else { 0.0 });
        }
    }
    tl[tl.len() - 1].1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identidad() {
        let q = dec_quat(&[0x3f, 0xff, 0x7f, 0xfe, 0xff, 0xff]);
        assert!(q[0].abs() < 1e-4 && q[1].abs() < 1e-4 && q[2].abs() < 1e-4 && (q[3] - 1.0).abs() < 1e-4, "{q:?}");
    }

    #[test]
    fn compose_ordenes() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let a = Pose { quat: [h, 0.0, 0.0, h], ..Pose::IDENTITY };
        let b = Pose { quat: [0.0, h, 0.0, h], ..Pose::IDENTITY };
        assert_ne!(compose(&a, &b, Order::RestDelta).quat, compose(&a, &b, Order::DeltaRest).quat);
    }

    #[test]
    fn muestras() {
        let Ok(dir) = std::env::var("ENGINE_ANIM_SAMPLES") else { return };
        let mut n = 0;
        for i in 0..4 {
            let Ok(d) = std::fs::read(format!("{dir}/anim{i}.bin")) else { continue };
            let a = Anim::parse(&d).unwrap_or_else(|| panic!("anim{i} no parsea"));
            assert!(a.exact, "anim{i} no exacta");
            assert!(a.fps > 0.0 && a.frames > 0);
            for t in 0..a.tracks {
                for f in [0.0, a.frames as f32 / 2.0, a.frames as f32 - 1.0] {
                    let (q, _, _) = a.sample(t, f);
                    let nn = q.iter().map(|x| x * x).sum::<f32>().sqrt();
                    assert!((nn - 1.0).abs() < 1e-2, "anim{i} pista {t} norma {nn}");
                }
            }
            if i == 3 {
                // valor de referencia del decodificador Python (anim_decode.py --pose, frame 35, pista 0)
                let (q, _, _) = a.sample(0, 35.0);
                for (x, y) in q.iter().zip([-0.24823, -0.39856, -0.11301, 0.87565]) {
                    assert!((x - y).abs() < 1e-4, "{q:?}");
                }
            }
            n += 1;
        }
        if n == 0 { eprintln!("muestras ausentes: test omitido"); }
    }
}
