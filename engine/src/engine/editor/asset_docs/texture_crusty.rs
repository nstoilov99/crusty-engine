//! Draws the tab of a picture: its texels, and what to know about its file.

use crusty_gui::context::{CursorIcon, Ui};
use crusty_gui::id::Id;
use crusty_gui::input::{GestureEnd, Key, DRAG_THRESHOLD};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::PaintCmd;
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, DragValue, Note};

use super::facts;
use super::texture::{Channels, Ground, Look, Shown, TextureDoc, LEAST_ZOOM, MOST_ZOOM};
use super::{in_place, split_bar, top_note, Panel};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::editor::asset_browser::BrowserKind;
use crate::engine::editor::document_frame::DocumentFrame;
use crate::engine::editor::file_menu::FileMenu;
use crate::engine::editor::pick_list::line_text;
use crate::engine::editor::preview_stage::PREVIEW_BG;
use crate::engine::editor::theme;
use crate::engine::editor::widgets::{segmented_control, segmented_width};

const HINTS: &[(&str, &str)] = &[
    ("", "Drag to move"),
    ("", "Scroll to zoom"),
    ("F", "Fit"),
    ("1", "Actual size"),
    ("Enter", "Pin pixel"),
];
const PINNED_HINTS: &[(&str, &str)] = &[
    ("Esc", "Unpin pixel"),
    HINTS[0],
    HINTS[1],
    HINTS[2],
    HINTS[3],
];
const LOOKS: [&str; 2] = ["Fit", "1:1"];
/// Of the field with the zoom.
const ZOOM_W: f32 = 64.0;
/// With less room than this the words about a channel are left out.
const LEAST_MEANING: f32 = 100.0;
/// From this zoom on the pinned pixel has corners around it, and a cross below it.
const CORNERS_FROM: f32 = 4.0;
/// What a texture leaves to the material that uses it.
const NOT_HERE: &str = "How it is filtered and repeated is set by the material.";
/// What Dark, Light and Black are of, and the gap behind that word.
const GROUND: &str = "Background";
const NAME_GAP: f32 = 8.0;
/// One square of the pattern behind what can be seen through.
const SQUARE: f32 = 12.0;

pub(super) fn show(ui: &mut Ui, rect: Rect, doc: &mut TextureDoc, mut panel: Panel) {
    let path = doc.path.clone();
    let file = FileMenu::new(&path, panel.assets);
    let frame = DocumentFrame {
        path: &path,
        file: &file,
        kind: BrowserKind::of_type(AssetType::Texture),
        icons: panel.icons,
        part: None,
        hints: if doc.pinned.is_some() {
            PINNED_HINTS
        } else {
            HINTS
        },
    };
    let mut both = (doc, &mut panel);
    frame.show(
        ui,
        rect,
        &mut both,
        |ui, room, (doc, panel)| canvas(ui, room, doc, panel),
        |ui, (doc, panel)| details(ui, doc, panel),
    );
    file.act(panel.assets);
}

