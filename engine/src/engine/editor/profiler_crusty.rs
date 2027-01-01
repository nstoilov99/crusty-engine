//! Profiler panel rendered with crusty-gui: one bar of tools, a strip with the recorded frames,
//! and below it the chosen frame as a flamegraph, a table or against its budgets. Settings,
//! help and Tracy are windows.

use super::dialogs_crusty::dialog_window;
use super::hints::leave_hints;
use super::widgets::{bar_button, segmented_control, segmented_width};
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::paint::{PaintCmd, Painter};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::widgets::{
    context_menu_for, group_digits, marked_text, paint_chevron, show_tooltip_for, Button,
    ButtonBar, ChevronDirection, ComboBox, DragValue, EmptyState, FormRow, HintStrip, KeyCaps,
    Label, Popup, ScrollArea, SearchField, SectionTitle, SelectableValue, Tooltip,
};
use std::collections::HashMap;

use super::profiler::call_tree::{CallRow, TreeView};
use super::profiler::data::{
    FrameHistoryMode, FrameStatistics, ProfileFrame, ProfileScope, ProfilerSettings, ProfilerState,
    ProfilerView, SortColumn, SortDirection,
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

/// How long a call took. One that is slow, though within its budget, has the sign of a warning
/// before its time: yellow is for what is selected.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pace {
    Fine,
    Slow,
    Over,
}

impl Pace {
    fn of(ms: f64, budget: f64, slow: f32) -> Self {
        match ms {
            _ if ms > budget => Self::Over,
            _ if ms > f64::from(slow) => Self::Slow,
            _ => Self::Fine,
        }
    }
}

/// Of the sign of a slow call, and the gap after it.
const SIGN: f32 = 12.0;
const SIGN_GAP: f32 = 4.0;

/// The time of a call in a column that ends at the right of `cell`. Behind it a bar for its
/// part of the frame.
fn paint_time(ui: &mut Ui, cell: Rect, ms: f64, share: f64, pace: Pace, else_: Color) {
    let style = ui.style();
    let (font, mono) = (style.fonts.body, FontFamily::Mono);
    let sign = ui.ctx().icons.warning;
    let mut p = ui.painter();
    let whole = cell.width() - 6.0;
    let bar = Rect::from_min_max(
        Pos2::new(
            cell.max.x - 3.0 - whole * share.clamp(0.0, 1.0) as f32,
            cell.min.y + 2.0,
        ),
        Pos2::new(cell.max.x - 3.0, cell.max.y - 2.0),
    );
    p.rect_filled(bar, style.rounding.small, style.palette.hover);
    let text = duration_text(ms);
    let left = cell.max.x - 6.0 - p.measure_text_family(&text, font, None, mono).x;
    let color = time_color(pace == Pace::Over, else_);
    let at = Pos2::new(left, text_y(cell, font));
    p.text_family(at, &text, font, color, None, mono);
    if let (Pace::Slow, Some(sign)) = (pace, sign) {
        let center = Pos2::new(left - SIGN_GAP - SIGN * 0.5, cell.center().y);
        let place = Rect::from_center_size(center, Vec2::splat(SIGN));
        p.image(place, sign, Color::WHITE);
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

/// A part of the panel that draws from edge to edge.
const BARE: UiOptions = UiOptions {
    padding: Vec2::ZERO,
    spacing: 0.0,
};

// ── entry point ─────────────────────────────────────────────────────────────

/// Draw the profiler into the dock tab's content rect (physical pixels).
pub fn profiler_panel(
    ui: &mut Ui,
    tab_rect: Rect,
    panel: &mut ProfilerPanel,
    icons: &HashMap<String, TextureId>,
) {
    panel.update();
    let opts = UiOptions {
        padding: Vec2::new(8.0, 0.0),
        spacing: 0.0,
    };
    let id = Id::new("engine_profiler_panel");
    ui.run_at(tab_rect, Direction::TopDown, id, opts, |ui| {
        if !puffin::are_scopes_on() {
            disabled_screen(ui);
            return;
        }
        let state = &mut panel.state;
        let has_space = ui.contains_pointer(tab_rect)
            && ui.ctx().memory.focused_widget.is_none()
            && ui.ctx().input.modifiers.is_empty()
            && ui.ctx().input.key_pressed(Key::Space);
        if has_space {
            state.toggle_pause();
        }
        recording(ui, state, icons, tab_rect.height());
        undo_clear(ui, state, tab_rect);
        settings_popup(ui, state);
        info_popup(ui, state);
        tracy_popup(ui, state);
    });
}

fn recording(
    ui: &mut Ui,
    state: &mut ProfilerState,
    icons: &HashMap<String, TextureId>,
    height: f32,
) {
    let width = ui.available_size().x;
    let row = ui.style().metrics.control_height + 4.0;
    let is_wide = width >= ONE_BAR;
    let bars = if is_wide { row } else { 2.0 * row };
    let strip = strip_height(height - bars, height);
    let graph = Graph {
        width: graph_width(width),
        height: height - bars - strip - RULER,
        has_list: graph_width(width) < width,
    };
    if is_wide {
        ui.row(row, |ui| bar(ui, state, icons, graph));
    } else {
        ui.row(row, |ui| frame_bar(ui, state, icons));
        ui.row(row, |ui| view_bar(ui, state, graph));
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
        return;
    }
    if strip > 0.0 {
        let band = ui.allocate(Vec2::new(width, strip));
        let chart = Rect::from_min_max(
            band.min + Vec2::new(0.0, STRIP_GAPS.0),
            band.max - Vec2::new(0.0, STRIP_GAPS.1),
        );
        frame_strip(ui, state, chart, !is_wide);
    }
    match state.current_view {
        ProfilerView::Flamegraph => flamegraph(ui, state, graph),
        ProfilerView::Table => table_view(ui, state),
        ProfilerView::Budget => budget_view(ui, state),
    }
}

/// From this width on one bar has all tools. A narrower panel, as one at the side of the
/// window, has two: the frame, and how it is shown.
const ONE_BAR: f32 = 880.0;

/// How high the strip of frames is in a low dock and in a higher one, and the gaps above and
/// below it.
const STRIP: (f32, f32) = (32.0, 56.0);
const STRIP_GAPS: (f32, f32) = (2.0, 6.0);
/// Below this height of the panel a dock with its tabs is lower than 340 px.
const LOW: f32 = 310.0;

/// The height of the strip with its gaps, or nothing where two threads would lose their calls
/// for it. `room`: below the bars of a panel that is `height` high.
fn strip_height(room: f32, height: f32) -> f32 {
    let strip = if height < LOW { STRIP.0 } else { STRIP.1 };
    let strip = strip + STRIP_GAPS.0 + STRIP_GAPS.1;
    let two_threads = RULER + 2.0 * (HEADER + LANE + LANE_GAP);
    match room - strip >= two_threads {
        true => strip,
        false => 0.0,
    }
}

/// The room of the lanes, for what is done to them from a bar above them.
#[derive(Clone, Copy)]
struct Graph {
    width: f32,
    height: f32,
    /// The list of calls is at their right.
    has_list: bool,
}

impl Graph {
    /// The width in which the calls are drawn.
    fn content(&self) -> f32 {
        (self.width - LANES_LEFT).max(1.0)
    }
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

// ── bars ────────────────────────────────────────────────────────────────────

/// A key of a bar that is a picture alone.
fn icon_key(icons: &HashMap<String, TextureId>, stem: &str, tip: &str, size: f32) -> Button {
    bar_button(icons.get(stem), "")
        .exact_size(Vec2::splat(size))
        .ghost()
        .tooltip(tip)
}

/// Says what happens now, as Pause in the toolbar does: a dot while frames are recorded, and
/// the lit sign of a pause while they are not. No triangle, which starts the game.
fn pause_key(ui: &mut Ui, state: &mut ProfilerState, icons: &HashMap<String, TextureId>) {
    let size = ui.style().metrics.control_height;
    ui.name_next("pause");
    let key = match state.is_paused {
        true => icon_key(icons, "pause", "Paused\nResume recording (Space)", size).toggled(true),
        false => bar_button(None, "")
            .exact_size(Vec2::splat(size))
            .ghost()
            .tooltip("Recording\nPause (Space)"),
    };
    let response = key.show(ui);
    if !state.is_paused {
        let color = ui.style().palette.text;
        ui.painter()
            .circle_filled(response.rect.center(), 4.0, color);
    }
    if response.clicked {
        state.toggle_pause();
    }
}

const VIEWS: [ProfilerView; 3] = [
    ProfilerView::Flamegraph,
    ProfilerView::Table,
    ProfilerView::Budget,
];
const VIEW_NAMES: [&str; 3] = ["Flamegraph", "Table", "Budget"];

fn views(ui: &mut Ui, state: &mut ProfilerState) {
    let size = ui.style().metrics.control_height;
    let width = segmented_width(ui, &VIEW_NAMES);
    let rect = ui.allocate(Vec2::new(width, size));
    let current = state.current_view as usize;
    if let Some(i) = segmented_control(ui, "profiler_mode", rect, &VIEW_NAMES, current, true) {
        state.current_view = VIEWS[i];
    }
}

/// After Clear, until the new recording has filled the room: the way back, at the middle of
/// the bottom.
fn undo_clear(ui: &mut Ui, state: &mut ProfilerState, panel: Rect) {
    let cleared = state.cleared_count();
    if cleared == 0 {
        return;
    }
    let style = ui.style();
    let font = style.fonts.body;
    let text = format!("Cleared {} frames", group_digits(cleared as u64));
    let button = Button::new("Undo").takes_focus(false).tab_stop();
    let key = button.desired_size(ui);
    let width = ui.painter().measure_text(&text, font, None).x;
    let size = Vec2::new(8.0 + width + 8.0 + key.x + 2.0, key.y + 4.0);
    let center = Pos2::new(panel.center().x, panel.max.y - 8.0 - size.y * 0.5);
    let note = Rect::from_center_size(center, size);
    let mut p = ui.painter();
    p.rect_filled(note, style.rounding.small, style.palette.elevated);
    let at = Pos2::new(note.min.x + 8.0, text_y(note, font));
    p.text(at, &text, font, style.palette.text, None);
    let place = Rect::from_min_size(note.max - key - Vec2::splat(2.0), key);
    ui.name_next("undo clear");
    if button.at(place).show(ui).clicked {
        state.undo_clear();
    }
}

/// The one bar of a wide panel: the frame, how it is shown, and at the right what is found,
/// zoomed and set.
fn bar(ui: &mut Ui, state: &mut ProfilerState, icons: &HashMap<String, TextureId>, graph: Graph) {
    ui.set_spacing(4.0);
    let size = ui.style().metrics.control_height;
    let is_empty = state.frame_history.is_empty();
    pause_key(ui, state, icons);
    frame_steps(ui, state, icons);
    frame_words(ui, state);
    ui.add_space(8.0);
    views(ui, state);

    let is_graph = state.current_view == ProfilerView::Flamegraph && !is_empty;
    let calls = (is_graph && !graph.has_list).then(|| calls_key(ui, state));
    let fit = is_graph.then(|| fit_key(state));
    let budget = budget_key(ui, state);
    let mut right = size + 4.0 + budget.desired_size(ui).x + 4.0;
    for key in calls.iter().chain(&fit) {
        right += key.desired_size(ui).x + 4.0;
    }
    const SEARCH: f32 = 180.0;
    let room = ui.available_size().x - right;
    if is_graph && !state.breadcrumb_path.is_empty() {
        ui.add_space(4.0);
        path(ui, state, graph.content(), room - SEARCH - 20.0);
    }
    let room = ui.available_size().x - right;
    let search = room.clamp(60.0, SEARCH);
    ui.add_space((room - search - 4.0).max(0.0));
    search_field(ui, state, search);
    if let Some(key) = calls {
        calls_button(ui, state, graph, key, false);
    }
    if let Some(key) = fit {
        fit_button(ui, state, key);
    }
    budget_button(ui, state, budget);
    gear(ui, state, icons);
}

/// The first bar of a narrow panel: the frame.
fn frame_bar(ui: &mut Ui, state: &mut ProfilerState, icons: &HashMap<String, TextureId>) {
    ui.set_spacing(4.0);
    let size = ui.style().metrics.control_height;
    pause_key(ui, state, icons);
    frame_steps(ui, state, icons);
    let end = ui.cursor().x + ui.available_size().x - size;
    frame_words(ui, state);
    ui.add_space((end - ui.cursor().x - 4.0).max(0.0));
    gear(ui, state, icons);
}

/// The second one: how it is shown.
fn view_bar(ui: &mut Ui, state: &mut ProfilerState, graph: Graph) {
    ui.set_spacing(4.0);
    let style = ui.style();
    let size = style.metrics.control_height;
    if segmented_width(ui, &VIEW_NAMES) + 160.0 <= ui.available_size().x {
        views(ui, state);
    } else {
        let current = VIEW_NAMES[state.current_view as usize];
        let label = ui
            .painter()
            .measure_text(VIEW_NAMES[0], style.fonts.body, None);
        ui.name_next("view");
        ComboBox::new("profiler_view")
            .width(label.x + ComboBox::chrome_width(&style, size))
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (name, view) in VIEW_NAMES.into_iter().zip(VIEWS) {
                    SelectableValue::new(&mut state.current_view, view, name).show(ui);
                }
            });
    }
    if state.frame_history.is_empty() {
        return;
    }
    if state.current_view != ProfilerView::Flamegraph {
        let room = ui.available_size().x;
        search_field(ui, state, room.min(200.0));
        return;
    }
    // The search is in the list of calls.
    let calls = Button::new("Calls").caret();
    calls_button(ui, state, graph, calls, true);
    let fit = fit_key(state);
    fit_button(ui, state, fit);
    if !state.breadcrumb_path.is_empty() {
        let room = ui.available_size().x;
        path(ui, state, graph.content(), room);
    }
}

fn search_field(ui: &mut Ui, state: &mut ProfilerState, width: f32) {
    let hint = match state.current_view {
        _ if width < 110.0 => "Search",
        ProfilerView::Budget => "Search budgets",
        _ => "Search calls",
    };
    SearchField::new(&mut state.filter_text, hint)
        .name("filter")
        .width(width)
        .show(ui);
}

fn fit_key(state: &ProfilerState) -> Button {
    Button::new("Fit")
        .takes_focus(false)
        .tab_stop()
        .tooltip("Show the whole frame (F)")
        .blocked((!state.user_zoomed).then_some("The whole frame is in view"))
}

fn fit_button(ui: &mut Ui, state: &mut ProfilerState, key: Button) {
    ui.name_next("Fit");
    if key.show(ui).clicked {
        state.reset_flamegraph_view();
    }
}

fn limits_id() -> Id {
    Id::new("profiler limits")
}

fn budget_key(ui: &Ui, state: &ProfilerState) -> Button {
    Button::new(format!("Budget {:.2} ms", state.settings.slow_threshold_ms))
        .caret()
        .open(Popup::is_open(ui, limits_id()))
        .tooltip("How long a frame may take")
}

/// The budget, and below it the fields that change it.
fn budget_button(ui: &mut Ui, state: &mut ProfilerState, key: Button) {
    ui.name_next("frame budget");
    let response = key.show(ui);
    limits_popup(ui, state, response.rect, response.clicked);
}

fn limits_popup(ui: &mut Ui, state: &mut ProfilerState, anchor: Rect, is_clicked: bool) {
    let id = limits_id();
    if is_clicked {
        Popup::toggle(ui, id);
    }
    Popup::new(id, anchor, 340.0).show(ui, |ui| {
        let rect = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, 0.0));
        let opts = UiOptions {
            padding: Vec2::new(8.0, 6.0),
            spacing: 4.0,
        };
        let (_, used) = ui.run_at(rect, Direction::TopDown, id.with("rows"), opts, |ui| {
            limit_rows(ui, &mut state.settings, false)
        });
        ui.allocate(Vec2::new(rect.width(), used.height() + 12.0));
    });
}

