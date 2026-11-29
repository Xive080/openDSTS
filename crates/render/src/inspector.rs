//! Inspector de depuración: compone con [`Overlay`] un panel de estadísticas (fps, ms por pasada, recuentos,
//! cámara, jugador y ajustes de calidad). Es agnóstico de juego: la aplicación rellena [`InspectorData`] y llama a
//! [`draw_inspector`]; el panel no tiene estado propio (mostrar/ocultar es decisión de quien lo llama).

use crate::lighting::*;
use crate::overlay::{Overlay, ADVANCE, LINE_HEIGHT};

/// Datos del fotograma que muestra el panel.
#[derive(Clone, Debug, Default)]
pub struct InspectorData {
    pub fps: f32,
    /// Tiempo de GPU total y por pasada (sombras, escena, AO, post), en ms; `None` si no se mide.
    pub gpu_ms: Option<f32>,
    pub pass_ms: [f32; 4],
    pub instances: usize,
    pub lights: usize,
    pub triangles: u64,
    pub cam_pos: [f32; 3],
    /// Rumbo de la cámara (rad).
    pub cam_yaw: f32,
    pub player_pos: Option<[f32; 3]>,
    pub player_yaw: Option<f32>,
    /// Máscara de calidad (`Q_*`).
    pub quality: u32,
}

/// Nombres de los bits de calidad activos en `q`, en orden de bit.
pub fn quality_names(q: u32) -> Vec<&'static str> {
    const T: [(u32, &str); 16] = [
        (Q_AO, "AO"), (Q_IBL, "IBL"), (Q_SOFT, "SOFT"), (Q_GRADE, "GRADE"), (Q_PBR, "PBR"), (Q_PCSS, "PCSS"), (Q_GTAO, "GTAO"), (Q_FOLIAGE, "FOLIAGE"),
        (Q_WATER, "WATER"), (Q_FOG, "FOG"), (Q_POST, "POST"), (Q_CONTACT, "CONTACT"), (Q_AGX, "AGX"), (Q_MATTE, "MATTE"), (Q_SSR, "SSR"), (Q_TAA, "TAA"),
    ];
    T.iter().filter(|(b, _)| q & b != 0).map(|(_, n)| *n).collect()
}

/// Líneas de texto del panel (útil para pruebas).
pub fn inspector_lines(d: &InspectorData) -> Vec<String> {
    let mut v = vec![format!("{:.0} FPS  {:.2} ms", d.fps, if d.fps > 0.0 { 1000.0 / d.fps } else { 0.0 })];
    match d.gpu_ms {
        Some(g) => v.push(format!("GPU {:.2} ms", g)),
        None => v.push("GPU n/d".into()),
    }
    let p = d.pass_ms;
    v.push(format!("sombras {:.2}  escena {:.2}", p[0], p[1]));
    v.push(format!("AO {:.2}  post {:.2}", p[2], p[3]));
    v.push(format!("inst {}  luces {}", d.instances, d.lights));
    v.push(format!("tris {}", d.triangles));
    v.push(format!("cam {:.1} {:.1} {:.1}", d.cam_pos[0], d.cam_pos[1], d.cam_pos[2]));
    v.push(format!("cam yaw {:.1}", d.cam_yaw.to_degrees()));
    if let Some(p) = d.player_pos {
        v.push(format!("jug {:.1} {:.1} {:.1}", p[0], p[1], p[2]));
    }
    if let Some(y) = d.player_yaw {
        v.push(format!("jug yaw {:.1}", y.to_degrees()));
    }
    v.push(format!("Q {:#x}", d.quality));
    // los nombres de calidad se parten en lineas de ~26 columnas
    let mut linea = String::new();
    for n in quality_names(d.quality) {
        if !linea.is_empty() && linea.len() + 1 + n.len() > 26 {
            v.push(std::mem::take(&mut linea));
        }
        if !linea.is_empty() {
            linea.push(' ');
        }
        linea.push_str(n);
    }
    if !linea.is_empty() {
        v.push(linea);
    }
    v
}

/// Dibuja el panel con su esquina superior izquierda en (`x`, `y`) con la escala actual de `ov`.
/// Devuelve el rectángulo ocupado `(x, y, ancho, alto)` en píxeles.
pub fn draw_inspector(ov: &mut Overlay, x: f32, y: f32, d: &InspectorData) -> (f32, f32, f32, f32) {
    let text = inspector_lines(d).join("\n");
    let pad = 4.0 * ov.scale.max(1) as f32;
    let (w, h) = (ov.text_width(&text) as f32 + 2.0 * pad, ov.text_height(&text) as f32 + 2.0 * pad);
    ov.draw_rect(x, y, w, h, [0.02, 0.02, 0.05, 0.78]);
    ov.draw_text(x + pad, y + pad, [0.95, 0.97, 1.0, 1.0], &text);
    debug_assert!(ADVANCE > 0 && LINE_HEIGHT > 0);
    (x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nombres_de_calidad_en_orden() {
        assert_eq!(quality_names(Q_AO | Q_TAA | Q_SSR), vec!["AO", "SSR", "TAA"]);
        assert!(quality_names(0).is_empty());
    }
    #[test]
    fn el_panel_incluye_todo_y_devuelve_su_caja() {
        let d = InspectorData { fps: 60.0, gpu_ms: Some(9.5), instances: 12, lights: 3, triangles: 4567, player_pos: Some([1.0, 2.0, 3.0]), player_yaw: Some(1.0), quality: Q_AO | Q_PBR, ..Default::default() };
        let l = inspector_lines(&d).join("\n");
        for s in ["60 FPS", "GPU 9.50", "inst 12", "luces 3", "tris 4567", "jug 1.0 2.0 3.0", "jug yaw 57.3", "AO PBR"] {
            assert!(l.contains(s), "falta {s:?} en\n{l}");
        }
        let mut ov = Overlay::new();
        let (x, y, w, h) = draw_inspector(&mut ov, 8.0, 8.0, &d);
        assert_eq!((x, y), (8.0, 8.0));
        assert!(w > 100.0 && h > 60.0);
        assert!(!ov.is_empty());
    }
}
