//! Console panel. The log index tracks appended messages and only visible rows are drawn.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::Path;

use crate::engine::ecs::SceneView;
use crusty_gui::context::{Direction, Ui, UiOptions};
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
use super::icons::{own_colors, paint_icon};
use super::widgets::bar_button;

type Icons = HashMap<String, TextureId>;
const ROW: f32 = 22.0;
const SUGGESTION_H: f32 = 24.0;
/// A line of a message that has several.
const LINE: f32 = 16.0;
/// The rows of the log that stay in view above the details of one.
const ROWS_ABOVE: f32 = 4.0;
/// Under this width a row has no time and no source, and the message up to three lines.
const COMPACT: f32 = 480.0;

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
    cleared: Option<(f64, VecDeque<LogMessage>)>,
    completion: Completion,
    below: bool,
    wrapped: HashMap<u64, Wrapped>,
    /// The message whose details were shown in the last frame.
    detailed: Option<u64>,
}

impl LogView {
    fn clear(&mut self, log: &mut ConsoleLog, time: f64) {
        if log.iter().next().is_some() {
            self.cleared = Some((time + 10.0, log.take_messages()));
            self.selected.clear();
            self.anchor = None;
            self.wrapped.clear();
        }
    }

    fn restore(&mut self, log: &mut ConsoleLog) {
        if let Some((_, saved)) = self.cleared.take() {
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

    fn copy(&self, log: &ConsoleLog) {
        let mut lines = Vec::new();
        for run in &self.index.runs {
            if self.selected.is_empty() || self.selected.contains(&run.first) {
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

fn filters(ui: &mut Ui, ctx: &mut ConsolePanelCtx, view: &LogView) {
    let (info, warn, err) = ctx.messages.counts();
    let style = ui.style();
    let font = style.fonts.body;
    let limit = (ui.available_size().x - 8.0) / 3.0;
    for (name, stem, label, count, on) in [
        ("Errors", "error", "Error", err, &mut ctx.filter.show_error),
        (
            "Warnings",
            "warning",
            "Warn",
            warn,
            &mut ctx.filter.show_warning,
        ),
        ("Info", "info", "Info", info, &mut ctx.filter.show_info),
    ] {
        let lit = *on && count > 0;
        let count = group_digits(count as u64);
        let cw = ui
            .painter()
            .measure_text_family(&count, font, None, FontFamily::Mono)
            .x;
        let lw = ui.painter().measure_text(label, font, None).x + 6.0;
        let lw = if lw + cw + 32.0 > limit { 0.0 } else { lw };
        let width = (lw + cw + 32.0).min(limit).max(24.0);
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
                .rect_filled(row, style.rounding.small, p.selection_fill);
        } else {
            if r.hovered {
                ui.painter().hovered_row(row, style.rounding.small, &style);
            }
            ui.painter().selection_line(row, &style);
        }
        if focus && view.keyboard {
            ui.painter().focus_ring(row, style.rounding.small, &style);
        }
        if let Some(&icon) = ctx.icons.get(stem) {
            paint_icon(
                ui,
                icon,
                Pos2::new(x + 7.0, row.center().y),
                14.0,
                own_colors(!lit),
            );
        }
        let ink = if *on { p.text } else { p.text_secondary };
        let at = Pos2::new(x + 20.0, row.center().y - font * 0.625);
        if lw > 0.0 {
            ui.painter().text(at, label, font, ink, None);
        }
        ui.painter().text_family(
            at + Vec2::new(lw, 0.0),
            &count,
            font,
            ink,
            None,
            FontFamily::Mono,
        );
        ui.tooltip_for(
            row,
            &format!(
                "{} {} ({count})",
                if *on { "Hide" } else { "Show" },
                name.to_lowercase()
            ),
        );
    }
}

fn tools(ui: &mut Ui, ctx: &mut ConsolePanelCtx, view: &mut LogView, find: bool) -> (bool, bool) {
    let size = ui.style().metrics.control_height;
    let available = ui.available_size().x;
    if view
        .cleared
        .as_ref()
        .is_some_and(|(until, _)| ui.ctx().time() >= *until)
    {
        view.cleared = None;
    }
    let count = view.selected.len();
    let copy = bar_button(None, "Copy");
    let clear = bar_button(None, "Clear Log");
    let copy_width = copy.desired_size(ui).x;
    let clear_width = clear.desired_size(ui).x;
    // Reserve the jump button even at the bottom, so selection and clear
    // never put a different action under a second click.
    let room = available - copy_width - clear_width - size - 20.0;
    let width = room.clamp(48.0, 260.0);
    ui.add_space((room - width).max(0.0));
    let search = SearchField::new(
        &mut view.query,
        if width < 105.0 { "Find" } else { "Search log" },
    )
    .width(width)
    .request_focus(find)
    .show(ui);
    if search.response.hovered {
        ui.tooltip_for(search.response.rect, "Search log (Ctrl+F)");
    }
    let latest = if view.cleared.is_some() && ctx.messages.iter().next().is_some() {
        ui.name_next("undo clear");
        if bar_button(ctx.icons.get("undo"), "")
            .ghost()
            .exact_size(Vec2::splat(size))
            .tooltip("Undo Clear Log")
            .show(ui)
            .clicked
        {
            view.restore(ctx.messages);
        }
        false
    } else if view.below {
        ui.name_next("latest");
        bar_button(ctx.icons.get("caret-down"), "")
            .exact_size(Vec2::splat(size))
            .ghost()
            .tooltip("Jump to latest message")
            .show(ui)
            .clicked
    } else {
        ui.allocate(Vec2::splat(size));
        false
    };
    ui.name_next("copy");
    let hint = if count == 0 {
        "Copy visible messages (Ctrl+C)".to_owned()
    } else {
        format!(
            "Copy selection (Ctrl+C)\n{} selected",
            group_digits(count as u64)
        )
    };
    let copy = copy
        .exact_size(Vec2::new(copy_width, size))
        .tooltip(hint)
        .blocked(
            view.index
                .runs
                .is_empty()
                .then_some("There are no visible messages to copy"),
        )
        .show(ui)
        .clicked;
    ui.add_space(8.0);
    ui.name_next("clear");
    let empty = ctx.messages.iter().next().is_none();
    if clear
        .exact_size(Vec2::new(clear_width, size))
        .tooltip("Clear log")
        .blocked(empty.then_some("The log is empty"))
        .show(ui)
        .clicked
    {
        view.clear(ctx.messages, ui.ctx().time());
    }
    (copy, latest)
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
        let keys = view.has_keys || (ui.contains_pointer(tab_rect) && !ui.ctx().text_focused());
        let find = keys
            && ui
                .ctx_mut()
                .input
                .consume_shortcut(Shortcut::ctrl(Key::Char('f')));
        let narrow = ui.available_size().x < 645.0;
        let mut actions = ui.row(height, |ui| {
            ui.set_spacing(4.0);
            filters(ui, &mut ctx, &view);
            if narrow {
                (false, false)
            } else {
                tools(ui, &mut ctx, &mut view, find)
            }
        });
        if narrow {
            actions = ui.row(height, |ui| {
                ui.set_spacing(4.0);
                tools(ui, &mut ctx, &mut view, find)
            });
        }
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
        let (copy, latest) = actions;
        if copy
            || (keys
                && !ui.ctx().text_focused()
                && !ui.ctx().text_was_focused()
                && ui
                    .ctx_mut()
                    .input
                    .consume_shortcut(Shortcut::ctrl(Key::Char('c'))))
        {
            view.copy(ctx.messages);
        }

        ui.add_space(4.0);
        let room = (ui.available_size().y - height).max(0.0);
        // One chosen message says all of itself above the command line. No row gets
        // higher for it, so the log does not move under the pointer.
        let chosen = view.selected.first().copied();
        let chosen = chosen.filter(|_| view.selected.len() == 1);
        let detail_h = detail_height(ui.available_size().x, room);
        let chosen = chosen.filter(|_| detail_h > 0.0);
        let is_new = chosen.is_some() && chosen != view.detailed;
        view.detailed = chosen;
        let log_h = room - if chosen.is_some() { detail_h } else { 0.0 };
        let command_id = Id::new("log command");
        let log_rect = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, log_h));
        ui.painter()
            .rect_filled(log_rect, 0.0, style.palette.window);
        view.below = false;
        if view.index.runs.is_empty() {
            let empty = ctx.messages.iter().next().is_none();
            let cleared = view.cleared.as_ref().filter(|_| empty).map(|(_, saved)| {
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
                EmptyState::new("No messages yet").hint("Enter help to list commands")
            } else if view.query.is_empty() {
                EmptyState::new("All messages hidden").button(Button::new("Clear Filters"))
            } else {
                EmptyState::nothing_matches(&view.query)
            };
            if state.show(ui, log_rect) {
                if cleared.is_some() {
                    view.restore(ctx.messages);
                } else if view.query.is_empty() {
                    *ctx.filter = LogFilter::default();
                } else {
                    view.query.clear();
                }
            }
            ui.add_space(log_h);
        } else {
            // Snap the common fixed-height view to complete lines, even in a short dock.
            let fixed = log_rect.width() >= 500.0 && log_h >= ROW;
            let visible = (log_h / ROW).floor() as usize;
            let list_h = if fixed { visible as f32 * ROW } else { log_h };
            let mut list = ScrollArea::new(list_h)
                .auto_shrink(false)
                .stick_to_bottom(true)
                .keep_gutter()
                .inset(0.0)
                .spacing(0.0);
            if latest {
                list = list.reveal(f32::MAX, f32::MAX);
            } else if let (true, true, Some(id)) = (fixed, is_new, chosen) {
                // The details took the place of the last rows: the chosen one stays in view.
                let mut runs = view.index.runs.iter();
                if let Some(at) = runs.position(|run| run.first == id) {
                    list = list.reveal(at as f32 * ROW, (at + 1) as f32 * ROW);
                }
            }
            list.show(ui, |ui| {
                let width = ui.available_size().x;
                if fixed {
                    let count = view.index.runs.len();
                    let clip = ui.clip_rect();
                    let offset = clip.min.y - ui.cursor().y;
                    let first =
                        ((offset / ROW).round() as usize).min(count.saturating_sub(visible));
                    ui.allocate(Vec2::new(width, count as f32 * ROW));
                    for (line, i) in (first..count).take(visible).enumerate() {
                        let rect = Rect::from_min_size(
                            clip.min + Vec2::new(0.0, line as f32 * ROW),
                            Vec2::new(width, ROW),
                        );
                        let run = view.index.runs[i];
                        message_row(ui, rect, &mut ctx, &mut view, run);
                    }
                    view.below = first + visible < count;
                    return;
                }
                let compact = width < COMPACT;
                let glyph = ui
                    .painter()
                    .measure_text_family("0", style.fonts.body, None, FontFamily::Mono)
                    .x
                    .max(1.0);
                if let Some(first) = view.index.runs.front() {
                    view.wrapped.retain(|id, _| *id >= first.first);
                }
                let clip = ui.clip_rect();
                for i in 0..view.index.runs.len() {
                    let run = view.index.runs[i];
                    let mut height = ROW;
                    if compact {
                        let msg = ctx.messages.message(run.first);
                        let (text, _) = msg.parts();
                        let count = if run.last > run.first { 60.0 } else { 0.0 };
                        let chars = ((width - count - 32.0) / glyph).floor().max(1.0) as usize;
                        let wrapped = view.wrapped.entry(run.first).or_default();
                        if wrapped.chars != chars {
                            *wrapped = Wrapped::new(text, chars);
                        }
                        let lines = wrapped.lines.len().min(3);
                        height += lines.saturating_sub(1) as f32 * LINE;
                    }
                    let row = ui.allocate(Vec2::new(width, height));
                    if is_new && chosen == Some(run.first) {
                        ui.scroll_to(row);
                    }
                    if row.max.y > clip.min.y && row.min.y < clip.max.y {
                        message_row(ui, row, &mut ctx, &mut view, run);
                    }
                }
                view.below = ui.cursor().y > clip.max.y + 1.0;
            });
            ui.add_space(log_h - list_h);
        }
        if let Some(id) = chosen {
            let size = Vec2::new(ui.available_size().x, detail_h);
            let area = ui.allocate(size);
            details(ui, area, &mut ctx, &view, id);
        }
        // Suggestions float above the field and never change the log scroll position.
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
        let mut anchor = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, height));
        let shown = matches.len().min(5);
        // Keep the filters visible even when the log is shorter than the suggestions.
        let needed = shown as f32 * SUGGESTION_H + HintStrip::HEIGHT + 10.0;
        if log_h < needed && tab_rect.min.y >= needed {
            anchor.min.y = tab_rect.min.y;
        }
        let mut picked = None;
        Popup::new(popup, anchor, anchor.width().min(520.0)).show(ui, |ui| {
            ui.set_spacing(0.0);
            picked = view.completion.list(ui, &matches, shown);
        });
        if picked.is_some() {
            Popup::close(ui, popup);
        } else if open && !Popup::is_open(ui, popup) && !matches.is_empty() {
            view.completion.dismissed = true;
        }
        view.completion.open = Popup::is_open(ui, popup);
        command(ui, ctx, &mut view, command_id, picked);
    });
    ui.ctx_mut().memory.data_insert(id, view);
}