/// Opens the settings, where the tools that are needed seldom are, too.
fn gear(ui: &mut Ui, state: &mut ProfilerState, icons: &HashMap<String, TextureId>) {
    let size = ui.style().metrics.control_height;
    ui.name_next("options");
    let key = icon_key(icons, "settings", "Profiler Settings", size).open(state.show_settings);
    if key.show(ui).clicked {
        state.show_settings = !state.show_settings;
    }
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

/// "Frame 1,234 · 28.35 ms", or the time alone where there is no room for more. What is right
/// of it does not move while frames are recorded.
fn frame_words(ui: &mut Ui, state: &mut ProfilerState) {
    let stats = state.frame_statistics();
    let style = ui.style();
    let (font, size) = (style.fonts.body, style.metrics.control_height);
    let most = "Frame 0,000  ·  000.00 ms";
    let most = ui.painter().measure_text(most, font, None).x;
    let room = ui.available_size().x - size - 8.0;
    let Some(frame) = state.selected_frame().cloned() else {
        let place = ui.allocate(Vec2::new(most.min(room), size));
        let at = Pos2::new(place.min.x + 4.0, text_y(place, font));
        let color = style.palette.text_secondary;
        ui.painter().text(at, "No frames", font, color, None);
        return;
    };
    let ms = frame.duration_ms();
    let time = duration_text(ms);
    let number = format!("Frame {}  ·  ", group_digits(frame.frame_number));
    let mut p = ui.painter();
    let mut width = |text: &str| p.measure_text(text, font, None).x;
    let (time_w, number_w) = (width(&time), width(&number));
    let has_number = number_w + time_w <= room;
    let whole = if has_number {
        number_w + time_w
    } else {
        time_w
    };
    let place = ui.allocate(Vec2::new(whole.max(most.min(room)), size));
    let mut at = Pos2::new(place.min.x + 4.0, text_y(place, font));
    let mut p = ui.painter();
    if has_number {
        p.text(at, &number, font, style.palette.text_secondary, None);
        at.x += number_w;
    }
    let is_over = ms > f64::from(state.settings.slow_threshold_ms);
    let color = time_color(is_over, style.palette.text);
    p.text(at, &time, font, color, None);
    if ui.contains_pointer(place) {
        let info = frame_info(&frame, &stats, &state.settings);
        ui.tooltip_for(place, &info);
    }
}

/// The calls that the lanes are zoomed to, each inside the one before. A click goes to one.
/// `most`: how much of its row it takes.
fn path(ui: &mut Ui, state: &mut ProfilerState, content: f32, most: f32) {
    let style = ui.style();
    let font = style.fonts.body;
    let mut go = None;
    ui.set_spacing(0.0);
    let end = ui.cursor().x + most;
    for (i, item) in state.breadcrumb_path.iter().enumerate() {
        let room = (end - ui.cursor().x - 32.0).min(200.0);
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
        let name = painter.elide(name, font, room, Elide::Middle);
        ui.name_next(&format!("scope {i}"));
        let time = duration_text(item.duration_ms);
        let button = Button::new(name).ghost().takes_focus(false).tab_stop();
        if button
            .tooltip(format!("{}\n{time}", item.name))
            .show(ui)
            .clicked
        {
            go = Some(i);
        }
    }
    ui.set_spacing(4.0);
    if let Some(i) = go {
        state.navigate_to_breadcrumb(i, content);
    }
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

// ── strip of frames ─────────────────────────────────────────────────────────

/// The time at the top of the strip: that of the slowest frame, in a round number, and 1.25
/// times the budget when frames come near to it. One hitch does not make all others flat: a bar
/// that is longer than three times what most frames need is cut.
fn strip_scale(display: &[(usize, f64)], budget: f64) -> f64 {
    let mut durations: Vec<_> = display.iter().map(|(_, ms)| *ms).collect();
    durations.sort_unstable_by(f64::total_cmp);
    let Some(&slowest) = durations.last() else {
        return budget * 1.25;
    };
    let most = durations[(durations.len() - 1) * 95 / 100];
    let top = slowest.min(most * 3.0);
    let power = 10f64.powf(top.max(0.01).log10().floor());
    let step = power * if top < 3.0 * power { 0.25 } else { 0.5 };
    let top = (top / step - 1e-6).ceil().max(1.0) * step;
    match top >= budget * 0.5 {
        true => top.max(budget * 1.25),
        false => top,
    }
}

/// How wide one frame of the strip is, with its gap: wide enough to be clicked, and not so
/// wide that a few frames look like blocks.
const BAR: (f32, f32) = (5.0, 24.0);
/// At the right of the strip: its scale.
const SCALE: f32 = 60.0;

/// How many of `total` frames have room in `width`, and how wide each one is.
fn bars_in(width: f32, total: usize, most: usize) -> (usize, f32) {
    let fit = ((width / BAR.0) as usize).max(1);
    let shown = fit.min(most).min(total).max(1);
    (shown, (width / shown as f32).min(BAR.1))
}

/// The frames as bars, the newest at the right, and then the scale. `opens_budget`: no bar has
/// the budget, so its value there opens the fields for it.
fn frame_strip(ui: &mut Ui, state: &mut ProfilerState, strip: Rect, opens_budget: bool) {
    let style = ui.style();
    let palette = style.palette;
    let budget = f64::from(state.settings.slow_threshold_ms);
    let chart = Rect::from_min_max(strip.min, strip.max - Vec2::new(SCALE, 0.0));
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
            let frames = state.frame_history.iter().enumerate();
            let mut all: Vec<_> = frames.map(|(i, f)| (i, f.duration_ms())).collect();
            all.sort_by(|a, b| b.1.total_cmp(&a.1));
            all.truncate(n);
            all
        }
    };

    let scale = strip_scale(&display, budget);
    let y_of = |ms: f64| chart.max.y - (ms / scale).min(1.0) as f32 * chart.height();
    let budget_y = y_of(budget);
    let hints = [
        ("", "Click to choose a frame"),
        ("Wheel", "Older frames"),
        ("Right-click", "Menu"),
    ];
    leave_hints(ui, chart, &hints);
    ui.name_next("frame history");
    let resp = ui.interact(Id::new("profiler_frame_history"), chart);
    let pointer = ui.ctx().input.pointer_pos;
    // The newest one ends at the right edge, also while there are only a few.
    let left = chart.max.x - stride * n as f32;
    let mut hovered_bar = None;
    let mut selected = None;
    let base = tone(0).deep;
    let over = palette.window.lerp(Palette::invariant_status().error, 0.78);
    let mut p = ui.painter();
    p.rect_filled(chart, 0.0, palette.window);
    for (i, &(orig, ms)) in display.iter().enumerate() {
        let x = left + i as f32 * stride;
        let bar = Rect::from_min_max(
            Pos2::new(x, y_of(ms).min(chart.max.y - 2.0)),
            Pos2::new(x + stride - 1.0, chart.max.y),
        );
        let hit = Rect::from_min_max(
            Pos2::new(x, chart.min.y),
            Pos2::new(x + stride, chart.max.y),
        );
        let hover = resp.hovered && pointer.is_some_and(|pt| hit.contains(pt));
        let lit = |color: Color| match hover {
            true => color.lerp(palette.text, 0.18),
            false => color,
        };
        p.rect_filled(bar, 0.0, lit(base));
        if ms > budget {
            let excess = Rect::from_min_max(bar.min, Pos2::new(bar.max.x, budget_y));
            p.rect_filled(excess, 0.0, lit(over));
        }
        if ms > scale {
            // It goes on above the scale: a line, and a gap below it.
            let gap = Rect::from_min_max(
                Pos2::new(bar.min.x, bar.min.y + CAP),
                Pos2::new(bar.max.x, bar.min.y + 2.0 * CAP),
            );
            p.rect_filled(gap, 0.0, palette.window);
        }
        if hover {
            hovered_bar = Some((orig, hit));
        }
        if state.selected_frame_index == Some(orig) {
            selected = Some((orig, bar.center().x));
        }
    }
    let is_on_scale = budget < scale;
    if is_on_scale {
        let mut x = chart.min.x;
        while x < chart.max.x {
            let to = Pos2::new((x + 5.0).min(chart.max.x), budget_y);
            p.line_segment(Pos2::new(x, budget_y), to, 1.0, palette.text);
            x += 8.0;
        }
    }
    strip_labels(
        ui,
        state,
        strip,
        scale,
        is_on_scale.then_some(budget_y),
        opens_budget,
    );
    if let Some((index, x)) = selected {
        let number = state.frame_history[index].frame_number;
        selected_frame(ui, chart, x, state.is_paused.then_some(number));
    }

    if let Some((orig, hit)) = hovered_bar {
        let stats = state.frame_statistics();
        let info = frame_info(&state.frame_history[orig], &stats, &state.settings);
        let text = format!("{info}\nBlue is within the budget, red is over it");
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
    ui.named("frame history", |ui| {
        context_menu_for(ui, "frame history", chart, |ui| strip_menu(ui, state));
    });
}

/// Of the line at the end of a bar that is cut, and of the gap before it.
const CAP: f32 = 2.0;

/// The budget at its line, or with an arrow at the top where the frames are far below it, and
/// the time at the top where that has room.
fn strip_labels(
    ui: &mut Ui,
    state: &mut ProfilerState,
    strip: Rect,
    scale: f64,
    line: Option<f32>,
    opens_budget: bool,
) {
    const LABEL: f32 = 16.0;
    let style = ui.style();
    let (font, palette) = (style.fonts.small, style.palette);
    let left = strip.max.x - SCALE + 6.0;
    let center = line.unwrap_or(strip.min.y);
    let top = (center - LABEL * 0.5).clamp(strip.min.y, strip.max.y - LABEL);
    let label = Rect::from_min_max(Pos2::new(left, top), Pos2::new(strip.max.x, top + LABEL));
    let budget = state.settings.slow_threshold_ms;
    if opens_budget {
        ui.name_next("frame budget");
        let hit = Rect::from_center_size(label.center(), Vec2::new(label.width(), 22.0));
        let response = ui.interact(Id::new("budget of the strip"), hit);
        if response.hovered {
            let hover = palette.hover;
            ui.painter().rect_filled(label, style.rounding.small, hover);
        }
        limits_popup(ui, state, hit, response.clicked);
    }
    let mut at = Pos2::new(label.min.x + 2.0, text_y(label, font));
    let mut p = ui.painter();
    if line.is_none() {
        let tip = Pos2::new(at.x + 3.0, label.center().y);
        let up = ChevronDirection::Up;
        paint_chevron(p.paint_mut(), tip, 3.0, 1.5, up, palette.text);
        at.x += 9.0;
    }
    let text = match line {
        Some(_) => format!("{budget:.2} ms"),
        // There is the arrow, too.
        None => format!("{} ms", (budget * 10.0).round() / 10.0),
    };
    p.text(at, &text, font, palette.text, None);
    if label.min.y - strip.min.y >= LABEL {
        let row = Rect::from_min_size(strip.min, Vec2::new(1.0, LABEL));
        let at = Pos2::new(left + 2.0, text_y(row, font));
        let text = format!("{} ms", (scale * 100.0).round() / 100.0);
        p.text(at, &text, font, palette.text_secondary, None);
    }
    let about =
        format!("Frame budget: {budget:.2} ms\nA frame that takes longer is red above this line");
    ui.tooltip_for(label, &about);
}

/// The line through the frame that is chosen. While frames are recorded that is always the
/// newest one, whose number would only flicker.
fn selected_frame(ui: &mut Ui, chart: Rect, x: f32, number: Option<u64>) {
    let style = ui.style();
    let (font, mono) = (style.fonts.small, FontFamily::Mono);
    let yellow = Palette::invariant_selection().outline;
    let x = (x - 1.0).round().clamp(chart.min.x, chart.max.x - 2.0);
    let mut p = ui.painter();
    let line = Rect::from_min_max(Pos2::new(x, chart.min.y), Pos2::new(x + 2.0, chart.max.y));
    p.rect_filled(line, 0.0, yellow);
    let Some(number) = number else {
        return;
    };
    let text = group_digits(number);
    let size = p.measure_text_family(&text, font, None, mono);
    let cap = Vec2::new(size.x + 6.0, 13.0);
    let left = (x + 1.0 - cap.x * 0.5).clamp(chart.min.x, chart.max.x - cap.x);
    let cap = Rect::from_min_size(Pos2::new(left, chart.min.y), cap);
    p.rect_filled(cap, style.rounding.small, yellow);
    let at = cap.center() - size * 0.5;
    p.text_family(at, &text, font, style.palette.input, None, mono);
}

fn strip_menu(ui: &mut Ui, state: &mut ProfilerState) {
    if ui.menu_item("Go to Slowest Frame") {
        let frames = state.frame_history.iter().enumerate();
        if let Some((index, _)) = frames.max_by_key(|(_, frame)| frame.duration_ns) {
            step_frame(state, index);
        }
    }
    let mut is_sorted = state.frame_history_mode == FrameHistoryMode::Slowest;
    if ui.menu_check("Slowest First", None, &mut is_sorted) {
        state.frame_history_scroll = 0;
        state.frame_history_mode = match is_sorted {
            true => FrameHistoryMode::Slowest,
            false => FrameHistoryMode::Live,
        };
        state.is_paused |= is_sorted;
        state.shows_selected_frame = !is_sorted;
    }
    ui.separator();
    ui.name_next("Clear");
    if ui.menu_item("Clear Recorded Frames") {
        state.clear();
    }
}

/// How many frames the strip leaves out at its end, so that frame `index` of `total` is one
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
fn frame_steps(ui: &mut Ui, state: &mut ProfilerState, icons: &HashMap<String, TextureId>) {
    let size = ui.style().metrics.control_height;
    let index = state.selected_frame_index;
    let previous = index.and_then(|index| index.checked_sub(1));
    let next = index.map(|index| index + 1);
    let next = next.filter(|next| *next < state.frame_history.len());
    for (icon, name, to, why) in [
        (
            "arrow-left",
            "Previous frame",
            previous,
            "This is the first frame",
        ),
        (
            "arrow-right",
            "Next frame",
            next,
            "This is the newest frame",
        ),
    ] {
        ui.name_next(name);
        let key = icon_key(icons, icon, name, size).blocked(to.is_none().then_some(why));
        if key.show(ui).clicked {
            if let Some(to) = to {
                step_frame(state, to);
            }
        }
    }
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
    /// The sign of a slow call.
    warning: Option<TextureId>,
    filter: String,
    pointer: Option<Pos2>,
    selected: Option<(String, f64)>,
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

/// The row with the name of a thread, one row of its calls, and the gap below them.
const HEADER: f32 = 22.0;
const LANE: f32 = 22.0;
const LANE_GAP: f32 = 4.0;
const RULER: f32 = 18.0;
/// Left of the time 0.
const LANES_LEFT: f32 = 8.0;

/// Where a thread is in the flamegraph.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lane {
    /// Of its name, from the top of the first one.
    y: f32,
    /// How many rows of its calls are shown, and how many have no room.
    rows: usize,
    more: usize,
}

impl Lane {
    fn height(&self) -> f32 {
        HEADER + self.rows as f32 * LANE + LANE_GAP
    }

    /// The top of the calls that have `depth` others around them.
    fn row(&self, depth: usize) -> f32 {
        self.y + HEADER + depth as f32 * LANE
    }
}

/// Every open thread has its first row at any height, and the deeper ones share what room is
/// left, one after the other. Those that the user has unfolded have all.
fn lanes(frame: &ProfileFrame, state: &ProfilerState, height: f32) -> Vec<Lane> {
    let all = |thread: &super::profiler::ProfileThread| {
        let is_open = !state.collapsed_threads.contains(&thread.name) && !thread.scopes.is_empty();
        if is_open {
            thread.max_depth + 1
        } else {
            0
        }
    };
    let mut lanes: Vec<_> = frame
        .threads
        .iter()
        .map(|thread| {
            let all = all(thread);
            let rows = match state.unfolded_threads.contains(&thread.name) {
                true => all,
                false => all.min(1),
            };
            Lane {
                y: 0.0,
                rows,
                more: all - rows,
            }
        })
        .collect();
    let mut room = height - lanes.iter().map(Lane::height).sum::<f32>();
    while room >= LANE && lanes.iter().any(|lane| lane.more > 0) {
        for lane in lanes.iter_mut().filter(|lane| lane.more > 0) {
            if room >= LANE {
                (lane.rows, lane.more) = (lane.rows + 1, lane.more - 1);
                room -= LANE;
            }
        }
    }
    let mut y = 0.0;
    for lane in &mut lanes {
        lane.y = y;
        y += lane.height();
    }
    lanes
}

struct Call<'a> {
    /// Its index in the frame.
    thread: usize,
    depth: usize,
    scope: &'a ProfileScope,
}

