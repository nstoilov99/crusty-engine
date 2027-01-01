//! The list of what was changed while the game ran, which the chip on the picture opens after
//! Stop: what each value was, what it would be, and a check for those that the scene gets.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::widgets::{
    show_tooltip_for, Button, ButtonBar, Checkbox, ScrollArea, SectionTitle,
};
use schema::{Field, Kind, Value};

use super::dialogs_crusty::dialog_window;
use super::object_values_crusty::SceneObjects;
use super::play_edits::{PlayChange, PlayChanges};
use super::read_rows::{read_out, slot, word, ReadRows};
use super::row_layout::{in_words, FIELD_H};
use crate::engine::ecs::{ComponentRegistry, SceneView};

/// Two vectors with two decimals have room in a row.
const WIDTH: f32 = 680.0;
/// Of the names of the fields.
const NAME_W: f32 = 180.0;
const GAP: f32 = 8.0;
const LIST_H: f32 = 320.0;
const UNIT_GAP: f32 = 6.0;
/// What the buttons that discard say.
pub(super) const DISCARD: &str = "The scene stays as it was before Play";

/// What is to become of the changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangesAnswer {
    /// Those that have their check.
    Keep,
    /// Opens the list.
    Show,
    /// Closes it: they wait.
    Close,
    Discard,
    /// Gives this row of the list its check, or takes it away.
    Check {
        row: usize,
        is_kept: bool,
    },
    /// Undoes `Discard`.
    BringBack,
}

/// The button that keeps them, which says how many of them that are.
pub(super) fn keep_button(changes: &PlayChanges) -> Button {
    let (kept, all) = (changes.kept(), changes.len());
    let label = match (kept, all) {
        _ if kept == all => format!("Keep {all}"),
        _ => format!("Keep {kept} of {all}"),
    };
    let why = match (kept, changes.can_keep()) {
        (0, 0) => Some("The scene has no place for any of them"),
        (0, _) => Some("Check a value to keep it"),
        _ => None,
    };
    let button = Button::new(label).name("Keep").blocked(why);
    match why {
        Some(_) => button,
        None => button.tooltip("Puts them into the scene, as one step that Undo takes back"),
    }
}

pub fn play_changes_window(
    ui: &mut Ui,
    changes: &PlayChanges,
    scene: SceneView<'_>,
    registry: &ComponentRegistry,
    icons: &HashMap<String, TextureId>,
) -> Option<ChangesAnswer> {
    let objects = SceneObjects::new(scene, registry, icons);
    let (mut open, mut answer) = (true, None);
    let window = dialog_window("Changed While Playing", WIDTH).open(&mut open);
    window.show(ui, |ui| {
        heads(ui);
        let list = ScrollArea::new(LIST_H).keep_gutter().inset(0.0);
        list.show(ui, |ui| {
            let mut last = None;
            for (at, change) in changes.iter().enumerate() {
                let of = (&change.object, &change.component);
                if last.replace(of) != Some(of) {
                    let title = format!("{} / {}", change.object, change.component);
                    SectionTitle::new(&title).show(ui);
                }
                if let Some(is_kept) = row(ui, &objects, change) {
                    answer = Some(ChangesAnswer::Check { row: at, is_kept });
                }
            }
        });
        ui.add_space(12.0);
        let bar = ButtonBar::new()
            .left(Button::new("Discard").tooltip(DISCARD).danger_outline())
            .note("The next Play discards them")
            .right(Button::new("Decide Later"))
            .right(keep_button(changes).primary());
        match bar.show(ui) {
            Some(0) => answer = Some(ChangesAnswer::Discard),
            Some(1) => answer = Some(ChangesAnswer::Close),
            Some(_) => answer = Some(ChangesAnswer::Keep),
            None => {}
        }
        if ui.ctx_mut().input.consume_key(Key::Escape) {
            answer = Some(ChangesAnswer::Close);
        }
    });
    if !open {
        answer = answer.or(Some(ChangesAnswer::Close));
    }
    let is_done = |answer| !matches!(answer, ChangesAnswer::Check { .. });
    if answer.is_some_and(is_done) {
        // The button has the keys, and is not drawn again.
        ui.ctx_mut().clear_focus();
    }
    answer
}

/// The name, and the two places for a value beside it.
fn columns(ui: &mut Ui, width: f32) -> [Rect; 3] {
    let all = ui.allocate(Vec2::new(width, FIELD_H));
    let each = ((width - NAME_W - GAP) * 0.5).floor();
    let at = |x: f32, width: f32| {
        Rect::from_min_size(
            Pos2::new(all.min.x + x, all.min.y),
            Vec2::new(width, FIELD_H),
        )
    };
    [
        at(0.0, NAME_W - GAP),
        at(NAME_W, each),
        at(NAME_W + each + GAP, each),
    ]
}

