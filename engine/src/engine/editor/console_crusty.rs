//! Console panel. The log index tracks appended messages and only visible rows are drawn.

use std::collections::{BTreeSet, HashMap};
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
    Button, CountChip, EmptyState, ScrollArea, SearchField, TextEdit, Tooltip,
};

use super::asset_browser::{AssetBrowserEvent, AssetBrowserPanel};
use super::console::{ConsoleLog, LogFilter, LogIndex, LogLevel, LogMessage, LogRun};
use super::console_cmd::{CommandContext, ConsoleCommandSystem};
use super::icons::{own_colors, paint_icon};
use super::widgets::bar_button;

type Icons = HashMap<String, TextureId>;
const ROW: f32 = 22.0;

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
}

impl LogView {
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

fn filters(ui: &mut Ui, ctx: &mut ConsolePanelCtx, short: bool) {
    let (info, warn, err) = ctx.messages.counts();
    for (name, count, level, on) in [
        ("Errors", err, LogLevel::Error, &mut ctx.filter.show_error),
        (
            "Warnings",
            warn,
            LogLevel::Warning,
            &mut ctx.filter.show_warning,
        ),
        ("Info", info, LogLevel::Info, &mut ctx.filter.show_info),
    ] {
        let text = if short {
            if count > 999 {
                format!("{} 999+", &name[..1])
            } else {
                format!("{} {count}", &name[..1])
            }
        } else {
            format!("{name} {count}")
        };
        let color = if count == 0 {
            ui.style().palette.text_secondary
        } else {
            level.color()
        };
        ui.name_next(name);
        let response = CountChip::new(text, color).active(*on).show(ui);
        if response.clicked {
            *on = !*on;
        }
        if response.hovered {
            ui.tooltip_for(
                response.rect,
                &format!("{} {name} ({count})", if *on { "Hide" } else { "Show" }),
            );
        }
    }
}

fn tools(ui: &mut Ui, ctx: &mut ConsolePanelCtx, view: &mut LogView, find: bool) -> bool {
    let size = ui.style().metrics.control_height;
    let room = ui.available_size().x - 2.0 * (size + 4.0);
    let width = room.clamp(60.0, 220.0);
    ui.add_space((room - width).max(0.0));
    let search = SearchField::new(&mut view.query, "Search log")
        .width(width)
        .request_focus(find)
        .show(ui);
    if search.response.hovered {
        ui.tooltip_for(search.response.rect, "Search log (Ctrl+F)");
    }
    ui.name_next("copy");
    let hint = if view.selected.is_empty() {
        "Copy visible messages (Ctrl+C)"
    } else {
        "Copy selection (Ctrl+C)"
    };
    let copy = bar_button(ctx.icons.get("copy"), "")
        .exact_size(Vec2::splat(size))
        .ghost()
        .tooltip(hint)
        .show(ui)
        .clicked;
    ui.name_next("clear");
    if bar_button(ctx.icons.get("delete"), "")
        .exact_size(Vec2::splat(size))
        .ghost()
        .tooltip("Clear log")
        .show(ui)
        .clicked
    {
        ctx.messages.clear();
    }
    copy
}

pub fn console_panel(ui: &mut Ui, tab_rect: Rect, mut ctx: ConsolePanelCtx) {
    let id = Id::new("engine_console_panel");
    let mut view = ui
        .ctx_mut()
        .memory
        .data_remove::<LogView>(id)
        .unwrap_or_default();
    let opts = UiOptions {
        padding: Vec2::new(4.0, 0.0),
        spacing: 0.0,
    };
    ui.run_at(tab_rect, Direction::TopDown, id, opts, |ui| {
        let style = ui.style();
        let height = style.metrics.control_height + 4.0;
        if ui.ctx().input.pointer_pressed {
            view.has_keys = ui.contains_pointer(tab_rect);
        }
        let keys = view.has_keys || (ui.contains_pointer(tab_rect) && !ui.ctx().text_focused());
        let find = keys
            && ui
                .ctx_mut()
                .input
                .consume_shortcut(Shortcut::ctrl(Key::Char('f')));
        let narrow = ui.available_size().x < 555.0;
        let mut copy = ui.row(height, |ui| {
            ui.set_spacing(4.0);
            filters(ui, &mut ctx, ui.available_size().x < 360.0);
            !narrow && tools(ui, &mut ctx, &mut view, find)
        });
        if narrow {
            copy = ui.row(height, |ui| {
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

        let log_h = (ui.available_size().y - height).max(0.0);
        let log_rect = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, log_h));
        ui.painter()
            .rect_filled(log_rect, 0.0, style.palette.window);
        let visible = (log_h / ROW).floor() as usize;
        if view.index.runs.is_empty() {
            let empty = ctx.messages.counts() == (0, 0, 0);
            let state = if empty {
                EmptyState::new("No messages yet").hint("Enter help to list commands")
            } else {
                EmptyState::new("No matching messages").button(Button::new("Clear filters"))
            };
            if state.show(ui, log_rect) {
                *ctx.filter = LogFilter::default();
                view.query.clear();
            }
            ui.add_space(log_h);
        } else {
            let snapped = visible as f32 * ROW;
            ScrollArea::new(snapped)
                .auto_shrink(false)
                .stick_to_bottom(true)
                .inset(0.0)
                .spacing(0.0)
                .show(ui, |ui| {
                    let count = view.index.runs.len();
                    let clip = ui.clip_rect();
                    let offset = clip.min.y - ui.cursor().y;
                    let first =
                        ((offset / ROW).round() as usize).min(count.saturating_sub(visible));
                    ui.allocate(Vec2::new(ui.available_size().x, count as f32 * ROW));
                    for (line, i) in (first..count).take(visible).enumerate() {
                        let rect = Rect::from_min_size(
                            clip.min + Vec2::new(0.0, line as f32 * ROW),
                            Vec2::new(ui.available().width(), ROW),
                        );
                        let run = view.index.runs[i];
                        message_row(ui, rect, &mut ctx, &mut view, run);
                    }
                });
            ui.add_space(log_h - snapped);
        }
        command(ui, ctx);
    });
    ui.ctx_mut().memory.data_insert(id, view);
}

fn message_row(ui: &mut Ui, row: Rect, ctx: &mut ConsolePanelCtx, view: &mut LogView, run: LogRun) {
    let msg = ctx.messages.message(run.first);
    let (text, source) = msg.parts();
    let style = ui.style();
    let p = style.palette;
    let font = style.fonts.body;
    let y = row.center().y;
    let label_y = y - ui.painter().measure_text("Ag", font, None).y * 0.5;
    let mut end = row.max.x - 8.0;
    let count = (run.last > run.first).then(|| format!("×{}", run.last - run.first + 1));
    if let Some(count) = &count {
        end -= ui.painter().measure_text(count, font, None).x + 14.0;
    }
    let link = source.filter(|_| row.width() > 385.0).map(|name| {
        let text = ui
            .text_mut()
            .elide(name, font, (row.width() * 0.33).min(360.0), Elide::Start);
        let width = ui.painter().measure_text(&text, font, None).x;
        let rect = Rect::from_min_max(Pos2::new(end - width, row.min.y), Pos2::new(end, row.max.y));
        end = rect.min.x - 12.0;
        (name, text, rect)
    });
    let id = Id::new("log_row").with(run.first);
    ui.name_next(&format!("message {}", run.first));
    let mut hit = row;
    if link.is_some() {
        hit.max.x = end;
    }
    let resp = ui.interact(id, hit);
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
        ui.painter().rect_filled(row, 0.0, p.hover);
    }
    if msg.level == LogLevel::Error {
        ui.painter().rect_filled(
            Rect::from_min_size(row.min, Vec2::new(3.0, ROW)),
            0.0,
            msg.level.color(),
        );
    }
    let icon = match msg.level {
        LogLevel::Error => "error",
        LogLevel::Warning => "warning",
        LogLevel::Info => "info",
    };
    if let Some(&tex) = ctx.icons.get(icon) {
        paint_icon(
            ui,
            tex,
            Pos2::new(row.min.x + 15.0, y),
            16.0,
            own_colors(false),
        );
    }
    let time = msg.time();
    let mono = style.fonts.mono;
    let at = Pos2::new(
        row.min.x + 30.0,
        y - ui
            .painter()
            .measure_text_family(&time, mono, None, FontFamily::Mono)
            .y
            * 0.5,
    );
    let size = ui
        .painter()
        .text_family(at, &time, mono, p.text_secondary, None, FontFamily::Mono);
    let left = at.x + size.x + 12.0;
    let line = ui.text_mut().elide(
        &text.replace('\n', "  "),
        font,
        (end - left).max(0.0),
        Elide::End,
    );
    ui.painter()
        .text(Pos2::new(left, label_y), &line, font, p.text, None);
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
        let path = source.split_once(" on ").map_or(source, |(path, _)| path);
        let asset = ctx.assets.registry.get_by_path(Path::new(path));
        let mut color = p.text_secondary;
        if let Some(asset) = asset {
            let link_id = id.with("source");
            ui.name_next("source");
            let link = ui.interact(link_id, rect);
            ui.record(link_id, WidgetKind::Button, source, rect);
            if link.clicked {
                ctx.assets
                    .events
                    .push(AssetBrowserEvent::AssetOpened { id: asset.id });
            }
            if link.hovered {
                color = p.text;
                ui.tooltip_for(rect, &format!("Open {path}"));
            }
        } else {
            ui.tooltip_for(rect, source);
        }
        ui.painter()
            .text(Pos2::new(rect.min.x, label_y), &label, font, color, None);
    }
    if resp.hovered {
        Tooltip::new(&msg.text)
            .meta(format!("{} · {time} UTC", msg.level.prefix()))
            .outside(row)
            .show_for(ui, row);
    }
    ui.context_menu_for(id, hit, |ui| {
        if ui.menu_item_shortcut("Copy", "Ctrl+C", true) {
            view.copy(ctx.messages);
        }
    });
    ui.end_scope();
}