fn canvas(ui: &mut Ui, room: Rect, doc: &mut TextureDoc, panel: &Panel) {
    let (bar, view) = split_bar(ui, room);
    if view.width() < 1.0 || view.height() < 1.0 {
        return;
    }
    let click = move_and_zoom(ui, view, doc);
    let point = ui
        .ctx()
        .input
        .pointer_pos
        .filter(|_| ui.contains_pointer(view));
    let pin = click.or_else(|| {
        point.filter(|_| panel.has_key(ui, Key::Enter) && ui.ctx().memory.focused_widget.is_none())
    });
    if panel.has_key(ui, Key::Escape) {
        doc.pinned = None;
    } else if let Some(at) = pin {
        doc.pinned = doc.texel_at(view, at).map(|(x, y, _)| (x, y));
    }
    tools(ui, bar, view, doc, panel);
    let palette = ui.style().palette;
    let (around, checks) = match doc.ground {
        Ground::Dark => (PREVIEW_BG, Some([palette.hover, palette.active])),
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
    let is_checked = doc.has_holes() && doc.channels == Channels::All;
    if let Some(colors) = checks.filter(|_| is_checked) {
        checkers(ui, place, view, colors);
    }
    if let Some(texture) = panel.texture {
        ui.painter().image(place, texture, Color::WHITE);
    }
    // Else nobody sees where a dark one ends.
    let edge = ui.style().palette.stroke_strong;
    ui.painter().rect_stroke(place, 0.0, 1.0, edge);
    if let Some((x, y)) = doc.pinned {
        let pixel = doc.pixel_rect(view, x, y);
        // Corners around a small pixel would cover what is beside it.
        match doc.zoom_in(view) < CORNERS_FROM {
            true => pin_cross(ui, pixel),
            false => pin_marks(ui, pixel),
        }
    }
    if let Some((x, y, _)) = doc.sample(view, point).filter(|_| doc.zoom_in(view) >= 4.0) {
        let cell = doc.pixel_rect(view, x, y);
        let mut painter = ui.painter();
        painter.rect_stroke(cell.expand(1.0), 0.0, 1.0, Color::BLACK);
        painter.rect_stroke(cell, 0.0, 1.0, Color::WHITE);
    }
    ui.ctx_mut().paint.push(PaintCmd::PopClip);
}

/// The pinned pixel where it is small: a fine cross that ends before it, so that the pixel
/// and those beside it stay seen.
fn pin_cross(ui: &mut Ui, pixel: Rect) {
    const GAP: f32 = 2.0;
    const LONG: f32 = 7.0;
    let (c, half) = (pixel.center(), pixel.size() * 0.5);
    let arms = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)];
    // Dark below light: seen on every picture.
    let selection = theme::Palette::invariant_selection().outline;
    for (width, color) in [(3.0, Color::BLACK), (1.0, selection)] {
        let more = (width - 1.0) * 0.5;
        for (x, y) in arms {
            let from = Vec2::new(x * (half.x + GAP - more), y * (half.y + GAP - more));
            let to = Vec2::new(
                x * (half.x + GAP + LONG + more),
                y * (half.y + GAP + LONG + more),
            );
            // As wide across as the line is.
            let across = Vec2::new(y.abs(), x.abs()) * (width * 0.5);
            let (a, b) = (c + from, c + to);
            let min = Pos2::new(a.x.min(b.x), a.y.min(b.y)) - across;
            let max = Pos2::new(a.x.max(b.x), a.y.max(b.y)) + across;
            ui.painter()
                .rect_filled(Rect::from_min_max(min, max), 0.0, color);
        }
    }
}

/// Four corners around the pinned pixel: one alone is lost in a picture.
fn pin_marks(ui: &mut Ui, pixel: Rect) {
    const LEAST: f32 = 9.0;
    const LONG: f32 = 4.0;
    let size = pixel.width().max(pixel.height()).max(LEAST - 4.0) + 4.0;
    let around = Rect::from_center_size(pixel.center(), Vec2::splat(size));
    let corners = [
        (around.min, 1.0, 1.0),
        (Pos2::new(around.max.x, around.min.y), -1.0, 1.0),
        (Pos2::new(around.min.x, around.max.y), 1.0, -1.0),
        (around.max, -1.0, -1.0),
    ];
    // Dark below light: seen on every picture.
    let selection = theme::Palette::invariant_selection().outline;
    for (width, color) in [(4.0, Color::BLACK), (2.0, selection)] {
        let more = (width - 2.0) * 0.5;
        for (at, x, y) in corners {
            let across = [
                (at.x - more * x, at.x + (LONG + more) * x),
                (at.y - width * 0.5, at.y + width * 0.5),
            ];
            let down = [
                (at.x - width * 0.5, at.x + width * 0.5),
                (at.y - more * y, at.y + (LONG + more) * y),
            ];
            for [(left, right), (top, bottom)] in [across, down] {
                let min = Pos2::new(left.min(right), top.min(bottom));
                let max = Pos2::new(left.max(right), top.max(bottom));
                let rect = Rect::from_min_max(min, max);
                ui.painter().rect_filled(rect, 0.0, color);
            }
        }
    }
}

