//! Console panel. The log index tracks appended messages and only visible rows are drawn.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::time::Duration;

use crate::engine::ecs::SceneView;
use crusty_gui::context::{CursorIcon, Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers, Shortcut};
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    group_digits, Button, EmptyState, HintStrip, Popup, ScrollArea, SearchField, TextEdit, Tooltip,
};

use super::asset_browser::{AssetBrowserEvent, AssetBrowserPanel};
use super::console::{ConsoleLog, LogFilter, LogIndex, LogLevel, LogMessage, LogRun, Origin};
use super::console_cmd::{CommandContext, ConsoleCommandSystem};
use super::hints::{leave_field_hints, leave_hints};
use super::icons::{own_colors, paint_icon};
use super::widgets::bar_button;
use crate::engine::utils::clock;

type Icons = HashMap<String, TextureId>;
const ROW: f32 = 22.0;
const SUGGESTION_H: f32 = 24.0;
const SUGGESTION_KEYS: [(&str, &str); 3] = [
    ("Tab", "Complete"),
    ("\u{2191}/\u{2193}", "Choose"),
    ("Esc", "Close"),
];
/// A line of a message that has several.
const LINE: f32 = 16.0;
/// The rows of the log that stay in view above the details of one.
const ROWS_ABOVE: f32 = 2.0;
/// The most lines of a message that its details show at once.
const DETAIL_LINES: usize = 8;
/// In the details, around the words, and for the line with when and where.
const DETAIL_EDGE: f32 = 8.0 + LINE;
/// Under this width the search has a row of its own, and all of it.
const ONE_ROW: f32 = 645.0;
/// The column of the files that messages are about.
const SOURCE_W: f32 = 200.0;
/// The line that says how many messages are hidden, with its button.
const FOOTER_H: f32 = 26.0;
/// Between the log and the command line, and below that.
const COMMAND_GAP: f32 = 4.0;
/// So much of a row may be behind the list of commands: there are no letters there.
const UNDER_LIST: f32 = 4.0;
const MOST_SUGGESTIONS: usize = 6;
/// The same in a panel lower than this: a dock of 260 px without its tabs.
const LOW_SUGGESTIONS: usize = 5;
const LOW: f32 = 230.0;
/// Under this width Copy and Clear Log are in a menu.
const SIDE: f32 = 420.0;
/// The list of commands: as wide as its words need, within this.
const SUGGESTIONS_W: std::ops::RangeInclusive<f32> = 320.0..=560.0;
/// How strong the ground of an error is.
const ERROR_GROUND: f32 = 0.03;
/// Under this width a row has no time and no source, and the message as many lines as it needs.
const COMPACT: f32 = 480.0;
/// There, what a command does is under its name, and this much in.
const NOTE_IN: f32 = 12.0;

pub struct ConsolePanelCtx<'a> {
    pub messages: &'a mut ConsoleLog,
    pub filter: &'a mut LogFilter,
    pub command_system: &'a mut ConsoleCommandSystem,
    pub input: &'a mut String,
    pub scene: SceneView<'a>,
    pub show_stat_fps: &'a mut bool,
    pub icons: &'a Icons,
    pub assets: &'a mut AssetBrowserPanel,
}

#[derive(Default)]
struct LogView {
    index: LogIndex,
    query: String,
    selected: BTreeSet<u64>,
    anchor: Option<u64>,
    has_keys: bool,
    keyboard: bool,
    completion: Completion,
    /// What is further down than the log shows, if something is: how many errors.
    below: Option<usize>,
    /// "Newest" was clicked.
    jumps: bool,
    /// Clear Log was chosen in the menu of a line. In the next frame: this one still draws them.
    clears: bool,
    wrapped: HashMap<u64, Wrapped>,
    /// The message whose details were shown in the last frame.
    detailed: Option<u64>,
    /// What the list of commands took from the log in the last frame.
    list_h: f32,
    /// How high the log was in the last frame.
    seen_h: f32,
}

/// How long a log that was cleared can come back. Not by the time of a window: the panel can
/// move to another one meanwhile, and that began at another time.
const CAN_COME_BACK: Duration = Duration::from_secs(10);

impl LogView {
    fn clear(&mut self, log: &mut ConsoleLog) {
        if log.iter().next().is_some() {
            log.cleared = Some((clock::now() + CAN_COME_BACK, log.take_messages()));
            self.selected.clear();
            self.anchor = None;
            self.wrapped.clear();
        }
    }

    fn restore(&mut self, log: &mut ConsoleLog) {
        if let Some((_, saved)) = log.cleared.take() {
            log.restore_messages(saved);
            self.index = LogIndex::default();
            self.selected.clear();
            self.wrapped.clear();
            self.anchor = None;
        }
    }

    fn select(&mut self, id: u64, mods: Modifiers) {
        let toggle = mods.intersects(Modifiers::CTRL | Modifiers::META);
        if !toggle {
            self.selected.clear();
        }
        if mods.contains(Modifiers::SHIFT) {
            if let Some(from) = self.anchor {
                let range = from.min(id)..=from.max(id);
                self.selected.extend(
                    self.index
                        .runs
                        .iter()
                        .map(|r| r.first)
                        .filter(|n| range.contains(n)),
                );
                return;
            }
        }
        self.anchor = Some(id);
        if !self.selected.insert(id) {
            self.selected.remove(&id);
        }
    }

    /// How many messages of the log are not shown.
    fn hidden(&self, log: &ConsoleLog) -> u64 {
        let (info, warn, err) = log.counts();
        let shown: u64 = (self.index.runs.iter())
            .map(|run| run.last - run.first + 1)
            .sum();
        ((info + warn + err) as u64).saturating_sub(shown)
    }

    /// What is selected, or `all` that the log shows.
    fn copy(&self, log: &ConsoleLog, all: bool) {
        let mut lines = Vec::new();
        for run in &self.index.runs {
            if all || self.selected.is_empty() || self.selected.contains(&run.first) {
                let msg = log.message(run.first);
                let mut line = format!("{} {} {}", msg.time(), msg.level.prefix(), msg.text);
                if let Some(source) = &msg.source {
                    line.push_str(&format!("  ·  {source}"));
                }
                if run.first != run.last {
                    line.push_str(&format!(" ×{}", run.last - run.first + 1));
                }
                lines.push(line);
            }
        }
        if !lines.is_empty() {
            crusty_gui::clipboard::set_text(lines.join("\n"));
        }
    }
}

/// The picture of a filter, with the gap after it.
const FILTER_ICON: f32 = 20.0;

/// How wide a filter is with its count alone.
fn filter_width(ui: &mut Ui, count: usize) -> f32 {
    let (font, count) = (ui.style().fonts.body, group_digits(count as u64));
    let mono = FontFamily::Mono;
    ui.painter().measure_text_family(&count, font, None, mono).x + 12.0
}

/// The levels, in `room`. A count of zero dims only the number.
/// Info has a picture only where its word has no room: its
/// messages have none.
fn filters(ui: &mut Ui, ctx: &mut ConsolePanelCtx, view: &LogView, room: f32) {
    let (info, warn, err) = ctx.messages.counts();
    let style = ui.style();
    let font = style.fonts.body;
    let limit = (room - 8.0) / 3.0;
    for (name, stem, label, count, on) in [
        ("Errors", "error", "Errors", err, &mut ctx.filter.show_error),
        (
            "Warnings",
            "warning",
            "Warnings",
            warn,
            &mut ctx.filter.show_warning,
        ),
        ("Info", "info", "Info", info, &mut ctx.filter.show_info),
    ] {
        let bare = filter_width(ui, count) + FILTER_ICON;
        let is_empty = count == 0;
        let count = group_digits(count as u64);
        let lw = ui.painter().measure_text(label, font, None).x + 6.0;
        let lw = if lw + bare > limit { 0.0 } else { lw };
        let has_icon = name != "Info" || lw == 0.0;
        let icon_w = if has_icon { FILTER_ICON } else { 0.0 };
        let width = (lw + bare - FILTER_ICON + icon_w).min(limit).max(24.0);
        let row = ui.allocate(Vec2::new(width, style.metrics.control_height));
        let id = Id::new("log filter").with(name);
        ui.name_next(name);
        let (r, focus) = ui.interact_focusable(id, row);
        if r.clicked {
            *on = !*on;
        }
        ui.record_scope(id, WidgetKind::Selectable, name, row, |n| {
            n.checked = Some(*on)
        });
        ui.end_scope();
        let x = row.min.x + 6.0;
        let p = style.palette;
        if *on {
            ui.painter()
                .selected_segment(row, style.rounding.small, &style);
        } else {
            if r.hovered {
                ui.painter().hovered_row(row, style.rounding.small, &style);
            }
            // So that one that is off still looks like something to click.
            let mut painter = ui.painter();
            painter.rect_stroke(row, style.rounding.small, style.metrics.border, p.stroke);
        }
        if focus && view.keyboard {
            ui.painter().focus_ring(row, style.rounding.small, &style);
        }
        if let Some(&icon) = ctx.icons.get(stem).filter(|_| has_icon) {
            paint_icon(
                ui,
                icon,
                Pos2::new(x + 7.0, row.center().y),
                14.0,
                own_colors(!*on),
            );
        }
        let ink = if !*on { p.text_secondary } else { p.text };
        let at = Pos2::new(x + icon_w, row.center().y - font * 0.625);
        if lw > 0.0 {
            ui.painter().text(at, label, font, ink, None);
        }
        ui.painter().text_family(
            at + Vec2::new(lw, 0.0),
            &count,
            font,
            if is_empty { p.text_secondary } else { ink },
            None,
            FontFamily::Mono,
        );
        let does = if *on { "Hide" } else { "Show" };
        let tip = Tooltip::new(format!("{does} {} ({count})", name.to_lowercase()));
        if focus && view.keyboard {
            tip.show_focused(ui, row);
        } else {
            tip.show_for(ui, row);
        }
    }
}