/// The calls that the search finds, or all of them: thread by thread, each before those in it.
fn frame_calls<'a>(frame: &'a ProfileFrame, filter: &str) -> Vec<Call<'a>> {
    fn visit<'a>(
        calls: &mut Vec<Call<'a>>,
        (thread, depth): (usize, usize),
        scopes: &'a [ProfileScope],
        query: &str,
    ) {
        for scope in scopes {
            if scope.matches_filter(query) {
                calls.push(Call {
                    thread,
                    depth,
                    scope,
                });
            }
            visit(calls, (thread, depth + 1), &scope.children, query);
        }
    }
    let query = filter.to_lowercase();
    let mut calls = Vec::new();
    for (thread, it) in frame.threads.iter().enumerate() {
        visit(&mut calls, (thread, 0), &it.scopes, &query);
    }
    calls
}

/// Opens the thread of a call, and its deeper rows if the call is in one that has no room, and
/// scrolls to it. `height`: of the lanes.
fn reveal(state: &mut ProfilerState, frame: &ProfileFrame, call: &Call, height: f32) {
    let name = &frame.threads[call.thread].name;
    state.collapsed_threads.remove(name);
    if lanes(frame, state, height)[call.thread].rows <= call.depth {
        state.unfolded_threads.insert(name.clone());
    }
    let y = lanes(frame, state, height)[call.thread].row(call.depth);
    state.scroll_offset_y = (y - height * 0.5).max(0.0);
}

