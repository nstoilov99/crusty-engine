//! The list of what was changed while the game ran, which the chip on the picture opens after
//! Stop: what each value was, and what it would be.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::widgets::{show_tooltip_for, Button, ButtonBar, ScrollArea, SectionTitle};
use schema::Value;

use super::dialogs_crusty::dialog_window;
use super::object_values_crusty::SceneObjects;
use super::play_edits::{PlayChange, PlayChanges};
use super::read_rows::{read_out, slot, word, ReadRows};
use super::row_layout::{in_words, FIELD_H};
use crate::engine::ecs::{ComponentRegistry, SceneView};

const WIDTH: f32 = 600.0;
/// Of the names of the fields.
const NAME_W: f32 = 180.0;
const GAP: f32 = 8.0;
const LIST_H: f32 = 320.0;

/// What is to become of the changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangesAnswer {
    Keep,
    /// Opens the list.
    Show,
    /// Closes it.
    Close,
    Discard,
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
            for change in changes.iter() {
                let of = (&change.object, &change.component);
                if last.replace(of) != Some(of) {
                    let title = format!("{} / {}", change.object, change.component);
                    SectionTitle::new(&title).show(ui);
                }
                row(ui, &objects, change);
            }
        });
        ui.add_space(12.0);
        let keep = "Puts them into the scene, as one step that Undo takes back.";
        let bar = ButtonBar::new()
            .left(Button::new("Discard").danger_outline())
            .right(Button::new("Close"))
            .right(Button::new("Keep").tooltip(keep).primary());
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
    if answer.is_some() {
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

fn row(ui: &mut Ui, objects: &SceneObjects<'_>, change: &PlayChange) {
    let width = ui.available_size().x;
    let [name, old, new] = columns(ui, width);
    let (font, color) = (ui.style().fonts.body, ui.style().palette.text);
    let shown = ui
        .painter()
        .elide(&change.field, font, name.width(), Elide::End);
    super::pick_list::line_text(ui, name.min.x, name, name.width(), &shown, color);
    if shown != change.field && ui.contains_pointer(name) {
        show_tooltip_for(ui, name, &change.field);
    }
    if let Some(why) = change.left_out {
        left_out(ui, Rect::from_min_max(old.min, new.max), change, why);
        ui.add_space(4.0);
        return;
    }
    for (rect, what, value) in [
        (old, "before", change.old.as_ref()),
        (new, "now", change.now.as_ref()),
    ] {
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let id = ui.alloc_id((&change.object, &change.component, &change.field, what));
        ui.run_at(rect, Direction::TopDown, id, options, |ui| {
            ui.named(&change.field, |ui| {
                ui.named(what, |ui| {
                    value_in(ui, objects, change, value.unwrap_or(&Value::None));
                })
            });
        });
    }
    ui.add_space(4.0);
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

fn value_in(ui: &mut Ui, objects: &SceneObjects<'_>, change: &PlayChange, value: &Value) {
    match &change.kind {
        Some(field) => {
            let mut rows = ReadRows::new(objects, &[]);
            rows.is_bare = true;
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
