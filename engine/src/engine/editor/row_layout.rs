//! What the row of a field consists of, whatever is in it: the sizes, the label at its
//! start and the button at its end. They are those of `FormRow` in crusty-gui, which the
//! settings and the dialogs use, so that the rows of all panels line up.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::widgets::{Button, Tooltip};
use schema::Value;

use super::theme::Palette;

/// Of a field: `Metrics::control_height`.
pub(super) const FIELD_H: f32 = 24.0;
/// Of the column at the end, for the arrow back or the button that takes something out.
pub(super) const END_W: f32 = 24.0;
pub(super) const GAP: f32 = 4.0;
/// Of the line that a label has above its field, where the column is too narrow for that.
pub(super) const LABEL_ABOVE_H: f32 = 20.0;
/// Between the edges of a panel and what is in it.
pub(super) const MARGIN: f32 = 8.0;

/// How wide the column of the labels is in rows of this width.
pub(super) use crusty_gui::widgets::label_width;

/// What the button at the end of a row does with the whole of it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum End<'a> {
    /// With what it goes back to.
    Reset(&'a Value),
    /// To what the prefab has, which can be nothing.
    Prefab {
        value: Option<&'a Value>,
        /// The value is that one already, and does not follow it.
        is_same: bool,
        /// Several are shown, and all their prefabs have this value.
        is_one: bool,
    },
    Remove,
}

impl End<'_> {
    /// What a script calls the button.
    pub fn name(self) -> &'static str {
        match self {
            Self::Reset(_) | Self::Prefab { .. } => "reset",
            Self::Remove => "remove",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Reset(_) | Self::Prefab { .. } => "undo",
            Self::Remove => "delete",
        }
    }

    /// The button, at the end of `line`. Returns whether it was clicked. `row` is the id of
    /// the row: a key that is held must not go on in the next one when this one is gone.
    pub fn show(
        self,
        ui: &mut Ui,
        row: Id,
        line: Rect,
        icons: &HashMap<String, TextureId>,
    ) -> bool {
        // Where `FormRow` has it.
        let at = Pos2::new(line.max.x - END_W + 4.0, line.min.y + 2.0);
        let rect = Rect::from_min_size(at, Vec2::splat(FIELD_H - 4.0));
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let id = row.with("end");
        let palette = ui.style().palette;
        let is_pointed = ui.contains_pointer(rect);
        let tint = match self {
            Self::Prefab { .. } => palette.accent_active,
            Self::Remove if is_pointed => Palette::invariant_status().error,
            _ if is_pointed => palette.text,
            _ => palette.text_secondary,
        };
        let button = Button::new("")
            .icon(icons.get(self.icon()).copied())
            .ghost()
            .icon_tint(tint)
            .tooltip(self.tip())
            // It goes with the click, and Ctrl+Z must still undo.
            .takes_focus(false)
            .at(rect);
        let (clicked, _) = ui.run_at(line, Direction::LeftToRight, id, options, |ui| {
            ui.name_next(self.name());
            button.show(ui).clicked
        });
        clicked
    }

    pub fn tip(self) -> String {
        match self {
            Self::Reset(default) => format!("Back to the default: {}", in_words(default)),
            Self::Remove => "Remove".into(),
            Self::Prefab { is_one: false, .. } => "Back to what the prefab of each one has".into(),
            Self::Prefab { value, is_same, .. } => {
                let value = value.map_or("not set".into(), in_words);
                match is_same {
                    true => format!(
                        "Same as the prefab now: {value}. Click to follow the prefab again."
                    ),
                    false => format!("Back to the prefab: {value}"),
                }
            }
        }
    }
}

/// The colours of X, Y and Z.
pub(super) fn axis_colors() -> [Color; 3] {
    let axis = Palette::invariant_axis();
    [axis.x, axis.y, axis.z]
}

/// What stays as it is in a [`sentence`], however the key or the label has it.
const SHORT_WORDS: [&str; 36] = [
    "2D", "3D", "AO", "AoE", "API", "CPU", "FOV", "FPS", "GPU", "HDR", "HUD", "ID", "IK", "LOD",
    "LODs", "MS", "MSAA", "NPC", "NPCs", "RGB", "SDF", "SFX", "SSAO", "SSR", "TAA", "UI", "URL",
    "UV", "UVs", "VFX", "VSync", "W", "X", "XP", "Y", "Z",
];

