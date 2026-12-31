//! Draws the tab of a picture: its texels, and what to know about its file.

use crusty_gui::context::{CursorIcon, Ui};
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::PaintCmd;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, FormRow, Label};

use super::material_preview::BACKDROP;
use super::texture::{Channels, Look, Shown, TextureDoc};
use super::{note, split_bar, Panel};
use crate::engine::editor::document_frame::{section, DocumentFrame};
use crate::engine::editor::pick_list::line_text;
use crate::engine::editor::row_layout::label_width;
use crate::engine::editor::theme;
use crate::engine::editor::widgets::segmented_control;

const HINTS: &[(&str, &str)] = &[("Drag", "Move"), ("Wheel", "Zoom")];
const LOOKS: [&str; 2] = ["Fit", "1:1"];
/// One square of the pattern behind what can be seen through.
const SQUARE: f32 = 8.0;

pub(super) fn show(ui: &mut Ui, rect: Rect, doc: &mut TextureDoc, panel: Panel) {
    let path = doc.path.clone();
    let frame = DocumentFrame {
        path: &path,
        kind: "Texture",
        icon: panel.icons.get("texture").copied(),
        color: "vfx",
        hints: HINTS,
    };
    frame.show(
        ui,
        rect,
        doc,
        |ui, room, doc| canvas(ui, room, doc, &panel),
        |ui, doc| details(ui, doc, &panel),
    );
}

fn canvas(ui: &mut Ui, room: Rect, doc: &mut TextureDoc, panel: &Panel) {
    let (bar, view) = split_bar(ui, room);
    tools(ui, bar, view, doc, panel);
    if view.width() < 1.0 || view.height() < 1.0 {
        return;
    }
    move_and_zoom(ui, view, doc);
    ui.painter().rect_filled(view, 0.0, BACKDROP);
    let place = doc.place(view);
    let (_, all) = ui.ctx().pixel_size(place);
    let scale = match place.height() > 0.0 {
        true => all as f32 / place.height(),
        false => 1.0,
    };
    doc.wanted = Some(Shown {
        channels: doc.channels,
        power: doc.power_for(doc.zoom_in(view), scale),
    });
    // Zoomed in, it is larger than its place.
    ui.ctx_mut().paint.push(PaintCmd::PushClip(view));
    if doc.has_alpha && doc.channels == Channels::All {
        checkers(ui, place, view);
    }
    if let Some(texture) = panel.texture {
        ui.painter().image(place, texture, Color::WHITE);
    }
    // Else nobody sees where a dark one ends.
    let edge = ui.style().palette.stroke_strong;
    ui.painter().rect_stroke(place, 0.0, 1.0, edge);
    ui.ctx_mut().paint.push(PaintCmd::PopClip);
}

fn tools(ui: &mut Ui, bar: Rect, view: Rect, doc: &mut TextureDoc, panel: &Panel) {
    let style = ui.style();
    let pad = style.spacing.padding;
    let height = style.metrics.control_height;
    let top = bar.center().y - height * 0.5;
    let group =
        |left: f32, width: f32| Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height));
    let channels = group(bar.min.x + pad, 160.0);
    let now = Channels::ALL.iter().position(|it| *it == doc.channels);
    let labels = &Channels::LABELS;
    let clicked = segmented_control(ui, "channels", channels, labels, now.unwrap_or(0), true);
    if let Some(chosen) = clicked.and_then(|at| Channels::ALL.get(at)) {
        doc.channels = *chosen;
    }

    let looks = group(channels.max.x + pad, 80.0);
    let known = [Look::FIT.zoom, Look::ONE_TO_ONE.zoom];
    let now = known.iter().position(|zoom| *zoom == doc.look.zoom);
    let mut clicked =
        segmented_control(ui, "zoom", looks, &LOOKS, now.unwrap_or(LOOKS.len()), true);
    show_tooltip_for(ui, looks, "All of it (F), or one pixel for each texel (1)");
    if panel.has_keys {
        let input = &ui.ctx().input;
        let is_pressed = |key| input.key_pressed(Key::Char(key));
        let by_key = [is_pressed('f'), is_pressed('1')].iter().position(|it| *it);
        clicked = by_key.or(clicked);
    }
    match clicked {
        Some(0) => doc.look = Look::FIT,
        Some(_) => doc.look = Look::ONE_TO_ONE,
        None => {}
    }

    let left = looks.max.x + pad;
    let room = (bar.max.x - pad - left).max(1.0);
    let pointer = ui.ctx().input.pointer_pos;
    let pointer = pointer.filter(|at| view.contains(*at));
    let texel = pointer.and_then(|at| doc.texel_at(view, at));
    let zoom = format!("{:.0} %", doc.zoom_in(view) * 100.0);
    let text = match texel {
        Some((x, y, [r, g, b, a])) => {
            format!("{zoom} \u{B7} {x}, {y} \u{B7} R {r}  G {g}  B {b}  A {a}")
        }
        None => zoom,
    };
    line_text(ui, left, bar, room, &text, style.palette.text_secondary);
}

