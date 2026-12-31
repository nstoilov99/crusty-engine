//! Profiler panel rendered with crusty-gui.
//!
//! Toolbar, frame history and flamegraph follow the reference design; Table
//! and Budget views are redesigned (user-approved deviation). Settings /
//! Info / Tracy popups are real floating windows.

use super::dialogs_crusty::dialog_window;
use super::hints::leave_hints;
use super::widgets::{bar_button, segmented_control, segmented_width};
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::paint::{PaintCmd, Painter};
use crusty_gui::style::Style;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::widgets::{
    group_digits, paint_chevron, show_tooltip_for, Button, ButtonBar, ChevronDirection, ComboBox,
    DragValue, EmptyState, FormRow, HintStrip, KeyCaps, Label, Popup, ScrollArea, SearchField,
    SectionTitle, SelectableValue, Tooltip,
};
use std::collections::HashMap;

use super::profiler::data::{
    FrameHistoryMode, FrameStatistics, ProfileFrame, ProfileScope, ProfilerSettings, ProfilerState,
    ProfilerView, ScopeStats, SortColumn, SortDirection,
};
use super::profiler::scope_colors::scope_category;
use super::profiler::{budget, ProfilerPanel};
use super::theme::Palette;

fn scope_budget(name: &str, settings: &ProfilerSettings) -> f64 {
    scope_category(name)
        .1
        .unwrap_or(settings.slow_threshold_ms as f64)
}

/// A time, always with two decimals.
fn duration_text(ms: f64) -> String {
    if ms > 0.0 && ms < 0.005 {
        "<0.01 ms".into()
    } else {
        format!("{ms:.2} ms")
    }
}

/// The colour of a time: the one red of the panel is for what is over its budget.
fn time_color(is_over: bool, else_: Color) -> Color {
    match is_over {
        true => Palette::invariant_status().error,
        false => else_,
    }
}

/// The colour of the time of a call: yellow for one that is slow, though within its budget.
fn call_color(ms: f64, budget: f64, slow: f32, else_: Color) -> Color {
    match ms > f64::from(slow) && ms <= budget {
        true => Palette::invariant_status().warning,
        false => time_color(ms > budget, else_),
    }
}

/// The end of a name with its module, where the whole has no room: `render` of `App::render`.
fn short_name(name: &str, mut fits: impl FnMut(&str) -> bool) -> &str {
    match fits(name) {
        true => name,
        false => name.rsplit("::").next().unwrap_or(name),
    }
}

/// Top-left y so text of `font` px sits vertically centered in `rect`.
fn text_y(rect: Rect, font: f32) -> f32 {
    rect.min.y + (rect.height() - font * 1.25) * 0.5
}

// ── entry point ─────────────────────────────────────────────────────────────

/// Draw the profiler into the dock tab's content rect (physical pixels).
pub fn profiler_panel(
    ui: &mut Ui,
    tab_rect: Rect,
    panel: &mut ProfilerPanel,
    icons: &HashMap<String, TextureId>,
) {
    panel.update();
    // Historical scale factor; kept at 1.0 for the pure-crusty path where
    // `pixels_per_point == 1.0`. Internal code still multiplies by `s` so its
    // pixel constants line up with the historical points-based reference.
    let s = 1.0_f32;
    let rect = tab_rect;
    let opts = UiOptions {
        padding: Vec2::new(8.0 * s, 0.0),
        spacing: 0.0,
    };
    ui.run_at(
        rect,
        Direction::TopDown,
        Id::new("engine_profiler_panel"),
        opts,
        |ui| {
            if !puffin::are_scopes_on() {
                disabled_screen(ui);
                return;
            }
            let state = &mut panel.state;

            if ui.contains_pointer(rect)
                && ui.ctx().memory.focused_widget.is_none()
                && ui.ctx().input.modifiers.is_empty()
                && ui.ctx().input.key_pressed(Key::Space)
            {
                state.toggle_pause();
            }

            let row = ui.style().metrics.control_height + 4.0;
            if rect.width() < NARROW {
                side_rows(ui, state, icons, rect.height(), row);
            } else {
                rows(ui, state, icons, rect.height(), row);
            }

            if state.frame_history.is_empty() {
                let rect = Rect::from_min_max(ui.cursor(), ui.available().max);
                let mut empty = EmptyState::new("No frames captured");
                if state.is_paused {
                    empty = empty.button(Button::new("Resume Recording"));
                }
                if empty.show(ui, rect) {
                    state.toggle_pause();
                }
            } else {
                match state.current_view {
                    ProfilerView::Flamegraph => flamegraph(ui, s, state),
                    ProfilerView::Table => table_view(ui, s, state),
                    ProfilerView::Budget => budget_view(ui, s, state),
                }
            }
            settings_popup(ui, state);
            info_popup(ui, state);
            tracy_popup(ui, state);
        },
    );
}

/// Under this width the panel is at the side of the window: one row of tools, and the views
/// in a list.
const NARROW: f32 = 620.0;
/// The least height of the history of frames with its caption and the gap below it, and the
/// most it gets.
const HISTORY: (f32, f32) = (52.0, 84.0);
/// Its caption, and what keeps it apart from the ruler of the calls below it.
const HISTORY_CAPTION: f32 = 16.0;
const HISTORY_GAP: f32 = 8.0;

/// How high the history of frames is in a panel that is `height` high and has `rows` of
/// tools. Nothing where the timeline would lose its hints and lanes for it: there the
/// history is in the row of the frame.
fn history_height(height: f32, rows: f32) -> f32 {
    let room = height - rows - MIN_GRAPH_HEIGHT;
    if room >= HISTORY.0 {
        room.min(HISTORY.1)
    } else {
        0.0
    }
}

/// The room of the timeline, for what is done to it from a row above it.
#[derive(Clone, Copy)]
struct Graph {
    /// As wide as the lanes are, with their margin.
    width: f32,
    height: f32,
    /// One lane for each thread.
    compact: bool,
}

impl Graph {
    /// The width in which the calls are drawn.
    fn content(&self) -> f32 {
        let margin = if self.compact { SUMMARY_LABEL } else { 8.0 };
        (self.width - margin).max(1.0)
    }
}

/// The two rows of a panel that is as wide as the window: what is shown, and then the frame
/// that is chosen. Below them the history of frames, where there is room for it.
fn rows(
    ui: &mut Ui,
    state: &mut ProfilerState,
    icons: &HashMap<String, TextureId>,
    height: f32,
    row: f32,
) {
    let width = ui.available_size().x;
    let history = history_height(height, 2.0 * row);
    let below = height - 2.0 * row - history;
    let compact = below < MIN_GRAPH_HEIGHT;
    let beside = !compact && graph_width(width) < width;
    let graph = Graph {
        width: if beside { graph_width(width) } else { width },
        height: below,
        compact,
    };
    ui.row(row, |ui| view_row(ui, state, icons, graph, !beside));
    if state.frame_history.is_empty() {
        return;
    }
    ui.row(row, |ui| frame_row(ui, state, icons, graph, history == 0.0));
    if history > 0.0 {
        own_history(ui, state, history);
    }
}

/// The rows of a panel at the side of the window.
fn side_rows(
    ui: &mut Ui,
    state: &mut ProfilerState,
    icons: &HashMap<String, TextureId>,
    height: f32,
    row: f32,
) {
    toolbar(ui, state, icons);
    if state.frame_history.is_empty() {
        return;
    }
    let width = ui.available_size().x;
    let history = history_height(height, 2.0 * row);
    if history > 0.0 {
        own_history(ui, state, history);
        ui.row(row, |ui| frame_caption(ui, state, icons));
        return;
    }
    // Give up the legend and the call list before losing the time axis.
    let caption = width < 500.0 && height >= 146.0;
    let body = Vec2::new(
        width,
        ui.available_size().y - if caption { 2.0 * row } else { row },
    );
    ui.row(row, |ui| compact_history(ui, state, icons, body));
    if caption {
        ui.row(row, |ui| frame_caption(ui, state, icons));
    }
}

/// The history in a row of its own over the whole width.
fn own_history(ui: &mut Ui, state: &mut ProfilerState, height: f32) {
    let band = ui.allocate(Vec2::new(ui.available_size().x, height));
    let opts = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let id = Id::new("history of frames");
    ui.run_at(band, Direction::TopDown, id, opts, |ui| {
        frame_history(ui, state)
    });
}

fn disabled_screen(ui: &mut Ui) {
    let area = Rect::from_min_max(ui.cursor(), ui.available().max);
    if EmptyState::new("Profiling is disabled")
        .hint("Press F12 to enable profiling")
        .button(Button::new("Enable Profiling"))
        .show(ui, area)
    {
        puffin::set_scopes_on(true);
    }
}

// ── toolbar ─────────────────────────────────────────────────────────────────

/// A key of a bar that is a picture alone.
fn icon_key(icons: &HashMap<String, TextureId>, stem: &str, tip: &str, size: f32) -> Button {
    bar_button(icons.get(stem), "")
        .exact_size(Vec2::splat(size))
        .ghost()
        .tooltip(tip)
}

/// Stops and goes on with the recording. Space does the same.
fn pause_key(ui: &mut Ui, state: &mut ProfilerState, icons: &HashMap<String, TextureId>) {
    let style = ui.style();
    let size = style.metrics.control_height;
    ui.name_next("pause");
    let pause = if state.is_paused {
        icon_key(icons, "caret-right", "Resume Recording (Space)", size)
            .icon_tint(style.palette.text)
    } else {
        icon_key(icons, "pause", "Pause Recording (Space)", size)
    };
    if pause.show(ui).clicked {
        state.toggle_pause();
    }
}

const VIEWS: [ProfilerView; 3] = [
    ProfilerView::Flamegraph,
    ProfilerView::Table,
    ProfilerView::Budget,
];
const VIEW_NAMES: [&str; 3] = ["Flamegraph", "Table", "Budget"];

/// After Clear, until the new recording has filled the room: the way back.
fn undo_clear(ui: &mut Ui, state: &mut ProfilerState, icons: &HashMap<String, TextureId>) {
    let cleared = state.cleared_count();
    if cleared == 0 {
        return;
    }
    let size = ui.style().metrics.control_height;
    ui.name_next("undo clear");
    let notice = format!("Cleared {} frames", group_digits(cleared as u64));
    let undo = if ui.available_size().x >= 420.0 {
        Button::new(format!("{notice}  ·  Undo"))
    } else {
        icon_key(icons, "undo", &format!("Undo Clear\n{notice}"), size)
    };
    if undo.show(ui).clicked {
        state.undo_clear();
    }
}

/// The first row: which view, the search, the list of calls and the settings.
fn view_row(
    ui: &mut Ui,
    state: &mut ProfilerState,
    icons: &HashMap<String, TextureId>,
    graph: Graph,
    has_calls: bool,
) {
    let size = ui.style().metrics.control_height;
    ui.set_spacing(4.0);
    let width = segmented_width(ui, &VIEW_NAMES);
    let rect = ui.allocate(Vec2::new(width, size));
    let current = state.current_view as usize;
    if let Some(i) = segmented_control(ui, "profiler_mode", rect, &VIEW_NAMES, current, true) {
        state.current_view = VIEWS[i];
    }
    ui.add_space(4.0);
    let hint = match state.current_view {
        ProfilerView::Budget => "Search budgets",
        _ => "Search calls",
    };
    let room = ui.available_size().x - size - 4.0;
    SearchField::new(&mut state.filter_text, hint)
        .name("filter")
        .width((room - 120.0).clamp(40.0, 200.0))
        .show(ui);
    undo_clear(ui, state, icons);
    let has_calls = has_calls
        && state.current_view == ProfilerView::Flamegraph
        && !state.frame_history.is_empty();
    if has_calls {
        calls_button(ui, state, graph, Some(size + 4.0));
    } else {
        let room = (ui.available_size().x - size - 4.0).max(0.0);
        ui.add_space(room);
    }
    options(ui, state, icons, graph);
}

/// The settings key at the end of the first row, with all that is needed seldom.
fn options(
    ui: &mut Ui,
    state: &mut ProfilerState,
    icons: &HashMap<String, TextureId>,
    graph: Graph,
) {
    let size = ui.style().metrics.control_height;
    let no_frames = state
        .frame_history
        .is_empty()
        .then_some("No frames captured");
    let no_scopes = state
        .selected_frame()
        .is_none_or(|frame| frame.total_scopes == 0)
        .then_some("Select a frame with recorded calls");
    ui.name_next("options");
    let id = Id::new("profiler_options");
    let gear = icon_key(icons, "settings", "Profiler Settings and Help", size);
    let button = gear.open(Popup::is_open(ui, id)).show(ui);
    if button.clicked {
        Popup::toggle(ui, id);
    }
    Popup::new(id, button.rect, 220.0).show(ui, |ui| {
        ui.menu_group_header("Frame history");
        for (name, mode) in [
            ("Follow Newest Frame", FrameHistoryMode::Live),
            ("Hold Slowest Frame", FrameHistoryMode::Slowest),
        ] {
            if ui.menu_choice(name, state.frame_history_mode == mode) {
                state.frame_history_mode = mode;
                state.is_paused = mode == FrameHistoryMode::Slowest;
                state.frame_history_scroll = 0;
                state.reset_flamegraph_view();
                state.selected_frame_index = if state.is_paused {
                    state
                        .frame_history
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, f)| f.duration_ns)
                        .map(|(i, _)| i)
                } else {
                    state.frame_history.len().checked_sub(1)
                };
            }
        }
        ui.separator();
        if state.current_view == ProfilerView::Flamegraph {
            if ui.menu_item_blocked("Fit Frame", Some("F"), no_scopes) {
                state.reset_flamegraph_view();
            }
            if ui.menu_item_blocked("Zoom In", Some("+"), no_scopes) {
                zoom_center(state, graph.content(), 2.0);
            }
            if ui.menu_item_blocked("Zoom Out", Some("-"), no_scopes) {
                zoom_center(state, graph.content(), 0.5);
            }
            ui.separator();
        }
        ui.name_next("Clear");
        if ui.menu_item_blocked("Clear Recorded Frames", None, no_frames) {
            state.clear();
        }
        ui.separator();
        ui.menu_group_header("Tools");
        if ui.menu_item("Settings…") {
            state.show_settings = true;
        }
        if ui.menu_item("Keys and Help") {
            state.show_info = true;
        }
        let top = ui.cursor();
        if ui.menu_item("Connect Tracy…") {
            state.show_tracy_popup = true;
        }
        ui.tooltip_for(
            Rect::from_min_max(top, Pos2::new(ui.available().max.x, ui.cursor().y)),
            "Send the timings to the Tracy profiler",
        );
    });
}

/// Whether frames are recorded now, before the number of the one that is shown.
fn state_word(state: &ProfilerState) -> &'static str {
    match state.is_paused {
        true => "Paused",
        false => "Recording",
    }
}

