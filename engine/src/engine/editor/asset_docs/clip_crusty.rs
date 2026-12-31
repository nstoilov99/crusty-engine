//! Draws the tab of an animation: the character that plays it, the timeline with the flags of
//! its markers, and the markers as a list.

use crusty_gui::context::{CursorIcon, Ui};
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::PaintCmd;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    show_tooltip_for, Button, ComboBox, DragValue, FormRow, Label, SelectableValue, TextEdit,
};

use super::clip::{ClipDoc, Grab};
use super::sound_crusty::{icon_of, loop_button, play_look};
use super::texture_crusty::fact;
use super::timeline::{time_in_words, Timeline, RULER_H};
use super::{bar_button, note, split_bar, Panel};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::editor::anim_preview_crusty::{centred_text, PREVIEW_BG};
use crate::engine::editor::asset_field_crusty::AssetField;
use crate::engine::editor::document_frame::{section, DocumentFrame};
use crate::engine::editor::mesh_editor_crusty::orbit_controls;
use crate::engine::editor::pick_list::line_text;
use crate::engine::editor::row_layout::label_width;
use crate::engine::editor::theme;
use crate::engine::editor::theme::tokens::asset_color;

const HINT: &str = "Space to play or pause \u{B7} double-click the timeline to add a marker \
                    \u{B7} drag a marker to move it \u{B7} Delete to remove it";
const FLAG_H: f32 = 20.0;
const LANE_H: f32 = 24.0;
/// Room for this many flags above each other. More than that are drawn over the last ones.
const LANES: usize = 3;
/// The name on a flag is cut after this.
const FLAG_W: f32 = 140.0;
/// How far the pointer goes before a click is a drag.
const DRAG_FROM: f32 = 3.0;
/// The column of the times.
const TIME_W: f32 = 84.0;

pub(super) fn show(ui: &mut Ui, rect: Rect, doc: &mut ClipDoc, mut panel: Panel) {
    let input = &ui.ctx().input;
    let is_up = !input.pointer_down && !input.pointer_released;
    if is_up && !ui.ctx().text_was_focused() {
        doc.end_step();
    }
    doc.is_drawn = true;
    doc.tick(panel.assets.registry.mesh_names());
    let path = doc.path.clone();
    let frame = DocumentFrame {
        path: &path,
        kind: "Animation",
        icon: icon_of(&panel, "animation"),
        color: "animation",
        hint: HINT,
    };
    let mut both = (doc, &mut panel);
    frame.show(
        ui,
        rect,
        &mut both,
        |ui, room, (doc, panel)| canvas(ui, room, doc, panel),
        |ui, (doc, panel)| details(ui, doc, panel),
    );
}

fn canvas(ui: &mut Ui, room: Rect, doc: &mut ClipDoc, panel: &mut Panel) {
    let (bar, below) = split_bar(ui, room);
    tools(ui, bar, doc, panel);
    let height = RULER_H + LANES as f32 * LANE_H + 10.0;
    let edge = below.max.y - height.min(below.height() * 0.5);
    let view = Rect::from_min_max(below.min, Pos2::new(below.max.x, edge));
    let line = Rect::from_min_max(Pos2::new(below.min.x, edge), below.max);
    character(ui, view, doc, panel);
    timeline(ui, line, doc);
}

