//! Status bar rendered with crusty-gui (Crusty Design System).
//!
//! 28px strip: on the left what the mouse and the keys do in the canvas under the
//! pointer ([`hints`](super::hints)); on the right what runs in the background, the
//! tabs of the bottom panel while that panel is folded, the errors and warnings of the
//! Console, whether the game runs, and how much is unsaved with Save beside it.

use crusty_gui::context::{CursorIcon, Ui};
use crusty_gui::id::Id;

use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::response::Response;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    paint_chevron, show_tooltip_for, ChevronDirection, Label, Popup, MENU_WIDTH,
};
use std::f32::consts::TAU;

use super::console::{ConsoleLog, LogFilter, LogLevel};
use super::dock_crusty::{CrustyDockLayout, BOTTOM_PANELS};
use super::hints::show_hints;
use super::menu_bar::MenuAction;
use super::play_mode::PlayView;
use super::theme::EditorTheme;
use super::widgets::{bar_button, play_dot, PLAY_DOT};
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
    /// `None` while a window of settings is in front, which has a Save of its own.
    pub save: Option<&'a SaveOffer>,
    /// The key of Save All, when it has one.
    pub save_all_key: Option<&'a str>,
    pub play: PlayView,
    /// A 3D view is in sight, which says itself how the game runs.
    pub shows_scene: bool,
    /// The chord of `view.toggle_bottom_panel`, for the chips' tooltips.
    pub bottom_panel_key: Option<&'a str>,
}

/// Something with changes that are not saved.
pub struct UnsavedItem {
    pub text: String,
    /// Its name alone, which the bar says when it is the only one.
    pub name: String,
    /// What brings it to the front, unless it is there already.
    pub show: Option<MenuAction>,
}

/// What Save writes now: the document in front, and nothing else. The button here, the menu and
/// the command palette all ask it what it can do.
#[derive(Default)]
pub struct SaveOffer {
    /// Of that document.
    pub name: String,
    pub unsaved: bool,
    /// What is wrong with it, in a few words.
    pub blocked: Option<String>,
    /// The shortcut, when it has one.
    pub key: Option<String>,
    /// It is a model whose file is read again with the settings that are saved.
    pub reimports: bool,
    /// A scene without a file: it is asked for a name first, also while it is empty.
    pub is_untitled: bool,
}

pub const NOTHING_TO_SAVE: &str = "Nothing to save";

impl SaveOffer {
    fn word(&self) -> &'static str {
        match (self.is_untitled, self.reimports) {
            (true, _) => "Save As\u{2026}",
            (_, true) => "Save and Reimport",
            _ => "Save",
        }
    }

    /// Why it does nothing now.
    pub fn refused(&self) -> Option<&str> {
        match self.unsaved || self.is_untitled {
            true => self.blocked.as_deref(),
            false => Some(NOTHING_TO_SAVE),
        }
    }

    /// It names what it writes.
    fn tooltip(&self) -> String {
        let key = self.key.as_ref().map(|key| format!(" ({key})"));
        let key = key.unwrap_or_default();
        let mut tooltip = format!("{}{key}\n{}", self.word(), self.name);
        if let Some(why) = self.refused() {
            tooltip.push('\n');
            tooltip.push_str(why);
        }
        tooltip
    }
}

