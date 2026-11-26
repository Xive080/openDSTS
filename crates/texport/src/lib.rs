//! Exportador de texturas del juego a PNG RGBA8 sin decodificador BC en CPU: el DDS se sube a una
//! textura wgpu BC (formato Unorm, sin conversión sRGB) y un pase de pantalla completa la copia a Rgba8Unorm.
//! Los bytes salen tal cual los decodifica la GPU: `_c/_ca/_em` quedan en sRGB, `_n/_rm` lineales.
//! SOLO USO PRIVADO LOCAL: las texturas son del juego original.

pub mod glb;

use mvgl::Archive;
use render::png::encode_png;
use std::path::{Path, PathBuf};

pub const GAMEDATA: &str = render::DEFAULT_GAMEDATA;
pub const DEFAULT_OUT: &str = "/home/deck/DSTS-textures";
pub const FACES: [&str; 6] = ["px", "nx", "py", "ny", "pz", "nz"];

/// Archivos del juego (patch primero: gana el primero que contenga la entrada).
pub struct Game {
    pub archives: Vec<Archive>,
}

impl Game {
    pub fn open(dir: impl AsRef<Path>) -> std::io::Result<Self> {
        let mut archives = Vec::new();
        for n in ["patch.dx11.mvgl", "app_0.dx11.mvgl"] {
            let p = dir.as_ref().join(n);
            if p.exists() {
                archives.push(Archive::open(p)?);
            }
        }
        Ok(Self { archives })
    }
    pub fn read(&mut self, entry: &str) -> Option<Vec<u8>> {
        for a in &mut self.archives {
            if let Some(e) = a.find(entry).cloned() {
                return a.read(&e).ok();
            }
        }
        None
    }
    /// Nombres de textura (sin `images/` ni `.img`), sin duplicados, ordenados.
    pub fn texture_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .archives
            .iter()
            .flat_map(|a| a.entries.iter())
            .filter_map(|e| e.name.strip_prefix("images/").and_then(|n| n.strip_suffix(".img")).map(str::to_string))
            .collect();
        v.sort();
        v.dedup();
        v
    }
}

/// Coincidencia con comodín `*` (sin distinguir mayúsculas). Sin `*`: nombre exacto.
pub fn glob(pat: &str, s: &str) -> bool {
    let (p, s) = (pat.to_lowercase(), s.to_lowercase());
    let parts: Vec<&str> = p.split('*').collect();
    if parts.len() == 1 {
        return p == s;
    }
    let mut pos = 0;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            if !s.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if i == parts.len() - 1 {
            return s.len() >= pos + part.len() && s.ends_with(part);
        } else {
            match s[pos..].find(part) {
                Some(k) => pos += k + part.len(),
                None => return false,
            }
        }
    }
    true
}

/// DDS interpretado: formato wgpu (Unorm, nunca sRGB), bytes por bloque y mips por cara (mip0 primero).
pub struct Parsed<'a> {
    pub w: u32,
    pub h: u32,
    pub format: wgpu::TextureFormat,
    pub cube: bool,
    /// `faces[cara][mip] = (ancho, alto, datos)`; las texturas 2D tienen una sola cara.
    pub faces: Vec<Vec<(u32, u32, &'a [u8])>>,
}