fn tools(ui: &mut Ui, bar: Rect, doc: &mut ClipDoc, panel: &Panel) {
    let style = ui.style();
    let (pad, height) = (style.spacing.padding, style.metrics.control_height);
    let step = height + 4.0;
    let mut left = bar.min.x + pad;
    let (icon, tip) = play_look(doc.is_playing);
    let play = bar_button(ui, bar, left, "Play", icon_of(panel, icon), tip).show(ui);
    if play.clicked || (panel.has_keys && ui.ctx().input.key_pressed(Key::Space)) {
        doc.play_or_pause();
    }
    left += step;
    let icon = icon_of(panel, "loop");
    let button = loop_button(ui, bar, left, icon, doc.is_looped);
    if button.show(ui).clicked {
        doc.is_looped = !doc.is_looped;
    }
    left += step;
    let icon = icon_of(panel, "add");
    let tip = "Add a marker at this moment (M)";
    let add = bar_button(ui, bar, left, "Add marker", icon, tip).show(ui);
    if add.clicked || (panel.has_keys && ui.ctx().input.key_pressed(Key::Char('m'))) {
        doc.add_marker(doc.now);
    }
    left += step + pad;

    let button = bar.max.x - pad - height;
    let mut now = doc.now;
    let place = Rect::from_min_size(
        Pos2::new(left, bar.center().y - height * 0.5),
        Vec2::new(TIME_W, height),
    );
    let id = Id::new(("clip time", &doc.path));
    let set = in_place(ui, id, place, |ui| {
        ui.name_next("now");
        time_field(&mut now, doc.length()).show_full(ui).changed
    });
    if set {
        doc.scrub(now);
    }
    left = place.max.x + 6.0;
    let text = format!("of {}", time_in_words(doc.length()));
    let room = (button - pad - left).max(1.0);
    line_text(ui, left, bar, room, &text, style.palette.text_secondary);

    let icon = icon_of(panel, "focus");
    let again = bar_button(ui, bar, button, "Reset view", icon, "Reset the view (F)").show(ui);
    if again.clicked || (panel.has_keys && ui.ctx().input.key_pressed(Key::Char('f'))) {
        // The next one is made with the camera of a new one.
        (doc.preview.gpu, doc.preview.gpu_mesh) = (None, None);
    }
}

fn time_field(time: &mut f32, length: f32) -> DragValue<'_> {
    DragValue::new(time)
        .range(0.0..=length)
        .speed(0.005)
        .decimals(3)
        .min_decimals(3)
        .unit("s")
        .width(TIME_W)
}

/// Draws a widget at a place of its own.
fn in_place<R>(ui: &mut Ui, id: Id, place: Rect, draw: impl FnOnce(&mut Ui) -> R) -> R {
    let options = crusty_gui::context::UiOptions {
        padding: Vec2::ZERO,
        spacing: 6.0,
    };
    let from = crusty_gui::context::Direction::LeftToRight;
    ui.run_at(place, from, id, options, draw).0
}

fn character(ui: &mut Ui, view: Rect, doc: &mut ClipDoc, panel: &Panel) {
    let style = ui.style();
    ui.painter().rect_filled(view, 0.0, PREVIEW_BG);
    let preview = &mut doc.preview;
    if let Some(target) = &mut preview.gpu {
        target.size = ui.ctx().pixel_size(view);
    }
    let text = match (&preview.status, panel.texture) {
        (Some(why), _) => why.as_str(),
        (None, Some(texture)) if preview.gpu.is_some() => {
            ui.painter().image(view, texture, Color::WHITE);
            if let Some(target) = &mut preview.gpu {
                orbit_controls(ui, view, Id::new(("clip view", &doc.path)), target);
            }
            return;
        }
        _ => "Loading the character\u{2026}",
    };
    let (font, color) = (style.fonts.body, style.palette.text);
    let room = (view.width() - 4.0 * style.spacing.padding).max(1.0);
    centred_text(ui, view.center(), text, font, color, room);
}

fn timeline(ui: &mut Ui, rect: Rect, doc: &mut ClipDoc) {
    let palette = ui.style().palette;
    ui.painter().rect_filled(rect, 0.0, palette.window);
    let line = Timeline {
        rect,
        length: doc.length(),
    };
    line.paint_ruler(ui);
    let before = ui.clip_rect();
    ui.set_clip(rect.intersect(before));
    ui.ctx_mut().paint.push(PaintCmd::PushClip(rect));
    // Below the flags, which take the pointer from it.
    let id = Id::new(("clip timeline", &doc.path));
    let is_grabbed = doc.grab.is_some();
    if let Some(at) = line.scrub(ui, id, rect).filter(|_| !is_grabbed) {
        doc.scrub(at);
        let input = &ui.ctx().input;
        if input.pointer_pressed && input.press_was_double && !is_over_flag(ui, &line, doc) {
            doc.add_marker(at);
        }
    }
    flags(ui, &line, doc);
    line.paint_now(ui, doc.now);
    ui.ctx_mut().paint.push(PaintCmd::PopClip);
    ui.set_clip(before);
}

