//! Acceso a los .mvgl del juego (solo lectura): `patch` tiene prioridad sobre `app_0`.

use mvgl::Archive;
use std::path::Path;

pub struct Assets {
    archives: Vec<Archive>,
}

impl Assets {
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

/// Carpeta `gamedata` por defecto.
pub const DEFAULT_GAMEDATA: &str = "/home/deck/.local/share/Steam/steamapps/common/Digimon Story Time Stranger/gamedata";