/// One piece of a line of words in a row of tools. Gives back where it is.
fn words(ui: &mut Ui, text: &str, color: Color) -> Rect {
    let style = ui.style();
    let font = style.fonts.body;
    let width = ui.painter().measure_text(text, font, None).x;
    let rect = ui.allocate(Vec2::new(width, style.metrics.control_height));
    let at = Pos2::new(rect.min.x, text_y(rect, font));
    ui.painter().text(at, text, font, color, None);
    rect
}

/// How the frame stands against the budget, and whether that is too slow.
fn against_budget(ms: f64, limit: f64) -> (String, bool) {
    if ms > limit {
        (
            format!("{} over the budget", duration_text(ms - limit)),
            true,
        )
    } else {
        ("Within the budget".to_string(), false)
    }
}

/// The second row, about the frame that is chosen: stop and step, its number and time
/// against the budget. Where the panel is too low for the history of frames, that has the
/// rest of the row.
fn frame_row(
    ui: &mut Ui,
    state: &mut ProfilerState,
    icons: &HashMap<String, TextureId>,
    graph: Graph,
    has_history: bool,
) {
    let style = ui.style();
    let size = style.metrics.control_height;
    ui.set_spacing(4.0);
    pause_key(ui, state, icons);
    let Some(index) = state.selected_frame_index else {
        return;
    };
    frame_steps(ui, state, icons, index);
    let stats = state.frame_statistics();
    let Some(frame) = state.selected_frame().cloned() else {
        return;
    };
    ui.add_space(4.0);
    let ms = frame.duration_ms();
    let limit = f64::from(state.settings.slow_threshold_ms);
    let (pace, is_slow) = against_budget(ms, limit);
    let secondary = style.palette.text_secondary;
    let number = format!("Frame {}", group_digits(frame.frame_number));
    ui.set_spacing(0.0);
    let first = words(ui, state_word(state), secondary);
    words(ui, "  ·  ", secondary);
    words(ui, &number, secondary);
    words(ui, "  ·  ", secondary);
    words(ui, &duration_text(ms), style.palette.text);
    words(ui, "  ·  ", secondary);
    let last = words(ui, &pace, time_color(is_slow, secondary));
    ui.set_spacing(4.0);
    let about = Rect::from_min_max(first.min, last.max);
    if ui.contains_pointer(about) {
        let info = frame_info(&frame, &stats, &state.settings);
        ui.tooltip_for(about, &info);
    }

    // Zoomed to a call, the way to it and back is here: a row of its own would push the lanes
    // of a thread out of view.
    if state.current_view == ProfilerView::Flamegraph && !state.breadcrumb_path.is_empty() {
        ui.add_space(12.0);
        breadcrumb(ui, state, graph.content(), 420.0);
    }

    let room = ui.available_size().x;
    if has_history && room >= 168.0 {
        ui.add_space(8.0);
        let rect = ui.allocate(Vec2::new(room - 8.0, size));
        let opts = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let id = Id::new("compact history");
        ui.run_at(rect, Direction::TopDown, id, opts, |ui| {
            frame_history(ui, state)
        });
    }
}

/// The calls that the timeline is zoomed to, from the frame on. A click goes back there.
/// `most`: how much of its row it takes.
fn breadcrumb(ui: &mut Ui, state: &mut ProfilerState, content: f32, most: f32) {
    let style = ui.style();
    let font = style.fonts.body;
    let mut go = None;
    ui.set_spacing(2.0);
    let end = ui.cursor().x + most.min(ui.available_size().x);
    ui.name_next("Frame");
    let back = Button::new("Whole Frame").tooltip("Whole Frame (F)");
    let is_back = back.show(ui).clicked;
    for (i, item) in state.breadcrumb_path.iter().enumerate() {
        let room = (end - ui.cursor().x - 32.0).min(180.0);
        if room < 40.0 {
            break;
        }
        let step = ui.allocate(Vec2::new(12.0, style.metrics.control_height));
        paint_chevron(
            ui.painter().paint_mut(),
            step.center(),
            3.5,
            1.5,
            ChevronDirection::Right,
            style.palette.text_secondary,
        );
        let mut painter = ui.painter();
        let name = short_name(&item.name, |it| {
            painter.measure_text(it, font, None).x <= room
        });
        let name = painter.elide(name, font, room, Elide::End);
        ui.name_next(&format!("scope {i}"));
        let button = Button::new(name).ghost();
        let button = button.tooltip(format!(
            "{}\n{}",
            item.name,
            duration_text(item.duration_ms)
        ));
        if button.show(ui).clicked {
            go = Some(i);
        }
    }
    if is_back {
        state.reset_flamegraph_view();
    } else if let Some(i) = go {
        state.navigate_to_breadcrumb(i, content);
    }
}

/// The one row of tools of a panel at the side of the window.
fn toolbar(ui: &mut Ui, state: &mut ProfilerState, icons: &HashMap<String, TextureId>) {
    let style = ui.style();
    let size = style.metrics.control_height;
    let width = ui.available_size().x;
    let narrow = width < 440.0;
    let height = ui.available_size().y;
    let body = Vec2::new(width, height - size - 4.0);
    let graph = Graph {
        width,
        height: body.y,
        compact: body.y < MIN_GRAPH_HEIGHT,
    };
    ui.row(size + 4.0, |ui| {
        ui.set_spacing(4.0);
        pause_key(ui, state, icons);
        undo_clear(ui, state, icons);
        let current = state.current_view as usize;
        if narrow {
            ui.name_next("view");
            let label = ui
                .painter()
                .measure_text(VIEW_NAMES[0], style.fonts.body, None)
                .x;
            ComboBox::new("profiler_view")
                .width(label + ComboBox::chrome_width(&style, size))
                .selected_text(VIEW_NAMES[current])
                .show_ui(ui, |ui| {
                    for (name, view) in VIEW_NAMES.into_iter().zip(VIEWS) {
                        SelectableValue::new(&mut state.current_view, view, name).show(ui);
                    }
                });
        } else {
            let width = segmented_width(ui, &VIEW_NAMES);
            let rect = ui.allocate(Vec2::new(width, size));
            let names = &VIEW_NAMES;
            if let Some(i) = segmented_control(ui, "profiler_mode", rect, names, current, true) {
                state.current_view = VIEWS[i];
            }
        }
        let room = ui.available_size().x - size - 4.0;
        let hint = if room < 124.0 {
            "Find"
        } else if state.current_view == ProfilerView::Budget {
            "Search budgets"
        } else {
            "Search calls"
        };
        let find = Id::new("profiler search");
        if narrow {
            ui.name_next("show search");
            let search = icon_key(icons, "search", "Search the profiler", size);
            let r = search
                .open(Popup::is_open(ui, find))
                .toggled(!state.filter_text.is_empty())
                .show(ui);
            if r.clicked {
                Popup::toggle(ui, find);
            }
            Popup::new(find, r.rect, 240.0).show(ui, |ui| {
                SearchField::new(&mut state.filter_text, "Search profiler")
                    .name("filter")
                    .width(224.0)
                    .request_focus(r.clicked)
                    .show(ui);
            });
        } else {
            SearchField::new(&mut state.filter_text, hint)
                .name("filter")
                .width(room.clamp(40.0, 200.0))
                .show(ui);
        }
        let room = (ui.available_size().x - size - 4.0).max(0.0);
        ui.add_space(room + 4.0);
        options(ui, state, icons, graph);
    })
}

// Room for the ruler and a stack of calls.
const MIN_GRAPH_HEIGHT: f32 = 166.0;
const SUMMARY_LABEL: f32 = 86.0;
const LANE: f32 = 22.0;

/// The row under the tools of a low panel at the side: the frame, the list of calls and
/// the history, as far as each has room.
fn compact_history(
    ui: &mut Ui,
    state: &mut ProfilerState,
    icons: &HashMap<String, TextureId>,
    body: Vec2,
) {
    let size = ui.style().metrics.control_height;
    ui.set_spacing(4.0);
    if body.x >= 500.0 {
        frame_caption(ui, state, icons);
    }
    if body.y < MIN_GRAPH_HEIGHT && state.current_view == ProfilerView::Flamegraph {
        let graph = Graph {
            width: body.x,
            height: body.y,
            compact: true,
        };
        calls_button(ui, state, graph, None);
    }
    let room = ui.available_size().x.max(0.0);
    let rect = ui.allocate(Vec2::new(room, size));
    ui.run_at(
        rect,
        Direction::TopDown,
        Id::new("compact history"),
        UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        },
        |ui| frame_history(ui, state),
    );
}

fn frame_info(
    frame: &ProfileFrame,
    stats: &FrameStatistics,
    settings: &ProfilerSettings,
) -> String {
    let dur = frame.duration_ms();
    let limit = f64::from(settings.slow_threshold_ms);
    format!(
        "Frame {}  ·  {dur:.2} ms ({:.0} FPS)\n\
        {}  ·  Budget {limit:.2} ms\n\
        {} threads, {} calls  ·  {:.1} KB captured\n\
        {} frames  ·  Avg {:.2} ms ({:.0} FPS)\nMin {:.2} ms  ·  Max {:.2} ms",
        group_digits(frame.frame_number),
        1000.0 / dur,
        against_budget(dur, limit).0,
        group_digits(frame.thread_count() as u64),
        group_digits(frame.total_scopes as u64),
        frame.data_size_bytes as f64 / 1024.0,
        group_digits(stats.frame_count as u64),
        stats.avg_duration_ms,
        stats.avg_fps,
        stats.min_duration_ms,
        stats.max_duration_ms,
    )
}

/// The time at the top of the history: what most frames need, but never so much that the
/// budget is under a quarter of the height. A longer bar is cut there.
fn history_scale(display: &[(usize, f64)], budget: f64) -> f64 {
    let floor = budget * 2.0;
    let mut durations: Vec<_> = display.iter().map(|(_, ms)| *ms).collect();
    if durations.is_empty() {
        return floor;
    }
    let index = (durations.len() - 1) * 95 / 100;
    let (_, high, _) = durations.select_nth_unstable_by(index, f64::total_cmp);
    high.clamp(floor, budget * 4.0)
}

/// How wide one frame of the history is, with its gap: wide enough to be clicked, and not so
/// wide that a few frames look like blocks.
const BAR: (f32, f32) = (5.0, 24.0);

/// How many of `total` frames have room in `width`, and how wide each one is.
fn bars_in(width: f32, total: usize, most: usize) -> (usize, f32) {
    let fit = ((width / BAR.0) as usize).max(1);
    let shown = fit.min(most).min(total).max(1);
    (shown, (width / shown as f32).min(BAR.1))
}

/// The frames as bars, the newest at the right end. In a row of tools the bars alone, else
/// with their caption above them and a gap below them.
fn frame_history(ui: &mut Ui, state: &mut ProfilerState) {
    let style = ui.style();
    if state.frame_history.is_empty() {
        return;
    }
    let palette = style.palette;
    let font = style.fonts.body;
    let room = ui.available_size();
    let short = room.y < HISTORY.0;
    let budget = f64::from(state.settings.slow_threshold_ms);
    let limit = format!("Budget {budget:.2} ms");
    // The budget stands on its line, or above the bars where it would hide most of them.
    let is_narrow = room.x < 420.0;
    if !short {
        let caption = ui.allocate(Vec2::new(room.x, HISTORY_CAPTION));
        let mut p = ui.painter();
        let (size, mono) = (style.fonts.small, FontFamily::Mono);
        let color = palette.text_secondary;
        p.text_family(caption.min, "FRAMES", size, color, None, mono);
        if is_narrow {
            let width = p.measure_text(&limit, size, None).x;
            let at = Pos2::new(caption.max.x - width, caption.min.y);
            p.text(at, &limit, size, color, None);
        }
    }
    let chart_h = match short {
        true => room.y.clamp(16.0, 24.0),
        false => room.y - HISTORY_CAPTION - HISTORY_GAP,
    };
    let chart = ui.allocate(Vec2::new(room.x, chart_h));
    let total = state.frame_history.len();
    let (n, stride) = bars_in(chart.width(), total, state.settings.max_display_bars);
    let overflow = total - n;

    if !state.is_paused {
        state.frame_history_scroll = 0;
    }
    if std::mem::take(&mut state.shows_selected_frame) {
        state.frame_history_scroll = scroll_to_frame(
            state.frame_history_scroll,
            state.selected_frame_index.unwrap_or(total),
            n,
            total,
        );
    }
    state.frame_history_scroll = state.frame_history_scroll.min(overflow);

    // (history index, duration) of the frames on screen, left → right.
    let display: Vec<(usize, f64)> = match state.frame_history_mode {
        FrameHistoryMode::Live => {
            let start = overflow - state.frame_history_scroll;
            (start..start + n)
                .map(|i| (i, state.frame_history[i].duration_ms()))
                .collect()
        }
        FrameHistoryMode::Slowest => {
            let mut all: Vec<(usize, f64)> = state
                .frame_history
                .iter()
                .enumerate()
                .map(|(i, f)| (i, f.duration_ms()))
                .collect();
            all.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            all.truncate(n);
            all
        }
    };

    let stats = state.frame_statistics();
    let max_ms = history_scale(&display, budget);
    let budget_y = chart.max.y - (budget / max_ms) as f32 * chart_h;
    ui.name_next("frame history");
    let resp = ui.interact(Id::new("profiler_frame_history"), chart);
    let pointer = ui.ctx().input.pointer_pos;
    // The newest one ends at the right edge, also while there are only a few.
    let left = chart.max.x - stride * n as f32;
    let mut hovered_bar = None;
    let status = Palette::invariant_status();
    let mut p = ui.painter();
    p.rect_filled(chart, 0.0, palette.window);
    let base = tone(0).deep;
    let over = palette.window.lerp(status.error, 0.78);
    for (i, &(orig, dur)) in display.iter().enumerate() {
        let x = left + i as f32 * stride;
        let height = ((dur / max_ms) as f32 * chart_h).clamp(2.0, chart_h);
        let bar = Rect::from_min_max(
            Pos2::new(x, chart.max.y - height),
            Pos2::new(x + stride - 1.0, chart.max.y),
        );
        let hit = Rect::from_min_size(Pos2::new(x, chart.min.y), Vec2::new(stride, chart_h));
        let hover = resp.hovered && pointer.is_some_and(|pt| hit.contains(pt));
        if hover {
            hovered_bar = Some((i, hit));
        }
        let selected = state.selected_frame_index == Some(orig);
        let color = if hover {
            base.lerp(palette.text, 0.18)
        } else {
            base
        };
        p.rect_filled(bar, 0.0, color);
        if dur > budget {
            let excess = Rect::from_min_max(bar.min, Pos2::new(bar.max.x, budget_y));
            let color = match hover {
                true => over.lerp(palette.text, 0.18),
                false => over,
            };
            p.rect_filled(excess, 0.0, color);
        }
        if dur > max_ms {
            // It goes on above the scale: a line, and a gap below it.
            let gap = Rect::from_min_max(
                Pos2::new(bar.min.x, bar.min.y + CAP),
                Pos2::new(bar.max.x, bar.min.y + 2.0 * CAP),
            );
            p.rect_filled(gap, 0.0, palette.window);
        }
        if selected {
            p.rect_stroke(bar, 0.0, 1.0, Palette::invariant_selection().outline);
        }
    }
    let mut x = chart.min.x;
    while x < chart.max.x {
        p.line_segment(
            Pos2::new(x, budget_y),
            Pos2::new((x + 5.0).min(chart.max.x), budget_y),
            1.0,
            palette.text,
        );
        x += 3.0 + 5.0;
    }
    if !short && !is_narrow {
        // Over the oldest frames.
        let mono = FontFamily::Mono;
        let size = p.measure_text_family(&limit, font, None, mono);
        let most = (chart.max.y - size.y).max(chart.min.y);
        let y = (budget_y - size.y * 0.5).clamp(chart.min.y, most);
        let ground =
            Rect::from_min_size(Pos2::new(chart.min.x, y), Vec2::new(size.x + 12.0, size.y));
        p.rect_filled(ground, 0.0, palette.window);
        let at = Pos2::new(chart.min.x + 6.0, y);
        p.text_family(at, &limit, font, palette.text, None, mono);
    }
    if let Some((i, hit)) = hovered_bar {
        let (orig, _) = display[i];
        let frame = &state.frame_history[orig];
        let total = group_digits(total as u64);
        let range = match state.frame_history_mode {
            FrameHistoryMode::Live => format!(
                "Frames {}–{} of {total}",
                group_digits((overflow - state.frame_history_scroll + 1) as u64),
                group_digits((overflow + n - state.frame_history_scroll) as u64)
            ),
            FrameHistoryMode::Slowest => {
                format!("Slowest {} of {total} frames", group_digits(n as u64))
            }
        };
        let text = format!(
            "{}\n{range}\nClick to select and pause · Scroll for older frames",
            frame_info(frame, &stats, &state.settings)
        );
        show_tooltip_for(ui, hit, &text);
        if resp.clicked {
            state.selected_frame_index = Some(orig);
            state.is_paused = true;
            state.reset_flamegraph_view();
        }
    }
    if resp.hovered && state.frame_history_mode == FrameHistoryMode::Live && overflow > 0 {
        let delta = ui.ctx().input.scroll_delta.y;
        if delta != 0.0 {
            let step = (delta * n as f32 / 12.0).round() as i64;
            state.frame_history_scroll =
                (state.frame_history_scroll as i64 + step).clamp(0, overflow as i64) as usize;
            state.is_paused = true;
        }
    }
}