/// Where the flag of each marker is.
fn places(ui: &mut Ui, line: &Timeline, doc: &ClipDoc) -> Vec<(Rect, String)> {
    let font = ui.style().fonts.small;
    let mut spans = Vec::new();
    for marker in doc.markers() {
        let name = match marker.name.trim() {
            "" => "no name",
            name => name,
        };
        let mut painter = ui.painter();
        let text = painter.elide(name, font, FLAG_W, Elide::End);
        let width = painter.measure_text(&text, font, None).x + 14.0;
        let pole = line.x_of(marker.time_seconds);
        // At the end it is on the other side of its pole.
        let left = match pole + width > line.rect.max.x {
            true => pole - width,
            false => pole,
        };
        spans.push((left, left + width, text.to_string()));
    }
    let lanes = lanes_of(spans.iter().map(|(left, right, _)| (*left, *right)));
    let top = line.below_ruler().min.y + 5.0;
    let flags = spans.into_iter().zip(lanes);
    let flags = flags.map(|((left, right, text), lane)| {
        let at = Pos2::new(left, top + lane as f32 * LANE_H);
        let size = Vec2::new(right - left, FLAG_H);
        (Rect::from_min_size(at, size), text)
    });
    flags.collect()
}

fn is_over_flag(ui: &mut Ui, line: &Timeline, doc: &ClipDoc) -> bool {
    let places = places(ui, line, doc);
    let pointer = ui.ctx().input.pointer_pos;
    pointer.is_some_and(|at| places.iter().any(|(rect, _)| rect.contains(at)))
}

/// The first lane in which a flag covers no other one, from the left to the right.
fn lanes_of(spans: impl Iterator<Item = (f32, f32)>) -> Vec<usize> {
    let spans: Vec<_> = spans.collect();
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by(|a, b| spans[*a].0.total_cmp(&spans[*b].0));
    let mut ends = [f32::NEG_INFINITY; LANES];
    let mut lanes = vec![0; spans.len()];
    for at in order {
        let (left, right) = spans[at];
        let free = ends.iter().position(|end| *end + 2.0 <= left);
        let lane = free.unwrap_or(LANES - 1);
        ends[lane] = ends[lane].max(right);
        lanes[at] = lane;
    }
    lanes
}

fn flags(ui: &mut Ui, line: &Timeline, doc: &mut ClipDoc) {
    let style = ui.style();
    let palette = style.palette;
    let color = asset_color("animation");
    let below = line.below_ruler();
    let places = places(ui, line, doc);
    // Behind all of the names.
    for marker in doc.markers() {
        let pole = line.x_of(marker.time_seconds);
        let (top, bottom) = (Pos2::new(pole, below.min.y), Pos2::new(pole, below.max.y));
        ui.painter().line_segment(top, bottom, 1.0, color);
    }
    for (at, (rect, text)) in places.iter().enumerate() {
        let marker = doc.markers()[at].clone();
        let is_selected = doc.selected() == Some(at);
        let id = Id::new(("clip marker", &doc.path, at));
        let name = format!("marker {}", at + 1);
        ui.name_next(&name);
        let response = ui.interact(id, *rect);
        if let Some(node) = ui.record(id, WidgetKind::Button, &name, *rect) {
            node.value = Some(marker.name.clone());
        }
        let mut painter = ui.painter();
        let fill = match response.hovered {
            true => palette.hover,
            false => palette.elevated,
        };
        let rounding = style.rounding.small;
        match is_selected {
            true => {
                painter.rect_filled(*rect, rounding, palette.elevated);
                painter.selected_row(*rect, rounding, &style);
            }
            false => {
                painter.rect_filled(*rect, rounding, fill);
                let edge = Vec2::new(style.metrics.edge_accent, rect.height());
                painter.rect_filled(Rect::from_min_size(rect.min, edge), 0.0, color);
            }
        }
        let font = style.fonts.small;
        let height = painter.measure_text(text, font, None).y;
        let place = Pos2::new(rect.min.x + 8.0, rect.center().y - height * 0.5);
        painter.text(place, text, font, palette.text, None);
        if response.hovered {
            ui.ctx_mut().set_cursor_icon(CursorIcon::ResizeEw);
        }
        if response.hovered && !response.pressed {
            let time = time_in_words(marker.time_seconds);
            show_tooltip_for(ui, *rect, &format!("{} at {time}", marker.name));
        }
        drag(ui, line, doc, at, &response);
    }
    if doc.markers().is_empty() {
        let text = "Double-click here to add a marker";
        let at = Rect::from_min_max(below.min, below.max);
        let room = (at.width() - 24.0).max(1.0);
        let color = palette.text_secondary;
        centred_text(ui, at.center(), text, style.fonts.body, color, room);
    }
}