fn tools(ui: &mut Ui, bar: Rect, view: Rect, doc: &mut TextureDoc, panel: &Panel) {
    let mut left = bar.min.x + ui.style().spacing.padding;

    let now = Channels::ALL.iter().position(|it| *it == doc.channels);
    let tip = "Channel\nAll colors, or one alone in gray";
    let clicked = choice(
        ui,
        bar,
        &mut left,
        "channels",
        &Channels::LABELS,
        now,
        true,
        tip,
    );
    if let Some(chosen) = clicked.and_then(|at| Channels::ALL.get(at)) {
        doc.channels = *chosen;
    }

    // At the right end, as everywhere. The rest of the bar ends before it.
    let whole = bar;
    let pad = ui.style().spacing.padding;
    let looks_w = segmented_width(ui, &LOOKS);
    let mut at = bar.max.x - pad - looks_w;
    let zoom_at = at - 6.0 - ZOOM_W;
    let known = [Look::FIT.zoom, Look::ONE_TO_ONE.zoom];
    let now = known.iter().position(|zoom| *zoom == doc.look.zoom);
    let tip = "Zoom\nFit (F) shows all of it, 1:1 (1) one pixel for each texel";
    let clicked = choice(ui, whole, &mut at, "zoom", &LOOKS, now, true, tip);
    let is_pressed = |key| panel.has_key(ui, Key::Char(key));
    let by_key = [is_pressed('f'), is_pressed('1')].iter().position(|it| *it);
    match by_key.or(clicked) {
        Some(0) => doc.look = Look::FIT,
        Some(_) => doc.look = Look::ONE_TO_ONE,
        None => {}
    }
    let has_zoom = zoom_at > left;
    if has_zoom {
        zoom_field(ui, bar, zoom_at, view, doc);
    }
    let end = if has_zoom { zoom_at } else { at };
    let bar = Rect::from_min_max(bar.min, Pos2::new(end.max(left), bar.max.y));
    // Behind a picture that lets nothing through nobody sees one.
    if doc.has_holes() {
        divider(ui, bar, &mut left);
        let now = Ground::ALL.iter().position(|it| *it == doc.ground);
        let tip = "Background\nAround it and behind its transparent parts";
        let labels = &Ground::LABELS;
        // Its name before it, where both have room: the three could be a filter of the picture.
        let style = ui.style();
        let name = ui.painter().measure_text(GROUND, style.fonts.body, None).x;
        if left + name + NAME_GAP + segmented_width(ui, labels) <= bar.max.x {
            line_text(
                ui,
                left,
                bar,
                name + 1.0,
                GROUND,
                style.palette.text_secondary,
            );
            left += name + NAME_GAP;
        }
        let clicked = choice(ui, bar, &mut left, "ground", labels, now, true, tip);
        if let Some(chosen) = clicked.and_then(|at| Ground::ALL.get(at)) {
            doc.ground = *chosen;
        }
    }
    let zoom = format!("{:.0}%", doc.zoom_in(view) * 100.0);
    let color = ui.style().palette.text_secondary;

    let pointer = ui.ctx().input.pointer_pos;
    let pointer = pointer.filter(|_| ui.contains_pointer(view));
    let texel = doc.sample(view, pointer);
    let end = readout(ui, bar, left, doc, texel);
    let meaning = meaning_of(doc.channels, doc.flat).unwrap_or_default();
    let words = [Some(zoom), texel.map(texel_in_words), Some(meaning.clone())];
    let words: Vec<_> = words.into_iter().flatten().collect();
    ui.name_next("readout");
    let rect = Rect::from_min_max(Pos2::new(left.min(bar.max.x), bar.min.y), bar.max);
    let id = Id::new(("readout", &doc.path));
    ui.record_named(id, WidgetKind::Label, &words.join(" \u{B7} "), rect);
    if meaning.is_empty() || end - left < LEAST_MEANING {
        return;
    }
    divider(ui, bar, &mut left);
    let room = (end - left).max(1.0);
    line_text(ui, left, bar, room, &meaning, color);
    let font = ui.style().fonts.body;
    let size = ui.painter().measure_text(&meaning, font, None);
    let rect = Rect::from_min_max(Pos2::new(left, bar.min.y), Pos2::new(end, bar.max.y));
    if size.x > room && ui.contains_pointer(rect) {
        show_tooltip_for(ui, rect, &meaning);
    }
}

/// How large it is now, to type another size. What is in the middle stays there.
fn zoom_field(ui: &mut Ui, bar: Rect, left: f32, view: Rect, doc: &mut TextureDoc) {
    let height = ui.style().metrics.control_height;
    let at = Pos2::new(left, bar.center().y - height * 0.5);
    let place = Rect::from_min_size(at, Vec2::new(ZOOM_W, height));
    let before = doc.zoom_in(view) * 100.0;
    let mut percent = before;
    let is_set = in_place(ui, Id::new(("zoom of", &doc.path)), place, |ui| {
        ui.name_next("percent");
        let field = DragValue::new(&mut percent).unit("%").decimals(0);
        let field = field.range(LEAST_ZOOM * 100.0..=MOST_ZOOM * 100.0);
        let field = field.range_line(false).speed(f64::from(before) * 0.01);
        field.width(ZOOM_W).show_full(ui).changed
    });
    if is_set {
        doc.zoom_at(view, view.center(), percent / before);
    }
}