const CHIP_H: f32 = 22.0;
/// At both ends of the name of a folded tab, as in a tab of the dock.
const TAB_PAD: f32 = 12.0;
/// The first of them has its name where it is in the open panel.
const FOLDED_X: f32 = 6.0;
/// The arrow after those tabs.
const UNFOLD_W: f32 = 28.0;
const WORD_SIZE: f32 = 12.0;
/// Save, which is there always: nothing beside it moves when there is something to save.
const SAVE_SIZE: Vec2 = Vec2::new(72.0, 24.0);
/// Across the ring that turns while something runs.
const RING: f32 = 10.0;
/// Between what stands beside each other at the right.
const PART_GAP: f32 = 16.0;
/// Inside the button that counts the errors, at both ends.
const COUNT_PAD: f32 = 6.0;
/// Across the dot before how much is unsaved, as in a tab.
const UNSAVED_DOT: f32 = 6.0;
/// Unsaved items in the list before it only counts the rest.
const LISTED: usize = 12;
/// The most that the reason why Save is off takes.
const REASON_MAX_W: f32 = 260.0;
/// The most that the name of the only unsaved file takes.
const NAME_MAX_W: f32 = 160.0;
/// The least room the running task needs.
const TASK_MIN_W: f32 = 60.0;
/// Between two buttons beside each other.
const BUTTON_GAP: f32 = 8.0;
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
    // While the panel is there, the same names twice would only take room.
    let hints_x = match ctx.dock_state.is_bottom_panel_showing() {
        true => rect.min.x + HINTS_GAP,
        false => folded_tabs(ui, &mut ctx, rect) + HINTS_GAP,
    };

    // ── right clusters (right-to-left): Save · unsaved · state or problem · messages · what runs
    let right = rect.max.x - 6.0;
    let mut action = MenuAction::None;
    let mut left = right;
    if let Some(save) = ctx.save {
        let save_left = save_button(ui, right, cy, save, &mut action);
        left = save_reason(ui, save_left - BUTTON_GAP, cy, &ctx, save);
    }
    left = unsaved_button(ui, left, cy, &ctx, &mut action) - PART_GAP + BUTTON_GAP;

    let has_problem = problem(ui).text.is_some();
    if has_problem {
        left = problem_link(ui, left, cy) - PART_GAP;
    }
    // It says that all is ready only when nothing else is said.
    let (_, warnings, errors) = ctx.messages.counts();
    let is_quiet = !has_problem
        && !ctx.builds
        && ctx.task.is_none()
        && ctx.unsaved.is_empty()
        && warnings + errors == 0;
    if !ctx.shows_scene && (ctx.play.mode != PlayMode::Edit || is_quiet) {
        left = state_text(ui, left, cy, ctx.play) - PART_GAP;
    }
    left = message_counts(ui, &mut ctx, left, cy);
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

/// The strip of the bottom panel with nothing below it: its tabs, where they are while it is
/// open, and the arrow that opens it again. Returns where it ends.
fn folded_tabs(ui: &mut Ui, ctx: &mut StatusBarCtx, bar: Rect) -> f32 {
    let style = ui.style();
    let font = style.fonts.body;
    let tabs = BOTTOM_PANELS.into_iter();
    // One that is docked elsewhere is not folded here. Without any docked here, the arrow
    // makes a panel with all of them.
    let has_any = !ctx.dock_state.bottom_tabs().is_empty();
    let is_here = |tab: &EditorTab| match has_any {
        true => ctx.dock_state.is_bottom_tab(tab),
        false => !ctx.dock_state.is_tab_open(tab),
    };
    let tabs: Vec<_> = tabs
        .filter(is_here)
        .filter_map(|tab| chip_label(&tab).map(|label| (tab, label)))
        .collect();
    let widths: Vec<f32> = tabs
        .iter()
        .map(|(_, label)| ui.text_mut().measure(label, font, None).x.ceil() + 2.0 * TAB_PAD)
        .collect();
    let top = bar.min.y + style.metrics.border;
    let height = bar.max.y - top;
    let at = |x: f32, w: f32| Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, height));
    let begin = bar.min.x + FOLDED_X;
    let right = begin + widths.iter().sum::<f32>() + UNFOLD_W;
    // The ground of a panel, which tells it from what the bar only says.
    let strip = at(bar.min.x, right - bar.min.x);
    ui.painter().rect_filled(strip, 0.0, style.palette.panel);
    let mut x = begin;
    for ((tab, label), width) in tabs.into_iter().zip(widths) {
        folded_tab(ui, ctx, at(x, width), tab, label);
        x += width;
    }
    let button = at(x, UNFOLD_W);
    let id = ui.alloc_id("status_unfold");
    let resp = ui.interact(id, button);
    ui.name_next("show bottom panel");
    let key = ctx.bottom_panel_key.map(|key| format!(" ({key})"));
    let tip = format!("Show the bottom panel{}", key.unwrap_or_default());
    ui.record(id, WidgetKind::Button, &tip, button);
    let color = match resp.hovered {
        true => style.palette.text,
        false => style.palette.text_secondary,
    };
    let up = ChevronDirection::Up;
    paint_chevron(
        ui.painter().paint_mut(),
        button.center(),
        4.0,
        1.5,
        up,
        color,
    );
    show_tooltip_for(ui, button, &tip);
    if resp.clicked {
        ctx.dock_state.toggle_bottom_panel();
    }
    right
}

/// What is wrong with the document in view, in two words, in place of "Ready".
#[derive(Default, Clone)]
struct DocumentProblem {
    text: Option<String>,
    is_error: bool,
    /// The document that said it.
    of: Option<Id>,
    /// The one whose words were clicked, in the frame before.
    clicked: Option<Id>,
}

fn problem<'a>(ui: &'a mut Ui<'_>) -> &'a mut DocumentProblem {
    let memory = &mut ui.ctx_mut().memory;
    memory.data_get_or_insert_with(Id::new("problem of a document"), DocumentProblem::default)
}

