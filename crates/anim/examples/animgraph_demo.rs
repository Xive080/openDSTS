//! Uso: animgraph_demo [archivo.animgraph]
//! Sin argumentos: ejecuta un grafo sintético (idle -> walk -> salto) y traza estado, mezcla, eventos y root motion.
//! Con archivo: solo lo valida (sintaxis y coherencia) e imprime un resumen; sirve de comprobador.
use anim::clip::{Interp, JointTrack};
use anim::{Animator, Clip, Graph, Pose, Skeleton, Track};

const DEMO: &str = "animgraph 1
root root
param speed float 0
param jump trigger
layer base
  default idle
  state idle clip idle loop
  state move blend1d speed loop root_motion
    at 0 idle
    at 1 walk
  state hop clip hop once
    event 0.5 despegue
    event 1 aterrizaje
  transition idle move dur 0.4 when speed > 0.1
  transition move idle dur 0.4 when speed <= 0.1
  transition any hop dur 0.1 when jump
  transition hop idle dur 0.2 exit 1
";

fn slide(name: &str, joint: usize, a: f32, b: f32, dur: f32) -> Clip {
    let t = Track::<3>::new(Interp::Linear, vec![0.0, dur], vec![[0.0, a, 0.0], [0.0, b, 0.0]]).unwrap();
    Clip::new(name, vec![JointTrack { joint, trans: Some(t), ..Default::default() }])
}

fn main() {
    if let Some(p) = std::env::args().nth(1) {
        let text = std::fs::read_to_string(&p).unwrap_or_else(|e| {
            eprintln!("{p}: {e}");
            std::process::exit(2)
        });
        match Graph::parse(&text) {
            Ok(g) => {
                println!("{p}: ok, {} parámetros, {} capas", g.params.len(), g.layers.len());
                for l in &g.layers {
                    println!("  capa {}: {} estados, {} transiciones{}", l.name, l.states.len(), l.transitions.len(), if l.additive.is_some() { " (aditiva)" } else { "" });
                }
            }
            Err(e) => {
                eprintln!("{p}: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    let sk = Skeleton::new(vec!["root".into(), "body".into()], vec![None, Some(0)], vec![Pose::IDENTITY; 2]).unwrap();
    let root_move = {
        let t = Track::<3>::new(Interp::Linear, vec![0.0, 1.0], vec![[0.0; 3], [2.0, 0.0, 0.0]]).unwrap();
        JointTrack { joint: 0, trans: Some(t), ..Default::default() }
    };
    let mut walk = slide("walk", 1, 1.0, 1.0, 1.0);
    walk.tracks.push(root_move);
    let clips = vec![slide("idle", 1, 0.0, 0.0, 2.0), walk, slide("hop", 1, 0.0, 3.0, 0.6)];
    let g = Graph::parse(DEMO).unwrap();
    println!("--- grafo (round trip) ---\n{}", g.to_text());
    let mut a = Animator::new(g, sk, clips).unwrap();
    let mut x = 0.0;
    println!("{:>5} {:<6} {:<8} {:>6} {:>6} {:>6}  eventos", "t", "estado", "->", "body.y", "root.x", "pos");
    for step in 0..30 {
        let t = step as f32 * 0.1;
        if step == 2 {
            a.set_float("speed", 1.0).unwrap();
        }
        if step == 15 {
            a.trigger("jump").unwrap();
        }
        if step == 24 {
            a.set_float("speed", 0.0).unwrap();
        }
        let r = a.update(0.1);
        x += r.root.translation[0];
        let ev: Vec<_> = r.events.iter().map(|e| e.name.as_str()).collect();
        println!("{t:5.1} {:<6} {:<8} {:6.2} {:6.2} {x:6.2}  {ev:?}", a.state_name(0).unwrap(), a.transitioning_to(0).unwrap_or("-"), a.pose()[1].trans[1], a.pose()[0].trans[0]);
    }
}
