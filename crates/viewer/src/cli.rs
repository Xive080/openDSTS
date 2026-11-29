//! Línea de órdenes del visor: `viewer FICHERO [banderas]`. El modo sale de la extensión del fichero.
//!
//! Banderas (detrás del fichero): `--headless`, `--screenshot out.png`, `--size AxB`, `--script "..."` (ver [`crate::input`]),
//! `--frames N` (fotogramas simulados antes de la captura; 2 si hay guion, o su duración a 60 Hz), `--no-panel`, `--no-grid`, `--no-axes`,
//! `--ui-font fuente.ttf`, `--ui-theme tema.dtheme`, `--gamedata DIR`.
//! `--ui-font` y `--gamedata` con ruta inexistente no son error: [`Cli::path_warnings`] da el aviso y el visor sigue.
//! Sin `--headless` ni `--screenshot` abre una ventana.

use crate::input::Script;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Cli {
    pub file: PathBuf,
    pub headless: bool,
    pub screenshot: Option<PathBuf>,
    pub size: (u32, u32),
    pub script: Script,
    pub frames: Option<u32>,
    pub panel: bool,
    pub grid: bool,
    pub axes: bool,
    pub ui_font: Option<PathBuf>,
    pub ui_theme: Option<PathBuf>,
    pub gamedata: Option<String>,
    /// Banderas que el visor concreto puede interpretar (todo lo posterior al fichero, tal cual).
    pub args: Vec<String>,
}

fn value(a: &[String], k: &str) -> Result<Option<String>, String> {
    match a.iter().position(|x| x == k) {
        None => Ok(None),
        Some(i) => a.get(i + 1).filter(|v| !v.starts_with("--")).cloned().map(Some).ok_or(format!("{k} necesita un valor")),
    }
}

pub fn parse_size(s: &str) -> Result<(u32, u32), String> {
    let (a, b) = s.split_once(['x', 'X']).ok_or(format!("--size {s}: use AxB"))?;
    let (w, h) = (a.parse::<u32>().map_err(|_| format!("--size {s}: ancho inválido"))?, b.parse::<u32>().map_err(|_| format!("--size {s}: alto inválido"))?);
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err(format!("--size {s}: fuera de rango"));
    }
    Ok((w, h))
}

impl Cli {
    /// `args` sin el nombre del programa.
    pub fn parse(args: &[String]) -> Result<Cli, String> {
        let file = args.first().filter(|x| !x.starts_with("--")).ok_or("uso: viewer FICHERO (.glb .gltf .obj .dmap .ev) [--headless] [--screenshot out.png] [--size AxB] [--script \"...\"]")?;
        let rest = &args[1..];
        let has = |k: &str| rest.iter().any(|x| x == k);
        Ok(Cli {
            file: PathBuf::from(file),
            headless: has("--headless"),
            screenshot: value(rest, "--screenshot")?.map(PathBuf::from),
            size: value(rest, "--size")?.map_or(Ok((1280, 720)), |s| parse_size(&s))?,
            script: Script::parse(&value(rest, "--script")?.unwrap_or_default()).map_err(|e| format!("--script: {e}"))?,
            frames: value(rest, "--frames")?.map(|s| s.parse::<u32>().map_err(|_| format!("--frames {s}: número inválido"))).transpose()?,
            panel: !has("--no-panel"),
            grid: !has("--no-grid"),
            axes: !has("--no-axes"),
            ui_font: value(rest, "--ui-font")?.map(PathBuf::from),
            ui_theme: value(rest, "--ui-theme")?.map(PathBuf::from),
            gamedata: render::gamedata_dir(value(rest, "--gamedata")?),
            args: rest.to_vec(),
        })
    }
    /// Avisos sobre rutas pedidas que no existen (`--ui-font`, `--gamedata` o `ENGINE_GAMEDATA`). No son errores: el visor
    /// sigue con la fuente bitmap o sin datos de juego.
    pub fn path_warnings(&self) -> Vec<String> {
        let mut w = Vec::new();
        if let Some(f) = self.ui_font.as_ref().filter(|f| !f.exists()) {
            w.push(format!("--ui-font {}: el fichero no existe; se usa la fuente bitmap (sin acentos)", f.display()));
        }
        if let Some(d) = self.gamedata.as_ref().filter(|d| !std::path::Path::new(d.as_str()).is_dir()) {
            w.push(format!("--gamedata {d}: la carpeta no existe; se sigue sin datos de juego (lo que los necesite saldra vacio)"));
        }
        w
    }
    /// Sin ventana: `--headless` o `--screenshot`.
    pub fn is_headless(&self) -> bool {
        self.headless || self.screenshot.is_some()
    }
    /// Valor de una bandera propia de un visor (`viewer x.glb --mi-bandera v`).
    pub fn flag(&self, k: &str) -> Option<String> {
        value(&self.args, k).ok().flatten()
    }
    pub fn has_flag(&self, k: &str) -> bool {
        self.args.iter().any(|x| x == k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }
    #[test]
    fn parsea_banderas_detras_del_fichero() {
        let c = Cli::parse(&v("m.glb --headless --screenshot o.png --size 800x600 --no-grid --mi 3")).unwrap();
        assert_eq!(c.file, PathBuf::from("m.glb"));
        assert!(c.is_headless() && c.panel && !c.grid && c.axes);
        assert_eq!(c.size, (800, 600));
        assert_eq!(c.screenshot, Some(PathBuf::from("o.png")));
        assert_eq!(c.flag("--mi").as_deref(), Some("3"));
        assert!(c.has_flag("--no-grid"));
    }
    #[test]
    fn defectos_y_ventana() {
        let c = Cli::parse(&v("a.dmap")).unwrap();
        assert!(!c.is_headless() && c.size == (1280, 720) && c.frames.is_none());
        assert!(Cli::parse(&v("a.dmap --screenshot x.png")).unwrap().is_headless());
    }
    #[test]
    fn avisos_de_rutas_inexistentes() {
        let c = Cli::parse(&v("a.glb --ui-font /no/existe.ttf --gamedata /no/existe")).unwrap();
        let w = c.path_warnings();
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].contains("--ui-font") && w[0].contains("no existe"));
        assert!(w[1].contains("--gamedata") && w[1].contains("/no/existe"));
        let ok = Cli::parse(&["a.glb".into(), "--gamedata".into(), std::env::temp_dir().display().to_string()]).unwrap();
        assert!(ok.path_warnings().iter().all(|m| !m.contains("--gamedata")));
    }
    #[test]
    fn errores() {
        assert!(Cli::parse(&[]).is_err());
        assert!(Cli::parse(&v("--headless")).is_err());
        assert!(Cli::parse(&v("a.glb --size 10")).is_err());
        assert!(Cli::parse(&v("a.glb --size 0x10")).is_err());
        assert!(Cli::parse(&v("a.glb --screenshot")).is_err());
        assert!(Cli::parse(&v("a.glb --frames x")).is_err());
        assert!(Cli::parse(&["a.glb".into(), "--script".into(), "zzz@1".into()]).is_err());
    }
    #[test]
    fn script_y_frames() {
        let c = Cli::parse(&["a.glb".into(), "--script".into(), "f@1;tab@2".into(), "--frames".into(), "5".into()]).unwrap();
        assert_eq!(c.script.0.len(), 2);
        assert_eq!(c.frames, Some(5));
    }
}