/// Of the line at the end of a bar that is cut, and of the gap before it.
const CAP: f32 = 2.0;

/// How many frames the history leaves out at its end, so that frame `index` of `total` is one
/// of the `shown` ones: in their middle, unless it is in view already.
fn scroll_to_frame(scroll: usize, index: usize, shown: usize, total: usize) -> usize {
    let most = total.saturating_sub(shown);
    let start = most - scroll.min(most);
    if (start..start + shown).contains(&index) {
        return scroll.min(most);
    }
    most - index.saturating_sub(shown / 2).min(most)
}

fn step_frame(state: &mut ProfilerState, index: usize) {
    state.is_paused = true;
    state.frame_history_mode = FrameHistoryMode::Live;
    state.selected_frame_index = Some(index);
    state.shows_selected_frame = true;
    state.reset_flamegraph_view();
}

/// The keys to the frame before and the one after.
fn frame_steps(
    ui: &mut Ui,
    state: &mut ProfilerState,
    icons: &HashMap<String, TextureId>,
    index: usize,
) {
    let size = ui.style().metrics.control_height;
    for (icon, name, next) in [
        ("arrow-left", "Previous frame", index.checked_sub(1)),
        (
            "arrow-right",
            "Next frame",
            (index + 1 < state.frame_history.len()).then_some(index + 1),
        ),
    ] {
        ui.name_next(name);
        if icon_key(icons, icon, name, size)
            .blocked(
                next.is_none()
                    .then_some("No more captured frames in this direction"),
            )
            .show(ui)
            .clicked
        {
            if let Some(next) = next {
                step_frame(state, next);
            }
        }
    }
}

/// The frame that is chosen, in a panel at the side of the window: as in a wide one, and what
/// has no room is in the row below or in the tooltip.
fn frame_caption(ui: &mut Ui, state: &mut ProfilerState, icons: &HashMap<String, TextureId>) {
    let Some(index) = state.selected_frame_index else {
        return;
    };
    let style = ui.style();
    let size = style.metrics.control_height;
    ui.set_spacing(4.0);
    frame_steps(ui, state, icons, index);
    let Some(frame) = state.selected_frame() else {
        return;
    };
    let ms = frame.duration_ms();
    let limit = state.settings.slow_threshold_ms as f64;
    let text = format!(
        "{}  ·  Frame {}",
        state_word(state),
        group_digits(frame.frame_number)
    );
    let start = ui.cursor();
    ui.set_spacing(0.0);
    let room = ui.available_size().x;
    let shown = ui
        .painter()
        .elide(&text, style.fonts.body, room, Elide::End);
    let mut end = words(ui, &shown, style.palette.text);
    let time = format!("  ·  {}", duration_text(ms));
    let width = ui.painter().measure_text(&time, style.fonts.body, None).x;
    if width <= ui.available_size().x {
        end = words(ui, &time, time_color(ms > limit, style.palette.text));
    }
    ui.set_spacing(4.0);
    let rect = Rect::from_min_max(start, Pos2::new(end.max.x, start.y + size));
    ui.tooltip_for(
        rect,
        &format!(
            "{text}  ·  {}\n{:.0} FPS  ·  {}  ·  Budget {limit:.2} ms",
            duration_text(ms),
            1000.0 / ms,
            against_budget(ms, limit).0
        ),
    );
}

fn frame_range(frame: &ProfileFrame) -> (i64, f64) {
    let (begin, end) = frame
        .threads
        .iter()
        .filter_map(|t| t.time_range_ns())
        .fold((i64::MAX, i64::MIN), |(lo, hi), (a, b)| {
            (lo.min(a), hi.max(b))
        });
    (begin, end.saturating_sub(begin).max(1) as f64 / 1e6)
}

fn zoom_center(state: &mut ProfilerState, width: f32, factor: f64) {
    if let Some(frame) = state.selected_frame() {
        let (_, range) = frame_range(frame);
        let width = width.max(1.0);
        let (zoom, start) = effective_view(state, width, range);
        zoom_about(
            state,
            factor,
            start + width as f64 / zoom * 0.5,
            width,
            range,
        );
    }
}

// ── flamegraph ──────────────────────────────────────────────────────────────

struct FgCtx {
    text: Color,
    secondary: Color,
    error: Color,
    background: Color,
    edge: f32,
    font: f32,
    origin_x: f32,
    zoom: f64,
    start_ms: f64,
    t0_ns: i64,
    content: Rect,
    settings: ProfilerSettings,
    filter: String,
    pointer: Option<Pos2>,
    selected: Option<(String, f64)>,
    row_h: f32,
    summary: bool,
}

struct HoveredScope {
    name: String,
    location: String,
    duration_ms: f64,
    children: usize,
    rect: Rect,
}

#[derive(Clone, Copy)]
struct FgDrag {
    pos: Pos2,
    total: f32,
}

fn effective_view(state: &ProfilerState, width: f32, time_range: f64) -> (f64, f64) {
    // Also bound views restored from a breadcrumb, a wider dock or a different frame.
    let fit = width as f64 / time_range;
    if !state.user_zoomed {
        return (fit, 0.0);
    }
    let zoom = state.flamegraph_zoom.max(fit);
    let last = (time_range - width as f64 / zoom).max(0.0);
    (zoom, state.flamegraph_pan_ms.clamp(0.0, last))
}

fn zoom_about(state: &mut ProfilerState, factor: f64, center_ms: f64, width: f32, time_range: f64) {
    let (zoom, start) = effective_view(state, width, time_range);
    let auto = width as f64 / time_range;
    let new_zoom = (zoom * factor).clamp(auto, auto.max(10_000_000.0));
    let px = (center_ms - start) * zoom;
    let last = (time_range - width as f64 / new_zoom).max(0.0);
    state.flamegraph_pan_ms = (center_ms - px / new_zoom).clamp(0.0, last);
    state.flamegraph_zoom = new_zoom;
    state.user_zoomed = true;
}

/// Major grid spacing: 1-2-5 series targeting ~90 px between majors.
fn nice_spacing(zoom: f64) -> f64 {
    let raw = (90.0 / zoom).max(1e-6);
    let mag = 10f64.powf(raw.log10().floor());
    let n = raw / mag;
    let nice = if n <= 1.0 {
        1.0
    } else if n <= 2.0 {
        2.0
    } else if n <= 5.0 {
        5.0
    } else {
        10.0
    };
    (nice * mag).max(0.001)
}

fn fmt_axis(ms: f64, spacing: f64) -> String {
    if ms.abs() < 1e-9 {
        "0 ms".into()
    } else if spacing >= 1.0 {
        format!("{ms:.0} ms")
    } else if spacing >= 0.1 {
        format!("{ms:.1} ms")
    } else if spacing >= 0.01 {
        format!("{ms:.2} ms")
    } else {
        format!("{ms:.3} ms")
    }
}

fn centered_message(ui: &mut Ui, text: &str) {
    let style = ui.style();
    let text_col = style.palette.text_secondary;
    let font = style.fonts.body;
    let avail = Rect::from_min_max(ui.cursor(), ui.available().max);
    ui.allocate(avail.size());
    let mut p = ui.painter();
    let size = p.measure_text(text, font, None);
    p.text(
        Pos2::new(
            avail.center().x - size.x * 0.5,
            avail.center().y - size.y * 0.5,
        ),
        text,
        font,
        text_col,
        None,
    );
}

/// The calls of one thread have one of two quiet tones: the lanes have the names, and no
/// colour says something but the red of the budget and the yellow of what is selected.
fn tone(thread: usize) -> super::theme::Hue {
    let gray = super::theme::neutral();
    if thread % 2 == 1 {
        return gray;
    }
    let blue = super::theme::ramp()[8];
    super::theme::Hue {
        bright: gray.bright.lerp(blue.bright, 0.6),
        deep: gray.deep.lerp(blue.deep, 0.6),
    }
}

/// How wide the lanes are: from 1400 px on the list of calls is beside them.
fn graph_width(width: f32) -> f32 {
    if width >= 1400.0 {
        width - 368.0
    } else {
        width
    }
}

struct Call<'a> {
    thread: &'a str,
    scope: &'a ProfileScope,
    y: f32,
}

fn frame_calls<'a>(frame: &'a ProfileFrame, state: &ProfilerState, compact: bool) -> Vec<Call<'a>> {
    fn visit<'a>(
        calls: &mut Vec<Call<'a>>,
        thread: &'a str,
        scopes: &'a [ProfileScope],
        y: f32,
        row: f32,
        query: &str,
    ) {
        for scope in scopes {
            if query.is_empty() || scope.matches_filter(query) {
                calls.push(Call { thread, scope, y });
            }
            visit(calls, thread, &scope.children, y + row, row, query);
        }
    }
    let mut calls = Vec::new();
    let mut top = 0.0;
    let row = LANE;
    let query = state.filter_text.to_lowercase();
    for thread in &frame.threads {
        if !compact {
            top += row;
        }
        visit(
            &mut calls,
            &thread.name,
            &thread.scopes,
            top,
            if compact { 0.0 } else { row },
            &query,
        );
        top += thread_height(
            thread.max_depth,
            state.collapsed_threads.contains(&thread.name),
            compact,
            row,
        );
    }
    calls
}

fn thread_height(depth: usize, collapsed: bool, compact: bool, row: f32) -> f32 {
    if compact {
        row
    } else if collapsed {
        4.0
    } else {
        (depth + 1) as f32 * row + 8.0
    }
}

fn frame_share(duration: f64, total: f64) -> String {
    let percent = 100.0 * duration / total.max(1e-6);
    if percent > 0.0 && percent < 1.0 {
        "<1%".into()
    } else {
        format!("{}%", group_digits(percent.round() as u64))
    }
}

/// Zooms the timeline to one call, which is `y` below its top, and stops the recording.
fn show_call(
    state: &mut ProfilerState,
    frame: &ProfileFrame,
    thread: &str,
    call: &ProfileScope,
    y: f32,
    graph: Graph,
) {
    let (begin, _) = frame_range(frame);
    let start = (call.start_ns - begin) as f64 / 1e6;
    state.is_paused = true;
    state.collapsed_threads.remove(thread);
    state.breadcrumb_path.clear();
    state.push_breadcrumb(call.name.to_string(), start, call.duration_ms());
    state.navigate_to_breadcrumb(0, graph.content());
    state.scroll_offset_y = (y - (graph.height - 40.0).max(0.0) * 0.5).max(0.0);
}

