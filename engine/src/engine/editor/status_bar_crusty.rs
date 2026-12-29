//! Status bar rendered with crusty-gui (Crusty Design System).
//!
//! 28px strip: panel toggle chips on the left, the errors and warnings behind
//! the Console's, then what runs in the background; on the right, separated by
//! hairlines, the unsaved count with Save beside it, and whether the game runs.

use std::collections::HashMap;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;

use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::response::Response;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Label, Popup};

use super::console::{ConsoleLog, LogFilter, LogLevel};
use super::dock_crusty::{CrustyDockLayout, BOTTOM_PANELS};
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
    pub unsaved: &'a [UnsavedItem],
    pub save: SaveTarget<'a>,
    pub play: PlayView,
    pub icons: &'a HashMap<String, TextureId>,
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
    /// Why it can not be saved now.
    pub blocked: Option<&'a str>,
    /// The shortcut, when it has one.
    pub key: Option<&'a str>,
}

const CHIP_H: f32 = 22.0;
const MONO_SIZE: f32 = 11.0;
/// Unsaved items in the list before it only counts the rest.
const LISTED: usize = 12;
const UNSAVED_MENU_W: f32 = 280.0;
/// The least room the running task needs.
const TASK_MIN_W: f32 = 60.0;

pub fn status_bar_panel(ui: &mut Ui, bar_rect: Rect, ctx: StatusBarCtx) -> MenuAction {
    let mut action = MenuAction::None;
    ui.named("status", |ui| action = status_bar_body(ui, bar_rect, ctx));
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

    // ── panel toggle chips (icon + label, per the mockup)
    for tab in BOTTOM_PANELS {
        let Some((label, icon, own_colors)) = chip_look(&tab) else {
            continue;
        };
        let is_console = tab == EditorTab::Console;
        let chip = Chip {
            tab,
            label,
            icon,
            own_colors,
        };
        x = panel_chip(ui, &mut ctx, x, chip_y, chip);
        if is_console {
            x = message_counts(ui, &mut ctx, x, cy);
        }
    }
    let task_x = x + 12.0;

    // ── right clusters (right-to-left): state · Save · unsaved
    let mut rx = rect.max.x - 10.0;

    let state = state_label(ctx.play);
    let state_col = play_color(ctx.play.mode);
    // As wide as the widest, so that Save does not move.
    let widths = STATE_LABELS.map(|label| mono_width(ui, label));
    rx -= widths.into_iter().fold(0.0, f32::max);
    let at = Pos2::new(rx, cy - MONO_SIZE * 1.25 * 0.5);
    mono_text(ui, at, state, state_col);
    let state_rect = Rect::from_min_max(at, Pos2::new(rect.max.x, cy + MONO_SIZE));
    ui.name_next("state");
    ui.record(
        Id::new("status_state"),
        WidgetKind::Label,
        state,
        state_rect,
    );
    let dot_r = 3.0;
    rx -= 6.0 + dot_r * 2.0;
    ui.painter().rect_filled(
        Rect::from_center_size(Pos2::new(rx + dot_r, cy), Vec2::splat(dot_r * 2.0)),
        dot_r,
        state_col,
    );

    // No FPS/frame-time cluster — perf lives in the Profiler panel (mockup).
    rx = hairline(ui, rx, cy);

    let (left, mut action) = save_button(ui, rx + 4.0, chip_y, &ctx);
    let left = unsaved_button(ui, left - 4.0, chip_y, &ctx, &mut action);

    if let Some(task) = ctx.task {
        task_text(ui, task_x, left - 12.0, cy, task);
    }
    action
}

