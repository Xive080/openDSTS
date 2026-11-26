//! Cubemaps DDS (BC1/BC3/BC7, cabecera DX10 o legacy) para la reflexión de entorno (slot 0x20 de los materiales).
//! Disposición: cara 0..5 (+X,-X,+Y,-Y,+Z,-Z), cada una con su cadena de mips completa.

use wgpu::util::DeviceExt;

/// Cubemap interpretado: formato, tamaño y `caras[cara][mip] = (ancho, alto, datos)`.
#[derive(Debug)]
pub struct Cube<'a> {
    pub size: u32,
    pub format: wgpu::TextureFormat,
    pub faces: Vec<Vec<(u32, u32, &'a [u8])>>,
}

fn u32le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// Interpreta `d` como cubemap. Los cubemaps del juego se tratan como sRGB (LDR); `srgb` fuerza la variante sRGB.
pub fn parse_cube(d: &[u8], srgb: bool) -> Option<Cube<'_>> {
    use wgpu::TextureFormat as F;
    if d.get(..4)? != b"DDS " || u32le(d, 4)? != 124 {
        return None;
    }
    let (h, w, mips) = (u32le(d, 12)?, u32le(d, 16)?, u32le(d, 28)?.max(1));
    if u32le(d, 112)? & 0x200 == 0 || w != h || w < 4 || w % 4 != 0 {
        return None;
    }
    let (fmt, bb, data0) = if d.get(84..88)? == b"DX10" {
        let (lin, s, bb) = match u32le(d, 128)? {
            71 | 72 => (F::Bc1RgbaUnorm, F::Bc1RgbaUnormSrgb, 8),
            77 | 78 => (F::Bc3RgbaUnorm, F::Bc3RgbaUnormSrgb, 16),
            98 | 99 => (F::Bc7RgbaUnorm, F::Bc7RgbaUnormSrgb, 16),
            _ => return None,
        };
        (if srgb { s } else { lin }, bb, 148)
    } else {
        let (lin, s, bb) = match d.get(84..88)? {
            b"DXT1" => (F::Bc1RgbaUnorm, F::Bc1RgbaUnormSrgb, 8),
            b"DXT5" => (F::Bc3RgbaUnorm, F::Bc3RgbaUnormSrgb, 16),
            _ => return None,
        };
        (if srgb { s } else { lin }, bb, 128)
    };
    let mut off = data0;
    let mut faces = Vec::new();
    for _ in 0..6 {
        let (mut mw, mut mh) = (w, h);
        let mut chain = Vec::new();
        for _ in 0..mips {
            let size = (mw.div_ceil(4) * mh.div_ceil(4)) as usize * bb;
            chain.push((mw, mh, d.get(off..off + size)?));
            off += size;
            mw = (mw / 2).max(1);
            mh = (mh / 2).max(1);
        }
        faces.push(chain);
    }
    Some(Cube { size: w, format: fmt, faces })
}

/// Sube el cubemap (solo mips de >= 4 px, como las texturas 2D) y devuelve su vista `Cube`.
pub fn upload_cube(device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8], name: &str) -> Option<wgpu::TextureView> {
    let cube = parse_cube(bytes, true)?;
    let levels = cube.faces[0].iter().filter(|m| m.0 >= 4 && m.1 >= 4).count() as u32;
    if levels == 0 {
        return None;
    }
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(name),
        size: wgpu::Extent3d { width: cube.size, height: cube.size, depth_or_array_layers: 6 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: cube.format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (face, chain) in cube.faces.iter().enumerate() {
        for (level, &(w, h, data)) in chain.iter().filter(|m| m.0 >= 4 && m.1 >= 4).enumerate() {
            let bpb = data.len() as u32 / (w.div_ceil(4) * h.div_ceil(4));
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: level as u32, origin: wgpu::Origin3d { x: 0, y: 0, z: face as u32 }, aspect: wgpu::TextureAspect::All },
                data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w.div_ceil(4) * bpb), rows_per_image: Some(h.div_ceil(4)) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        }
    }
    Some(tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() }))
}

