//! Línea de órdenes del visor: `viewer FICHERO [banderas]`. El modo sale de la extensión del fichero.
//!
//! Banderas (detrás del fichero): `--headless`, `--screenshot out.png`, `--size AxB`, `--script "..."` (ver [`crate::input`]),
//! `--frames N` (fotogramas simulados antes de la captura; 2 si hay guion, o su duración a 60 Hz), `--no-panel`, `--no-grid`, `--no-axes`,
//! `--ui-font fuente.ttf`, `--ui-theme tema.dtheme`, `--gamedata DIR`.
//! `--ui-font` y `--gamedata` con ruta inexistente no son error: [`Cli::path_warnings`] da el aviso y el visor sigue.
//! Sin `--headless` ni `--screenshot` abre una ventana.

use crate::input::Script;
use std::path::PathBuf;

/// Todas las banderas que reconoce el binario (comunes y de cada visor). El test de `--help` exige que el texto de ayuda
/// mencione cada una y que toda bandera leída con `flag`/`has_flag` en el código esté aquí.
pub const FLAGS: &[&str] = &[
    "--help", "--headless", "--screenshot", "--size", "--script", "--frames", "--no-panel", "--no-grid", "--no-axes", "--ui-font", "--ui-theme", "--gamedata", "--tab",
    // modelos
    "--clip", "--time", "--speed", "--pause", "--play", "--debug", "--light", "--bg", "--col", "--turntable", "--ab", "--compare", "--cam-mode", "--cam-ortho",
    // mapas
    "--report", "--select", "--hide", "--show", "--measure", "--player", "--find-gaps", "--cam-zone", "--cam-view",
    // eventos
    "--set", "--item", "--slots", "--break", "--trigger", "--run", "--answer", "--steps", "--edit", "--cmd-sel", "--cmd-text",
];

/// Texto de `viewer --help`.
pub const HELP: &str = "\
viewer: visor del motor para modelos, mapas y guiones de eventos.

USO
  viewer FICHERO [banderas]      (las banderas van DETRAS del fichero)
  viewer --help                  esta ayuda (codigo de salida 0)

MODO (sale de la extension del fichero)
  .glb .gltf .obj   visor de modelos (animaciones, estadisticas, comparar A/B)
  .dmap             visor de mapas (capas, validacion, seleccion por clic, edicion basica)
  .ev               visor y editor grafico de guiones de eventos (fuente, grafo, depurador)

BANDERAS COMUNES
  --headless             sin ventana: simula y termina (--screenshot ya implica sin ventana)
  --screenshot OUT.png   guarda una captura PNG tras simular y sale
  --size AxB             tamano de la captura/ventana (defecto 1280x720)
  --script \"EV;EV\"       guion de teclas y raton, ver GUION
  --frames N             fotogramas simulados antes de la captura (2 si hay guion, o su duracion a 60 Hz)
  --no-panel             oculta el panel lateral
  --no-grid              oculta la rejilla
  --no-axes              oculta los ejes
  --ui-font F.ttf        fuente de la interfaz (si no existe: aviso y fuente bitmap sin acentos)
  --ui-theme T.dtheme    tema de la interfaz
  --gamedata DIR         carpeta de datos del juego (o variable ENGINE_GAMEDATA); si no existe, aviso y se sigue
  --tab T                pestana inicial del panel: nombre o numero desde 0
                         modelos: datos anim vista stats a/b | mapas: mundo datos entidad jugador informe
                         eventos: fuente grafo depurar estado disparos editar
  --help                 muestra esta ayuda

MODELOS (.glb .gltf .obj)
  --clip N|NOMBRE        clip de animacion (numero o nombre)
  --time S               tiempo de animacion en segundos
  --speed X              velocidad de reproduccion
  --pause | --play       detiene o reproduce
  --debug LISTA          skeleton,names,normals,tangents,aabb,sphere,axes,ruler,wire,hide-solid
  --light motor|estudio|neutra
  --bg X                 fondo, de 0 a 1
  --col hide|all|only    colisiones (piezas COL_)
  --turntable            gira el modelo
  --ab ab|a|b            con --compare: que lado se ve
  --compare OTRO.glb     segundo modelo para comparar A/B
  --cam-mode MODO        camara: orbital|frontal|lateral|isometrico (alias de orbit, front, side, iso)
  --cam-ortho [ALTO]     proyeccion ortografica con ese alto visible en m (sin valor, el del modelo)

MAPAS (.dmap)
  --report F.txt         escribe el informe de validacion y sigue
  --select NOMBRE        selecciona una entidad
  --hide CAPAS | --show CAPAS    capas separadas por comas: models terrain water fog sky light collision lights triggers spawns sound labels props cameras
  --measure A,B          mide la distancia entre dos entidades
  --player [NOMBRE|x,y,z]        coloca la capsula del jugador
  --find-gaps [PASO]     busca huecos con rayos en cuadricula
  --cam-zone NOMBRE      selecciona una zona de camara (prop camera) y enciende su capa (cameras)
  --cam-view NOMBRE      vista previa «desde la camara» de la zona (con --frames 120 se ve la transicion entera)

