//! Draws the tab of an animation: the character that plays it, the timeline with the flags of
//! its markers, and the markers as a list.

use crusty_gui::context::{CursorIcon, Ui};
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::PaintCmd;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    context_menu_at, context_menu_opens, Button, ComboBox, FormRow, Note, ReadSlot,
    SelectableValue, TextEdit, Tooltip,
};

use super::clip::{ClipDoc, Grab};
use super::facts;
use super::timeline::{time_in_words, Seen, Timeline, BAR_H, RULER_H};
use super::transport::{time_field, Transport, Wish, STEP, TIME_W};
use super::{in_place, note, read_again, split_bar, top_note, Panel};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::editor::anim_preview_crusty::centred_text;
use crate::engine::editor::asset_browser::BrowserKind;
use crate::engine::editor::asset_field_crusty::AssetField;
use crate::engine::editor::document_frame::{reveal, section, section_named, DocumentFrame};
use crate::engine::editor::file_menu::FileMenu;
use crate::engine::editor::hints::leave_field_hints;
use crate::engine::editor::mesh_editor_crusty::{orbit_controls, ORBIT_FRAME_HINTS};
use crate::engine::editor::pick_list::line_text;
use crate::engine::editor::preview_stage::{floor_button, frame_button, stage};
use crate::engine::editor::row_layout::{label_width, END_W};
use crate::engine::editor::secondary_kind::AssetDocKind;
use crate::engine::editor::theme;
use crate::engine::editor::theme::tokens::asset_color;

/// While the pointer is not over the timeline. Four at most: what all canvases do is in Help.
const HINTS: &[(&str, &str)] = &[
    ("Space", "Play or pause"),
    STEP_HINT,
    ORBIT_FRAME_HINTS[0],
    ("F", "Frame"),
];
const LINE_HINTS: &[(&str, &str)] = &[
    ("Space", "Play or pause"),
    STEP_HINT,
    ("M", "Add marker"),
    ("F", "Frame"),
];
/// While a marker is selected: what is done with it comes first.
const MARKER_HINTS: &[(&str, &str)] = &[
    ("F2", "Rename marker"),
    ("Del", "Delete marker"),
    ("Space", "Play or pause"),
    STEP_HINT,
];
const STEP_HINT: (&str, &str) = ("\u{2190}/\u{2192}", "Step 1 frame");
const FLAG_H: f32 = 24.0;
const LANE_H: f32 = 26.0;
/// Room for this many flags above each other. More than that are drawn over the last ones.
const LANES: usize = 3;
/// The name on a flag is cut after this.
const FLAG_W: f32 = 140.0;
/// Of the row of a marker above and below its fields: half of the gap between two.
const ROW_EDGE: f32 = 2.0;
const NAME_HINTS: &[(&str, &str)] = &[("Enter", "Rename"), ("Esc", "Cancel")];
const ADD_TIP: &str = "Add Marker (M)\nAt the playhead";
/// The frame of a marker in its row, at least: as wide as `12–13`.
const FRAME_W: f32 = 48.0;
/// Between two fields of a row.
const FIELD_GAP: f32 = 6.0;
/// From the last field of a row to its bin.
const BIN_GAP: f32 = 8.0;
/// A name with less room than this gets that of the bin too, which is then behind the fields.
const LEAST_NAME: f32 = 72.0;
/// How near to a frame a time is that is at it. A time in a file has three digits.
const AT_FRAME: f32 = 0.02;
/// From the edge of a field to what is in it.
const FIELD_PAD: f32 = 6.0;
/// How far the pointer goes before a click is a drag.
const DRAG_FROM: f32 = 3.0;

