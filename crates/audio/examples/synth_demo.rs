//! Ejemplo sintético: genera tonos por código (sin ficheros de audio), ejecuta `demo.ev` con los comandos de audio y
//! escribe el resultado a un WAV.
//!
//! Uso: `cargo run -p audio --example synth_demo -- salida.wav [guion.ev]`
use audio::{pump, AudioBackend, AudioEngine, AudioHost, Sound, WavFileBackend, WavFormat};
use events::{drive, Ctx, Runner, Script, TestHost};
use state::{Inventory, Store};
use std::cell::RefCell;
use std::rc::Rc;

const RATE: u32 = 44100;

/// Acorde mayor de tres senos que se repite en bucle (2 s).
fn tema() -> Sound {
    let mut mix = Sound::sine(220.0, 2.0, RATE, 0.2);
    let mut samples = mix.samples().to_vec();
    for (f, a) in [(277.18, 0.15), (329.63, 0.15)] {
        for (i, s) in Sound::sine(f, 2.0, RATE, a).samples().iter().enumerate() {
            samples[i] += s;
        }
    }
    mix = Sound::from_samples(1, RATE, samples);
    mix
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(out) = args.get(1) else {
        eprintln!("uso: synth_demo salida.wav [guion.ev]");
        std::process::exit(2);
    };
    let src = match args.get(2) {
        Some(p) => std::fs::read_to_string(p).unwrap_or_else(|e| {
            eprintln!("{p}: {e}");
            std::process::exit(2)
        }),
        None => include_str!("demo.ev").to_string(),
    };
    let script = Script::parse(&src).unwrap_or_else(|e| {
        eprintln!("guion: {e}");
        std::process::exit(2)
    });
    let mut e = AudioEngine::new(RATE, 32);
    e.register_sound("tema", tema());
    e.register_sound("bip", Sound::sine(880.0, 0.15, RATE, 0.5));
    e.register_sound("campana", Sound::sine(523.25, 1.2, RATE, 0.4));
    let engine = Rc::new(RefCell::new(e));
    let mut host = AudioHost::new(TestHost::new(), engine.clone());
    let mut backend = WavFileBackend::create(out, RATE, WavFormat::Pcm16).expect("crear WAV");
    let (mut store, mut inv) = (Store::new(), Inventory::new());
    let mut runner = Runner::new();
    runner.start("demo");
    let dt = 1.0 / 60.0;
    let per_step = (RATE as f64 * dt) as usize;
    let mut frames = 0usize;
    while !runner.is_idle() && frames < RATE as usize * 60 {
        let mut ctx = Ctx { store: &mut store, inv: &mut inv };
        drive(&mut runner, &script, &mut ctx, &mut host, dt).expect("guion");
        pump(&mut engine.borrow_mut(), &mut backend, per_step, 512).expect("audio");
        frames += per_step;
    }
    backend.finish().expect("cerrar WAV");
    for err in host.audio.take_errors() {
        eprintln!("AVISO: {err}");
    }
    println!("{out}: {:.2} s de audio", frames as f64 / RATE as f64);
}
