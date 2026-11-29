//! Proyeccion de la camara (sin GPU): la perspectiva sigue igual que antes y la ortografica
//! mapea el volumen visible al cubo de recorte con tamano constante respecto a la distancia.
use glam::{Mat4, Vec3, Vec4};
use render::{Camera, Projection};

fn cam(projection: Projection) -> Camera {
    Camera { eye: Vec3::new(0.0, 0.0, 10.0), target: Vec3::ZERO, near: 1.0, far: 50.0, fov_y: 1.0, projection, roll: 0.0 }
}
fn ndc(m: &Mat4, p: Vec3) -> Vec3 {
    let c = *m * Vec4::new(p.x, p.y, p.z, 1.0);
    Vec3::new(c.x, c.y, c.z) / c.w
}

#[test]
fn perspectiva_por_defecto_identica_a_la_historica() {
    assert_eq!(Projection::default(), Projection::Perspective);
    let c = cam(Projection::default());
    let esperado = Mat4::perspective_rh(1.0, 1.5, 1.0, 50.0) * Mat4::look_at_rh(c.eye, c.target, Vec3::Y);
    assert_eq!(c.view_proj(1.5), esperado);
}

#[test]
fn ortografica_mapea_bordes_y_no_depende_de_la_distancia() {
    let c = cam(Projection::Orthographic { height: 4.0 });
    let m = c.view_proj(2.0);
    // alto 4 => y en [-2,2]; ancho 8 => x en [-4,4]
    let a = ndc(&m, Vec3::new(4.0, 2.0, 0.0));
    assert!((a.x - 1.0).abs() < 1e-5 && (a.y - 1.0).abs() < 1e-5);
    // mismo x,y a otra profundidad: mismo punto en pantalla
    let b = ndc(&m, Vec3::new(1.0, 1.0, -20.0));
    let d = ndc(&m, Vec3::new(1.0, 1.0, 5.0));
    assert!((b.x - d.x).abs() < 1e-5 && (b.y - d.y).abs() < 1e-5);
    // z en [0,1] entre near y far
    assert!(ndc(&m, Vec3::new(0.0, 0.0, 8.0)).z > 0.0 && ndc(&m, Vec3::new(0.0, 0.0, -30.0)).z < 1.0);
    assert!(c.is_ortho());
}

#[test]
fn fov_equivalente_ortografica() {
    let c = cam(Projection::Orthographic { height: 2.0 * 10.0 * (0.5f32).tan() });
    assert!((c.equivalent_fov_y() - 1.0).abs() < 1e-5);
}

#[test]
fn roll_gira_la_vista_sin_mover_el_ojo() {
    let mut c = cam(Projection::Perspective);
    let p = Vec3::new(1.0, 0.0, 0.0);
    let a = ndc(&c.view_proj(1.0), p);
    c.roll = std::f32::consts::FRAC_PI_2;
    let b = ndc(&c.view_proj(1.0), p);
    assert!(a.x > 0.0 && a.y.abs() < 1e-5);
    assert!(b.x.abs() < 1e-5 && b.y.abs() > 0.0);
}