pub(super) fn show(ui: &mut Ui, rect: Rect, doc: &mut ClipDoc, mut panel: Panel) {
    let input = &ui.ctx().input;
    let is_up = !input.pointer_down && !input.pointer_released;
    if is_up && !ui.ctx().text_has_keys() {
        doc.end_step();
    }
    doc.is_drawn = true;
    let registry = &panel.assets.registry;
    doc.tick((registry.revision(), || registry.mesh_names()));
    // Not in the frame of the key that made it: that one is no part of the name.
    let to_name = doc.to_name.take();
    let path = doc.path.clone();
    let file = FileMenu::new(&path, panel.assets);
    let frame = DocumentFrame {
        path: &path,
        file: &file,
        kind: BrowserKind::of_type(AssetType::Animation),
        icons: panel.icons,
        part: None,
        hints: match (doc.selected(), doc.is_over_line) {
            (Some(_), _) => MARKER_HINTS,
            (None, true) => LINE_HINTS,
            (None, false) => HINTS,
        },
    };
    let mut both = (doc, &mut panel);
    frame.show(
        ui,
        rect,
        &mut both,
        |ui, room, (doc, panel)| canvas(ui, room, doc, panel),
        |ui, (doc, panel)| details(ui, doc, panel, to_name),
    );
    file.act(panel.assets);
}

fn canvas(ui: &mut Ui, room: Rect, doc: &mut ClipDoc, panel: &mut Panel) {
    let (bar, below) = split_bar(ui, room);
    // Under the last lane the bar of a zoomed line has room: it covers no marker.
    let height = RULER_H + LANES as f32 * LANE_H + 5.0 + BAR_H;
    let edge = below.max.y - height.min(below.height() * 0.5);
    let view = Rect::from_min_max(below.min, Pos2::new(below.max.x, edge));
    let line = Rect::from_min_max(Pos2::new(below.min.x, edge), below.max);
    // Not before a drag that began in the other one is over.
    if !ui.ctx().input.pointer_down {
        doc.is_over_line = ui.contains_pointer(line);
    }
    tools(ui, bar, doc, panel);
    character(ui, view, doc, panel);
    timeline(ui, line, doc);
}

fn tools(ui: &mut Ui, bar: Rect, doc: &mut ClipDoc, panel: &Panel) {
    let transport = Transport {
        id: Id::new(("clip now", &doc.path)),
        what: "clip",
        is_running: doc.is_playing,
        is_looped: doc.is_looped,
        now: doc.now,
        length: doc.length(),
        blocked: None,
        beside: None,
    };
    let (wish, left) = transport.show(ui, bar, panel);
    match wish {
        Some(Wish::PlayOrPause) => doc.play_or_pause(),
        Some(Wish::ToStart) => doc.scrub(0.0),
        Some(Wish::GoTo(to)) => doc.scrub(to),
        Some(Wish::Loop(is_looped)) => doc.is_looped = is_looped,
        None => {}
    }

    let frame = frame_button(ui, bar, "Frame", None);
    floor_button(ui, bar, left, frame.rect.min.x - ui.style().spacing.padding);
    if panel.has_key(ui, Key::Char('m')) {
        doc.add_marker(doc.now);
    }

    let is_pressed = panel.has_key(ui, Key::Char('f'));
    if is_pressed && doc.is_over_line {
        doc.seen = Seen::default();
    } else if is_pressed || frame.clicked {
        // The next one is made with the camera of a new one.
        (doc.preview.gpu, doc.preview.gpu_mesh) = (None, None);
    }
}

