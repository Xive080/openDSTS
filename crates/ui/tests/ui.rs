//! Pruebas del crate ui con datos sintéticos: la fuente bitmap (sin ficheros) y, si existe en el sistema,
//! una fuente del equipo SOLO para pruebas (nunca va al repo ni se incluye en el motor).

use ui::*;

fn chars(s: &str) -> Vec<StyledChar> {
    parse_markup(s)
}

#[test]
fn medida_con_fuente_bitmap() {
    let f = FontSet::new();
    // px 18 -> escala 2; avance 12 por caracter
    let (w, h) = measure(&f, "ABC", 18.0);
    assert_eq!(w, 36.0);
    assert!(h > 14.0);
    assert_eq!(measure(&f, "", 18.0).0, 0.0);
    // las marcas no cuentan
    assert_eq!(measure(&f, "A{color:#ff0000}B{/}C", 18.0).0, 36.0);
    // dos lineas
    let (_, h2) = measure(&f, "A\nB", 18.0);
    assert!(h2 > h);
}

#[test]
fn ajuste_de_linea_por_palabras() {
    let f = FontSet::new();
    let t = chars("uno dos tres cuatro");
    // avance 12: 4 chars = 48 px caben "uno " + "dos" (7 chars = 84)
    let l = layout(&f, &t, 18.0, Some(90.0), Align::Left, 1.0);
    assert_eq!(l.line_widths.len(), 3, "{:?}", l.line_widths);
    assert!(l.width <= 90.0);
    // cada palabra queda entera en una sola linea: nunca una linea empieza por espacio
    let ys: Vec<f32> = l.glyphs.iter().map(|g| g.y).collect();
    assert!(ys.windows(2).all(|w| w[0] <= w[1]));
    // palabra mas larga que la caja: se parte por caracteres
    let l = layout(&f, &chars("abcdefghij"), 18.0, Some(60.0), Align::Left, 1.0);
    assert!(l.line_widths.len() >= 2);
    assert!(l.line_widths.iter().all(|&w| w <= 60.0));
    // salto explicito
    assert_eq!(layout(&f, &chars("a\nb\nc"), 18.0, None, Align::Left, 1.0).line_widths.len(), 3);
}

#[test]
fn alineacion() {
    let f = FontSet::new();
    let t = chars("ab\nabcd");
    let izq = layout(&f, &t, 18.0, Some(100.0), Align::Left, 1.0);
    let cen = layout(&f, &t, 18.0, Some(100.0), Align::Center, 1.0);
    let der = layout(&f, &t, 18.0, Some(100.0), Align::Right, 1.0);
    assert_eq!(izq.glyphs[0].x, 0.0);
    assert_eq!(cen.glyphs[0].x, (100.0 - 24.0) / 2.0);
    assert_eq!(der.glyphs[0].x, 100.0 - 24.0);
}

#[test]
fn cjk_corta_entre_caracteres_y_no_deja_cierre_al_inicio() {
    let f = FontSet::new();
    let t = chars("あいうえお。かき");
    let adv = f.advance('あ', 18.0);
    let l = layout(&f, &t, 18.0, Some(adv * 5.5), Align::Left, 1.0);
    assert!(l.line_widths.len() >= 2);
    // el primer glifo de la segunda linea nunca es el signo de cierre
    let y1 = l.glyphs.iter().map(|g| g.y).fold(0.0, f32::max);
    let primero = l.glyphs.iter().find(|g| g.y == y1).unwrap();
    assert_ne!(primero.ch, '。');
}

#[test]
fn marcas_de_color() {
    let c = chars("a{color:#ff0000}b{color:#00ff0080}c{/}d{/}e");
    assert_eq!(c.len(), 5);
    assert_eq!(c[0].color, None);
    assert_eq!(c[1].color, Some([1.0, 0.0, 0.0, 1.0]));
    let v = c[2].color.unwrap();
    assert_eq!((v[0], v[1], v[2]), (0.0, 1.0, 0.0));
    assert!((v[3] - 128.0 / 255.0).abs() < 1e-6);
    assert_eq!(c[3].color, Some([1.0, 0.0, 0.0, 1.0])); // vuelve al rojo
    assert_eq!(c[4].color, None);
    // llave escapada y marcas mal formadas se conservan como texto
    let s: String = chars("{{x} {color:zz}y {nada}").iter().map(|c| c.ch).collect();
    assert_eq!(s, "{x} {color:zz}y {nada}");
    // cierre sobrante no rompe
    assert_eq!(chars("{/}a").len(), 1);
    assert_eq!(parse_hex_color("#abc"), None);
    assert_eq!(parse_hex_color("336699"), Some([0.2, 0.4, 0.6, 1.0]));
}

