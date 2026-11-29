//! Cargador Wavefront OBJ mínimo (v/vt/vn/f con polígonos triangulados en abanico, `usemtl`, .mtl básico).
//! Devuelve una `Scene` con un nodo y una malla (una primitiva por material).
use crate::math::IDENTITY;
use crate::{Error, Material, Mesh, Node, Primitive, Result, Scene};
use std::collections::HashMap;

fn f3(w: &[&str]) -> [f32; 3] {
    let g = |i: usize| w.get(i).and_then(|s| s.parse().ok()).unwrap_or(0.0);
    [g(0), g(1), g(2)]
}

/// Parsea un .mtl (Kd, Ns->rugosidad aprox., d/Tr alfa). Devuelve nombre -> material.
pub fn parse_mtl(src: &str) -> Vec<Material> {
    let mut out: Vec<Material> = vec![];
    for l in src.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w.first().copied() {
            Some("newmtl") => out.push(Material { name: w.get(1).unwrap_or(&"").to_string(), metallic: 0.0, ..Default::default() }),
            Some("Kd") if !out.is_empty() => {
                let c = f3(&w[1..]);
                out.last_mut().unwrap().base_color_factor[..3].copy_from_slice(&c);
            }
            Some("d") if !out.is_empty() => out.last_mut().unwrap().base_color_factor[3] = w.get(1).and_then(|s| s.parse().ok()).unwrap_or(1.0),
            Some("Ns") if !out.is_empty() => {
                let ns: f32 = w.get(1).and_then(|s| s.parse().ok()).unwrap_or(0.0);
                out.last_mut().unwrap().roughness = (1.0 - (ns / 1000.0).clamp(0.0, 1.0).sqrt()).clamp(0.05, 1.0);
            }
            _ => {}
        }
    }
    out
}

/// Parsea OBJ; `mtl_src` es el contenido opcional del .mtl asociado.
pub fn parse_obj(src: &str, mtl_src: Option<&str>) -> Result<Scene> {
    let (mut pos, mut uv, mut nor) = (vec![], vec![], vec![]);
    let mut materials = mtl_src.map(parse_mtl).unwrap_or_default();
    let mut prims: Vec<Primitive> = vec![Primitive::default()];
    let mut dedup: Vec<HashMap<(i64, i64, i64), u32>> = vec![HashMap::new()];
    let mut cur = 0usize;
    for (ln, l) in src.lines().enumerate() {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w.first().copied() {
            Some("v") => pos.push(f3(&w[1..])),
            Some("vt") => uv.push([f3(&w[1..])[0], 1.0 - f3(&w[1..])[1]]),
            Some("vn") => nor.push(f3(&w[1..])),
            Some("usemtl") => {
                let name = w.get(1).unwrap_or(&"");
                let mi = match materials.iter().position(|m| m.name == *name) {
                    Some(i) => i,
                    None => {
                        materials.push(Material { name: name.to_string(), metallic: 0.0, ..Default::default() });
                        materials.len() - 1
                    }
                };
                match prims.iter().position(|p| p.material == Some(mi)) {
                    Some(i) => cur = i,
                    None => {
                        if prims[cur].positions.is_empty() && prims[cur].material.is_none() {
                            prims[cur].material = Some(mi);
                        } else {
                            prims.push(Primitive { material: Some(mi), ..Default::default() });
                            dedup.push(HashMap::new());
                            cur = prims.len() - 1;
                        }
                    }
                }
            }
            Some("f") => {
                let mut ids = vec![];
                for tok in &w[1..] {
                    let mut it = tok.split('/');
                    let mut rd = |n: usize| -> Result<i64> {
                        match it.next() {
                            Some("") | None => Ok(0),
                            Some(s) => {
                                let v: i64 = s.parse().map_err(|_| Error::Invalid(format!("OBJ línea {}: índice '{s}'", ln + 1)))?;
                                Ok(if v < 0 { n as i64 + v + 1 } else { v })
                            }
                        }
                    };
                    let (a, b, c) = (rd(pos.len())?, rd(uv.len())?, rd(nor.len())?);
                    if a < 1 || a as usize > pos.len() {
                        return Err(Error::Invalid(format!("OBJ línea {}: vértice fuera de rango", ln + 1)));
                    }
                    let p = &mut prims[cur];
                    let id = *dedup[cur].entry((a, b, c)).or_insert_with(|| {
                        p.positions.push(pos[a as usize - 1]);
                        if b >= 1 && (b as usize) <= uv.len() { p.uv0.push(uv[b as usize - 1]); } else { p.uv0.push([0.0; 2]); }
                        if c >= 1 && (c as usize) <= nor.len() { p.normals.push(nor[c as usize - 1]); } else { p.normals.push([0.0; 3]); }
                        p.positions.len() as u32 - 1
                    });
                    ids.push(id);
                }
                for k in 1..ids.len().saturating_sub(1) {
                    prims[cur].indices.extend([ids[0], ids[k], ids[k + 1]]);
                }
            }
            _ => {}
        }
    }
    prims.retain(|p| !p.indices.is_empty());
    for p in &mut prims {
        // Normales ausentes: planas por acumulación de caras.
        if p.normals.iter().any(|n| *n == [0.0; 3]) {
            let mut acc = vec![[0.0f32; 3]; p.positions.len()];
            for t in p.indices.chunks_exact(3) {
                let (a, b, c) = (p.positions[t[0] as usize], p.positions[t[1] as usize], p.positions[t[2] as usize]);
                let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                for &i in t {
                    for k in 0..3 { acc[i as usize][k] += n[k]; }
                }
            }
            for (n, a) in p.normals.iter_mut().zip(acc) {
                if *n == [0.0; 3] {
                    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-12);
                    *n = [a[0] / l, a[1] / l, a[2] / l];
                }
            }
        }
    }
    if prims.is_empty() {
        return Err(Error::Invalid("OBJ sin caras".into()));
    }
    let node = Node { name: "obj".into(), parent: None, children: vec![], mesh: Some(0), skin: None, trs: None, local: IDENTITY, world: IDENTITY, extras: None };
    Ok(Scene { nodes: vec![node], roots: vec![0], meshes: vec![Mesh { name: "obj".into(), primitives: prims }], materials, ..Default::default() })
}

/// Carga un .obj de disco; si existe un .mtl con el mismo nombre base lo usa.
pub fn load_obj(path: impl AsRef<std::path::Path>) -> Result<Scene> {
    let p = path.as_ref();
    let src = std::fs::read_to_string(p)?;
    let mtl = std::fs::read_to_string(p.with_extension("mtl")).ok();
    parse_obj(&src, mtl.as_deref())
}