fn frame_share(duration: f64, total: f64) -> String {
    let percent = 100.0 * duration / total.max(1e-6);
    if percent > 0.0 && percent < 1.0 {
        "<1%".into()
    } else {
        format!("{}%", group_digits(percent.round() as u64))
    }
}

/// Zooms the lanes to one call and stops the recording.
fn show_call(state: &mut ProfilerState, frame: &ProfileFrame, call: &Call, graph: Graph) {
    let (begin, _) = frame_range(frame);
    let start = (call.scope.start_ns - begin) as f64 / 1e6;
    state.is_paused = true;
    state.breadcrumb_path.clear();
    state.push_breadcrumb(call.scope.name.to_string(), start, call.scope.duration_ms());
    state.navigate_to_breadcrumb(0, graph.content());
    reveal(state, frame, call, graph.height);
}

/// The bar in the colour of a thread, before its name.
fn thread_mark(p: &mut Painter, row: Rect, thread: usize) {
    let mark = Rect::from_min_max(
        row.min + Vec2::new(0.0, 4.0),
        Pos2::new(row.min.x + 3.0, row.max.y - 4.0),
    );
    p.rect_filled(mark, 1.0, tone(thread).bright);
}

fn calls_of_thread(name: &str, count: usize) -> String {
    let word = if count == 1 { "call" } else { "calls" };
    format!("{name} · {} {word}", group_digits(count as u64))
}

/// All calls of the frame, those of one thread together, the longest first. `is_popup`: below
/// a button that has their number. Returns whether one was chosen.
fn call_list(
    ui: &mut Ui,
    state: &mut ProfilerState,
    frame: &ProfileFrame,
    graph: Graph,
    is_popup: bool,
) -> bool {
    const ROW: f32 = 24.0;
    const TIME: f32 = 92.0;
    const SHARE: f32 = 44.0;
    let mut calls = frame_calls(frame, &state.filter_text);
    calls.sort_by_key(|c| (c.thread, std::cmp::Reverse(c.scope.duration_ns)));
    let style = ui.style();
    let (font, p) = (style.fonts.body, style.palette);
    let (begin, _) = frame_range(frame);
    let ms = frame.duration_ms().max(1e-6);
    let header = ui.allocate(Vec2::new(ui.available_size().x, RULER.max(ROW - 4.0)));
    {
        let (small, quiet) = (style.fonts.small, p.text_secondary);
        let y = text_y(header, small);
        let mut painter = ui.painter();
        if !is_popup {
            let heading = format!("{} CALLS", group_digits(calls.len() as u64));
            let at = Pos2::new(header.min.x + 8.0, y);
            painter.text_family(at, &heading, small, quiet, None, FontFamily::Mono);
        }
        let of = "of frame";
        let w = painter.measure_text(of, small, None).x;
        let at = Pos2::new(header.max.x - ScrollArea::GUTTER - 6.0 - w, y);
        painter.text(at, of, small, quiet, None);
    }
    if calls.is_empty() {
        let rect = Rect::from_min_max(ui.cursor(), ui.available().max);
        if EmptyState::nothing_matches(&state.filter_text).show(ui, rect) {
            state.filter_text.clear();
        }
        return false;
    }
    let mut zoomed = false;
    let query = state.filter_text.clone();
    let room = ui.available_size().y.max(0.0);
    ScrollArea::new((room / ROW).floor() * ROW)
        .rows(ROW)
        .auto_shrink(false)
        .inset(0.0)
        .spacing(0.0)
        .keep_gutter()
        .show(ui, |ui| {
            let mut thread = None;
            for (i, call) in calls.iter().enumerate() {
                if thread != Some(call.thread) {
                    thread = Some(call.thread);
                    let row = ui.allocate(Vec2::new(ui.available_size().x, ROW));
                    let count = calls.iter().filter(|it| it.thread == call.thread).count();
                    let text = calls_of_thread(&frame.threads[call.thread].name, count);
                    let mut painter = ui.painter();
                    thread_mark(&mut painter, row, call.thread);
                    let at = Pos2::new(row.min.x + 8.0, text_y(row, font));
                    painter.text(at, &text, font, p.text_secondary, None);
                }
                let row = ui.allocate(Vec2::new(ui.available_size().x, ROW));
                if row.max.y < ui.clip_rect().min.y || row.min.y >= ui.clip_rect().max.y {
                    continue;
                }
                let scope = call.scope;
                let duration = scope.duration_ms();
                let start = (scope.start_ns - begin) as f64 / 1e6;
                let budget = scope_budget(&scope.name, &state.settings);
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
                    painter.row_focus_ring(row, style.rounding.small, &style);
                }
                let share = frame_share(duration, ms);
                let y = text_y(row, font);
                let end = row.max.x - 6.0;
                let w = painter.measure_text(&share, font, None).x;
                let at = Pos2::new(end - w, y);
                painter.text(at, &share, font, p.text_secondary, None);
                let time = Rect::from_min_max(
                    Pos2::new(end - SHARE - TIME, row.min.y),
                    Pos2::new(end - SHARE, row.max.y),
                );
                let left = row.min.x + 16.0;
                let room = (time.min.x - SIGN - SIGN_GAP - left).max(0.0);
                let name = short_name(&scope.name, |it| {
                    painter.measure_text(it, font, None).x <= room
                });
                let name = painter.elide(name, font, room, Elide::Middle);
                marked_text(ui, Pos2::new(left, y), &name, &query, font, p.text);
                let pace = Pace::of(duration, budget, state.settings.warning_threshold_ms);
                paint_time(ui, time, duration, duration / ms, pace, p.text);
                let tip = format!(
                    "{}\n{} on {}, {share} of the frame\n{}  ·  Budget {budget:.2} ms\n{}\nClick to zoom to it",
                    scope.name,
                    duration_text(duration),
                    frame.threads[call.thread].name,
                    pace_words(duration, budget, pace),
                    scope.location,
                );
                Tooltip::new(tip).show_for(ui, row);
                if r.clicked {
                    show_call(state, frame, call, graph);
                    zoomed = true;
                }
            }
        });
    zoomed
}

