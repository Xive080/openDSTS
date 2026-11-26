//! Lector de cabecera DDS (BC1/BC2/BC3/BC7, DX10 o legacy). Solo 2D, sin cubemaps.

/// Textura DDS lista para subir: formato wgpu, dimensiones y mips (cada uno una porción de `data`).
#[derive(Debug)]
pub struct Dds<'a> {
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
    /// (ancho, alto, datos) por mip, mip0 primero.
    pub mips: Vec<(u32, u32, &'a [u8])>,
}

fn u32le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// Formato y bytes por bloque de un DXGI soportado.
fn dxgi_format(dxgi: u32) -> Option<(wgpu::TextureFormat, usize)> {
    use wgpu::TextureFormat as F;
    Some(match dxgi {
        71 => (F::Bc1RgbaUnorm, 8),
        72 => (F::Bc1RgbaUnormSrgb, 8),
        74 => (F::Bc2RgbaUnorm, 16),
        75 => (F::Bc2RgbaUnormSrgb, 16),
        77 => (F::Bc3RgbaUnorm, 16),
        78 => (F::Bc3RgbaUnormSrgb, 16),
        98 => (F::Bc7RgbaUnorm, 16),
        99 => (F::Bc7RgbaUnormSrgb, 16),
        _ => return None,
    })
}

/// Interpreta `d` como DDS. `srgb_legacy` fuerza sRGB en cabeceras legacy (DXT1/3/5), que no lo indican.
pub fn parse_dds(d: &[u8], srgb_legacy: bool) -> Option<Dds<'_>> {
    if d.get(..4)? != b"DDS " || u32le(d, 4)? != 124 {
        return None;
    }
    let (h, w, mips) = (u32le(d, 12)?, u32le(d, 16)?, u32le(d, 28)?.max(1));
    let caps2 = u32le(d, 112)?;
    if caps2 & 0x200 != 0 || caps2 & 0x200000 != 0 {
        return None; // cubemap o volumen
    }
    let (format, bb, data0) = if d.get(84..88)? == b"DX10" {
        let (f, bb) = dxgi_format(u32le(d, 128)?)?;
        if u32le(d, 136)? & 4 != 0 {
            return None;
        }
        (f, bb, 148)
    } else {
        use wgpu::TextureFormat as F;
        let (f, s, bb) = match d.get(84..88)? {
            b"DXT1" => (F::Bc1RgbaUnorm, F::Bc1RgbaUnormSrgb, 8),
            b"DXT3" => (F::Bc2RgbaUnorm, F::Bc2RgbaUnormSrgb, 16),
            b"DXT5" => (F::Bc3RgbaUnorm, F::Bc3RgbaUnormSrgb, 16),
            _ => return None,
        };
        (if srgb_legacy { s } else { f }, bb, 128)
    };
    if w == 0 || h == 0 || w % 4 != 0 || h % 4 != 0 {
        return None;
    }
    let (mut mw, mut mh, mut off) = (w, h, data0);
    let mut out = Vec::new();
    for _ in 0..mips {
        let size = (mw.div_ceil(4) * mh.div_ceil(4)) as usize * bb;
        match d.get(off..off + size) {
            Some(s) => out.push((mw, mh, s)),
            None => break,
        }
        off += size;
        mw = (mw / 2).max(1);
        mh = (mh / 2).max(1);
    }
    (!out.is_empty()).then_some(Dds { width: w, height: h, format, mips: out })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cabecera(w: u32, h: u32, mips: u32, dxgi: u32) -> Vec<u8> {
        let mut d = vec![0u8; 148];
        d[..4].copy_from_slice(b"DDS ");
        d[4..8].copy_from_slice(&124u32.to_le_bytes());
        d[12..16].copy_from_slice(&h.to_le_bytes());
        d[16..20].copy_from_slice(&w.to_le_bytes());
        d[28..32].copy_from_slice(&mips.to_le_bytes());
        d[84..88].copy_from_slice(b"DX10");
        d[128..132].copy_from_slice(&dxgi.to_le_bytes());
        d
    }
    #[test]
    fn bc1_con_mips() {
        let mut d = cabecera(8, 8, 3, 72);
        d.extend(vec![0u8; 32 + 8 + 8]); // 8x8, 4x4, 2x2(1 bloque)
        let t = parse_dds(&d, false).unwrap();
        assert_eq!(t.format, wgpu::TextureFormat::Bc1RgbaUnormSrgb);
        assert_eq!(t.mips.iter().map(|m| (m.0, m.2.len())).collect::<Vec<_>>(), vec![(8, 32), (4, 8), (2, 8)]);
    }
    #[test]
    fn rechaza_truncado_y_no_multiplo() {
        assert!(parse_dds(&cabecera(6, 6, 1, 72), false).is_none());
        assert!(parse_dds(&cabecera(8, 8, 1, 72), false).is_none()); // sin datos
    }
}