fn search(ui: &mut Ui, view: &mut LogView, width: f32, find: bool) {
    let search = SearchField::new(&mut view.query, "Search log")
        .width(width)
        .request_focus(find)
        .show(ui);
    if search.response.hovered {
        ui.tooltip_for(search.response.rect, "Search log  Ctrl+F");
    }
}

/// What a line's menu copies.
fn copy_label(selected: usize) -> String {
    match selected {
        0 | 1 => "Copy Line".into(),
        count => format!("Copy {} Lines", group_digits(count as u64)),
    }
}

/// How wide Copy All is, and Clear Log.
fn actions_sizes(ui: &mut Ui) -> (f32, f32) {
    let [copy, clear] =
        ["Copy All", "Clear Log"].map(|label| bar_button(None, label).desired_size(ui).x);
    (copy, clear)
}

/// Room for [`actions`]. Undo has some only while it is there: it is the first of them, so that
/// nothing moves under a second click.
fn actions_width(ui: &mut Ui, can_undo: bool) -> f32 {
    let size = ui.style().metrics.control_height;
    if ui.available_size().x < SIDE {
        return size;
    }
    let (copy, clear) = actions_sizes(ui);
    copy + 4.0 + clear + if can_undo { size + 4.0 } else { 0.0 }
}

/// Whether the bar has the way back from Clear Log. An empty log has it in its middle.
fn can_undo(log: &ConsoleLog) -> bool {
    log.cleared.is_some() && log.iter().next().is_some()
}

/// Undo of Clear, Copy All and Clear Log: in a narrow panel the rows of a menu. Returns whether
/// to copy all that the log shows.
fn actions(ui: &mut Ui, ctx: &mut ConsolePanelCtx, view: &mut LogView, is_narrow: bool) -> bool {
    let size = ui.style().metrics.control_height;
    let is_empty = ctx.messages.iter().next().is_none();
    let can_undo = can_undo(ctx.messages);
    let nothing = view.index.runs.is_empty();
    let no_copy = nothing.then_some("There are no visible messages to copy");
    let no_clear = is_empty.then_some("The log is empty");
    if is_narrow {
        let id = Id::new("log menu");
        ui.name_next("more");
        let more = bar_button(ctx.icons.get("more"), "")
            .ghost()
            .exact_size(Vec2::splat(size))
            .open(Popup::is_open(ui, id))
            .tooltip("Copy and clear the log")
            .show(ui);
        if more.clicked {
            Popup::toggle(ui, id);
        }
        let mut copy = false;
        Popup::new(id, more.rect, 160.0).show(ui, |ui| {
            ui.name_next("copy");
            copy = ui.menu_item_blocked("Copy All", None, no_copy);
            ui.separator();
            ui.name_next("clear");
            if ui.menu_item_blocked("Clear Log", None, no_clear) {
                view.clear(ctx.messages);
            }
            if can_undo {
                ui.name_next("undo clear");
                if ui.menu_item("Undo Clear Log") {
                    view.restore(ctx.messages);
                }
            }
        });
        return copy;
    }
    let copy = bar_button(None, "Copy All");
    let clear = bar_button(None, "Clear Log");
    if can_undo {
        ui.name_next("undo clear");
        let undo = bar_button(ctx.icons.get("undo"), "")
            .ghost()
            .exact_size(Vec2::splat(size))
            .tooltip("Undo Clear Log");
        if undo.show(ui).clicked {
            view.restore(ctx.messages);
        }
    }
    ui.name_next("copy");
    let hint = match view.index.runs.len() {
        1 => "Copy the message shown".to_owned(),
        shown => format!("Copy the {} messages shown", group_digits(shown as u64)),
    };
    let copy = copy.tooltip(hint).blocked(no_copy).show(ui).clicked;
    ui.name_next("clear");
    let clear = clear.tooltip("Clear log").blocked(no_clear);
    if clear.show(ui).clicked {
        view.clear(ctx.messages);
    }
    copy
}

/// The rows above the log: the levels, the search and what is done with the log.
fn head(
    ui: &mut Ui,
    ctx: &mut ConsolePanelCtx,
    view: &mut LogView,
    height: f32,
    find: bool,
) -> bool {
    let width = ui.available_size().x;
    let now = clock::now();
    ctx.messages.cleared.take_if(|(until, _)| now >= *until);
    let can_undo = can_undo(ctx.messages);
    let actions_w = actions_width(ui, can_undo);
    if width >= ONE_ROW {
        return ui.row(height, |ui| {
            ui.set_spacing(4.0);
            filters(ui, ctx, view, width);
            let room = ui.available_size().x - actions_w - 4.0;
            let search_w = room.clamp(48.0, 260.0);
            ui.add_space((room - search_w).max(0.0));
            search(ui, view, search_w, find);
            actions(ui, ctx, view, false)
        });
    }
    let done = ui.row(height, |ui| {
        ui.set_spacing(4.0);
        filters(ui, ctx, view, width - actions_w - 8.0);
        ui.add_space((ui.available_size().x - actions_w).max(0.0));
        actions(ui, ctx, view, width < SIDE)
    });
    ui.row(height, |ui| search(ui, view, width, find));
    done
}

/// Below a log that does not show all: how many it leaves out, and the way back to them.
fn say_hidden(ui: &mut Ui, ctx: &mut ConsolePanelCtx, view: &mut LogView, hidden: u64) {
    let style = ui.style();
    let line = ui.allocate(Vec2::new(ui.available_size().x, FOOTER_H));
    ui.painter().rect_filled(line, 0.0, style.palette.header);
    let text = format!("{} hidden", group_digits(hidden));
    let font = style.fonts.body;
    let size = ui.painter().measure_text(&text, font, None);
    let text_w = size.x;
    let at = Pos2::new(line.min.x + 8.0, line.center().y - size.y * 0.5);
    let color = style.palette.text_secondary;
    ui.painter().text(at, &text, font, color, None);
    let is_all = *ctx.filter == LogFilter::default();
    let clear = Button::new(if is_all {
        "Clear Search"
    } else {
        "Clear Filters"
    });
    let size = Vec2::new(clear.desired_size(ui).x, FOOTER_H - 4.0);
    let from = Pos2::new(at.x + text_w + 8.0, line.center().y - size.y * 0.5);
    let place = Rect::from_min_size(from, size);
    ui.name_next("show hidden");
    if clear.at(place).show(ui).clicked {
        *ctx.filter = LogFilter::default();
        view.query.clear();
    }
}

