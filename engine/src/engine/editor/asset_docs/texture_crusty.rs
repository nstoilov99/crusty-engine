//! Draws the tab of a picture: its texels, and what to know about its file.

use crusty_gui::context::{CursorIcon, Ui};
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::PaintCmd;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Note};

use super::facts;
use super::material_preview::BACKDROP;
use super::texture::{Channels, Ground, Look, Shown, TextureDoc};
use super::{split_bar, Panel};
use crate::engine::editor::document_frame::DocumentFrame;
use crate::engine::editor::pick_list::line_text;
use crate::engine::editor::widgets::{segmented_control, segmented_width};

const HINTS: &[(&str, &str)] = &[
    ("Drag", "Move"),
    ("Wheel", "Zoom"),
    ("F", "Fit"),
    ("1", "Actual size"),
];
const LOOKS: [&str; 2] = ["Fit", "1:1"];
/// One square of the pattern behind what can be seen through.
const SQUARE: f32 = 12.0;

pub(super) fn show(ui: &mut Ui, rect: Rect, doc: &mut TextureDoc, mut panel: Panel) {
    let path = doc.path.clone();
    let frame = DocumentFrame {
        path: &path,
        kind: "Texture",
        icon: panel.icons.get("texture").copied(),
        color: "vfx",
        hints: HINTS,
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

fn canvas(ui: &mut Ui, room: Rect, doc: &mut TextureDoc, panel: &Panel) {
    let (bar, view) = split_bar(ui, room);
    tools(ui, bar, view, doc, panel);
    if view.width() < 1.0 || view.height() < 1.0 {
        return;
    }
    move_and_zoom(ui, view, doc);
    let palette = ui.style().palette;
    let (around, checks) = match doc.ground {
        Ground::Dark => (BACKDROP, Some([palette.hover, palette.active])),
        Ground::Light => (
            palette.text_secondary,
            Some([palette.text, palette.text_secondary]),
        ),
        Ground::Black => (Color::BLACK, None),
    };
    ui.painter().rect_filled(view, 0.0, around);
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
    let has_holes = doc.has_alpha && doc.flat[3] != Some(255);
    if let Some(colors) = checks.filter(|_| has_holes && doc.channels == Channels::All) {
        checkers(ui, place, view, colors);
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
    let mut left = bar.min.x + pad;
    let mut choice = |ui: &mut Ui, name: &str, labels: &[&str], now: Option<usize>, tip: &str| {
        let size = Vec2::new(segmented_width(ui, labels), style.metrics.control_height);
        let at = Pos2::new(left, bar.center().y - size.y * 0.5);
        let rect = Rect::from_min_size(at, size);
        // In a narrow tab the last ones have no room.
        if rect.max.x > bar.max.x {
            return None;
        }
        left = rect.max.x + pad;
        let clicked = segmented_control(ui, name, rect, labels, now.unwrap_or(labels.len()), true);
        show_tooltip_for(ui, rect, tip);
        clicked
    };

    let now = Channels::ALL.iter().position(|it| *it == doc.channels);
    let tip = "All colors, or one channel alone in gray";
    let clicked = choice(ui, "channels", &Channels::LABELS, now, tip);
    if let Some(chosen) = clicked.and_then(|at| Channels::ALL.get(at)) {
        doc.channels = *chosen;
    }

    let known = [Look::FIT.zoom, Look::ONE_TO_ONE.zoom];
    let now = known.iter().position(|zoom| *zoom == doc.look.zoom);
    let tip = "All of it (F), or one pixel for each texel (1)";
    let clicked = choice(ui, "zoom", &LOOKS, now, tip);
    let is_pressed = |key| panel.has_key(ui, Key::Char(key));
    let by_key = [is_pressed('f'), is_pressed('1')].iter().position(|it| *it);
    match by_key.or(clicked) {
        Some(0) => doc.look = Look::FIT,
        Some(_) => doc.look = Look::ONE_TO_ONE,
        None => {}
    }

    let now = Ground::ALL.iter().position(|it| *it == doc.ground);
    let tip = "What is around it and behind its transparent parts";
    let clicked = choice(ui, "ground", &Ground::LABELS, now, tip);
    if let Some(chosen) = clicked.and_then(|at| Ground::ALL.get(at)) {
        doc.ground = *chosen;
    }

    let room = (bar.max.x - pad - left).max(1.0);
    let pointer = ui.ctx().input.pointer_pos;
    let pointer = pointer.filter(|at| view.contains(*at));
    let texel = pointer.and_then(|at| doc.texel_at(view, at));
    let text = in_words(doc.zoom_in(view), doc.channels, doc.flat, texel);
    line_text(ui, left, bar, room, &text, style.palette.text_secondary);
    ui.name_next("readout");
    let id = Id::new(("readout", &doc.path));
    let rect = Rect::from_min_max(Pos2::new(left, bar.min.y), bar.max);
    ui.record_named(id, WidgetKind::Label, &text, rect);
    let size = ui.painter().measure_text(&text, style.fonts.body, None).x;
    if size > room && ui.contains_pointer(rect) {
        show_tooltip_for(ui, rect, &text);
    }
}

/// How large it is shown, what the texel under the pointer holds, and what one channel alone
/// means.
fn in_words(
    zoom: f32,
    channels: Channels,
    flat: [Option<u8>; 4],
    texel: Option<(u32, u32, [u8; 4])>,
) -> String {
    let mut parts = vec![format!("{:.0} %", zoom * 100.0)];
    let percent = |alpha: u8| (f32::from(alpha) / 2.55).round();
    match (texel, channels.one()) {
        (Some((x, y, [r, g, b, a])), None) => {
            parts.push(format!("{x}, {y}"));
            parts.push(format!("R {r}  G {g}  B {b}  A {a} ({} %)", percent(a)));
        }
        (Some((x, y, values)), Some(one)) => {
            parts.push(format!("{x}, {y}"));
            let (name, value) = (channels.name(), values[one]);
            parts.push(match channels {
                Channels::Alpha => format!("{name} {value} ({} %)", percent(value)),
                _ => format!("{name} {value}"),
            });
        }
        (None, _) => {}
    }
    if let Some(one) = channels.one() {
        let (name, is_alpha) = (channels.name(), channels == Channels::Alpha);
        parts.push(match flat[one] {
            Some(255) if is_alpha => "Alpha is 255 everywhere: nothing is transparent".into(),
            Some(value) => format!("{name} is {value} everywhere"),
            None if is_alpha => "White is opaque, black is transparent".into(),
            None => format!("White is a lot of {}", name.to_lowercase()),
        });
    }
    parts.join(" \u{B7} ")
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
fn checkers(ui: &mut Ui, place: Rect, view: Rect, colors: [Color; 2]) {
    let seen = place.intersect(view);
    if seen.width() <= 0.0 || seen.height() <= 0.0 {
        return;
    }
    ui.painter().rect_filled(seen, 0.0, colors[0]);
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
            corners.extend(square.map(|at| (at, colors[1])));
            triangles.extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
        }
    }
    ui.painter().mesh(corners, triangles);
}

fn details(ui: &mut Ui, doc: &mut TextureDoc, panel: &mut Panel) {
    if let Some(why) = &doc.problem {
        Note::new(why).warning().show(ui);
    }
    facts::file(ui, &doc.path, &doc.facts, panel);
    let text = "The game gets a compressed copy of it. The slot of the material decides whether \
                it holds color, bumps or data.";
    Note::new(text).show(ui);
    let nothing = "Nothing yet. Open a material and choose this texture as one of its maps.";
    facts::used_by(ui, &doc.path, nothing, panel);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readout_says_what_one_channel_means() {
        let texel = Some((3, 4, [10, 20, 30, 51]));
        let none = [None; 4];
        assert_eq!(in_words(0.45, Channels::All, none, None), "45 %");
        assert_eq!(
            in_words(1.0, Channels::All, none, texel),
            "100 % \u{B7} 3, 4 \u{B7} R 10  G 20  B 30  A 51 (20 %)"
        );
        assert_eq!(
            in_words(1.0, Channels::Alpha, none, texel),
            "100 % \u{B7} 3, 4 \u{B7} Alpha 51 (20 %) \u{B7} White is opaque, black is transparent"
        );
        let opaque = [None, None, None, Some(255)];
        let text = in_words(1.0, Channels::Alpha, opaque, None);
        assert!(text.ends_with("Alpha is 255 everywhere: nothing is transparent"));
        let flat = [Some(7), None, None, None];
        let text = in_words(1.0, Channels::Red, flat, None);
        assert!(text.ends_with("Red is 7 everywhere"), "{text}");
    }
}
