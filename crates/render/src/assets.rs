//! Acceso a los .mvgl del juego (solo lectura): `patch` tiene prioridad sobre `app_0`.

use mvgl::Archive;
use std::path::Path;

pub struct Assets {
    archives: Vec<Archive>,
}

impl Assets {
    /// Sin ningún archivo: para mallas procedurales y glTF que no leen datos de juego.
    pub fn empty() -> Self {
        Self { archives: Vec::new() }
    }
    /// Abre `patch.dx11.mvgl` y `app_0.dx11.mvgl` de la carpeta `gamedata` (los que existan).
    pub fn open_gamedata(dir: impl AsRef<Path>) -> std::io::Result<Self> {
        let mut archives = Vec::new();
        for n in ["patch.dx11.mvgl", "app_0.dx11.mvgl"] {
            let p = dir.as_ref().join(n);
            if p.exists() {
                archives.push(Archive::open(p)?);
            }
        }
        Ok(Self { archives })
    }
    /// Lee (descomprimida) la entrada `name`; la primera que la contenga gana.
    pub fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        for a in &mut self.archives {
            if let Some(e) = a.find(name).cloned() {
                return a.read(&e).ok();
            }
        }
        None
    }
    /// Contenido de la textura `images/<nombre en minúsculas>.img`.
    pub fn read_texture(&mut self, name: &str) -> Option<Vec<u8>> {
        self.read(&format!("images/{}.img", name.to_lowercase()))
    }
}

/// Variable de entorno con la carpeta de datos del juego (alternativa a `--gamedata`).
pub const GAMEDATA_ENV: &str = "ENGINE_GAMEDATA";

/// Carpeta de datos del juego: el argumento `--gamedata` si existe; si no, `ENGINE_GAMEDATA`.
/// El motor no trae ruta por defecto: sin ninguna de las dos devuelve `None`.
pub fn gamedata_dir(arg: Option<String>) -> Option<String> {
    arg.or_else(|| std::env::var(GAMEDATA_ENV).ok()).filter(|s| !s.is_empty())
}

/// Como [`gamedata_dir`] pero con error claro si falta (para herramientas que la necesitan).
pub fn require_gamedata(arg: Option<String>) -> Result<String, String> {
    gamedata_dir(arg).ok_or_else(|| format!("falta la carpeta de datos del juego: pase --gamedata DIR o defina {GAMEDATA_ENV}"))
}

#[cfg(test)]
mod gamedata_tests {
    use super::*;
    #[test]
    fn argumento_gana_y_falta_da_error() {
        assert_eq!(gamedata_dir(Some("/x".into())).as_deref(), Some("/x"));
        assert_eq!(gamedata_dir(Some(String::new())).filter(|_| false), None);
        if std::env::var_os(GAMEDATA_ENV).is_none() {
            assert!(require_gamedata(None).unwrap_err().contains("--gamedata"));
        }
    }
}