/// Why a call has a sign or is red.
fn pace_words(ms: f64, budget: f64, pace: Pace) -> String {
    match pace {
        Pace::Slow => "Slow, but within the budget".into(),
        _ => against_budget(ms, budget).0,
    }
}

fn flamegraph(ui: &mut Ui, state: &mut ProfilerState, graph: Graph) {
    let area = Rect::from_min_max(ui.cursor(), ui.available().max);
    let hints = [
        ("", "Click to zoom to a call"),
        ("F", "Fit"),
        ("", "Drag to pan"),
        ("Ctrl+Wheel", "Zoom"),
        ("Shift+←/→", "Step through calls"),
    ];
    leave_hints(ui, area, &hints);
    let Some(frame) = state.selected_frame().cloned() else {
        return;
    };
    let left = Rect::from_min_size(area.min, Vec2::new(graph.width, area.height()));
    let id = Id::new("flamegraph");
    ui.run_at(left, Direction::TopDown, id, BARE, |ui| {
        timeline(ui, state, &frame)
    });
    if graph.has_list {
        let right = Rect::from_min_max(Pos2::new(left.max.x + 8.0, area.min.y), area.max);
        ui.run_at(right, Direction::TopDown, Id::new("calls"), BARE, |ui| {
            call_list(ui, state, &frame, graph, false)
        });
    }
    ui.allocate(area.size());
}

/// The key for the list of all calls of the frame.
fn calls_key(ui: &Ui, state: &ProfilerState) -> Button {
    let count = state
        .selected_frame()
        .map_or(0, |frame| match state.filter_text.as_str() {
            "" => frame.total_scopes,
            text => frame_calls(frame, text).len(),
        });
    Button::new(format!("{} Calls", group_digits(count as u64)))
        .caret()
        .open(Popup::is_open(ui, Id::new("all calls")))
        .blocked((count == 0).then_some("No matching calls in this frame"))
}

/// `has_search`: in a panel whose bar has no room for the field.
fn calls_button(
    ui: &mut Ui,
    state: &mut ProfilerState,
    graph: Graph,
    key: Button,
    has_search: bool,
) {
    let id = Id::new("all calls");
    ui.name_next("show calls");
    let r = key
        .tooltip("Find a call and zoom to it")
        .open(Popup::is_open(ui, id))
        .show(ui);
    if r.clicked {
        Popup::toggle(ui, id);
        state.is_paused = true;
    }
    let Some(frame) = state.selected_frame().cloned() else {
        return;
    };
    let mut zoomed = false;
    // In the panel, not over what is beside or below it, as long as it can be read there.
    let room = ui.clip_rect().max.y - r.rect.max.y - 14.0;
    let height = room.clamp(166.0, 310.0);
    Popup::new(id, r.rect, 400.0).show(ui, |ui| {
        if has_search {
            let width = ui.available_size().x;
            SearchField::new(&mut state.filter_text, "Search calls")
                .name("filter")
                .width(width)
                .request_focus(r.clicked)
                .show(ui);
        }
        let rect = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, height));
        zoomed = ui
            .run_at(rect, Direction::TopDown, Id::new("calls"), BARE, |ui| {
                call_list(ui, state, &frame, graph, true)
            })
            .0;
        ui.allocate(rect.size());
    });
    if zoomed {
        Popup::close(ui, id);
    }
}