/// `has_heading`: not below a button that says the same.
fn call_list(
    ui: &mut Ui,
    state: &mut ProfilerState,
    frame: &ProfileFrame,
    graph: Graph,
    has_heading: bool,
) -> bool {
    let mut calls = frame_calls(frame, state, graph.compact);
    calls.sort_by_key(|c| std::cmp::Reverse(c.scope.duration_ns));
    let mut zoomed = false;
    let style = ui.style();
    let font = style.fonts.body;
    let p = style.palette;
    let (begin, _) = frame_range(frame);
    let ms = frame.duration_ms().max(1e-6);
    if has_heading {
        let header = ui.allocate(Vec2::new(ui.available_size().x, 22.0));
        ui.painter().rect_filled(header, 0.0, p.header);
        let heading = format!("{} CALLS", group_digits(calls.len() as u64));
        ui.painter().text_family(
            header.min + Vec2::new(8.0, 4.0),
            &heading,
            style.fonts.small,
            p.text_secondary,
            None,
            FontFamily::Mono,
        );
    }
    let room = ui.available_size().y.max(0.0);
    ScrollArea::new((room / 24.0).floor() * 24.0)
        .rows(24.0)
        .auto_shrink(false)
        .inset(0.0)
        .spacing(0.0)
        .keep_gutter()
        .show(ui, |ui| {
            for (i, call) in calls.iter().enumerate() {
                let row = ui.allocate(Vec2::new(ui.available_size().x, 24.0));
                if row.max.y < ui.clip_rect().min.y || row.min.y >= ui.clip_rect().max.y {
                    continue;
                }
                let scope = call.scope;
                let duration = scope.duration_ms();
                let start = (scope.start_ns - begin) as f64 / 1e6;
                let hue = tone(
                    frame
                        .threads
                        .iter()
                        .position(|t| t.name == call.thread)
                        .unwrap_or_default(),
                );
                let (_, limit) = scope_category(&scope.name);
                let budget = limit.unwrap_or(state.settings.slow_threshold_ms as f64);
                let selected = state
                    .breadcrumb_path
                    .last()
                    .is_some_and(|b| b.start_ms == start && b.name == *scope.name);
                ui.name_next(&format!("zoom call {i}"));
                let (r, focus) = ui.interact_focusable(Id::new("scope zoom").with(i), row);
                let mut painter = ui.painter();
                if selected {
                    painter.selected_row(row, 0.0, &style);
                } else if r.hovered {
                    painter.hovered_row(row, 0.0, &style);
                }
                if focus && !selected {
                    painter.rect_stroke(row, style.rounding.small, 1.0, p.focus_ring);
                }
                let slow = state.settings.warning_threshold_ms;
                let color = call_color(duration, budget, slow, p.text);
                let dur = duration_text(duration);
                let share = frame_share(duration, ms);
                let tw = painter
                    .measure_text_family(&dur, font, None, FontFamily::Mono)
                    .x;
                let share_visible = row.width() > 300.0;
                let end = row.max.x - if share_visible { 94.0 } else { 46.0 };
                let y = text_y(row, font);
                let room = (end - row.min.x - tw - 26.0).max(0.0);
                let name = short_name(&scope.name, |it| {
                    painter.measure_text(it, font, None).x <= room
                });
                let name = painter.elide(name, font, room, Elide::End);
                painter.rect_filled(
                    Rect::from_min_size(row.min + Vec2::new(7.0, 6.0), Vec2::new(3.0, 12.0)),
                    1.0,
                    hue.bright,
                );
                painter.text(Pos2::new(row.min.x + 16.0, y), &name, font, p.text, None);
                painter.text_family(
                    Pos2::new(end - tw, y),
                    &dur,
                    font,
                    color,
                    None,
                    FontFamily::Mono,
                );
                if share_visible {
                    let tag = &share;
                    let w = painter
                        .measure_text_family(tag, font, None, FontFamily::Medium)
                        .x;
                    painter.text_family(
                        Pos2::new(row.max.x - 48.0 - w, y),
                        tag,
                        font,
                        p.text_secondary,
                        None,
                        FontFamily::Medium,
                    );
                }
                if r.hovered || focus {
                    painter.text(Pos2::new(row.max.x - 37.0, y), "Zoom", font, p.text, None);
                }
                let tip = format!(
                    "{} · {}\n{}\n{} · {share} of frame\n{}  ·  Budget {budget:.2} ms\nClick to zoom",
                    call.thread,
                    scope.name,
                    scope.location,
                    duration_text(duration),
                    against_budget(duration, budget).0
                );
                Tooltip::new(format!(
                    "{tip}\n{} ns",
                    group_digits(scope.duration_ns as u64)
                ))
                .show_for(ui, row);
                if r.clicked {
                    show_call(state, frame, call.thread, scope, call.y, graph);
                    zoomed = true;
                }
            }
        });
    zoomed
}

fn flamegraph(ui: &mut Ui, s: f32, state: &mut ProfilerState) {
    let area = Rect::from_min_max(ui.cursor(), ui.available().max);
    let hints = [
        ("", "Click to zoom to a call"),
        ("F", "Fit"),
        ("", "Drag to pan"),
        ("Ctrl+Wheel", "Zoom"),
        ("Shift+←/→", "Step through calls"),
    ];
    leave_hints(ui, area, &hints);
    ui.run_at(
        area,
        Direction::TopDown,
        Id::new("frame canvas"),
        UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        },
        |ui| flame_body(ui, s, state),
    );
}

fn flame_body(ui: &mut Ui, s: f32, state: &mut ProfilerState) {
    let Some(frame) = state.selected_frame().cloned() else {
        return;
    };
    let width = ui.available_size().x;
    let graph = graph_width(width);
    let area = Rect::from_min_max(ui.cursor(), ui.available().max);
    let opts = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    if area.height() < MIN_GRAPH_HEIGHT {
        timeline(ui, s, state, true);
    } else if graph < width && area.height() >= 120.0 {
        let left = Rect::from_min_size(area.min, Vec2::new(graph, area.height()));
        let right = Rect::from_min_max(Pos2::new(left.max.x + 8.0, area.min.y), area.max);
        ui.run_at(
            left,
            Direction::TopDown,
            Id::new("flamegraph"),
            opts,
            |ui| timeline(ui, s, state, false),
        );
        let beside = Graph {
            width: graph,
            height: area.height(),
            compact: false,
        };
        ui.run_at(right, Direction::TopDown, Id::new("calls"), opts, |ui| {
            call_list(ui, state, &frame, beside, true);
        });
    } else if width < NARROW {
        // At the side of the window the rows above have no room for these two.
        let row = ui.style().metrics.control_height;
        ui.row(row, |ui| {
            ui.set_spacing(6.0);
            let below = Graph {
                width,
                height: area.height() - row,
                compact: false,
            };
            calls_button(ui, state, below, None);
            if state.breadcrumb_path.is_empty() {
                time_words(ui, state, &frame);
            } else {
                breadcrumb(ui, state, below.content(), f32::INFINITY);
            }
        });
        timeline(ui, s, state, false);
    } else {
        timeline(ui, s, state, false);
    }
}

/// The time of the frame against the budget, or as much of it as has room.
fn time_words(ui: &mut Ui, state: &ProfilerState, frame: &ProfileFrame) {
    let style = ui.style();
    let ms = frame.duration_ms();
    let (pace, is_slow) = against_budget(ms, f64::from(state.settings.slow_threshold_ms));
    let color = time_color(is_slow, style.palette.text_secondary);
    let whole = format!("{}  ·  {pace}", duration_text(ms));
    let width = ui.painter().measure_text(&whole, style.fonts.body, None).x;
    let text = match width <= ui.available_size().x {
        true => whole,
        false => duration_text(ms),
    };
    words(ui, &text, color);
}

/// The key that opens the list of all calls of the frame. With `reserve` it stands at the
/// end of its row, and leaves so much after it.
fn calls_button(ui: &mut Ui, state: &mut ProfilerState, graph: Graph, reserve: Option<f32>) {
    let Some(frame) = state.selected_frame().cloned() else {
        return;
    };
    let id = Id::new("all calls");
    let count = if state.filter_text.is_empty() {
        frame.total_scopes
    } else {
        frame_calls(&frame, state, false).len()
    };
    let button = Button::new(format!("{} Calls", group_digits(count as u64)))
        .caret()
        .open(Popup::is_open(ui, id))
        .tooltip("Calls\nZoom to any call of the frame, longest first")
        .blocked((count == 0).then_some("No matching calls in this frame"));
    if let Some(reserve) = reserve {
        let room = ui.available_size().x - reserve - button.desired_size(ui).x - 4.0;
        ui.add_space(room.max(0.0));
    }
    ui.name_next("show calls");
    let r = button.show(ui);
    if r.clicked {
        Popup::toggle(ui, id);
        state.is_paused = true;
    }
    let mut zoomed = false;
    // In the panel, not over what is beside or below it, as long as it can be read there.
    let room = ui.clip_rect().max.y - r.rect.max.y - 14.0;
    let height = room.clamp(166.0, 310.0);
    Popup::new(id, r.rect, 370.0).show(ui, |ui| {
        let rect = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, height));
        let opts = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        zoomed = ui
            .run_at(rect, Direction::TopDown, Id::new("calls"), opts, |ui| {
                call_list(ui, state, &frame, graph, false)
            })
            .0;
        ui.allocate(rect.size());
    });
    if zoomed {
        Popup::close(ui, id);
    }
}