/// The character shows the moment that the marker is dragged to.
fn drag(
    ui: &Ui,
    line: &Timeline,
    doc: &mut ClipDoc,
    marker: usize,
    response: &crusty_gui::response::Response,
) {
    let input = &ui.ctx().input;
    let Some(pointer) = input.pointer_pos.filter(|_| response.pressed) else {
        return;
    };
    if input.pointer_pressed {
        doc.go_to(marker);
        let pole = line.x_of(doc.markers()[marker].time_seconds);
        doc.grab = Some(Grab {
            marker,
            from: pointer.x,
            offset: pointer.x - pole,
            moves: false,
        });
        return;
    }
    let Some(mut grab) = doc.grab.filter(|grab| grab.marker == marker) else {
        return;
    };
    grab.moves |= (pointer.x - grab.from).abs() > DRAG_FROM;
    doc.grab = Some(grab);
    if grab.moves {
        doc.move_marker(marker, line.time_at(pointer.x - grab.offset));
        doc.go_to(marker);
        doc.grab = Some(grab);
    }
}

fn details(ui: &mut Ui, doc: &mut ClipDoc, panel: &mut Panel) {
    let status = theme::Palette::invariant_status();
    let warning = icon_of(panel, "warning");
    if let Some(why) = &doc.problem {
        note(ui, warning, status.warning, why);
    }
    if doc.changed_on_disk {
        let text = "Another program changed the markers. A save writes what you see here.";
        note(ui, warning, status.warning, text);
        ui.name_next("read again");
        let button = Button::new("Read the file again");
        let button = button.tooltip("Your unsaved changes are lost");
        if button.show(ui).clicked {
            if let Err(why) = doc.read_again() {
                doc.problem = Some(why);
            }
        }
    }
    section(ui, "Clip", |ui| {
        if doc.names().len() > 1 {
            clip_row(ui, doc);
        }
        fact(ui, "Length", &time_in_words(doc.length()));
        fact(ui, "Moving bones", &doc.count_moved().to_string());
        character_row(ui, doc, panel);
    });
    section(ui, "Markers", |ui| markers(ui, doc, panel));
}

fn clip_row(ui: &mut Ui, doc: &mut ClipDoc) {
    let names: Vec<String> = doc.names().into_iter().map(String::from).collect();
    let mut shown = doc.shown();
    let row = FormRow::new("Clip")
        .help("This file has several")
        .label_width(label_width(ui.available_size().x));
    row.no_reset().show(ui, |ui| {
        ComboBox::new("clip of the file")
            .selected_text(&names[shown])
            .width(ui.available_size().x)
            .show_ui(ui, |ui| {
                for (at, name) in names.iter().enumerate() {
                    SelectableValue::new(&mut shown, at, name).show(ui);
                }
            });
    });
    doc.show_clip(shown);
}

fn character_row(ui: &mut Ui, doc: &mut ClipDoc, panel: &mut Panel) {
    let path = doc.preview.mesh.clone().unwrap_or_default();
    let field = AssetField {
        id: Id::new(("clip character", &doc.path)),
        label: "Character",
        help: "Plays the clip here. It is not saved with it",
        indent: 0.0,
        types: &[AssetType::Mesh, AssetType::Model],
        can_be_none: false,
        mixed: false,
        is_own: false,
        end: None,
    };
    let (_, chosen) = field.show(ui, &path, panel.assets, panel.icons);
    if let Some(chosen) = chosen.filter(|chosen| *chosen != path) {
        doc.preview.choose(chosen);
    }
}