pub fn console_panel(ui: &mut Ui, tab_rect: Rect, mut ctx: ConsolePanelCtx) {
    let id = Id::new("engine_console_panel");
    let mut view = ui
        .ctx_mut()
        .memory
        .data_remove::<LogView>(id)
        .unwrap_or_default();
    let opts = UiOptions {
        padding: Vec2::new(8.0, 0.0),
        spacing: 0.0,
    };
    ui.run_at(tab_rect, Direction::TopDown, id, opts, |ui| {
        let style = ui.style();
        let height = style.metrics.control_height + 4.0;
        if ui.ctx().input.pointer_pressed {
            view.has_keys = ui.contains_pointer(tab_rect);
            view.keyboard = false;
        } else if ui.ctx().input.key_pressed(Key::Tab) {
            view.keyboard = true;
        }
        let keys = view.has_keys || (ui.contains_pointer(tab_rect) && !ui.ctx().text_has_keys());
        let find = keys
            && ui
                .ctx_mut()
                .input
                .consume_shortcut(Shortcut::ctrl(Key::Char('f')));
        if std::mem::take(&mut view.clears) {
            view.clear(ctx.messages);
        }
        let copy = head(ui, &mut ctx, &mut view, height, find);
        if view.index.update(ctx.messages, ctx.filter, &view.query) {
            view.selected.clear();
            view.anchor = None;
        }
        if let Some(first) = view.index.runs.front() {
            while view.selected.first().is_some_and(|id| *id < first.first) {
                view.selected.pop_first();
            }
        } else {
            view.selected.clear();
            view.anchor = None;
        }
        let latest = std::mem::take(&mut view.jumps);
        let is_typing = ui.ctx().text_has_keys();
        let copies = Shortcut::ctrl(Key::Char('c'));
        if copy || keys && !is_typing && ui.ctx_mut().input.consume_shortcut(copies) {
            view.copy(ctx.messages, copy);
        }

        ui.add_space(4.0);
        let bar = style.metrics.control_height + 2.0 * COMMAND_GAP;
        // A search that finds nothing says so in the log, with the way back.
        let hidden = match view.index.runs.is_empty() && !view.query.is_empty() {
            true => 0,
            false => view.hidden(ctx.messages),
        };
        let footer = if hidden > 0 { FOOTER_H } else { 0.0 };
        let room = (ui.available_size().y - bar - footer).max(0.0);
        // One chosen message that its row cuts says all of itself above the command line. No row
        // gets higher for it, so the log does not move under the pointer.
        let one = view.selected.first().copied();
        let one = one.filter(|_| view.selected.len() == 1);
        let width = ui.available_size().x;
        let is_compact = width - ScrollArea::GUTTER < COMPACT;
        let text = one
            .filter(|_| !is_compact)
            .and_then(|id| whole_text(ui, ctx.messages.message(id), width));
        let detail_h = text
            .as_ref()
            .map_or(0.0, |it| detail_height(it.lines.len(), room));
        let detail_h = match width >= 500.0 && detail_h > 0.0 {
            // It begins right under the last whole row.
            true => room - ((room - detail_h) / ROW).floor() * ROW,
            false => detail_h,
        };
        let chosen = one.filter(|_| detail_h > 0.0);
        let grown = one.filter(|_| is_compact);
        let is_new = one.is_some() && one != view.detailed;
        view.detailed = one;
        let log_h = room - detail_h;
        let command_id = Id::new("log command");
        let log_rect = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, log_h));
        ui.painter()
            .rect_filled(log_rect, 0.0, style.palette.window);
        let was_at_end = std::mem::take(&mut view.below).is_none();
        if view.index.runs.is_empty() {
            let empty = ctx.messages.iter().next().is_none();
            let cleared = ctx
                .messages
                .cleared
                .as_ref()
                .filter(|_| empty)
                .map(|(_, saved)| {
                    format!(
                        "Cleared {} {}",
                        group_digits(saved.len() as u64),
                        if saved.len() == 1 {
                            "message"
                        } else {
                            "messages"
                        }
                    )
                });
            let state = if let Some(title) = &cleared {
                ui.name_next("undo clear");
                EmptyState::new(title).button(bar_button(ctx.icons.get("undo"), "Undo Clear"))
            } else if empty {
                EmptyState::new("No messages yet").hint("Type “help” for the commands")
            } else if view.query.is_empty() {
                EmptyState::new("The filters hide all messages")
            } else {
                EmptyState::nothing_matches(&view.query)
            };
            if state.show(ui, log_rect) {
                if cleared.is_some() {
                    view.restore(ctx.messages);
                } else {
                    view.query.clear();
                }
            }
            ui.add_space(log_h);
        } else {
            // The list of commands takes its place from the log, where that is high enough:
            // so it stands on the command line, and the newest message above it.
            let above = log_h + footer + detail_h - view.list_h;
            let seen_h = match view.list_h > 0.0 && above >= ROW - UNDER_LIST {
                true => above.clamp(ROW, log_h.max(ROW)),
                false => log_h,
            };
            // Snap the common fixed-height view to complete lines, even in a short dock.
            let fixed = log_rect.width() >= 500.0 && seen_h >= ROW;
            let visible = (seen_h / ROW).floor() as usize;
            let list_h = match fixed {
                true => visible as f32 * ROW,
                false => {
                    let width = log_rect.width() - ScrollArea::GUTTER;
                    whole_rows(&row_heights(ui, &ctx, &mut view, width), seen_h)
                }
            };
            let mut list = ScrollArea::new(list_h)
                .auto_shrink(false)
                .stick_to_bottom(true)
                .keep_gutter()
                .inset(0.0)
                .spacing(0.0);
            // One that gets lower keeps the newest message in view, if it was.
            let is_lower = seen_h < std::mem::replace(&mut view.seen_h, seen_h);
            if latest || is_lower && was_at_end && !is_new {
                list = list.reveal(f32::MAX, f32::MAX);
            } else if let (true, true, Some(id)) = (fixed, is_new, one) {
                // The details took the place of the last rows: the chosen one stays in view, and
                // all its lines do.
                let runs = || view.index.runs.iter();
                let above = runs().take_while(|run| run.first != id);
                let at: usize = above.map(|run| run.lines).sum();
                let lines = runs()
                    .find(|run| run.first == id)
                    .map_or(1, |run| run.lines);
                list = list.reveal(at as f32 * ROW, (at + lines) as f32 * ROW);
            }
            list.show(ui, |ui| {
                let width = ui.available_size().x;
                if fixed {
                    // Each line of a message is as high as a row: none is ever cut in half.
                    let count: usize = view.index.runs.iter().map(|run| run.lines).sum();
                    let clip = ui.clip_rect();
                    let offset = clip.min.y - ui.cursor().y;
                    let first =
                        ((offset / ROW).round() as usize).min(count.saturating_sub(visible));
                    ui.allocate(Vec2::new(width, count as f32 * ROW));
                    // On whole pixels, or the line between two selected rows is blurred.
                    let top = Pos2::new(clip.min.x, clip.min.y.round());
                    let mut line = 0;
                    for i in 0..view.index.runs.len() {
                        let run = view.index.runs[i];
                        let from = line;
                        line += run.lines;
                        if line <= first || from >= first + visible {
                            continue;
                        }
                        let y = (from as f32 - first as f32) * ROW;
                        let size = Vec2::new(width, run.lines as f32 * ROW);
                        let rect = Rect::from_min_size(top + Vec2::new(0.0, y), size);
                        message_row(ui, rect, &mut ctx, &mut view, run);
                    }
                    if first + visible < count {
                        view.below = Some(errors_after(&view.index, ctx.messages, first + visible));
                    }
                    return;
                }
                let heights = row_heights(ui, &ctx, &mut view, width);
                let clip = ui.clip_rect();
                let mut errors = 0;
                for (i, height) in heights.into_iter().enumerate() {
                    let run = view.index.runs[i];
                    let row = ui.allocate(Vec2::new(width, height));
                    if is_new && grown == Some(run.first) {
                        ui.scroll_to(row);
                    }
                    // Whole messages only: half a line of text cannot be read.
                    let is_whole = row.min.y >= clip.min.y - 0.5 && row.max.y <= clip.max.y + 0.5;
                    // One that is higher than the log is there while it fills all of it.
                    let fills = row.min.y <= clip.min.y && row.max.y >= clip.max.y;
                    if is_whole || fills {
                        message_row(ui, row, &mut ctx, &mut view, run);
                    } else if row.max.y > clip.max.y {
                        let level = ctx.messages.message(run.first).level;
                        errors += usize::from(level == LogLevel::Error);
                    }
                }
                view.below = (ui.cursor().y > clip.max.y + 1.0).then_some(errors);
            });
            ui.add_space(log_h - list_h);
        }
        if hidden > 0 {
            say_hidden(ui, &mut ctx, &mut view, hidden);
        }
        if let (Some(id), Some(text)) = (chosen, text) {
            let size = Vec2::new(ui.available_size().x, detail_h);
            let area = ui.allocate(size);
            details(ui, area, &mut ctx, &view, (id, &text));
        }
        let popup = command_id.with("suggestions");
        let open = Popup::is_open(ui, popup);
        let focused = ui.ctx().memory.focused_widget == Some(command_id);
        let matches = view.completion.matches(
            ctx.command_system,
            ctx.input,
            focused || open && ui.ctx().input.pointer_pressed,
        );
        if matches.is_empty() {
            Popup::close(ui, popup);
        } else if !open {
            Popup::toggle(ui, popup);
        }
        let bar_rect = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, bar));
        let mut look = SuggestionLook::new(ui, &matches);
        let most = match tab_rect.height() < LOW {
            true => LOW_SUGGESTIONS,
            false => MOST_SUGGESTIONS,
        };
        // The newest row stays in sight above the list.
        let above = bar_rect.min.y - log_rect.min.y - ROW;
        look.is_low = look.height(matches.len().min(2)) > above;
        let shown = suggestions_in(above, look, matches.len(), most);
        // A pop-up stands 2 px from its anchor, and this one 4 px from the field.
        let field = bar_rect.min + Vec2::new(0.0, COMMAND_GAP - 2.0);
        let anchor = Rect::from_min_size(field, Vec2::new(look.width, bar));
        let mut picked = None;
        let list = Popup::new(popup, anchor, look.width).upward(true);
        list.show(ui, |ui| {
            ui.set_spacing(0.0);
            picked = view.completion.list(ui, &matches, shown, look);
        });
        if picked.is_some() {
            Popup::close(ui, popup);
        } else if open && !Popup::is_open(ui, popup) && !matches.is_empty() {
            view.completion.dismissed = true;
        }
        view.completion.open = Popup::is_open(ui, popup);
        view.list_h = match view.completion.open {
            true if look.is_low => look.height(shown),
            true => look.height(shown) + 4.0,
            false => 0.0,
        };
        view.completion.is_low = look.is_low;
        command(ui, ctx, &mut view, command_id, picked, bar);
        leave_hints(ui, tab_rect, &[("Ctrl+F", "Search"), ("Ctrl+C", "Copy")]);
    });
    ui.ctx_mut().memory.data_insert(id, view);
}