fn timeline(ui: &mut Ui, s: f32, state: &mut ProfilerState, compact: bool) {
    let Some(frame) = state.selected_frame().cloned() else {
        centered_message(ui, "No frame selected");
        return;
    };
    if !state.filter_text.is_empty() {
        let query = state.filter_text.to_lowercase();
        if !frame
            .threads
            .iter()
            .flat_map(|t| &t.scopes)
            .any(|s| s.matches_filter_recursive(&query))
        {
            let rect = Rect::from_min_max(ui.cursor(), ui.available().max);
            if EmptyState::nothing_matches(&state.filter_text).show(ui, rect) {
                state.filter_text.clear();
            }
            return;
        }
    }
    if frame.threads.iter().all(|t| t.scopes.is_empty()) {
        centered_message(ui, "No profiling data in this frame");
        return;
    }

    let left_margin = if compact { SUMMARY_LABEL } else { 8.0 * s };
    let row_h = LANE * s;
    let header_h = if compact { 0.0 } else { 22.0 * s };

    // From the cursor down — `available()` alone spans the whole panel and
    // would paint over the toolbar rows above.
    let remaining = Rect::from_min_max(ui.cursor(), ui.available().max);
    let axis_h = 18.0 * s;
    let axis_rect = Rect::from_min_size(remaining.min, Vec2::new(remaining.width(), axis_h));
    let body = Rect::from_min_max(Pos2::new(remaining.min.x, axis_rect.max.y), remaining.max);
    let mut content = body;
    if compact {
        content.min.x += left_margin;
    }
    if content.height() < row_h {
        return;
    }
    ui.allocate(remaining.size());

    // Content height → vertical scroll clamp.
    let mut total_h = 0.0f32;
    for t in &frame.threads {
        total_h += header_h;
        total_h += thread_height(
            t.max_depth,
            state.collapsed_threads.contains(&t.name),
            compact,
            row_h,
        );
    }
    let max_scroll = (total_h - content.height()).max(0.0);
    state.scroll_offset_y = state.scroll_offset_y.clamp(0.0, max_scroll);

    let left_margin = if compact { 0.0 } else { left_margin };
    let width = (content.width() - left_margin).max(1.0);
    // Scope timestamps are absolute; normalize to the earliest scope start
    // across threads and auto-fit to the actual span.
    let (t0_ns, time_range) = frame_range(&frame);
    let (zoom, start_ms) = effective_view(state, width, time_range);

    ui.name_next("flame graph");
    let resp = ui.interact(Id::new("fg_content"), body);
    let pointer = ui.ctx().input.pointer_pos;
    let shift_down = ui.ctx().input.modifiers.contains(Modifiers::SHIFT);

    let style = ui.style();
    let fg = FgCtx {
        text: style.palette.text,
        secondary: style.palette.text_secondary,
        error: Palette::invariant_status().error,
        background: style.palette.window,
        edge: style.metrics.edge_accent,
        font: style.fonts.body,
        origin_x: content.min.x + left_margin,
        zoom,
        start_ms,
        t0_ns,
        content,
        settings: state.settings.clone(),
        filter: state.filter_text.to_lowercase(),
        pointer: if resp.hovered { pointer } else { None },
        selected: state
            .breadcrumb_path
            .last()
            .map(|b| (b.name.clone(), b.start_ms)),
        row_h,
        summary: compact,
    };

    let mut hovered: Option<HoveredScope> = None;
    let mut headers: Vec<(Rect, String)> = Vec::new();

    // Bind palette colors before entering painter blocks.
    let fg_bg = ui.style().palette.window;
    let fg_grid_major = ui.style().palette.stroke;
    let fg_grid_minor = ui.style().palette.header;
    let fg_thread_header = ui.style().palette.panel;
    let fg_thread_text = ui.style().palette.text_secondary;
    let font = ui.style().fonts.body;

    // When zoomed into a single interval, keep subdivisions readable.
    let minimum = f64::from(state.settings.grid_spacing_ms);
    let spacing = if minimum * zoom > width as f64 * 0.5 {
        nice_spacing(zoom)
    } else {
        nice_spacing(zoom).max(minimum)
    };
    // ── content pass
    ui.ctx_mut().paint.push(PaintCmd::PushClip(body));
    {
        let mut p = ui.painter();
        p.rect_filled(content, 0.0, fg_bg);

        // Grid lines.
        let sub = state.settings.sub_grid_divisions;
        let first = (start_ms / spacing).floor() * spacing;
        let visible_range = width as f64 / zoom;
        let mut t = first;
        while t < start_ms + visible_range + spacing {
            let x = fg.origin_x + ((t - start_ms) * zoom) as f32;
            if x >= content.min.x && x <= content.max.x {
                p.line_segment(
                    Pos2::new(x, content.min.y),
                    Pos2::new(x, content.max.y),
                    1.0,
                    fg_grid_major,
                );
            }
            if sub > 1 {
                let step = spacing / sub as f64;
                for k in 1..sub {
                    let ts = t + k as f64 * step;
                    let xs = fg.origin_x + ((ts - start_ms) * zoom) as f32;
                    if xs >= content.min.x && xs <= content.max.x {
                        p.line_segment(
                            Pos2::new(xs, content.min.y),
                            Pos2::new(xs, content.max.y),
                            1.0,
                            fg_grid_minor,
                        );
                    }
                }
            }
            t += spacing;
        }

        // Threads + scopes.
        let mut y = content.min.y - state.scroll_offset_y;
        for (index, thread) in frame.threads.iter().enumerate() {
            let hue = tone(index);
            let header = if compact {
                Rect::from_min_size(
                    Pos2::new(body.min.x, y),
                    Vec2::new(content.min.x - body.min.x, row_h),
                )
            } else {
                Rect::from_min_size(
                    Pos2::new(content.min.x, y),
                    Vec2::new(content.width(), header_h),
                )
            };
            let collapsed = state.collapsed_threads.contains(&thread.name);
            if header.max.y >= content.min.y && header.min.y <= content.max.y {
                p.rect_filled(header, 0.0, fg_thread_header);
                paint_chevron(
                    p.paint_mut(),
                    Pos2::new(header.min.x + 10.0, header.center().y),
                    4.0,
                    1.5,
                    ChevronDirection::disclosure(!collapsed),
                    fg_thread_text,
                );
                let label = format!(
                    "{} · {} calls",
                    thread.name,
                    group_digits(thread.scope_count() as u64)
                );
                let label = p.elide(
                    if compact { &thread.name } else { &label },
                    font,
                    header.width() - 22.0,
                    Elide::End,
                );
                p.text(
                    Pos2::new(header.min.x + 20.0, text_y(header, font)),
                    &label,
                    font,
                    fg.text,
                    None,
                );
            }
            headers.push((header, thread.name.clone()));
            y += header_h;
            if !collapsed {
                p.paint_mut().push(PaintCmd::PushClip(content));
                draw_scopes(&mut p, &fg, hue, &thread.scopes, y, false, &mut hovered);
                p.paint_mut().push(PaintCmd::PopClip);
            }
            y += thread_height(thread.max_depth, collapsed, compact, row_h);
        }
    }
    ui.ctx_mut().paint.push(PaintCmd::PopClip);

    // ── axis pass + cursor line
    let ax_bg = ui.style().palette.header;
    let ax_stroke = ui.style().palette.stroke;
    let ax_tick = ui.style().palette.stroke_strong;
    let ax_label = ui.style().palette.text_secondary;
    let ax_text = ui.style().palette.text;
    let ax_accent = ui.style().palette.accent_active;
    {
        let mut p = ui.painter();
        p.rect_filled(axis_rect, 0.0, ax_bg);
        p.line_segment(
            Pos2::new(axis_rect.min.x, axis_rect.max.y),
            Pos2::new(axis_rect.max.x, axis_rect.max.y),
            1.0,
            ax_stroke,
        );
        let first = (start_ms / spacing).floor() * spacing;
        let visible_range = width as f64 / zoom;
        let mut t = first;
        while t < start_ms + visible_range + spacing {
            let x = fg.origin_x + ((t - start_ms) * zoom) as f32;
            if x >= fg.origin_x && x <= axis_rect.max.x && t <= time_range {
                p.line_segment(
                    Pos2::new(x, axis_rect.max.y - 6.0 * s),
                    Pos2::new(x, axis_rect.max.y),
                    1.0,
                    ax_tick,
                );
                let label = fmt_axis(t, spacing);
                let label_x =
                    (x + 3.0).min(axis_rect.max.x - p.measure_text(&label, 11.0 * s, None).x - 4.0);
                p.text(
                    Pos2::new(label_x, text_y(axis_rect, 11.0 * s)),
                    &label,
                    11.0 * s,
                    ax_label,
                    None,
                );
            }
            t += spacing;
        }

        // Cursor line + time readout.
        if let Some(pt) = pointer {
            if pt.x >= fg.origin_x && (content.contains(pt) || axis_rect.contains(pt)) {
                let (line_x, line_color) = if shift_down {
                    if let Some(h) = &hovered {
                        let snap = if (pt.x - h.rect.min.x).abs() < (pt.x - h.rect.max.x).abs() {
                            h.rect.min.x
                        } else {
                            h.rect.max.x
                        };
                        (snap, ax_accent.with_alpha(0.7))
                    } else {
                        (pt.x, ax_text.with_alpha(0.7))
                    }
                } else {
                    (pt.x, ax_text.with_alpha(0.7))
                };
                let line_x = line_x.clamp(fg.origin_x, content.max.x);
                p.line_segment(
                    Pos2::new(line_x, axis_rect.min.y),
                    Pos2::new(line_x, content.max.y),
                    1.0,
                    line_color,
                );
                let t_ms = start_ms + (line_x - fg.origin_x) as f64 / zoom;
                let chip = super::value_chip::ValueChip::new(match spacing < 0.1 {
                    true => format!("{t_ms:.3} ms"),
                    false => format!("{t_ms:.2} ms"),
                });
                let size = chip.size(ui);
                let half = size.x * 0.5;
                let x = line_x.clamp(
                    axis_rect.min.x + half,
                    (axis_rect.max.x - half).max(axis_rect.min.x + half),
                );
                chip.paint(
                    ui,
                    Rect::from_center_size(Pos2::new(x, axis_rect.center().y), size),
                );
            }
        }
    }

    // ── input handling (applies next frame — standard IM pattern)
    let drag_id = Id::new("fg_drag_state");
    if resp.pressed {
        if let Some(pt) = pointer {
            let prev = ui.ctx().memory.data_get::<FgDrag>(drag_id).copied();
            match prev {
                Some(mut d) => {
                    let dx = pt.x - d.pos.x;
                    let dy = pt.y - d.pos.y;
                    d.total += dx.abs() + dy.abs();
                    d.pos = pt;
                    ui.ctx_mut().memory.data_insert(drag_id, d);
                    if dx != 0.0 {
                        state.flamegraph_pan_ms = start_ms - dx as f64 / zoom;
                        state.flamegraph_zoom = zoom;
                        state.user_zoomed = true;
                    }
                    if dy != 0.0 {
                        state.scroll_offset_y = (state.scroll_offset_y - dy).clamp(0.0, max_scroll);
                    }
                }
                None => ui.ctx_mut().memory.data_insert(
                    drag_id,
                    FgDrag {
                        pos: pt,
                        total: 0.0,
                    },
                ),
            }
        }
    }
    let drag_total = ui
        .ctx()
        .memory
        .data_get::<FgDrag>(drag_id)
        .map(|d| d.total)
        .unwrap_or(0.0);
    let is_click = resp.clicked && drag_total < 4.0 * s;
    if !ui.ctx().input.pointer_down && !resp.pressed {
        ui.ctx_mut().memory.data_remove::<FgDrag>(drag_id);
    }

    // Scroll: Ctrl = zoom about the pointer, plain = vertical scroll.
    let sd = ui.ctx().input.scroll_delta;
    let ctrl = ui.ctx().input.modifiers.contains(Modifiers::CTRL);
    if resp.hovered && sd.y != 0.0 {
        if ctrl {
            let center_ms = pointer
                .map(|pt| start_ms + (pt.x - fg.origin_x) as f64 / zoom)
                .unwrap_or(start_ms + width as f64 / zoom * 0.5);
            let factor = if sd.y > 0.0 { 1.15 } else { 0.87 };
            zoom_about(state, factor, center_ms, width, time_range);
        } else {
            state.scroll_offset_y = (state.scroll_offset_y - sd.y * 20.0).clamp(0.0, max_scroll);
        }
    }

    // Keyboard (only when nothing has text focus).
    let stepping = shift_down && !ui.ctx().text_focused() && !ui.ctx().text_was_focused();
    if resp.hovered && (ui.ctx().memory.focused_widget.is_none() || stepping) {
        let center_ms = start_ms + width as f64 / zoom * 0.5;
        let visible = width as f64 / zoom;
        let inp = &ui.ctx().input;
        let reset = inp.key_pressed(Key::Char('f'))
            || inp.key_pressed(Key::Char('F'))
            || inp.key_pressed(Key::Char('r'))
            || inp.key_pressed(Key::Char('R'));
        let zoom_in = inp.key_pressed(Key::Char('+')) || inp.key_pressed(Key::Char('='));
        let zoom_out = inp.key_pressed(Key::Char('-'));
        let left = inp.key_pressed(Key::ArrowLeft);
        let right = inp.key_pressed(Key::ArrowRight);
        let up = inp.key_pressed(Key::ArrowUp);
        let down = inp.key_pressed(Key::ArrowDown);
        if reset {
            state.reset_flamegraph_view();
        }
        if zoom_in {
            zoom_about(state, 1.25, center_ms, width, time_range);
        }
        if zoom_out {
            zoom_about(state, 0.8, center_ms, width, time_range);
        }
        if shift_down && (left || right) {
            step_scope(state, &frame, right, width, content.height(), compact);
        } else if left || right {
            let delta = visible * 0.1 * if left { -1.0 } else { 1.0 };
            state.flamegraph_pan_ms = start_ms + delta;
            state.flamegraph_zoom = zoom;
            state.user_zoomed = true;
        }
        if up || down {
            let delta = 2.0 * row_h * if up { -1.0 } else { 1.0 };
            state.scroll_offset_y = (state.scroll_offset_y + delta).clamp(0.0, max_scroll);
        }
    }

    // A dense run can have several calls within a few pixels: what a click hits is 22 px wide
    // for those that are too short to be hit themselves.
    let chooser = Id::new("nearby profiler calls");
    let mut anchor = ui.ctx_mut().memory.data_get_mut::<Pos2>(chooser).copied();
    // Click: thread header toggle, or zoom-to-scope. Double-click resets.
    if resp.double_clicked(ui) {
        state.reset_flamegraph_view();
    } else if is_click {
        if let Some(pt) = pointer {
            if let Some((_, name)) = headers.iter().find(|(r, _)| r.contains(pt)) {
                if !state.collapsed_threads.remove(name) {
                    state.collapsed_threads.insert(name.clone());
                }
            } else if content.contains(pt) {
                anchor = Some(pt);
                ui.ctx_mut().memory.data_insert(chooser, pt);
            }
        }
    }
    if let Some(pt) = anchor {
        let y = pt.y - content.min.y + state.scroll_offset_y;
        let time = start_ms + (pt.x - fg.origin_x) as f64 / zoom;
        let nearby: Vec<_> = frame_calls(&frame, state, compact)
            .into_iter()
            .filter(|call| {
                let start = (call.scope.start_ns - t0_ns) as f64 / 1e6;
                let ms = call.scope.duration_ms();
                let around = if ms * zoom < 22.0 { 11.0 / zoom } else { 0.0 };
                !state.collapsed_threads.contains(call.thread)
                    && (call.y..call.y + row_h).contains(&y)
                    && (start - around..=start + ms + around).contains(&time)
            })
            .collect();
        let mut pick = None;
        if is_click && !resp.double_clicked(ui) {
            if nearby.len() > 1 {
                state.is_paused = true;
                Popup::toggle_by_key(ui, chooser);
            } else {
                pick = nearby.first();
            }
        }
        // The entire row is the anchor so the choices cannot cover it.
        let rect = Rect::from_min_max(
            Pos2::new(
                pt.x,
                if compact {
                    axis_rect.min.y - 2.0 * (style.metrics.control_height + 4.0)
                } else {
                    pt.y - row_h
                },
            ),
            Pos2::new(pt.x + 1.0, pt.y + row_h),
        );
        let current = chooser.with("current");
        let mut active = ui
            .ctx()
            .memory
            .data_get::<usize>(current)
            .copied()
            .unwrap_or_default();
        Popup::new(chooser, rect, 340.0).show(ui, |ui| {
            ui.menu_group_header("Calls here");
            ScrollArea::new(240.0)
                .spacing(0.0)
                .inset(0.0)
                .show(ui, |ui| {
                    for (i, call) in nearby.iter().enumerate() {
                        let duration = duration_text(call.scope.duration_ms());
                        let font = style.fonts.body;
                        let width = (ui.available_size().x - 110.0).max(1.0);
                        let name = ui
                            .painter()
                            .elide(&call.scope.name, font, width, Elide::Middle);
                        ui.name_next(&format!("nearby call {i}"));
                        let r = SelectableValue::new(&mut active, i, name).show(ui);
                        if ui.ctx().memory.focused_widget == Some(r.id) {
                            active = i;
                        }
                        let mut painter = ui.painter();
                        let w = painter
                            .measure_text_family(&duration, font, None, FontFamily::Mono)
                            .x;
                        painter.text_family(
                            Pos2::new(r.rect.max.x - w - 8.0, text_y(r.rect, font)),
                            &duration,
                            font,
                            style.palette.text_secondary,
                            None,
                            FontFamily::Mono,
                        );
                        Tooltip::new(format!(
                            "{}\n{} ns",
                            call.scope.name,
                            group_digits(call.scope.duration_ns as u64)
                        ))
                        .show_for(ui, r.rect);
                        if r.clicked {
                            pick = Some(call);
                        }
                    }
                });
            let hints = ui.allocate(Vec2::new(ui.available_size().x, HintStrip::HEIGHT));
            HintStrip::new(&[("↑/↓", "Choose"), ("Enter", "Zoom"), ("Esc", "Close")])
                .show_in(ui, hints);
        });
        if Popup::is_open(ui, chooser) {
            ui.ctx_mut().memory.data_insert(current, active);
        } else {
            ui.ctx_mut().memory.data_remove::<usize>(current);
        }
        if let Some(call) = pick {
            let start = (call.scope.start_ns - t0_ns) as f64 / 1e6;
            state.is_paused = true;
            state.push_breadcrumb(call.scope.name.to_string(), start, call.scope.duration_ms());
            state.navigate_to_breadcrumb(state.breadcrumb_path.len() - 1, width);
            Popup::close(ui, chooser);
        }
        if !Popup::is_open(ui, chooser) {
            ui.ctx_mut().memory.data_remove::<Pos2>(chooser);
        }
    }
    // Hover tooltip.
    if let Some(h) = hovered.filter(|_| !Popup::is_open(ui, chooser)) {
        let text = format!(
            "{}\n{}\n{}\n{} calls inside\nClick to zoom",
            h.name,
            duration_text(h.duration_ms),
            h.location,
            h.children,
        );
        Tooltip::new(text).show_for(ui, h.rect);
    }
}

fn draw_scopes(
    p: &mut Painter,
    fg: &FgCtx,
    hue: super::theme::Hue,
    scopes: &[ProfileScope],
    y: f32,
    ancestor_match: bool,
    hovered: &mut Option<HoveredScope>,
) {
    let row_h = fg.row_h;
    if y > fg.content.max.y {
        return;
    }
    let x = |ns: i64| fg.origin_x + (((ns - fg.t0_ns) as f64 / 1e6 - fg.start_ms) * fg.zoom) as f32;
    let mut i = 0;
    while i < scopes.len() {
        let scope = &scopes[i];
        let start = x(scope.start_ns);
        let mut end = x(scope.start_ns + scope.duration_ns);
        let compact = end - start < 6.0;
        let begin = i;
        i += 1;
        // A run of sub-pixel calls gets one target. Zooming it reveals the individual calls.
        if compact {
            while let Some(next) = scopes.get(i) {
                if x(next.start_ns) > end + 2.0 || next.duration_ms() * fg.zoom >= 6.0 {
                    break;
                }
                end = x(next.start_ns + next.duration_ns);
                i += 1;
            }
        }
        if end < fg.content.min.x || start > fg.content.max.x {
            continue;
        }
        let group = &scopes[begin..i];
        let last = &scopes[i - 1];
        let duration = (last.start_ns + last.duration_ns - scope.start_ns) as f64 / 1e6;
        let faded = !fg.filter.is_empty()
            && !ancestor_match
            && !group.iter().any(|s| s.matches_filter_recursive(&fg.filter));
        let right = end;
        let rect = Rect::from_min_max(
            Pos2::new(start, y),
            Pos2::new(right.max(start + 1.0), y + row_h - 2.0),
        );
        if rect.max.y >= fg.content.min.y {
            let (_, limit) = scope_category(&scope.name);
            let budget = limit.unwrap_or(fg.settings.slow_threshold_ms as f64);
            let over = group.len() == 1 && duration > budget;
            let mut fill = fg.background.lerp(hue.deep, 0.5);
            if faded {
                fill = fill.lerp(fg.background, 0.75);
            }
            let hover = fg.pointer.is_some_and(|pt| rect.contains(pt));
            if hover {
                fill = fill.lerp(fg.text, 0.08);
                let name = if group.len() > 1 {
                    format!("{} calls", group.len())
                } else {
                    scope.name.to_string()
                };
                let location = if group.len() > 1 {
                    group
                        .iter()
                        .take(6)
                        .map(|s| format!("{} · {}", s.name, duration_text(s.duration_ms())))
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    format!(
                        "{}  ·  Budget {budget:.2} ms\n{}",
                        against_budget(duration, budget).0,
                        scope.location
                    )
                };
                *hovered = Some(HoveredScope {
                    name,
                    location,

                    duration_ms: duration,
                    children: group.iter().map(|s| s.children.len()).sum(),
                    rect,
                });
            }
            let clip = rect.intersect(fg.content);
            let edge_color = if faded {
                fill
            } else if over {
                fg.error
            } else {
                hue.bright
            };
            if clip.width() < 40.0 || compact {
                let mut tick = clip;
                tick.max.x = end.max(tick.min.x + 1.0).min(fg.content.max.x);
                p.rect_filled(tick, 0.0, edge_color);
            } else {
                p.rect_filled(rect, 2.0, fill);
                let edge = Rect::from_min_size(rect.min, Vec2::new(fg.edge, rect.height()));
                p.rect_filled(edge, 0.0, edge_color);
                let inset = 6.0;
                let room = (clip.width() - inset - 2.0).max(0.0);
                let name = short_name(&scope.name, |it| {
                    p.measure_text(it, fg.font, None).x <= room
                });
                let name = p.elide(name, fg.font, room, Elide::End);
                let color = if faded { fg.secondary } else { fg.text };
                let at = Pos2::new(clip.min.x + inset, text_y(rect, fg.font));
                p.paint_mut().push(PaintCmd::PushClip(clip));
                let used = p.text(at, &name, fg.font, color, None).x + 10.0;
                let time = duration_text(duration);
                let time_w = p.measure_text(&time, fg.font, None).x;
                if used + time_w <= room {
                    let slow = fg.settings.warning_threshold_ms;
                    let plain = color;
                    let color = match faded || group.len() > 1 {
                        true => plain,
                        false => call_color(duration, budget, slow, plain),
                    };
                    if color != plain {
                        // Red or yellow on the tone of a bar would be hard to read.
                        let min = Pos2::new(at.x + used - 4.0, rect.min.y + 2.0);
                        let max = Pos2::new(at.x + used + time_w + 4.0, rect.max.y - 2.0);
                        p.rect_filled(Rect::from_min_max(min, max), 2.0, fg.background);
                    }
                    p.text(at + Vec2::new(used, 0.0), &time, fg.font, color, None);
                }
                p.paint_mut().push(PaintCmd::PopClip);
                if fg.selected.as_ref().is_some_and(|(name, start)| {
                    name == &*scope.name && *start == (scope.start_ns - fg.t0_ns) as f64 / 1e6
                }) {
                    p.rect_stroke(rect, 2.0, 1.0, Palette::invariant_selection().outline);
                }
            }
        }
        // The compact lane paints the thread roots. Nested calls remain in the chooser.
        if fg.summary {
            continue;
        }
        for item in group {
            let matched =
                ancestor_match || (!fg.filter.is_empty() && item.matches_filter(&fg.filter));
            draw_scopes(p, fg, hue, &item.children, y + row_h, matched, hovered);
        }
    }
}