/// The running task between `left` and `right`.
fn task_text(ui: &mut Ui, left: f32, right: f32, cy: f32, task: &str) {
    if right - left < TASK_MIN_W {
        return;
    }
    let style = ui.style();
    let size = style.fonts.body;
    let text = ui.painter().elide(task, size, right - left, Elide::End);
    let at = Pos2::new(left, cy - size * 1.25 * 0.5);
    let color = style.palette.text_secondary;
    let used = ui.painter().text(at, &text, size, color, None);
    let id = ui.alloc_id("task");
    ui.name_next("task");
    ui.record(id, WidgetKind::Label, task, Rect::from_min_size(at, used));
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
    let text = format!("{count} unsaved");
    let width = mono_width(ui, &text) + 12.0;
    let rect = Rect::from_min_size(Pos2::new(right - width, y), Vec2::new(width, CHIP_H));
    let id = ui.alloc_id("unsaved");
    let popup = id.with("popup");
    let resp = ui.interact(id, rect);
    ui.name_next("unsaved");
    if let Some(node) = ui.record(id, WidgetKind::Button, &text, rect) {
        node.enabled = count > 0;
    }
    if count == 0 {
        // Saved another way while the list was open.
        Popup::close(ui, popup);
    } else if resp.clicked {
        Popup::toggle(ui, popup);
    }
    let is_open = Popup::is_open(ui, popup);
    if count > 0 && (resp.hovered || is_open) {
        ui.painter()
            .rect_filled(rect, style.rounding.small, style.palette.hover);
    }
    let color = match count {
        0 => style.palette.text_secondary,
        _ => ctx.theme.palette.status.warning,
    };
    let at = Pos2::new(rect.min.x + 6.0, rect.center().y - MONO_SIZE * 1.25 * 0.5);
    mono_text(ui, at, &text, color);
    if count > 0 && resp.hovered && !is_open {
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
    let tooltip = match save.blocked {
        Some(reason) => format!("Save {}: {reason}", save.name),
        None => match save.key {
            Some(key) => format!("Save {} ({key})", save.name),
            None => format!("Save {}", save.name),
        },
    };
    let icon = if save.unsaved { "save-changes" } else { "save" };
    let button = bar_button(ctx.icons.get(icon), "Save")
        .ghost()
        .enabled(save.blocked.is_none())
        .tooltip(tooltip);
    let width = button.desired_size(ui).x;
    let rect = Rect::from_min_size(Pos2::new(right - width, y), Vec2::new(width, CHIP_H));
    ui.name_next("save");
    let action = match button.at(rect).show(ui).clicked {
        true => MenuAction::Save,
        false => MenuAction::None,
    };
    (rect.min.x, action)
}

/// Label and icon of a bottom panel's chip. The flag says whether the icon has
/// colours of its own (`docs/editor-ui-style.md` ▸ Drawing an icon in a panel);
/// the others take the text colour.
fn chip_look(tab: &EditorTab) -> Option<(&'static str, &'static str, bool)> {
    match tab {
        EditorTab::AssetBrowser => Some(("Assets", "grid-view", false)),
        EditorTab::Console => Some(("Console", "list-view", false)),
        EditorTab::Profiler => Some(("Profiler", "profiler", true)),
        _ => None,
    }
}

/// What one panel toggle chip shows.
struct Chip<'a> {
    tab: EditorTab,
    label: &'a str,
    icon: &'a str,
    /// The icon is drawn in colours of its own, not the text colour.
    own_colors: bool,
}

/// One toggle chip; returns the next cursor x.
fn panel_chip(ui: &mut Ui, ctx: &mut StatusBarCtx, x: f32, y: f32, spec: Chip) -> f32 {
    let Chip {
        tab,
        label,
        icon,
        own_colors,
    } = spec;
    let style = ui.style();
    let font = style.fonts.body;
    let icon_tex = ctx.icons.get(icon).copied();
    let icon_w = if icon_tex.is_some() { 21.0 } else { 0.0 };
    let label_w = ui.text_mut().measure(label, font, None).x;

    let chip = Rect::from_min_size(Pos2::new(x, y), Vec2::new(icon_w + label_w + 18.0, CHIP_H));
    let id = ui.alloc_id(("status_chip", label));
    let resp = ui.interact(id, chip);

    // Lit for the panel that can be seen: all three are open most of the time.
    let is_showing = ctx.dock_state.is_tab_showing(&tab);
    if let Some(node) = ui.record(id, WidgetKind::Button, label, chip) {
        node.checked = Some(is_showing);
    }
    // No accent: the panel's own tab, just above, has the line.
    let fill = match (is_showing, resp.hovered) {
        (true, _) => Some(style.palette.selection_fill),
        (false, true) => Some(style.palette.hover),
        (false, false) => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(chip, style.rounding.small, fill);
    }
    let text_col = if is_showing {
        style.palette.text
    } else {
        style.palette.text_secondary
    };
    if let Some(tex) = icon_tex {
        let center = Pos2::new(chip.min.x + 9.0 + 8.0, chip.center().y);
        let tint = if own_colors {
            super::icons::own_colors(false)
        } else {
            text_col
        };
        super::icons::paint_icon(ui, tex, center, 16.0, tint);
    }
    ui.painter().text(
        Pos2::new(
            chip.min.x + 9.0 + icon_w,
            chip.center().y - font * 1.25 * 0.5,
        ),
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

    chip.max.x + 4.0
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

fn mono_width(ui: &mut Ui, s: &str) -> f32 {
    ui.painter()
        .measure_text_family(s, MONO_SIZE, None, FontFamily::Mono)
        .x
}

/// Everything `state_label` can say, to leave room for the widest.
const STATE_LABELS: [&str; 4] = ["Ready", "Playing", "Ejected", "Paused"];

fn state_label(play: PlayView) -> &'static str {
    let [ready, playing, ejected, paused] = STATE_LABELS;
    match (play.mode, play.ejected) {
        (PlayMode::Edit, _) => ready,
        (PlayMode::Playing, false) => playing,
        (PlayMode::Playing, true) => ejected,
        (PlayMode::Paused, _) => paused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bottom_panel_has_a_chip() {
        for tab in BOTTOM_PANELS {
            assert!(chip_look(&tab).is_some(), "{tab:?}");
        }
    }
}