/// How many errors begin at this line of a wide log or below it.
fn errors_after(index: &LogIndex, log: &ConsoleLog, line: usize) -> usize {
    if log.counts().2 == 0 {
        return 0;
    }
    let mut at = 0;
    let is_below = |run: &&LogRun| {
        let from = at;
        at += run.lines;
        from >= line && log.message(run.first).level == LogLevel::Error
    };
    index.runs.iter().filter(is_below).count()
}

/// At the end of the command line while the log is scrolled up: the way to the last message,
/// and how many `errors` are on that way.
fn newest_button(ui: &Ui, errors: usize) -> Button {
    let label = match ui.available_size().x < SIDE {
        true => "Newest",
        false => "Jump to Newest",
    };
    let label = match errors {
        0 => label.to_string(),
        1 => format!("{label} · 1 error"),
        count => format!("{label} · {} errors", group_digits(count as u64)),
    };
    bar_button(None, &label)
        .takes_focus(false)
        .tab_stop()
        .tooltip("Go to the newest message")
}

/// How high each message is in a panel that is not wide enough for rows of one line.
fn row_heights(ui: &mut Ui, ctx: &ConsolePanelCtx, view: &mut LogView, width: f32) -> Vec<f32> {
    if width >= COMPACT {
        let runs = view.index.runs.iter();
        return runs.map(|run| run.lines as f32 * ROW).collect();
    }
    let font = ui.style().fonts.body;
    let mono = FontFamily::Mono;
    let glyph = ui.painter().measure_text_family("0", font, None, mono).x;
    if let Some(first) = view.index.runs.front() {
        view.wrapped.retain(|id, _| *id >= first.first);
    }
    let wrapped = &mut view.wrapped;
    let chosen = view.selected.first().filter(|_| view.selected.len() == 1);
    let height = |run: &LogRun| {
        let msg = ctx.messages.message(run.first);
        let count = if run.last > run.first { 60.0 } else { 0.0 };
        let chars = chars_in(width - count - 32.0, glyph);
        let wrapped = wrapped.entry(run.first).or_default();
        if wrapped.chars != chars {
            *wrapped = Wrapped::new(msg, chars, glyph);
        }
        let about = match chosen == Some(&run.first) {
            true => about_lines(msg.parts().1, chars),
            false => 0,
        };
        ROW + (wrapped.lines.len() + about).saturating_sub(1) as f32 * LINE
    };
    view.index.runs.iter().map(height).collect()
}

/// As many of the last rows as there are whole ones in `room`: the log begins with a whole one.
fn whole_rows(heights: &[f32], room: f32) -> f32 {
    let mut used = 0.0;
    for height in heights.iter().rev() {
        if used + height > room {
            return if used > 0.0 { used } else { room };
        }
        used += height;
    }
    room
}

/// How the list of commands is drawn: a column of names, one of what they do, and the short
/// names at the end.
#[derive(Clone, Copy)]
struct SuggestionLook {
    width: f32,
    /// Where the help begins, right of the names.
    help: f32,
    /// How wide the short names are.
    short: f32,
    /// In a panel too low for it: lower rows, and the keys are in the status bar.
    is_low: bool,
}

impl SuggestionLook {
    /// Left and right of the words in a row.
    const PAD: f32 = 8.0;
    /// Around the rows, that of a pop-up.
    const AROUND: f32 = 4.0;
    /// Between two columns.
    const GAP: f32 = 16.0;

    fn new(ui: &mut Ui, matches: &[Suggestion]) -> Self {
        let font = ui.style().fonts.body;
        let mut painter = ui.painter();
        let (mut name, mut help, mut short) = (0.0f32, 0.0f32, 0.0f32);
        for it in matches {
            let mono = FontFamily::Mono;
            name = name.max(painter.measure_text_family(it.name, font, None, mono).x);
            short = short.max(painter.measure_text(&it.short, font, None).x);
            help = help.max(painter.measure_text(it.help, font, None).x);
        }
        Self::fit(name, help, short)
    }

    fn fit(name: f32, help: f32, short: f32) -> Self {
        let at = (Self::PAD + name + Self::GAP).ceil();
        let short = if short > 0.0 { short + Self::GAP } else { 0.0 };
        let wanted = at + help + short + Self::PAD + 2.0 * Self::AROUND + 2.0;
        let (least, most) = (*SUGGESTIONS_W.start(), *SUGGESTIONS_W.end());
        Self {
            width: wanted.ceil().clamp(least, most),
            help: at,
            short,
            is_low: false,
        }
    }

    fn row(&self) -> f32 {
        match self.is_low {
            true => ROW,
            false => SUGGESTION_H,
        }
    }

    /// Of the whole list with `rows` commands and its keys.
    fn height(&self, rows: usize) -> f32 {
        let keys = if self.is_low { 0.0 } else { HintStrip::HEIGHT };
        rows as f32 * self.row() + keys + 2.0 * Self::AROUND + 2.0
    }
}

/// How many of `count` suggestions are shown at once in `room`: two at least.
fn suggestions_in(room: f32, look: SuggestionLook, count: usize, most: usize) -> usize {
    let fit = ((room - look.height(0)) / look.row()).floor().max(0.0) as usize;
    count.min(fit.clamp(2, most))
}

/// The word for what a message is.
fn level_name(msg: &LogMessage) -> &'static str {
    match msg.level {
        _ if msg.origin == Origin::Command => "Command",
        LogLevel::Info => "Info",
        LogLevel::Warning => "Warning",
        LogLevel::Error => "Error",
    }
}

/// So many letters have room in `width`.
fn chars_in(width: f32, glyph: f32) -> usize {
    (width / glyph.max(1.0)).floor().max(1.0) as usize
}

/// What the message says, without the sign of a command.
fn words_of(msg: &LogMessage) -> &str {
    let text = msg.parts().0;
    match msg.origin {
        Origin::Command => text.strip_prefix("> ").unwrap_or(text),
        _ => text,
    }
}

/// A name and what explains it, in a line of an answer that has both in columns.
fn columns(msg: &LogMessage, line: &str) -> Option<(usize, usize)> {
    let end = line.find("   ").filter(|_| msg.origin == Origin::Answer)?;
    let after = line[end..].find(|it: char| it != ' ')?;
    (end > 0).then_some((end, end + after))
}

/// A message in lines that have room, at words where that is possible. Nothing is left out.
#[derive(Default)]
struct Wrapped {
    chars: usize,
    /// With whether it explains the one above it.
    lines: Vec<(String, bool)>,
}

impl Wrapped {
    /// `chars` of the width `glyph` have room in a line.
    fn new(msg: &LogMessage, chars: usize, glyph: f32) -> Self {
        let mut all = Self {
            chars,
            lines: Vec::new(),
        };
        let note_chars = chars_in(chars as f32 * glyph - NOTE_IN, glyph);
        for line in words_of(msg).split('\n') {
            match columns(msg, line) {
                Some((end, from)) => {
                    all.add(&line[..end], chars, false);
                    all.add(&line[from..], note_chars, true);
                }
                None => all.add(line, chars, false),
            }
        }
        all
    }

    fn add(&mut self, mut line: &str, chars: usize, is_note: bool) {
        while let Some((end, _)) = line.char_indices().nth(chars) {
            let split = match line[end..].starts_with(char::is_whitespace) {
                true => Some(end),
                false => line[..end].rfind(char::is_whitespace),
            };
            let split = split.filter(|n| *n > 0).unwrap_or(end);
            self.lines.push((line[..split].to_string(), is_note));
            line = line[split..].trim_start();
        }
        self.lines.push((line.to_string(), is_note));
    }