/// One of a few at `left`, which goes on to where the next thing begins.
fn choice(
    ui: &mut Ui,
    bar: Rect,
    left: &mut f32,
    name: &str,
    labels: &[&str],
    now: Option<usize>,
    can_choose: bool,
    tip: &str,
) -> Option<usize> {
    let height = ui.style().metrics.control_height;
    let size = Vec2::new(segmented_width(ui, labels), height);
    let rect = Rect::from_min_size(Pos2::new(*left, bar.center().y - height * 0.5), size);
    // In a narrow tab the last ones have no room.
    if rect.max.x > bar.max.x {
        return None;
    }
    *left = rect.max.x + ui.style().spacing.padding;
    let clicked = segmented_control(
        ui,
        name,
        rect,
        labels,
        now.unwrap_or(labels.len()),
        can_choose,
    );
    show_tooltip_for(ui, rect, tip);
    clicked
}

/// Between two groups of the bar.
fn divider(ui: &mut Ui, bar: Rect, left: &mut f32) {
    let style = ui.style();
    if *left < bar.max.x {
        let (top, bottom) = (bar.min.y + 8.0, bar.max.y - 8.0);
        let color = style.palette.stroke_strong;
        let (from, to) = (Pos2::new(*left, top), Pos2::new(*left, bottom));
        ui.painter().line_segment(from, to, 1.0, color);
    }
    *left += style.spacing.padding;
}

/// What the texel under the pointer holds, at the right end of the bar: its color, its place
/// and its channels, each always at the same place. Returns where that begins.
fn readout(
    ui: &mut Ui,
    bar: Rect,
    left: f32,
    doc: &TextureDoc,
    texel: Option<(u32, u32, [u8; 4])>,
) -> f32 {
    const SWATCH: f32 = 14.0;
    const GAP: f32 = 10.0;
    let style = ui.style();
    let palette = style.palette;
    let (font, mono) = (style.fonts.mono, FontFamily::Mono);
    let digit = ui.painter().measure_text_family("0", font, None, mono);
    let most = format!("{}, {}", doc.picture.width(), doc.picture.height());
    // All of ASCII, and all of one width.
    let place_w = most.len() as f32 * digit.x;
    let channel_w = 5.0 * digit.x + GAP;
    const INSIDE: f32 = 8.0;
    // With the room of the ground of a pinned one, always: nothing moves with a click.
    let end = bar.max.x - style.spacing.padding - INSIDE;
    const PINNED: &str = "Pinned";
    let body = style.fonts.body;
    // Always with its room: nothing moves with a click.
    let pinned_w = ui.painter().measure_text(PINNED, body, None).x + GAP;
    let start = end - 4.0 * channel_w - place_w - GAP - SWATCH;
    let Some((x, y, texel)) = texel.filter(|_| start > left) else {
        return start.max(left);
    };
    let middle = bar.center().y;
    if doc.pinned.is_some() {
        // What was pinned stays to be read: its colour and its numbers on one read ground.
        let height = style.metrics.control_height;
        let ground = Rect::from_min_max(
            Pos2::new(start - INSIDE, middle - height * 0.5),
            Pos2::new(end + INSIDE, middle + height * 0.5),
        );
        let fill = style.read_ground();
        ui.painter()
            .rect_filled(ground, style.rounding.widget, fill);
    }
    if doc.pinned.is_some() && start - INSIDE - pinned_w > left {
        let at = start - INSIDE - pinned_w;
        line_text(ui, at, bar, pinned_w, PINNED, palette.text);
    }
    let [r, g, b, a] = texel;
    let swatch =
        Rect::from_center_size(Pos2::new(start + SWATCH * 0.5, middle), Vec2::splat(SWATCH));
    let mut painter = ui.painter();
    if a < 255 {
        // Something is behind it, as in the picture.
        let half = Vec2::splat(SWATCH * 0.5);
        painter.rect_filled(swatch, style.rounding.small, palette.hover);
        for at in [swatch.min, swatch.center()] {
            painter.rect_filled(Rect::from_min_size(at, half), 0.0, palette.text_secondary);
        }
    }
    let color = Color::from_srgb_u8(r, g, b, a);
    painter.rect_filled_translucent(swatch, style.rounding.small, color);
    painter.rect_stroke(swatch, style.rounding.small, 1.0, palette.stroke_strong);
    let top = middle - digit.y * 0.5;
    let at = Pos2::new(swatch.max.x + GAP, top);
    let place = format!("{x}, {y}");
    painter.text_family(at, &place, font, palette.text_secondary, None, mono);
    for (channel, value) in texel.into_iter().enumerate() {
        let at = Pos2::new(end - (4 - channel) as f32 * channel_w + GAP, top);
        // The one that is shown alone stands out.
        let is_shown = doc.channels.one().is_none_or(|one| one == channel);
        let color = match is_shown {
            true => palette.text,
            false => palette.text_secondary,
        };
        let name = Channels::LABELS[channel + 1];
        painter.text_family(at, name, font, palette.text_secondary, None, mono);
        let at = Pos2::new(at.x + 2.0 * digit.x, top);
        painter.text_family(at, &value.to_string(), font, color, None, mono);
    }
    (start - INSIDE - pinned_w - GAP).max(left)
}

