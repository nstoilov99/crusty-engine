//! Draws the tab of a sound: its wave with the line of now, and what to know about its file.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Button, DragValue, FormRow, Note};

use super::facts;
use super::sound::{part_of, Playing, SoundDoc};
use super::timeline::{Seen, Timeline};
use super::transport::{Step, Transport, Wish};
use super::{note, split_bar, top_note, Panel};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::editor::asset_browser::BrowserKind;
use crate::engine::editor::document_frame::{section, DocumentFrame};
use crate::engine::editor::file_menu::FileMenu;
use crate::engine::editor::icons::{own_colors, paint_icon};
use crate::engine::editor::pick_list::line_text;
use crate::engine::editor::preview_stage::PREVIEW_BG;
use crate::engine::editor::row_layout::label_width;
use crate::engine::editor::theme::tokens::asset_color;

const HINTS: &[(&str, &str)] = &[
    ("Space", "Play or pause"),
    ("\u{2190}/\u{2192}", "Step 10 ms"),
    ("", "Drag to move playhead"),
    ("", "Scroll to zoom"),
    ("Shift", "Scroll to pan"),
    ("F", "Fit"),
];
/// Without the key that would play it.
const MUTE_HINTS: &[(&str, &str)] = &[HINTS[1], HINTS[2], HINTS[3], HINTS[4], HINTS[5]];
const NO_DEVICE: &str = "No audio device was found, so nothing can be heard";
/// A sound has no frames: short enough to find where a beat begins.
const STEP: Step = Step {
    seconds: 0.01,
    words: "10 ms",
};
/// Of the letter that says which ear a wave is for.
const LANE_FONT: f32 = 12.0;
/// The wave does not touch the edges.
const FULL: f32 = 0.9;