fn character(ui: &mut Ui, view: Rect, doc: &mut ClipDoc, panel: &Panel) {
    let style = ui.style();
    let preview = &mut doc.preview;
    let joints = preview.skeleton.as_ref();
    let joints = joints.map(|it| it.model_space.as_slice());
    let is_seen = preview.status.is_none();
    let camera = preview.gpu.as_ref().filter(|_| is_seen);
    stage(ui, view, camera, joints.unwrap_or_default());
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
        seen: doc.seen,
        // The arrow keys step through these, and a marker is at one.
        frame: Some(STEP),
    };
    line.paint_ruler(ui, doc.now, palette.window);
    let before = ui.clip_rect();
    ui.set_clip(rect.intersect(before));
    ui.ctx_mut().paint.push(PaintCmd::PushClip(rect));
    // Below the flags, which take the pointer from it.
    let id = Id::new(("clip timeline", &doc.path));
    let is_grabbed = doc.grab.is_some();
    if let Some(at) = line
        .scrub(ui, id, rect, doc.now, &mut doc.seen)
        .filter(|_| !is_grabbed)
    {
        doc.scrub(at);
        let input = &ui.ctx().input;
        if input.pointer_pressed && input.press_was_double && !is_over_flag(ui, &line, doc) {
            doc.add_marker(at);
        }
    }
    line.paint_bounds(ui);
    line.playhead(ui, id.with("playhead"), doc.now, &mut doc.seen);
    flags(ui, &line, doc);
    line.bar(ui, id.with("bar"), &mut doc.seen);
    ui.ctx_mut().paint.push(PaintCmd::PopClip);
    ui.set_clip(before);
    let opens = context_menu_opens(ui, rect);
    if let Some(at) = opens {
        doc.menu_at = line.time_at(at.x);
    }
    ui.named("timeline", |ui| {
        context_menu_at(ui, id, opens, |ui| {
            // Where the menu was opened. The key M adds one at the playhead.
            let label = format!("Add Marker at {}", time_in_words(doc.menu_at));
            ui.name_next("Add Marker");
            if ui.menu_item(label) {
                doc.add_marker(doc.menu_at);
            }
            if ui.menu_item_shortcut("Frame", "F", true) {
                doc.seen = Seen::default();
            }
        });
    });
}

/// `Frame 12`, or `Between frames 12 and 13`: there is no half one.
fn frame_in_words(time: f32) -> String {
    let frame = time / STEP;
    match (frame - frame.round()).abs() < AT_FRAME {
        true => format!("Frame {}", frame.round()),
        false => format!("Between frames {} and {}", frame.floor(), frame.ceil()),
    }
}

/// The frame that a time is at, for a column: `12`, or `12–13` between two.
fn frame_number(time: f32) -> String {
    let frame = time / STEP;
    match (frame - frame.round()).abs() < AT_FRAME {
        true => format!("{}", frame.round()),
        false => format!("{}\u{2013}{}", frame.floor(), frame.ceil()),
    }
}

/// How wide the frames of all markers are: one width for all rows.
fn frame_width(ui: &mut Ui, doc: &ClipDoc) -> f32 {
    let (font, mono) = (ui.style().fonts.mono, FontFamily::Mono);
    let widths = doc.markers().iter().map(|marker| {
        let text = frame_number(marker.time_seconds);
        let size = ui.painter().measure_text_family(&text, font, None, mono);
        size.x + 2.0 * FIELD_PAD
    });
    widths.fold(FRAME_W, f32::max).ceil()
}

