//! Status bar rendered with crusty-gui (Crusty Design System).
//!
//! 28px strip: on the left a chip for each bottom panel while that panel is
//! hidden (its own tabs do the same while it shows), the errors and warnings
//! of the Console, then what the mouse and the keys do in the canvas under the
//! pointer ([`hints`](super::hints)); on the right what runs in the background, whether the
//! game runs, and how much is unsaved with Save beside it.

use crusty_gui::context::{CursorIcon, Ui};
use crusty_gui::id::Id;

use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::response::Response;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Label, Popup};
use std::f32::consts::TAU;

use super::console::{ConsoleLog, LogFilter, LogLevel};
use super::dock_crusty::{CrustyDockLayout, BOTTOM_PANELS};
use super::hints::show_hints;
use super::menu_bar::MenuAction;
use super::play_mode::PlayView;
use super::theme::EditorTheme;
use super::widgets::{bar_button, play_color};
use super::EditorTab;
use crate::engine::ecs::resources::PlayMode;

pub struct StatusBarCtx<'a> {
    pub dock_state: &'a mut CrustyDockLayout,
    pub theme: &'a EditorTheme,
    /// Counted beside the Console chip.
    pub messages: &'a ConsoleLog,
    /// The Console's: a click on a count shows only those messages.
    pub log_filter: &'a mut LogFilter,
    /// What runs in the background, with its progress.
    pub task: Option<&'a str>,
    /// The game is being built, or that is being stopped.
    pub builds: bool,
    /// A build runs that was not told to end yet: it can be ended here.
    pub stops_build: bool,
    pub unsaved: &'a [UnsavedItem],
    pub save: SaveTarget<'a>,
    pub play: PlayView,
    /// The chord of `view.toggle_bottom_panel`, for the chips' tooltips.
    pub bottom_panel_key: Option<&'a str>,
}

/// Something with changes that are not saved.
pub struct UnsavedItem {
    pub text: String,
    /// What brings it to the front, unless it is there already.
    pub show: Option<MenuAction>,
}

/// What the Save button and its key write now.
pub struct SaveTarget<'a> {
    pub name: &'a str,
    pub unsaved: bool,
    /// Why it can not be saved now, in a few words.
    pub blocked: Option<&'a str>,
    /// The shortcut, when it has one.
    pub key: Option<&'a str>,
}

const CHIP_H: f32 = 22.0;
/// Between two chips of the bottom panel.
const CHIP_GAP: f32 = 8.0;
const MONO_SIZE: f32 = 11.0;
/// Words, where a number beside them is in `MONO_SIZE`.
const WORD_SIZE: f32 = 12.0;
/// Save, which is there always: nothing beside it moves when there is something to save.
const SAVE_SIZE: Vec2 = Vec2::new(64.0, 24.0);
/// Across the ring that turns while something runs.
const RING: f32 = 10.0;
/// Between what stands beside each other at the right.
const PART_GAP: f32 = 16.0;
/// Across the dot before how much is unsaved, as in a tab.
const UNSAVED_DOT: f32 = 6.0;
/// Unsaved items in the list before it only counts the rest.
const LISTED: usize = 12;
const UNSAVED_MENU_W: f32 = 280.0;
/// The most that the reason why Save is off takes.
const REASON_MAX_W: f32 = 260.0;
/// The least room the running task needs.
const TASK_MIN_W: f32 = 60.0;
/// From the chips to the line after them.
const DIVIDER_GAP: f32 = 6.0;
/// Between the hints and what is beside them.
const HINTS_GAP: f32 = 16.0;

pub fn status_bar_panel(ui: &mut Ui, bar_rect: Rect, ctx: StatusBarCtx) -> MenuAction {
    let mut action = MenuAction::None;
    ui.named("status", |ui| {
        action = ui.tab_group("status bar", |ui| status_bar_body(ui, bar_rect, ctx))
    });
    action
}