pub(super) fn show(ui: &mut Ui, rect: Rect, doc: &mut SoundDoc, mut panel: Panel) {
    let path = doc.path.clone();
    let file = FileMenu::new(&path, panel.assets);
    let frame = DocumentFrame {
        path: &path,
        file: &file,
        kind: BrowserKind::of_type(AssetType::Audio),
        icons: panel.icons,
        part: None,
        hints: if doc.has_device { HINTS } else { MUTE_HINTS },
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

fn canvas(ui: &mut Ui, room: Rect, doc: &mut SoundDoc, panel: &Panel) {
    let (bar, view) = split_bar(ui, room);
    tools(ui, bar, doc, panel);
    ui.painter().rect_filled(view, 0.0, PREVIEW_BG);
    if doc.playing == Playing::Runs {
        doc.seen.follow(doc.now, doc.length);
    }
    let line = Timeline {
        rect: view,
        length: doc.length,
        seen: doc.seen,
        frame: None,
    };
    line.paint_ruler(ui, doc.now, PREVIEW_BG);
    let below = line.below_ruler();
    let has_right = !doc.wave[1].is_empty();
    let height = below.height() / if has_right { 2.0 } else { 1.0 };
    let mut top = below.min;
    for (wave, name) in doc.wave.iter().zip(["L", "R"]) {
        if wave.is_empty() {
            continue;
        }
        let place = Rect::from_min_size(top, Vec2::new(below.width(), height));
        paint_wave(ui, &line, place, wave, doc.now);
        if has_right {
            lane_name(ui, place, name);
        }
        top.y += height;
    }
    if has_right {
        let middle = below.center().y;
        let (from, to) = (
            Pos2::new(below.min.x, middle),
            Pos2::new(below.max.x, middle),
        );
        let stroke = ui.style().palette.stroke_strong;
        ui.painter().line_segment(from, to, 1.0, stroke);
    }
    ui.record(
        Id::new(("wave", &doc.path)),
        WidgetKind::Image,
        "wave",
        below,
    );
    let id = Id::new(("sound time", &doc.path));
    if let Some(at) = line.scrub(ui, id, view, doc.now, &mut doc.seen) {
        doc.seek(at);
    }
    line.paint_bounds(ui);
    line.playhead(ui, id.with("playhead"), doc.now, &mut doc.seen);
    line.bar(ui, id.with("bar"), &mut doc.seen);
}

/// Which ear it is for. Beside the playhead at the start, not under it.
fn lane_name(ui: &mut Ui, lane: Rect, name: &str) {
    let style = ui.style();
    let chip = Rect::from_min_size(lane.min + Vec2::new(18.0, 6.0), Vec2::splat(18.0));
    let (font, color, medium) = (LANE_FONT, style.palette.text, FontFamily::Medium);
    let mut painter = ui.painter();
    painter.rect_filled(chip, style.rounding.small, style.palette.elevated);
    let at = chip.center() - painter.measure_text_family(name, font, None, medium) * 0.5;
    painter.text_family(at, name, font, color, None, medium);
    if ui.contains_pointer(chip) {
        let tip = if name == "L" {
            "Left channel"
        } else {
            "Right channel"
        };
        show_tooltip_for(ui, chip, tip);
    }
}

/// What was heard is brighter.
fn paint_wave(ui: &mut Ui, line: &Timeline, place: Rect, wave: &[(f32, f32)], now: f32) {
    // That of the tile above and of its card in the asset browser.
    let color = asset_color("audio");
    let (middle, half) = (place.center().y, place.height() * 0.5 * FULL);
    let from = line.x_of(0.0).max(place.min.x);
    let to = line.x_of(line.length).min(place.max.x);
    let here = line.x_of(now);
    let columns = (to - from).max(1.0) as usize;
    let share = |x: f32| line.time_at(x) / line.length;
    let mut painter = ui.painter();
    for column in 0..columns {
        let x = from + column as f32;
        let (least, most) = part_of(wave, share(x), share(x + 1.0));
        // Silence is a line, and no gap.
        let top = Pos2::new(x, middle - most.min(1.0) * half - 0.5);
        let bottom = Pos2::new(x + 1.0, middle - least.max(-1.0) * half + 0.5);
        let color = if x < here {
            color
        } else {
            color.with_alpha(0.55)
        };
        painter.rect_filled(Rect::from_min_max(top, bottom), 0.0, color);
    }
}

fn tools(ui: &mut Ui, bar: Rect, doc: &mut SoundDoc, panel: &Panel) {
    let transport = Transport {
        id: Id::new(("sound now", &doc.path)),
        what: "sound",
        is_running: doc.playing == Playing::Runs,
        is_looped: doc.is_looped,
        now: doc.now,
        length: doc.length,
        blocked: (!doc.has_device).then_some(NO_DEVICE),
    };
    let (wish, left) = transport.with_step(ui, bar, panel, STEP);
    match wish {
        Some(Wish::PlayOrPause) => doc.play_or_pause(),
        Some(Wish::ToStart) => doc.stop(),
        Some(Wish::GoTo(to)) => doc.seek(to),
        Some(Wish::Loop(is_looped)) => doc.is_looped = is_looped,
        None => {}
    }
    let style = ui.style();
    let pad = style.spacing.padding;
    let fit = Button::new("Fit")
        .tooltip("Fit (F)")
        .takes_focus(false)
        .tab_stop();
    let size = fit.desired_size(ui);
    let button = bar.max.x - pad - size.x;
    let at = Pos2::new(button, bar.center().y - size.y * 0.5);
    let all = fit.at(Rect::from_min_size(at, size)).show(ui);
    if all.clicked || panel.has_key(ui, Key::Char('f')) {
        doc.seen = Seen::default();
    }
    if !doc.has_device {
        let room = Rect::from_min_max(
            Pos2::new(left, bar.min.y),
            Pos2::new(button - pad, bar.max.y),
        );
        cannot_hear(ui, room, panel);
    }
}

/// In the bar, beside the buttons that do nothing for that reason.
fn cannot_hear(ui: &mut Ui, room: Rect, panel: &Panel) {
    const SIGN: f32 = 16.0;
    const TEXT: &str = "No audio device: nothing can be heard";
    if room.width() < SIGN {
        return;
    }
    let style = ui.style();
    let left = room.min.x + SIGN + 6.0;
    let words = ui.painter().measure_text(TEXT, style.fonts.body, None).x;
    let end = (left + words).min(room.max.x);
    if let Some(icon) = panel.icon("warning") {
        let at = Pos2::new(room.min.x + SIGN * 0.5, room.center().y);
        paint_icon(ui, icon, at, SIGN, own_colors(false));
    }
    let width = room.max.x - left;
    // In a narrow tab the sign is left, and says it under the pointer.
    if width > words * 0.5 {
        line_text(ui, left, room, width, TEXT, style.palette.text);
    }
    let room = Rect::from_min_max(room.min, Pos2::new(end, room.max.y));
    ui.name_next("no device");
    let id = Id::new("no audio device");
    ui.record_named(id, WidgetKind::Label, NO_DEVICE, room);
    if ui.contains_pointer(room) {
        show_tooltip_for(ui, room, NO_DEVICE);
    }
}

fn details(ui: &mut Ui, doc: &mut SoundDoc, panel: &mut Panel) {
    if let Some(why) = &doc.problem {
        top_note(ui, Note::new(why).warning());
    }
    section(ui, "Listen", |ui| {
        let is_full = doc.volume == 100.0;
        let row = FormRow::new("Volume")
            .help("How loud you hear it in this tab")
            .label_width(label_width(ui.available_size().x))
            .reset((!is_full).then_some("100%"));
        let row = row.show(ui, |ui| {
            DragValue::new(&mut doc.volume)
                .range(0.0..=100.0)
                .range_line(true)
                .speed(0.5)
                .decimals(0)
                .unit("%")
                .width(ui.available_size().x)
                .show(ui)
        });
        if row.reset {
            doc.volume = 100.0;
        }
        let text = "Preview only. Set volume, pitch and looping on the Audio Emitter in the scene.";
        note(ui, Note::new(text));
    });
    let nothing = "Nothing yet. Add an Audio Emitter to an entity and choose this sound in it.";
    facts::used_by(ui, &doc.path, nothing, panel);
    facts::about(ui, &doc.facts);
}