    fn draw(&self, ui: &mut Ui, at: Pos2) {
        let style = ui.style();
        let (font, p) = (style.fonts.body, style.palette);
        for (i, (line, is_note)) in self.lines.iter().enumerate() {
            let (x, color) = match is_note {
                true => (NOTE_IN, p.text_secondary),
                false => (0.0, p.text),
            };
            let at = at + Vec2::new(x, i as f32 * LINE);
            ui.painter()
                .text_family(at, line, font, color, None, FontFamily::Mono);
        }
    }
}

/// What a message is, before it: the picture of its level, or the sign after which one types
/// for a command.
fn level_sign(ui: &mut Ui, icons: &Icons, msg: &LogMessage, center: Pos2) {
    if msg.origin == Origin::Command {
        let style = ui.style();
        let (font, mono) = (style.fonts.body, FontFamily::Mono);
        let size = ui.painter().measure_text_family(">", font, None, mono);
        let color = style.palette.text_secondary;
        let at = center - size * 0.5;
        ui.painter().text_family(at, ">", font, color, None, mono);
        return;
    }
    let icon = match msg.level {
        LogLevel::Error => "error",
        LogLevel::Warning => "warning",
        // Most are: what is wrong stands out from them.
        LogLevel::Info => return,
    };
    if let Some(&picture) = icons.get(icon) {
        paint_icon(ui, picture, center, 16.0, own_colors(false));
    }
}

fn message_row(ui: &mut Ui, row: Rect, ctx: &mut ConsolePanelCtx, view: &mut LogView, run: LogRun) {
    let msg = ctx.messages.message(run.first);
    let source = msg.parts().1;
    let style = ui.style();
    let p = style.palette;
    let font = style.fonts.body;
    let y = row.min.y + ROW * 0.5;
    let compact = row.width() < COMPACT;
    let label_y = y - ui.painter().measure_text("Ag", font, None).y * 0.5;
    let mut end = row.max.x - if compact { 6.0 } else { 8.0 };
    let count =
        (run.last > run.first).then(|| format!("×{}", group_digits(run.last - run.first + 1)));
    let count_w = count
        .as_ref()
        .map_or(0.0, |it| ui.painter().measure_text(it, font, None).x);
    if count.is_some() {
        end -= count_w + 14.0;
    }
    let time = msg.time();
    let is_chosen = view.selected.len() == 1 && view.selected.contains(&run.first);
    let mono = FontFamily::Mono;
    let glyph = ui.painter().measure_text_family("0", font, None, mono).x;
    let left = row.min.x + if compact { 26.0 } else { words_at(glyph) };
    let message = words_of(msg);
    // The files are a column of their own at the right, so that both have a straight edge.
    let source_w = SOURCE_W.min(row.width() * 0.33);
    // A line of the engine's own code says nothing to most: the tooltip has it.
    let is_code = |name: &&str| name.contains(".rs:");
    let link = source.filter(|it| !compact && !is_code(it)).map(|name| {
        let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let label = ui
            .painter()
            .elide_family(file, font, source_w, Elide::Middle, mono);
        let width = ui.painter().measure_text_family(&label, font, None, mono).x;
        let at = Pos2::new(row.max.x - 8.0 - width, row.min.y);
        (name, label, Rect::from_min_size(at, Vec2::new(width, ROW)))
    });
    if !compact {
        end -= source_w + 16.0;
    }
    let mut lines = message.split('\n').filter(|_| !compact).map(|line| {
        let room = (end - left).max(0.0);
        let mut painter = ui.painter();
        painter.elide_family(line, font, room, Elide::End, FontFamily::Mono)
    });
    let line = lines.next().unwrap_or_default();
    let more_lines: Vec<String> = lines.collect();
    // How often it came, right after the message.
    let badge_x = match compact {
        true => row.max.x - 18.0 - count_w,
        false => {
            let width = ui.painter().measure_text_family(&line, font, None, mono).x;
            left + width + 8.0
        }
    };
    // The chosen one in a narrow log says all of itself: its words, and quietly when and where.
    let grown = view.wrapped.get(&run.first);
    let grown = grown.filter(|_| compact && is_chosen);
    let link = match (grown, source) {
        (Some(wrapped), Some(name)) => {
            let about = about_lines(source, wrapped.chars);
            let after = if about > 1 { "" } else { "00:00:00 · " };
            let lines = wrapped.lines.len() + about - 1;
            let mut painter = ui.painter();
            let from = left + painter.measure_text_family(after, font, None, mono).x;
            let room = (row.max.x - 6.0 - from).max(0.0);
            let label = painter.elide_family(name, font, room, Elide::Middle, mono);
            let width = painter.measure_text_family(&label, font, None, mono).x;
            let at = Pos2::new(from, label_y + lines as f32 * LINE);
            Some((name, label, Rect::from_min_size(at, Vec2::new(width, LINE))))
        }
        _ => link,
    };
    let id = Id::new("log_row").with(run.first);
    ui.name_next(&format!("message {}", run.first));
    let mut hit = row;
    // Keep the entire row selectable except for the source under the pointer.
    if let Some((_, _, rect)) = link
        .as_ref()
        .filter(|(_, _, rect)| ui.contains_pointer(*rect))
    {
        match compact {
            true => hit.max.y = rect.min.y,
            false => hit.max.x = rect.min.x,
        }
    }
    let (resp, focus) = ui.interact_focusable(id, hit);
    let right = ui.ctx().input.right_pressed && resp.hovered;
    if resp.clicked || (right && !view.selected.contains(&run.first)) {
        view.select(run.first, ui.ctx().input.modifiers);
        view.has_keys = true;
    }
    let selected = view.selected.contains(&run.first);
    ui.record_scope(id, WidgetKind::Selectable, &msg.text, row, |n| {
        n.checked = Some(selected)
    });
    if msg.level == LogLevel::Error && !selected {
        let ground = msg.level.color().with_alpha(ERROR_GROUND);
        ui.painter().rect_filled_translucent(row, 0.0, ground);
    }
    if selected {
        // A line stays between two of them.
        let fill = Rect::from_min_max(row.min, row.max - Vec2::new(0.0, 1.0));
        ui.painter().selected_row(fill, 0.0, &style);
    } else if resp.hovered {
        ui.painter().hovered_row(row, 0.0, &style);
    }
    if focus && view.keyboard {
        ui.painter().focus_ring(row, style.rounding.small, &style);
    }
    let at = Pos2::new(row.min.x + if compact { 10.0 } else { 15.0 }, y);
    level_sign(ui, ctx.icons, msg, at);
    if !compact {
        ui.painter().text_family(
            Pos2::new(row.min.x + 30.0, label_y),
            &time,
            font,
            p.text_secondary,
            None,
            FontFamily::Mono,
        );
    }
    if let Some(wrapped) = view.wrapped.get(&run.first).filter(|_| compact) {
        if is_chosen {
            let at = Pos2::new(left, label_y + wrapped.lines.len() as f32 * LINE);
            let is_alone = source.is_none() || about_lines(source, wrapped.chars) > 1;
            let when = if is_alone {
                time.clone()
            } else {
                format!("{time} ·")
            };
            let mono = FontFamily::Mono;
            ui.painter()
                .text_family(at, &when, font, p.text_secondary, None, mono);
        }
        wrapped.draw(ui, Pos2::new(left, label_y));
    } else {
        for (i, line) in [line].into_iter().chain(more_lines).enumerate() {
            let at = Pos2::new(left, label_y + i as f32 * ROW);
            // What explains a command is quieter than its name.
            let (name, note) = match columns(msg, &line) {
                Some((end, from)) => (&line[..end], Some((from, &line[from..]))),
                None => (&line[..], None),
            };
            ui.painter().text_family(at, name, font, p.text, None, mono);
            if let Some((from, note)) = note {
                let at = at + Vec2::new(line[..from].chars().count() as f32 * glyph, 0.0);
                ui.painter()
                    .text_family(at, note, font, p.text_secondary, None, mono);
            }
        }
    }
    if let Some(count) = count {
        let badge =
            Rect::from_min_size(Pos2::new(badge_x, y - 9.0), Vec2::new(count_w + 10.0, 18.0));
        ui.painter()
            .rect_filled(badge, style.rounding.small, p.header);
        ui.painter().text(
            Pos2::new(badge.min.x + 5.0, label_y),
            &count,
            font,
            p.text,
            None,
        );
    }
    if let Some((source, label, rect)) = link {
        source_link(ui, ctx.assets, view.keyboard, id, rect, source, &label);
    }
    if resp.hovered || (focus && view.keyboard) {
        let mut tip = Tooltip::new(message).meta(format!("{time} · {}", level_name(msg)));
        if let Some(source) = source {
            tip = tip.path(source);
        }
        if focus && view.keyboard {
            tip.show_focused(ui, row);
        } else {
            tip.show_for(ui, row);
        }
    }
    ui.context_menu_for(id, hit, |ui| {
        ui.name_next("Copy Line");
        if ui.menu_item_shortcut(copy_label(view.selected.len()), "Ctrl+C", true) {
            view.copy(ctx.messages, false);
        }
        if ui.menu_item("Copy All") {
            view.copy(ctx.messages, true);
        }
        ui.separator();
        if ui.menu_item("Clear Log") {
            view.clears = true;
            ui.ctx_mut().request_repaint();
        }
    });
    ui.end_scope();
}