fn status_bar_body(ui: &mut Ui, bar_rect: Rect, mut ctx: StatusBarCtx) -> MenuAction {
    let style = ui.style();
    let rect = bar_rect;

    ui.painter().rect_filled(rect, 0.0, style.palette.window);
    ui.painter().line_segment(
        rect.min,
        Pos2::new(rect.max.x, rect.min.y),
        1.0,
        style.palette.stroke,
    );

    let chip_y = rect.min.y + (rect.height() - CHIP_H) * 0.5;
    let cy = rect.center().y;
    let mut x = rect.min.x + 8.0;

    // ── a chip for each bottom panel, while the panel's own tabs are hidden:
    // the same three names twice would only take room.
    let chips = !ctx.dock_state.is_bottom_panel_showing();
    for tab in BOTTOM_PANELS {
        let Some(label) = chip_label(&tab) else {
            continue;
        };
        let is_console = tab == EditorTab::Console;
        if chips {
            x = panel_chip(ui, &mut ctx, x, chip_y, tab, label);
        }
        if is_console {
            x = message_counts(ui, &mut ctx, x, cy);
        }
    }
    let line = x - CHIP_GAP + DIVIDER_GAP;
    if chips {
        x = line + CHIP_GAP;
    }
    let hints_x = x + HINTS_GAP - CHIP_GAP;

    // ── right clusters (right-to-left): Save · unsaved · state · what runs
    let right = rect.max.x - 6.0;
    let (left, mut action) = save_button(ui, right, cy, &ctx);
    let left = save_reason(ui, left - 8.0, cy, &ctx);
    let left = unsaved_button(ui, left - 4.0, chip_y, &ctx, &mut action);
    let mut left = left - PART_GAP + 4.0;
    let mut says = false;

    // The bar does not say that all is ready beside a build that runs, whose words are those
    // of the task. A game that is played is told too: that has the mouse.
    if ctx.play.mode != PlayMode::Edit || !ctx.builds {
        left = state_text(ui, left, cy, ctx.play) - PART_GAP;
    }
    if let Some(task) = ctx.task {
        // A build is ended here as in its window, which may be hidden. The button is
        // behind the words, which get the room that it leaves.
        let danger = style.palette.danger_text;
        let stop = ctx.stops_build.then(|| {
            bar_button(None, "Stop Build")
                .text_color(danger)
                .tooltip("Stops the running build.")
        });
        let stop_w = stop.as_ref().map_or(0.0, |it| it.desired_size(ui).x + 8.0);
        // It goes before the hints, which are the same tomorrow.
        let end = left - stop_w;
        let begin = task_text(ui, hints_x, end, cy, task);
        left = begin.unwrap_or(left);
        says = begin.is_some();
        if let Some(stop) = stop.filter(|_| begin.is_some()) {
            let size = Vec2::new(stop_w - 8.0, CHIP_H);
            let rect = Rect::from_min_size(Pos2::new(end + 8.0, chip_y), size);
            ui.name_next("stop build");
            if stop.at(rect).show(ui).clicked {
                action = MenuAction::StopBuild;
            }
        }
    }
    let (top, bottom) = (rect.min.y, rect.max.y);
    let place = Rect::from_min_max(Pos2::new(hints_x, top), Pos2::new(left - HINTS_GAP, bottom));
    says |= show_hints(ui, place);
    if chips && says {
        // They are buttons, and what follows them only says something.
        let (from, to) = (Pos2::new(line, cy - 7.0), Pos2::new(line, cy + 7.0));
        let stroke = style.palette.stroke_strong;
        ui.painter().line_segment(from, to, 1.0, stroke);
    }
    action
}

