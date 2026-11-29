//! Conexión del crate `audio` con el juego (solo con la feature `audio`).
//!
//! `AudioGlue` posee el motor de audio (compartido como `Rc<RefCell<..>>` para que los comandos de los guiones
//! de eventos suenen), la salida (nula, WAV o dispositivo), el oyente ligado a la cámara, los emisores posicionales
//! del mapa y los sonidos de interfaz. Sobrevive al cambio de mapa: la música sigue y solo se renuevan los emisores.
//!
//! Banderas (detrás del mapa):
//! - `--audio-null`: descarta el audio (por defecto en `--headless`).
//! - `--audio-wav fichero.wav`: escribe el audio de la sesión (PCM 16 bits, 48 kHz) para comprobarlo sin altavoces.
//! - `--music [ID=]ruta` y `--sfx [ID=]ruta` (repetibles): registran pistas que da el juego (`.wav`, y `.ogg` con la
//!   feature `ogg`); sin `ID=` el id es el nombre del fichero sin extensión. La música se lee en streaming y solo se
//!   REGISTRA: la inicia un guion (`music ID`) o el juego. Con `--music-autoplay` la primera suena en bucle al
//!   arrancar (para pruebas rápidas desde la línea de órdenes).
//! - `--audio-ui move=ID,confirm=ID,cancel=ID`: sonidos de interfaz (cualquiera es opcional) que suenan mientras un
//!   diálogo o menú está activo.
//! - `--bus-volume BUS=N` (repetible): volumen inicial de un bus (`master`, `music`, `effects`, `voices`, `ambient`).
//!
//! Emisores del mapa, sin formato nuevo: cualquier entidad con `prop sound ID` suena desde su posición (se recomienda
//! `entity radio custom emitter`, que el render ignora sin avisos). Props opcionales: `sound_volume` (1), `sound_bus`
//! (`ambient`), `sound_min` (1) y `sound_max` (50) como distancias de atenuación y `sound_loop` (`true`; `false` suena
//! una vez al entrar en el mapa).
//!
//! Sin dispositivo en la salida por defecto de la ventana: con la feature `device` se abre la tarjeta de sonido; sin
//! ella se avisa y se usa la salida nula.
use audio::{
    pump, AudioBackend, AudioCommands, AudioEngine, DistanceParams, Listener, NullBackend, PlayOpts, VoiceHandle, WavFileBackend, WavFormat,
};
use input::UiAction;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

/// Frecuencia de las salidas nula y WAV.
pub const RATE: u32 = 48000;
/// Voces simultáneas máximas.
pub const MAX_VOICES: usize = 48;

/// Emisor posicional de un mapa (entidad con `prop sound`).
#[derive(Clone, Debug, PartialEq)]
pub struct EmitterDef {
    pub entity: String,
    pub sound: String,
    pub pos: [f32; 3],
    pub volume: f32,
    pub bus: String,
    pub min: f32,
    pub max: f32,
    pub looping: bool,
}

/// Emisores de un mapa: cada entidad con `prop sound ID`, en su posición de mundo.
pub fn emitters_from_world(w: &world::World) -> Vec<EmitterDef> {
    let mut v = Vec::new();
    for e in &w.entities {
        let Some(sound) = e.prop("sound") else { continue };
        let m = w.world_matrix(&e.name).unwrap_or(e.local_matrix());
        v.push(EmitterDef {
            entity: e.name.clone(),
            sound: sound.to_string(),
            pos: [m.0[12], m.0[13], m.0[14]],
            volume: e.prop_f32("sound_volume").unwrap_or(1.0).max(0.0),
            bus: e.prop("sound_bus").unwrap_or("ambient").to_string(),
            min: e.prop_f32("sound_min").unwrap_or(1.0).max(0.0),
            max: e.prop_f32("sound_max").unwrap_or(50.0),
            looping: e.prop("sound_loop").map_or(true, |s| !matches!(s, "false" | "no" | "0")),
        });
    }
    v
}

/// Sonidos de interfaz que el juego conecta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiSound {
    Move,
    Confirm,
    Cancel,
}

