//! Draws the tab of a sound: its wave with the line of now, and what to know about its file.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{Button, DragValue, FormRow};

use super::material_preview::BACKDROP;
use super::sound::{part_of, Playing, SoundDoc};
use super::texture_crusty::fact;
use super::timeline::{time_in_words, Timeline};
use super::{bar_button, note, split_bar, Panel};
use crate::engine::editor::document_frame::{section, DocumentFrame};
use crate::engine::editor::pick_list::line_text;
use crate::engine::editor::row_layout::label_width;
use crate::engine::editor::theme;
use crate::engine::editor::theme::tokens::asset_color;

const HINTS: &[(&str, &str)] = &[("Space", "Play or pause"), ("Drag", "Choose where")];
/// The wave does not touch the edges.
const FULL: f32 = 0.9;

pub(super) fn show(ui: &mut Ui, rect: Rect, doc: &mut SoundDoc, panel: Panel) {
    let path = doc.path.clone();
    let frame = DocumentFrame {
        path: &path,
        kind: "Sound",
        icon: panel.icons.get("audio").copied(),
        color: "audio",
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

fn canvas(ui: &mut Ui, room: Rect, doc: &mut SoundDoc, panel: &Panel) {
    let (bar, view) = split_bar(ui, room);
    tools(ui, bar, doc, panel);
    ui.painter().rect_filled(view, 0.0, BACKDROP);
    let line = Timeline {
        rect: view,
        length: doc.length,
    };
    line.paint_ruler(ui);
    let below = line.below_ruler();
    let has_right = !doc.wave[1].is_empty();
    let height = below.height() / if has_right { 2.0 } else { 1.0 };
    let mut top = below.min;
    for wave in doc.wave.iter().filter(|wave| !wave.is_empty()) {
        let place = Rect::from_min_size(top, Vec2::new(below.width(), height));
        paint_wave(ui, &line, place, wave, doc.now);
        top.y += height;
    }
    if has_right {
        let middle = below.center().y;
        let (from, to) = (
            Pos2::new(below.min.x, middle),
            Pos2::new(below.max.x, middle),
        );
        let stroke = ui.style().palette.stroke;
        ui.painter().line_segment(from, to, 1.0, stroke);
    }
    ui.record(
        Id::new(("wave", &doc.path)),
        WidgetKind::Image,
        "wave",
        below,
    );
    if let Some(at) = line.scrub(ui, Id::new(("sound time", &doc.path)), view) {
        doc.seek(at);
    }
    line.paint_now(ui, doc.now);
}

/// What was heard is brighter.
fn paint_wave(ui: &mut Ui, line: &Timeline, place: Rect, wave: &[(f32, f32)], now: f32) {
    let color = asset_color("audio");
    let (middle, half) = (place.center().y, place.height() * 0.5 * FULL);
    let (from, to) = (line.x_of(0.0), line.x_of(line.length));
    let here = line.x_of(now);
    let columns = (to - from).max(1.0) as usize;
    let share = |column: usize| column as f32 / columns as f32;
    let mut painter = ui.painter();
    for column in 0..columns {
        let (least, most) = part_of(wave, share(column), share(column + 1));
        let x = from + column as f32;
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
    let style = ui.style();
    let step = style.metrics.control_height + 4.0;
    let mut left = bar.min.x + style.spacing.padding;
    let is_running = doc.playing == Playing::Runs;
    let (icon, tip) = play_look(is_running);
    let play = bar_button(ui, bar, left, "Play", icon_of(panel, icon), tip);
    let by_key = panel.has_keys && ui.ctx().input.key_pressed(Key::Space);
    if play.enabled(doc.has_device).show(ui).clicked || by_key {
        doc.play_or_pause();
    }
    left += step;
    let can_stop = doc.playing != Playing::Stopped || doc.now > 0.0;
    let stop = bar_button(
        ui,
        bar,
        left,
        "Stop",
        icon_of(panel, "stop"),
        "Stop, and back to the start",
    );
    if stop.enabled(can_stop).show(ui).clicked {
        doc.stop();
    }
    left += step;
    if loop_button(ui, bar, left, icon_of(panel, "loop"), doc.is_looped)
        .show(ui)
        .clicked
    {
        doc.is_looped = !doc.is_looped;
    }
    left += step + style.spacing.padding;
    let text = format!(
        "{} of {}",
        time_in_words(doc.now),
        time_in_words(doc.length)
    );
    let room = (bar.max.x - left).max(1.0);
    line_text(ui, left, bar, room, &text, style.palette.text);
}

/// The icon and the tooltip of the button that plays or pauses.
pub(super) fn play_look(is_running: bool) -> (&'static str, &'static str) {
    match is_running {
        true => ("pause", "Pause (Space)"),
        false => ("play", "Play (Space)"),
    }
}

pub(super) fn icon_of(panel: &Panel, name: &str) -> Option<TextureId> {
    panel.icons.get(name).copied()
}

pub(super) fn loop_button(
    ui: &mut Ui,
    bar: Rect,
    left: f32,
    icon: Option<TextureId>,
    is_looped: bool,
) -> Button {
    let tip = match is_looped {
        true => "Starts again at the end. Click to play it once",
        false => "Plays once. Click to start again at the end",
    };
    bar_button(ui, bar, left, "Loop", icon, tip).toggled(is_looped)
}

fn details(ui: &mut Ui, doc: &mut SoundDoc, panel: &Panel) {
    let status = theme::Palette::invariant_status();
    let warning = icon_of(panel, "warning");
    if let Some(why) = &doc.problem {
        note(ui, warning, status.warning, why);
    }
    if !doc.has_device {
        let text = "No audio device was found, so nothing can be heard. The wave is that of \
                    the file.";
        note(ui, warning, status.warning, text);
    }
    section(ui, "File", |ui| {
        let folder = doc
            .path
            .rsplit_once('/')
            .map_or("content", |(folder, _)| folder);
        fact(ui, "Folder", folder);
        fact(ui, "Length", &time_in_words(doc.length));
        for (label, text) in &doc.facts {
            fact(ui, label, text);
        }
    });
    section(ui, "Listen", |ui| {
        let is_full = doc.volume == 100.0;
        let row = FormRow::new("Volume")
            .help("Only of what you hear in this tab")
            .label_width(label_width(ui.available_size().x))
            .reset((!is_full).then_some("100 %"));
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
        let color = ui.style().palette.text_secondary;
        let text = "A sound file has no settings of its own. In a scene, the Audio Emitter \
                    has its volume, pitch and loop.";
        note(ui, icon_of(panel, "info"), color, text);
    });
}