#[test]
fn maquina_de_escribir() {
    let t = chars("Hola. Si");
    let tw = Typewriter { cps: 10.0, pause: 0.5 };
    assert_eq!(tw.visible(&t, 0.0), 0);
    assert_eq!(tw.visible(&t, 0.05), 0);
    assert_eq!(tw.visible(&t, 0.15), 1);
    assert_eq!(tw.visible(&t, 0.35), 3);
    // el punto es el 5o caracter (visible desde 0.5 s) y tras el hay 0.5 s de pausa
    assert_eq!(tw.visible(&t, 0.45), 4);
    assert_eq!(tw.visible(&t, 0.55), 5);
    assert_eq!(tw.visible(&t, 0.95), 5);
    assert!(tw.visible(&t, 1.05) >= 6);
    assert_eq!(tw.visible(&t, 100.0), t.len());
    // monotona
    let mut prev = 0;
    for i in 0..400 {
        let v = tw.visible(&t, i as f32 * 0.01);
        assert!(v >= prev);
        prev = v;
    }
    assert!((tw.duration(&t) - (7.0 * 0.1 + 0.5)).abs() < 1e-5);
    assert_eq!(Typewriter { cps: 0.0, pause: 1.0 }.visible(&t, 0.0), t.len());
    // las marcas no son caracteres visibles
    assert_eq!(chars("{color:#ff0000}ab{/}").len(), 2);
}

#[test]
fn tema_se_parsea() {
    let t = Theme::parse("dtheme 1\n# comentario\ncolor panel #10203040  # fin\ncolor x #fff000\nmetric radius 6.5\neffect outline\nfont /a/b c.ttf 2\nfont rel.otf\n").unwrap();
    assert_eq!(t.colors["panel"], [16.0 / 255.0, 32.0 / 255.0, 48.0 / 255.0, 64.0 / 255.0]);
    assert_eq!(t.colors["x"][0], 1.0);
    assert_eq!(t.metric("radius", 0.0), 6.5);
    assert_eq!(t.metric("nada", 3.0), 3.0);
    assert_eq!(t.effect, TextEffect::Outline);
    assert_eq!(t.fonts[0], FontRef { path: "/a/b c.ttf".into(), index: 2 });
    assert_eq!(t.fonts[1].index, 0);
    let mut t = t;
    t.resolve_fonts(std::path::Path::new("/base"));
    assert_eq!(t.fonts[1].path, std::path::PathBuf::from("/base/rel.otf"));
    // errores con linea
    assert_eq!(Theme::parse("color a #fff000\n").unwrap_err().line, 1);
    let e = Theme::parse("dtheme 1\nmetric a x\n").unwrap_err();
    assert_eq!(e.line, 2);
    assert!(Theme::parse("dtheme 2\n").is_err());
    assert!(Theme::parse("dtheme 1\nbola 1\n").is_err());
    assert!(Theme::parse("dtheme 1\ncolor a #12\n").is_err());
    assert!(Theme::parse("").is_err());
    assert_eq!(Theme::builtin().metric("ref_height", 0.0), 1080.0);
}

