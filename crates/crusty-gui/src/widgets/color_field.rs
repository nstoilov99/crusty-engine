use super::color_picker::{format_hex, parse_hex};
use super::{ColorPicker, ColorPickerOutput, EyedropperState, MIXED, TextEdit};
use crate::context::Ui;
use crate::math::Color;
use crate::paint::TextureId;

/// A swatch that opens the picker, and the colour as hex digits that can be typed.
///
/// ```ignore
/// let out = ColorField::new("tint", &mut tint).alpha(false).show(ui);
/// ```
///
/// For a script the swatch is the field itself, and the digits beside it are `code`.
pub struct ColorField<'a> {
    id_source: &'a str,
    title: &'a str,
    color: &'a mut Color,
    alpha: bool,
    mixed: [bool; 4],
    swatches: Option<&'a mut Vec<Color>>,
    eyedropper: Option<&'a mut EyedropperState>,
    eyedropper_icon: Option<TextureId>,
}

impl ColorField<'_> {
    /// The room of the swatch, and between it and the digits.
    pub const SWATCH: (f32, f32) = (SWATCH_W, GAP);
}

/// The digits that the field has for a colour: `#2666FF`.
pub fn hex_of(color: Color, alpha: bool) -> String {
    format_hex(color.to_srgb_u8(), alpha)
}

const SWATCH_W: f32 = 28.0;
const GAP: f32 = 4.0;
/// With less than this for the digits, the swatch has all the room.
const LEAST_CODE: f32 = 58.0;

impl<'a> ColorField<'a> {
    pub fn new(id_source: &'a str, color: &'a mut Color) -> Self {
        Self {
            id_source,
            title: "",
            color,
            alpha: true,
            mixed: [false; 4],
            swatches: None,
            eyedropper: None,
            eyedropper_icon: None,
        }
    }

    /// See [`ColorPicker::title`].
    pub fn title(mut self, title: &'a str) -> Self {
        self.title = title;
        self
    }

    /// See [`ColorPicker::alpha`].
    pub fn alpha(mut self, alpha: bool) -> Self {
        self.alpha = alpha;
        self
    }

    /// See [`ColorPicker::mixed`].
    pub fn mixed(mut self, mixed: [bool; 4]) -> Self {
        self.mixed = mixed;
        self
    }

    /// See [`ColorPicker::swatches`].
    pub fn swatches(mut self, swatches: &'a mut Vec<Color>) -> Self {
        self.swatches = Some(swatches);
        self
    }

    /// See [`ColorPicker::eyedropper`].
    pub fn eyedropper(mut self, state: &'a mut EyedropperState, icon: Option<TextureId>) -> Self {
        self.eyedropper = Some(state);
        self.eyedropper_icon = icon;
        self
    }

    /// In a row, with all the width that is left.
    pub fn show(self, ui: &mut Ui) -> ColorPickerOutput {
        let room = ui.available_size().x;
        let height = ui.style().metrics.control_height;
        let code_w = room - SWATCH_W - GAP;
        let has_code = code_w >= LEAST_CODE;
        let mut out = ui.horizontal(|ui| {
            ui.set_spacing(GAP);
            let mut picker = ColorPicker::new(self.id_source, &mut *self.color)
                .title(self.title)
                .alpha(self.alpha)
                .mixed(self.mixed)
                .height(height)
                .width(if has_code { SWATCH_W } else { room });
            if let Some(swatches) = self.swatches {
                picker = picker.swatches(swatches);
            }
            if let Some(state) = self.eyedropper {
                picker = picker.eyedropper(state);
            }
            if let Some(icon) = self.eyedropper_icon {
                picker = picker.eyedropper_icon(icon);
            }
            let mut out = picker.show_full(ui);
            if has_code {
                let is_mixed = self.mixed.iter().any(|mixed| *mixed);
                typed(ui, self.color, self.alpha, is_mixed, code_w, &mut out);
            }
            out
        });
        out.response.rect.max.x = out.response.rect.min.x + room;
        out
    }
}

fn typed(
    ui: &mut Ui,
    color: &mut Color,
    alpha: bool,
    is_mixed: bool,
    width: f32,
    out: &mut ColorPickerOutput,
) {
    let now = match is_mixed {
        true => String::new(),
        false => format_hex(color.to_srgb_u8(), alpha),
    };
    // What is typed is kept until Enter, or until the field is left.
    let kept = out.response.id.with("typed");
    let typed = ui.ctx_mut().memory.data_remove::<String>(kept);
    let mut text = typed.clone().unwrap_or_else(|| now.clone());
    ui.name_next("code");
    let hint = if is_mixed { MIXED } else { "" };
    let field = TextEdit::new(&mut text)
        .width(width)
        .hint(hint)
        .show_full(ui);
    let is_left = typed.is_some() && !field.focused && !field.cancelled;
    if (field.submitted || is_left)
        && text != now
        && let Some(set) = parse_hex(&text, alpha, color.a)
    {
        *color = set;
        out.edited[..3].fill(true);
        // Six digits say nothing of the alpha.
        out.edited[3] |= text.trim().trim_start_matches('#').len() == 8;
    }
    if field.focused && !field.submitted {
        ui.ctx_mut().memory.data_insert(kept, text);
    }
}