fn move_and_zoom(ui: &mut Ui, view: Rect, doc: &mut TextureDoc) {
    let id = Id::new(("picture", &doc.path));
    ui.name_next("view");
    let response = ui.interact(id, view);
    ui.record(id, WidgetKind::Image, "view", view);
    let input = &ui.ctx().input;
    let (pointer, wheel) = (input.pointer_pos, input.scroll_delta.y);
    let is_moved = response.pressed || (input.middle_down && response.hovered);
    let from = doc.dragged_from.take();
    if is_moved {
        if let (Some(from), Some(at)) = (from, pointer) {
            if from != at {
                let zoom = doc.zoom_in(view);
                doc.look.zoom = Some(zoom);
                doc.look.offset += at - from;
            }
        }
        doc.dragged_from = pointer;
    }
    if response.hovered {
        ui.ctx_mut().set_cursor_icon(match is_moved {
            true => CursorIcon::Grabbing,
            false => CursorIcon::Grab,
        });
        if let Some(at) = pointer.filter(|_| wheel != 0.0) {
            // As in the curve and graph canvases: a step of the wheel is a tenth or so.
            doc.zoom_at(view, at, (wheel * 0.0025).exp());
        }
    }
}

/// The pattern that says that something can be seen through, in the part of `place` that is in
/// `view`.
fn checkers(ui: &mut Ui, place: Rect, view: Rect) {
    let seen = place.intersect(view);
    if seen.width() <= 0.0 || seen.height() <= 0.0 {
        return;
    }
    let palette = ui.style().palette;
    ui.painter().rect_filled(seen, 0.0, palette.active);
    let count = |length: f32| (length / SQUARE).ceil() as u32;
    let (mut corners, mut triangles) = (Vec::new(), Vec::new());
    for row in 0..count(seen.height()) {
        for column in (row % 2..count(seen.width())).step_by(2) {
            let min = seen.min + Vec2::new(column as f32, row as f32) * SQUARE;
            let max = Pos2::new(
                (min.x + SQUARE).min(seen.max.x),
                (min.y + SQUARE).min(seen.max.y),
            );
            let first = corners.len() as u32;
            let square = [min, Pos2::new(max.x, min.y), max, Pos2::new(min.x, max.y)];
            corners.extend(square.map(|at| (at, palette.stroke_strong)));
            triangles.extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
        }
    }
    ui.painter().mesh(corners, triangles);
}

fn details(ui: &mut Ui, doc: &mut TextureDoc, panel: &Panel) {
    if let Some(why) = &doc.problem {
        let warning = theme::Palette::invariant_status().warning;
        note(ui, panel.icons.get("warning").copied(), warning, why);
    }
    section(ui, "File", |ui| {
        let folder = doc
            .path
            .rsplit_once('/')
            .map_or("content", |(folder, _)| folder);
        fact(ui, "Folder", folder);
        for (label, text) in &doc.facts {
            fact(ui, label, text);
        }
    });
    section(ui, "In the game", |ui| {
        let side = doc.picture.width().max(doc.picture.height());
        fact(ui, "Mip levels", &(side.ilog2() + 1).to_string());
        let icon = panel.icons.get("info").copied();
        let text = "The game gets a compressed copy of it. The material slot that uses it \
                    decides whether it holds color, bumps or data, so there is nothing to \
                    set here.";
        let color = ui.style().palette.text_secondary;
        note(ui, icon, color, text);
    });
}

/// A row with a value that nobody can change here.
pub(super) fn fact(ui: &mut Ui, label: &str, text: &str) {
    let row = FormRow::new(label).label_width(label_width(ui.available_size().x));
    row.no_reset().show(ui, |ui| {
        let style = ui.style();
        let room = ui.available_size().x;
        let shown = ui.painter().elide(text, style.fonts.body, room, Elide::End);
        let is_whole = shown == text;
        let label = Label::new(shown).color(style.palette.text).wrap(false);
        let rect = label.show(ui).rect;
        if !is_whole {
            show_tooltip_for(ui, rect, text);
        }
    });
}
