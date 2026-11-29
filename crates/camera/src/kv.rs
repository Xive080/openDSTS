//! Texto `clave valor` por líneas, base del guardado de modos y efectos (`state::Persist`).
//! Los números se escriben con `{:?}` (ida y vuelta exacta para f32).
use glam::Vec3;
use std::collections::HashMap;

/// Escritor de líneas `clave valor`.
#[derive(Default)]
pub struct Writer(pub String);
impl Writer {
    pub fn new() -> Writer { Writer::default() }
    pub fn f(&mut self, k: &str, v: f32) -> &mut Self { self.0.push_str(&format!("{k} {v:?}\n")); self }
    pub fn b(&mut self, k: &str, v: bool) -> &mut Self { self.0.push_str(&format!("{k} {}\n", v as u8)); self }
    pub fn v3(&mut self, k: &str, v: Vec3) -> &mut Self { self.0.push_str(&format!("{k} {:?} {:?} {:?}\n", v.x, v.y, v.z)); self }
    pub fn s(&mut self, k: &str, v: &str) -> &mut Self { self.0.push_str(&format!("{k} {v}\n")); self }
    pub fn finish(self) -> String { self.0 }
}

/// Lector tolerante: ignora líneas vacías y `#`; las claves repetidas se quedan con la última.
pub struct Reader(HashMap<String, String>);
impl Reader {
    pub fn new(text: &str) -> Reader {
        let mut m = HashMap::new();
        for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (k, v) = l.split_once(' ').unwrap_or((l, ""));
            m.insert(k.to_string(), v.trim().to_string());
        }
        Reader(m)
    }
    pub fn raw(&self, k: &str) -> Option<&str> { self.0.get(k).map(String::as_str) }
    /// Número; `Ok(None)` si falta, `Err` si no se entiende.
    pub fn f(&self, k: &str) -> Result<Option<f32>, String> {
        self.raw(k).map(|v| v.parse::<f32>().map_err(|_| format!("`{k}`: número inválido `{v}`"))).transpose()
    }
    pub fn b(&self, k: &str) -> Result<Option<bool>, String> {
        self.raw(k).map(|v| match v { "1" | "true" => Ok(true), "0" | "false" => Ok(false), _ => Err(format!("`{k}`: booleano inválido `{v}`")) }).transpose()
    }
    pub fn v3(&self, k: &str) -> Result<Option<Vec3>, String> {
        self.raw(k)
            .map(|v| {
                let n: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                if n.len() == 3 { Ok(Vec3::new(n[0], n[1], n[2])) } else { Err(format!("`{k}`: se esperaban 3 números en `{v}`")) }
            })
            .transpose()
    }
    /// Asigna `dst` solo si la clave existe.
    pub fn set_f(&self, k: &str, dst: &mut f32) -> Result<(), String> { if let Some(v) = self.f(k)? { *dst = v; } Ok(()) }
    pub fn set_b(&self, k: &str, dst: &mut bool) -> Result<(), String> { if let Some(v) = self.b(k)? { *dst = v; } Ok(()) }
    pub fn set_v3(&self, k: &str, dst: &mut Vec3) -> Result<(), String> { if let Some(v) = self.v3(k)? { *dst = v; } Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ida_y_vuelta() {
        let mut w = Writer::new();
        w.f("a", 0.1).b("b", true).v3("c", Vec3::new(1.5, -2.0, 1e-7)).s("n", "hola mundo");
        let r = Reader::new(&w.finish());
        assert_eq!(r.f("a").unwrap(), Some(0.1));
        assert_eq!(r.b("b").unwrap(), Some(true));
        assert_eq!(r.v3("c").unwrap(), Some(Vec3::new(1.5, -2.0, 1e-7)));
        assert_eq!(r.raw("n"), Some("hola mundo"));
        assert_eq!(r.f("falta").unwrap(), None);
        assert!(Reader::new("x abc").f("x").is_err());
    }
}