#[test]
fn tema_recarga_en_caliente() {
    let dir = std::env::temp_dir().join(format!("ui_tema_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("t.dtheme");
    std::fs::write(&p, "dtheme 1\nmetric radius 3\n").unwrap();
    let mut w = ThemeWatcher::new(&p);
    match w.poll() {
        ThemeReload::Loaded(t) => assert_eq!(t.metric("radius", 0.0), 3.0),
        o => panic!("{o:?}"),
    }
    assert!(matches!(w.poll(), ThemeReload::Unchanged));
    std::fs::write(&p, "dtheme 1\nmetric radius 30\n").unwrap();
    assert!(matches!(w.poll(), ThemeReload::Loaded(t) if t.metric("radius", 0.0) == 30.0));
    std::fs::write(&p, "esto no es un tema valido\n").unwrap();
    assert!(matches!(w.poll(), ThemeReload::Rejected(_)));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn anclajes_y_escala() {
    let a = Rect::new(0.0, 0.0, 1000.0, 500.0);
    assert_eq!(anchor_rect(a, Anchor::TopLeft, (100.0, 50.0), (10.0, 20.0)), Rect::new(10.0, 20.0, 100.0, 50.0));
    assert_eq!(anchor_rect(a, Anchor::BottomRight, (100.0, 50.0), (10.0, 20.0)), Rect::new(890.0, 430.0, 100.0, 50.0));
    assert_eq!(anchor_rect(a, Anchor::Center, (100.0, 50.0), (10.0, 20.0)), Rect::new(450.0, 225.0, 100.0, 50.0));
    assert_eq!(ui_scale(1080, 1080.0, 1.0), 1.0);
    assert_eq!(ui_scale(2160, 1080.0, 1.0), 2.0);
    assert_eq!(ui_scale(720, 1080.0, 1.5), 1.0);
    let mut u = Ui::new(FontSet::new(), Theme::builtin());
    u.begin_frame(1280, 720);
    assert!((u.scale() - 720.0 / 1080.0).abs() < 1e-6);
    let (w, h) = u.screen_size();
    assert!((w - 1920.0).abs() < 0.01 && (h - 1080.0).abs() < 0.01);
}

#[test]
fn primitivas_emiten_cuadrados() {
    let mut u = Ui::new(FontSet::new(), Theme::builtin());
    u.begin_frame(1920, 1080);
    u.panel(Rect::new(10.0, 10.0, 200.0, 100.0));
    assert_eq!(u.quad_count(), 1);
    // nueve cortes sin imagen cae al panel; con imagen emite 9
    u.nine_slice(Rect::new(0.0, 0.0, 100.0, 60.0), "marco", (4.0, 4.0, 4.0, 4.0), 1.0, [1.0; 4]);
    assert_eq!(u.quad_count(), 2);
    let img: Vec<u8> = (0..16 * 16).flat_map(|_| [200u8, 100, 50, 255]).collect();
    assert!(u.atlas.add_sprite("marco", 16, 16, &img).is_some());
    u.nine_slice(Rect::new(0.0, 0.0, 100.0, 60.0), "marco", (4.0, 4.0, 4.0, 4.0), 1.0, [1.0; 4]);
    assert_eq!(u.quad_count(), 11);
    // las nueve piezas cubren el rectangulo sin huecos: suma de areas
    let area: f32 = u.quads()[2..].iter().map(|q| q.rect[2] * q.rect[3]).sum();
    assert!((area - 100.0 * 60.0).abs() < 0.5, "{area}");
    // iconos de una hoja
    assert!(u.icon_grid(Rect::new(0.0, 0.0, 16.0, 16.0), "marco", 8, 8, 3, [1.0; 4]));
    assert!(!u.icon_grid(Rect::new(0.0, 0.0, 16.0, 16.0), "no_existe", 8, 8, 0, [1.0; 4]));
    assert!(!u.icon(Rect::new(0.0, 0.0, 1.0, 1.0), "marco", (10, 10, 10, 10), [1.0; 4]));
    // texto con sombra emite dos pasadas
    let st = u.text_style();
    let antes = u.quad_count();
    u.text(0.0, 0.0, "AB", &st, None);
    assert_eq!(u.quad_count() - antes, 4);
    let c = u.layer();
    assert_eq!(c.quads.len(), u.quad_count());
}

/// Fuente del equipo solo para pruebas (si no existe, las pruebas con fuente vectorial se omiten).
fn fuente_prueba() -> Option<FontSet> {
    let mut f = FontSet::new();
    let latina = ["/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf"].iter().find(|p| std::path::Path::new(p).exists())?;
    f.load(latina).ok()?;
    if std::path::Path::new("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc").exists() {
        f.load("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc").ok()?;
    }
    Some(f)
}

#[test]
fn fuente_vectorial_acentos_y_respaldo() {
    let Some(f) = fuente_prueba() else { return };
    for c in "áéíóúñÑ¿¡üÜ€«»".chars() {
        assert!(matches!(f.face_for(c), Face::Vector(_)), "sin glifo: {c}");
        assert!(f.advance(c, 24.0) > 3.0);
    }
    assert!(f.rasterize('é', 24.0).unwrap().coverage.iter().any(|&b| b > 200));
    assert!(f.rasterize(' ', 24.0).is_none());
    // el tamaño escala
    assert!(f.advance('M', 48.0) > f.advance('M', 24.0) * 1.8);
    if f.vector_count() > 1 {
        assert!(matches!(f.face_for('日'), Face::Vector(1)));
    }
    // sin glifo en ninguna fuente -> bitmap
    assert_eq!(FontSet::new().face_for('é'), Face::Bitmap);
    // cargar una ruta que no existe es un error, no un panico
    assert!(FontSet::new().load("/no/existe.ttf").is_err());
    let mut g = FontSet::new();
    assert!(g.add_bytes(vec![1, 2, 3], 0).is_err());
}

#[test]
fn atlas_cachea_y_se_recupera_al_llenarse() {
    let f = FontSet::new();
    let mut a = Atlas::new(64);
    let s1 = a.glyph(&f, 'A', 9).unwrap();
    let rev = a.revision;
    assert_eq!(a.glyph(&f, 'A', 9), Some(s1));
    assert_eq!(a.revision, rev, "el glifo cacheado no debe tocar el atlas");
    assert!(a.glyph(&f, ' ', 9).is_none());
    a.add_sprite("i", 4, 4, &[255u8; 64]).unwrap();
    // llenarlo: seguimos pudiendo pedir glifos y el icono sigue ahi
    for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789".chars() {
        let _ = a.glyph(&f, c, 9);
    }
    assert!(a.generation > 0);
    assert!(a.sprite("i").is_some());
    assert!(a.add_sprite("mal", 2, 2, &[0u8; 3]).is_none());
}

/// Captura headless: un panel con texto cambia solo los píxeles de su zona (se omite sin GPU).
#[test]
fn captura_con_panel_difiere_solo_en_su_zona() {
    use render::{Camera, Env, Extras, Renderer};
    let Ok(r) = Renderer::new() else { return };
    let (w, h) = (640u32, 360u32);
    let cam = Camera { eye: glam_v(0.0, 1.0, 5.0), target: glam_v(0.0, 0.0, 0.0), near: 0.1, far: 100.0, fov_y: 1.0, projection: Default::default(), roll: 0.0 };
    let env = Env::default();
    let base = r.render_scene_ex(&[], &env, &cam, w, h, &Extras::NONE);

    let fuentes = fuente_prueba();
    let vectorial = fuentes.is_some();
    let mut u = Ui::new(fuentes.unwrap_or_default(), Theme::builtin());
    u.begin_frame(w, h);
    // en 640x360 la escala es 1/3: el panel de 1020x300 unidades ocupa 340x100 px en (20, 20)
    let rect = Rect::new(60.0, 60.0, 1020.0, 330.0);
    u.panel(rect);
    let mut st = u.text_style();
    st.size = 48.0;
    u.text(rect.x + 30.0, rect.y + 24.0, "Canción: ¡Señor Ñandú! áéíóú {color:#ffd166}ÁÉÍÓÚ{/}", &st, Some(rect.w - 60.0));
    st.size = 36.0;
    u.text(rect.x + 30.0, rect.y + 200.0, "日本語のテキスト：こんにちは", &st, Some(rect.w - 60.0));
    let layer = u.layer();
    let con = r.render_scene_ex(&[], &env, &cam, w, h, &Extras { ui: Some(&layer), ..Extras::NONE });
    assert_eq!(base.len(), con.len());

    let s = u.scale();
    let (x0, y0, x1, y1) = ((rect.x * s).floor() as u32 - 1, (rect.y * s).floor() as u32 - 1, ((rect.x + rect.w) * s).ceil() as u32 + 1, ((rect.y + rect.h) * s).ceil() as u32 + 1);
    let (mut dentro, mut fuera) = (0, 0);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            if base[i..i + 4] != con[i..i + 4] {
                if (x0..x1).contains(&x) && (y0..y1).contains(&y) { dentro += 1 } else { fuera += 1 }
            }
        }
    }
    assert_eq!(fuera, 0, "pixeles cambiados fuera del panel");
    assert!(dentro > 2000, "el panel casi no cambia: {dentro}");
    if let Ok(dir) = std::env::var("UI_CAPTURE_DIR") {
        let p = std::path::Path::new(&dir).join(if vectorial { "ui_vectorial.png" } else { "ui_bitmap.png" });
        std::fs::write(p, render::png::encode_png(w, h, &con)).unwrap();
    }
}

fn glam_v(x: f32, y: f32, z: f32) -> glam::Vec3 {
    glam::Vec3::new(x, y, z)
}