fn timeline(ui: &mut Ui, state: &mut ProfilerState, frame: &ProfileFrame) {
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

    let whole = Rect::from_min_max(ui.cursor(), ui.available().max);
    let axis_rect = Rect::from_min_size(whole.min, Vec2::new(whole.width(), RULER));
    let content = Rect::from_min_max(Pos2::new(whole.min.x, axis_rect.max.y), whole.max);
    if content.height() < LANE {
        return;
    }
    ui.allocate(whole.size());

    let lanes = lanes(frame, state, content.height());
    let total_h = lanes.last().map_or(0.0, |lane| lane.y + lane.height());
    let max_scroll = (total_h - content.height()).max(0.0);
    state.scroll_offset_y = state.scroll_offset_y.clamp(0.0, max_scroll);

    let width = (content.width() - LANES_LEFT).max(1.0);
    // Scope timestamps are absolute; normalize to the earliest scope start
    // across threads and auto-fit to the actual span.
    let (t0_ns, time_range) = frame_range(frame);
    let (zoom, start_ms) = effective_view(state, width, time_range);

    ui.name_next("flame graph");
    let resp = ui.interact(Id::new("fg_content"), content);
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
        origin_x: content.min.x + LANES_LEFT,
        zoom,
        start_ms,
        t0_ns,
        content,
        settings: state.settings.clone(),
        warning: ui.ctx().icons.warning,
        filter: state.filter_text.to_lowercase(),
        pointer: if resp.hovered { pointer } else { None },
        selected: state
            .breadcrumb_path
            .last()
            .map(|b| (b.name.clone(), b.start_ms)),
    };

    let mut hovered: Option<HoveredScope> = None;
    let mut headers: Vec<(Rect, String)> = Vec::new();
    let mut folds: Vec<(Rect, String)> = Vec::new();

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
    ui.ctx_mut().paint.push(PaintCmd::PushClip(content));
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
        let top = content.min.y - state.scroll_offset_y;
        for (index, (thread, lane)) in frame.threads.iter().zip(&lanes).enumerate() {
            let header = Rect::from_min_size(
                Pos2::new(content.min.x, top + lane.y),
                Vec2::new(content.width(), HEADER),
            );
            let collapsed = state.collapsed_threads.contains(&thread.name);
            if header.max.y >= content.min.y && header.min.y <= content.max.y {
                p.rect_filled(header, 0.0, fg_thread_header);
                thread_mark(&mut p, header, index);
                paint_chevron(
                    p.paint_mut(),
                    Pos2::new(header.min.x + 14.0, header.center().y),
                    4.0,
                    1.5,
                    ChevronDirection::disclosure(!collapsed),
                    fg_thread_text,
                );
                let label = calls_of_thread(&thread.name, thread.scope_count());
                let label = p.elide(&label, font, header.width() - 24.0, Elide::Middle);
                let at = Pos2::new(header.min.x + 24.0, text_y(header, font));
                let end = at.x + p.text(at, &label, font, fg.text, None).x;
                let is_unfolded = state.unfolded_threads.contains(&thread.name);
                let fold = match lane.more {
                    0 if is_unfolded && max_scroll > 0.0 => Some("Fewer rows".to_string()),
                    0 => None,
                    1 => Some("+1 row".to_string()),
                    more => Some(format!("+{more} rows")),
                };
                if let Some(fold) = fold {
                    folds.push((
                        Rect::from_min_max(Pos2::new(end + 8.0, header.min.y), header.max),
                        fold,
                    ));
                }
            }
            headers.push((header, thread.name.clone()));
            draw_scopes(
                &mut p,
                &fg,
                tone(index),
                &thread.scopes,
                top + lane.row(0),
                lane.rows,
                false,
                &mut hovered,
            );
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
                    Pos2::new(x, axis_rect.max.y - 6.0),
                    Pos2::new(x, axis_rect.max.y),
                    1.0,
                    ax_tick,
                );
                let label = fmt_axis(t, spacing);
                let label_x = (x + 3.0)
                    .min(axis_rect.max.x - p.measure_text(&label, style.fonts.small, None).x - 4.0);
                p.text(
                    Pos2::new(label_x, text_y(axis_rect, style.fonts.small)),
                    &label,
                    style.fonts.small,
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

    for (room, label) in folds {
        let name = headers
            .iter()
            .find(|(header, _)| header.min.y == room.min.y)
            .map(|(_, name)| name.clone())
            .unwrap_or_default();
        fold_button(ui, state, room, &name, &label);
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
    let is_click = resp.clicked && drag_total < 4.0;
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
            step_scope(state, frame, right, width, content.height());
        } else if left || right {
            let delta = visible * 0.1 * if left { -1.0 } else { 1.0 };
            state.flamegraph_pan_ms = start_ms + delta;
            state.flamegraph_zoom = zoom;
            state.user_zoomed = true;
        }
        if up || down {
            let delta = 2.0 * LANE * if up { -1.0 } else { 1.0 };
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
        let nearby: Vec<_> = frame_calls(frame, &state.filter_text)
            .into_iter()
            .filter(|call| {
                let lane = lanes[call.thread];
                let top = lane.row(call.depth);
                let start = (call.scope.start_ns - t0_ns) as f64 / 1e6;
                let ms = call.scope.duration_ms();
                let around = if ms * zoom < 22.0 { 11.0 / zoom } else { 0.0 };
                call.depth < lane.rows
                    && (top..top + LANE).contains(&y)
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
            Pos2::new(pt.x, pt.y - LANE),
            Pos2::new(pt.x + 1.0, pt.y + LANE),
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

/// "+5 rows" after the name of a thread: the calls that have no room.
fn fold_button(ui: &mut Ui, state: &mut ProfilerState, room: Rect, thread: &str, label: &str) {
    let tip = match state.unfolded_threads.contains(thread) {
        true => "Fold the deeper calls",
        false => "Show the calls inside these",
    };
    let button = Button::new(label).ghost().takes_focus(false).tab_stop();
    let button = button
        .text_color(ui.style().palette.text_secondary)
        .tooltip(tip);
    let size = Vec2::new(button.desired_size(ui).x, room.height());
    ui.name_next(&format!("rows of {thread}"));
    if button
        .at(Rect::from_min_size(room.min, size))
        .show(ui)
        .clicked
        && !state.unfolded_threads.remove(thread)
    {
        state.unfolded_threads.insert(thread.to_string());
    }
}

/// The calls of one row, and below them as many `rows` as the thread has.
#[allow(clippy::too_many_arguments)]
fn draw_scopes(
    p: &mut Painter,
    fg: &FgCtx,
    hue: super::theme::Hue,
    scopes: &[ProfileScope],
    y: f32,
    rows: usize,
    ancestor_match: bool,
    hovered: &mut Option<HoveredScope>,
) {
    if rows == 0 || y > fg.content.max.y {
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
            Pos2::new(right.max(start + 1.0), y + LANE - 2.0),
        );
        if rect.max.y >= fg.content.min.y {
            let budget = scope_budget(&scope.name, &fg.settings);
            let pace = match group.len() {
                1 => Pace::of(duration, budget, fg.settings.warning_threshold_ms),
                _ => Pace::Fine,
            };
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
                        pace_words(duration, budget, pace),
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
            } else if pace == Pace::Over {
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
                let sign = fg.warning.filter(|_| pace == Pace::Slow && !faded);
                let sign_w = sign.map_or(0.0, |_| SIGN + SIGN_GAP);
                if used + sign_w + time_w <= room {
                    let x = at.x + used;
                    if let Some(sign) = sign {
                        let place = Rect::from_center_size(
                            Pos2::new(x + SIGN * 0.5, rect.center().y),
                            Vec2::splat(SIGN),
                        );
                        p.image(place, sign, Color::WHITE);
                    }
                    let is_over = pace == Pace::Over && !faded;
                    if is_over {
                        // Red on the tone of a bar would be hard to read.
                        let min = Pos2::new(x - 4.0, rect.min.y + 2.0);
                        let max = Pos2::new(x + time_w + 4.0, rect.max.y - 2.0);
                        p.rect_filled(Rect::from_min_max(min, max), 2.0, fg.background);
                    }
                    let at = Pos2::new(x + sign_w, at.y);
                    p.text(at, &time, fg.font, time_color(is_over, color), None);
                }
                p.paint_mut().push(PaintCmd::PopClip);
                if fg.selected.as_ref().is_some_and(|(name, start)| {
                    name == &*scope.name && *start == (scope.start_ns - fg.t0_ns) as f64 / 1e6
                }) {
                    p.rect_stroke(rect, 2.0, 1.5, Palette::invariant_selection().outline);
                }
            }
        }
        for item in group {
            let matched =
                ancestor_match || (!fg.filter.is_empty() && item.matches_filter(&fg.filter));
            draw_scopes(
                p,
                fg,
                hue,
                &item.children,
                y + LANE,
                rows - 1,
                matched,
                hovered,
            );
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
) {
    let mut order = frame_calls(frame, &state.filter_text);
    order.retain(|call| {
        let thread = &frame.threads[call.thread].name;
        !state.collapsed_threads.contains(thread)
    });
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
    let scope = order[i].scope;
    state.is_paused = true;
    state.breadcrumb_path.clear();
    state.push_breadcrumb(scope.name.to_string(), at(scope), scope.duration_ms());
    state.navigate_to_breadcrumb(0, width);
    reveal(state, frame, &order[i], height);
}

/// A click on the head of a column: the other way round if it is that column already.
fn sort_by(state: &mut ProfilerState, key: SortColumn) {
    let is_down = state.sort_direction == SortDirection::Descending;
    state.sort_direction = match state.sort_column == key && is_down {
        true => SortDirection::Ascending,
        false => SortDirection::Descending,
    };
    state.sort_column = key;
}

// ── table view ──────────────────────────────────────────────────────────────

/// Of the name of a call, as most: the numbers stand near it.
const NAME: f32 = 360.0;
/// Of a time, and of the number of calls.
const TIME: f32 = 108.0;
const COUNT: f32 = 64.0;
/// What a call has more at its left than the one around it.
const INDENT: f32 = 14.0;

/// The columns of a table that is `width` wide: what it says, its width, whether it ends at the
/// right, and the order that a click on it makes. Those without a width have no room. What is
/// left goes to the place in the source, at the end.
fn table_columns(width: f32, repeats: bool) -> [(&'static str, f32, bool, SortColumn); 7] {
    let when = |is_shown: bool, wide: f32| if is_shown { wide } else { 0.0 };
    let own = when(width >= 440.0, TIME);
    let calls = when(width >= 520.0, COUNT);
    let more = when(repeats && width >= 860.0, TIME);
    let room = width - TIME - own - calls - 2.0 * more;
    let name = room.min(NAME);
    let location = when(room - name >= 140.0, room - name);
    [
        ("Name", name, false, SortColumn::Name),
        ("Total", TIME, true, SortColumn::TotalTime),
        ("Self", own, true, SortColumn::SelfTime),
        ("Calls", calls, true, SortColumn::CallCount),
        ("Mean", more, true, SortColumn::MeanTime),
        ("Max", more, true, SortColumn::MaxTime),
        ("Location", location, false, SortColumn::Location),
    ]
}

fn table_view(ui: &mut Ui, state: &mut ProfilerState) {
    let Some(frame) = state.selected_frame().cloned() else {
        return;
    };
    let style = ui.style();
    let query = state.filter_text.to_lowercase();
    let threads = TreeView {
        query: &query,
        folded: &state.folded_calls,
        sort: (state.sort_column, state.sort_direction),
    }
    .rows(&frame);
    let width = (ui.available_size().x - ScrollArea::GUTTER).max(1.0);
    let rows = threads.iter().flat_map(|it| &it.rows);
    let columns = table_columns(width, rows.clone().any(|it| it.calls > 1));
    table_header(ui, state, width, &columns);
    if threads.is_empty() {
        if query.is_empty() {
            centered_message(ui, "No calls in this frame");
            return;
        }
        let area = Rect::from_min_max(ui.cursor(), ui.available().max);
        if EmptyState::nothing_matches(&state.filter_text).show(ui, area) {
            state.filter_text.clear();
        }
        return;
    }
    // At the side of the window a call has two lines, so that its name is whole.
    let two_lines = width < 300.0;
    const ROW: f32 = 22.0;
    let room = ui.available_size().y;
    let mut area = ScrollArea::new(room);
    if !two_lines {
        area = ScrollArea::new((room / ROW).floor() * ROW).rows(ROW);
    }
    let table = Table {
        frame: &frame,
        columns: &columns,
        two_lines,
    };
    area.auto_shrink(false)
        .keep_gutter()
        .spacing(0.0)
        .inset(0.0)
        .show(ui, |ui| {
            for it in &threads {
                let thread = &frame.threads[it.thread];
                let row = ui.allocate(Vec2::new(ui.available_size().x, ROW));
                let is_open = !state.collapsed_threads.contains(&thread.name);
                ui.name_next(&format!("thread {}", thread.name));
                let id = Id::new("profiler thread").with(it.thread);
                let (response, focus) = ui.interact_focusable(id, row);
                let mut p = ui.painter();
                p.rect_filled(row, 0.0, style.palette.header);
                if response.hovered {
                    p.hovered_row(row, 0.0, &style);
                }
                if focus {
                    p.row_focus_ring(row, style.rounding.small, &style);
                }
                thread_mark(&mut p, row, it.thread);
                fold_mark(
                    &mut p,
                    Pos2::new(row.min.x + 14.0, row.center().y),
                    is_open,
                    &style,
                );
                let text = calls_of_thread(&thread.name, thread.scope_count());
                let at = Pos2::new(row.min.x + 24.0, text_y(row, style.fonts.body));
                p.text(at, &text, style.fonts.body, style.palette.text, None);
                if response.clicked && !state.collapsed_threads.remove(&thread.name) {
                    state.collapsed_threads.insert(thread.name.clone());
                }
                if is_open {
                    for call in &it.rows {
                        table.call(ui, state, call);
                    }
                }
            }
        });
}

fn fold_mark(p: &mut Painter, center: Pos2, is_open: bool, style: &crusty_gui::style::Style) {
    let toward = ChevronDirection::disclosure(is_open);
    let color = style.palette.text_secondary;
    paint_chevron(p.paint_mut(), center, 4.0, 1.5, toward, color);
}

type Columns = [(&'static str, f32, bool, SortColumn)];

/// The heads of the columns. A click puts the rows in that order.
fn table_header(ui: &mut Ui, state: &mut ProfilerState, width: f32, columns: &Columns) {
    let style = ui.style();
    let font = style.fonts.body;
    let header = ui.allocate(Vec2::new(width, 22.0));
    let mut x = header.min.x;
    for &(label, width, right, key) in columns.iter().filter(|it| it.1 > 0.0) {
        let cell = Rect::from_min_size(Pos2::new(x, header.min.y), Vec2::new(width, 22.0));
        x += width;
        ui.name_next(&format!("sort by {label}"));
        let id = Id::new("profiler_header").with(label);
        let (response, focus) = ui.interact_focusable(id, cell);
        let sorted = key == state.sort_column;
        let color = match sorted {
            true => style.palette.text,
            false => style.palette.text_secondary,
        };
        let mut p = ui.painter();
        if response.hovered {
            p.hovered_row(cell, style.rounding.small, &style);
        }
        if focus {
            p.row_focus_ring(cell, style.rounding.small, &style);
        }
        let medium = FontFamily::Medium;
        let w = p.measure_text_family(label, font, None, medium).x;
        let left = match right {
            true => cell.max.x - w - 6.0,
            false if key == SortColumn::Location => cell.min.x + 18.0,
            false => cell.min.x + 6.0,
        };
        let at = Pos2::new(left, text_y(cell, font));
        p.text_family(at, label, font, color, None, medium);
        if sorted {
            let toward = match state.sort_direction {
                SortDirection::Descending => ChevronDirection::Down,
                SortDirection::Ascending => ChevronDirection::Up,
            };
            let arrow = if right { left - 9.0 } else { left + w + 9.0 };
            let center = Pos2::new(arrow, cell.center().y);
            paint_chevron(p.paint_mut(), center, 3.5, 1.5, toward, color);
        }
        if response.clicked {
            sort_by(state, key);
        }
    }
    let line = [
        Pos2::new(header.min.x, header.max.y),
        Pos2::new(header.max.x, header.max.y),
    ];
    let color = style.palette.stroke;
    ui.painter().line_segment(line[0], line[1], 1.0, color);
}

struct Table<'a> {
    frame: &'a ProfileFrame,
    columns: &'a Columns,
    two_lines: bool,
}

impl Table<'_> {
    /// One row. A click folds the calls inside it.
    fn call(&self, ui: &mut Ui, state: &mut ProfilerState, call: &CallRow) {
        let style = ui.style();
        let (font, palette) = (style.fonts.body, style.palette);
        let height = if self.two_lines { 40.0 } else { 22.0 };
        let row = ui.allocate(Vec2::new(ui.available_size().x, height));
        if row.max.y < ui.clip_rect().min.y || row.min.y > ui.clip_rect().max.y {
            return;
        }
        let ms = |ns: i64| ns as f64 / 1e6;
        let budget = scope_budget(&call.name, &state.settings);
        let slow = state.settings.warning_threshold_ms;
        let pace = Pace::of(ms(call.total_ns), budget, slow);
        if let Some(is_open) = call.children {
            ui.name_next(&format!("call {}", call.name));
            let id = Id::new("profiler call").with(&call.path);
            let (response, focus) = ui.interact_focusable(id, row);
            if focus {
                ui.painter()
                    .row_focus_ring(row, style.rounding.small, &style);
            }
            if response.clicked && is_open && state.filter_text.is_empty() {
                state.folded_calls.insert(call.path.clone());
            } else if response.clicked {
                state.folded_calls.remove(&call.path);
            }
        }
        if ui.contains_pointer(row) {
            let info = format!(
                "{}\n{}\n{} calls  ·  Mean {}  ·  Max {}\nTotal {}  ·  Self {}\n{}  ·  Budget {budget:.2} ms",
                call.name,
                call.location,
                group_digits(call.calls as u64),
                duration_text(ms(call.mean_ns())),
                duration_text(ms(call.longest_ns)),
                duration_text(ms(call.total_ns)),
                duration_text(ms(call.own_ns)),
                pace_words(ms(call.total_ns), budget, pace),
            );
            ui.painter().hovered_row(row, 0.0, &style);
            Tooltip::new(info).show_for(ui, row);
        }

        let indent = call.depth as f32 * INDENT;
        let first = Rect::from_min_size(row.min, Vec2::new(row.width(), 22.0));
        if let Some(is_open) = call.children {
            let center = Pos2::new(row.min.x + 30.0 + indent, first.center().y);
            fold_mark(&mut ui.painter(), center, is_open, &style);
        }
        let left = row.min.x + 40.0 + indent;
        let name_w = if self.two_lines {
            row.width()
        } else {
            self.columns[0].1
        };
        let room = (row.min.x + name_w - 6.0 - left).max(24.0);
        let mut p = ui.painter();
        let name = short_name(&call.name, |it| p.measure_text(it, font, None).x <= room);
        let name = p.elide(name, font, room, Elide::Middle);
        let at = Pos2::new(left, text_y(first, font));
        marked_text(ui, at, &name, &state.filter_text, font, palette.text);

        let part = |ms: f64| ms / self.frame.duration_ms().max(1e-6);
        let total = ms(call.total_ns);
        if self.two_lines {
            let below = Rect::from_min_max(
                Pos2::new(row.max.x - TIME, row.min.y + 18.0),
                Pos2::new(row.max.x, row.max.y),
            );
            paint_time(ui, below, total, part(total), pace, palette.text);
            return;
        }
        let quiet = palette.text_secondary;
        let mut x = row.min.x + name_w;
        for &(label, width, _, key) in self.columns[1..].iter().filter(|it| it.1 > 0.0) {
            let cell = Rect::from_min_size(Pos2::new(x, row.min.y), Vec2::new(width, 22.0));
            x += width;
            // One column to read: the one that the table is sorted by.
            let color = match state.sort_column == key {
                true => palette.text,
                false => quiet,
            };
            let time = match key {
                SortColumn::TotalTime => total,
                SortColumn::SelfTime => ms(call.own_ns),
                SortColumn::MeanTime => ms(call.mean_ns()),
                SortColumn::MaxTime => ms(call.longest_ns),
                _ => {
                    let is_count = label == "Calls";
                    let text = match is_count {
                        true => group_digits(call.calls as u64),
                        false => call.location.to_string(),
                    };
                    let family = if is_count {
                        FontFamily::Mono
                    } else {
                        FontFamily::Ui
                    };
                    let mut p = ui.painter();
                    let text = p.elide_family(&text, font, width - 24.0, Elide::Middle, family);
                    let w = p.measure_text_family(&text, font, None, family).x;
                    let left = match is_count {
                        true => cell.max.x - 6.0 - w,
                        false => cell.min.x + 18.0,
                    };
                    let at = Pos2::new(left, text_y(cell, font));
                    p.text_family(at, &text, font, color, None, family);
                    continue;
                }
            };
            // The whole says whether it is slow: its parts need no sign of their own.
            let pace = match key {
                SortColumn::TotalTime => pace,
                _ if time > budget => Pace::Over,
                _ => Pace::Fine,
            };
            paint_time(ui, cell, time, part(time), pace, color);
        }
    }
}

// ── budget view ─────────────────────────────────────────────────────────────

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
        Pos2::new(mx, rect.min.y - 1.0),
        Pos2::new(mx, rect.max.y + 1.0),
        1.0,
        marker_color,
    );
}

fn budget_view(ui: &mut Ui, state: &mut ProfilerState) {
    // Scrolled + clipped: on short panels the counter cards used to paint
    // straight over the status bar below.
    let h = ui.available_size().y;
    ScrollArea::new(h)
        .auto_shrink(false)
        .inset(0.0)
        .spacing(0.0)
        .show(ui, |ui| budget_body(ui, state));
}

fn budget_body(ui: &mut Ui, state: &mut ProfilerState) {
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
            // The scale of the bars below.
            let y = text_y(header, size);
            let bar = (header.min.x + name_w, header.max.x - numbers_w);
            let end = p.measure_text("200%", size, None).x;
            let middle = p.measure_text("100%", size, None).x * 0.5;
            let quiet = palette.text_secondary;
            let at = Pos2::new((bar.0 + bar.1) * 0.5 - middle, y);
            p.text(at, "100%", size, quiet, None);
            p.text(Pos2::new(bar.1 - end, y), "200%", size, quiet, None);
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
        budget_bar(&mut p, bar, *ms, *limit, color, palette.input, palette.text);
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
            "{name}  ·  {}\n{}\nThe line in the middle of the bar is 100%: the budget, {limit:.2} ms",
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
    let (mut show_info, mut show_tracy) = (false, false);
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
            limit_rows(ui, settings, true);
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
            SectionTitle::new("Tools").show(ui);
            ui.row(ui.style().metrics.control_height, |ui| {
                ui.set_spacing(8.0);
                show_info = Button::new("Keys and Help").show(ui).clicked;
                show_tracy = Button::new("Connect Tracy…")
                    .tooltip("Send the timings to the Tracy profiler")
                    .show(ui)
                    .clicked;
            });
            ui.add_space(10.0);
            ui.separator();
            ui.row(ui.style().metrics.control_height, |ui| {
                ui.name_next("Reset");
                if Button::new("Reset Settings")
                    .blocked((*settings == defaults).then_some("Already using the defaults"))
                    .show(ui)
                    .clicked
                {
                    *settings = defaults;
                }
                ui.add_space(8.0);
                Label::new("Changes are saved at once")
                    .color(ui.style().palette.text_secondary)
                    .show(ui);
            });
        });
    let capacity = settings.history_capacity;
    if before != capacity {
        state.resize_history(capacity);
    }
    if show_info || show_tracy {
        (state.show_info, state.show_tracy_popup) = (show_info, show_tracy);
        state.show_settings = false;
    }
    if ui.ctx().input.key_pressed(Key::Escape) {
        state.show_settings = false;
    }
}

/// What a frame and a call may take. `is_window`: with room for what each limit does.
fn limit_rows(ui: &mut Ui, settings: &mut ProfilerSettings, is_window: bool) {
    const FIELD: f32 = 160.0;
    let defaults = ProfilerSettings::default();
    let slow = settings.warning_threshold_ms;
    let budget = settings.slow_threshold_ms;
    for (name, about, value, default, range, pace) in [
        (
            "Frame budget",
            "A frame that takes longer is red above this line.",
            &mut settings.slow_threshold_ms,
            defaults.slow_threshold_ms,
            (slow + 0.1)..=1000.0,
            Pace::Over,
        ),
        (
            "Slow call",
            "A call that takes longer has the sign of a warning.",
            &mut settings.warning_threshold_ms,
            defaults.warning_threshold_ms,
            0.1..=(budget - 0.1).max(0.1),
            Pace::Slow,
        ),
    ] {
        let help = format!("{about}\n{:.2}–{:.2} ms", range.start(), range.end());
        let reset = default.clamp(*range.start(), *range.end());
        let row = FormRow::new(name)
            .max_field(FIELD)
            .help(&help)
            .reset((*value != reset).then(|| format!("{reset:.2} ms")))
            .show(ui, |ui| {
                if is_window {
                    sample(ui, pace);
                }
                let width = ui.available_size().x;
                DragValue::new(value)
                    .width(width.min(FIELD))
                    .speed(0.1)
                    .range(range)
                    .unit("ms")
                    .show(ui)
            });
        if row.reset {
            *value = reset;
        }
    }
    FormRow::new("Preset").show(ui, |ui| {
        for (name, slow, budget) in [
            ("30 FPS", 16.0, 33.33),
            ("60 FPS", 5.0, 16.67),
            ("144 FPS", 2.0, 6.94),
        ] {
            if Button::new(name).show(ui).clicked {
                (settings.warning_threshold_ms, settings.slow_threshold_ms) = (slow, budget);
            }
        }
    });
}

/// What a limit does, as it looks, right of its field.
fn sample(ui: &mut Ui, pace: Pace) {
    let font = ui.style().fonts.body;
    let at = ui.cursor() + Vec2::new(160.0 + 32.0, 0.0);
    let row = Rect::from_min_size(at, Vec2::new(160.0, ui.style().metrics.control_height));
    let place = Rect::from_center_size(
        Pos2::new(row.min.x + SIGN * 0.5, row.center().y),
        Vec2::splat(SIGN),
    );
    let text = match (pace, ui.ctx().icons.warning) {
        (Pace::Slow, Some(sign)) => {
            ui.painter().image(place, sign, Color::WHITE);
            "Marked above it"
        }
        _ => {
            let red = Palette::invariant_status().error;
            ui.painter().rect_filled(place.shrink(1.0), 2.0, red);
            "Red above it"
        }
    };
    let at = Pos2::new(place.max.x + 6.0, text_y(row, font));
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
            Label::new("Click a bar to pause at its frame. Scroll for older ones, right-click for the slowest one and to clear them. Red is over the budget. A slow call has the sign of a warning. A bar with a gap at its top is longer than the scale.")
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
            Label::new("Each call stands below the one that made it. Click a call to fold it, and a header to sort.").show(ui);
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
    use super::super::profiler::ProfileThread;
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
    fn small_calls_have_a_nonzero_share_and_a_slow_one_its_sign() {
        assert_eq!(frame_share(0.001, 10.0), "<1%");
        assert_eq!(frame_share(0.0, 10.0), "0%");
        let pace = |ms| Pace::of(ms, 8.0, 4.0);
        assert_eq!(pace(4.0), Pace::Fine);
        assert_eq!(pace(8.0), Pace::Slow);
        assert_eq!(pace(8.01), Pace::Over);
        // A budget under the limit for slow calls is the only one that counts.
        assert_eq!(Pace::of(3.0, 2.0, 4.0), Pace::Over);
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

    fn thread(name: &str, max_depth: usize, scopes: Vec<ProfileScope>) -> ProfileThread {
        ProfileThread {
            name: name.into(),
            scopes,
            max_depth,
        }
    }

    fn frame(threads: Vec<ProfileThread>) -> ProfileFrame {
        ProfileFrame {
            frame_number: 1,
            duration_ns: 40_000_000,
            total_scopes: threads.iter().map(|it| it.scope_count()).sum(),
            data_size_bytes: 0,
            threads,
        }
    }

    #[test]
    fn every_thread_keeps_its_first_row_and_the_others_share_the_room() {
        let scope = || vec![call("any", 0, 40, vec![])];
        // Three rows of calls and six.
        let frame = frame(vec![
            thread("main", 2, scope()),
            thread("renderer", 5, scope()),
        ]);
        let mut state = ProfilerState::default();
        let rows = |state: &ProfilerState, height| {
            let lanes = lanes(&frame, state, height);
            [
                (lanes[0].rows, lanes[0].more),
                (lanes[1].rows, lanes[1].more),
            ]
        };
        let whole = 2.0 * (HEADER + LANE_GAP) + 9.0 * LANE;
        assert_eq!(rows(&state, whole), [(3, 0), (6, 0)]);
        assert_eq!(rows(&state, whole - 1.0), [(3, 0), (5, 1)]);
        // At 1280 x 720, and where there is no room at all.
        assert_eq!(rows(&state, 190.0), [(3, 0), (3, 3)]);
        assert_eq!(rows(&state, 40.0), [(1, 2), (1, 5)]);
        let places = lanes(&frame, &state, 190.0);
        assert_eq!(places[1].y, HEADER + 3.0 * LANE + LANE_GAP);
        assert_eq!(places[1].row(1), places[1].y + HEADER + LANE);
        // An unfolded one has all its rows, and a closed one leaves its room to the others.
        state.unfolded_threads.insert("renderer".into());
        assert_eq!(rows(&state, 190.0), [(1, 2), (6, 0)]);
        state.unfolded_threads.clear();
        state.collapsed_threads.insert("main".into());
        assert_eq!(rows(&state, 190.0), [(0, 0), (6, 0)]);
    }

    #[test]
    fn a_step_opens_the_row_of_a_call_that_had_no_room() {
        let inner = call("inner", 1, 2, vec![call("innermost", 1, 1, vec![])]);
        let frame = frame(vec![thread(
            "main",
            2,
            vec![call("outer", 0, 40, vec![inner])],
        )]);
        let mut state = ProfilerState::default();
        step_scope(&mut state, &frame, true, 800.0, 50.0);
        assert!(state.unfolded_threads.is_empty());
        step_scope(&mut state, &frame, true, 800.0, 50.0);
        assert!(state.unfolded_threads.contains("main"));
        assert_eq!(state.breadcrumb_path[0].name, "inner");
        assert!(state.scroll_offset_y > 0.0);
    }

    #[test]
    fn showing_a_call_stops_the_recording_and_zooms_to_it() {
        let pass = call("geometry_pass", 10, 20, vec![]);
        let render = call("render", 0, 40, vec![pass]);
        let frame = frame(vec![thread("renderer", 1, vec![render])]);
        let mut state = ProfilerState::default();
        state.push_frame(frame.clone().into());
        state.collapsed_threads.insert("renderer".into());
        let graph = Graph {
            width: 1008.0,
            height: 200.0,
            has_list: false,
        };
        let pass = &frame_calls(&frame, "geometry")[0];
        show_call(&mut state, &frame, pass, graph);
        assert!(state.is_paused);
        assert!(state.collapsed_threads.is_empty());
        assert_eq!(state.breadcrumb_path.len(), 1);
        // The call has six tenths of the lanes, in their middle.
        let (zoom, start) = effective_view(&state, graph.content(), 40.0);
        assert!((zoom - 30.0).abs() < 1e-6 && (start - 10.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn the_strip_is_low_in_a_low_dock_and_leaves_two_threads_their_calls() {
        let gaps = STRIP_GAPS.0 + STRIP_GAPS.1;
        // A dock of 325 px without its tabs at 1280 x 720, and one of 400 px at 1600 x 900.
        assert_eq!(strip_height(295.0 - 28.0, 295.0), 32.0 + gaps);
        assert_eq!(strip_height(370.0 - 28.0, 370.0), 56.0 + gaps);
        assert_eq!(strip_height(120.0, 148.0), 0.0);
    }

    #[test]
    fn a_table_keeps_its_names_narrow_and_its_times_near() {
        let wide = |width, repeats| table_columns(width, repeats).map(|it| it.1);
        let [name, total, own, calls, mean, max, location] = wide(1570.0, false);
        assert_eq!((name, total, own, calls), (NAME, TIME, TIME, COUNT));
        assert_eq!((mean, max), (0.0, 0.0));
        assert_eq!(location, 1570.0 - NAME - 2.0 * TIME - COUNT);
        assert_eq!(wide(1570.0, true)[4], TIME);
        // At the side of the window only the name and its time are left.
        assert_eq!(
            wide(320.0, true),
            [320.0 - TIME, TIME, 0.0, 0.0, 0.0, 0.0, 0.0]
        );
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
    fn the_scale_of_the_strip_follows_the_frames_and_not_the_budget() {
        let frames = |ms: f64| vec![(0, ms); 18];
        // Far below the budget, near it and far over it.
        assert_eq!(strip_scale(&frames(43.0), 500.0), 45.0);
        assert_eq!(strip_scale(&frames(9.0), 16.0), 20.0);
        assert_eq!(strip_scale(&frames(62.0), 16.67), 65.0);
        // One hitch does not make the others flat.
        let mut one_hitch = frames(40.0);
        one_hitch[0].1 = 800.0;
        assert_eq!(strip_scale(&one_hitch, 16.0), 125.0);
        assert_eq!(strip_scale(&[], 16.0), 20.0);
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
