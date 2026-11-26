//! Lector de .geom (mallas, paletas de huesos y esqueleto 60SE). Sala limpia, formato deducido por análisis.

fn u16le(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64le(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}
fn f32le(b: &[u8], o: usize) -> Option<f32> {
    Some(f32::from_bits(u32le(b, o)?))
}

/// Atributo de vértice: semántica (1 pos, 2 normal, 3 tangente, 5 uv0, 6 uv1, 9 color),
/// componentes, formato (9 float, 8 half, 0 RGBA8) y offset en el vértice.
#[derive(Debug, Clone, Copy)]
pub struct Attr {
    pub semantic: u16,
    pub comps: u16,
    pub format: u16,
    pub offset: u16,
}

#[derive(Debug, Clone)]
pub struct Mesh {
    pub hash: u32,
    pub name_off: u32,
    pub material: u32,
    pub stride: u32,
    pub flags: u32,
    pub palette_count: u16,
    pub vcount: u32,
    pub icount: u32,
    pub attrs: Vec<Attr>,
    pub vertex_off: usize,
    pub index_off: usize,
    /// Índices de junta (orden de hashes de 60SE), `palette_count` entradas.
    pub palette: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct Joint {
    pub hash: u32,
    pub parent: Option<u16>,
    pub quat_xyzw: [f32; 4],
    pub trans: [f32; 3],
    pub scale: [f32; 3],
}

pub struct Geom<'a> {
    pub data: &'a [u8],
    pub meshes: Vec<Mesh>,
    pub joints: Vec<Joint>,
}

impl<'a> Geom<'a> {
    pub fn parse(d: &'a [u8]) -> Option<Self> {
        let meshes = parse_meshes(d)?;
        let joints = parse_skeleton(d).unwrap_or_default();
        Some(Self { data: d, meshes, joints })
    }
    pub fn vertices(&self, m: &Mesh) -> &[u8] {
        &self.data[m.vertex_off..m.vertex_off + (m.vcount * m.stride) as usize]
    }
    pub fn indices(&self, m: &Mesh) -> Vec<u16> {
        (0..m.icount as usize)
            .map(|i| u16le(self.data, m.index_off + 2 * i).unwrap_or(0))
            .collect()
    }
}

fn parse_meshes(d: &[u8]) -> Option<Vec<Mesh>> {
    let t = u64le(d, 0x48)? as usize;
    let mut vb = u64le(d, t)? as usize;
    let mut p = t + 0x20;
    let mut out = Vec::new();
    while p + 0x80 <= d.len() {
        let decl = u64le(d, p)? as usize;
        let pal = u16le(d, p + 8)?;
        let na = u16le(d, p + 10)? as usize;
        let stride = u32le(d, p + 12)?;
        if !(decl > 0 && decl < d.len() && (1..=12).contains(&na) && (8..=0x80).contains(&stride) && decl + na * 8 <= d.len()) {
            break;
        }
        let (vcount, icount) = (u32le(d, p + 0x24)?, u32le(d, p + 0x28)?);
        let attrs = (0..na)
            .map(|i| {
                let o = decl + 8 * i;
                Some(Attr { semantic: u16le(d, o)?, comps: u16le(d, o + 2)?, format: u16le(d, o + 4)?, offset: u16le(d, o + 6)? })
            })
            .collect::<Option<Vec<_>>>()?;
        let pal_off = vb + (vcount * stride) as usize;
        let palette = (0..pal as usize).map(|i| u32le(d, pal_off + 4 * i)).collect::<Option<Vec<_>>>().unwrap_or_default();
        out.push(Mesh {
            hash: u32le(d, p + 0x14)?,
            name_off: u32le(d, p + 0x18)?,
            material: u32le(d, p + 0x20)?,
            stride,
            flags: u32le(d, p + 0x10)?,
            palette_count: pal,
            vcount,
            icount,
            attrs,
            vertex_off: vb,
            index_off: pal_off + 4 * pal as usize,
            palette,
        });
        vb = decl + na * 8;
        p += 0x80;
    }
    Some(out)
}

fn parse_skeleton(d: &[u8]) -> Option<Vec<Joint>> {
    let b = d.windows(4).rposition(|w| w == b"60SE")?;
    let size = u32le(d, b + 4)? as usize;
    if b + size != d.len() {
        return None;
    }
    let n = u32le(d, b + 0x10)? as usize;
    let m = u32le(d, b + 0x3c)? as usize;
    let rel = |i: usize| -> Option<usize> { Some(b + 0x18 + 4 * i + u32le(d, b + 0x18 + 4 * i)? as usize) };
    let (trs0, hash0) = (rel(0)?, rel(2)?);
    if n == 0 || n >= 1024 {
        return None;
    }
    let mut parent = vec![0x7fffu16; n.max(m)];
    for i in 0..m {
        let (j, par) = (u16le(d, b + 0x40 + 4 * i)? as usize, u16le(d, b + 0x42 + 4 * i)?);
        if j < parent.len() {
            parent[j] = par;
        }
    }
    (0..n)
        .map(|i| {
            let o = trs0 + 48 * i;
            let f = |k: usize| f32le(d, o + 4 * k);
            Some(Joint {
                hash: u32le(d, hash0 + 4 * i)?,
                parent: (parent[i] != 0x7fff).then_some(parent[i]),
                quat_xyzw: [f(0)?, f(1)?, f(2)?, f(3)?],
                trans: [f(4)?, f(5)?, f(6)?],
                scale: [f(8)?, f(9)?, f(10)?],
            })
        })
        .collect()
}
