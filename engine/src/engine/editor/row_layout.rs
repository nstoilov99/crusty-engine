//! What the row of a field consists of, whatever is in it: the sizes, the label at its
//! start and the button at its end. They are those of `FormRow` in crusty-gui, which the
//! settings and the dialogs use, so that the rows of all panels line up.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::widgets::{marked_text, Button, Tooltip};
use schema::Value;

use super::theme::Palette;

/// How far from the labels a note of a panel begins: where the fields do, or where the labels do
/// if it were a narrow column of words there. `icon`: what its sign takes before the words.
pub(super) fn note_start(ui: &mut Ui, lines: &[&str], icon: f32) -> f32 {
    const MOST_LINES: f32 = 2.0;
    let font = ui.style().fonts.body;
    let width = ui.available_size().x;
    let fields = label_width(width);
    let room = Some((width - END_W - fields - icon).max(1.0));
    let one = ui.painter().measure_text("0", font, None).y;
    let high = |line: &&str| ui.painter().measure_text(line, font, room).y;
    match lines.iter().map(high).sum::<f32>() <= one * MOST_LINES + 1.0 {
        true => fields,
        false => 0.0,
    }
}

/// Of a field: `Metrics::control_height`.
pub(super) const FIELD_H: f32 = 24.0;
pub(super) const GAP: f32 = 4.0;
/// Of the column at the end, for the arrow back or the button that takes something out, and
/// of the line that a label has above its field: those of `FormRow`, so that one change
/// moves both.
pub(super) use crusty_gui::widgets::{END_W, LABEL_ABOVE_H};
/// Between a label and the unit behind it.
const UNIT_GAP: f32 = 6.0;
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
    /// To what it was before somebody changed it while the game runs, which can be nothing.
    Was(Option<&'a Value>),
    Remove,
}

