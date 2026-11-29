//! Caja de diálogo: nombre del hablante, texto con máquina de escribir, indicador de «continuar» y retrato
//! opcional.
//!
//! La lógica (`open`, `update`) no dibuja nada y se prueba sin GPU: confirmar a mitad de texto lo revela todo
//! (acelera) y confirmar con el texto completo lo cierra ([`DialogEvent::Finished`]). El retrato es el nombre de
//! una imagen del atlas (`Ui::atlas.add_sprite`): el juego decide qué id usa cada hablante. Con `advance = false`
//! (el texto de una pregunta) el texto se acelera pero nunca se cierra solo: lo cierra quien lo abrió.
use crate::draw::{Anchor, Rect, Ui};
use crate::text::{parse_markup, StyledChar, Typewriter};
use input::UiAction;

/// Qué pasó en una llamada a [`DialogBox::update`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogEvent {
    None,
    /// El jugador confirmó con el texto a medias: se mostró todo de golpe.
    Accelerated,
    /// El jugador confirmó con el texto completo: el diálogo se cerró.
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Hidden,
    Typing,
    Waiting,
}

/// Caja de diálogo.
#[derive(Clone, Debug)]
pub struct DialogBox {
    pub speaker: String,
    pub text: String,
    /// Nombre de imagen del atlas para el retrato (`None` = sin retrato).
    pub portrait: Option<String>,
    pub typewriter: Typewriter,
    /// Si `false`, confirmar con el texto completo no cierra (preguntas).
    pub advance: bool,
    chars: Vec<StyledChar>,
    elapsed: f32,
    blink: f32,
    state: State,
}

impl Default for DialogBox {
    fn default() -> Self {
        DialogBox { speaker: String::new(), text: String::new(), portrait: None, typewriter: Typewriter::default(), advance: true, chars: Vec::new(), elapsed: 0.0, blink: 0.0, state: State::Hidden }
    }
}

impl DialogBox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Abre un diálogo nuevo (el texto admite las marcas de [`parse_markup`]).
    pub fn open(&mut self, speaker: &str, text: &str, portrait: Option<&str>) {
        self.speaker = speaker.to_string();
        self.text = text.to_string();
        self.portrait = portrait.map(str::to_string);
        self.chars = parse_markup(text);
        self.elapsed = 0.0;
        self.blink = 0.0;
        self.advance = true;
        self.state = if self.chars.is_empty() { State::Waiting } else { State::Typing };
    }
    /// Cierra y oculta la caja.
    pub fn close(&mut self) {
        self.state = State::Hidden;
    }
    pub fn is_open(&self) -> bool {
        self.state != State::Hidden
    }
    /// ¿Se mostró ya todo el texto (esperando a «continuar»)?
    pub fn is_complete(&self) -> bool {
        self.state == State::Waiting
    }
    /// Caracteres visibles ahora.
    pub fn visible(&self) -> usize {
        match self.state {
            State::Hidden => 0,
            State::Waiting => self.chars.len(),
            State::Typing => self.typewriter.visible(&self.chars, self.elapsed),
        }
    }
    /// Segundos de máquina de escribir transcurridos.
    pub fn elapsed(&self) -> f32 {
        self.elapsed
    }

    /// Avanza `dt` segundos con las acciones de este fotograma.
    pub fn update(&mut self, dt: f32, actions: &[UiAction]) -> DialogEvent {
        if self.state == State::Hidden {
            return DialogEvent::None;
        }
        let confirm = actions.contains(&UiAction::Confirm);
        self.blink += dt;
        if self.state == State::Typing {
            self.elapsed += dt.max(0.0);
            if self.visible() >= self.chars.len() {
                self.state = State::Waiting;
            }
            if confirm {
                if self.state == State::Typing {
                    self.state = State::Waiting;
                    return DialogEvent::Accelerated;
                }
                // El texto terminó en este mismo fotograma: esta pulsación no cuenta para cerrar.
            }
            return DialogEvent::None;
        }
        if confirm && self.advance {
            self.state = State::Hidden;
            return DialogEvent::Finished;
        }
        DialogEvent::None
    }

    /// Rectángulo de la caja en unidades de interfaz (anclada abajo, centrada).
    pub fn rect(ui: &Ui) -> Rect {
        let (sw, _) = ui.screen_size();
        ui.anchor(Anchor::Bottom, ((sw - 160.0).clamp(300.0, 1500.0), 260.0), (0.0, 40.0))
    }

    /// Dibuja la caja (no hace nada si está oculta).
    pub fn draw(&self, ui: &mut Ui) {
        if self.state == State::Hidden {
            return;
        }
        let r = Self::rect(ui);
        let pad = ui.theme.metric("padding", 12.0) * 2.0;
        let accent = ui.theme.color("accent", [1.0, 0.82, 0.4, 1.0]);
        ui.panel(r);
        let mut style = ui.text_style();
        style.size *= 1.25;
        // Retrato: a la izquierda, dentro de la caja, si existe en el atlas.
        let mut text_x = r.x + pad;
        if let Some(p) = self.portrait.as_deref().filter(|p| ui.atlas.sprite(p).is_some()) {
            let side = r.h - pad * 2.0;
            let pr = Rect::new(r.x + pad, r.y + pad, side, side);
            ui.rounded_rect(pr.inset(-3.0), 8.0, [0.0, 0.0, 0.0, 0.35], 2.0, accent);
            ui.image(pr, p, [1.0; 4]);
            text_x += side + pad;
        }
        // Placa con el nombre sobre el borde superior.
        if !self.speaker.is_empty() {
            let mut ns = style;
            ns.color = accent;
            let (w, h) = ui.measure_text(&self.speaker, &ns, None);
            let plate = Rect::new(r.x + pad, r.y - h - pad * 0.5, w + pad * 2.0, h + pad);
            ui.panel(plate);
            ui.text(plate.x + pad, plate.y + pad * 0.5, &self.speaker, &ns, None);
        }
        let max_w = r.x + r.w - pad - text_x;
        let (_, _) = ui.text_typewriter(text_x, r.y + pad, &self.text, &style, Some(max_w), &self.typewriter, self.elapsed);
        // Indicador de «continuar»: triángulo hacia abajo que parpadea, hecho de franjas.
        if self.state == State::Waiting && self.advance && (self.blink * 2.0).fract() < 0.65 {
            let (cx, by) = (r.x + r.w - pad - 14.0, r.y + r.h - pad);
            for i in 0..5 {
                let w = 28.0 - i as f32 * 6.0;
                ui.fill_rect(Rect::new(cx - w / 2.0, by - 20.0 + i as f32 * 4.0, w, 4.0), accent);
            }
        }
    }
}