/// Whether the game runs, with its end at `right` and a dot before it. Returns its left edge.
fn state_text(ui: &mut Ui, right: f32, cy: f32, play: PlayView) -> f32 {
    let (state, color) = (state_label(play), play_color());
    let at = Pos2::new(
        (right - word_width(ui, state)).floor(),
        cy - WORD_SIZE * 1.25 * 0.5,
    );
    ui.painter().text(at, state, WORD_SIZE, color, None);
    let place = Rect::from_min_max(at, Pos2::new(right, cy + WORD_SIZE));
    ui.name_next("state");
    let id = Id::new("status_state");
    ui.record(id, WidgetKind::Label, state, place);
    let dot = UNSAVED_DOT * 0.5;
    let center = Pos2::new(at.x - 6.0 - dot, cy);
    ui.painter().circle_filled(center, dot, color);
    center.x - dot
}

/// A ring with a bright part that goes around: something runs. A dot means unsaved here.
fn turning_ring(ui: &mut Ui, center: Pos2) {
    const POINTS: usize = 24;
    let turn = (ui.ctx().time().fract() as f32) * TAU;
    let palette = ui.style().palette;
    let radius = RING * 0.5 - 1.0;
    let point = |angle: f32| center + Vec2::new(angle.cos(), angle.sin()) * radius;
    let bright = |i: usize| point(turn + i as f32 / POINTS as f32 * TAU);
    let mut painter = ui.painter();
    painter.circle_stroke(center, radius, 1.5, palette.stroke_strong);
    let part: Vec<Pos2> = (0..=POINTS / 3).map(bright).collect();
    painter.polyline(&part, 1.5, palette.text);
    ui.ctx_mut().request_repaint();
}

/// The running task, with its end at `right` and not beyond `left`, and a turning ring before
/// it. Returns where that begins, if there was room for them.
fn task_text(ui: &mut Ui, left: f32, right: f32, cy: f32, task: &str) -> Option<f32> {
    if right - left < TASK_MIN_W {
        return None;
    }
    let style = ui.style();
    let size = WORD_SIZE;
    let ring = RING + 6.0;
    let room = right - left - ring;
    let text = ui.painter().elide(task, size, room, Elide::End);
    let width = ui.painter().measure_text(&text, size, None).x;
    let at = Pos2::new((right - width).floor(), cy - size * 1.25 * 0.5);
    let color = style.palette.text;
    let used = ui.painter().text(at, &text, size, color, None);
    let id = ui.alloc_id("task");
    ui.name_next("task");
    ui.record(id, WidgetKind::Label, task, Rect::from_min_size(at, used));
    turning_ring(ui, Pos2::new(at.x - ring + RING * 0.5, cy));
    Some(at.x - ring)
}

/// How much is unsaved, with its right edge at `right`: a click lists it.
/// Returns the left edge.
fn unsaved_button(
    ui: &mut Ui,
    right: f32,
    y: f32,
    ctx: &StatusBarCtx,
    action: &mut MenuAction,
) -> f32 {
    let style = ui.style();
    let count = ctx.unsaved.len();
    let id = ui.alloc_id("unsaved");
    let popup = id.with("popup");
    if count == 0 {
        // Nothing to say. Saved another way while the list was open.
        Popup::close(ui, popup);
        return right;
    }
    let text = format!("{count} unsaved");
    // With the dot of the tabs. The number in the font of numbers, the word in that of words.
    let (number, word) = (count.to_string(), "unsaved");
    let number_w = mono_width(ui, &number);
    let words_from = 6.0 + UNSAVED_DOT + 6.0;
    let width = words_from + number_w + 5.0 + word_width(ui, word) + 6.0;
    let rect = Rect::from_min_size(Pos2::new(right - width, y), Vec2::new(width, CHIP_H));
    let resp = ui.interact(id, rect);
    ui.name_next("unsaved");
    ui.record(id, WidgetKind::Button, &text, rect);
    if resp.clicked {
        Popup::toggle(ui, popup);
    }
    let is_open = Popup::is_open(ui, popup);
    if resp.hovered || is_open {
        ui.painter()
            .rect_filled(rect, style.rounding.small, style.palette.hover);
    }
    let color = style.palette.text;
    let mid = rect.center().y;
    let dot = UNSAVED_DOT * 0.5;
    let at = Pos2::new(rect.min.x + 6.0 + dot, mid);
    let accent = style.palette.accent_active;
    ui.painter().circle_filled(at, dot, accent);
    let at = Pos2::new(rect.min.x + words_from, mid - MONO_SIZE * 1.25 * 0.5);
    mono_text(ui, at, &number, color);
    let at = Pos2::new(at.x + number_w + 5.0, mid - WORD_SIZE * 1.25 * 0.5);
    ui.painter().text(at, word, WORD_SIZE, color, None);
    if resp.hovered && !is_open {
        show_tooltip_for(ui, rect, "Show what is unsaved");
    }
    ui.named("unsaved", |ui| {
        Popup::new(popup, rect, UNSAVED_MENU_W)
            .show(ui, |ui| unsaved_rows(ui, ctx.unsaved, action));
    });
    rect.min.x
}