fn u32le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// Interpreta un DDS 2D o cubemap: BC1/2/3/4/5/7 (DX10 o legacy) y RGBA8/BGRA8 sin comprimir.
pub fn parse(d: &[u8]) -> Result<Parsed<'_>, String> {
    use wgpu::TextureFormat as F;
    let bad = || "DDS truncado".to_string();
    if d.get(..4).ok_or_else(bad)? != b"DDS " || u32le(d, 4) != Some(124) {
        return Err("no es DDS".into());
    }
    let (h, w, mips) = (u32le(d, 12).ok_or_else(bad)?, u32le(d, 16).ok_or_else(bad)?, u32le(d, 28).ok_or_else(bad)?.max(1));
    let caps2 = u32le(d, 112).ok_or_else(bad)?;
    if caps2 & 0x200000 != 0 {
        return Err("volumen 3D no soportado".into());
    }
    let (pf, four) = (u32le(d, 80).ok_or_else(bad)?, d.get(84..88).ok_or_else(bad)?);
    let mut cube = caps2 & 0x200 != 0;
    let (format, data0) = if four == b"DX10" {
        let f = match u32le(d, 128).ok_or_else(bad)? {
            71 | 72 => F::Bc1RgbaUnorm,
            74 | 75 => F::Bc2RgbaUnorm,
            77 | 78 => F::Bc3RgbaUnorm,
            80 => F::Bc4RUnorm,
            83 => F::Bc5RgUnorm,
            98 | 99 => F::Bc7RgbaUnorm,
            28 | 29 => F::Rgba8Unorm,
            87 | 91 => F::Bgra8Unorm,
            x => return Err(format!("DXGI {x} no soportado")),
        };
        cube |= u32le(d, 136).unwrap_or(0) & 4 != 0;
        (f, 148)
    } else if pf & 4 != 0 {
        let f = match four {
            b"DXT1" => F::Bc1RgbaUnorm,
            b"DXT3" => F::Bc2RgbaUnorm,
            b"DXT5" => F::Bc3RgbaUnorm,
            b"ATI1" | b"BC4U" => F::Bc4RUnorm,
            b"ATI2" | b"BC5U" => F::Bc5RgUnorm,
            x => return Err(format!("fourcc {x:?} no soportado (formato de punto flotante o sombra)")),
        };
        (f, 128)
    } else if pf & 0x40 != 0 && u32le(d, 88) == Some(32) {
        let (r, b) = (u32le(d, 92).ok_or_else(bad)?, u32le(d, 100).ok_or_else(bad)?);
        match (r, b) {
            (0xff, 0xff0000) => (F::Rgba8Unorm, 128),
            (0xff0000, 0xff) => (F::Bgra8Unorm, 128),
            _ => return Err("máscaras RGB32 no soportadas".into()),
        }
    } else {
        return Err(format!("pixelformat flags {pf:#x} / {} bits no soportado", u32le(d, 88).unwrap_or(0)));
    };
    let (bw, bh) = format.block_dimensions();
    let bb = format.block_copy_size(None).unwrap() as usize;
    let (mut off, mut faces) = (data0, Vec::new());
    for _ in 0..if cube { 6 } else { 1 } {
        let (mut mw, mut mh) = (w, h);
        let mut chain = Vec::new();
        for _ in 0..mips {
            let size = (mw.div_ceil(bw) * mh.div_ceil(bh)) as usize * bb;
            match d.get(off..off + size) {
                Some(s) => chain.push((mw, mh, s)),
                None => break,
            }
            off += size;
            mw = (mw / 2).max(1);
            mh = (mh / 2).max(1);
        }
        if chain.is_empty() {
            return Err(bad());
        }
        faces.push(chain);
    }
    Ok(Parsed { w, h, format, cube, faces })
}

/// Descripción corta de un DDS: (formato, ancho, alto, mips, caras).
pub fn describe(d: &[u8]) -> (String, u32, u32, usize, usize) {
    match parse(d) {
        Ok(p) => (fmt_name(p.format), p.w, p.h, p.faces[0].len(), p.faces.len()),
        Err(_) => ("?".into(), 0, 0, 0, 0),
    }
}

fn fmt_name(f: wgpu::TextureFormat) -> String {
    use wgpu::TextureFormat as F;
    match f {
        F::Bc1RgbaUnorm => "BC1",
        F::Bc2RgbaUnorm => "BC2",
        F::Bc3RgbaUnorm => "BC3",
        F::Bc4RUnorm => "BC4",
        F::Bc5RgUnorm => "BC5",
        F::Bc7RgbaUnorm => "BC7",
        F::Rgba8Unorm => "RGBA8",
        F::Bgra8Unorm => "BGRA8",
        _ => "?",
    }
    .into()
}

/// Imagen RGBA8 resultante.
pub struct Img {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// Contexto GPU con el pase de copia BC -> Rgba8Unorm.
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    pub adapter_name: String,
}

const SHADER: &str = r#"
@group(0) @binding(0) var t: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(t, vec2<i32>(i32(pos.x), i32(pos.y)), 0);
}
"#;