/// The file that a message is about, at `rect`. A click opens it if it is an asset.
fn source_link(
    ui: &mut Ui,
    assets: &mut AssetBrowserPanel,
    keyboard: bool,
    id: Id,
    rect: Rect,
    source: &str,
    label: &str,
) {
    let style = ui.style();
    let p = style.palette;
    let font = style.fonts.body;
    let path = source.split_once(" on ").map_or(source, |(path, _)| path);
    let asset = assets.registry.get_by_path(Path::new(path));
    let asset = asset.map(|asset| asset.id);
    let mut color = p.text_secondary;
    let mut is_pointed_at = false;
    if let Some(asset) = asset {
        let link_id = id.with("source");
        ui.name_next("source");
        let (link, focused) = ui.interact_focusable(link_id, rect);
        if focused && keyboard {
            ui.painter().rect_stroke(rect, 0.0, 1.0, p.focus_ring);
        }
        ui.record(link_id, WidgetKind::Button, source, rect);
        if link.clicked {
            let opened = AssetBrowserEvent::AssetOpened { id: asset };
            assets.events.push(opened);
        }
        is_pointed_at = link.hovered;
        if is_pointed_at {
            color = p.text;
            ui.ctx_mut().set_cursor_icon(CursorIcon::Pointer);
            Tooltip::new(format!("Open {source}")).show_for(ui, rect);
        }
    } else {
        Tooltip::new(source).show_for(ui, rect);
    }
    let size = ui
        .painter()
        .measure_text_family("Ag", font, None, FontFamily::Mono);
    let at = Pos2::new(rect.min.x, rect.center().y - size.y * 0.5);
    ui.painter()
        .text_family(at, label, font, color, None, FontFamily::Mono);
    if is_pointed_at {
        let y = at.y + size.y;
        let (from, to) = (Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y));
        ui.painter().line_segment(from, to, 1.0, color);
    }
}

/// How high the details of a message of so many lines are in a log with `room` above the command
/// line: all of them where that leaves some rows in view, or as many as there is room for.
fn detail_height(lines: usize, room: f32) -> f32 {
    let most = ((room - ROWS_ABOVE * ROW - DETAIL_EDGE) / LINE).floor();
    match most < 1.0 {
        true if room >= ROW + DETAIL_EDGE + LINE => DETAIL_EDGE + LINE,
        true => 0.0,
        false => DETAIL_EDGE + lines.min(DETAIL_LINES).min(most as usize) as f32 * LINE,
    }
}

/// Where the words of a message begin in a wide row, after its picture and its time.
fn words_at(glyph: f32) -> f32 {
    30.0 + "00:00:00".len() as f32 * glyph + 12.0
}

/// All of a message whose row cuts it in a log of this `width`, as its details show it.
fn whole_text(ui: &mut Ui, msg: &LogMessage, width: f32) -> Option<Wrapped> {
    let (font, mono) = (ui.style().fonts.body, FontFamily::Mono);
    let glyph = ui.painter().measure_text_family("0", font, None, mono).x;
    let room = width - ScrollArea::GUTTER - words_at(glyph) - 24.0 - SOURCE_W.min(width / 3.0);
    let chars = chars_in(room, glyph);
    let is_cut = |line: &str| line.chars().count() > chars;
    if !words_of(msg).split('\n').any(is_cut) {
        return None;
    }
    let room = width - DETAIL_LEFT - 8.0 - ScrollArea::GUTTER;
    Some(Wrapped::new(msg, chars_in(room, glyph), glyph))
}

/// Where the words of the details begin, after the picture.
const DETAIL_LEFT: f32 = 30.0;

/// The quiet lines below the chosen message in a narrow log: when it came, and its file, on
/// a line of its own where both do not fit.
fn about_lines(source: Option<&str>, chars: usize) -> usize {
    let time = "00:00:00 · ".chars().count();
    1 + usize::from(source.is_some_and(|it| time + it.chars().count() > chars))
}

/// The message with this `id` in whole, and below it when it came, what it is and the file that
/// it is about.
fn details(
    ui: &mut Ui,
    area: Rect,
    ctx: &mut ConsolePanelCtx,
    view: &LogView,
    (id, text): (u64, &Wrapped),
) {
    let msg = ctx.messages.message(id);
    let source = msg.parts().1.map(str::to_string);
    let level = level_name(msg);
    let (time, utc) = (msg.time(), msg.utc_time());
    let run = view.index.runs.iter().find(|run| run.first == id);
    let times = run.map_or(1, |run| run.last - run.first + 1);
    let whole = msg.text.clone();

    let style = ui.style();
    let p = style.palette;
    let font = style.fonts.body;
    let mono = FontFamily::Mono;
    ui.painter().rect_filled(area, 0.0, p.header);
    let top = Rect::from_min_size(area.min, Vec2::new(area.width(), style.metrics.border));
    ui.painter().rect_filled(top, 0.0, p.stroke);
    let scope = Id::new("log details");
    ui.name_next("details");
    ui.record_scope(scope, WidgetKind::Label, &whole, area, |_| {});
    let left = area.min.x + DETAIL_LEFT;
    let right = area.max.x - 8.0;
    let at = Pos2::new(area.min.x + 15.0, area.min.y + 6.0 + LINE * 0.5);
    level_sign(ui, ctx.icons, ctx.messages.message(id), at);
    let glyph = ui.painter().measure_text_family("0", font, None, mono).x;
    // The last line is for when and where; the message has the others, and scrolls in them.
    let lines = ((area.height() - DETAIL_EDGE) / LINE).floor().max(1.0);
    let from = Pos2::new(left, area.min.y + 5.0);
    let size = Vec2::new(area.max.x - left, lines * LINE);
    let opts = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let place = Rect::from_min_size(from, size);
    ui.run_at(place, Direction::TopDown, scope.with(id), opts, |ui| {
        let scroll = ScrollArea::new(lines * LINE).inset(0.0).spacing(0.0);
        let scroll = scroll.auto_shrink(false).keep_gutter().rows(LINE);
        scroll.show(ui, |ui| {
            let at = ui.cursor();
            let height = text.lines.len() as f32 * LINE;
            ui.allocate(Vec2::new(ui.available_size().x, height));
            text.draw(ui, at);
        });
    });
    let y = from.y + 2.0 + (text.lines.len() as f32).min(lines) * LINE;
    let mut about = format!("{time} · {level}");
    if times > 1 {
        about.push_str(&format!(" · {} times", group_digits(times)));
    }
    let used = ui.painter().text_family(
        Pos2::new(left, y),
        &about,
        font,
        p.text_secondary,
        None,
        mono,
    );
    let when = Rect::from_min_size(Pos2::new(left, y), Vec2::new(used.x, LINE));
    Tooltip::new(&time).meta(utc).show_for(ui, when);
    if let Some(source) = source {
        let from = left + used.x + 3.0 * glyph;
        let room = (right - from).max(0.0);
        let label = ui
            .painter()
            .elide_family(&source, font, room, Elide::Middle, mono);
        let width = ui.painter().measure_text_family(&label, font, None, mono).x;
        let rect = Rect::from_min_size(Pos2::new(from, y), Vec2::new(width, LINE));
        let dot = Pos2::new(left + used.x + glyph, y);
        ui.painter()
            .text_family(dot, "·", font, p.text_secondary, None, mono);
        source_link(ui, ctx.assets, view.keyboard, scope, rect, &source, &label);
    }
    ui.end_scope();
}

/// A command that begins with what is typed.
struct Suggestion {
    name: &'static str,
    /// Its other names, as `or ec`.
    short: String,
    aliases: &'static [&'static str],
    help: &'static str,
    /// Only one of these begins like that.
    is_by_short: bool,
}

impl Suggestion {
    fn is_called(&self, name: &str) -> bool {
        let mut names = self.aliases.iter().chain([&self.name]);
        names.any(|it| it.eq_ignore_ascii_case(name))
    }
}

#[derive(Default)]
struct Completion {
    prefix: String,
    index: usize,
    dismissed: bool,
    open: bool,
    /// See [`SuggestionLook::is_low`].
    is_low: bool,
}