/// Step in tree order, including calls too short to get their own hit target.
fn step_scope(
    state: &mut ProfilerState,
    frame: &ProfileFrame,
    forward: bool,
    width: f32,
    height: f32,
    compact: bool,
) {
    let mut order = frame_calls(frame, state, compact);
    order.retain(|call| !state.collapsed_threads.contains(call.thread));
    if order.is_empty() {
        return;
    }
    let (begin, _) = frame_range(frame);
    let at = |scope: &ProfileScope| (scope.start_ns - begin) as f64 / 1e6;
    let current = state.breadcrumb_path.last().and_then(|b| {
        order
            .iter()
            .position(|call| at(call.scope) == b.start_ms && *call.scope.name == b.name)
    });
    let len = order.len();
    let i = if forward {
        current.map_or(0, |i| (i + 1) % len)
    } else {
        (current.unwrap_or(0) + len - 1) % len
    };
    let Call { scope, y, .. } = order[i];
    state.is_paused = true;
    state.breadcrumb_path.clear();
    state.push_breadcrumb(scope.name.to_string(), at(scope), scope.duration_ms());
    state.navigate_to_breadcrumb(0, width);
    state.scroll_offset_y = (y - height * 0.5).max(0.0);
}

/// A click on the head of a column: the other way round if it is that column already.
fn sort_by(state: &mut ProfilerState, key: SortColumn) {
    let is_down = state.sort_direction == SortDirection::Descending;
    state.sort_direction = match state.sort_column == key && is_down {
        true => SortDirection::Ascending,
        false => SortDirection::Descending,
    };
    state.sort_column = key;
    state.invalidate_stats_cache();
}

// ── table view (redesigned) ─────────────────────────────────────────────────

fn table_view(ui: &mut Ui, s: f32, state: &mut ProfilerState) {
    let style = ui.style();
    let tv_header_sorted_col = style.palette.text;
    let tv_header_unsorted_col = style.palette.text_secondary;
    let repeated = state.get_scope_stats().iter().any(|st| st.call_count > 1);
    let tv_loc_col = style.palette.text_secondary;
    let frame_ms = state
        .selected_frame()
        .map(|f| f.duration_ms())
        .unwrap_or(0.0);

    let avail_w = (ui.available_size().x - ScrollArea::GUTTER).max(1.0);
    // At the side of the window a call has two lines, so that its name is whole.
    let two_lines = avail_w < 300.0;
    let thread = if avail_w >= 640.0 { 96.0 } else { 0.0 };
    let time = if repeated && avail_w >= 790.0 {
        104.0
    } else {
        0.0
    };
    let calls = if avail_w >= 366.0 { 64.0 } else { 0.0 };
    let own = if avail_w >= 490.0 {
        (avail_w * 0.15).max(106.0)
    } else {
        0.0
    };
    let total = (avail_w * 0.15).max(106.0);
    let room = avail_w - 2.0 * time - calls - own - total - thread;
    let location = if room >= 350.0 {
        (room * 0.42).min(360.0)
    } else {
        0.0
    };
    let name = room - location;
    let columns = [
        ("Name", name, false, Some(SortColumn::Name)),
        ("Location", location, false, Some(SortColumn::Location)),
        ("Thread", thread, false, None),
        ("Calls", calls, true, Some(SortColumn::CallCount)),
        ("Self", own, true, Some(SortColumn::SelfTime)),
        ("Total", total, true, Some(SortColumn::TotalTime)),
        ("Mean", time, true, Some(SortColumn::MeanTime)),
        ("Max", time, true, Some(SortColumn::MaxTime)),
    ];
    let header_h = 22.0 * s;
    let header = ui.allocate(Vec2::new(avail_w, header_h));
    // Header cells: flat labels, hover highlight, accent + arrow when sorted.
    {
        let mut x = header.min.x;
        for (label, w, right, key) in columns {
            if w <= 0.0 {
                continue;
            }
            let cell = Rect::from_min_size(Pos2::new(x, header.min.y), Vec2::new(w, header_h));
            // One name says it: there is nothing to put in an order.
            let mut hover = false;
            let mut focused = false;
            if let Some(key) = key {
                ui.name_next(&format!("sort by {label}"));
                let id = Id::new("profiler_header").with(label);
                let (response, has_focus) = ui.interact_focusable(id, cell);
                (hover, focused) = (response.hovered, has_focus);
                if response.clicked {
                    sort_by(state, key);
                }
            }
            let sorted = key == Some(state.sort_column);
            let text = label.to_string();
            let mut p = ui.painter();
            if hover {
                p.hovered_row(cell, style.rounding.small, &style);
            }
            let color = if sorted {
                tv_header_sorted_col
            } else {
                tv_header_unsorted_col
            };
            let font = style.fonts.body;
            let tw = p
                .measure_text_family(&text, font, None, FontFamily::Medium)
                .x;
            let tx = if right {
                cell.max.x - tw - 6.0
            } else {
                cell.min.x + 6.0
            };
            if sorted {
                let dir = if state.sort_direction == SortDirection::Descending {
                    ChevronDirection::Down
                } else {
                    ChevronDirection::Up
                };
                let ax = if right { tx - 8.0 } else { tx + tw + 8.0 };
                paint_chevron(
                    p.paint_mut(),
                    Pos2::new(ax, cell.center().y),
                    3.5,
                    1.5,
                    dir,
                    color,
                );
                p.line_segment(
                    Pos2::new(tx, cell.max.y - 2.0),
                    Pos2::new(tx + tw, cell.max.y - 2.0),
                    1.0,
                    color,
                );
            }
            if focused {
                p.rect_stroke(cell, style.rounding.small, 1.0, style.palette.focus_ring);
            }
            p.text_family(
                Pos2::new(tx, text_y(cell, font)),
                &text,
                font,
                color,
                None,
                FontFamily::Medium,
            );
            x += w;
        }
        let mut p = ui.painter();
        p.line_segment(
            Pos2::new(header.min.x, header.max.y),
            Pos2::new(header.max.x, header.max.y),
            1.0,
            style.palette.stroke,
        );
    }

    // Body.
    let sorted_by = state.sort_column;
    let settings = state.settings.clone();
    let filter_empty = state.filter_text.is_empty();
    let frame = state.selected_frame().cloned();
    let list_h = ui.available_size().y;
    let stats = state.get_scope_stats();
    if stats.is_empty() {
        if filter_empty {
            centered_message(ui, "No data for this frame");
        } else {
            let area = Rect::from_min_max(ui.cursor(), ui.available().max);
            if EmptyState::nothing_matches(&state.filter_text).show(ui, area) {
                state.filter_text.clear();
            }
        }
        return;
    }
    let row_h = if two_lines { 40.0 } else { 22.0 * s };
    ScrollArea::new((list_h / row_h).floor() * row_h)
        .rows(row_h)
        .auto_shrink(false)
        .keep_gutter()
        .spacing(0.0)
        .inset(0.0)
        .show(ui, |ui| {
            for st in stats {
                let row = ui.allocate(Vec2::new(ui.available_size().x.max(avail_w), row_h));
                if row.max.y < ui.clip_rect().min.y || row.min.y > ui.clip_rect().max.y {
                    continue;
                }
                let budget = scope_budget(&st.name, &settings);
                let hover = ui.contains_pointer(row);
                let thread = st
                    .thread
                    .and_then(|i| frame.as_ref()?.threads.get(i))
                    .map_or("Several", |t| t.name.as_str());
                if hover {
                    let info = format!(
                        "{} · {} calls\n{}\nSelf {} · Total {} · Mean {}\nMax {} · Budget {budget:.2} ms",
                        st.name,
                        group_digits(st.call_count as u64),
                        st.location,
                        duration_text(st.self_time_ms()),
                        duration_text(st.total_time_ms()),
                        duration_text(st.mean_time_ms()),
                        duration_text(st.max_time_ms())
                    );
                    Tooltip::new(format!(
                        "{info}\n{thread} · Self {} ns · Total {} ns\nMean {} ns · Max {} ns",
                        group_digits(st.self_time_ns as u64),
                        group_digits(st.total_time_ns as u64),
                        group_digits(st.mean_time_ns as u64),
                        group_digits(st.max_time_ns as u64)
                    ))
                    .show_for(ui, row);
                }
                let mut p = ui.painter();
                if hover {
                    p.hovered_row(row, 0.0, &style);
                }
                if two_lines {
                    call_in_two_lines(&mut p, row, &style, st, thread, budget);
                    continue;
                }
                let mut x = row.min.x;
                for (ci, &(_, w, right, _)) in columns.iter().enumerate() {
                    if w <= 0.0 {
                        continue;
                    }
                    let cell = Rect::from_min_size(Pos2::new(x, row.min.y), Vec2::new(w, row_h));
                    let font = style.fonts.body;
                    let value = match ci {
                        4 => Some(st.self_time_ms()),
                        5 => Some(st.total_time_ms()),
                        6 => Some(st.mean_time_ms()),
                        7 => Some(st.max_time_ms()),
                        _ => None,
                    };
                    let family = match ci {
                        0 | 2 => FontFamily::Ui,
                        1 => FontFamily::Medium,
                        _ => FontFamily::Mono,
                    };
                    // One column to read: the one that the table is sorted by.
                    let is_quiet = ci > 0 && columns[ci].3 != Some(sorted_by);
                    let color = match value {
                        Some(ms) if ms > budget => time_color(true, tv_loc_col),
                        _ if is_quiet => tv_loc_col,
                        Some(ms) => {
                            let slow = settings.warning_threshold_ms;
                            call_color(ms, budget, slow, style.palette.text)
                        }
                        None => style.palette.text,
                    };
                    let text = match ci {
                        0 => {
                            let room = w - 12.0;
                            let name = short_name(&st.name, |it| {
                                p.measure_text(it, font, None).x <= room
                            });
                            p.elide(name, font, room, Elide::End)
                        }
                        1 => p.elide_family(&st.location, font, w - 18.0, Elide::Middle, family),
                        2 => p.elide(thread, font, w - 10.0, Elide::End),
                        3 => group_digits(st.call_count as u64),
                        _ => value.map(duration_text).unwrap_or_default(),
                    };
                    if (ci == 4 || ci == 5) && frame_ms > 0.0 {
                        let share = (value.unwrap_or_default() / frame_ms).clamp(0.0, 1.0) as f32;
                        let bar = Rect::from_min_size(
                            Pos2::new(cell.max.x - 3.0 - (w - 6.0) * share, cell.min.y + 2.0),
                            Vec2::new((w - 6.0) * share, row_h - 4.0),
                        );
                        p.rect_filled(bar, style.rounding.small, style.palette.hover);
                    }
                    let tw = p.measure_text_family(&text, font, None, family).x;
                    let tx = if right {
                        cell.max.x - tw - 6.0
                    } else {
                        cell.min.x + 6.0
                    };
                    p.paint_mut().push(PaintCmd::PushClip(cell));
                    p.text_family(
                        Pos2::new(tx, text_y(cell, font)),
                        &text,
                        font,
                        color,
                        None,
                        family,
                    );
                    p.paint_mut().push(PaintCmd::PopClip);
                    x += w;
                }
            }
        });
}

/// One call of the table where the panel is narrow: its name has the first line, and its
/// thread and its time the second.
fn call_in_two_lines(
    p: &mut Painter,
    row: Rect,
    style: &Style,
    stats: &ScopeStats,
    thread: &str,
    budget: f64,
) {
    const LINE: f32 = 17.0;
    let (font, palette) = (style.fonts.body, style.palette);
    let left = row.min.x + 6.0;
    let room = row.max.x - 6.0 - left;
    let top = row.min.y + 3.0;
    let name = short_name(&stats.name, |it| p.measure_text(it, font, None).x <= room);
    let name = p.elide(name, font, room, Elide::End);
    p.text(Pos2::new(left, top), &name, font, palette.text, None);
    let ms = stats.total_time_ms();
    let time = duration_text(ms);
    let mono = FontFamily::Mono;
    let width = p.measure_text_family(&time, font, None, mono).x;
    let at = Pos2::new(row.max.x - 6.0 - width, top + LINE);
    let color = time_color(ms > budget, palette.text);
    p.text_family(at, &time, font, color, None, mono);
    let thread = p.elide(thread, font, room - width - 8.0, Elide::End);
    let at = Pos2::new(left, top + LINE);
    p.text(at, &thread, font, palette.text_secondary, None);
}

// ── budget view (redesigned) ────────────────────────────────────────────────

/// The columns of the budget page: the name, the bar, and the numbers after it.
const BUDGET_COLUMNS: [f32; 3] = [106.0, 480.0, 270.0];
/// Of these, the room of "3.91 / 16.67 ms".
const BUDGET_TIME: f32 = 148.0;

/// How much of its budget something took: "8%", or "4.0× the budget".
fn budget_share(ms: f64, limit: f64) -> String {
    match ms / limit {
        share if share <= 1.0 => frame_share(ms, limit),
        share if share < 1.05 => "Just over".into(),
        share => format!("{share:.1}× the budget"),
    }
}

