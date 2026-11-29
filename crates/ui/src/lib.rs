//! Crate `ui`: base de texto y dibujo de interfaz del motor (agnóstica de juego).
//!
//! Capas, de abajo arriba:
//! - [`font`]: [`FontSet`] carga fuentes vectoriales (`.ttf`/`.otf`/`.ttc`) desde una ruta que da el juego en
//!   tiempo de ejecución (el motor no incluye ninguna) y cae a la fuente bitmap 5x7 de `render::overlay`.
//! - [`atlas`]: atlas RGBA dinámico con caché de glifos e imágenes con nombre.
//! - [`text`]: marcas en línea, medida, ajuste de línea, alineación y máquina de escribir (funciones puras).
//! - [`theme`]: tema en fichero de texto recargable (`dtheme 1`) con [`ThemeWatcher`].
//! - [`draw`]: [`Ui`] con rectángulos redondeados, nueve cortes, iconos, anclajes y escala por resolución;
//!   produce una [`render::UiLayer`] que se pasa a `Extras::ui` (pasada tras el postproceso, antes del
//!   inspector).
//!
//!
//! Widgets sobre esa base (ver cada módulo):
//! - [`dialog`]: caja de diálogo con hablante, máquina de escribir, «continuar» y retrato.
//! - [`menu`]: lista navegable con cursor, scroll y elementos deshabilitados (acciones de `input::UiAction`).
//! - [`screens`]: pila de pantallas con el trait `Screen` y pantallas genéricas (menús, inventario, ranuras).
//! - [`hud`]: barras, etiquetas y contadores ligados a `state`, y notificaciones.
//! - [`host`]: `UiHost`, el `events::EventHost` que muestra `say`/`choice` con los widgets anteriores.
//!
//! Dependencia externa: `ab_glyph` (Apache-2.0), ver `Cargo.toml`.

pub mod atlas;
pub mod dialog;
pub mod draw;
pub mod font;
pub mod hud;
pub mod host;
pub mod menu;
pub mod screens;
pub mod text;
pub mod tr;
pub mod theme;

pub use atlas::{Atlas, GlyphSlot, Sprite};
pub use draw::{anchor_rect, ui_scale, Anchor, Rect, TextStyle, Ui};
pub use font::{Face, FontError, FontSet, GlyphBitmap, LineMetrics};
pub use text::{layout, measure, parse_hex_color, parse_markup, Align, Placed, StyledChar, TextLayout, Typewriter};
pub use theme::{FontRef, TextEffect, Theme, ThemeError, ThemeReload, ThemeWatcher, DEFAULT_THEME};
pub use dialog::{DialogBox, DialogEvent};
pub use hud::{BarMax, Hud, HudElement, HudKind};
pub use host::{GameCommands, UiHost, UiHostHandle};
pub use menu::{Menu, MenuEvent, MenuItem};
pub use tr::{tr_or, Tr, UiText};
pub use screens::{main_menu_tr, pause_menu_tr};
pub use screens::{main_menu, pause_menu, GameCtx, InventoryScreen, MenuScreen, SaveEnv, Screen, ScreenStack, SlotMode, SlotsScreen, Transition};