impl Gpu {
    pub fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::VULKAN, ..Default::default() });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .ok_or("sin adaptador wgpu")?;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("texport"),
                required_features: wgpu::Features::TEXTURE_COMPRESSION_BC,
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::default(),
            },
            None,
        ))
        .map_err(|e| format!("device: {e}"))?;
        let sh = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState { module: &sh, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &sh,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        Ok(Self { adapter_name: adapter.get_info().name, device, queue, pipeline })
    }

    /// Sube un bloque BC (`w`x`h`, múltiplo de 4) como textura Unorm (sin sRGB) y lo devuelve como RGBA8 tal cual.
    pub fn decode(&self, format: wgpu::TextureFormat, w: u32, h: u32, data: &[u8]) -> Result<Img, String> {
        let (bw, bh) = format.block_dimensions();
        if w % bw != 0 || h % bh != 0 {
            return Err(format!("mip {w}x{h} no es múltiplo de {bw} (no subible como BC)"));
        }
        let d = &self.device;
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let src = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("src"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bb = format.block_copy_size(None).unwrap();
        self.queue.write_texture(
            src.as_image_copy(),
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w / bw * bb), rows_per_image: Some(h / bh) },
            size,
        );
        let dst = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("dst"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&src.create_view(&Default::default())) }],
        });
        let stride = (w * 4).div_ceil(256) * 256;
        let buf = d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (stride * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let view = dst.create_view(&Default::default());
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rp.set_pipeline(&self.pipeline);
            rp.set_bind_group(0, &bg, &[]);
            rp.draw(0..3, 0..1);
        }
        enc.copy_texture_to_buffer(
            dst.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: Some(h) } },
            size,
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        d.poll(wgpu::Maintain::Wait);
        rx.recv().map_err(|e| e.to_string())?.map_err(|e| format!("map: {e}"))?;
        let m = slice.get_mapped_range();
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            rgba.extend_from_slice(&m[y * stride as usize..y * stride as usize + (w * 4) as usize]);
        }
        drop(m);
        buf.unmap();
        Ok(Img { w, h, rgba })
    }

    /// Decodifica un DDS (2D: 1 imagen; cubemap: 6 en orden px,nx,py,ny,pz,nz) en el nivel `mip`.
    pub fn decode_dds(&self, dds: &[u8], mip: usize) -> Result<Vec<Img>, String> {
        let p = parse(dds)?;
        p.faces
            .iter()
            .map(|f| {
                let &(w, h, data) = f.get(mip).ok_or(format!("sin mip {mip} (hay {})", f.len()))?;
                self.decode(p.format, w, h, data)
            })
            .collect()
    }
}

/// Una fila de INDEX.tsv.
pub struct Row {
    pub name: String,
    pub format: String,
    pub size: String,
    pub path: String,
}

/// Exporta la textura `name` (sin extensión) a `out`. Devuelve las filas del índice.
pub fn export_texture(gpu: &Gpu, game: &mut Game, name: &str, out: &Path, mip: usize) -> Result<Vec<Row>, String> {
    let dds = game.read(&format!("images/{}.img", name.to_lowercase())).ok_or_else(|| format!("{name}: no existe images/{}.img", name.to_lowercase()))?;
    let (fmt, w, h, nm, nf) = describe(&dds);
    let imgs = gpu.decode_dds(&dds, mip).map_err(|e| format!("{name}: {e}"))?;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let suffix = if mip > 0 { format!("_mip{mip}") } else { String::new() };
    let mut rows = Vec::new();
    for (i, img) in imgs.iter().enumerate() {
        let file = if nf == 6 { format!("{name}{suffix}_{}.png", FACES[i]) } else { format!("{name}{suffix}.png") };
        let p: PathBuf = out.join(file);
        std::fs::write(&p, encode_png(img.w, img.h, &img.rgba)).map_err(|e| e.to_string())?;
        rows.push(Row {
            name: if nf == 6 { format!("{name}_{}", FACES[i]) } else { name.to_string() },
            format: format!("{fmt}{}", if nf == 6 { " cube" } else { "" }),
            size: format!("{}x{} ({}x{}, {} mips)", img.w, img.h, w, h, nm),
            path: p.display().to_string(),
        });
    }
    Ok(rows)
}

/// Mezcla `rows` en `out/INDEX.tsv` (reemplaza por nombre; ordenado).
pub fn update_index(out: &Path, rows: &[Row]) -> std::io::Result<()> {
    let p = out.join("INDEX.tsv");
    let mut map = std::collections::BTreeMap::new();
    if let Ok(s) = std::fs::read_to_string(&p) {
        for l in s.lines().skip(1) {
            if let Some((n, _)) = l.split_once('\t') {
                map.insert(n.to_string(), l.to_string());
            }
        }
    }
    for r in rows {
        map.insert(r.name.clone(), format!("{}\t{}\t{}\t{}", r.name, r.format, r.size, r.path));
    }
    let mut s = String::from("nombre\tformato\ttamano\truta\n");
    for l in map.values() {
        s.push_str(l);
        s.push('\n');
    }
    std::fs::write(p, s)
}