fn heads(ui: &mut Ui) {
    // The scroll bar of the list is beside them.
    let width = ui.available_size().x - ScrollArea::GUTTER;
    let [_, old, new] = columns(ui, width);
    let color = ui.style().palette.text_secondary;
    for (rect, text) in [(old, "Before"), (new, "While playing")] {
        super::pick_list::line_text(ui, rect.min.x, rect, rect.width(), text, color);
    }
}

/// Returns whether it is to be kept, when somebody clicked its check.
fn row(ui: &mut Ui, objects: &SceneObjects<'_>, change: &PlayChange) -> Option<bool> {
    let width = ui.available_size().x;
    let [name, old, new] = columns(ui, width);
    let style = ui.style();
    let (font, color) = (style.fonts.body, style.palette.text);
    let lead = style.sizes.checkbox + style.spacing.box_label_gap;
    // The fields of several numbers have no unit: it is behind the name, as in the Inspector.
    let unit = change.kind.as_ref().map_or("", unit_of_several);
    let small = style.fonts.small;
    let unit_w = ui.painter().measure_text(unit, small, None).x;
    let room = name.width()
        - lead
        - if unit.is_empty() {
            0.0
        } else {
            unit_w + UNIT_GAP
        };
    let shown = ui.painter().elide(&change.field, font, room, Elide::End);
    if !unit.is_empty() {
        let name_w = ui.painter().measure_text(&shown, font, None).x;
        let size = ui.painter().measure_text(unit, small, None);
        let at = Pos2::new(
            name.min.x + lead + name_w + UNIT_GAP,
            name.center().y - size.y * 0.5,
        );
        let color = style.palette.text_secondary;
        ui.painter().text(at, unit, small, color, None);
    }
    let no_room = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let of = (&change.object, &change.component, &change.field);
    let mut is_kept = change.is_kept;
    let mut clicked = false;
    if change.left_out.is_none() {
        let id = ui.alloc_id((of, "keep"));
        ui.run_at(name, Direction::LeftToRight, id, no_room, |ui| {
            // In the middle of the row, whose fields are higher.
            let high = ui.painter().measure_text(&shown, font, None).y;
            let high = high.max(style.sizes.checkbox);
            let top = name.min.y + ((name.height() - high) * 0.5).round();
            ui.set_cursor(Pos2::new(name.min.x, top));
            ui.name_next(&change.field);
            clicked = Checkbox::new(&mut is_kept, &shown).show(ui).clicked;
        });
    } else {
        super::pick_list::line_text(ui, name.min.x + lead, name, room, &shown, color);
    }
    if shown != change.field && ui.contains_pointer(name) {
        show_tooltip_for(ui, name, &change.field);
    }
    if let Some(why) = change.left_out {
        left_out(ui, Rect::from_min_max(old.min, new.max), change, why);
        ui.add_space(4.0);
        return None;
    }
    let (before, now) = (change.old.as_ref(), change.now.as_ref());
    for (rect, what, value, beside) in [(old, "before", before, now), (new, "now", now, before)] {
        let id = ui.alloc_id((of, what));
        ui.run_at(rect, Direction::TopDown, id, no_room, |ui| {
            ui.named(&change.field, |ui| {
                ui.named(what, |ui| {
                    value_in(ui, objects, change, value.unwrap_or(&Value::None), beside);
                })
            });
        });
    }
    ui.add_space(4.0);
    clicked.then_some(is_kept)
}

fn unit_of_several(field: &Field) -> &str {
    match &field.kind {
        Kind::Rotation => "\u{b0}",
        Kind::Vector(_) => &field.unit,
        _ => "",
    }
}

/// In the place of both values: why the scene cannot have the new one.
fn left_out(ui: &mut Ui, rect: Rect, change: &PlayChange, why: &str) {
    let text = format!("Left out: {why}");
    let color = ui.style().palette.text_secondary;
    let room = slot(ui, rect);
    ui.named(&change.field, |ui| {
        ui.name_next("left out");
        read_out(ui, room, &[word(&text, color)], &text);
    });
}

/// `beside`: the other one of the two, for what is the same in both.
fn value_in(
    ui: &mut Ui,
    objects: &SceneObjects<'_>,
    change: &PlayChange,
    value: &Value,
    beside: Option<&Value>,
) {
    match &change.kind {
        Some(field) => {
            let mut rows = ReadRows::new(objects, &[]);
            rows.is_bare = true;
            rows.beside = beside;
            rows.called(ui, "value", field, value);
        }
        None => {
            let color = ui.style().palette.text;
            let room = ui.available();
            let room = slot(
                ui,
                Rect::from_min_size(room.min, Vec2::new(room.width(), FIELD_H)),
            );
            let text = in_words(value);
            ui.name_next("value");
            read_out(ui, room, &[word(&text, color)], &text);
        }
    }
}