fn markers(ui: &mut Ui, doc: &mut ClipDoc, panel: &Panel) {
    let style = ui.style();
    let secondary = style.palette.text_secondary;
    if doc.markers().is_empty() {
        let text = "No markers yet. A marker tells the graph of the character that a moment \
                    has come, such as a foot on the ground.";
        Label::new(text).color(secondary).wrap(true).show(ui);
    } else {
        let head = ui.allocate(Vec2::new(ui.available_size().x, style.fonts.body * 1.5));
        let left = head.min.x + style.spacing.padding;
        line_text(ui, left, head, TIME_W, "Time", secondary);
        let left = left + TIME_W + 6.0;
        let room = (head.max.x - left).max(1.0);
        line_text(ui, left, head, room, "Event", secondary);
    }
    let mut delete = None;
    for at in 0..doc.markers().len() {
        // `markers/1/time`, `…/name`, `…/delete`.
        let is_deleted = ui.named_in(&["markers", &(at + 1).to_string()], |ui| {
            marker_row(ui, doc, at, panel)
        });
        if is_deleted {
            delete = Some(at);
        }
    }
    if let Some(at) = delete {
        doc.delete_marker(at);
    }
    let button = Button::new("Add marker").icon(icon_of(panel, "add"));
    let button = button.takes_focus(false);
    let tip = "At the moment that is shown (M)";
    if button.tooltip(tip).show(ui).clicked {
        doc.add_marker(doc.now);
    }
}

/// Returns whether it is to be deleted.
fn marker_row(ui: &mut Ui, doc: &mut ClipDoc, at: usize, panel: &Panel) -> bool {
    let style = ui.style();
    let (height, pad) = (style.metrics.control_height, style.spacing.padding);
    let row = ui.allocate(Vec2::new(ui.available_size().x, height + 4.0));
    let id = Id::new(("marker row", &doc.path, doc.shown(), at));
    ui.name_next("row");
    let response = ui.interact(id, row);
    ui.record(id, WidgetKind::Button, "row", row);
    if response.clicked {
        doc.go_to(at);
    }
    if doc.selected() == Some(at) {
        ui.painter().selected_row(row, 0.0, &style);
    }
    let marker = doc.markers()[at].clone();
    let (mut time, mut name) = (marker.time_seconds, marker.name);
    let place = Rect::from_min_max(
        Pos2::new(row.min.x + pad, row.min.y + 2.0),
        Pos2::new(row.max.x, row.max.y - 2.0),
    );
    let length = doc.length();
    let (moved, field, is_deleted) = in_place(ui, id.with("fields"), place, |ui| {
        ui.name_next("time");
        let moved = time_field(&mut time, length).show_full(ui).changed;
        ui.name_next("name");
        let room = (ui.available_size().x - height - 6.0).max(1.0);
        let field = TextEdit::new(&mut name).hint("Name").width(room);
        let field = field.show_full(ui);
        ui.name_next("delete");
        let at = Rect::from_min_size(ui.cursor(), Vec2::splat(height));
        let color = match ui.contains_pointer(at) {
            true => theme::Palette::invariant_status().error,
            false => ui.style().palette.text_secondary,
        };
        let button = Button::new("").icon(icon_of(panel, "delete")).ghost();
        let button = button.exact_size(at.size()).icon_tint(color);
        // It goes with the click, and Ctrl+Z must still undo.
        let button = button.takes_focus(false);
        let button = button.tooltip("Delete the marker (Delete)");
        (moved, field, button.show(ui).clicked)
    });
    if field.focused && doc.selected() != Some(at) {
        doc.go_to(at);
    }
    if moved {
        doc.move_marker(at, time);
        doc.go_to(at);
    }
    doc.rename_marker(at, name);
    is_deleted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_that_would_cover_each_other_go_lower() {
        let spans = [(0.0, 50.0), (20.0, 70.0), (60.0, 90.0), (65.0, 80.0)];
        assert_eq!(lanes_of(spans.into_iter()), [0, 1, 0, 2]);
        // In whatever order they are.
        let spans = [(20.0, 70.0), (0.0, 50.0)];
        assert_eq!(lanes_of(spans.into_iter()), [1, 0]);
        // There is no fourth one.
        let same = [(0.0, 50.0); 5];
        assert_eq!(lanes_of(same.into_iter()), [0, 1, 2, 2, 2]);
    }
}
