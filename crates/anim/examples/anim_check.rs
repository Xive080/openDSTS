//! Uso: anim_check [patch.dx11.mvgl] [--dump]  -> decodifica todas las .anim y valida.
//! Con --extract DIR vuelca las .anim a DIR (para comparar con el Python; no publicar). Con --dump imprime por archivo una línea comparable con `anim_decode.py --dump`.
use anim::Anim;
const DEF: &str = "/home/deck/.local/share/Steam/steamapps/common/Digimon Story Time Stranger/gamedata/patch.dx11.mvgl";
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dump = a.iter().any(|x| x == "--dump");
    let extract = a.iter().position(|x| x == "--extract").and_then(|i| a.get(i + 1)).cloned();
    let path = a.iter().filter(|x| !x.starts_with("--") && Some(*x) != extract.as_ref()).next().map_or(DEF, |s| s.as_str());
    let mut ar = mvgl::Archive::open(path).expect("no abre el mvgl");
    let list: Vec<_> = ar.entries.iter().filter(|e| e.ext == "anim").cloned().collect();
    let (mut total, mut fail, mut stat, mut dynamic, mut exact, mut inexact) = (0, 0, 0, 0, 0, 0);
    let (mut nq, mut nq_ok, mut anims_all_ok) = (0usize, 0usize, 0);
    for e in &list {
        total += 1;
        let Ok(d) = ar.read(e) else { fail += 1; continue };
        if let Some(dir) = &extract {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(format!("{dir}/{}", e.name.replace('/', "__")), &d);
        }
        let Some(an) = Anim::parse(&d) else { fail += 1; if dump { println!("{} FALLA", e.name) } continue };
        let is_dyn = !an.rot_dyn.is_empty() || !an.trans_dyn.is_empty() || !an.scale_dyn.is_empty();
        let quats = an.rot_const.iter().map(|x| x.1).chain(an.rot_dyn.iter().flat_map(|t| t.1.iter().map(|x| x.1)));
        let (mut n, mut ok) = (0, 0);
        for q in quats {
            n += 1;
            if (q.iter().map(|x| x * x).sum::<f32>().sqrt() - 1.0).abs() < 1e-2 { ok += 1 }
        }
        nq += n; nq_ok += ok;
        if is_dyn {
            dynamic += 1;
            if an.exact { exact += 1 } else { inexact += 1 }
            if n == ok { anims_all_ok += 1 }
        } else { stat += 1 }
        if dump {
            let k = |l: usize| l;
            println!("{} F={} ntr={} rotc={} trc={} scc={} rotd={} trd={} scd={} keys={} exact={} extra={:?}", e.name, an.frames, an.tracks,
                k(an.rot_const.len()), an.trans_const.len(), an.scale_const.len(), an.rot_dyn.len(), an.trans_dyn.len(), an.scale_dyn.len(),
                an.rot_dyn.iter().map(|t| t.1.len()).sum::<usize>() + an.trans_dyn.iter().map(|t| t.1.len()).sum::<usize>() + an.scale_dyn.iter().map(|t| t.1.len()).sum::<usize>(),
                an.exact, an.extra_slots);
        }
    }
    println!("{total} .anim: sin movimiento (solo constantes)={stat}, con movimiento={dynamic} (exactas={exact}, no exactas={inexact}), no parsean={fail}");
    println!("cuaterniones rot: {nq_ok}/{nq} con norma~1 (tol 1e-2); anims con movimiento y todos norma~1: {anims_all_ok}/{dynamic}");
}