/// Save All is last: the list opens upwards, so that is next to the pointer.
fn unsaved_rows(ui: &mut Ui, unsaved: &[UnsavedItem], action: &mut MenuAction) {
    ui.named("items", |ui| {
        for item in unsaved.iter().take(LISTED) {
            if ui.menu_item_enabled(&item.text, item.show.is_some()) {
                *action = item.show.clone().unwrap_or(MenuAction::None);
            }
        }
    });
    if unsaved.len() > LISTED {
        let more = format!("and {} more", unsaved.len() - LISTED);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            let dim = ui.style().palette.text_secondary;
            Label::new(more).color(dim).show(ui);
        });
    }
    ui.separator();
    if ui.menu_item("Save All") {
        *action = MenuAction::SaveAll;
    }
}

/// The errors and the warnings in the Console, each with a pill of its own.
/// Returns the next cursor x.
fn message_counts(ui: &mut Ui, ctx: &mut StatusBarCtx, mut x: f32, cy: f32) -> f32 {
    let status = &ctx.theme.palette.status;
    let (_, warnings, errors) = ctx.messages.counts();
    let kinds = [
        ("error", errors, status.error, LogLevel::Error),
        ("warning", warnings, status.warning, LogLevel::Warning),
    ];
    for (name, count, color, level) in kinds {
        if count == 0 {
            continue;
        }
        let pill = count_pill(ui, x, cy, name, count, color);
        if pill.clicked {
            *ctx.log_filter = LogFilter::only(level);
            if !ctx.dock_state.is_tab_showing(&EditorTab::Console) {
                ctx.dock_state.open_tab(EditorTab::Console);
            }
        }
        x = pill.rect.max.x + 4.0;
    }
    x
}

/// The reason beside Save as a way to what is wrong.
#[derive(Default, Clone, Copy)]
struct ReasonLink {
    /// A document that was drawn in this frame can show where it is wrong.
    is_offered: bool,
    is_clicked: bool,
}

fn reason_link<'a>(ui: &'a mut Ui<'_>) -> &'a mut ReasonLink {
    let memory = &mut ui.ctx_mut().memory;
    memory.data_get_or_insert_with(Id::new("save reason link"), ReasonLink::default)
}

/// Called in each frame by the document in front when it can show why it is not saved: the
/// reason beside Save, which is drawn after it, can then be clicked. Returns whether it
/// was, in the frame before.
pub fn reason_shows_where(ui: &mut Ui) -> bool {
    let link = reason_link(ui);
    link.is_offered = true;
    std::mem::take(&mut link.is_clicked)
}