EVENTOS (.ev)
  --set k=v,k=v          variables iniciales (numeros, true/false o texto)
  --item id=n,id=n       inventario inicial
  --slots DIR            carpeta de guardado de partidas del visor
  --break EV:LINEA       punto de ruptura del depurador
  --trigger TIPO:NOMBRE  dispara un `when` (por ejemplo interact:puerta)
  --debug [EVENTO]       abre el depurador en un evento (por defecto el seleccionado)
  --run                  ejecuta el evento seleccionado
  --answer 0,1,...       respuestas a las preguntas (choice) en orden
  --steps N              pasos del depurador
  --cmd-sel N            selecciona la linea N del evento en la pestana editar
  --cmd-text TEXTO       texto del campo de comando
  --edit OP|OP|...       operaciones de edicion en texto plano (ver EDICION)

EDICION (--edit)
  Las operaciones van separadas por '|' y sus campos por ':' (NUNCA por espacios):
    new:NOMBRE                      crea un evento
    rename:A>B                      renombra y actualiza las referencias
    delete:NOMBRE                   borra un evento
    edge:A>B[:call]                 anade goto (o call) de A a B
    unedge:A>B[:call|choice]        quita esa arista
    cmd+:EVENTO:IDX:TEXTO           inserta un comando en la posicion IDX
    cmd=:EVENTO:IDX:TEXTO           sustituye el comando IDX
    cmd-:EVENTO:IDX                 borra el comando IDX
    cmdmv:EVENTO:DE:A               mueve un comando
    when+:EVENTO:TIPO:NOMBRE        anade un disparador (interact, enter...)
    when-:EVENTO:IDX                quita el disparador IDX
    pos:NOMBRE:X:Y                  posicion del nodo (fichero .ev.layout)
    save | undo | redo
  Ejemplos:
    viewer c1.ev --edit 'new:fin|edge:inicio>fin|cmd+:fin:0:say \"Narrador\" \"Fin\"|save' --headless
    viewer c1.ev --edit 'rename:a>b|when+:b:interact:puerta' --screenshot out.png
  'save' se niega (sin tocar nada) si el guion tiene errores o no hay cambios. La primera vez que guarda en la sesion
  copia el original a FICHERO.bak; si ya existe, FICHERO.bak.1, .bak.2... (nunca se borra una copia). El visor de
  mapas hace lo mismo con NOMBRE.dmap.bak.

GUION (--script)
  Eventos separados por ';', cada uno 'orden@tiempo' (segundos):
    TECLA@T                pulsacion: f tab f3 g escape backspace delete home end z y n
    TECLA@T0-T1            tecla mantenida: w a s d q e shift ctrl space up down left right enter x
    drag@T=DX,DY           arrastre con boton izquierdo (gira/mira)
    pan@T=DX,DY            arrastre con boton derecho (desplaza)
    wheel@T=N              rueda del raton
    click@T=X,Y            clic en el pixel X,Y
    type@T=TEXTO           teclea texto en el campo activo
  Ejemplos:
    --script \"w@0-2;drag@1=30,-4;f@2\"
    --script \"click@0.5=640,360;type@1=hola;enter@1.5\"

ATAJOS
  Todos:    raton izq. gira/mira, der. desplaza, rueda zoom o velocidad, W A S D mueven, E/Q suben y bajan,
            Ctrl baja, Shift acelera, Tab cambia de camara, F encuadra, G rejilla, F3 inspector
  Modelos:  Espacio pausa/reproduce la animacion
  Mapas:    clic selecciona (con raycast), Intro teletransporta la camara a la seleccion, flechas mueven la
            capsula del jugador y Espacio salta; Ctrl+Z deshace el movimiento de una entidad
  Eventos:  Ctrl+S guarda, Ctrl+Z deshace, Ctrl+Y rehace, Supr borra el nodo o arista seleccionado,
            Esc cancela, arrastre mueve nodos del grafo, Ctrl con una arista crea un call
";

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
    fn la_ayuda_menciona_cada_bandera_y_toda_bandera_del_codigo_esta_registrada() {
        for f in FLAGS {
            assert!(HELP.contains(f), "la ayuda no menciona {f}");
        }
        let fuentes = [include_str!("model.rs"), include_str!("map.rs"), include_str!("events.rs"), include_str!("events_ops.rs"), include_str!("viewer.rs"), include_str!("shell.rs")];
        for src in fuentes {
            for pat in ["flag(\"--", "has_flag(\"--"] {
                for parte in src.split(pat).skip(1) {
                    let nombre: String = parte.chars().take_while(|c| c.is_ascii_lowercase() || *c == '-').collect();
                    let f = format!("--{nombre}");
                    if f == "--mi" {
                        continue; // bandera inventada en un test
                    }
                    assert!(FLAGS.contains(&f.as_str()), "{f} se lee en el codigo pero no esta en cli::FLAGS");
                }
            }
        }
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