enum Output {
    Null(NullBackend),
    Wav(WavFileBackend),
    #[cfg(feature = "device")]
    Device(audio::device::DeviceBackend),
}
impl Output {
    fn rate(&self) -> u32 {
        match self {
            Output::Null(b) => b.sample_rate(),
            Output::Wav(b) => b.sample_rate(),
            #[cfg(feature = "device")]
            Output::Device(b) => b.sample_rate(),
        }
    }
    fn pump(&mut self, e: &mut AudioEngine, frames: usize) -> audio::Result<()> {
        match self {
            Output::Null(b) => pump(e, b, frames, 512),
            Output::Wav(b) => pump(e, b, frames, 512),
            #[cfg(feature = "device")]
            Output::Device(b) => b.top_up(e),
        }
    }
    fn finish(&mut self) -> audio::Result<()> {
        match self {
            Output::Null(b) => b.finish(),
            Output::Wav(b) => b.finish(),
            #[cfg(feature = "device")]
            Output::Device(b) => b.finish(),
        }
    }
}

fn opts_all(args: &[String], k: &str) -> Vec<String> {
    args.iter().enumerate().filter(|(_, a)| *a == k).filter_map(|(i, _)| args.get(i + 1)).cloned().collect()
}
fn opt(args: &[String], k: &str) -> Option<String> {
    opts_all(args, k).into_iter().next()
}
/// `ID=ruta` o `ruta` (id = nombre sin extensión).
fn split_track(spec: &str) -> (String, String) {
    match spec.split_once('=') {
        Some((id, p)) if !id.is_empty() && !p.is_empty() => (id.to_string(), p.to_string()),
        _ => (Path::new(spec).file_stem().map_or(spec.to_string(), |s| s.to_string_lossy().to_string()), spec.to_string()),
    }
}

/// Audio de la sesión.
pub struct AudioGlue {
    pub engine: Rc<RefCell<AudioEngine>>,
    out: Output,
    cmds: AudioCommands,
    emitters: Vec<(EmitterDef, VoiceHandle)>,
    /// Frames fraccionarios pendientes de renderizar (la simulación avanza a pasos de tiempo, no de frames).
    acc: f64,
    last_eye: Option<[f32; 3]>,
    ui: [Option<String>; 3],
    /// Frames entregados a la salida.
    pub frames_out: u64,
    music_first: Option<String>,
}

impl AudioGlue {
    /// Crea el audio con las banderas de `args`. `headless` elige la salida nula por defecto.
    pub fn new(args: &[String], headless: bool) -> Result<AudioGlue, String> {
        let wav = opt(args, "--audio-wav");
        let out = if args.iter().any(|a| a == "--audio-null") {
            Output::Null(NullBackend::new(RATE))
        } else if let Some(p) = &wav {
            Output::Wav(WavFileBackend::create(p, RATE, WavFormat::Pcm16).map_err(|e| format!("--audio-wav {p}: {e}"))?)
        } else if headless {
            Output::Null(NullBackend::new(RATE))
        } else {
            Self::device_or_null()
        };
        let engine = Rc::new(RefCell::new(AudioEngine::new(out.rate(), MAX_VOICES)));
        let mut g = AudioGlue {
            cmds: AudioCommands::new(engine.clone()),
            engine,
            out,
            emitters: Vec::new(),
            acc: 0.0,
            last_eye: None,
            ui: [None, None, None],
            frames_out: 0,
            music_first: None,
        };
        for spec in opts_all(args, "--bus-volume") {
            match spec.split_once('=').and_then(|(b, v)| Some((b, v.parse::<f32>().ok()?))) {
                Some((b, v)) if g.engine.borrow_mut().set_bus_volume(b, v.max(0.0)) => {}
                _ => println!("AVISO: --bus-volume {spec}: se espera BUS=N con un bus existente"),
            }
        }
        for spec in opts_all(args, "--music") {
            let (id, path) = split_track(&spec);
            match g.register(&id, &path, true) {
                Ok(()) => {
                    g.music_first.get_or_insert(id);
                }
                Err(e) => println!("AVISO: --music {spec}: {e}"),
            }
        }
        for spec in opts_all(args, "--sfx") {
            let (id, path) = split_track(&spec);
            if let Err(e) = g.register(&id, &path, false) {
                println!("AVISO: --sfx {spec}: {e}");
            }
        }
        if let Some(spec) = opt(args, "--audio-ui") {
            for part in spec.split(',') {
                match part.split_once('=') {
                    Some(("move", id)) => g.set_ui_sound(UiSound::Move, Some(id)),
                    Some(("confirm", id)) => g.set_ui_sound(UiSound::Confirm, Some(id)),
                    Some(("cancel", id)) => g.set_ui_sound(UiSound::Cancel, Some(id)),
                    _ => println!("AVISO: --audio-ui espera move=ID,confirm=ID,cancel=ID (recibido '{part}')"),
                }
            }
        }
        if args.iter().any(|a| a == "--music-autoplay") {
            if let Some(id) = g.music_first.clone() {
                if let Err(e) = g.engine.borrow_mut().play_music(&id, 1.0) {
                    println!("AVISO: música inicial: {e}");
                }
            }
        }
        Ok(g)
    }