/// Save, with its right edge at `right`. Returns its left edge and what a
/// click asks for.
fn save_button(ui: &mut Ui, right: f32, cy: f32, ctx: &StatusBarCtx) -> (f32, MenuAction) {
    let save = &ctx.save;
    let key = save.key.map(|key| format!(" ({key})")).unwrap_or_default();
    let tooltip = match (save.blocked, save.unsaved) {
        (Some(reason), _) => format!("Save {}{key}\n{reason}", save.name),
        (None, true) => format!("Save {}{key}", save.name),
        (None, false) => format!("Save {}{key}\nNothing to save.", save.name),
    };
    let mut button = bar_button(None, "Save")
        .enabled(save.blocked.is_none())
        .tooltip(tooltip);
    if !save.unsaved {
        // As something that cannot be used, since there is nothing to save. A click still
        // saves: a scene without a file gets its name that way.
        button = button.text_color(ui.style().palette.text_disabled);
    } else if save.blocked.is_none() {
        button = button.text_color(ui.style().palette.text);
    }
    let at = Pos2::new(right - SAVE_SIZE.x, (cy - SAVE_SIZE.y * 0.5).round());
    let rect = Rect::from_min_size(at, SAVE_SIZE);
    ui.name_next("save");
    let action = match button.at(rect).show(ui).clicked {
        true => MenuAction::Save,
        false => MenuAction::None,
    };
    (rect.min.x, action)
}

/// Why Save is off, with its right edge at `right`. Returns its left edge. While the game
/// runs the bar says that already.
fn save_reason(ui: &mut Ui, right: f32, cy: f32, ctx: &StatusBarCtx) -> f32 {
    let is_edited = ctx.play.mode == PlayMode::Edit;
    let Some(reason) = ctx.save.blocked.filter(|_| is_edited) else {
        return right + 4.0;
    };
    let text = ui
        .painter()
        .elide(reason, WORD_SIZE, REASON_MAX_W, Elide::End);
    let at = Pos2::new(right - word_width(ui, &text), cy - WORD_SIZE * 1.25 * 0.5);
    // A warning: it is why the button beside it is off.
    let color = ctx.theme.palette.status.warning;
    let used = ui.painter().text(at, &text, WORD_SIZE, color, None);
    let area = Rect::from_min_size(at, used);
    let id = ui.alloc_id("save reason");
    ui.name_next("save reason");
    let link = std::mem::take(reason_link(ui));
    if link.is_offered {
        // The document in front can show where it is wrong: the words are the way there.
        let reason = ui.interact(id, area.expand(4.0));
        if reason.hovered {
            let from = Pos2::new(area.min.x, area.max.y);
            ui.painter().line_segment(from, area.max, 1.0, color);
            ui.ctx_mut().set_cursor_icon(CursorIcon::Pointer);
        }
        reason_link(ui).is_clicked = reason.clicked;
    }
    ui.record(id, WidgetKind::Label, reason, area);
    at.x - 4.0
}

/// The word on the chip of a bottom panel.
fn chip_label(tab: &EditorTab) -> Option<&'static str> {
    match tab {
        EditorTab::AssetBrowser => Some("Assets"),
        EditorTab::Console => Some("Console"),
        EditorTab::Profiler => Some("Profiler"),
        _ => None,
    }
}

/// One toggle chip; returns the next cursor x.
fn panel_chip(
    ui: &mut Ui,
    ctx: &mut StatusBarCtx,
    x: f32,
    y: f32,
    tab: EditorTab,
    label: &str,
) -> f32 {
    let style = ui.style();
    let font = style.fonts.body;
    let label_w = ui.text_mut().measure(label, font, None).x;

    let chip = Rect::from_min_size(Pos2::new(x, y), Vec2::new(label_w + 18.0, CHIP_H));
    let id = ui.alloc_id(("status_chip", label));
    let resp = ui.interact(id, chip);

    // Lit for the panel that can be seen: all three are open most of the time.
    let is_showing = ctx.dock_state.is_tab_showing(&tab);
    if let Some(node) = ui.record(id, WidgetKind::Button, label, chip) {
        node.checked = Some(is_showing);
    }
    // Never filled as something selected: the panel's own tab has the line.
    if resp.hovered {
        ui.painter()
            .rect_filled(chip, style.rounding.small, style.palette.hover);
    }
    // In the font of tabs and as bright: a button, where the gray words of the bar only say
    // what goes on.
    let text_col = style.palette.text;
    ui.painter().text(
        Pos2::new(chip.min.x + 9.0, chip.center().y - font * 1.25 * 0.5),
        label,
        font,
        text_col,
        None,
    );

    if resp.hovered {
        let tip = match ctx.bottom_panel_key {
            _ if !is_showing => format!("Show {label}"),
            _ if !ctx.dock_state.is_bottom_tab(&tab) => format!("Close {label}"),
            Some(key) => format!("Hide the bottom panel ({key})"),
            None => "Hide the bottom panel".to_string(),
        };
        show_tooltip_for(ui, chip, &tip);
    }
    if resp.clicked {
        ctx.dock_state.toggle_panel(tab);
    }

    chip.max.x + CHIP_GAP
}

