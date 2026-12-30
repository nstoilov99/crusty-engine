//! What the row of a field consists of, whatever is in it: the sizes, the label at its
//! start and the button at its end.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::widgets::{show_tooltip_for, Button};
use schema::Value;

pub(super) const FIELD_H: f32 = 22.0;
/// Of the column at the end, for the arrow back or the button that takes something out.
pub(super) const END_W: f32 = 24.0;
pub(super) const GAP: f32 = 4.0;
/// Between the edges of a panel and what is in it.
pub(super) const MARGIN: f32 = 8.0;

/// How wide the column of the labels is in rows of this width.
pub(super) fn label_width(row: f32) -> f32 {
    // The least has room for `Receive Shadows`.
    (row * 0.4).clamp(116.0, 150.0)
}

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
        let at = Pos2::new(line.max.x - END_W + 2.0, line.min.y);
        let rect = Rect::from_min_size(at, Vec2::new(END_W - 4.0, FIELD_H));
        let button = Button::new("")
            .icon(icons.get(self.icon()).copied())
            .ghost()
            .icon_tint(match ui.contains_pointer(rect) {
                _ if matches!(self, Self::Prefab { .. }) => ui.style().palette.accent_active,
                true => ui.style().palette.text,
                // Many of them are no reason to look away from the values.
                false => ui.style().palette.text_disabled,
            })
            .tooltip(self.tip())
            // It goes with the click, and Ctrl+Z must still undo.
            .takes_focus(false)
            .at(rect);
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let id = row.with("end");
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

/// `fall_speed` as people read it: `Fall Speed`.
pub(super) fn label_of(key: &str) -> String {
    if key == "fov" {
        return "FOV".into();
    }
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

/// The label at the start of `line`, in a column that is `width` wide. `is_own`: the value is
/// not that of the prefab.
pub(super) fn draw_label(
    ui: &mut Ui,
    line: Rect,
    label: &str,
    help: &str,
    width: f32,
    is_own: bool,
) {
    let style = ui.style();
    let font = style.fonts.body;
    let color = match is_own {
        true => style.palette.text,
        false => style.palette.text_secondary,
    };
    let name = Rect::from_min_size(line.min, Vec2::new(width - GAP, FIELD_H));
    let shown = ui.painter().elide(label, font, name.width(), Elide::End);
    let at = Pos2::new(name.min.x, name.min.y + 3.0);
    ui.painter().text(at, &shown, font, color, None);
    let tip = match (shown == label, help.is_empty()) {
        (true, _) => help.to_string(),
        (false, true) => label.to_string(),
        (false, false) => format!("{label}\n{help}"),
    };
    if !tip.is_empty() && ui.contains_pointer(name) {
        show_tooltip_for(ui, name, &tip);
    }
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
        Value::Choice(case, _) => label_of(case),
        Value::None => "not set".into(),
        Value::Raw(text) => text.to_string(),
    }
}