/// A budget bar with a marker at 100%: the bar spans 0..2× budget.
fn budget_bar(
    p: &mut Painter,
    rect: Rect,
    actual: f64,
    budget_ms: f64,
    color: Color,
    s: f32,
    track_bg: Color,
    marker_color: Color,
) {
    let round = Rounding::same(rect.height() * 0.3);
    p.rect_filled(rect, round, track_bg);
    let f = ((actual / (budget_ms * 2.0)).clamp(0.0, 1.0)) as f32;
    if f > 0.005 {
        let fill = Rect::from_min_size(rect.min, Vec2::new(rect.width() * f, rect.height()));
        p.rect_filled(fill, round, color);
    }
    // 100% marker.
    let mx = rect.min.x + rect.width() * 0.5;
    p.line_segment(
        Pos2::new(mx, rect.min.y - 1.0 * s),
        Pos2::new(mx, rect.max.y + 1.0 * s),
        1.0,
        marker_color,
    );
}

fn budget_view(ui: &mut Ui, s: f32, state: &mut ProfilerState) {
    // Scrolled + clipped: on short panels the counter cards used to paint
    // straight over the status bar below.
    let h = ui.available_size().y;
    ScrollArea::new(h)
        .auto_shrink(false)
        .inset(0.0)
        .spacing(0.0)
        .show(ui, |ui| budget_body(ui, s, state));
}

fn budget_body(ui: &mut Ui, s: f32, state: &mut ProfilerState) {
    let Some(frame) = state.selected_frame().cloned() else {
        return;
    };
    let style = ui.style();
    let palette = style.palette;
    let font = style.fonts.body;
    let width = ui.available_size().x;
    let origin = ui.cursor();
    let side = width >= 1120.0;
    let [name_w, bar_w, numbers_w] = BUDGET_COLUMNS;
    let width = width.min(name_w + bar_w + numbers_w);
    let slim = width < 440.0;
    let filter = state.filter_text.to_lowercase();
    let matches = |label: &str| label.to_lowercase().contains(&filter);
    let mut budgets = vec![(
        "Frame",
        frame.duration_ms(),
        state.settings.slow_threshold_ms as f64,
    )];
    for c in budget::FRAME_BUDGET.categories {
        if let Some(ms) = budget::scope_total_ms(&frame, c.scopes) {
            budgets.push((c.name, ms, c.budget_ms));
        }
    }
    budgets.retain(|(name, _, _)| matches(name));
    if !budgets.is_empty() {
        let header = ui.allocate(Vec2::new(width, 22.0));
        let mut p = ui.painter();
        let size = style.fonts.small;
        p.rect_filled(header, 0.0, palette.header);
        p.text_family(
            header.min + Vec2::new(6.0, 4.0),
            "BUDGETS",
            size,
            palette.text_secondary,
            None,
            FontFamily::Mono,
        );
        if !slim {
            let label = "Budget";
            let center = header.center().x + (name_w - numbers_w) * 0.5;
            let half = p.measure_text(label, font, None).x * 0.5;
            p.text(
                Pos2::new(center - half, text_y(header, font)),
                label,
                font,
                palette.text_secondary,
                None,
            );
        }
        let title = "Time / budget";
        let tw = p.measure_text(title, font, None).x;
        p.text(
            Pos2::new(header.max.x - tw - 6.0, text_y(header, font)),
            title,
            font,
            palette.text_secondary,
            None,
        );
    }
    for (name, ms, limit) in &budgets {
        // In a narrow panel the name has a line of its own, then the numbers and the bar.
        let row = ui.allocate(Vec2::new(width, if slim { 54.0 } else { 24.0 }));
        let label = Rect::from_min_size(row.min, Vec2::new(width, 22.0));
        let (from, to) = match slim {
            true => (6.0, 6.0),
            false => (name_w, numbers_w),
        };
        let bar = Rect::from_min_max(
            Pos2::new(row.min.x + from, row.max.y - 16.0),
            Pos2::new(row.max.x - to, row.max.y - 6.0),
        );
        let bar = match slim {
            true => {
                Rect::from_min_max(bar.min + Vec2::new(0.0, 2.0), bar.max - Vec2::new(0.0, 2.0))
            }
            false => bar,
        };
        let mut p = ui.painter();
        p.text(
            label.min + Vec2::new(6.0, 4.0),
            name,
            font,
            palette.text,
            None,
        );
        let ratio = ms / limit;
        let over = ratio > 1.0;
        let status = Palette::invariant_status();
        let color = if over { status.error } else { tone(0).bright };
        budget_bar(
            &mut p,
            bar,
            *ms,
            *limit,
            color,
            s,
            palette.input,
            palette.text,
        );
        if ratio > 2.0 {
            // It goes on beyond the scale, as a bar of the history does.
            let x = bar.max.x - 2.0 * CAP;
            let gap = Rect::from_min_max(Pos2::new(x, bar.min.y), Pos2::new(x + CAP, bar.max.y));
            p.rect_filled(gap, 0.0, palette.window);
        }
        let value = if *ms > 0.0 && *ms < 0.01 {
            format!("<0.01 / {limit:.2} ms")
        } else {
            format!("{ms:.2} / {limit:.2} ms")
        };
        let vw = p
            .measure_text_family(&value, font, None, FontFamily::Mono)
            .x;
        let at = match slim {
            true => label.min + Vec2::new(6.0, 20.0),
            false => Pos2::new(label.max.x - vw - 6.0, text_y(label, font)),
        };
        p.text_family(
            at,
            &value,
            font,
            if over { status.error } else { palette.text },
            None,
            FontFamily::Mono,
        );
        let mut percent = budget_share(*ms, *limit);
        if slim {
            // The words have no room beside the numbers.
            percent = percent.replace(" the budget", "");
        }
        let w = p
            .measure_text_family(&percent, font, None, FontFamily::Medium)
            .x;
        let pos = if slim {
            Pos2::new(label.max.x - 6.0 - w, label.min.y + 20.0)
        } else {
            Pos2::new(label.max.x - BUDGET_TIME - w, text_y(label, font))
        };
        p.text_family(
            pos,
            &percent,
            font,
            if over {
                status.error
            } else {
                palette.text_secondary
            },
            None,
            FontFamily::Medium,
        );
        Tooltip::new(format!(
            "{name}  ·  {}\n{}\nThe line in the middle of the bar is the budget, {limit:.2} ms",
            duration_text(*ms),
            against_budget(*ms, *limit).0
        ))
        .show_for(ui, row);
    }
    let rc = state.latest_render_counters.as_ref();
    let xc = state.latest_resource_counters.as_ref();
    let counters = [
        ("Draw calls", rc.map(|v| v.draw_calls as u64)),
        ("Triangles", rc.map(|v| v.triangles as u64)),
        ("Material changes", rc.map(|v| v.material_changes as u64)),
        ("Visible entities", rc.map(|v| v.visible_entities as u64)),
        ("Entities", xc.map(|v| v.entity_count as u64)),
        ("Meshes", xc.map(|v| v.mesh_count as u64)),
        ("Textures", xc.map(|v| v.texture_count as u64)),
        ("Rigid bodies", xc.map(|v| v.rigid_body_count as u64)),
    ];
    let counters: Vec<_> = counters
        .into_iter()
        .filter(|(label, _)| matches(label))
        .filter_map(|(name, v)| v.map(|value| (name, value)))
        .collect();
    if counters.is_empty() {
        if budgets.is_empty() {
            let rect = Rect::from_min_size(ui.cursor(), Vec2::new(width, 92.0));
            if EmptyState::nothing_matches(&state.filter_text).show(ui, rect) {
                state.filter_text.clear();
            }
            ui.allocate(rect.size());
        }
        return;
    }
    if side && !budgets.is_empty() {
        let start = origin + Vec2::new(width + 16.0, 0.0);
        let room = (ui.available().max.x - start.x).min(700.0);
        let columns = ((room / 140.0) as usize).clamp(2, 4);
        let h = 26.0 + 46.0 * counters.len().div_ceil(columns) as f32;
        let rect = Rect::from_min_size(start, Vec2::new(room, h));
        ui.run_at(
            rect,
            Direction::TopDown,
            Id::new("latest counters"),
            UiOptions {
                padding: Vec2::ZERO,
                spacing: 0.0,
            },
            |ui| counter_cards(ui, &counters, columns),
        );
        if rect.max.y > ui.cursor().y {
            ui.add_space(rect.max.y - ui.cursor().y);
        }
    } else {
        ui.add_space(6.0);
        counter_cards(ui, &counters, ((width / 114.0) as usize).clamp(1, 4));
    }
}

fn counter_cards(ui: &mut Ui, counters: &[(&str, u64)], columns: usize) {
    let style = ui.style();
    let palette = style.palette;
    let font = style.fonts.body;
    let width = ui.available_size().x.min(832.0);
    let header = ui.allocate(Vec2::new(width, 22.0));
    ui.painter().rect_filled(header, 0.0, palette.header);
    ui.painter().text_family(
        header.min + Vec2::new(6.0, 4.0),
        "COUNTERS NOW",
        style.fonts.small,
        palette.text_secondary,
        None,
        FontFamily::Mono,
    );
    ui.add_space(4.0);
    let gap = 6.0;
    let card_w = (width + gap) / columns as f32 - gap;
    for chunk in counters.chunks(columns) {
        let row = ui.allocate(Vec2::new(width, 40.0));
        for (i, (label, value)) in chunk.iter().enumerate() {
            let card = Rect::from_min_size(
                row.min + Vec2::new(i as f32 * (card_w + gap), 0.0),
                Vec2::new(card_w, row.height()),
            );
            let mut p = ui.painter();
            p.rect_filled(card, style.rounding.small, style.read_ground());
            p.text(
                card.min + Vec2::new(6.0, 3.0),
                label,
                font,
                palette.text_secondary,
                None,
            );
            let text = group_digits(*value);
            p.text_family(
                card.min + Vec2::new(6.0, 20.0),
                &text,
                font,
                palette.text,
                None,
                FontFamily::Mono,
            );
        }
        ui.add_space(gap);
    }
}

// ── popups ──────────────────────────────────────────────────────────────────

fn settings_popup(ui: &mut Ui, state: &mut ProfilerState) {
    if !state.show_settings {
        return;
    }
    let settings = &mut state.settings;
    let defaults = ProfilerSettings::default();
    let before = settings.history_capacity;
    dialog_window("Profiler Settings", 500.0)
        .open(&mut state.show_settings)
        .show(ui, |ui| {
            SectionTitle::new("Frame history").first().show(ui);
            for (name, about, value, default, range, step) in [
                (
                    "Frames to keep",
                    "The oldest ones go when there are more.",
                    &mut settings.history_capacity,
                    defaults.history_capacity,
                    100..=10_000,
                    50.0,
                ),
                (
                    "Frames to show",
                    "At most so many bars, and only as many as have room.",
                    &mut settings.max_display_bars,
                    defaults.max_display_bars,
                    50..=500,
                    10.0,
                ),
            ] {
                let unit = "frames";
                let help = format!(
                    "{about}\n{}–{} {unit}",
                    group_digits(*range.start() as u64),
                    group_digits(*range.end() as u64)
                );
                let mut field = *value as i32;
                let response = FormRow::new(name)
                    .max_field(160.0)
                    .help(&help)
                    .reset(
                        (*value != default)
                            .then(|| format!("{} {unit}", group_digits(default as u64))),
                    )
                    .show(ui, |ui| {
                        DragValue::int(&mut field, range)
                            .width(160.0)
                            .unit(unit)
                            .speed(step)
                            .show(ui)
                    });
                *value = if response.reset {
                    default
                } else {
                    field as usize
                };
            }
            SectionTitle::new("Limits").show(ui);
            let presets = [(16.0, 33.33), (5.0, 16.67), (2.0, 6.94)];
            let limits = (settings.warning_threshold_ms, settings.slow_threshold_ms);
            let active = presets
                .iter()
                .position(|&values| values == limits)
                .unwrap_or(presets.len());
            FormRow::new("Preset").show(ui, |ui| {
                let rect = ui.allocate(Vec2::new(
                    ui.available_size().x,
                    ui.style().metrics.control_height,
                ));
                if let Some(i) = segmented_control(
                    ui,
                    "threshold presets",
                    rect,
                    &["30 FPS", "60 FPS", "144 FPS"],
                    active,
                    true,
                ) {
                    (settings.warning_threshold_ms, settings.slow_threshold_ms) = presets[i];
                }
            });
            let slow = settings.warning_threshold_ms;
            let budget = settings.slow_threshold_ms;
            let status = Palette::invariant_status();
            for (name, about, color, value, default, range) in [
                (
                    "Frame budget",
                    "A frame that takes longer is red above this line.",
                    ("Red above it", status.error),
                    &mut settings.slow_threshold_ms,
                    defaults.slow_threshold_ms,
                    (slow + 0.1)..=1000.0,
                ),
                (
                    "Slow call",
                    "The time of a call that takes longer is yellow.",
                    ("Yellow above it", status.warning),
                    &mut settings.warning_threshold_ms,
                    defaults.warning_threshold_ms,
                    0.1..=(budget - 0.1).max(0.1),
                ),
            ] {
                let help = format!("{about}\n{:.2}–{:.2} ms", range.start(), range.end());
                let reset = default.clamp(*range.start(), *range.end());
                let row = FormRow::new(name)
                    .max_field(160.0)
                    .help(&help)
                    .reset((*value != reset).then(|| format!("{reset:.2} ms")))
                    .show(ui, |ui| {
                        sample(ui, color);
                        DragValue::new(value)
                            .width(160.0)
                            .speed(0.1)
                            .range(range)
                            .range_line(true)
                            .unit("ms")
                            .show(ui)
                    });
                if row.reset {
                    *value = reset;
                }
            }
            SectionTitle::new("Lines of the flamegraph").show(ui);
            let row = FormRow::new("Smallest step")
                .help("Two numbers of the ruler are never closer than this.")
                .max_field(160.0)
                .reset((settings.grid_spacing_ms != defaults.grid_spacing_ms).then_some("1 ms"))
                .show(ui, |ui| {
                    ComboBox::new("profiler_grid_major")
                        .selected_text(format!("{} ms", settings.grid_spacing_ms))
                        .width(160.0)
                        .show_ui(ui, |ui| {
                            for v in [0.1f32, 0.5, 1.0, 2.0, 5.0, 10.0] {
                                SelectableValue::new(
                                    &mut settings.grid_spacing_ms,
                                    v,
                                    format!("{v} ms"),
                                )
                                .show(ui);
                            }
                        });
                });
            if row.reset {
                settings.grid_spacing_ms = defaults.grid_spacing_ms;
            }
            let row = FormRow::new("Lines per step")
                .help("The fine lines between two numbers of the ruler.")
                .max_field(160.0)
                .reset((settings.sub_grid_divisions != defaults.sub_grid_divisions).then_some("4"))
                .show(ui, |ui| {
                    let cur = if settings.sub_grid_divisions == 0 {
                        "None".into()
                    } else {
                        settings.sub_grid_divisions.to_string()
                    };
                    ComboBox::new("profiler_grid_sub")
                        .selected_text(cur)
                        .width(160.0)
                        .show_ui(ui, |ui| {
                            for (v, label) in
                                [(0u8, "None"), (2, "2"), (4, "4"), (5, "5"), (10, "10")]
                            {
                                SelectableValue::new(&mut settings.sub_grid_divisions, v, label)
                                    .show(ui);
                            }
                        });
                });
            if row.reset {
                settings.sub_grid_divisions = defaults.sub_grid_divisions;
            }
            ui.add_space(10.0);
            ui.separator();
            ui.row(ui.style().metrics.control_height, |ui| {
                ui.name_next("Reset");
                if Button::new("Reset")
                    .blocked((*settings == defaults).then_some("Already using the defaults"))
                    .show(ui)
                    .clicked
                {
                    *settings = defaults;
                }
                ui.add_space(8.0);
                Label::new("Changes are used and saved at once")
                    .color(ui.style().palette.text_secondary)
                    .show(ui);
            });
        });
    let capacity = settings.history_capacity;
    if before != capacity {
        state.resize_history(capacity);
    }
    if ui.ctx().input.key_pressed(Key::Escape) {
        state.show_settings = false;
    }
}

