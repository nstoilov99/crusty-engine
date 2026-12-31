//! Status bar rendered with crusty-gui (Crusty Design System).
//!
//! 28px strip: on the left a chip for each bottom panel while that panel is
//! hidden (its own tabs do the same while it shows), the errors and warnings
//! of the Console, then what the mouse and the keys do in the canvas under the
//! pointer ([`hints`](super::hints)); on the right what runs in the background,
//! how much is unsaved with Save beside it, and whether the game runs.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;

use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::response::Response;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Label, Popup};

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
/// Across the dot before how much is unsaved, as in a tab.
const UNSAVED_DOT: f32 = 6.0;
/// Unsaved items in the list before it only counts the rest.
const LISTED: usize = 12;
const UNSAVED_MENU_W: f32 = 280.0;
/// The most that the reason why Save is off takes.
const REASON_MAX_W: f32 = 260.0;
/// The least room the running task needs.
const TASK_MIN_W: f32 = 60.0;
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
    let hints_x = x + HINTS_GAP - CHIP_GAP;

    // ── right clusters (right-to-left): state · Save · unsaved
    let mut rx = rect.max.x - 10.0;

    // The bar does not say that all is ready beside a build that runs. A game that is
    // played goes before it: that has the mouse.
    let palette = style.palette;
    let (state, state_col, dot_col) = match ctx.play.mode {
        PlayMode::Edit if ctx.builds => {
            let label = if ctx.stops_build { BUILDING } else { STOPPING };
            (label, palette.text, palette.accent_active)
        }
        mode => (state_label(ctx.play), play_color(mode), play_color(mode)),
    };
    // At the right edge, with its dot before it. The room is that of the
    // widest, so that Save does not move.
    let labels = STATE_LABELS.into_iter().chain([BUILDING, STOPPING]);
    let widest = labels.map(|label| word_width(ui, label));
    let widest = widest.fold(0.0, f32::max);
    let at = Pos2::new(rx - word_width(ui, state), cy - WORD_SIZE * 1.25 * 0.5);
    ui.painter().text(at, state, WORD_SIZE, state_col, None);
    let state_rect = Rect::from_min_max(at, Pos2::new(rect.max.x, cy + WORD_SIZE));
    ui.name_next("state");
    ui.record(
        Id::new("status_state"),
        WidgetKind::Label,
        state,
        state_rect,
    );
    let dot_r = 3.0;
    ui.painter().rect_filled(
        Rect::from_center_size(Pos2::new(at.x - 6.0 - dot_r, cy), Vec2::splat(dot_r * 2.0)),
        dot_r,
        dot_col,
    );
    rx -= widest + 6.0 + dot_r * 2.0;

    // No FPS/frame-time cluster — perf lives in the Profiler panel (mockup).
    rx = hairline(ui, rx, cy);

    let (left, mut action) = save_button(ui, rx + 4.0, chip_y, &ctx);
    let left = save_reason(ui, left - 4.0, cy, &ctx);
    let mut left = unsaved_button(ui, left - 4.0, chip_y, &ctx, &mut action);

    if let Some(task) = ctx.task {
        // A build is ended here as in its window, which may be hidden. The button is
        // behind the words, which get the room that it leaves.
        let palette = ui.style().palette;
        let stop = ctx.stops_build.then(|| {
            bar_button(None, "Stop Build")
                .text_color(palette.danger_text)
                .tooltip("Stops the running build.")
        });
        let stop_w = stop.as_ref().map_or(0.0, |it| it.desired_size(ui).x + 8.0);
        // It goes before the hints, which are the same tomorrow.
        let end = left - 12.0 - stop_w;
        let begin = task_text(ui, hints_x, end, cy, task);
        left = begin.unwrap_or(left);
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
    show_hints(ui, place);
    action
}

/// The running task, with its end at `right` and not beyond `left`. Returns where its
/// words begin, if there was room for them.
fn task_text(ui: &mut Ui, left: f32, right: f32, cy: f32, task: &str) -> Option<f32> {
    if right - left < TASK_MIN_W {
        return None;
    }
    let style = ui.style();
    let size = style.fonts.body;
    let text = ui.painter().elide(task, size, right - left, Elide::End);
    let width = ui.painter().measure_text(&text, size, None).x;
    let at = Pos2::new((right - width).floor(), cy - size * 1.25 * 0.5);
    let color = style.palette.text_secondary;
    let used = ui.painter().text(at, &text, size, color, None);
    let id = ui.alloc_id("task");
    ui.name_next("task");
    ui.record(id, WidgetKind::Label, task, Rect::from_min_size(at, used));
    Some(at.x)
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

/// Save, with its right edge at `right`. Returns its left edge and what a
/// click asks for.
fn save_button(ui: &mut Ui, right: f32, y: f32, ctx: &StatusBarCtx) -> (f32, MenuAction) {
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
        let quiet = ui.style().palette.text_disabled;
        button = button.ghost().text_color(quiet);
    } else if save.blocked.is_none() {
        button = button.text_color(ui.style().palette.text);
    }
    let width = button.desired_size(ui).x;
    let rect = Rect::from_min_size(Pos2::new(right - width, y), Vec2::new(width, CHIP_H));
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
    let color = ui.style().palette.text_secondary;
    let used = ui.painter().text(at, &text, WORD_SIZE, color, None);
    let id = ui.alloc_id("save reason");
    ui.name_next("save reason");
    ui.record(id, WidgetKind::Label, reason, Rect::from_min_size(at, used));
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
    // As bright as Save beside them: a button, where the gray words of the bar
    // only say what goes on.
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

/// 1×14px vertical separator; returns the next right-edge x.
fn hairline(ui: &mut Ui, rx: f32, cy: f32) -> f32 {
    let stroke = ui.style().palette.stroke;
    let x = rx - 10.0;
    ui.painter()
        .line_segment(Pos2::new(x, cy - 7.0), Pos2::new(x, cy + 7.0), 1.0, stroke);
    x - 10.0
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

/// While the game is being built.
const BUILDING: &str = "Building";
const STOPPING: &str = "Stopping…";

/// Everything `state_label` can say, to leave room for the widest.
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