    #[cfg(feature = "device")]
    fn device_or_null() -> Output {
        match audio::device::DeviceBackend::open() {
            Ok(d) => Output::Device(d),
            Err(e) => {
                println!("AVISO: {e}; se usa la salida nula");
                Output::Null(NullBackend::new(RATE))
            }
        }
    }
    #[cfg(not(feature = "device"))]
    fn device_or_null() -> Output {
        println!("AVISO: compilado sin la feature `device`: el audio no sale por altavoces (salida nula). Use --audio-wav para comprobarlo");
        Output::Null(NullBackend::new(RATE))
    }

    fn register(&mut self, id: &str, path: &str, music: bool) -> Result<(), String> {
        let ext = Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mut e = self.engine.borrow_mut();
        let r = match ext.as_str() {
            "wav" if music => e.register_wav_stream(id, path),
            "wav" => e.register_wav_file(id, path),
            #[cfg(feature = "ogg")]
            "ogg" => std::fs::read(path).map_err(audio::AudioError::from).and_then(|b| if music { e.register_ogg_stream(id, b) } else { e.register_ogg_bytes(id, &b) }),
            other => return Err(format!("formato '.{other}' no soportado (.wav{})", if cfg!(feature = "ogg") { ", .ogg" } else { "; .ogg con la feature `ogg`" })),
        };
        r.map_err(|e| e.to_string())
    }

    /// Los comandos de audio de los guiones (para envolver el anfitrión de eventos).
    pub fn commands(&self) -> AudioCommands {
        self.cmds.clone()
    }

    /// Conecta (o quita) el sonido de interfaz.
    pub fn set_ui_sound(&mut self, which: UiSound, id: Option<&str>) {
        self.ui[which as usize] = id.map(String::from);
    }
    /// Reproduce el sonido de interfaz `which`, si el juego lo conectó.
    pub fn play_ui(&mut self, which: UiSound) {
        if let Some(id) = &self.ui[which as usize] {
            let o = PlayOpts { bus: Some("effects".into()), ..Default::default() };
            if let Err(e) = self.engine.borrow_mut().try_play(id, &o) {
                println!("AVISO: sonido de interfaz: {e}");
            }
        }
    }
    /// Acciones de interfaz de este fotograma; suenan solo si `ui_active` (hay diálogo o menú).
    pub fn ui_actions(&mut self, actions: &[UiAction], ui_active: bool) {
        if !ui_active {
            return;
        }
        let mut which = None;
        for a in actions {
            match a {
                UiAction::Cancel => which = Some(UiSound::Cancel),
                UiAction::Confirm if which != Some(UiSound::Cancel) => which = Some(UiSound::Confirm),
                _ if which.is_none() => which = Some(UiSound::Move),
                _ => {}
            }
        }
        if let Some(w) = which {
            self.play_ui(w);
        }
    }

