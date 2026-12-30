//! What the row of a field consists of, whatever is in it: the sizes, the label at its
//! start and the button at its end.

use crusty_gui::context::Ui;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::Elide;
use crusty_gui::widgets::show_tooltip_for;
use schema::Value;

pub(super) const LABEL_W: f32 = 110.0;
pub(super) const FIELD_H: f32 = 22.0;
pub(super) const GAP: f32 = 4.0;

/// What the button at the end of a row does with the whole of it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum End<'a> {
    /// With what it goes back to.
    Reset(&'a Value),
    Remove,
}

impl End<'_> {
    /// What a script calls the button.
    pub fn name(self) -> &'static str {
        match self {
            Self::Reset(_) => "reset",
            Self::Remove => "remove",
        }
    }

    pub fn tip(self) -> String {
        match self {
            Self::Reset(default) => format!("Back to the default: {}", in_words(default)),
            Self::Remove => "Remove".into(),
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

/// The label at the start of `line`, in a column that is `width` wide.
pub(super) fn draw_label(ui: &mut Ui, line: Rect, label: &str, help: &str, width: f32) {
    let style = ui.style();
    let (font, dim) = (style.fonts.body, style.palette.text_secondary);
    let name = Rect::from_min_size(line.min, Vec2::new(width - GAP, FIELD_H));
    let shown = ui.painter().elide(label, font, name.width(), Elide::End);
    let at = Pos2::new(name.min.x, name.min.y + 3.0);
    ui.painter().text(at, &shown, font, dim, None);
    let tip = match (shown == label, help.is_empty()) {
        (true, _) => help.to_string(),
        (false, true) => label.to_string(),
        (false, false) => format!("{label}\n{help}"),
    };
    if !tip.is_empty() && ui.contains_pointer(name) {
        show_tooltip_for(ui, name, &tip);
    }
}

/// Short, for a tooltip.
fn in_words(value: &Value) -> String {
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
