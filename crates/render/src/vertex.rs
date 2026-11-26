//! Decodificación genérica de vértices .geom a un formato común guiada por la declaración de atributos.

use geom::{Geom, Mesh};

/// Vértice común: posición, normal (0 si no hay), UV0, índices de hueso (de la paleta de la malla) y pesos.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub bones: [u8; 4],
    pub weights: [f32; 4],
}

/// Half-float IEEE 754 -> f32.
pub fn half_to_f32(h: u16) -> f32 {
    let (s, e, m) = (((h >> 15) & 1) as u32, ((h >> 10) & 31) as u32, (h & 0x3ff) as u32);
    let bits = match (e, m) {
        (0, 0) => s << 31,
        (0, _) => {
            // subnormal: normalizar
            let mut e2 = 127 - 15 + 1;
            let mut m2 = m;
            while m2 & 0x400 == 0 {
                m2 <<= 1;
                e2 -= 1;
            }
            (s << 31) | (e2 << 23) | ((m2 & 0x3ff) << 13)
        }
        (31, _) => (s << 31) | (0xff << 23) | (m << 13),
        _ => (s << 31) | ((e + 127 - 15) << 23) | (m << 13),
    };
    f32::from_bits(bits)
}

/// ¿La malla lleva índices de hueso y pesos (semánticas 10 y 11)?
pub fn is_skinned(m: &Mesh) -> bool {
    m.attrs.iter().any(|a| a.semantic == 10) && m.attrs.iter().any(|a| a.semantic == 11)
}

/// Decodifica todos los vértices de la malla.
pub fn decode_vertices(g: &Geom, m: &Mesh) -> Vec<Vertex> {
    let raw = g.vertices(m);
    let stride = m.stride as usize;
    let attr = |s: u16| m.attrs.iter().find(|a| a.semantic == s);
    (0..m.vcount as usize)
        .map(|i| {
            let v = &raw[i * stride..(i + 1) * stride];
            let f32at = |o: usize| f32::from_le_bytes(v[o..o + 4].try_into().unwrap());
            let h = |o: usize| half_to_f32(u16::from_le_bytes(v[o..o + 2].try_into().unwrap()));
            let mut out = Vertex { pos: [0.0; 3], normal: [0.0; 3], uv: [0.0; 2], bones: [0; 4], weights: [1.0, 0.0, 0.0, 0.0] };
            if let Some(a) = attr(1) {
                let o = a.offset as usize;
                out.pos = [f32at(o), f32at(o + 4), f32at(o + 8)];
            }
            if let Some(a) = attr(2) {
                let o = a.offset as usize;
                out.normal = [h(o), h(o + 2), h(o + 4)];
            }
            if let Some(a) = attr(5) {
                let o = a.offset as usize;
                out.uv = [f32at(o), f32at(o + 4)];
            }
            if is_skinned(m) {
                let (b, w) = (attr(10).unwrap().offset as usize, attr(11).unwrap().offset as usize);
                out.bones = [v[b], v[b + 1], v[b + 2], v[b + 3]];
                let mut ws = [h(w), h(w + 2), h(w + 4), h(w + 6)].map(|x| if x.is_finite() { x.max(0.0) } else { 0.0 });
                let sum: f32 = ws.iter().sum();
                if sum > 1e-6 {
                    ws = ws.map(|x| x / sum);
                } else {
                    ws = [1.0, 0.0, 0.0, 0.0];
                }
                out.weights = ws;
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn halfs() {
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0xc000), -2.0);
        assert_eq!(half_to_f32(0x3800), 0.5);
        assert_eq!(half_to_f32(0), 0.0);
        assert!((half_to_f32(0x0001) - 5.960_464_5e-8).abs() < 1e-12);
        assert!(half_to_f32(0x7c00).is_infinite());
    }
}
