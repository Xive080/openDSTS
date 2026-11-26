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
    /// Materiales en orden de aparición (índice = `Mesh::material`).
    pub materials: Vec<Material>,
}

impl<'a> Geom<'a> {
    pub fn parse(d: &'a [u8]) -> Option<Self> {
        let meshes = parse_meshes(d)?;
        let joints = parse_skeleton(d).unwrap_or_default();
        let materials = parse_materials(d).unwrap_or_default();
        Some(Self { data: d, meshes, joints, materials })
    }
    /// Textura del material `mat` en el slot `slot` (p. ej. `SLOT_COLOR`).
    pub fn texture(&self, mat: u32, slot: u16) -> Option<&str> {
        self.materials.get(mat as usize)?.textures.iter().find(|t| t.slot == slot).map(|t| t.name.as_str())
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

/// Slots de textura de un material (Fase 51B/54).
pub const SLOT_COLOR: u16 = 0x18;
pub const SLOT_NORMAL: u16 = 0x1b;
pub const SLOT_PBR_MASK: u16 = 0x9d;
pub const SLOT_EMISSIVE: u16 = 0x12f;

/// Textura referenciada por un material.
#[derive(Debug, Clone)]
pub struct TexRef {
    pub slot: u16,
    /// Nombre tal cual en la tabla de cadenas (la entrada MDB1 es `images/<minúsculas>.img`).
    pub name: String,
    pub state: u32,
}

/// Parámetro numérico de material: id, tipo/cuenta (key>>16) y 4 floats.
#[derive(Debug, Clone)]
pub struct Param {
    pub id: u16,
    pub kind: u16,
    pub values: [f32; 4],
    /// Las mismas 4 palabras sin interpretar (estados de render usan enteros).
    pub raw: [u32; 4],
}

#[derive(Debug, Clone)]
pub struct Material {
    pub name: String,
    pub offset: usize,
    pub size: usize,
    pub textures: Vec<TexRef>,
    pub params: Vec<Param>,
}

/// CRC32 sin XOR final (el hash que precede a cada bloque de material).
pub fn name_hash(s: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in s {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 };
        }
    }
    c
}

fn find_all(h: &[u8], pat: &[u8]) -> Vec<usize> {
    h.windows(pat.len()).enumerate().filter(|(_, w)| *w == pat).map(|(i, _)| i).collect()
}

/// Lee los bloques de material: cada uno empieza con `name_hash(nombre)`; las entradas de 32 B
/// acaban con el marcador `ffffffff ffffffff 00ffffff`.
fn parse_materials(d: &[u8]) -> Option<Vec<Material>> {
    let so = u64le(d, 0x78)? as usize;
    let se = d.windows(4).skip(so).position(|w| w == b"60SE").map_or(d.len(), |p| p + so);
    let blob = d.get(so..se)?;
    // tabla de cadenas: offset relativo al inicio de la tabla -> nombre
    let mut names: Vec<(usize, &[u8])> = Vec::new();
    let mut i = 0;
    while i < blob.len() {
        if blob[i] == 0 {
            i += 1;
            continue;
        }
        let e = blob[i..].iter().position(|&c| c == 0).map_or(blob.len(), |p| p + i);
        names.push((i, &blob[i..e]));
        i = e;
    }
    let name_at = |off: u32| names.iter().find(|(o, _)| *o == off as usize).map(|(_, n)| *n);
    let mend = u64le(d, 0x68)? as usize;
    let mstart = u64le(d, 0x50)? as usize;
    let region = d.get(mstart..mend.min(d.len()))?;
    let mut hits: Vec<(usize, &[u8])> = Vec::new();
    for (_, n) in &names {
        for p in find_all(region, &name_hash(n).to_le_bytes()) {
            hits.push((mstart + p, n));
        }
    }
    hits.sort_by_key(|h| h.0);
    const MARK: [u8; 12] = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
    let mut out = Vec::new();
    for (k, &(q, n)) in hits.iter().enumerate() {
        let e = hits.get(k + 1).map_or(mend, |h| h.0);
        let mut textures = Vec::new();
        let mut params = Vec::new();
        for p in find_all(d.get(q..e)?, &MARK) {
            let mo = q + p;
            if mo < q + 20 {
                continue;
            }
            let w: Vec<u32> = (0..5).map(|j| u32le(d, mo - 20 + 4 * j)).collect::<Option<_>>()?;
            let (off, z, ln, st, key) = (w[0], w[1], w[2], w[3], w[4]);
            match name_at(off) {
                Some(nm) if z == 0 && nm.len() == ln as usize && (key >> 16) == 0 && (0x72000..0x73000).contains(&st) => {
                    textures.push(TexRef { slot: key as u16, name: String::from_utf8_lossy(nm).into_owned(), state: st });
                }
                _ => {
                    let f = |j: usize| f32le(d, mo - 20 + 4 * j);
                    params.push(Param { id: key as u16, kind: (key >> 16) as u16, values: [f(0)?, f(1)?, f(2)?, f(3)?], raw: [w[0], w[1], w[2], w[3]] });
                }
            }
        }
        out.push(Material { name: String::from_utf8_lossy(n).into_owned(), offset: q, size: e - q, textures, params });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hash_es_crc32_sin_xor_final() {
        // crc32("123456789") estándar = cbf43926; sin xor final = ~ = 340bc6d9
        assert_eq!(name_hash(b"123456789"), 0x340b_c6d9);
    }
    #[test]
    fn busca_marcador() {
        assert_eq!(find_all(&[1, 2, 3, 2, 3], &[2, 3]), vec![1, 3]);
    }
}