/// Called in each frame by the document `of` with something wrong in it that does not stop a
/// save: `1 problem`. Of two documents beside each other, the one with the keys is said. Returns
/// whether what this one said was clicked, in the frame before.
pub(super) fn say_problem(ui: &mut Ui, of: Id, text: &str, is_error: bool) -> bool {
    let has_keys = super::hints::panel_has_keys(ui);
    let said = problem(ui);
    if said.text.is_none() || has_keys {
        said.text = Some(text.to_string());
        (said.is_error, said.of) = (is_error, Some(of));
    }
    said.clicked == Some(of)
}

/// What [`say_problem`] said, with its end at `right`. Returns its left edge.
fn problem_link(ui: &mut Ui, right: f32, cy: f32) -> f32 {
    let said = std::mem::take(problem(ui));
    let (text, is_error) = (said.text.unwrap_or_default(), said.is_error);
    let tip = format!("{text}\nShows what is wrong in Details");
    let shown = sign_button(ui, right, cy, "problem", &text, is_error, &tip);
    problem(ui).clicked = said.of.filter(|_| shown.clicked);
    shown.rect.min.x + COUNT_PAD
}

/// Whether the game runs, with its end at `right` and a dot before it. Returns its left edge.
fn state_text(ui: &mut Ui, right: f32, cy: f32, play: PlayView) -> f32 {
    let state = state_label(play);
    let width = word_width(ui, state);
    let at = Pos2::new((right - width).floor(), cy - WORD_SIZE * 1.25 * 0.5);
    let place = Rect::from_min_max(at, Pos2::new(right, cy + WORD_SIZE));
    ui.name_next("state");
    let id = Id::new("status_state");
    ui.record(id, WidgetKind::Label, state, place);
    let color = ui.style().palette.text;
    ui.painter().text(at, state, WORD_SIZE, color, None);
    let dot = PLAY_DOT * 0.5;
    let center = Pos2::new(at.x - 6.0 - dot, cy);
    play_dot(ui, center, play.mode);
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
/// Returns the left edge of what is beside it, with the gap.
fn unsaved_button(
    ui: &mut Ui,
    right: f32,
    cy: f32,
    ctx: &StatusBarCtx,
    action: &mut MenuAction,
) -> f32 {
    /// As much as a button has at its ends.
    const PAD: f32 = 8.0;
    const CARET_W: f32 = 14.0;
    let style = ui.style();
    let count = ctx.unsaved.len();
    let id = ui.alloc_id("unsaved");
    let popup = id.with("popup");
    if count == 0 {
        // Nothing to say. Saved another way while the list was open.
        Popup::close(ui, popup);
        return right;
    }
    // One is always said by its name, whether it is in front or not.
    let text = match ctx.unsaved {
        [only] => {
            let mut painter = ui.painter();
            let name = painter.elide(&only.name, WORD_SIZE, NAME_MAX_W, Elide::Middle);
            format!("{name} unsaved")
        }
        _ => format!("{count} unsaved"),
    };
    // With the dot of the tabs, as far from the words, which are in the middle, as the caret.
    let words_from = PAD + CARET_W;
    let words_w = word_width(ui, &text).ceil();
    let size = Vec2::new(words_from + words_w + CARET_W + PAD, SAVE_SIZE.y);
    let at = Pos2::new(right - size.x, (cy - size.y * 0.5).round());
    let rect = Rect::from_min_size(at, size);
    let is_open = Popup::is_open(ui, popup);
    let files: Vec<_> = ctx.unsaved.iter().map(|item| item.text.as_str()).collect();
    let mut button = bar_button(None, &text).name("unsaved").size(WORD_SIZE);
    button = button.open(is_open).at(rect);
    if !is_open {
        button = button.tooltip(files.join("\n"));
    }
    let shown = button.show(ui);
    if shown.clicked {
        Popup::toggle(ui, popup);
    }
    let dot = UNSAVED_DOT * 0.5;
    let at = Pos2::new(rect.min.x + PAD + dot, rect.center().y);
    let accent = style.palette.accent_active;
    ui.painter().circle_filled(at, dot, accent);
    let caret = Pos2::new(rect.max.x - PAD - CARET_W * 0.5 + 3.0, rect.center().y);
    let dim = style.palette.text_secondary;
    // It opens upwards.
    let up = ChevronDirection::Up;
    paint_chevron(ui.painter().paint_mut(), caret, 3.0, 1.5, up, dim);
    ui.named("unsaved", |ui| {
        Popup::new(popup, rect, MENU_WIDTH).show(ui, |ui| {
            unsaved_rows(ui, ctx.unsaved, ctx.save_all_key, action);
        });
    });
    rect.min.x - BUTTON_GAP
}

/// Save All is last: the list opens upwards, so that is next to the pointer.
fn unsaved_rows(ui: &mut Ui, unsaved: &[UnsavedItem], key: Option<&str>, action: &mut MenuAction) {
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
    if ui.menu_item_blocked("Save All", key, None::<&str>) {
        *action = MenuAction::SaveAll;
    }
}

/// The errors and the warnings in the Console, in words, with their end at `right`. A click
/// opens the Console at them. Returns the left edge.
fn message_counts(ui: &mut Ui, ctx: &mut StatusBarCtx, mut right: f32, cy: f32) -> f32 {
    let (_, warnings, errors) = ctx.messages.counts();
    let kinds = [
        ("error", errors, LogLevel::Error),
        ("warning", warnings, LogLevel::Warning),
    ];
    for (name, count, level) in kinds {
        if count == 0 {
            continue;
        }
        let shown = message_count(ui, right, cy, name, count, level == LogLevel::Error);
        if shown.clicked {
            *ctx.log_filter = LogFilter::only(level);
            if !ctx.dock_state.is_tab_showing(&EditorTab::Console) {
                ctx.dock_state.open_tab(EditorTab::Console);
            }
        }
        right = shown.rect.min.x - PART_GAP + 2.0 * COUNT_PAD;
    }
    right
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

/// Why nothing of the scene can be saved while the game runs.
pub const STOP_TO_SAVE: &str = "Stop the game to save";

/// Save, with its right edge at `right`. Returns its left edge.
fn save_button(ui: &mut Ui, right: f32, cy: f32, save: &SaveOffer, action: &mut MenuAction) -> f32 {
    let button = bar_button(None, save.word())
        .enabled(save.refused().is_none())
        .tooltip(save.tooltip());
    let width = button.desired_size(ui).x.ceil().max(SAVE_SIZE.x);
    let at = Pos2::new(right - width, (cy - SAVE_SIZE.y * 0.5).round());
    let rect = Rect::from_min_size(at, Vec2::new(width, SAVE_SIZE.y));
    ui.name_next("save");
    if button.at(rect).show(ui).clicked {
        *action = MenuAction::Save;
    }
    rect.min.x
}

/// What is wrong in the document that Save is for, with its right edge at `right`. Returns its
/// left edge, with the gap. That the game runs is seen already.
fn save_reason(ui: &mut Ui, right: f32, cy: f32, ctx: &StatusBarCtx, save: &SaveOffer) -> f32 {
    let is_edited = ctx.play.mode == PlayMode::Edit;
    let Some(reason) = save.blocked.as_deref().filter(|_| is_edited) else {
        return right;
    };
    let text = ui
        .painter()
        .elide(reason, WORD_SIZE, REASON_MAX_W, Elide::End);
    let at = Pos2::new(right - word_width(ui, &text), cy - WORD_SIZE * 1.25 * 0.5);
    let color = ui.style().palette.text;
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
    // It stops the save: with the sign of the field that it leads to.
    let left = at.x - 20.0;
    left + 16.0 - super::field_errors::error_icon(ui, left, cy) - BUTTON_GAP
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

/// One tab of the folded panel. A click opens the panel at it.
fn folded_tab(ui: &mut Ui, ctx: &mut StatusBarCtx, rect: Rect, tab: EditorTab, label: &str) {
    let style = ui.style();
    let font = style.fonts.body;
    let id = ui.alloc_id(("status_chip", label));
    let resp = ui.interact(id, rect);
    // It may be docked elsewhere, and be in view there.
    let is_showing = ctx.dock_state.is_tab_showing(&tab);
    if let Some(node) = ui.record(id, WidgetKind::Button, label, rect) {
        node.checked = Some(is_showing);
    }
    if resp.hovered {
        ui.painter().rect_filled(rect, 0.0, style.palette.hover);
        let does = if is_showing { "Close" } else { "Show" };
        show_tooltip_for(ui, rect, &format!("{does} {label}"));
    }
    // On the line of the other words of the bar, whose line on top it stands below.
    let middle = rect.center().y - style.metrics.border * 0.5;
    let at = Pos2::new(rect.min.x + TAB_PAD, middle - font * 1.25 * 0.5);
    ui.painter().text(at, label, font, style.palette.text, None);
    if resp.clicked {
        ctx.dock_state.toggle_panel(tab);
    }
}

/// `2 errors` behind the sign that a problem has everywhere, with its end at `right`.
fn message_count(
    ui: &mut Ui,
    right: f32,
    cy: f32,
    name: &str,
    count: usize,
    is_error: bool,
) -> Response {
    let plural = if count == 1 { "" } else { "s" };
    let text = format!("{count} {name}{plural}");
    let tip = format!("Show {text} in the Console");
    sign_button(ui, right, cy, name, &text, is_error, &tip)
}

/// Words behind the sign of an error or of a warning.
fn sign_button(
    ui: &mut Ui,
    right: f32,
    cy: f32,
    name: &str,
    text: &str,
    is_error: bool,
    tip: &str,
) -> Response {
    const SIGN: f32 = 14.0;
    let style = ui.style();
    let words_from = COUNT_PAD + SIGN + 6.0;
    let width = words_from + word_width(ui, text).ceil() + COUNT_PAD;
    // The words end where those of the state would.
    let min = Pos2::new(right + COUNT_PAD - width, cy - CHIP_H * 0.5);
    let rect = Rect::from_min_size(min, Vec2::new(width, CHIP_H));
    let id = ui.alloc_id(("status_count", name));
    let resp = ui.interact(id, rect);
    ui.name_next(name);
    ui.record(id, WidgetKind::Button, text, rect);
    if resp.hovered {
        ui.painter()
            .rect_filled(rect, style.rounding.small, style.palette.hover);
        show_tooltip_for(ui, rect, tip);
    }
    let icons = ui.ctx().icons;
    let icon = if is_error { icons.error } else { icons.warning };
    if let Some(icon) = icon {
        let sign = Pos2::new(rect.min.x + COUNT_PAD + SIGN * 0.5, cy);
        let sign = ui.ctx().snap_square(sign, SIGN);
        ui.painter().image(sign, icon, Color::WHITE);
    }
    let at = Pos2::new(rect.min.x + words_from, cy - WORD_SIZE * 1.25 * 0.5);
    let color = style.palette.text;
    ui.painter().text(at, text, WORD_SIZE, color, None);
    resp
}

fn word_width(ui: &mut Ui, s: &str) -> f32 {
    ui.painter().measure_text(s, WORD_SIZE, None).x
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

    /// Two documents beside each other, of which the second one has the keys.
    #[test]
    fn a_click_on_the_problems_is_for_the_document_that_said_them() {
        use super::super::hints::begin_panel;
        use super::super::test_screen::TestScreen;
        let Some(mut screen) = TestScreen::new(Vec2::new(600.0, 200.0)) else {
            return;
        };
        let documents = [("one", "1 problem"), ("two", "2 problems")];
        let mut clicked = Vec::new();
        screen.click("problem", |ui| {
            for (name, text) in documents {
                begin_panel(ui, name == "two");
                if say_problem(ui, Id::new(name), text, true) {
                    clicked.push(name);
                }
            }
            problem_link(ui, 500.0, 100.0);
        });
        assert_eq!(clicked, ["two"]);
    }

    #[test]
    fn save_is_for_the_document_in_front() {
        let scene = |unsaved, blocked: Option<&str>| SaveOffer {
            name: "Lobby".into(),
            unsaved,
            blocked: blocked.map(str::to_string),
            key: Some("Ctrl+S".into()),
            ..SaveOffer::default()
        };
        let clean = scene(false, None);
        assert_eq!(clean.refused(), Some(NOTHING_TO_SAVE));
        assert_eq!(clean.tooltip(), "Save (Ctrl+S)\nLobby\nNothing to save");
        let changed = scene(true, None);
        assert_eq!(changed.refused(), None);
        assert_eq!(changed.tooltip(), "Save (Ctrl+S)\nLobby");
        assert_eq!(
            scene(true, Some(STOP_TO_SAVE)).refused(),
            Some(STOP_TO_SAVE)
        );
        // Without changes that is no reason: it has none to save then, either.
        let playing = scene(false, Some(STOP_TO_SAVE));
        assert_eq!(playing.refused(), Some(NOTHING_TO_SAVE));
        let model = SaveOffer {
            reimports: true,
            ..scene(true, None)
        };
        assert_eq!(model.tooltip(), "Save and Reimport (Ctrl+S)\nLobby");
        // A scene without a file gets one that way, even if nothing is in it.
        let untitled = SaveOffer {
            is_untitled: true,
            ..scene(false, None)
        };
        assert_eq!(untitled.refused(), None);
        assert_eq!(untitled.word(), "Save As\u{2026}");
    }

    #[test]
    fn every_bottom_panel_has_a_chip() {
        for tab in BOTTOM_PANELS {
            assert!(chip_label(&tab).is_some(), "{tab:?}");
        }
    }
}