impl End<'_> {
    /// What a script calls the button.
    pub fn name(self) -> &'static str {
        match self {
            Self::Reset(_) | Self::Prefab { .. } | Self::Was(_) => "reset",
            Self::Remove => "remove",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            // One picture for every way back: the tooltip says to what.
            Self::Reset(_) | Self::Prefab { .. } | Self::Was(_) => "undo",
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
        self.show_with(ui, row, line, icons, self.tip(), true)
    }

    /// The same with another tooltip. At rest it is in `text_secondary`, as the one of a
    /// `FormRow`; one that is not `is_loud` is dimmed to `text_disabled`, for the way back to
    /// the default in the Inspector until the pointer is in the row. Under the pointer it is
    /// in `text` either way.
    pub fn show_with(
        self,
        ui: &mut Ui,
        row: Id,
        line: Rect,
        icons: &HashMap<String, TextureId>,
        tip: String,
        is_loud: bool,
    ) -> bool {
        // Where `FormRow` has it.
        let at = Pos2::new(line.max.x - END_W, line.min.y);
        let rect = Rect::from_min_size(at, Vec2::new(END_W, FIELD_H));
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let id = row.with("end");
        let palette = ui.style().palette;
        let is_pointed = ui.contains_pointer(rect);
        let tint = match self {
            Self::Remove if is_pointed => Palette::invariant_status().error,
            _ if is_pointed => palette.text,
            _ if !is_loud => palette.text_disabled,
            _ => palette.text_secondary,
        };
        let button = Button::new("")
            .icon(icons.get(self.icon()).copied())
            .ghost()
            .icon_tint(tint)
            .tooltip(tip)
            // It goes with the click, and Ctrl+Z must still undo.
            .takes_focus(false)
            .at(rect);
        let (clicked, _) = ui.run_at(line, Direction::LeftToRight, id, options, |ui| {
            ui.name_next(self.name());
            button.show(ui).clicked
        });
        clicked
    }

    /// The tip in the row `label`, whose values are those of so many objects.
    pub fn tip_for(self, label: &str, count: usize) -> String {
        let tip = self.tip();
        match (self, count) {
            (Self::Remove, _) | (_, 0 | 1) => tip,
            _ => format!("Reset {} on {count} entities\n{tip}", in_a_sentence(label)),
        }
    }

    pub fn tip(self) -> String {
        match self {
            Self::Reset(default) => format!("Back to the default: {}", in_words(default)),
            Self::Remove => "Remove".into(),
            Self::Was(value) => {
                let value = value.map_or("not set".into(), in_words);
                format!("Back to what it was before Play: {value}")
            }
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

/// How large an [`icon_button`] is. Smaller than a field, as it has no edge of its own.
pub(super) const ICON_BUTTON: f32 = 24.0;

/// A button that belongs to a field, as the eyedropper: a bare picture, which gets a ground
/// under the pointer. The field is what one sees first.
pub(super) fn icon_button(ui: &Ui, icon: Option<TextureId>, tip: &str) -> Button {
    Button::new("")
        .icon(icon)
        .icon_tint(ui.style().palette.text_secondary)
        .ghost()
        .tooltip(tip)
        // The keys stay where they are: Ctrl+Z must still undo.
        .takes_focus(false)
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

/// A label in the middle of a sentence: `position`, but `FOV`.
fn in_a_sentence(label: &str) -> String {
    let first = label.split(' ').next().unwrap_or_default();
    let mut letters = label.chars();
    match letters.next().filter(|_| !SHORT_WORDS.contains(&first)) {
        Some(letter) => letter.to_lowercase().chain(letters).collect(),
        None => label.to_string(),
    }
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
    /// Behind it, for a field with several numbers: that of all of them.
    pub unit: &'a str,
    /// What the field is for: shown while the pointer rests anywhere in the row.
    pub help: &'a str,
    /// What a search is for, to be marked in the text.
    pub mark: &'a str,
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
        false => style.palette.label(),
    };
    let name = Rect::from_min_size(line.min, Vec2::new((width - GAP).max(0.0), FIELD_H));
    let (small, mono) = (style.fonts.small, FontFamily::Mono);
    let mut painter = ui.painter();
    let unit_w = match label.unit {
        "" => 0.0,
        unit => painter.measure_text_family(unit, small, None, mono).x + UNIT_GAP,
    };
    let shown = painter.elide(label.text, font, name.width() - unit_w, Elide::End);
    let size = painter.measure_text(&shown, font, None);
    let at = Pos2::new(name.min.x, name.center().y - size.y * 0.5);
    marked_text(ui, at, &shown, label.mark, font, color);
    let mut painter = ui.painter();
    if unit_w > 0.0 {
        let height = painter.measure_text_family(label.unit, small, None, mono).y;
        let at = Pos2::new(at.x + size.x + UNIT_GAP, name.center().y - height * 0.5);
        let color = style.palette.text_secondary;
        painter.text_family(at, label.unit, small, color, None, mono);
    }
    // What somebody types is not to be covered.
    if ui.ctx().text_has_keys() {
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
    // Before the fields of the row: a button in it has more to say about itself.
    tip.show_for(ui, if is_cut { name } else { all });
}

/// To the middle of a row.
pub(super) fn center_checkbox(ui: &mut Ui) {
    let (at, size) = (ui.cursor(), ui.style().sizes.checkbox);
    ui.set_cursor(Pos2::new(at.x, at.y + (FIELD_H - size) * 0.5));
}

/// `path` in this much room. The name of the file counts most: `scenes/\u{2026}/arena.scene`, then
/// `\u{2026}/arena.scene`, and a name that is too long itself is cut in the middle.
pub(super) fn cut_path(ui: &mut Ui, path: &str, font: f32, room: f32) -> String {
    let mut fits = |text: &str| ui.painter().measure_text(text, font, None).x <= room;
    if fits(path) {
        return path.to_string();
    }
    let Some((folders, file)) = path.rsplit_once('/') else {
        return ui.painter().elide(path, font, room, Elide::Middle);
    };
    let first = folders.split_once('/').map(|(first, _)| first);
    let shorter = first.map(|first| format!("{first}/\u{2026}/{file}"));
    let shorter = shorter.into_iter().chain([format!("\u{2026}/{file}")]);
    match { shorter }.find(|text| fits(text)) {
        Some(text) => text,
        None => ui.painter().elide(file, font, room, Elide::Middle),
    }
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
    fn the_arrow_says_what_it_does_to_several() {
        let zero = Value::F32(0.0);
        let tip = |label, count| End::Reset(&zero).tip_for(label, count);
        assert_eq!(tip("Position", 1), "Back to the default: 0");
        assert!(tip("Position", 3).starts_with("Reset position on 3 entities\n"));
        assert!(tip("FOV", 2).starts_with("Reset FOV on 2 entities\n"));
        assert_eq!(End::Remove.tip_for("Position", 3), "Remove");
    }

    #[test]
    fn a_field_is_as_high_as_every_control() {
        let metrics = crusty_gui::style::Style::default().metrics;
        assert_eq!(FIELD_H, metrics.control_height);
    }
}
