//! Formato de texto `navmesh 1`.
//!
//! ```text
//! navmesh 1
//! name patio
//! cell 0.5
//! origin -20 -15
//! size 80 60
//! step 0.4
//! c 0 ####....11..   # fila Z=0: '#' bloqueada, '.' coste normal, '1'..'9' coste extra
//! y 0 0 0 0.3 ...    # alturas de la fila (una por celda)
//! ```
//! Filas `c` e `y` para todas las filas `0..size_z`, en cualquier orden, sin repetir. `#` comenta hasta fin de linea
//! (los pesos usan `#` como caracter: solo se reconoce el comentario separado por espacio). Los errores llevan numero de linea.
use crate::error::NavError;
use crate::grid::{NavGrid, BLOCKED, MAX_CELLS};
use std::fmt::Write;

fn perr(line: usize, msg: impl Into<String>) -> NavError {
    NavError::Parse { line, msg: msg.into() }
}

impl NavGrid {
    /// Serializa a `navmesh 1`.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "navmesh 1");
        if !self.name.is_empty() {
            let _ = writeln!(s, "name {}", self.name.split_whitespace().collect::<Vec<_>>().join("_"));
        }
        let o = self.origin();
        let _ = writeln!(s, "cell {}", self.cell_size());
        let _ = writeln!(s, "origin {} {}", o[0], o[1]);
        let _ = writeln!(s, "size {} {}", self.width(), self.height_cells());
        let _ = writeln!(s, "step {}", self.max_step);
        let (wt, ht) = self.raw();
        let w = self.width();
        for j in 0..self.height_cells() {
            let row: String = wt[j * w..(j + 1) * w]
                .iter()
                .map(|&v| match v {
                    BLOCKED => '#',
                    0 => '.',
                    n => (b'0' + n.min(9)) as char,
                })
                .collect();
            let _ = writeln!(s, "c {j} {row}");
            let _ = write!(s, "y {j}");
            for v in &ht[j * w..(j + 1) * w] {
                let _ = write!(s, " {v}");
            }
            s.push('\n');
        }
        s
    }

    /// Lee un `navmesh 1`; error claro con linea ante cualquier problema.
    pub fn from_text(src: &str) -> Result<NavGrid, NavError> {
        let mut lines = src.lines().enumerate().map(|(i, l)| (i + 1, l.trim_end_matches('\r')));
        // cabecera
        let mut header = None;
        for (n, l) in lines.by_ref() {
            let t = l.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            header = Some((n, t.to_string()));
            break;
        }
        let Some((hn, h)) = header else { return Err(perr(1, "archivo vacio: falta 'navmesh 1'")) };
        let mut it = h.split_whitespace();
        if it.next() != Some("navmesh") {
            return Err(perr(hn, "la primera linea debe ser 'navmesh 1'"));
        }
        match it.next() {
            Some("1") if it.next().is_none() => {}
            Some(v) => return Err(perr(hn, format!("version '{v}' no soportada (solo 1)"))),
            None => return Err(perr(hn, "falta la version tras 'navmesh'")),
        }
        let mut name = String::new();
        let mut cell = None;
        let mut origin = [0.0f32; 2];
        let mut size: Option<(usize, usize)> = None;
        let mut step = 0.4f32;
        let mut cw: Vec<Option<Vec<u8>>> = vec![];
        let mut ch: Vec<Option<Vec<f32>>> = vec![];
        let num = |ln: usize, s: &str| -> Result<f32, NavError> {
            match s.parse::<f32>() {
                Ok(v) if v.is_finite() => Ok(v),
                _ => Err(perr(ln, format!("'{s}' no es un numero valido"))),
            }
        };
        for (ln, raw) in lines {
            let t = raw.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            // comentario al final separado por espacio
            let t = match t.find(" #") {
                Some(p) => t[..p].trim_end(),
                None => t,
            };
            let mut p = t.split_whitespace();
            let key = p.next().unwrap_or("");
            let args: Vec<&str> = p.collect();
            match key {
                "name" => name = args.join(" "),
                "cell" => {
                    let [v] = args[..] else { return Err(perr(ln, "'cell' espera 1 numero")) };
                    cell = Some(num(ln, v)?);
                }
                "origin" => {
                    let [x, z] = args[..] else { return Err(perr(ln, "'origin' espera 2 numeros")) };
                    origin = [num(ln, x)?, num(ln, z)?];
                }
                "size" => {
                    let [w, h] = args[..] else { return Err(perr(ln, "'size' espera 2 enteros")) };
                    let pw: usize = w.parse().map_err(|_| perr(ln, format!("'{w}' no es un entero valido")))?;
                    let ph: usize = h.parse().map_err(|_| perr(ln, format!("'{h}' no es un entero valido")))?;
                    if pw == 0 || ph == 0 || pw.checked_mul(ph).map_or(true, |n| n > MAX_CELLS) {
                        return Err(perr(ln, format!("tamano {pw}x{ph} fuera de rango (1..{MAX_CELLS} celdas)")));
                    }
                    if size.is_some() {
                        return Err(perr(ln, "'size' repetido"));
                    }
                    size = Some((pw, ph));
                    cw = vec![None; ph];
                    ch = vec![None; ph];
                }
                "step" => {
                    let [v] = args[..] else { return Err(perr(ln, "'step' espera 1 numero")) };
                    step = num(ln, v)?;
                    if step < 0.0 {
                        return Err(perr(ln, "'step' no puede ser negativo"));
                    }
                }
                "c" | "y" => {
                    let Some((w, h)) = size else { return Err(perr(ln, format!("'{key}' antes de 'size'"))) };
                    let Some(js) = args.first() else { return Err(perr(ln, format!("'{key}' sin indice de fila"))) };
                    let j: usize = js.parse().map_err(|_| perr(ln, format!("indice de fila '{js}' no valido")))?;
                    if j >= h {
                        return Err(perr(ln, format!("fila {j} fuera de rango (hay {h})")));
                    }
                    if key == "c" {
                        let [_, row] = args[..] else { return Err(perr(ln, format!("'c {j}' espera una cadena de {w} caracteres"))) };
                        if row.chars().count() != w {
                            return Err(perr(ln, format!("la fila {j} tiene {} caracteres y se esperaban {w}", row.chars().count())));
                        }
                        if cw[j].is_some() {
                            return Err(perr(ln, format!("fila de costes {j} repetida")));
                        }
                        let mut v = Vec::with_capacity(w);
                        for c in row.chars() {
                            v.push(match c {
                                '#' => BLOCKED,
                                '.' => 0,
                                '1'..='9' => c as u8 - b'0',
                                other => return Err(perr(ln, format!("caracter '{other}' no valido en la fila de costes"))),
                            });
                        }
                        cw[j] = Some(v);
                    } else {
                        if args.len() != w + 1 {
                            return Err(perr(ln, format!("la fila de alturas {j} tiene {} valores y se esperaban {w}", args.len() - 1)));
                        }
                        if ch[j].is_some() {
                            return Err(perr(ln, format!("fila de alturas {j} repetida")));
                        }
                        let mut v = Vec::with_capacity(w);
                        for a in &args[1..] {
                            v.push(num(ln, a)?);
                        }
                        ch[j] = Some(v);
                    }
                }
                other => return Err(perr(ln, format!("directiva desconocida '{other}'"))),
            }
        }
        let (w, h) = size.ok_or_else(|| perr(hn, "falta 'size'"))?;
        let cell = cell.ok_or_else(|| perr(hn, "falta 'cell'"))?;
        let mut g = NavGrid::new(w, h, cell, origin).map_err(|e| match e {
            NavError::Invalid(m) => perr(hn, m),
            o => o,
        })?;
        g.name = name;
        g.max_step = step;
        for j in 0..h {
            let (Some(wr), Some(hr)) = (&cw[j], &ch[j]) else {
                return Err(perr(hn, format!("falta la fila {j} (necesita 'c' e 'y')")));
            };
            for i in 0..w {
                if wr[i] == BLOCKED {
                    g.set_blocked(i, j, true);
                } else {
                    g.set_weight(i, j, wr[i]);
                }
                g.set_height(i, j, hr[i]);
            }
        }
        Ok(g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> NavGrid {
        let mut g = NavGrid::new(5, 3, 0.5, [-1.25, 2.0]).unwrap();
        g.name = "patio de prueba".into();
        g.max_step = 0.35;
        g.set_blocked(1, 1, true);
        g.set_weight(2, 0, 4);
        g.set_height(3, 2, 0.123_456_79);
        g.set_height(0, 0, -1.5);
        g
    }

    #[test]
    fn ida_y_vuelta_exacta() {
        let g = sample();
        let t = g.to_text();
        assert!(t.starts_with("navmesh 1\n"));
        let mut back = NavGrid::from_text(&t).unwrap();
        assert_eq!(back.name, "patio_de_prueba");
        back.name = g.name.clone();
        assert_eq!(back, g);
        // y estable
        assert_eq!(NavGrid::from_text(&t).unwrap().to_text(), t);
    }
    #[test]
    fn comentarios_y_orden_libre() {
        let t = "# hola\nnavmesh 1\ncell 1\nsize 2 2\nstep 0.2 # paso\ny 1 0 0\nc 1 .#\nc 0 ..\ny 0 0 1\n";
        let g = NavGrid::from_text(t).unwrap();
        assert!(!g.walkable(1, 1));
        assert_eq!(g.height_at_cell(1, 0), 1.0);
        assert_eq!(g.max_step, 0.2);
    }
    fn err(t: &str) -> (usize, String) {
        match NavGrid::from_text(t).unwrap_err() {
            NavError::Parse { line, msg } => (line, msg),
            e => panic!("{e}"),
        }
    }
    #[test]
    fn errores_claros() {
        assert_eq!(err("").0, 1);
        assert!(err("dmap 1\n").1.contains("navmesh 1"));
        assert!(err("navmesh 2\n").1.contains("version"));
        assert!(err("navmesh\n").1.contains("falta la version"));
        assert!(err("navmesh 1\nsize 0 3\n").1.contains("fuera de rango"));
        assert!(err("navmesh 1\nsize 99999999 99999999\n").1.contains("fuera de rango"));
        assert!(err("navmesh 1\nsize x 3\n").1.contains("entero"));
        assert!(err("navmesh 1\ncell NaN\n").1.contains("numero"));
        assert!(err("navmesh 1\ncell 1\nsize 2 1\nc 0 .\n").1.contains("2"));
        assert_eq!(err("navmesh 1\ncell 1\nsize 2 1\nc 0 .x\n"), (4, "caracter 'x' no valido en la fila de costes".into()));
        assert!(err("navmesh 1\ncell 1\nsize 2 1\nc 3 ..\n").1.contains("fuera de rango"));
        assert!(err("navmesh 1\nc 0 ..\n").1.contains("antes de 'size'"));
        assert!(err("navmesh 1\ncell 1\nsize 2 1\nc 0 ..\n").1.contains("falta la fila"));
        assert!(err("navmesh 1\ncell 1\nsize 2 1\nc 0 ..\nc 0 ..\n").1.contains("repetida"));
        assert!(err("navmesh 1\ncell 1\nsize 2 1\nc 0 ..\ny 0 1\n").1.contains("valores"));
        assert!(err("navmesh 1\ncell 1\nsize 2 1\nc 0 ..\ny 0 1 inf\n").1.contains("numero"));
        assert!(err("navmesh 1\nsize 2 1\n").1.contains("falta 'cell'"));
        assert!(err("navmesh 1\ncell 1\n").1.contains("falta 'size'"));
        assert!(err("navmesh 1\ncell 0\nsize 1 1\nc 0 .\ny 0 0\n").1.contains("celda"));
        assert!(err("navmesh 1\nzzz 1\n").1.contains("desconocida"));
        assert!(err("navmesh 1\nstep -1\n").1.contains("negativo"));
    }
    #[test]
    fn basura_binaria_no_provoca_panico() {
        for s in ["\u{0}\u{1}\u{2}", "navmesh 1\r\ncell 1\r\nsize 1 1\r\nc 0 .\r\ny 0 0\r\n", "navmesh 1\ncell 1\nsize 1 1\nc 0 \u{e9}\ny 0 0", "navmesh 1 extra"] {
            let _ = NavGrid::from_text(s);
        }
        assert!(NavGrid::from_text("navmesh 1\r\ncell 1\r\nsize 1 1\r\nc 0 .\r\ny 0 0\r\n").is_ok());
    }
}