    /// Sustituye los emisores por los del mapa nuevo (los anteriores se apagan con un fundido corto).
    pub fn set_emitters(&mut self, defs: Vec<EmitterDef>) {
        let mut e = self.engine.borrow_mut();
        for (_, h) in self.emitters.drain(..) {
            e.stop(h, 0.25);
        }
        for d in defs {
            let o = PlayOpts {
                bus: Some(d.bus.clone()),
                volume: d.volume,
                looping: d.looping,
                position: Some(d.pos),
                distance: Some(DistanceParams { min: d.min, max: d.max.max(d.min + 0.001), ..Default::default() }),
                ..Default::default()
            };
            match e.try_play(&d.sound, &o) {
                Ok(h) => self.emitters.push((d, h)),
                Err(err) => println!("AVISO: emisor '{}': {err}", d.entity),
            }
        }
    }
    /// Emisores vivos (entidad, voz).
    pub fn emitters(&self) -> &[(EmitterDef, VoiceHandle)] {
        &self.emitters
    }

    /// Un paso de `dt` segundos: el oyente sigue a la cámara (`eye` mirando a `target`), se atienden los errores de
    /// los comandos y se entrega a la salida el audio de este intervalo.
    pub fn update(&mut self, dt: f32, eye: [f32; 3], target: [f32; 3]) {
        let f = [target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]];
        let n = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
        let forward = if n > 1e-6 { [f[0] / n, f[1] / n, f[2] / n] } else { [0.0, 0.0, -1.0] };
        let vel = match self.last_eye {
            Some(p) if dt > 1e-6 => [(eye[0] - p[0]) / dt, (eye[1] - p[1]) / dt, (eye[2] - p[2]) / dt],
            _ => [0.0; 3],
        };
        self.last_eye = Some(eye);
        {
            let mut e = self.engine.borrow_mut();
            e.set_listener(Listener { position: eye, forward, up: [0.0, 1.0, 0.0], velocity: vel });
            self.acc += dt as f64 * self.out.rate() as f64;
            let frames = self.acc.floor() as usize;
            self.acc -= frames as f64;
            if let Err(err) = self.out.pump(&mut e, frames) {
                println!("AVISO: audio: {err}");
            }
            self.frames_out += frames as u64;
        }
        for err in self.cmds.take_errors() {
            println!("[evento] audio: {err}");
        }
    }

    /// Vacía y cierra la salida (obligatorio antes de salir para que el WAV tenga la cabecera correcta).
    pub fn finish(&mut self) {
        if let Err(e) = self.out.finish() {
            println!("AVISO: cerrar audio: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio::{wav, Sound};

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn tmp(n: &str) -> String {
        std::env::temp_dir().join(format!("appaudio_{}_{n}", std::process::id())).to_string_lossy().to_string()
    }
    const MAPA: &str = "dmap 1\nname t\n\nentity radio custom emitter\n  pos 10 0 0\n  prop sound zumbido\n  prop sound_volume 0.5\n  prop sound_max 30\n\nentity sala spawn\n  pos 0 0 0\n\nentity rio custom emitter\n  pos -4 1 2\n  prop sound agua\n  prop sound_bus effects\n  prop sound_loop false\n";

    #[test]
    fn emisores_salen_de_las_props_del_mapa() {
        let w = world::World::parse(MAPA).unwrap();
        let v = emitters_from_world(&w);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].entity.as_str(), v[0].sound.as_str(), v[0].pos), ("radio", "zumbido", [10.0, 0.0, 0.0]));
        assert_eq!((v[0].volume, v[0].max, v[0].bus.as_str(), v[0].looping), (0.5, 30.0, "ambient", true));
        assert_eq!((v[1].pos, v[1].bus.as_str(), v[1].looping, v[1].min), ([-4.0, 1.0, 2.0], "effects", false, 1.0));
    }

    #[test]
    fn camara_en_movimiento_mueve_el_oyente_y_el_wav_lo_refleja() {
        let path = tmp("cam.wav");
        let mut g = AudioGlue::new(&args(&["--audio-wav", &path]), true).unwrap();
        g.engine.borrow_mut().register_sound("zumbido", Sound::constant(1.0, 48000, RATE));
        g.set_emitters(emitters_from_world(&world::World::parse(MAPA).unwrap()).into_iter().take(1).collect());
        assert_eq!(g.emitters().len(), 1);
        // 1 s con la cámara en el origen mirando a -Z (la fuente a +X queda a la derecha), 1 s pasando junto a la fuente
        // y 1 s más allá (queda a la izquierda)
        for (x, secs) in [(0.0, 1.0), (20.0, 1.0)] {
            for i in 0..60 {
                let t = i as f32 / 60.0;
                let eye_x = if x == 0.0 { 0.0 } else { 20.0 * t };
                g.update(secs / 60.0, [eye_x, 1.7, 0.0], [eye_x, 1.7, -1.0]);
            }
        }
        g.update(1.0 / 60.0, [20.0, 1.7, 0.0], [20.0, 1.7, -1.0]);
        g.finish();
        assert!((96798..=96800).contains(&g.frames_out), "frames {}", g.frames_out);
        let s = wav::load_file(Path::new(&path)).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(s.frames(), g.frames_out);
        let m = s.samples();
        let blk = |t0: f32, t1: f32| {
            let (a, b) = ((t0 * 48000.0) as usize, (t1 * 48000.0) as usize);
            let l: f32 = m[2 * a..2 * b].iter().step_by(2).sum::<f32>() / (b - a) as f32;
            let r: f32 = m[2 * a + 1..2 * b].iter().step_by(2).sum::<f32>() / (b - a) as f32;
            (l, r)
        };
        let (l0, r0) = blk(0.2, 0.8);
        assert!(r0 > l0 * 1.5, "al inicio derecha {r0} izquierda {l0}");
        let (l1, r1) = blk(1.9, 2.0);
        assert!(l1 > r1 * 1.5, "al final izquierda {l1} derecha {r1}");
        // a mitad del recorrido se pasa junto a la fuente (10 m): más fuerte que al principio
        let near = blk(1.45, 1.55);
        assert!(near.0 + near.1 > (l0 + r0) * 1.5, "cerca {near:?} lejos {:?}", (l0, r0));
    }

    #[test]
    fn sonidos_de_interfaz_solo_con_la_interfaz_activa() {
        let mut g = AudioGlue::new(&args(&["--audio-null"]), true).unwrap();
        g.engine.borrow_mut().register_sound("clic", Sound::constant(1.0, 100, RATE));
        g.set_ui_sound(UiSound::Move, Some("clic"));
        g.ui_actions(&[UiAction::Down], false);
        assert_eq!(g.engine.borrow().mixer().voice_count(), 0);
        g.ui_actions(&[UiAction::Down], true);
        assert_eq!(g.engine.borrow().mixer().voice_count(), 1);
        // Confirm no tiene sonido conectado: no suena
        g.ui_actions(&[UiAction::Confirm], true);
        assert_eq!(g.engine.borrow().mixer().voice_count(), 1);
    }

    #[test]
    fn music_sfx_y_bus_volume_desde_la_linea_de_ordenes() {
        let (m, f) = (tmp("tema.wav"), tmp("golpe.wav"));
        std::fs::write(&m, wav::encode(Sound::constant(0.5, 4800, RATE).samples(), 1, RATE, false)).unwrap();
        std::fs::write(&f, wav::encode(Sound::constant(0.5, 4800, RATE).samples(), 1, RATE, false)).unwrap();
        let g = AudioGlue::new(&args(&["--audio-null", "--music", &format!("tema={m}"), "--sfx", &f, "--bus-volume", "music=0.5"]), true).unwrap();
        let id = Path::new(&f).file_stem().unwrap().to_string_lossy().to_string();
        assert_eq!(g.engine.borrow().current_music(), None, "--music solo registra");
        assert!(g.engine.borrow().has_sound(&id));
        let g2 = AudioGlue::new(&args(&["--audio-null", "--music", &format!("tema={m}"), "--music-autoplay"]), true).unwrap();
        assert_eq!(g2.engine.borrow().current_music(), Some("tema"));
        assert_eq!(g.engine.borrow().bus_volume("music"), Some(0.5));
        let _ = (std::fs::remove_file(m), std::fs::remove_file(f));
    }
}