impl Completion {
    fn matches(
        &mut self,
        commands: &ConsoleCommandSystem,
        input: &str,
        focused: bool,
    ) -> Vec<Suggestion> {
        if input != self.prefix {
            input.clone_into(&mut self.prefix);
            self.index = 0;
            self.dismissed = false;
        }
        if !focused
            || self.dismissed
            || self.prefix.is_empty()
            || self.prefix.contains(char::is_whitespace)
        {
            return vec![];
        }
        let prefix = self.prefix.to_lowercase();
        let mut found: Vec<_> = (commands.registry.all_commands())
            .filter_map(|command| {
                let meta = command.meta();
                let has_name = meta.name.starts_with(&prefix);
                let has_short = meta.aliases.iter().any(|it| it.starts_with(&prefix));
                (has_name || has_short).then(|| Suggestion {
                    name: meta.name,
                    short: match meta.aliases {
                        [] => String::new(),
                        all => format!("or {}", all.join(", ")),
                    },
                    aliases: meta.aliases,
                    help: meta.description,
                    is_by_short: !has_name,
                })
            })
            .collect();
        // What begins like that comes before what is only short for something else.
        found.sort_by_key(|it| (it.is_by_short, it.name));
        found
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        matches: &[Suggestion],
        shown: usize,
        look: SuggestionLook,
    ) -> Option<String> {
        self.open = shown > 0;
        if !self.open {
            return None;
        }
        let style = ui.style();
        let p = style.palette;
        let font = style.fonts.body;
        let len = matches.len();
        if ui.ctx().input.key_pressed(Key::ArrowDown) {
            self.index = (self.index + 1) % len;
        }
        if ui.ctx().input.key_pressed(Key::ArrowUp) {
            self.index = (self.index + len - 1) % len;
        }
        self.index = self.index.min(len - 1);
        let start = (self.index + 1).saturating_sub(shown);
        let mut chosen = None;
        for (i, it) in matches.iter().enumerate().skip(start).take(shown) {
            let rect = ui.allocate(Vec2::new(ui.available_size().x, look.row()));
            ui.name_next(&format!("complete {}", it.name));
            let hit = ui.interact(Id::new("log suggestion").with(it.name), rect);
            if hit.hovered && ui.ctx().input.pointer_pressed {
                chosen = Some(i);
            }
            let mut painter = ui.painter();
            if i == self.index {
                painter.selected_row(rect, style.rounding.small, &style);
            } else if hit.hovered {
                painter.hovered_row(rect, style.rounding.small, &style);
            }
            let at = rect.min + Vec2::new(SuggestionLook::PAD, (look.row() - 16.0) * 0.5);
            let mono = FontFamily::Mono;
            painter.text_family(at, it.name, font, p.text, None, mono);
            let end = rect.max.x - SuggestionLook::PAD;
            let short = painter.measure_text(&it.short, font, None).x;
            let short_at = Pos2::new(end - short, at.y);
            painter.text(short_at, &it.short, font, p.text_secondary, None);
            let help_at = Pos2::new(rect.min.x + look.help, at.y);
            let room = (end - look.short - help_at.x).max(0.0);
            let summary = painter.elide(it.help, font, room, Elide::End);
            painter.text(help_at, &summary, font, p.text_secondary, None);
            if hit.hovered && summary != it.help {
                ui.tooltip_for(rect, it.help);
            }
        }
        if !look.is_low {
            let strip = ui.allocate(Vec2::new(ui.available_size().x, HintStrip::HEIGHT));
            HintStrip::new(&SUGGESTION_KEYS).show_in(ui, strip);
        }
        let tab = ui
            .ctx_mut()
            .input
            .consume_shortcut(Shortcut::new(Modifiers::empty(), Key::Tab));
        let enter = ui.ctx().input.key_pressed(Key::Enter)
            && !matches.iter().any(|it| it.is_called(&self.prefix));
        if tab || enter {
            chosen = Some(self.index);
        }
        chosen.map(|i| matches[i].name.to_string())
    }
}