#[derive(Default)]
struct Wrapped {
    chars: usize,
    lines: Vec<String>,
}

impl Wrapped {
    fn new(text: &str, chars: usize) -> Self {
        let mut lines = Vec::new();
        for mut line in text.split('\n') {
            while let Some((end, _)) = line.char_indices().nth(chars) {
                let split = line[..end]
                    .rfind(char::is_whitespace)
                    .filter(|n| *n > 0)
                    .unwrap_or(end);
                lines.push(line[..split].to_string());
                line = line[split..].trim_start();
            }
            lines.push(line.to_string());
        }
        Self { chars, lines }
    }
}

fn message_row(ui: &mut Ui, row: Rect, ctx: &mut ConsolePanelCtx, view: &mut LogView, run: LogRun) {
    let msg = ctx.messages.message(run.first);
    let (text, source) = msg.parts();
    let style = ui.style();
    let p = style.palette;
    let font = style.fonts.body;
    let y = row.min.y + ROW * 0.5;
    let compact = row.width() < COMPACT;
    let label_y = y - ui.painter().measure_text("Ag", font, None).y * 0.5;
    let mut end = row.max.x - if compact { 6.0 } else { 8.0 };
    let count =
        (run.last > run.first).then(|| format!("×{}", group_digits(run.last - run.first + 1)));
    if let Some(count) = &count {
        end -= ui.painter().measure_text(count, font, None).x + 14.0;
    }
    let time = msg.time();
    let mut left = row.min.x + if compact { 26.0 } else { 30.0 };
    if !compact {
        left += ui
            .painter()
            .measure_text_family(&time, font, None, FontFamily::Mono)
            .x
            + 12.0;
    }
    let message = if msg.origin == Origin::Command {
        text.strip_prefix("> ").unwrap_or(text)
    } else {
        text
    };
    let source_label = source.filter(|_| !compact).map(|name| {
        let label = ui.painter().elide_family(
            name.rsplit(['/', '\\']).next().unwrap_or(name),
            font,
            (row.width() * 0.33).min(160.0),
            Elide::Middle,
            FontFamily::Mono,
        );
        let width = ui
            .painter()
            .measure_text_family(&label, font, None, FontFamily::Mono)
            .x;
        end -= width + 12.0;
        (name, label, width)
    });
    let line = if compact {
        String::new()
    } else {
        ui.painter().elide_family(
            &message.replace('\n', "  "),
            font,
            (end - left).max(0.0),
            Elide::End,
            FontFamily::Mono,
        )
    };
    let link = source_label.map(|(name, label, width)| {
        let msg_w = ui
            .painter()
            .measure_text_family(&line, font, None, FontFamily::Mono)
            .x;
        let rect = Rect::from_min_size(
            Pos2::new(left + msg_w + 12.0, row.min.y),
            Vec2::new(width, ROW),
        );
        (name, label, rect)
    });
    let id = Id::new("log_row").with(run.first);
    ui.name_next(&format!("message {}", run.first));
    let mut hit = row;
    // Keep the entire row selectable except for the source under the pointer.
    if let Some((_, _, rect)) = link
        .as_ref()
        .filter(|(_, _, rect)| ui.contains_pointer(*rect))
    {
        hit.max.x = rect.min.x;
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
    if selected {
        ui.painter().selected_row(row, 0.0, &style);
    } else if resp.hovered {
        ui.painter().hovered_row(row, 0.0, &style);
    }
    if focus && view.keyboard {
        ui.painter().focus_ring(row, style.rounding.small, &style);
    }
    if msg.level == LogLevel::Error && !selected {
        ui.painter().rect_filled(
            Rect::from_min_size(row.min, Vec2::new(3.0, ROW)),
            0.0,
            msg.level.color(),
        );
    }
    let icon = match msg.level {
        LogLevel::Info if msg.origin == Origin::Command => "node-text",
        LogLevel::Error => "error",
        LogLevel::Warning => "warning",
        LogLevel::Info => "info",
    };
    if let Some(&tex) = ctx.icons.get(icon) {
        paint_icon(
            ui,
            tex,
            Pos2::new(row.min.x + if compact { 10.0 } else { 15.0 }, y),
            16.0,
            if msg.origin == Origin::Command {
                p.text_secondary
            } else {
                own_colors(false)
            },
        );
    }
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
    let color = if msg.origin == Origin::Command {
        p.text_secondary
    } else {
        p.text
    };
    if let Some(wrapped) = view.wrapped.get(&run.first).filter(|_| compact) {
        let lines = 3;
        for (i, line) in wrapped.lines.iter().take(lines).enumerate() {
            let at = Pos2::new(left, label_y + i as f32 * LINE);
            let line = if i == 0 && msg.origin == Origin::Command {
                line.strip_prefix("> ").unwrap_or(line)
            } else {
                line
            };
            if i + 1 == lines && wrapped.lines.len() > lines {
                let mut last: String = line.chars().take(wrapped.chars.saturating_sub(1)).collect();
                last.push('…');
                ui.painter()
                    .text_family(at, &last, font, color, None, FontFamily::Mono);
            } else {
                ui.painter()
                    .text_family(at, line, font, color, None, FontFamily::Mono);
            }
        }
    } else {
        ui.painter().text_family(
            Pos2::new(left, label_y),
            &line,
            font,
            color,
            None,
            FontFamily::Mono,
        );
    }
    if let Some(count) = count {
        let width = ui.painter().measure_text(&count, font, None).x;
        let badge = Rect::from_center_size(
            Pos2::new(row.max.x - 13.0 - width * 0.5, y),
            Vec2::new(width + 10.0, 18.0),
        );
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
        let mut tip =
            Tooltip::new(message).meta(format!("{} · {}", msg.utc_time(), msg.level.prefix()));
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
        if ui.menu_item_shortcut("Copy", "Ctrl+C", true) {
            view.copy(ctx.messages);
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
        if link.hovered {
            color = p.text;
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
}

/// How high the details of one message are in a log that is `width` wide and has `room`
/// above the command line. Nothing where fewer than four rows would stay in view: there the
/// tooltip of the row says it.
fn detail_height(width: f32, room: f32) -> f32 {
    let height = if width < COMPACT { 72.0 } else { 56.0 };
    if room - height >= ROWS_ABOVE * ROW {
        height
    } else {
        0.0
    }
}

/// The message with this `id` in whole: its text, and below it when it came, what it is
/// and the file that it is about.
fn details(ui: &mut Ui, area: Rect, ctx: &mut ConsolePanelCtx, view: &LogView, id: u64) {
    let msg = ctx.messages.message(id);
    let (text, source) = msg.parts();
    let (text, source) = (text.to_string(), source.map(str::to_string));
    let command = msg.origin == Origin::Command;
    let level = match msg.level {
        _ if command => "Command",
        LogLevel::Info => "Info",
        LogLevel::Warning => "Warning",
        LogLevel::Error => "Error",
    };
    let icon = match msg.level {
        LogLevel::Info if command => "node-text",
        LogLevel::Error => "error",
        LogLevel::Warning => "warning",
        LogLevel::Info => "info",
    };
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
    let compact = area.width() < COMPACT;
    let left = area.min.x + if compact { 26.0 } else { 30.0 };
    let right = area.max.x - 8.0;
    if let Some(&picture) = ctx.icons.get(icon) {
        let at = Pos2::new(
            area.min.x + if compact { 10.0 } else { 15.0 },
            area.min.y + 6.0 + LINE * 0.5,
        );
        let tint = if command {
            p.text_secondary
        } else {
            own_colors(false)
        };
        paint_icon(ui, picture, at, 16.0, tint);
    }
    // One line is for when and where; the message has the others. In a narrow panel the
    // source has a line of its own, or little of it could be read.
    let own_line = compact && source.is_some();
    let lines = ((area.height() - 8.0) / LINE).floor() as usize - 1 - usize::from(own_line);
    let glyph = ui.painter().measure_text_family("0", font, None, mono).x;
    let chars = ((right - left) / glyph.max(1.0)).floor().max(1.0) as usize;
    let shown = text.strip_prefix("> ").filter(|_| command).unwrap_or(&text);
    let wrapped = Wrapped::new(shown, chars);
    let is_cut = wrapped.lines.len() > lines;
    for (i, line) in wrapped.lines.iter().take(lines).enumerate() {
        let at = Pos2::new(left, area.min.y + 5.0 + i as f32 * LINE);
        let mut line = line.clone();
        if is_cut && i + 1 == lines {
            line = line.chars().take(chars.saturating_sub(1)).collect();
            line.push('…');
        }
        ui.painter()
            .text_family(at, &line, font, p.text, None, mono);
    }
    // Right under the message, also where that is one line.
    let y = area.min.y + 7.0 + wrapped.lines.len().min(lines) as f32 * LINE;
    let mut about = format!("{time}  ·  {level}");
    if times > 1 {
        about.push_str(&format!("  ·  {} times", group_digits(times)));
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
        let (from, y) = match own_line {
            true => (left, y + LINE),
            false => (left + used.x + 3.0 * glyph, y),
        };
        let room = (right - from).max(0.0);
        let label = ui
            .painter()
            .elide_family(&source, font, room, Elide::Middle, mono);
        let width = ui.painter().measure_text_family(&label, font, None, mono).x;
        let rect = Rect::from_min_size(Pos2::new(from, y), Vec2::new(width, LINE));
        if !own_line {
            let dot = Pos2::new(left + used.x + glyph, y);
            ui.painter()
                .text_family(dot, "·", font, p.text_secondary, None, mono);
        }
        source_link(ui, ctx.assets, view.keyboard, scope, rect, &source, &label);
    }
    if is_cut {
        let body = Rect::from_min_max(area.min, Pos2::new(area.max.x, y));
        Tooltip::new(shown).show_for(ui, body);
    }
    ui.end_scope();
}

#[derive(Default)]
struct Completion {
    prefix: String,
    index: usize,
    dismissed: bool,
    open: bool,
}

impl Completion {
    fn matches(
        &mut self,
        commands: &ConsoleCommandSystem,
        input: &str,
        focused: bool,
    ) -> Vec<(String, String)> {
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
        // The registry sorts names, so an exact match precedes longer prefixes.
        commands
            .command_names()
            .into_iter()
            .filter(|name| name.starts_with(&prefix))
            .filter_map(|name| {
                let meta = commands.registry.get(name)?.meta();
                let description = if meta.name == name {
                    meta.description.to_string()
                } else {
                    format!("Short for {}", meta.name)
                };
                Some((name.to_string(), description))
            })
            .collect()
    }

    fn list(&mut self, ui: &mut Ui, matches: &[(String, String)], shown: usize) -> Option<String> {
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
        let x = matches
            .iter()
            .map(|(name, _)| {
                ui.painter()
                    .measure_text_family(name, font, None, FontFamily::Mono)
                    .x
                    + 16.0
            })
            .fold(100.0, f32::max);
        for (i, (name, help)) in matches.iter().enumerate().skip(start).take(shown) {
            let rect = ui.allocate(Vec2::new(ui.available_size().x, SUGGESTION_H));
            ui.name_next(&format!("complete {name}"));
            let hit = ui.interact(Id::new("log suggestion").with(name), rect);
            if hit.hovered && ui.ctx().input.pointer_pressed {
                chosen = Some(i);
            }
            let mut painter = ui.painter();
            if i == self.index {
                painter.selected_row(rect, style.rounding.small, &style);
            } else if hit.hovered {
                painter.hovered_row(rect, style.rounding.small, &style);
            } else {
                painter.rect_filled(rect, 0.0, p.header);
            }
            let at = rect.min + Vec2::new(8.0, 4.0);
            painter.text_family(at, name, font, p.text, None, FontFamily::Mono);
            let summary = painter.elide(help, font, (rect.width() - x - 16.0).max(0.0), Elide::End);
            painter.text(
                at + Vec2::new(x, 0.0),
                &summary,
                font,
                p.text_secondary,
                None,
            );
            if hit.hovered {
                ui.tooltip_for(rect, help);
            }
        }
        let strip = ui.allocate(Vec2::new(ui.available_size().x, HintStrip::HEIGHT));
        HintStrip::new(&[("Tab", "Complete"), ("↑/↓", "Choose"), ("Esc", "Close")])
            .show_in(ui, strip);
        let tab = ui
            .ctx_mut()
            .input
            .consume_shortcut(Shortcut::new(Modifiers::empty(), Key::Tab));
        let enter = ui.ctx().input.key_pressed(Key::Enter)
            && !matches
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(&self.prefix));
        if tab || enter {
            chosen = Some(self.index);
        }
        chosen.map(|i| matches[i].0.clone())
    }
}

fn command(ui: &mut Ui, ctx: ConsolePanelCtx, view: &mut LogView, id: Id, picked: Option<String>) {
    let style = ui.style();
    let height = style.metrics.control_height;
    let out = ui.row(height + 4.0, |ui| {
        ui.name_next("command");
        let out = TextEdit::new(ctx.input)
            .mono()
            .id(id)
            .width(ui.available_size().x)
            .hint("Command")
            .keep_focus_on_submit(true)
            .fill(style.palette.input)
            .show_full(ui);
        if ctx.input.is_empty() && out.response.rect.width() >= 290.0 {
            let hints = HintStrip::new(&[("↑", "History"), ("Tab", "Complete")]);
            let mut strip = out.response.rect;
            strip.max.x -= 8.0;
            strip.min.x = (strip.max.x - hints.width(ui)).max(strip.min.x + 94.0);
            hints.show_in(ui, strip);
        }
        out
    });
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
                view.clear(ctx.messages, ui.ctx().time());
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
    use super::*;
    #[test]
    fn exact_alias_precedes_longer_commands() {
        let commands = ConsoleCommandSystem::new();
        let matches = Completion::default().matches(&commands, "EC", true);
        assert_eq!(matches[0].0, "ec");
        assert_eq!(matches[1].0, "echo");
    }

    #[test]
    fn wrap_handles_long_unicode_tokens_and_blank_lines() {
        let w = Wrapped::new("one two\n\nééééé", 4);
        assert_eq!(w.lines, ["one", "two", "", "éééé", "é"]);
    }

    #[test]
    fn the_details_of_a_message_leave_four_rows_in_view() {
        // A dock of 216 px has no room for them: the tooltip of the row says it.
        assert_eq!(detail_height(1280.0, 130.0), 0.0);
        assert_eq!(detail_height(1280.0, 4.0 * ROW + 56.0), 56.0);
        // A side panel is narrow: the message has three lines.
        assert_eq!(detail_height(269.0, 400.0), 72.0);
        assert_eq!(detail_height(269.0, 150.0), 0.0);
    }

    #[test]
    fn shift_and_control_select_only_shown_runs() {
        let mut view = LogView::default();
        for id in [0, 2, 7, 9] {
            view.index.runs.push_back(LogRun {
                first: id,
                last: id,
            });
        }
        view.select(2, Modifiers::empty());
        view.select(9, Modifiers::SHIFT);
        assert_eq!(view.selected, BTreeSet::from([2, 7, 9]));
        view.select(7, Modifiers::CTRL);
        assert_eq!(view.selected, BTreeSet::from([2, 9]));
    }
}
