//! Pruebas de extremo a extremo con datos sintéticos: un guion `.ev` con `play`/`music`/`volume`/`stop_music` suena en
//! un `WavFileBackend` y se comprueba la envolvente y la duración del WAV resultante; y un oyente que se mueve respecto
//! a un sonido posicional cambia panorámica y nivel.
use audio::{pump, wav, AudioCommands, AudioEngine, AudioHost, Listener, PlayOpts, Sound, WavFileBackend, WavFormat};
use events::{drive, Ctx, Runner, Script, TestHost};
use state::{Inventory, Store};
use std::cell::RefCell;
use std::rc::Rc;

const RATE: u32 = 1000;

fn engine() -> Rc<RefCell<AudioEngine>> {
    let mut e = AudioEngine::new(RATE, 16);
    e.register_sound("bip", Sound::constant(0.5, 200, RATE));
    e.register_sound("tema", Sound::constant(0.8, 100, RATE));
    Rc::new(RefCell::new(e))
}

fn tmp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("audio_{}_{}", std::process::id(), name))
}

/// Media del canal izquierdo en [t0, t1) segundos.
fn mean(s: &[f32], t0: f32, t1: f32) -> f32 {
    let (a, b) = ((t0 * RATE as f32) as usize, (t1 * RATE as f32) as usize);
    s[2 * a..2 * b].iter().step_by(2).sum::<f32>() / (b - a) as f32
}

#[test]
fn guion_ev_suena_con_la_envolvente_y_duracion_esperadas() {
    let script = Script::parse(
        "event demo\n  music tema 0.2\n  wait 0.5\n  play bip\n  wait 0.5\n  volume music 0.5\n  wait 0.5\n  stop_music 0.1\n  wait 0.5\n",
    )
    .unwrap();
    let eng = engine();
    let mut host = AudioHost::new(TestHost::new(), eng.clone());
    let (mut store, mut inv) = (Store::new(), Inventory::new());
    let mut runner = Runner::new();
    runner.start("demo");

    let path = tmp("demo.wav");
    let mut out = WavFileBackend::create(&path, RATE, WavFormat::Float32).unwrap();
    // 10 ms de juego = 10 frames de audio
    let mut steps = 0;
    while !runner.is_idle() || steps < 5 {
        let mut ctx = Ctx { store: &mut store, inv: &mut inv };
        drive(&mut runner, &script, &mut ctx, &mut host, 0.01).unwrap();
        pump(&mut eng.borrow_mut(), &mut out, 10, 10).unwrap();
        steps += 1;
        assert!(steps < 1000, "el guion no termina");
    }
    use audio::AudioBackend;
    out.finish().unwrap();
    assert!(host.audio.take_errors().is_empty());

    let snd = wav::load_file(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    // Duración: ~2 s de guion (cada `wait` consume al menos su tiempo) más el margen de pasos; en frames exactos.
    assert_eq!(snd.frames(), steps as u64 * 10);
    assert!((2000..=2100).contains(&snd.frames()), "frames = {}", snd.frames());
    let s = snd.samples();
    // Entrada con fundido de 0.2 s: arranca en silencio y llega a 0.8
    assert!(s[0].abs() < 0.05, "primer frame {}", s[0]);
    assert!((mean(s, 0.08, 0.12) - 0.4).abs() < 0.08, "a mitad del fundido {}", mean(s, 0.08, 0.12));
    assert!((mean(s, 0.3, 0.45) - 0.8).abs() < 0.01);
    // El efecto (0.5 s .. 0.7 s) se suma a la música: 0.8 + 0.5
    assert!((mean(s, 0.55, 0.65) - 1.3).abs() < 0.02, "con efecto {}", mean(s, 0.55, 0.65));
    assert!((mean(s, 0.75, 0.95) - 0.8).abs() < 0.01);
    // volume music 0.5 a t = 1.0 s
    assert!((mean(s, 1.05, 1.45) - 0.4).abs() < 0.01, "tras volume {}", mean(s, 1.05, 1.45));
    // stop_music 0.1 a t = 1.5 s: silencio después
    assert!(mean(s, 1.7, 1.99).abs() < 1e-4);
    assert!(mean(s, 1.52, 1.58) > 0.0 && mean(s, 1.52, 1.58) < 0.4);
}

#[test]
fn comandos_desconocidos_pasan_al_anfitrion_y_errores_no_detienen() {
    let script = Script::parse("event e\n  play nada\n  camera x\n  play bip\n").unwrap();
    let eng = engine();
    let mut host = AudioHost::new(TestHost::new(), eng.clone());
    let (mut store, mut inv) = (Store::new(), Inventory::new());
    let mut runner = Runner::new();
    runner.start("e");
    let mut ctx = Ctx { store: &mut store, inv: &mut inv };
    drive(&mut runner, &script, &mut ctx, &mut host, 0.0).unwrap();
    assert_eq!(host.inner.log.iter().filter(|l| l.starts_with("cmd camera")).count(), 1);
    assert_eq!(host.audio.take_errors().len(), 1);
    assert_eq!(eng.borrow().mixer().voice_count(), 1);
    let _ = AudioCommands::handles("play");
}

#[test]
fn sonido_posicional_con_el_oyente_en_movimiento() {
    let mut e = AudioEngine::new(RATE, 8);
    e.register_sound("fuente", Sound::constant(1.0, 100_000, RATE));
    // la fuente en +X, a 10 m del origen; el oyente mira a -Z (derecha = +X)
    let h = e.play("fuente", PlayOpts { looping: true, position: Some([10.0, 0.0, 0.0]), ..Default::default() });
    assert!(h.is_valid());
    let mut buf = vec![0.0f32; 20];
    let mut medir = |e: &mut AudioEngine| {
        e.render(&mut buf, 10);
        (buf[18], buf[19])
    };
    // oyente en el origen: la fuente suena por la derecha
    e.set_listener(Listener::default());
    let (l0, r0) = medir(&mut e);
    assert!(r0 > l0 * 1.5, "derecha {r0} izquierda {l0}");
    // el oyente se acerca por la derecha: sube el nivel total
    e.set_listener(Listener { position: [8.0, 0.0, 0.0], ..Listener::default() });
    let (l1, r1) = medir(&mut e);
    assert!(l1 + r1 > (l0 + r0) * 1.3, "al acercarse {} vs {}", l1 + r1, l0 + r0);
    // lo rebasa: ahora la fuente queda a su izquierda
    e.set_listener(Listener { position: [20.0, 0.0, 0.0], ..Listener::default() });
    let (l2, r2) = medir(&mut e);
    assert!(l2 > r2 * 1.5, "izquierda {l2} derecha {r2}");
    // mirando hacia +X (oyente girado) la fuente queda delante: reparto igual
    e.set_listener(Listener { position: [0.0, 0.0, 0.0], forward: [1.0, 0.0, 0.0], ..Listener::default() });
    let (l3, r3) = medir(&mut e);
    assert!((l3 - r3).abs() < 1e-3, "centrada {l3} {r3}");
}