fn texel_in_words((x, y, [r, g, b, a]): (u32, u32, [u8; 4])) -> String {
    format!("{x}, {y} \u{B7} R {r}  G {g}  B {b}  A {a}")
}

/// What one channel alone says. `None` for all of them.
fn meaning_of(channels: Channels, flat: [Option<u8>; 4]) -> Option<String> {
    let one = channels.one()?;
    let (name, is_alpha) = (channels.name(), channels == Channels::Alpha);
    Some(match flat[one] {
        Some(255) if is_alpha => "Alpha is 255 everywhere: nothing is transparent".into(),
        Some(value) => format!("{name} is {value} everywhere"),
        None if is_alpha => "White is opaque".into(),
        None => format!("White = full {}", name.to_lowercase()),
    })
}

fn move_and_zoom(ui: &mut Ui, view: Rect, doc: &mut TextureDoc) -> Option<Pos2> {
    let id = Id::new(("picture", &doc.path));
    ui.name_next("view");
    let response = ui.interact(id, view);
    ui.record(id, WidgetKind::Image, "view", view);
    let input = &ui.ctx().input;
    let (pointer, wheel) = (input.pointer_pos, input.scroll_delta.y);
    let is_moved = response.pressed || (input.middle_down && response.hovered);
    let mut click = None;
    if let Some(at) = pointer.filter(|_| is_moved) {
        if !doc.drag.is_active() {
            doc.drag.press(at);
        }
        let last = doc.drag.last();
        let started = doc.drag.update(at, DRAG_THRESHOLD);
        if doc.drag.is_dragging() {
            let from = if started { doc.drag.origin() } else { last };
            doc.look.zoom = Some(doc.zoom_in(view));
            doc.look.offset += at - from;
        }
    } else if let Some(GestureEnd::Click(at)) = doc.drag.release() {
        if response.clicked {
            click = Some(at);
        }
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
    click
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
        top_note(ui, Note::new(why).warning());
    }
    let nothing = "Nothing yet. Open a material and choose this texture as one of its maps.";
    facts::used_by(ui, &doc.path, nothing, panel);
    // There is nothing to set here: the last line says where that is done.
    facts::about_with(ui, &doc.facts, Some(NOT_HERE));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readout_says_what_one_channel_means() {
        let none = [None; 4];
        let text = |channels, flat| meaning_of(channels, flat).unwrap_or_default();
        assert_eq!(meaning_of(Channels::All, none), None);
        assert_eq!(text(Channels::Alpha, none), "White is opaque");
        let opaque = [None, None, None, Some(255)];
        assert!(text(Channels::Alpha, opaque).ends_with("nothing is transparent"));
        let flat = [Some(7), None, None, None];
        assert_eq!(text(Channels::Red, flat), "Red is 7 everywhere");
        assert_eq!(text(Channels::Green, flat), "White = full green");
        let words = texel_in_words((3, 4, [10, 20, 30, 51]));
        assert_eq!(words, "3, 4 \u{B7} R 10  G 20  B 30  A 51");
    }
}