/// Where the flag of each marker is.
fn places(ui: &mut Ui, line: &Timeline, doc: &ClipDoc) -> Vec<(Rect, String)> {
    let font = ui.style().fonts.body;
    let mut spans = Vec::new();
    for marker in doc.markers() {
        let name = match marker.name.trim() {
            "" => "no name",
            name => name,
        };
        let mut painter = ui.painter();
        let text = painter.elide(name, font, FLAG_W, Elide::End);
        let width = painter.measure_text(&text, font, None).x + 16.0;
        let pole = line.x_of(marker.time_seconds).round();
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
    // What is selected is yellow here, as on every canvas.
    let selection = theme::Palette::invariant_selection().outline;
    let edge = style.metrics.edge_accent;
    let below = line.below_ruler();
    let places = places(ui, line, doc);
    // Behind all of the names.
    for marker in doc.markers() {
        let pole = line.x_of(marker.time_seconds);
        let (top, bottom) = (Pos2::new(pole, below.min.y), Pos2::new(pole, below.max.y));
        ui.painter().line_segment(top, bottom, 1.0, color);
    }
    // Another one can be at the same time: from its own flag on.
    if let Some((at, (flag, _))) = doc.selected().and_then(|at| Some((at, places.get(at)?))) {
        // At the right of its place, and the playhead at the left: a click puts that there, too.
        let pole = line.x_of(doc.markers()[at].time_seconds).round();
        let (top, bottom) = (
            Pos2::new(pole, flag.min.y),
            Pos2::new(pole + edge, below.max.y),
        );
        let rect = Rect::from_min_max(top, bottom);
        ui.painter().rect_filled(rect, 0.0, selection);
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
        let fill = match (is_selected, response.hovered) {
            (true, _) => palette.selection_fill,
            (false, true) => palette.hover,
            (false, false) => palette.elevated,
        };
        painter.rect_filled(*rect, style.rounding.small, fill);
        // On the side of the pole.
        let is_left = rect.min.x + 0.5 >= line.x_of(marker.time_seconds).round();
        let left = if is_left {
            rect.min.x
        } else {
            rect.max.x - edge
        };
        let mark = Rect::from_min_size(Pos2::new(left, rect.min.y), Vec2::new(edge, rect.height()));
        painter.rect_filled(mark, 0.0, if is_selected { selection } else { color });
        if is_selected {
            painter.rect_stroke(*rect, style.rounding.small, 1.0, selection);
        }
        let font = style.fonts.body;
        let height = painter.measure_text(text, font, None).y;
        let place = Pos2::new(rect.min.x + 8.0, rect.center().y - height * 0.5);
        painter.text(place, text, font, palette.text, None);
        if response.hovered {
            ui.ctx_mut().set_cursor_icon(CursorIcon::ResizeEw);
        }
        if response.hovered && !response.pressed {
            let time = time_in_words(marker.time_seconds);
            let frame = frame_in_words(marker.time_seconds);
            let tip = Tooltip::new(format!("{} at {time}\n{frame}", marker.name));
            // Over the character: the other flags stay in sight.
            tip.above(line.rect).show_for(ui, *rect);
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

fn details(ui: &mut Ui, doc: &mut ClipDoc, panel: &mut Panel, to_name: Option<usize>) {
    if let Some(why) = &doc.problem {
        top_note(ui, Note::new(why).warning());
    }
    if doc.changed_on_disk && read_again(ui, "the markers") {
        if let Err(why) = doc.read_again() {
            doc.problem = Some(why);
        }
    }
    let has_several = doc.names().len() > 1;
    let title = if has_several { "Clip" } else { "Preview" };
    section_named(ui, "Clip", title, |ui| {
        if has_several {
            clip_row(ui, doc);
        }
        character_row(ui, doc, panel);
    });
    section(ui, "Markers", |ui| markers(ui, doc, panel, to_name));
    // As many as the arrow keys go through.
    let frames = (doc.length() / STEP).round() as u32;
    let bones = match &doc.preview.skeleton {
        Some(all) => format!("{} of {}", doc.count_moved(), all.bones.len()),
        None => doc.count_moved().to_string(),
    };
    let facts = [
        ("Length", time_in_words(doc.length())),
        ("Frames (30 fps)", frames.to_string()),
        ("Bones that move", bones),
    ];
    let nothing = "Nothing yet. Choose this clip in an animation graph or a blend space.";
    facts::used_by(ui, AssetDocKind::Clip, &doc.path, nothing, panel);
    facts::about(ui, &facts);
}

fn clip_row(ui: &mut Ui, doc: &mut ClipDoc) {
    let names: Vec<String> = doc.names().into_iter().map(String::from).collect();
    let mut shown = doc.shown();
    let row = FormRow::new("Clip")
        .help("This file has several")
        .label_width(label_width(ui.available_size().x));
    row.show(ui, |ui| {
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
        help: "Plays the clip here. It is not saved with it",
        can_be_none: false,
        in_file: true,
        ..AssetField::new(
            Id::new(("clip character", &doc.path)),
            "Character",
            &[AssetType::Mesh, AssetType::Model],
        )
    };
    let (_, chosen) = field.show(ui, &path, panel.assets, panel.icons);
    if let Some(chosen) = chosen.filter(|chosen| *chosen != path) {
        doc.preview.choose(chosen);
    }
}

fn markers(ui: &mut Ui, doc: &mut ClipDoc, panel: &Panel, to_name: Option<usize>) {
    let style = ui.style();
    let secondary = style.palette.text_secondary;
    let frame_w = frame_width(ui, doc);
    if doc.markers().is_empty() {
        let text = "No markers yet. Press M to mark a moment such as a foot touching the ground.";
        note(ui, Note::new(text));
    } else {
        let head = ui.allocate(Vec2::new(ui.available_size().x, style.fonts.body * 1.5));
        // Each above the left edge of its fields.
        let mut left = head.min.x;
        for (name, width) in [("Time", TIME_W), ("Frame", frame_w)] {
            line_text(ui, left, head, width, name, secondary);
            left += width + FIELD_GAP;
        }
        let room = (head.max.x - left).max(1.0);
        line_text(ui, left, head, room, "Name", secondary);
    }
    // The name of the selected one, as a click on it does.
    if panel.has_key(ui, Key::F(2)) {
        doc.to_name = doc.selected();
    }
    let mut delete = None;
    for at in 0..doc.markers().len() {
        // `markers/1/time`, `…/name`, `…/delete`.
        let is_deleted = ui.named_in(&["markers", &(at + 1).to_string()], |ui| {
            marker_row(ui, doc, at, panel, (to_name == Some(at), frame_w))
        });
        if is_deleted {
            delete = Some(at);
        }
    }
    if let Some(at) = delete {
        doc.delete_marker(at);
    }
    let add = Button::add(ui, "Add Marker").tooltip(ADD_TIP);
    if add.takes_focus(false).tab_stop().show(ui).clicked {
        doc.add_marker(doc.now);
    }
}

/// Returns whether it is to be deleted. `is_named`: its name gets the keyboard now.
fn marker_row(
    ui: &mut Ui,
    doc: &mut ClipDoc,
    at: usize,
    panel: &Panel,
    (is_named, frame_w): (bool, f32),
) -> bool {
    let style = ui.style();
    let height = style.metrics.control_height;
    let fields = ui.allocate(Vec2::new(ui.available_size().x, height));
    // The fields are where those of all rows are. The ground of the row goes from edge to
    // edge of the part, as its bar does: it does not end somewhere beside the fields.
    let part = ui.clip_rect();
    let row = Rect::from_min_max(
        Pos2::new(part.min.x, fields.min.y - ROW_EDGE),
        Pos2::new(part.max.x, fields.max.y + ROW_EDGE),
    );
    let id = Id::new(("marker row", &doc.path, doc.shown(), at));
    ui.name_next("row");
    let response = ui.interact(id, row);
    ui.record(id, WidgetKind::Button, "row", row);
    if response.clicked {
        doc.go_to(at);
    }
    if doc.selected() == Some(at) {
        ui.painter().selected_row(row, 0.0, &style);
        if std::mem::take(&mut doc.reveals) {
            reveal(ui, &doc.path, row);
        }
    } else if response.hovered {
        ui.painter().hovered_row(row, 0.0, &style);
    }
    let marker = doc.markers()[at].clone();
    let (mut time, mut name) = (marker.time_seconds, marker.name);
    let edge = fields.max.x - END_W;
    // The bin is 8 px after the name, where the fields of the other parts end. In a panel
    // too narrow for that the name goes on to there, and the bin is behind it.
    let fixed = TIME_W + frame_w + 2.0 * FIELD_GAP;
    let is_bin_inside = edge - fields.min.x - fixed - BIN_GAP - END_W >= LEAST_NAME;
    let (last, bin) = match is_bin_inside {
        true => (edge - BIN_GAP - END_W, edge - END_W),
        false => (edge, edge),
    };
    let place = Rect::from_min_max(fields.min, Pos2::new(last, fields.max.y));
    let length = doc.length();
    // Only the selected row has its fields: the first click on a row selects it and shows
    // its moment, and starts no typing. The others look as the fields that they become.
    let is_selected = doc.selected() == Some(at);
    let (moved, field) = in_place(ui, id.with("fields"), place, |ui| {
        let moved = match is_selected {
            true => {
                ui.name_next("time");
                time_field(&mut time, length).show_full(ui).changed
            }
            false => {
                let text = format!("{time:.3}");
                quiet_field(ui, "time", &text, "s", TIME_W);
                false
            }
        };
        let text = frame_number(marker.time_seconds);
        let words = frame_in_words(marker.time_seconds);
        ui.name_next("frame");
        let slot = ReadSlot::number(&text, "").why(&words).width(frame_w);
        match is_selected {
            true => slot.over(style.palette.selection_fill).show(ui),
            false => slot.show(ui),
        };
        let room = ui.available_size().x.max(1.0);
        let field = match is_selected {
            true => {
                ui.name_next("name");
                let field = TextEdit::new(&mut name).hint("Name").width(room);
                Some(field.request_focus(is_named).show_full(ui))
            }
            false => {
                quiet_field(ui, "name", &name, "", room);
                None
            }
        };
        (moved, field)
    });
    let end = Rect::from_min_size(Pos2::new(bin, place.min.y), Vec2::new(END_W, height));
    // While somebody types, only the row of the caret has it: the pointer rests anywhere.
    let is_typing = ui.ctx().text_has_keys();
    let is_shown = doc.selected() == Some(at) || (!is_typing && ui.contains_pointer(row));
    let is_deleted = in_place(ui, id.with("end"), end, |ui| {
        ui.name_next("delete");
        let color = match ui.contains_pointer(end) {
            true => theme::Palette::invariant_status().error,
            false => ui.style().palette.text_secondary,
        };
        let icon = panel.icon("delete").filter(|_| is_shown);
        let button = Button::new("").icon(icon).ghost();
        let button = button.exact_size(end.size()).icon_tint(color);
        // It goes with the click, and Ctrl+Z must still undo.
        let button = button.takes_focus(false);
        let button = button.tooltip("Delete Marker (Del)");
        button.show(ui).clicked
    });
    if moved {
        doc.move_marker(at, time);
        doc.go_to(at);
    }
    let Some(field) = field else {
        return is_deleted;
    };
    if field.focused {
        leave_field_hints(ui, NAME_HINTS);
    }
    match field.cancelled {
        true => doc.cancel_rename(at),
        false => doc.rename_marker(at, name),
    }
    is_deleted
}

/// A field of a row that is not selected: a number with its unit, or words. The click on
/// it is that on its row.
fn quiet_field(ui: &mut Ui, name: &str, text: &str, unit: &str, width: f32) {
    let style = ui.style();
    let rect = ui.allocate(Vec2::new(width, style.metrics.control_height));
    let (font, family) = match unit.is_empty() {
        true => (style.fonts.body, FontFamily::Ui),
        false => (style.fonts.mono, FontFamily::Mono),
    };
    // With the edge of the field that it becomes, stronger under the pointer.
    let edge = match ui.contains_pointer(rect) {
        true => style.palette.stroke_strong,
        false => style.palette.stroke,
    };
    let mut painter = ui.painter();
    painter.rect_filled(rect, style.rounding.widget, style.palette.input);
    painter.rect_stroke(rect, style.rounding.widget, style.metrics.border, edge);
    let small = style.fonts.small;
    let of_unit = painter.measure_text_family(unit, small, None, FontFamily::Mono);
    let end = rect.max.x - FIELD_PAD - of_unit.x;
    let middle = rect.center().y;
    let room = (end - rect.min.x - 2.0 * FIELD_PAD).max(1.0);
    let shown = painter.elide_family(text, font, room, Elide::End, family);
    let line = painter.measure_text_family(&shown, font, None, family).y;
    let at = Pos2::new(rect.min.x + FIELD_PAD, middle - line * 0.5);
    painter.text_family(at, &shown, font, style.palette.text, None, family);
    let at = Pos2::new(end, middle - of_unit.y * 0.5);
    let color = style.palette.text_secondary;
    painter.text_family(at, unit, small, color, None, FontFamily::Mono);
    ui.name_next(name);
    let id = ui.alloc_id(("quiet field", name));
    ui.record(id, WidgetKind::Label, text, rect);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_between_two_frames_says_so() {
        assert_eq!(frame_in_words(0.4), "Frame 12");
        assert_eq!(frame_in_words(0.367), "Frame 11");
        assert_eq!(frame_in_words(0.55), "Between frames 16 and 17");
        assert_eq!(frame_in_words(0.0), "Frame 0");
        // As a number beside the time.
        assert_eq!(frame_number(0.367), "11");
        assert_eq!(frame_number(0.55), "16\u{2013}17");
        assert_eq!(frame_number(0.4), "12");
        assert_eq!(frame_number(0.0), "0");
    }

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
