use gltf::{obj, Animation, Channel, ChannelPath, Interpolation, Node, Scene, Skin, Trs};
use gltf::math::IDENTITY;

fn node(parent: Option<usize>, children: Vec<usize>, t: [f32; 3]) -> Node {
    let trs = Trs { t, r: [0.0, 0.0, 0.0, 1.0], s: [1.0; 3] };
    Node { name: String::new(), parent, children, mesh: None, skin: None, trs: Some(trs), local: gltf::math::from_trs(t, trs.r, trs.s), world: IDENTITY, extras: None }
}

#[test]
fn anim_y_paleta() {
    let nodes = vec![node(None, vec![1], [0.0; 3]), node(Some(0), vec![], [0.0, 1.0, 0.0])];
    let mut ibm = IDENTITY;
    ibm[3][1] = -1.0;
    let skin = Skin { name: String::new(), joints: vec![0, 1], inverse_bind: vec![IDENTITY, ibm], skeleton: None };
    let anim = Animation {
        name: "a".into(),
        duration: 1.0,
        channels: vec![Channel { node: 0, path: ChannelPath::Translation, interpolation: Interpolation::Linear, times: vec![0.0, 1.0], values: vec![[0.0; 4], [2.0, 0.0, 0.0, 0.0]] }],
    };
    let sc = Scene { nodes, roots: vec![0], skins: vec![skin.clone()], animations: vec![anim.clone()], ..Default::default() };
    // Reposo: paleta = identidad.
    let w = sc.pose_world(None, 0.0);
    let pal = sc.skin_palette(&skin, &w, None);
    assert!((pal[1][3][1]).abs() < 1e-6 && pal[1][3][0].abs() < 1e-6);
    // t=0.5: todo se traslada 1 en X.
    let w = sc.pose_world(Some(&anim), 0.5);
    let pal = sc.skin_palette(&skin, &w, None);
    assert!((pal[0][3][0] - 1.0).abs() < 1e-5 && (pal[1][3][0] - 1.0).abs() < 1e-5);
    assert!((anim.wrap_time(1.25) - 0.25).abs() < 1e-6);
}

#[test]
fn rotacion_slerp() {
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let c = Channel { node: 0, path: ChannelPath::Rotation, interpolation: Interpolation::Linear, times: vec![0.0, 1.0], values: vec![[0.0, 0.0, 0.0, 1.0], [0.0, h, 0.0, h]] };
    let q = c.sample(0.5).unwrap();
    let a = (std::f32::consts::FRAC_PI_8).sin();
    assert!((q[1] - a).abs() < 1e-5);
}

#[test]
fn obj_poligono_y_mtl() {
    let src = "mtllib x.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl rojo\nf 1/1 2/2 3/3 4/4\n";
    let mtl = "newmtl rojo\nKd 1 0 0\nNs 100\n";
    let s = obj::parse_obj(src, Some(mtl)).unwrap();
    let p = &s.meshes[0].primitives[0];
    assert_eq!(p.indices.len(), 6);
    assert_eq!(p.positions.len(), 4);
    assert_eq!(p.normals[0], [0.0, 0.0, 1.0]);
    assert_eq!(s.materials[p.material.unwrap()].base_color_factor[0], 1.0);
    assert!(obj::parse_obj("f 1 2 3\n", None).is_err());
}