fn command(ui: &mut Ui, ctx: ConsolePanelCtx) {
    let style = ui.style();
    let height = style.metrics.control_height;
    let out = ui.row(height + 4.0, |ui| {
        ui.set_spacing(4.0);
        let room = ui.available_size().x;
        let width = if ctx.input.is_empty() {
            room.min(660.0)
        } else {
            (room - 108.0).clamp(110.0, 660.0)
        };
        ui.name_next("command");
        let out = TextEdit::new(ctx.input)
            .icon(ctx.icons.get("caret-right").copied())
            .width(width)
            .hint("Command (↑ history, Tab completes)")
            .keep_focus_on_submit(true)
            .fill(style.palette.input)
            .show_full(ui);
        if !ctx.input.is_empty() && !ctx.input.contains(char::is_whitespace) {
            let prefix = ctx.input.to_lowercase();
            let mut matches = ctx.command_system.command_names();
            // An exact alias such as "ec" must not hide the longer "echo".
            matches.sort_by_key(|name| *name == prefix);
            for (i, name) in matches
                .into_iter()
                .filter(|n| n.starts_with(&prefix))
                .take(5)
                .enumerate()
            {
                let completion = Button::new(name).ghost().takes_focus(false);
                let fits = completion.desired_size(ui).x <= ui.available_size().x;
                let tab = out.focused
                    && ui
                        .ctx_mut()
                        .input
                        .consume_shortcut(Shortcut::new(Modifiers::empty(), Key::Tab));
                if tab || (fits && completion.show(ui).clicked) {
                    *ctx.input = format!("{name} ");
                    TextEdit::focus_at_end(ui, out.response.id);
                    break;
                }
                if !fits {
                    if i == 0 && out.focused {
                        Tooltip::new(name)
                            .outside(out.response.rect)
                            .meta("Tab to complete")
                            .show_now(ui);
                    }
                    break;
                }
            }
        }
        out
    });
    if out.submitted {
        let cmd = std::mem::take(ctx.input);
        if !cmd.is_empty() {
            ctx.messages.push(LogMessage::info(format!("> {cmd}")));
            let mut cmd_ctx = CommandContext::new(ctx.scene, ctx.show_stat_fps);
            let output = ctx.command_system.execute(&cmd, &mut cmd_ctx);
            if output.len() == 1 && output[0].text == "__CLEAR__" {
                ctx.messages.clear();
            } else {
                ctx.messages.extend(output);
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