/// The label of a field or a value, from its key or from a name in Title Case: `Fall speed`,
/// `FOV`, `UI scale`, `Offset X`. For names of components and panels see [`label_of`].
pub(super) fn sentence(text: &str) -> String {
    let spaced = label_of(text);
    let words = spaced.split(' ').filter(|word| !word.is_empty());
    let words = words.enumerate().map(|(place, word)| {
        let is_short = |it: &&&str| it.eq_ignore_ascii_case(word);
        if let Some(short) = SHORT_WORDS.iter().find(is_short) {
            return short.to_string();
        }
        // Several capitals: an abbreviation that is not in the list.
        let is_abbreviation = word.chars().skip(1).any(char::is_uppercase);
        match place > 0 && !is_abbreviation {
            true => word.to_lowercase(),
            false => word.to_string(),
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

/// `fall_speed` as the name of a component: `Fall Speed`. The labels of fields are a
/// [`sentence`].
pub(super) fn label_of(key: &str) -> String {
    let mut label = String::with_capacity(key.len() + 2);
    let mut before = ' ';
    for c in key.chars() {
        let starts = before == ' ' || (c.is_uppercase() && before.is_lowercase());
        if starts && before != ' ' {
            label.push(' ');
        }
        match c {
            '_' => label.push(' '),
            c if starts => label.extend(c.to_uppercase()),
            c => label.push(c),
        }
        before = if c == '_' { ' ' } else { c };
    }
    label
}

/// What the label of a row says and looks like.
#[derive(Clone, Copy, Default)]
pub(super) struct LabelOf<'a> {
    pub text: &'a str,
    /// What the field is for: shown while the pointer rests anywhere in the row.
    pub help: &'a str,
    /// Below the help, small: the limits of the number, the key of the whole help.
    pub more: &'a str,
    /// The value is not the default, or not that of the prefab.
    pub is_changed: bool,
}

/// The label at the start of `line`, in a column that is `width` wide. `all` is the whole
/// row, in which the pointer gets the help.
pub(super) fn draw_label(ui: &mut Ui, line: Rect, all: Rect, label: LabelOf<'_>, width: f32) {
    let style = ui.style();
    let font = style.fonts.body;
    let color = match label.is_changed {
        true => style.palette.text,
        false => style.palette.text_secondary,
    };
    let name = Rect::from_min_size(line.min, Vec2::new((width - GAP).max(0.0), FIELD_H));
    let shown = ui
        .painter()
        .elide(label.text, font, name.width(), Elide::End);
    let height = ui.painter().measure_text(&shown, font, None).y;
    let at = Pos2::new(name.min.x, name.center().y - height * 0.5);
    ui.painter().text(at, &shown, font, color, None);
    // What somebody types is not to be covered.
    if ui.ctx().text_focused() {
        return;
    }
    let is_cut = shown != label.text;
    let title = match (is_cut, label.help.is_empty()) {
        (false, false) => label.help.to_string(),
        (true, false) => format!("{}\n{}", label.text, label.help),
        (true, true) => label.text.to_string(),
        (false, true) if label.more.is_empty() => return,
        (false, true) => label.text.to_string(),
    };
    let tip = Tooltip::new(title);
    let tip = match label.more {
        "" => tip,
        more => tip.meta(more),
    };
    // Beside the panel: under the pointer it would cover the rows that come next.
    let tip = tip.left_of(ui.clip_rect().min.x);
    // Before the fields of the row: a button in it has more to say about itself.
    tip.show_for(ui, if is_cut { name } else { all });
}

/// To the middle of a row.
pub(super) fn center_checkbox(ui: &mut Ui) {
    let (at, size) = (ui.cursor(), ui.style().sizes.checkbox);
    ui.set_cursor(Pos2::new(at.x, at.y + (FIELD_H - size) * 0.5));
}

/// Short, for a tooltip.
pub(super) fn in_words(value: &Value) -> String {
    match value {
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        Value::Int(int) => int.value.to_string(),
        Value::F32(number) => number.to_string(),
        Value::Text(text) if text.is_empty() => "empty".into(),
        Value::Text(text) => text.clone(),
        Value::List(items) if items.is_empty() => "empty".into(),
        Value::List(items) if items.iter().all(|item| matches!(item, Value::F32(_))) => {
            let items: Vec<_> = items.iter().map(in_words).collect();
            items.join(", ")
        }
        Value::List(items) => format!("{} items", items.len()),
        Value::Map(map) if map.is_empty() => "empty".into(),
        Value::Map(map) => format!("{} items", map.len()),
        Value::Struct(_) => "as in a new one".into(),
        Value::Choice(case, _) => sentence(case),
        Value::None => "not set".into(),
        Value::Raw(text) => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_a_sentence_and_knows_short_words() {
        let all = [
            ("fall_speed", "Fall speed"),
            ("Linear Damping", "Linear damping"),
            ("fov", "FOV"),
            ("ui_scale", "UI scale"),
            ("offset_x", "Offset X"),
            ("CastShadows", "Cast shadows"),
            ("Aoe", "AoE"),
            ("LUT Size", "LUT size"),
            ("InverseSquare", "Inverse square"),
            ("SFX", "SFX"),
            ("is_2d", "Is 2D"),
            ("", ""),
        ];
        for (key, label) in all {
            assert_eq!(sentence(key), label);
        }
    }

    #[test]
    fn a_field_is_as_high_as_every_control() {
        let metrics = crusty_gui::style::Style::default().metrics;
        assert_eq!(FIELD_H, metrics.control_height);
    }
}
