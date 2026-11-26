//! Lector de contenedores MDB1 (.mvgl). Solo lectura. Formato deducido por análisis (sala limpia).
//! Cabecera 0x20: 'MDB1', u32 n_tree, u32 n_names, u32 n_data, u64 data_start, u64 total.
//! Luego n_tree*0x10 (árbol), n_names*0x80 (ext[4] + nombre[0x7c]), n_data*0x18 (off, full, comp u64).

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub ext: String,
    pub offset: u64,
    pub full_size: u64,
    pub stored_size: u64,
}

impl Entry {
    pub fn compressed(&self) -> bool {
        self.stored_size != self.full_size
    }
}

pub struct Archive {
    file: File,
    pub entries: Vec<Entry>,
}

fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_string()
}

impl Archive {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let mut h = [0u8; 0x20];
        file.read_exact(&mut h)?;
        if &h[0..4] != b"MDB1" {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "no es MDB1"));
        }
        let (nt, nn, nd) = (u32le(&h, 4) as usize, u32le(&h, 8) as usize, u32le(&h, 12) as usize);
        let data_start = u64le(&h, 16);
        let mut tbl = vec![0u8; nt * 0x10 + nn * 0x80 + nd * 0x18];
        file.read_exact(&mut tbl)?;
        let names0 = nt * 0x10;
        let data0 = names0 + nn * 0x80;
        let mut entries = Vec::new();
        for i in 0..nt {
            let id = u32le(&tbl, i * 0x10 + 4);
            if id == u32::MAX || id as usize >= nd || i >= nn {
                continue;
            }
            let nrec = &tbl[names0 + i * 0x80..names0 + (i + 1) * 0x80];
            let ext = cstr(&nrec[..4]);
            let nm = cstr(&nrec[4..]).replace('\\', "/");
            let d = data0 + id as usize * 0x18;
            let name = if ext.is_empty() { nm } else { format!("{nm}.{ext}") };
            entries.push(Entry {
                name,
                ext,
                offset: data_start + u64le(&tbl, d),
                full_size: u64le(&tbl, d + 8),
                stored_size: u64le(&tbl, d + 16),
            });
        }
        Ok(Self { file, entries })
    }

    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// Lee y, si hace falta, descomprime (LZ4 block crudo) una entrada.
    pub fn read(&mut self, e: &Entry) -> io::Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(e.offset))?;
        let mut raw = vec![0u8; e.stored_size as usize];
        self.file.read_exact(&mut raw)?;
        if !e.compressed() {
            return Ok(raw);
        }
        lz4_block(&raw, e.full_size as usize)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "LZ4 corrupto"))
    }
}

/// Decodificador LZ4 de bloque (sin cabecera de frame).
pub fn lz4_block(src: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(size);
    let mut i = 0;
    while i < src.len() {
        let tok = src[i];
        i += 1;
        let mut lit = (tok >> 4) as usize;
        if lit == 15 {
            loop {
                let b = *src.get(i)?;
                i += 1;
                lit += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        out.extend_from_slice(src.get(i..i + lit)?);
        i += lit;
        if i >= src.len() {
            break;
        }
        let off = u16::from_le_bytes([*src.get(i)?, *src.get(i + 1)?]) as usize;
        i += 2;
        if off == 0 || off > out.len() {
            return None;
        }
        let mut ml = (tok & 15) as usize;
        if ml == 15 {
            loop {
                let b = *src.get(i)?;
                i += 1;
                ml += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        ml += 4;
        let start = out.len() - off;
        for k in 0..ml {
            let b = out[start + k];
            out.push(b);
        }
    }
    (out.len() == size).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lz4_literals_and_match() {
        // "abcabcabc": 3 literales + match(off 3, len 6)
        let src = [0x32, b'a', b'b', b'c', 3, 0];
        assert_eq!(lz4_block(&src, 9).unwrap(), b"abcabcabc");
    }
}