/// The command line, in a row that is `height` high.
fn command(
    ui: &mut Ui,
    ctx: ConsolePanelCtx,
    view: &mut LogView,
    id: Id,
    picked: Option<String>,
    height: f32,
) {
    let newest = newest_button(ui, view.below.unwrap_or(0));
    let is_below = view.below.is_some();
    let (out, jumps) = ui.row(height, |ui| {
        let newest_w = newest.desired_size(ui).x;
        let room = ui.available_size().x - if is_below { newest_w + 4.0 } else { 0.0 };
        ui.set_spacing(4.0);
        ui.name_next("command");
        let out = TextEdit::new(ctx.input)
            .mono()
            .id(id)
            .width(room)
            .hint("Type a command")
            .keep_focus_on_submit(true)
            .show_full(ui);
        if out.focused {
            let hints = [
                ("Enter", "Run"),
                ("\u{2191}/\u{2193}", "Earlier commands"),
                ("Tab", "Complete"),
            ];
            // The list of commands says itself what the keys do there, if it has room for that.
            leave_field_hints(
                ui,
                match (view.completion.open, view.completion.is_low) {
                    (false, _) => &hints,
                    (true, true) => &SUGGESTION_KEYS,
                    (true, false) => &[],
                },
            );
        }
        if out.response.hovered && !out.focused {
            let tip = "Command\n↑ and ↓ bring back earlier ones, Tab completes a name";
            ui.tooltip_for(out.response.rect, tip);
        }
        if !is_below {
            return (out, false);
        }
        ui.name_next("latest");
        (out, newest.show(ui).clicked)
    });
    view.jumps = jumps;
    if let Some(name) = picked {
        *ctx.input = format!("{name} ");
        TextEdit::focus_at_end(ui, id);
        return;
    }
    if view.completion.open {
        if out.cancelled {
            view.completion.dismissed = true;
            TextEdit::focus_at_end(ui, id);
            return;
        }
        if out.nav_up || out.nav_down {
            return;
        }
    }
    if out.submitted {
        let cmd = std::mem::take(ctx.input);
        if !cmd.is_empty() {
            let mut echo = LogMessage::info(format!("> {cmd}"));
            echo.origin = Origin::Command;
            ctx.messages.push(echo);
            let mut cmd_ctx = CommandContext::new(ctx.scene, ctx.show_stat_fps);
            let output = ctx.command_system.execute(&cmd, &mut cmd_ctx);
            if output.len() == 1 && output[0].text == "__CLEAR__" {
                view.clear(ctx.messages);
            } else {
                ctx.messages.extend(output.into_iter().map(|mut msg| {
                    msg.origin = Origin::Answer;
                    msg
                }));
            }
        }
    }
    if out.nav_up {
        let prev = ctx
            .command_system
            .history
            .previous(ctx.input)
            .map(str::to_string);
        if let Some(p) = prev {
            *ctx.input = p;
        }
    }
    if out.nav_down {
        let next = ctx
            .command_system
            .history
            .navigate_next()
            .map(str::to_string);
        if let Some(n) = next {
            *ctx.input = n;
        }
    }
    if out.cancelled {
        ctx.input.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_screen::TestScreen;
    use super::*;
    #[test]
    fn names_come_before_short_ones() {
        let commands = ConsoleCommandSystem::new();
        let names = |typed: &str| -> Vec<_> {
            let found = Completion::default().matches(&commands, typed, true);
            found.iter().map(|it| it.name).collect()
        };
        assert_eq!(names("EC"), ["echo", "entity.count"]);
        // Enter runs a short name as it is: it completes nothing.
        let found = Completion::default().matches(&commands, "ec", true);
        assert!(found.iter().any(|it| it.is_called("ec")));
        assert!(!found.iter().any(|it| it.is_called("e")));
    }

    #[test]
    fn copy_says_what_it_copies() {
        assert_eq!(copy_label(1), "Copy Line");
        assert_eq!(copy_label(3), "Copy 3 Lines");
    }

    #[test]
    fn a_narrow_log_begins_with_a_whole_message() {
        assert_eq!(whole_rows(&[38.0, 54.0, 22.0, 38.0], 90.0), 60.0);
        // All fit, and one that is higher than the log.
        assert_eq!(whole_rows(&[38.0, 22.0], 90.0), 90.0);
        assert_eq!(whole_rows(&[22.0, 54.0], 40.0), 40.0);
    }

    #[test]
    fn wrap_handles_long_unicode_tokens_and_blank_lines() {
        let lines = |msg: LogMessage, chars| {
            let lines = Wrapped::new(&msg, chars, 8.0).lines;
            lines.into_iter().map(|(line, _)| line).collect::<Vec<_>>()
        };
        let all = lines(LogMessage::info("one two\n\nééééé"), 4);
        assert_eq!(all, ["one", "two", "", "éééé", "é"]);
        assert_eq!(
            lines(LogMessage::info("one two six"), 7),
            ["one two", "six"]
        );
        let mut command = LogMessage::info("> help me");
        command.origin = Origin::Command;
        assert_eq!(lines(command, 4), ["help", "me"]);
    }

    #[test]
    fn what_explains_a_command_is_under_its_name() {
        let mut answer = LogMessage::info("echo     Print text\nType help");
        let plain = Wrapped::new(&answer, 12, 8.0).lines;
        assert!(plain.iter().all(|(_, is_note)| !is_note));
        answer.origin = Origin::Answer;
        let lines = Wrapped::new(&answer, 12, 8.0).lines;
        let lines: Vec<_> = lines
            .iter()
            .map(|(line, note)| (&line[..], *note))
            .collect();
        let expected = [("echo", false), ("Print text", true), ("Type help", false)];
        assert_eq!(lines, expected);
    }

    #[test]
    fn the_details_of_a_message_leave_rows_in_view() {
        let room = |lines: f32| ROWS_ABOVE * ROW + DETAIL_EDGE + lines * LINE;
        let height = |lines: usize| DETAIL_EDGE + lines as f32 * LINE;
        assert_eq!(detail_height(3, room(20.0)), height(3));
        assert_eq!(detail_height(30, room(20.0)), height(DETAIL_LINES));
        // A low dock has fewer of them, and they scroll.
        assert_eq!(detail_height(5, room(2.0)), height(2));
        assert_eq!(detail_height(5, room(0.0)), height(1));
        assert_eq!(detail_height(5, 40.0), 0.0);
    }

    #[test]
    fn a_narrow_log_says_when_and_where_in_one_line_or_two() {
        assert_eq!(about_lines(None, 10), 1);
        assert_eq!(about_lines(Some("a.scene"), 18), 1);
        assert_eq!(about_lines(Some("a.scene"), 17), 2);
    }

    #[test]
    fn the_list_of_commands_is_as_wide_as_its_words() {
        let look = SuggestionLook::fit(80.0, 150.0, 24.0);
        assert_eq!((look.width, look.help, look.short), (320.0, 104.0, 40.0));
        assert_eq!(SuggestionLook::fit(80.0, 300.0, 0.0).width, 422.0);
        assert_eq!(SuggestionLook::fit(80.0, 900.0, 24.0).width, 560.0);
    }

    #[test]
    fn the_list_of_commands_has_the_rows_that_fit() {
        let look = SuggestionLook::fit(80.0, 160.0, 24.0);
        assert_eq!(suggestions_in(900.0, look, 20, MOST_SUGGESTIONS), 6);
        assert_eq!(suggestions_in(900.0, look, 20, LOW_SUGGESTIONS), 5);
        assert_eq!(suggestions_in(900.0, look, 2, MOST_SUGGESTIONS), 2);
        assert_eq!(suggestions_in(40.0, look, 20, MOST_SUGGESTIONS), 2);
        let low = SuggestionLook {
            is_low: true,
            ..look
        };
        assert_eq!(low.height(2), 54.0);
        assert_eq!(suggestions_in(54.0, low, 20, LOW_SUGGESTIONS), 2);
        assert_eq!(suggestions_in(76.0, low, 20, LOW_SUGGESTIONS), 3);
    }

    #[test]
    fn the_way_to_the_newest_counts_the_errors_below() {
        let mut log = ConsoleLog::new();
        log.push(LogMessage::error("a"));
        log.push(LogMessage::info("one\ntwo\nthree"));
        log.push(LogMessage::error("b"));
        let mut index = LogIndex::default();
        index.update(&log, &LogFilter::default(), "");
        assert_eq!(index.runs[1].lines, 3);
        assert_eq!(errors_after(&index, &log, 0), 2);
        assert_eq!(errors_after(&index, &log, 1), 1);
        assert_eq!(errors_after(&index, &log, 4), 1);
        assert_eq!(errors_after(&index, &log, 5), 0);
    }

    #[test]
    fn a_filter_says_how_many_it_hides() {
        let mut log = ConsoleLog::new();
        log.extend(["a", "a", "b"].map(LogMessage::info));
        log.push(LogMessage::error("c"));
        let mut view = LogView::default();
        view.index.update(&log, &LogFilter::default(), "");
        assert_eq!(view.hidden(&log), 0);
        let errors = LogFilter::only(LogLevel::Error);
        view.index.update(&log, &errors, "");
        assert_eq!(view.hidden(&log), 3);
        view.index.update(&log, &errors, "nothing");
        assert_eq!(view.hidden(&log), 4);
    }

    /// The panel forgets its view when another tab is in front for some frames.
    #[test]
    fn a_cleared_log_comes_back_after_the_tab_was_away() {
        let mut log = ConsoleLog::new();
        log.push(LogMessage::error("lost"));
        LogView::default().clear(&mut log);
        log.push(LogMessage::info("since then"));
        assert!(can_undo(&log));
        LogView::default().restore(&mut log);
        let texts: Vec<_> = log.iter().map(|it| it.text.as_str()).collect();
        assert_eq!(texts, ["lost", "since then"]);
        assert!(!can_undo(&log));
    }

    /// The panel moves between windows that were opened at different times.
    #[test]
    fn a_cleared_log_can_come_back_as_long_in_another_window() {
        let world = hecs::World::new();
        let mut assets = AssetBrowserPanel::new("no such folder".into(), None);
        let mut commands = ConsoleCommandSystem::new();
        let mut log = ConsoleLog::new();
        log.push(LogMessage::error("lost"));
        LogView::default().clear(&mut log);
        for age in [3600.0, 0.0] {
            let Some(mut screen) = TestScreen::new(Vec2::new(700.0, 400.0)) else {
                return;
            };
            screen.time = age;
            let mut draw = |log: &mut ConsoleLog| {
                let rect = Rect::from_min_size(Pos2::ZERO, screen.size);
                screen.frame(vec![], |ui| {
                    let ctx = ConsolePanelCtx {
                        messages: log,
                        filter: &mut LogFilter::default(),
                        command_system: &mut commands,
                        input: &mut String::new(),
                        scene: SceneView::new(&world),
                        show_stat_fps: &mut false,
                        icons: &Icons::new(),
                        assets: &mut assets,
                    };
                    console_panel(ui, rect, ctx);
                });
            };
            draw(&mut log);
            assert!(log.cleared.is_some(), "{age}");
            let mut old = ConsoleLog::new();
            old.cleared = Some((clock::now(), Default::default()));
            draw(&mut old);
            assert!(old.cleared.is_none(), "{age}");
        }
    }

    /// At every width, also where a row with its time begins to have room.
    #[test]
    fn a_message_of_some_lines_is_not_over_the_next_one() {
        let mut log = ConsoleLog::new();
        log.extend(["one\ntwo\nthree", "next"].map(LogMessage::info));
        let world = hecs::World::new();
        let mut assets = AssetBrowserPanel::new("no such folder".into(), None);
        let mut commands = ConsoleCommandSystem::new();
        for width in [460.0, 490.0, 496.0, 499.0, 500.0, 700.0] {
            // With what the panel has at its sides.
            let Some(mut screen) = TestScreen::new(Vec2::new(width + 16.0, 400.0)) else {
                return;
            };
            for _ in 0..3 {
                let rect = Rect::from_min_size(Pos2::ZERO, screen.size);
                screen.frame(vec![], |ui| {
                    let ctx = ConsolePanelCtx {
                        messages: &mut log,
                        filter: &mut LogFilter::default(),
                        command_system: &mut commands,
                        input: &mut String::new(),
                        scene: SceneView::new(&world),
                        show_stat_fps: &mut false,
                        icons: &Icons::new(),
                        assets: &mut assets,
                    };
                    console_panel(ui, rect, ctx);
                });
            }
            let tree = screen.tree();
            let of = |name: &str| tree.find(name).expect(name).rect;
            let (long, next) = (of("message 0"), of("message 1"));
            assert!(long.height() >= 2.0 * LINE + ROW, "{width}: {long:?}");
            assert!(next.min.y >= long.max.y, "{width}: {long:?} {next:?}");
        }
    }

    #[test]
    fn shift_and_control_select_only_shown_runs() {
        let mut view = LogView::default();
        for id in [0, 2, 7, 9] {
            view.index.runs.push_back(LogRun {
                first: id,
                last: id,
                lines: 1,
            });
        }
        view.select(2, Modifiers::empty());
        view.select(9, Modifiers::SHIFT);
        assert_eq!(view.selected, BTreeSet::from([2, 7, 9]));
        view.select(7, Modifiers::CTRL);
        assert_eq!(view.selected, BTreeSet::from([2, 9]));
    }
}