/// Cubemap 1x1 de un color constante (RGBA8 sRGB) para materiales sin entorno.
pub fn flat_cube(device: &wgpu::Device, queue: &wgpu::Queue, rgba: [u8; 4]) -> wgpu::TextureView {
    let data: Vec<u8> = (0..6).flat_map(|_| rgba).collect();
    let tex = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("cubo plano"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 6 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &data,
    );
    tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() })
}

/// Caras (+X,-X,+Y,-Y,+Z,-Z) RGBA8 sRGB de un cielo degradado de `n` px: horizonte claro, cenit azul, suelo pardo.
pub fn sky_gradient_faces(n: u32) -> Vec<u8> {
    let lerp = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
    let (zen, hor, gnd) = ([0.40, 0.58, 0.88], [0.80, 0.86, 0.92], [0.30, 0.27, 0.24]);
    let px = |c: [f32; 3]| [c[0], c[1], c[2]].map(|x| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    let mut out = Vec::new();
    for face in 0..6 {
        for row in 0..n {
            let y = 1.0 - 2.0 * (row as f32 + 0.5) / n as f32;
            let c = match face {
                2 => zen,
                3 => gnd,
                _ if y >= 0.0 => lerp(hor, zen, y.powf(0.6)),
                _ => lerp(hor, gnd, (-y * 3.0).min(1.0)),
            };
            for _ in 0..n {
                let p = px(c);
                out.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
    }
    out
}

/// Cubemap de cielo degradado (para reflejos de materiales sin entorno propio, p. ej. glTF).
pub fn sky_gradient_cube(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let n = 8;
    let tex = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("cubo cielo"),
            size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 6 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &sky_gradient_faces(n),
    );
    tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cielo_degradado_tiene_tamano_y_orden() {
        let f = sky_gradient_faces(8);
        assert_eq!(f.len(), 6 * 8 * 8 * 4);
        // cara lateral: arriba más azul que el horizonte, abajo más oscuro
        let at = |face: usize, row: usize| &f[(face * 64 + row * 8) * 4..][..3];
        assert!(at(0, 0)[2] > at(0, 0)[0] && at(0, 0)[0] < at(0, 3)[0]);
        assert!(at(0, 7)[0] < at(0, 3)[0]);
    }

    use super::*;

    fn hdr(w: u32, mips: u32, dxgi: u32) -> Vec<u8> {
        let mut d = vec![0u8; 148];
        d[..4].copy_from_slice(b"DDS ");
        d[4..8].copy_from_slice(&124u32.to_le_bytes());
        d[12..16].copy_from_slice(&w.to_le_bytes());
        d[16..20].copy_from_slice(&w.to_le_bytes());
        d[28..32].copy_from_slice(&mips.to_le_bytes());
        d[84..88].copy_from_slice(b"DX10");
        d[112..116].copy_from_slice(&0xfe00u32.to_le_bytes());
        d[128..132].copy_from_slice(&dxgi.to_le_bytes());
        d
    }

    #[test]
    fn cubo_bc1_seis_caras_con_mips() {
        let mut d = hdr(8, 2, 71);
        d.extend(vec![0u8; 6 * (32 + 8)]);
        let c = parse_cube(&d, true).unwrap();
        assert_eq!((c.size, c.faces.len(), c.faces[5].len()), (8, 6, 2));
        assert_eq!(c.format, wgpu::TextureFormat::Bc1RgbaUnormSrgb);
        assert_eq!(c.faces[5][1].2.len(), 8);
    }

    #[test]
    fn rechaza_2d_y_truncado() {
        let mut d = hdr(8, 1, 71);
        d.extend(vec![0u8; 6 * 32 - 1]);
        assert!(parse_cube(&d, true).is_none());
        let mut d2 = hdr(8, 1, 71);
        d2[112..116].copy_from_slice(&0u32.to_le_bytes());
        d2.extend(vec![0u8; 6 * 32]);
        assert!(parse_cube(&d2, true).is_none());
    }
}