/// What a limit does, in its own colour, right of its field.
fn sample(ui: &mut Ui, (text, color): (&str, Color)) {
    let font = ui.style().fonts.body;
    let at = ui.cursor() + Vec2::new(160.0 + 32.0, 0.0);
    let row = Rect::from_min_size(at, Vec2::new(160.0, ui.style().metrics.control_height));
    let swatch = Rect::from_center_size(
        Pos2::new(row.min.x + 5.0, row.center().y),
        Vec2::splat(10.0),
    );
    ui.painter().rect_filled(swatch, 2.0, color);
    let at = Pos2::new(swatch.max.x + 6.0, text_y(row, font));
    let quiet = ui.style().palette.text_secondary;
    ui.painter().text(at, text, font, quiet, None);
}

fn info_popup(ui: &mut Ui, state: &mut ProfilerState) {
    if !state.show_info {
        return;
    }
    let mut open = true;
    dialog_window("Profiler Help", 420.0)
        .open(&mut open)
        .show(ui, |ui| {
            SectionTitle::new("Capture").first().show(ui);
            for (key, help) in [
                ("Space", "Pause or resume capture"),
                ("F12", "Toggle profiler visibility"),
            ] {
                ui.row(ui.style().metrics.control_height, |ui| {
                    KeyCaps::new(key).show(ui);
                    Label::new(help).show(ui);
                });
            }
            Label::new("Select a bar to pause. Scroll for older frames. Red is time over the budget, and the time of a slow call is yellow. A bar with a gap at its top is longer than the scale.")
                .show(ui);
            SectionTitle::new("Flamegraph").show(ui);
            Label::new("Click to zoom, drag to move and double-click to fit the frame.").show(ui);
            for (key, help) in [
                ("Ctrl+wheel", "Zoom at the pointer"),
                ("Shift+Left", "Previous call"),
                ("Shift+Right", "Next call"),
                ("F", "Fit frame"),
            ] {
                ui.row(ui.style().metrics.control_height, |ui| {
                    KeyCaps::new(key).show(ui);
                    Label::new(help).show(ui);
                });
            }
            SectionTitle::new("Table").show(ui);
            Label::new("Click a header to sort. Search by the name or the file of a call.").show(ui);
            ui.add_space(10.0);
            if ButtonBar::new()
                .right(Button::new("Close"))
                .show(ui)
                .is_some()
                || ui.ctx().input.key_pressed(Key::Escape)
            {
                state.show_info = false;
            }
        });
    state.show_info &= open;
}

fn tracy_popup(ui: &mut Ui, state: &mut ProfilerState) {
    if !state.show_tracy_popup {
        return;
    }
    let mut open = true;
    dialog_window("Tracy Profiler", 380.0)
        .open(&mut open)
        .show(ui, |ui| {
            let message = if state.tracy_state.is_connected() {
                "Tracy is active. Connect from the Tracy desktop app."
            } else {
                "Build with the tracy feature to connect."
            };
            Label::new(message).show(ui);
            SectionTitle::new("About Tracy").show(ui);
            Label::new("Use Tracy to inspect timings, memory, GPU work and lock contention.")
                .show(ui);
            ui.add_space(10.0);
            if ButtonBar::new()
                .right(Button::new("Close"))
                .show(ui)
                .is_some()
                || ui.ctx().input.key_pressed(Key::Escape)
            {
                state.show_tracy_popup = false;
            }
        });
    state.show_tracy_popup &= open;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zoom_pan_and_resize_stay_in_the_recording() {
        let mut state = ProfilerState::default();
        zoom_about(&mut state, 0.125, 10.0, 200.0, 20.0);
        assert_eq!(effective_view(&state, 200.0, 20.0), (10.0, 0.0));
        zoom_about(&mut state, 2.0, 10.0, 200.0, 20.0);
        assert_eq!(effective_view(&state, 200.0, 20.0), (20.0, 5.0));
        state.flamegraph_pan_ms = -39.0;
        assert_eq!(effective_view(&state, 200.0, 20.0), (20.0, 0.0));
        state.flamegraph_pan_ms = 25.0;
        assert_eq!(effective_view(&state, 200.0, 20.0), (20.0, 10.0));
        assert_eq!(effective_view(&state, 500.0, 20.0), (25.0, 0.0));
    }

    #[test]
    fn small_calls_have_a_nonzero_share_and_a_slow_one_its_colour() {
        assert_eq!(frame_share(0.001, 10.0), "<1%");
        assert_eq!(frame_share(0.0, 10.0), "0%");
        let status = Palette::invariant_status();
        let color = |ms| call_color(ms, 8.0, 4.0, Color::WHITE);
        assert_eq!(color(4.0), Color::WHITE);
        assert_eq!(color(8.0), status.warning);
        assert_eq!(color(8.01), status.error);
        // A budget under the limit for slow calls is the only one that counts.
        assert_eq!(call_color(3.0, 2.0, 4.0, Color::WHITE), status.error);
    }

    #[test]
    fn a_budget_is_a_share_until_it_is_over() {
        assert_eq!(budget_share(1.0, 4.0), "25%");
        assert_eq!(budget_share(4.0, 4.0), "100%");
        assert_eq!(budget_share(65.9, 16.67), "4.0× the budget");
        assert_eq!(budget_share(4.01, 4.0), "Just over");
    }

    #[test]
    fn a_frame_of_the_history_is_wide_enough_to_be_clicked() {
        assert_eq!(bars_in(1264.0, 300, 300), (252, 1264.0 / 252.0));
        assert_eq!(bars_in(200.0, 300, 300).0, 40);
        // A few frames do not fill the row, and the setting is a limit.
        assert_eq!(bars_in(1264.0, 10, 300), (10, 24.0));
        assert_eq!(bars_in(1264.0, 300, 50), (50, 24.0));
    }

    #[test]
    fn stepping_out_of_view_brings_the_frame_to_the_middle() {
        // 40 of 300 are shown, the newest ones.
        assert_eq!(scroll_to_frame(0, 299, 40, 300), 0);
        assert_eq!(scroll_to_frame(0, 260, 40, 300), 0);
        assert_eq!(scroll_to_frame(0, 259, 40, 300), 260 - 239);
        assert_eq!(scroll_to_frame(0, 3, 40, 300), 260);
        assert_eq!(scroll_to_frame(260, 299, 40, 300), 0);
        assert_eq!(scroll_to_frame(0, 5, 10, 10), 0);
    }

    #[test]
    fn trimming_history_keeps_the_frame_under_inspection() {
        let mut state = ProfilerState::default();
        for frame_number in 1..=4 {
            state.push_frame(
                ProfileFrame {
                    frame_number,
                    duration_ns: 1_000_000,
                    threads: vec![],
                    total_scopes: 0,
                    data_size_bytes: 0,
                }
                .into(),
            );
        }
        state.toggle_pause();
        state.selected_frame_index = Some(2);
        state.push_breadcrumb("render".into(), 1.0, 2.0);
        state.resize_history(2);
        assert_eq!(state.selected_frame().map(|f| f.frame_number), Some(3));
        state.toggle_pause();
        assert_eq!(state.selected_frame().map(|f| f.frame_number), Some(4));
        assert!(state.breadcrumb_path.is_empty());
        state.clear();
        assert_eq!(state.cleared_count(), 2);
        state.undo_clear();
        assert_eq!(state.selected_frame().map(|f| f.frame_number), Some(4));
        let next = state.selected_frame().expect("frame").clone();
        state.clear();
        state.push_frame(next);
        state.undo_clear();
        assert_eq!(state.frame_history.len(), 2);
        assert_eq!(state.selected_frame_index, Some(1));
    }

    #[test]
    fn compact_threads_share_one_lane_and_keep_nested_calls() {
        let mut scope = ProfileScope {
            id: String::new(),
            name: "leaf".into(),
            location: "test".into(),
            start_ns: 0,
            duration_ns: 1_000_000,
            depth: 3,
            children: vec![],
        };
        for depth in (0..3).rev() {
            scope = ProfileScope {
                id: String::new(),
                name: format!("outer {depth}").into(),
                location: "test".into(),
                start_ns: 0,
                duration_ns: scope.duration_ns + 1_000_000,
                depth,
                children: vec![scope],
            };
        }
        let mut state = ProfilerState::default();
        for frame_number in 1..=2 {
            state.push_frame(
                ProfileFrame {
                    frame_number,
                    duration_ns: 4_000_000,
                    total_scopes: 4,
                    data_size_bytes: 0,
                    threads: vec![super::super::profiler::data::ProfileThread {
                        name: "main".into(),
                        scopes: vec![scope.clone()],
                        max_depth: 3,
                    }],
                }
                .into(),
            );
        }
        step_frame(&mut state, 0);
        assert!(state.is_paused);
        let frame = state.selected_frame().expect("previous frame");
        assert_eq!(frame.frame_number, 1);
        let calls = frame_calls(frame, &state, true);
        assert_eq!(calls.len(), 4);
        assert!(calls.iter().all(|call| call.y == 0.0));
        assert_eq!(thread_height(3, false, true, LANE), 22.0);
        let full = frame_calls(frame, &state, false);
        assert_eq!(full[3].y, 4.0 * LANE);
        assert!(state
            .get_scope_stats()
            .iter()
            .all(|stat| stat.self_time_ms() == 1.0));
    }

    fn call(name: &str, start_ms: i64, ms: i64, children: Vec<ProfileScope>) -> ProfileScope {
        ProfileScope {
            id: String::new(),
            name: name.into(),
            location: "test".into(),
            start_ns: start_ms * 1_000_000,
            duration_ns: ms * 1_000_000,
            depth: 0,
            children,
        }
    }

    fn thread(
        name: &str,
        scopes: Vec<ProfileScope>,
    ) -> super::super::profiler::data::ProfileThread {
        super::super::profiler::data::ProfileThread {
            name: name.into(),
            scopes,
            max_depth: 1,
        }
    }

    #[test]
    fn showing_a_call_stops_the_recording_and_zooms_to_it() {
        let pass = call("geometry_pass", 10, 20, vec![]);
        let frame = ProfileFrame {
            frame_number: 1,
            duration_ns: 40_000_000,
            total_scopes: 2,
            data_size_bytes: 0,
            threads: vec![thread("renderer", vec![call("render", 0, 40, vec![pass])])],
        };
        let mut state = ProfilerState::default();
        state.push_frame(frame.clone().into());
        state.collapsed_threads.insert("renderer".into());
        let graph = Graph {
            width: 1008.0,
            height: 200.0,
            compact: false,
        };
        let pass = &frame.threads[0].scopes[0].children[0];
        show_call(&mut state, &frame, "renderer", pass, 2.0 * LANE, graph);
        assert!(state.is_paused);
        assert!(state.collapsed_threads.is_empty());
        assert_eq!(state.breadcrumb_path.len(), 1);
        // The call has six tenths of the lanes, in their middle.
        let (zoom, start) = effective_view(&state, graph.content(), 40.0);
        assert!((zoom - 30.0).abs() < 1e-6 && (start - 10.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn the_history_of_frames_has_its_scale_in_a_dock_of_320_px() {
        let rows = 2.0 * 28.0;
        // The dock of 320 px without its tabs, and a panel at the side of the same height.
        assert!(history_height(280.0, rows) >= HISTORY.0);
        assert_eq!(history_height(400.0, rows), HISTORY.1);
        // In the low dock the timeline keeps its lanes, and the history is in the row.
        assert_eq!(history_height(167.0, rows), 0.0);
    }

    #[test]
    fn a_frame_is_named_against_the_budget() {
        assert_eq!(
            against_budget(39.3, 16.7),
            ("22.60 ms over the budget".to_string(), true)
        );
        assert_eq!(against_budget(8.0, 16.7).0, "Within the budget");
        assert_eq!(duration_text(0.4), "0.40 ms");
        assert_eq!(duration_text(17.04), "17.04 ms");
    }

    #[test]
    fn the_budget_keeps_a_quarter_of_the_history() {
        let mut frames = vec![(0, 40.0); 18];
        frames[0].1 = 800.0;
        assert_eq!(history_scale(&frames, 16.0), 40.0);
        // On a slow machine all bars are cut, and the line of the budget can still be read.
        assert_eq!(history_scale(&[(0, 100.0); 18], 16.0), 64.0);
        assert_eq!(history_scale(&[(0, 1.0)], 8.0), 16.0);
        assert_eq!(history_scale(&[], 30.0), 60.0);
        assert_eq!(duration_text(0.0072), "0.01 ms");
        assert_eq!(duration_text(0.000013), "<0.01 ms");
        assert_eq!(duration_text(0.0), "0.00 ms");
    }

    #[test]
    fn a_name_loses_its_module_before_its_end() {
        let fits = |most: usize| move |it: &str| it.len() <= most;
        assert_eq!(short_name("App::render", fits(20)), "App::render");
        assert_eq!(short_name("App::render", fits(8)), "render");
        assert_eq!(short_name("record_crusty", fits(8)), "record_crusty");
    }

    #[test]
    fn a_click_on_the_same_column_turns_its_order() {
        let mut state = ProfilerState::default();
        let order = |state: &ProfilerState| (state.sort_column, state.sort_direction);
        sort_by(&mut state, SortColumn::Name);
        assert_eq!(order(&state), (SortColumn::Name, SortDirection::Descending));
        sort_by(&mut state, SortColumn::Name);
        assert_eq!(order(&state), (SortColumn::Name, SortDirection::Ascending));
        sort_by(&mut state, SortColumn::MaxTime);
        assert_eq!(
            order(&state),
            (SortColumn::MaxTime, SortDirection::Descending)
        );
    }
}