/// A number on a pill in a translucent `color`: how many of `name` there are.
fn count_pill(ui: &mut Ui, x: f32, cy: f32, name: &str, count: usize, color: Color) -> Response {
    let style = ui.style();
    let small = style.fonts.small;
    let text = count.to_string();
    let text_w = ui
        .painter()
        .measure_text_family(&text, small, None, FontFamily::Mono)
        .x;
    // As high as a chip to click, with a smaller pill in it.
    let min = Pos2::new(x, cy - CHIP_H * 0.5);
    let rect = Rect::from_min_size(min, Vec2::new(text_w + 10.0, CHIP_H));
    let id = ui.alloc_id(("status_count", name));
    let resp = ui.interact(id, rect);
    ui.name_next(name);
    ui.record(id, WidgetKind::Button, &text, rect);

    let pill = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 14.0));
    let alpha = if resp.hovered { 0.3 } else { 0.15 };
    ui.painter().rect_filled(pill, 7.0, color.with_alpha(alpha));
    let lighter = |c: f32| c + (1.0 - c) * 0.4;
    let tint = Color::rgba(lighter(color.r), lighter(color.g), lighter(color.b), 1.0);
    ui.painter().text_family(
        Pos2::new(pill.min.x + 5.0, cy - small * 1.25 * 0.5),
        &text,
        small,
        tint,
        None,
        FontFamily::Mono,
    );
    if resp.hovered {
        let plural = if count == 1 { "" } else { "s" };
        show_tooltip_for(
            ui,
            rect,
            &format!("Show {count} {name}{plural} in the Console"),
        );
    }
    resp
}

fn mono_text(ui: &mut Ui, pos: Pos2, s: &str, color: Color) {
    ui.painter()
        .text_family(pos, s, MONO_SIZE, color, None, FontFamily::Mono);
}

fn word_width(ui: &mut Ui, s: &str) -> f32 {
    ui.painter().measure_text(s, WORD_SIZE, None).x
}

fn mono_width(ui: &mut Ui, s: &str) -> f32 {
    ui.painter()
        .measure_text_family(s, MONO_SIZE, None, FontFamily::Mono)
        .x
}

/// Everything `state_label` can say.
const STATE_LABELS: [&str; 5] = [
    "Ready",
    "Playing",
    "Playing \u{b7} Ejected",
    "Paused",
    "Paused \u{b7} Ejected",
];

pub(super) fn state_label(play: PlayView) -> &'static str {
    let [ready, playing, ejected, paused, paused_ejected] = STATE_LABELS;
    match (play.mode, play.ejected) {
        (PlayMode::Edit, _) => ready,
        (PlayMode::Playing, false) => playing,
        (PlayMode::Playing, true) => ejected,
        (PlayMode::Paused, false) => paused,
        (PlayMode::Paused, true) => paused_ejected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bottom_panel_has_a_chip() {
        for tab in BOTTOM_PANELS {
            assert!(chip_label(&tab).is_some(), "{tab:?}");
        }
    }
}
