//! Puente glTF -> `anim`: esqueleto desde una piel y clips (Step/Linear/CubicSpline) por nombre de animación.
use crate::{ChannelPath, Interpolation, Scene};
use anim::{AnimError, Clip, Interp, JointTrack, Pose, Skeleton, Track};

/// Esqueleto de la piel `skin`: una junta por nodo de `skin.joints` (mismo orden); el padre es el ancestro
/// más cercano que también sea junta. El reposo sale del TRS del nodo (identidad si usaba `matrix`).
pub fn skeleton_from_skin(scene: &Scene, skin: usize) -> Result<Skeleton, AnimError> {
    let sk = scene.skins.get(skin).ok_or_else(|| AnimError::new(format!("piel {skin} inexistente")))?;
    let mut names = vec![];
    let mut parents = vec![];
    let mut rest = vec![];
    for (i, &n) in sk.joints.iter().enumerate() {
        let node = scene.nodes.get(n).ok_or_else(|| AnimError::new(format!("junta {i} apunta a un nodo inexistente")))?;
        let mut name = if node.name.is_empty() { format!("joint{i}") } else { node.name.clone() };
        if names.contains(&name) {
            name = format!("{name}#{i}");
        }
        names.push(name);
        let mut p = node.parent;
        let mut hops = 0;
        let mut parent = None;
        while let Some(a) = p {
            if let Some(j) = sk.joints.iter().position(|&x| x == a) {
                parent = Some(j);
                break;
            }
            p = scene.nodes.get(a).and_then(|x| x.parent);
            hops += 1;
            if hops > scene.nodes.len() {
                break;
            }
        }
        parents.push(parent);
        rest.push(node.trs.map_or(Pose::IDENTITY, |t| Pose { quat: t.r, trans: t.t, scale: t.s }));
    }
    Skeleton::new(names, parents, rest)
}

/// Convierte cada animación del glTF en un `Clip` para el esqueleto de la piel `skin`. Los canales que apuntan a
/// nodos fuera de la piel se ignoran. Un canal sin claves o con tiempos inválidos es un error.
pub fn clips_from_scene(scene: &Scene, skin: usize) -> Result<Vec<Clip>, AnimError> {
    let sk = scene.skins.get(skin).ok_or_else(|| AnimError::new(format!("piel {skin} inexistente")))?;
    let mut out = vec![];
    for (ai, a) in scene.animations.iter().enumerate() {
        let mut tracks: Vec<JointTrack> = vec![];
        for c in &a.channels {
            let Some(j) = sk.joints.iter().position(|&n| n == c.node) else { continue };
            let interp = match c.interpolation {
                Interpolation::Linear => Interp::Linear,
                Interpolation::Step => Interp::Step,
                Interpolation::CubicSpline => Interp::Cubic,
            };
            let ctx = |e: AnimError| AnimError::new(format!("animación {ai} ('{}'): {e}", a.name));
            let at = match tracks.iter().position(|t| t.joint == j) {
                Some(i) => i,
                None => {
                    tracks.push(JointTrack { joint: j, ..Default::default() });
                    tracks.len() - 1
                }
            };
            match c.path {
                ChannelPath::Rotation => tracks[at].rot = Some(Track::<4>::new(interp, c.times.clone(), c.values.clone()).map_err(ctx)?),
                ChannelPath::Translation => tracks[at].trans = Some(Track::<3>::new(interp, c.times.clone(), c.values.iter().map(|v| [v[0], v[1], v[2]]).collect()).map_err(ctx)?),
                ChannelPath::Scale => tracks[at].scale = Some(Track::<3>::new(interp, c.times.clone(), c.values.iter().map(|v| [v[0], v[1], v[2]]).collect()).map_err(ctx)?),
            }
        }
        let name = if a.name.is_empty() { format!("anim{ai}") } else { a.name.clone() };
        out.push(Clip::new(&name, tracks));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{math, Animation, Channel, Node, Skin, Trs};

    fn escena() -> Scene {
        let id = [0.0, 0.0, 0.0, 1.0];
        let node = |name: &str, parent: Option<usize>, t: [f32; 3]| {
            let local = math::from_trs(t, id, [1.0; 3]);
            Node { name: name.into(), parent, children: vec![], mesh: None, skin: None, trs: Some(Trs { t, r: id, s: [1.0; 3] }), local, world: local, extras: None }
        };
        let mut s = Scene::default();
        // hips(0) -> extra(1, no es junta) -> hand(2); suelto(3) fuera de la piel
        s.nodes = vec![node("hips", None, [0.0; 3]), node("extra", Some(0), [0.0, 1.0, 0.0]), node("hand", Some(1), [0.0, 1.0, 0.0]), node("suelto", None, [0.0; 3])];
        s.skins.push(Skin { name: "p".into(), joints: vec![0, 2], inverse_bind: vec![math::IDENTITY; 2], skeleton: Some(0) });
        let ch = |node, interp, times: Vec<f32>, values: Vec<[f32; 4]>| Channel { node, path: ChannelPath::Translation, interpolation: interp, times, values };
        s.animations.push(Animation {
            name: "sube".into(),
            duration: 1.0,
            channels: vec![
                ch(2, Interpolation::Linear, vec![0.0, 1.0], vec![[0.0; 4], [0.0, 2.0, 0.0, 0.0]]),
                ch(3, Interpolation::Linear, vec![0.0], vec![[9.0; 4]]),
            ],
        });
        s.animations.push(Animation {
            name: "cubica".into(),
            duration: 1.0,
            channels: vec![ch(0, Interpolation::CubicSpline, vec![0.0, 1.0], vec![[0.0; 4], [0.0; 4], [0.0; 4], [0.0; 4], [1.0, 0.0, 0.0, 0.0], [0.0; 4]])],
        });
        s
    }

    #[test]
    fn esqueleto_salta_nodos_intermedios() {
        let sk = skeleton_from_skin(&escena(), 0).unwrap();
        assert_eq!(sk.names, vec!["hips", "hand"]);
        assert_eq!(sk.parents, vec![None, Some(0)]);
        assert_eq!(sk.rest[1].trans, [0.0, 1.0, 0.0]);
        assert!(skeleton_from_skin(&escena(), 5).is_err());
    }

    #[test]
    fn clips_ignoran_nodos_ajenos_y_conservan_cubica() {
        let s = escena();
        let clips = clips_from_scene(&s, 0).unwrap();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].tracks.len(), 1);
        assert_eq!(clips[0].tracks[0].joint, 1);
        let sk = skeleton_from_skin(&s, 0).unwrap();
        assert!((clips[0].sample(0.5, &sk.rest)[1].trans[1] - 1.0).abs() < 1e-6);
        assert_eq!(clips[1].tracks[0].trans.as_ref().unwrap().interp, Interp::Cubic);
        assert!((clips[1].sample(0.5, &sk.rest)[0].trans[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn clip_con_tiempos_malos_da_error() {
        let mut s = escena();
        s.animations[0].channels[0].times = vec![1.0, 0.0];
        let e = clips_from_scene(&s, 0).unwrap_err().to_string();
        assert!(e.contains("sube"), "{e}");
    }
}
