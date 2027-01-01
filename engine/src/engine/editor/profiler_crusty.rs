//! Profiler panel rendered with crusty-gui: one bar of tools, a strip with the recorded frames,
//! and below it the chosen frame as a flamegraph, a table or against its budgets. The settings
//! are in the list of the target; help and Tracy are windows.

use super::dialogs_crusty::dialog_window;
use super::hierarchy_panel::{letter_width, shorter_name};
use super::hints::leave_hints;
use super::widgets::{bar_button, segmented_width, SegmentedControl};
use crusty_gui::context::{CursorIcon, Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::paint::{PaintCmd, Painter};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    context_menu_for, group_digits, marked_text, paint_chevron, show_tooltip_for, Button,
    ButtonBar, ChevronDirection, ComboBox, DragValue, EmptyState, FormRow, KeyCaps, Label, Popup,
    ReadSlot, ScrollArea, SearchField, SectionTitle, SelectableValue, Tooltip,
};
use std::collections::HashMap;

use super::profiler::call_tree::{CallRow, TreeView};
use super::profiler::data::{
    FrameHistoryMode, FrameStatistics, ProfileFrame, ProfileScope, ProfilerSettings, ProfilerState,
    ProfilerView, SortColumn, SortDirection,
};
use super::profiler::names::plain_name;
use super::profiler::scope_colors::scope_category;
use super::profiler::{budget, ProfilerPanel};
use super::theme::Palette;

fn scope_budget(name: &str, settings: &ProfilerSettings) -> f64 {
    scope_category(name)
        .1
        .unwrap_or(settings.slow_threshold_ms as f64)
}

/// A time with two decimals, and from a second on in seconds.
fn duration_text(ms: f64) -> String {
    match ms {
        _ if ms > 0.0 && ms < 0.005 => "<0.01 ms".into(),
        // Not "1000.00 ms".
        _ if ms >= 999.995 => format!("{:.3} s", ms / 1000.0),
        _ => format!("{ms:.2} ms"),
    }
}

/// The colour of the time of a frame: the one red of the panel is for a frame over the budget.
fn time_color(is_over: bool, else_: Color) -> Color {
    match is_over {
        true => Palette::invariant_status().error,
        false => else_,
    }
}

/// A call over its budget, or over the limit for slow ones, has the sign of a warning before its
/// time. Red is for the time of the whole frame.
fn is_slow(ms: f64, budget: f64, settings: &ProfilerSettings) -> bool {
    ms > budget.min(f64::from(settings.warning_threshold_ms))
}

/// Of the sign of a slow call, and the gap after it.
const SIGN: f32 = 12.0;
const SIGN_GAP: f32 = 4.0;

/// The time of a call in a column that ends at the right of `cell`.
fn paint_time(ui: &mut Ui, cell: Rect, ms: f64, is_slow: bool, color: Color) {
    let style = ui.style();
    let (font, mono) = (style.fonts.body, FontFamily::Mono);
    let sign = ui.ctx().icons.warning;
    let mut p = ui.painter();
    let text = duration_text(ms);
    let left = cell.max.x - 6.0 - p.measure_text_family(&text, font, None, mono).x;
    let at = Pos2::new(left, text_y(cell, font));
    p.text_family(at, &text, font, color, None, mono);
    if let Some(sign) = sign.filter(|_| is_slow) {
        let center = Pos2::new(left - SIGN_GAP - SIGN * 0.5, cell.center().y);
        let place = Rect::from_center_size(center, Vec2::splat(SIGN));
        p.image(place, sign, Color::WHITE);
    }
}

/// The end of a name with its module, where the whole has no room: `Render` of `App · Render`.
fn short_name(name: &str, mut fits: impl FnMut(&str) -> bool) -> &str {
    match fits(name) {
        true => name,
        false => name.rsplit(" · ").next().unwrap_or(name),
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
        contents(ui, state, icons, tab_rect);
    });
}

/// All of the panel while it can measure.
fn contents(
    ui: &mut Ui,
    state: &mut ProfilerState,
    icons: &HashMap<String, TextureId>,
    tab_rect: Rect,
) {
    recording(ui, state, icons, tab_rect.height());
    keep_to_capacity(state);
    undo_clear(ui, state, tab_rect);
    info_popup(ui, state);
    tracy_popup(ui, state);
}

/// After the panel was drawn, which counts the frames that were there: its settings are in a
/// list that is drawn in the middle of it.
fn keep_to_capacity(state: &mut ProfilerState) {
    let most = state.settings.history_capacity;
    if state.frame_history.len() > most {
        state.resize_history(most);
    }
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
        ui.row(row, |ui| frame_bar(ui, state, icons, width >= WITH_TARGET));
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
        frame_strip(ui, state, chart, width < WITH_TARGET);
        // The times of the frames end here, and those of one frame begin.
        let y = band.max.y - 1.0;
        let (from, to) = (Pos2::new(band.min.x, y), Pos2::new(band.max.x, y));
        let line = ui.style().palette.stroke_strong;
        ui.painter().line_segment(from, to, 1.0, line);
    }
    match state.current_view {
        ProfilerView::Flamegraph => flamegraph(ui, state, graph),
        ProfilerView::Table => table_view(ui, state),
        ProfilerView::Budget => budget_view(ui, state),
    }
}

/// From this width on one bar has all tools. A narrower panel, as one at the side of the
/// window, has two: the frame, and how it is shown.
const ONE_BAR: f32 = 1000.0;
/// Below this width the target has no button of its own: its value at the strip opens the list.
const WITH_TARGET: f32 = 340.0;

/// How high the strip of frames is in a low dock and in a higher one, and the gaps above and
/// below it.
const STRIP: (f32, f32) = (32.0, 56.0);
/// The same in a dock lower than 220 px, whose panel is lower than this without its tabs.
const LOWEST_STRIP: f32 = 28.0;
const LOWEST: f32 = 190.0;
const STRIP_GAPS: (f32, f32) = (2.0, 9.0);
/// Below this height of the panel a dock with its tabs is lower than 340 px.
const LOW: f32 = 310.0;

/// The height of the strip with its gaps and the line below it, or nothing where two threads would lose their calls
/// for it. `room`: below the bars of a panel that is `height` high.
fn strip_height(room: f32, height: f32) -> f32 {
    let strip = match height {
        _ if height < LOWEST => LOWEST_STRIP,
        _ if height < LOW => STRIP.0,
        _ => STRIP.1,
    };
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

/// Whether frames are recorded, in words. The symbols of the toolbar are for the game.
fn live_or_paused(ui: &mut Ui, state: &mut ProfilerState) {
    const NAMES: [(&str, &str); 2] = [("resume", "Live"), ("pause", "Paused")];
    let size = ui.style().metrics.control_height;
    let width = segmented_width(ui, &NAMES.map(|(_, label)| label));
    let rect = ui.allocate(Vec2::new(width, size));
    let now = usize::from(state.is_paused);
    let recording = SegmentedControl::named("recording", &NAMES).show(ui, rect, now);
    if recording.is_some_and(|at| at != now) {
        state.toggle_pause();
    }
    ui.tooltip_for(rect, "Record frames, or stop at one  Space");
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
    if let Some(i) = SegmentedControl::new("profiler_mode", &VIEW_NAMES).show(ui, rect, current) {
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
    let is_empty = state.frame_history.is_empty();
    live_or_paused(ui, state);
    frame_steps(ui, state, icons);
    slowest_button(ui, state);
    frame_words(ui, state, 0.0);
    ui.add_space(8.0);
    views(ui, state);

    let is_graph = state.current_view == ProfilerView::Flamegraph && !is_empty;
    let calls = (is_graph && !graph.has_list).then(|| calls_key(ui, state));
    let fit = is_graph.then(|| fit_key(state));
    let budget = budget_key(ui, state);
    let mut right = budget.desired_size(ui).x + 4.0;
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
}

/// The first bar of a narrow panel: the frame, and the target where that has room.
fn frame_bar(
    ui: &mut Ui,
    state: &mut ProfilerState,
    icons: &HashMap<String, TextureId>,
    has_target: bool,
) {
    ui.set_spacing(4.0);
    let size = ui.style().metrics.control_height;
    let target = has_target.then(|| budget_key(ui, state));
    let kept = target
        .as_ref()
        .map_or(0.0, |key| key.desired_size(ui).x + 4.0);
    live_or_paused(ui, state);
    let end = ui.cursor().x + ui.available_size().x - kept;
    // In a narrow panel the strip has the other frames: a click, or Left and Right over it.
    if ui.available_size().x - kept >= 2.0 * size + 80.0 {
        frame_steps(ui, state, icons);
    }
    if ui.available_size().x - kept >= 250.0 {
        slowest_button(ui, state);
    }
    frame_words(ui, state, kept);
    if let Some(key) = target {
        ui.add_space((end - ui.cursor().x).max(0.0));
        budget_button(ui, state, key);
    }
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
        .tooltip("Show the whole frame  F")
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

/// "Target 60 FPS", or the time where no preset has it.
fn target_text(budget: f32) -> String {
    match preset_of(budget) {
        Some(preset) => format!("Target {}", PRESETS[preset].0),
        None => format!("Target {} ms", (budget * 100.0).round() / 100.0),
    }
}

fn budget_key(ui: &Ui, state: &ProfilerState) -> Button {
    Button::new(target_text(state.settings.slow_threshold_ms))
        .caret()
        .open(Popup::is_open(ui, limits_id()))
        .tooltip(format!(
            "How long a frame may take: {:.2} ms",
            state.settings.slow_threshold_ms
        ))
}

/// The budget, and below it the fields that change it.
fn budget_button(ui: &mut Ui, state: &mut ProfilerState, key: Button) {
    ui.name_next("frame budget");
    let response = key.show(ui);
    target_popup(ui, state, response.rect, response.clicked);
}

/// What a frame and a call may take, and below it the other settings and the tools that are
/// needed seldom.
fn target_popup(ui: &mut Ui, state: &mut ProfilerState, anchor: Rect, is_clicked: bool) {
    let id = limits_id();
    if is_clicked {
        Popup::toggle(ui, id);
    }
    let (mut shows_help, mut shows_tracy) = (false, false);
    Popup::new(id, anchor, 340.0).show(ui, |ui| {
        let rect = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, 0.0));
        let opts = UiOptions {
            padding: Vec2::new(8.0, 6.0),
            spacing: 4.0,
        };
        let (_, used) = ui.run_at(rect, Direction::TopDown, id.with("rows"), opts, |ui| {
            let settings = &mut state.settings;
            limit_rows(ui, settings);
            SectionTitle::new("Frame history").show(ui);
            history_rows(ui, settings);
            SectionTitle::new("Lines of the flamegraph").show(ui);
            line_rows(ui, settings);
            ui.add_space(4.0);
            ui.separator();
            ui.row(ui.style().metrics.control_height, |ui| {
                shows_help = Button::new("Keys and Help").show(ui).clicked;
                shows_tracy = Button::new("Connect Tracy…")
                    .tooltip("Send the timings to the Tracy profiler")
                    .show(ui)
                    .clicked;
                ui.name_next("Reset");
                let defaults = ProfilerSettings::default();
                if Button::new("Reset All")
                    .blocked((*settings == defaults).then_some("Already using the defaults"))
                    .show(ui)
                    .clicked
                {
                    *settings = defaults;
                }
            });
        });
        ui.allocate(Vec2::new(rect.width(), used.height() + 12.0));
    });
    if shows_help || shows_tracy {
        (state.show_info, state.show_tracy_popup) = (shows_help, shows_tracy);
        Popup::close(ui, id);
    }
}

/// How a time stands against its `limit`, which is called `what`.
fn against(ms: f64, limit: f64, what: &str) -> String {
    match ms > limit {
        true => format!("{} over the {what}", duration_text(ms - limit)),
        false => format!("Within the {what}"),
    }
}

/// "Frame 1,234 · 28.35 ms", or the time alone where there is no room for more. What is right of
/// it does not move while frames are recorded. `kept`: the room for what ends the row.
fn frame_words(ui: &mut Ui, state: &mut ProfilerState, kept: f32) {
    let stats = state.frame_statistics();
    let style = ui.style();
    let (font, size) = (style.fonts.body, style.metrics.control_height);
    let quiet = style.palette.text_secondary;
    let most = "Frame 0,000  ·  000.00 ms";
    let most = ui.painter().measure_text(most, font, None).x;
    let room = ui.available_size().x - kept - 8.0;
    let Some(frame) = state.selected_frame().cloned() else {
        let place = ui.allocate(Vec2::new(most.min(room), size));
        let at = Pos2::new(place.min.x + 4.0, text_y(place, font));
        ui.painter().text(at, "No frames", font, quiet, None);
        return;
    };
    let ms = frame.duration_ms();
    let is_over = ms > f64::from(state.settings.slow_threshold_ms);
    let number = format!("Frame {}  ·  ", group_digits(frame.frame_number));
    let time = duration_text(ms);
    let mut p = ui.painter();
    let time_w = p.measure_text(&time, font, None).x;
    let number_w = p.measure_text(&number, font, None).x;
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
        p.text(at, &number, font, quiet, None);
        at.x += number_w;
    }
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
        let title = plain_name(&item.name);
        let name = short_name(&title, |it| painter.measure_text(it, font, None).x <= room);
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
        "Frame {}  ·  {} ({:.0} FPS)\n\
        {}: {limit:.2} ms\n\
        {} threads, {} calls  ·  {:.1} KB captured\n\
        {} frames  ·  Avg {} ({:.0} FPS)\nMin {}  ·  Max {}",
        group_digits(frame.frame_number),
        duration_text(dur),
        1000.0 / dur,
        against(dur, limit, "target"),
        group_digits(frame.thread_count() as u64),
        group_digits(frame.total_scopes as u64),
        frame.data_size_bytes as f64 / 1024.0,
        group_digits(stats.frame_count as u64),
        duration_text(stats.avg_duration_ms),
        stats.avg_fps,
        duration_text(stats.min_duration_ms),
        duration_text(stats.max_duration_ms),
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
/// How wide the line through the chosen frame is.
const CHOSEN: f32 = 2.0;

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
    if chart.width() < CHOSEN {
        return;
    }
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
        ("←/→", "Step"),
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
        let text = format!("{info}\nBlue is within the target, red is over it");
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
    if resp.hovered && ui.ctx().memory.focused_widget.is_none() {
        let (previous, next) = frames_beside(state);
        let input = &ui.ctx().input;
        let to = match (Key::ArrowLeft, Key::ArrowRight) {
            (left, _) if input.key_pressed(left) => previous,
            (_, right) if input.key_pressed(right) => next,
            _ => None,
        };
        if let Some(to) = to {
            step_frame(state, to);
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
        target_popup(ui, state, hit, response.clicked);
    }
    let mut at = Pos2::new(label.min.x + 2.0, text_y(label, font));
    let quiet = palette.text_secondary;
    let mut p = ui.painter();
    if opens_budget {
        let center = Pos2::new(label.max.x - 4.0, label.center().y);
        let down = ChevronDirection::Down;
        paint_chevron(p.paint_mut(), center, 2.5, 1.5, down, quiet);
    }
    if line.is_none() {
        let tip = Pos2::new(at.x + 3.0, label.center().y);
        let up = ChevronDirection::Up;
        paint_chevron(p.paint_mut(), tip, 3.0, 1.5, up, quiet);
        at.x += 9.0;
    }
    let text = match line {
        // Beside an arrow is no room for more.
        Some(_) if opens_budget => format!("{} ms", (budget * 10.0).round() / 10.0),
        Some(_) => format!("{budget:.2} ms"),
        None => format!("{} ms", (budget * 10.0).round() / 10.0),
    };
    p.text(at, &text, font, quiet, None);
    if label.min.y - strip.min.y >= LABEL {
        let row = Rect::from_min_size(strip.min, Vec2::new(1.0, LABEL));
        let at = Pos2::new(left + 2.0, text_y(row, font));
        let text = match scale >= 1000.0 {
            true => format!("{} s", scale.round() / 1000.0),
            false => format!("{} ms", (scale * 100.0).round() / 100.0),
        };
        p.text(at, &text, font, quiet, None);
    }
    let about = format!("Target: {budget:.2} ms\nA frame that takes longer is red above this line");
    ui.tooltip_for(label, &about);
}

/// The line through the frame that is chosen. While frames are recorded that is always the
/// newest one, whose number would only flicker.
fn selected_frame(ui: &mut Ui, chart: Rect, x: f32, number: Option<u64>) {
    let style = ui.style();
    let (font, mono) = (style.fonts.small, FontFamily::Mono);
    let yellow = Palette::invariant_selection().outline;
    let x = (x - 1.0).round().clamp(chart.min.x, chart.max.x - CHOSEN);
    let mut p = ui.painter();
    let line = Rect::from_min_max(
        Pos2::new(x, chart.min.y),
        Pos2::new(x + CHOSEN, chart.max.y),
    );
    p.rect_filled(line, 0.0, yellow);
    let Some(number) = number else {
        return;
    };
    let text = group_digits(number);
    let size = p.measure_text_family(&text, font, None, mono);
    let cap = Vec2::new(size.x + 6.0, 13.0);
    if cap.x > chart.width() {
        return;
    }
    let left = (x + 1.0 - cap.x * 0.5).clamp(chart.min.x, chart.max.x - cap.x);
    let cap = Rect::from_min_size(Pos2::new(left, chart.min.y), cap);
    p.rect_filled(cap, style.rounding.small, yellow);
    let at = cap.center() - size * 0.5;
    p.text_family(at, &text, font, style.palette.input, None, mono);
}

fn strip_menu(ui: &mut Ui, state: &mut ProfilerState) {
    let mut is_sorted = state.frame_history_mode == FrameHistoryMode::Slowest;
    if ui.menu_check("Sort by Time", None, &mut is_sorted) {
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

/// The one before the chosen frame, and the one after it.
fn frames_beside(state: &ProfilerState) -> (Option<usize>, Option<usize>) {
    let index = state.selected_frame_index;
    let next = index.map(|index| index + 1);
    (
        index.and_then(|index| index.checked_sub(1)),
        next.filter(|next| *next < state.frame_history.len()),
    )
}

fn go_to_slowest(state: &mut ProfilerState) {
    let frames = state.frame_history.iter().enumerate();
    if let Some((index, _)) = frames.max_by_key(|(_, frame)| frame.duration_ns) {
        step_frame(state, index);
    }
}

fn slowest_button(ui: &mut Ui, state: &mut ProfilerState) {
    let key = Button::new("Slowest Frame").takes_focus(false).tab_stop();
    let is_empty = state.frame_history.is_empty();
    let key = key.blocked(is_empty.then_some("No frames"));
    if key.show(ui).clicked {
        go_to_slowest(state);
    }
}

/// The keys to the frame before and the one after.
fn frame_steps(ui: &mut Ui, state: &mut ProfilerState, icons: &HashMap<String, TextureId>) {
    let size = ui.style().metrics.control_height;
    let (previous, next) = frames_beside(state);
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
    background: Color,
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

/// The bar that the pointer is on.
struct HoveredBar {
    rect: Rect,
    /// What its tooltip says.
    about: String,
    /// What a click zooms to: its name, where it starts and how long it takes, in ms.
    target: (String, f64, f64),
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
    } else if ms >= 999.5 && spacing >= 1.0 {
        format!("{} s", ms.round() / 1000.0)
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
const HEADER: f32 = 24.0;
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

/// Under this width in px a call is no bar of its own: a sliver without room for a letter.
const SMALL: f32 = 12.0;
/// More room than this between two calls, and one bar for both would be mostly empty.
const APART: f32 = 120.0;

/// Whether a call is long enough for a bar of its own. `zoom`: px for 1 ms.
fn is_wide(scope: &ProfileScope, zoom: f64) -> bool {
    scope.duration_ms() * zoom >= f64::from(SMALL)
}

/// How many of these calls, which one parent has or none, are the next bar of their row: one
/// that is long enough, or those before it that are not.
fn in_next_bar(scopes: &[ProfileScope], zoom: f64) -> usize {
    if scopes.first().is_some_and(|first| is_wide(first, zoom)) {
        return 1;
    }
    let goes_on = |pair: &&[ProfileScope]| {
        let gap = pair[1].start_ns - pair[0].start_ns - pair[0].duration_ns;
        !is_wide(&pair[1], zoom) && gap as f64 / 1e6 * zoom <= f64::from(APART)
    };
    scopes.len().min(1) + scopes.windows(2).take_while(goes_on).count()
}

/// How many rows of bars these calls and those in them have.
fn rows_of_bars(scopes: &[ProfileScope], zoom: f64) -> usize {
    let inside = scopes.iter().filter(|scope| is_wide(scope, zoom));
    let inside = inside.map(|scope| rows_of_bars(&scope.children, zoom));
    scopes.len().min(1) + inside.max().unwrap_or(0)
}

/// Every open thread has its first row at any height, and the deeper ones share what room is
/// left, one after the other. Those that the user has unfolded have all.
fn lanes(frame: &ProfileFrame, state: &ProfilerState, zoom: f64, height: f32) -> Vec<Lane> {
    let all = |thread: &super::profiler::ProfileThread| {
        if state.collapsed_threads.contains(&thread.name) {
            return 0;
        }
        let seen = state.rows_seen.get(&thread.name).copied();
        rows_of_bars(&thread.scopes, zoom).max(seen.unwrap_or(0))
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
    for (lane, thread) in lanes.iter_mut().zip(&frame.threads) {
        // A row that only an earlier frame had keeps its room, but there is nothing to show.
        lane.more = lane
            .more
            .min(rows_of_bars(&thread.scopes, zoom).saturating_sub(lane.rows));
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
/// scrolls to it. `width` and `height`: of the lanes.
fn reveal(
    state: &mut ProfilerState,
    frame: &ProfileFrame,
    call: &Call,
    (width, height): (f32, f32),
) {
    let zoom = effective_view(state, width, frame_range(frame).1).0;
    let name = &frame.threads[call.thread].name;
    state.collapsed_threads.remove(name);
    if lanes(frame, state, zoom, height)[call.thread].rows <= call.depth {
        state.unfolded_threads.insert(name.clone());
    }
    let y = lanes(frame, state, zoom, height)[call.thread].row(call.depth);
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
    reveal(state, frame, call, (graph.content(), graph.height));
}

/// The bar in the colour of a thread, before its name.
fn thread_mark(p: &mut Painter, row: Rect, thread: usize) {
    let mark = Rect::from_min_max(
        row.min + Vec2::new(0.0, 4.0),
        Pos2::new(row.min.x + 3.0, row.max.y - 4.0),
    );
    p.rect_filled(mark, 1.0, tone(thread).bright);
}

/// "1 call", "1,234 calls".
fn counted_calls(count: usize) -> String {
    let word = if count == 1 { "call" } else { "calls" };
    format!("{} {word}", group_digits(count as u64))
}

fn calls_of_thread(name: &str, count: usize) -> String {
    format!("{} · {}", plain_name(name), counted_calls(count))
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
            let heading = counted_calls(calls.len());
            let at = Pos2::new(header.min.x + 8.0, y);
            painter.text(at, &heading, small, quiet, None);
        }
        let end = header.max.x - ScrollArea::GUTTER - 6.0;
        for (word, end) in [("Share", end), ("Time", end - SHARE - 6.0)] {
            let w = painter.measure_text(word, small, None).x;
            painter.text(Pos2::new(end - w, y), word, small, quiet, None);
        }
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
                let name = short_name(&scope.title, |it| {
                    painter.measure_text(it, font, None).x <= room
                });
                let name = painter.elide(name, font, room, Elide::Middle);
                marked_text(ui, Pos2::new(left, y), &name, &query, font, p.text);
                let is_slow = is_slow(duration, budget, &state.settings);
                paint_time(ui, time, duration, is_slow, p.text);
                let tip = format!(
                    "{}\n{} on {}, {share} of the frame\n{}  ·  Budget {budget:.2} ms\n{}\n{}\nClick to zoom to it",
                    scope.title,
                    duration_text(duration),
                    plain_name(&frame.threads[call.thread].name),
                    pace_words(duration, budget, is_slow),
                    scope.name,
                    scope.location,
                );
                tip_of_row(ui, row, focus, &tip);
                if r.clicked {
                    show_call(state, frame, call, graph);
                    zoomed = true;
                }
            }
        });
    zoomed
}

/// What a row says at once while the keyboard is on it, and under the pointer.
fn tip_of_row(ui: &mut Ui, row: Rect, has_keys: bool, tip: &str) {
    if has_keys {
        show_tooltip_for(ui, row, tip);
    } else {
        Tooltip::new(tip).show_for(ui, row);
    }
}

/// Why a call has a sign.
fn pace_words(ms: f64, budget: f64, is_slow: bool) -> String {
    match is_slow && ms <= budget {
        true => "Slow, but within the budget".into(),
        false => against(ms, budget, "budget"),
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

    let width = (content.width() - LANES_LEFT).max(1.0);
    // Scope timestamps are absolute; normalize to the earliest scope start
    // across threads and auto-fit to the actual span.
    let (t0_ns, time_range) = frame_range(frame);
    let (zoom, start_ms) = effective_view(state, width, time_range);

    if state.is_paused {
        state.rows_seen.clear();
    } else {
        for thread in &frame.threads {
            let seen = state.rows_seen.entry(thread.name.clone()).or_default();
            *seen = rows_of_bars(&thread.scopes, zoom).max(*seen);
        }
    }
    let lanes = lanes(frame, state, zoom, content.height());
    let total_h = lanes.last().map_or(0.0, |lane| lane.y + lane.height());
    let max_scroll = (total_h - content.height()).max(0.0);
    state.scroll_offset_y = state.scroll_offset_y.clamp(0.0, max_scroll);

    ui.name_next("flame graph");
    let resp = ui.interact(Id::new("fg_content"), content);
    let pointer = ui.ctx().input.pointer_pos;
    let shift_down = ui.ctx().input.modifiers.contains(Modifiers::SHIFT);

    let style = ui.style();
    let fg = FgCtx {
        text: style.palette.text,
        secondary: style.palette.text_secondary,
        background: style.palette.window,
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

    let mut hovered: Option<HoveredBar> = None;
    let mut headers: Vec<(Rect, String)> = Vec::new();
    let mut folds: Vec<(Rect, String)> = Vec::new();

    // Bind palette colors before entering painter blocks.
    let lanes_end = content.min.y + total_h - LANE_GAP - state.scroll_offset_y;
    let lanes_end = lanes_end.min(content.max.y);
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
        // The lines end with the last lane: below it is nothing that they could measure.
        p.rect_filled(
            Rect::from_min_max(content.min, Pos2::new(content.max.x, lanes_end)),
            0.0,
            fg_bg,
        );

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
                    Pos2::new(x, lanes_end),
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
                            Pos2::new(xs, lanes_end),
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
                let is_unfolded = state.unfolded_threads.contains(&thread.name);
                let fold = match lane.more {
                    0 if is_unfolded && max_scroll > 0.0 => Some("Show fewer rows".to_string()),
                    0 => None,
                    1 => Some("Show 1 more row".to_string()),
                    more => Some(format!("Show {more} more rows")),
                };
                // Beside that link the number of calls goes first.
                let link = fold
                    .as_ref()
                    .map_or(0.0, |it| p.measure_text(it, font, None).x + 20.0);
                let room = header.width() - 24.0 - link;
                let label = calls_of_thread(&thread.name, thread.scope_count());
                let label = match p.measure_text(&label, font, None).x <= room {
                    true => label,
                    false => p.elide(&plain_name(&thread.name), font, room, Elide::Middle),
                };
                let at = Pos2::new(header.min.x + 24.0, text_y(header, font));
                let end = at.x + p.text(at, &label, font, fg.text, None).x;
                if let Some(fold) = fold {
                    folds.push((
                        Rect::from_min_max(Pos2::new(end + 12.0, header.min.y), header.max),
                        fold,
                    ));
                }
            }
            headers.push((header, thread.name.clone()));
            draw_scopes(
                &mut p,
                &fg,
                &thread.scopes,
                (top + lane.row(0), content.max.x),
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
    let in_lanes =
        |pt: &Pos2| pt.x >= fg.origin_x && (content.contains(*pt) || axis_rect.contains(*pt));
    let cursor = pointer.filter(in_lanes).map(|pt| {
        // With Shift it goes to the nearer end of the bar under it.
        let snap = hovered.as_ref().filter(|_| shift_down).map(|bar| bar.rect);
        let (x, color) = match snap {
            Some(bar) if (pt.x - bar.min.x).abs() < (pt.x - bar.max.x).abs() => {
                (bar.min.x, ax_accent)
            }
            Some(bar) => (bar.max.x, ax_accent),
            None => (pt.x, ax_text),
        };
        (x.clamp(fg.origin_x, content.max.x), color.with_alpha(0.7))
    });
    {
        let mut p = ui.painter();
        p.rect_filled(axis_rect, 0.0, ax_bg);
        p.line_segment(
            Pos2::new(axis_rect.min.x, axis_rect.max.y),
            Pos2::new(axis_rect.max.x, axis_rect.max.y),
            1.0,
            ax_stroke,
        );
        // The number of a tick makes room for the time under the pointer.
        let chip = cursor.map(|(x, _)| {
            let t_ms = start_ms + (x - fg.origin_x) as f64 / zoom;
            let chip = super::value_chip::ValueChip::new(match spacing < 0.1 {
                true => format!("{t_ms:.3} ms"),
                false => format!("{t_ms:.2} ms"),
            });
            let size = chip.size(ui);
            let half = size.x * 0.5;
            let last = (axis_rect.max.x - half).max(axis_rect.min.x + half);
            let center = Pos2::new(x.clamp(axis_rect.min.x + half, last), axis_rect.center().y);
            (chip, Rect::from_center_size(center, size))
        });
        let mut p = ui.painter();
        // First whose times these are. The number of the newest one would only flicker.
        let small = style.fonts.small;
        let of = match state.is_paused {
            true => format!("Frame {}", group_digits(frame.frame_number)),
            false => "Newest frame".to_string(),
        };
        let medium = FontFamily::Medium;
        let at = Pos2::new(fg.origin_x + 3.0, text_y(axis_rect, small));
        let mut of_end = at.x + p.measure_text_family(&of, small, None, medium).x;
        if chip
            .as_ref()
            .is_some_and(|(_, place)| place.min.x < of_end + 4.0)
        {
            of_end = at.x;
        } else {
            p.text_family(at, &of, small, ax_label, None, medium);
        }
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
                let label_w = p.measure_text(&label, style.fonts.small, None).x;
                let label_x = (x + 3.0).min(axis_rect.max.x - label_w - 4.0);
                let is_covered = chip.as_ref().is_some_and(|(_, place)| {
                    label_x < place.max.x + 4.0 && label_x + label_w > place.min.x - 4.0
                });
                if !is_covered && label_x > of_end + 8.0 {
                    let at = Pos2::new(label_x, text_y(axis_rect, style.fonts.small));
                    p.text(at, &label, style.fonts.small, ax_label, None);
                }
            }
            t += spacing;
        }

        // Cursor line + time readout.
        if let Some((x, color)) = cursor {
            let (from, to) = (Pos2::new(x, axis_rect.min.y), Pos2::new(x, lanes_end));
            p.line_segment(from, to, 1.0, color);
        }
        if let Some((chip, place)) = chip {
            chip.paint(ui, place);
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
    let stepping = shift_down && !ui.ctx().text_has_keys();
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

    // Click: thread header toggle, or zoom to a bar. Double-click resets.
    if resp.double_clicked(ui) {
        state.reset_flamegraph_view();
    } else if let Some(pt) = pointer.filter(|_| is_click) {
        if let Some((_, name)) = headers.iter().find(|(r, _)| r.contains(pt)) {
            if !state.collapsed_threads.remove(name) {
                state.collapsed_threads.insert(name.clone());
            }
        } else if let Some(bar) = &hovered {
            let (name, start, duration) = bar.target.clone();
            state.is_paused = true;
            state.push_breadcrumb(name, start, duration);
            state.navigate_to_breadcrumb(state.breadcrumb_path.len() - 1, width);
        }
    }
    if let Some(bar) = hovered {
        Tooltip::new(bar.about).show_for(ui, bar.rect);
    }
}

/// "Show 5 more rows" after the name of a thread: the calls that have no room.
fn fold_button(ui: &mut Ui, state: &mut ProfilerState, room: Rect, thread: &str, label: &str) {
    let style = ui.style();
    let font = style.fonts.body;
    let wide = ui.painter().measure_text(label, font, None).x;
    let link = Rect::from_min_size(room.min, Vec2::new(wide, room.height()));
    ui.name_next(&format!("rows of {thread}"));
    let id = Id::new("profiler rows").with(thread);
    let (response, focus) = ui.interact_tab_stop(id, link);
    ui.record(id, WidgetKind::Button, label, link);
    let color = match response.hovered {
        true => style.palette.text,
        false => style.palette.text_secondary,
    };
    let mut p = ui.painter();
    let at = Pos2::new(link.min.x, text_y(link, font));
    p.text(at, label, font, color, None);
    if response.hovered {
        let y = link.center().y + font * 0.5 + 1.0;
        let (from, to) = (Pos2::new(link.min.x, y), Pos2::new(link.max.x, y));
        p.line_segment(from, to, 1.0, color);
    }
    if focus {
        p.focus_ring(link.shrink(2.0), style.rounding.small, &style);
    }
    if response.hovered {
        ui.ctx_mut().set_cursor_icon(CursorIcon::Pointer);
    }
    if response.clicked && !state.unfolded_threads.remove(thread) {
        state.unfolded_threads.insert(thread.to_string());
    }
}

/// Quiet stripes over what is not drawn to scale.
fn stripes(p: &mut Painter, rect: Rect, color: Color) {
    const STEP: f32 = 6.0;
    p.paint_mut().push(PaintCmd::PushClip(rect));
    let high = rect.height();
    let mut x = rect.min.x - high;
    while x < rect.max.x {
        let (from, to) = (Pos2::new(x, rect.max.y), Pos2::new(x + high, rect.min.y));
        p.line_segment(from, to, 1.0, color);
        x += STEP;
    }
    p.paint_mut().push(PaintCmd::PopClip);
}

/// The calls of one row, and below them as many `rows` as the thread has. They start at the
/// height `y`, and none goes past `end`, that of the call they are in.
fn draw_scopes(
    p: &mut Painter,
    fg: &FgCtx,
    scopes: &[ProfileScope],
    (y, end): (f32, f32),
    rows: usize,
    ancestor_match: bool,
    hovered: &mut Option<HoveredBar>,
) {
    if rows == 0 || y > fg.content.max.y {
        return;
    }
    let ms_of = |ns: i64| (ns - fg.t0_ns) as f64 / 1e6;
    let x = |ns: i64| fg.origin_x + ((ms_of(ns) - fg.start_ms) * fg.zoom) as f32;
    let mut rest = scopes;
    while !rest.is_empty() {
        let (bar, after) = rest.split_at(in_next_bar(rest, fg.zoom));
        rest = after;
        let (first, last) = (&bar[0], &bar[bar.len() - 1]);
        let is_small = !is_wide(first, fg.zoom);
        let stop_ns = last.start_ns + last.duration_ns;
        let start = x(first.start_ns);
        let drawn = x(stop_ns).max(start + TICK);
        // The words of small ones stand after them, up to the next call.
        let next = rest.first().map_or(end, |next| x(next.start_ns).min(end));
        let room = next.min(fg.content.max.x) - drawn;
        let words = is_small.then(|| small_words(p, fg, bar, room));
        let stop = drawn + words.as_ref().map_or(0.0, |(_, wide)| *wide);
        if stop < fg.content.min.x || start > fg.content.max.x {
            continue;
        }
        let matches = |it: &ProfileScope| it.matches_filter_recursive(&fg.filter);
        let faded = !fg.filter.is_empty() && !ancestor_match && !bar.iter().any(matches);
        // One px stays free between two, each way.
        let right = match is_small {
            true => stop,
            false => (stop - 1.0).max(start + TICK),
        };
        let rect = Rect::from_min_max(Pos2::new(start, y), Pos2::new(right, y + LANE - 1.0));
        let clip = rect.intersect(fg.content);
        let mut is_lit = false;
        if let Some(pt) = fg
            .pointer
            .filter(|pt| (rect.min.y..rect.max.y).contains(&pt.y))
        {
            is_lit = clip.contains(pt);
            // A click does not have to hit one of a few px.
            let near = (14.0 - rect.width()).max(0.0) * 0.5;
            let is_near = (rect.min.x - near..rect.max.x + near).contains(&pt.x);
            if is_lit || hovered.is_none() && is_near {
                let about = match bar.len() {
                    1 => about_call(first, &fg.settings),
                    _ => about_small(bar),
                };
                let time = fg.start_ms + f64::from(pt.x - fg.origin_x) / fg.zoom;
                let span = (
                    ms_of(first.start_ns),
                    (stop_ns - first.start_ns) as f64 / 1e6,
                );
                // One bar that is as wide as the view: nothing would get larger.
                let is_all = span.1 * fg.zoom > 0.5 * f64::from(fg.content.width());
                let away = |it: &&ProfileScope| (ms_of(it.start_ns) - time).abs();
                let target = match bar.iter().min_by(|a, b| away(a).total_cmp(&away(b))) {
                    Some(one) if bar.len() == 1 || is_all => {
                        (one.name.to_string(), ms_of(one.start_ns), one.duration_ms())
                    }
                    _ => (counted_calls(bar.len()), span.0, span.1),
                };
                *hovered = Some(HoveredBar {
                    rect,
                    about,
                    target,
                });
            }
        }
        if rect.max.y >= fg.content.min.y {
            let color = |call: &ProfileScope| {
                let part = match (faded, is_lit) {
                    (true, _) => 0.08,
                    (false, false) => 0.22,
                    (false, true) => 0.32,
                };
                let of_system = scope_category(&call.name).0.bright;
                fg.background.lerp(of_system, part)
            };
            p.paint_mut().push(PaintCmd::PushClip(clip));
            if let Some((words, _)) = &words {
                // Each one as long as it is, and none so thin that it is not seen.
                for call in bar {
                    let from = x(call.start_ns);
                    let to = x(call.start_ns + call.duration_ns).max(from + TICK);
                    let tick = Rect::from_min_max(Pos2::new(from, y), Pos2::new(to, rect.max.y));
                    p.rect_filled(tick, 0.0, color(call));
                }
                let at = Pos2::new(drawn + WORDS_GAP, text_y(rect, fg.font));
                let words_color = if is_lit { fg.text } else { fg.secondary };
                p.text(at, words, fg.font, words_color, None);
            } else {
                p.rect_filled(rect, 2.0, color(first));
                if clip.width() >= 40.0 {
                    let color = if faded { fg.secondary } else { fg.text };
                    paint_call(p, fg, first, rect, color, !faded);
                }
            }
            p.paint_mut().push(PaintCmd::PopClip);
            if fg.selected.as_ref().is_some_and(|(name, start)| {
                bar.len() == 1 && *name == *first.name && *start == ms_of(first.start_ns)
            }) {
                p.rect_stroke(rect, 2.0, 1.5, Palette::invariant_selection().outline);
            }
        }
        if !is_small {
            let matched = !fg.filter.is_empty() && first.matches_filter(&fg.filter);
            draw_scopes(
                p,
                fg,
                &first.children,
                (y + LANE, stop),
                rows - 1,
                ancestor_match || matched,
                hovered,
            );
        }
    }
}

/// How wide the shortest call is drawn, and the gap between small ones and their words.
const TICK: f32 = 2.0;
const WORDS_GAP: f32 = 5.0;

/// What stands after small calls, and how wide it is with its gaps: nothing where it has more than
/// that `room`.
fn small_words(p: &mut Painter, fg: &FgCtx, bar: &[ProfileScope], room: f32) -> (String, f32) {
    let all = duration_text(bar.iter().map(ProfileScope::duration_ms).sum());
    let name = match bar {
        [one] => one.title.to_string(),
        _ => counted_calls(bar.len()),
    };
    let words = format!("{name} · {all}");
    let wide = p.measure_text(&words, fg.font, None).x + 2.0 * WORDS_GAP;
    match wide <= room {
        true => (words, wide),
        false => (String::new(), 0.0),
    }
}

fn about_call(scope: &ProfileScope, settings: &ProfilerSettings) -> String {
    let ms = scope.duration_ms();
    let budget = scope_budget(&scope.name, settings);
    format!(
        "{}\n{}\n{}  ·  Budget {budget:.2} ms\n{}\n{}\n{} inside\nClick to zoom",
        scope.title,
        duration_text(ms),
        pace_words(ms, budget, is_slow(ms, budget, settings)),
        scope.name,
        scope.location,
        counted_calls(scope.children.len()),
    )
}

/// The longest of the calls that are one bar.
fn about_small(bar: &[ProfileScope]) -> String {
    let mut longest: Vec<_> = bar.iter().collect();
    longest.sort_by_key(|it| std::cmp::Reverse(it.duration_ns));
    let mut lines = vec![format!("{} small calls", bar.len())];
    let line = |it: &&ProfileScope| format!("{} · {}", it.title, duration_text(it.duration_ms()));
    lines.extend(longest.iter().take(6).map(line));
    if bar.len() > 6 {
        lines.push(format!("and {} more", bar.len() - 6));
    }
    lines.push("Click to zoom to them".into());
    lines.join("\n")
}

/// The name and the time of a call in its bar.
fn paint_call(
    p: &mut Painter,
    fg: &FgCtx,
    scope: &ProfileScope,
    rect: Rect,
    color: Color,
    has_sign: bool,
) {
    const INSET: f32 = 6.0;
    let clip = rect.intersect(fg.content);
    let room = (clip.width() - INSET - 2.0).max(0.0);
    let name = short_name(&scope.title, |it| {
        p.measure_text(it, fg.font, None).x <= room
    });
    let name = p.elide(name, fg.font, room, Elide::End);
    let at = Pos2::new(clip.min.x + INSET, text_y(rect, fg.font));
    let used = p.text(at, &name, fg.font, color, None).x + 10.0;
    let ms = scope.duration_ms();
    let time = duration_text(ms);
    let time_w = p.measure_text(&time, fg.font, None).x;
    let budget = scope_budget(&scope.name, &fg.settings);
    let sign = fg
        .warning
        .filter(|_| has_sign && is_slow(ms, budget, &fg.settings));
    let sign_w = sign.map_or(0.0, |_| SIGN + SIGN_GAP);
    if used + sign_w + time_w > room {
        return;
    }
    let x = at.x + used;
    if let Some(sign) = sign {
        let center = Pos2::new(x + SIGN * 0.5, rect.center().y);
        let place = Rect::from_center_size(center, Vec2::splat(SIGN));
        p.image(place, sign, Color::WHITE);
    }
    p.text(Pos2::new(x + sign_w, at.y), &time, fg.font, color, None);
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
    reveal(state, frame, &order[i], (width, height));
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

/// Of the place in the source, and the least that the name keeps beside it.
const LOCATION: f32 = 240.0;
const NAME: f32 = 240.0;
/// Of a time, and of the number of calls.
const TIME: f32 = 108.0;
/// The same at the side of the window, where the name and this are all that has room.
const SLIM: f32 = 300.0;
const SLIM_TIME: f32 = 72.0;
const COUNT: f32 = 64.0;
/// The most that the name has: the others are right behind it, and what is left is free at the
/// right end, as in every list with columns.
const NAME_MOST: f32 = 480.0;
/// Where the name of a call starts, and what a call has more at its left than the one around it.
const CALL_LEFT: (f32, f32) = (40.0, 14.0);
const SLIM_CALL_LEFT: (f32, f32) = (32.0, 10.0);

/// The columns of a table that is `width` wide: what it says, its width, whether it ends at the
/// right, and the order that a click on it makes. Those without a width have no room. The name has
/// what the others leave, up to its most.
fn table_columns(width: f32, repeats: bool) -> [(&'static str, f32, bool, SortColumn); 7] {
    let when = |is_shown: bool, wide: f32| if is_shown { wide } else { 0.0 };
    let own = when(width >= 440.0, TIME);
    let calls = when(width >= 520.0, COUNT);
    let more = when(repeats && width >= 860.0, TIME);
    let total = if width < SLIM { SLIM_TIME } else { TIME };
    let room = width - total - own - calls - 2.0 * more;
    let location = when(room >= NAME + LOCATION, LOCATION);
    [
        (
            "Name",
            (room - location).min(NAME_MOST),
            false,
            SortColumn::Name,
        ),
        ("Location", location, false, SortColumn::Location),
        ("Total", total, true, SortColumn::TotalTime),
        ("Self", own, true, SortColumn::SelfTime),
        ("Calls", calls, true, SortColumn::CallCount),
        ("Mean", more, true, SortColumn::MeanTime),
        ("Max", more, true, SortColumn::MaxTime),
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
    let row_h = if width < SLIM { 24.0 } else { 22.0 };
    let room = ui.available_size().y;
    let table = Table {
        columns: &columns,
        row_h,
    };
    ScrollArea::new((room / row_h).floor() * row_h)
        .rows(row_h)
        .auto_shrink(false)
        .keep_gutter()
        .spacing(0.0)
        .inset(0.0)
        .show(ui, |ui| {
            for it in &threads {
                let thread = &frame.threads[it.thread];
                let row = ui.allocate(Vec2::new(ui.available_size().x, row_h));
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
                        table.call(ui, state, call, &it.rows);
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
        let sorted_w = if sorted { 13.0 } else { 0.0 };
        let left = match right {
            true => cell.max.x - w - 6.0 - sorted_w,
            false => cell.min.x + 6.0,
        };
        let at = Pos2::new(left, text_y(cell, font));
        p.text_family(at, label, font, color, None, medium);
        if sorted {
            let toward = match state.sort_direction {
                SortDirection::Descending => ChevronDirection::Down,
                SortDirection::Ascending => ChevronDirection::Up,
            };
            let center = Pos2::new(left + w + 9.0, cell.center().y);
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
    columns: &'a Columns,
    row_h: f32,
}

impl Table<'_> {
    /// One of `rows`. A click folds the calls inside it.
    fn call(&self, ui: &mut Ui, state: &mut ProfilerState, call: &CallRow, rows: &[CallRow]) {
        let style = ui.style();
        let (font, palette) = (style.fonts.body, style.palette);
        let row = ui.allocate(Vec2::new(ui.available_size().x, self.row_h));
        if row.max.y < ui.clip_rect().min.y || row.min.y > ui.clip_rect().max.y {
            return;
        }
        let ms = |ns: i64| ns as f64 / 1e6;
        let budget = scope_budget(&call.name, &state.settings);
        let is_slow = is_slow(ms(call.total_ns), budget, &state.settings);
        ui.name_next(&format!("call {}", call.name));
        let id = Id::new("profiler call").with(&call.path);
        let (response, focus) = ui.interact_focusable(id, row);
        let is_open = call.children.unwrap_or(false);
        if response.clicked && is_open && state.filter_text.is_empty() {
            state.folded_calls.insert(call.path.clone());
        } else if response.clicked {
            state.folded_calls.remove(&call.path);
        }
        let is_under = ui.contains_pointer(row);
        if is_under {
            ui.painter().hovered_row(row, 0.0, &style);
        }
        if focus {
            ui.painter()
                .row_focus_ring(row, style.rounding.small, &style);
        }
        if is_under || focus {
            let info = format!(
                "{}\n{}\n{}\n{}  ·  Mean {}  ·  Max {}\nTotal {}  ·  Self {}\n{}  ·  Budget {budget:.2} ms",
                call.title,
                call.name,
                call.location,
                counted_calls(call.calls),
                duration_text(ms(call.mean_ns())),
                duration_text(ms(call.longest_ns)),
                duration_text(ms(call.total_ns)),
                duration_text(ms(call.own_ns)),
                pace_words(ms(call.total_ns), budget, is_slow),
            );
            tip_of_row(ui, row, focus, &info);
        }

        let (start, step) = match self.columns[2].1 == SLIM_TIME {
            true => SLIM_CALL_LEFT,
            false => CALL_LEFT,
        };
        let left = row.min.x + start + call.depth as f32 * step;
        if let Some(is_open) = call.children {
            let center = Pos2::new(left - 10.0, row.center().y);
            fold_mark(&mut ui.painter(), center, is_open, &style);
        }
        let name_w = self.columns[0].1;
        // The sign of a slow call is before the narrow column of its time.
        let sign = match is_slow && self.columns[2].1 == SLIM_TIME {
            true => SIGN + SIGN_GAP,
            false => 0.0,
        };
        let room = (row.min.x + name_w - 6.0 - sign - left).max(24.0);
        let mut p = ui.painter();
        let mut wide = |it: &str| p.measure_text(it, font, None).x;
        let name = short_name(&call.title, |it| wide(it) <= room);
        let name = if wide(name) <= room {
            name.to_string()
        } else {
            // "…Mesh Data" and "…Debug Draw Data": both begin with "Prepare".
            let near = rows.iter().filter(|it| it.depth == call.depth);
            let near: Vec<_> = near
                .map(|it| short_name(&it.title, |_| false).to_string())
                .collect();
            shorter_name(name, &near, room, |it| letter_width(it, &mut wide))
        };
        let at = Pos2::new(left, text_y(row, font));
        marked_text(ui, at, &name, &state.filter_text, font, palette.text);

        let total = ms(call.total_ns);
        let quiet = palette.text_secondary;
        let mut x = row.min.x + name_w;
        for &(label, width, _, key) in self.columns[1..].iter().filter(|it| it.1 > 0.0) {
            let cell = Rect::from_min_size(Pos2::new(x, row.min.y), Vec2::new(width, row.height()));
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
                    let text = p.elide_family(&text, font, width - 12.0, Elide::Middle, family);
                    let w = p.measure_text_family(&text, font, None, family).x;
                    let left = match is_count {
                        true => cell.max.x - 6.0 - w,
                        false => cell.min.x + 6.0,
                    };
                    let at = Pos2::new(left, text_y(cell, font));
                    p.text_family(at, &text, font, color, None, family);
                    continue;
                }
            };
            // The whole says whether it is slow: its parts need no sign of their own.
            let has_sign = is_slow && key == SortColumn::TotalTime;
            paint_time(ui, cell, time, has_sign, color);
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

/// Of the striped end of a budget bar that goes on beyond the scale.
const BEYOND: f32 = 8.0;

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
    if actual > budget_ms * 2.0 {
        let end = Rect::from_min_max(Pos2::new(rect.max.x - BEYOND, rect.min.y), rect.max);
        p.rect_filled(end, 0.0, track_bg);
        stripes(p, end, color);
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

/// A line of the budget page.
struct BudgetRow {
    name: &'static str,
    ms: f64,
    /// What it may take. `None`: what is left of the frame.
    limit: Option<f64>,
}

/// The frame, its parts, and the time in which none of them ran. Parts can run at the same time,
/// and one can be inside another: physics is one of the ECS systems.
fn budgets(frame: &ProfileFrame, settings: &ProfilerSettings) -> Vec<BudgetRow> {
    let whole = frame.duration_ms();
    let mut rows = vec![BudgetRow {
        name: "Frame",
        ms: whole,
        limit: Some(f64::from(settings.slow_threshold_ms)),
    }];
    for part in budget::FRAME_BUDGET.categories {
        if let Some(ms) = budget::scope_total_ms(frame, part.scopes) {
            rows.push(BudgetRow {
                name: part.name,
                ms,
                limit: Some(part.budget_ms),
            });
        }
    }
    let rest = whole - budget::measured_ms(frame);
    if rest >= 0.005 {
        rows.push(BudgetRow {
            name: "Not measured",
            ms: rest,
            limit: None,
        });
    }
    rows
}

/// Of a row, and of one in a narrow panel, where the bar is below the words.
const BUDGET_ROW: f32 = 24.0;
const SLIM_BUDGET_ROW: f32 = 36.0;

impl BudgetRow {
    fn height(is_slim: bool) -> f32 {
        if is_slim {
            SLIM_BUDGET_ROW
        } else {
            BUDGET_ROW
        }
    }

    fn show(&self, ui: &mut Ui, width: f32, is_slim: bool) {
        let style = ui.style();
        let (font, palette) = (style.fonts.body, style.palette);
        let warning = ui.ctx().icons.warning;
        let row = ui.allocate(Vec2::new(width, Self::height(is_slim)));
        if !in_view(ui, row) {
            return;
        }
        let line = Rect::from_min_size(row.min, Vec2::new(width, 22.0));
        let y = text_y(line, font);
        let is_over = self.limit.is_some_and(|limit| self.ms > limit);
        // Red is for the frame. A part of it that is over its own budget has the sign.
        let is_red = is_over && self.name == "Frame";
        let red = Palette::invariant_status().error;
        let mut p = ui.painter();
        let at = Pos2::new(line.min.x + 6.0, y);
        p.text(at, self.name, font, palette.text, None);

        let time = duration_text(self.ms);
        let value = match self.limit {
            Some(limit) => format!("{} / {limit:.2} ms", time.trim_end_matches(" ms")),
            None => time.clone(),
        };
        let mono = FontFamily::Mono;
        let value_w = p.measure_text_family(&value, font, None, mono).x;
        let mut left = line.max.x - 6.0 - value_w;
        let color = if is_red { red } else { palette.text };
        p.text_family(Pos2::new(left, y), &value, font, color, None, mono);
        let about = match self.limit {
            Some(limit) => {
                let share = budget_share(self.ms, limit);
                let medium = FontFamily::Medium;
                let w = p.measure_text_family(&share, font, None, medium).x;
                // A narrow panel has it only under the pointer, and in the bar.
                if !is_slim {
                    left = line.max.x - BUDGET_TIME - w;
                    let quiet = palette.text_secondary;
                    let color = if is_red { red } else { quiet };
                    p.text_family(Pos2::new(left, y), &share, font, color, None, medium);
                }
                if let Some(sign) = warning.filter(|_| is_over && !is_red) {
                    let center = Pos2::new(left - SIGN_GAP - SIGN * 0.5, line.center().y);
                    let place = Rect::from_center_size(center, Vec2::splat(SIGN));
                    p.image(place, sign, Color::WHITE);
                }
                let bar = match is_slim {
                    true => Rect::from_min_max(
                        Pos2::new(row.min.x + 6.0, row.min.y + 23.0),
                        Pos2::new(row.max.x - 6.0, row.min.y + 29.0),
                    ),
                    false => Rect::from_min_max(
                        Pos2::new(row.min.x + BUDGET_COLUMNS[0], line.center().y - 4.0),
                        Pos2::new(row.max.x - BUDGET_COLUMNS[2], line.center().y + 4.0),
                    ),
                };
                let fill = if is_red { red } else { tone(0).bright };
                let marker = palette.text;
                budget_bar(&mut p, bar, self.ms, limit, fill, palette.input, marker);
                format!(
                    "{}  ·  {time}\n{}\nThe line in the middle of the bar is 100%: the budget, {limit:.2} ms",
                    self.name,
                    against(self.ms, limit, "budget")
                )
            }
            None => format!(
                "{}  ·  {time}\nThe rest of the frame, such as the wait for the graphics card",
                self.name
            ),
        };
        Tooltip::new(about).show_for(ui, row);
    }
}

/// Whether all of a row is in sight: one that the edge of the panel would cut is not drawn.
fn in_view(ui: &Ui, row: Rect) -> bool {
    let view = ui.clip_rect();
    row.min.y >= view.min.y - 1.0 && row.max.y <= view.max.y + 1.0
}

fn budget_body(ui: &mut Ui, state: &mut ProfilerState) {
    let Some(frame) = state.selected_frame().cloned() else {
        return;
    };
    let room = ui.available_size().x;
    let origin = ui.cursor();
    let width = room.min(BUDGET_COLUMNS.iter().sum());
    let is_slim = width < 440.0;
    let filter = state.filter_text.to_lowercase();
    let matches = |label: &str| label.to_lowercase().contains(&filter);
    let mut rows = budgets(&frame, &state.settings);
    rows.retain(|row| matches(row.name));
    if !rows.is_empty() {
        budget_heading(ui, width, is_slim);
    }
    for row in &rows {
        row.show(ui, width, is_slim);
    }
    let rc = frame.render_counters.as_ref();
    let xc = frame.resource_counters.as_ref();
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
        if rows.is_empty() {
            let rect = Rect::from_min_size(ui.cursor(), Vec2::new(width, 92.0));
            if EmptyState::nothing_matches(&state.filter_text).show(ui, rect) {
                state.filter_text.clear();
            }
            ui.allocate(rect.size());
        }
        return;
    }
    const GAP: f32 = 32.0;
    const COUNTERS: f32 = 320.0;
    if room >= width + GAP + COUNTERS && !rows.is_empty() {
        // Both headings are on one line.
        let start = origin + Vec2::new(width + GAP, 2.0);
        let row = ui.style().metrics.control_height + COUNTER_GAP;
        let size = Vec2::new(COUNTERS, 24.0 + counters.len() as f32 * row);
        let rect = Rect::from_min_size(start, size);
        let id = Id::new("latest counters");
        ui.run_at(rect, Direction::TopDown, id, BARE, |ui| {
            counter_rows(ui, &counters)
        });
        if rect.max.y > ui.cursor().y {
            ui.add_space(rect.max.y - ui.cursor().y);
        }
    } else {
        ui.add_space(6.0);
        counter_rows(ui, &counters);
    }
}

/// The scale of the bars, and what the numbers are.
fn budget_heading(ui: &mut Ui, width: f32, is_slim: bool) {
    let style = ui.style();
    let (size, quiet) = (style.fonts.small, style.palette.text_secondary);
    let header = ui.allocate(Vec2::new(width, 22.0));
    let y = text_y(header, size);
    let mut p = ui.painter();
    let mut ends_at = |x: f32, part: f32, text: &str| {
        let w = p.measure_text(text, size, None).x;
        p.text(Pos2::new(x - w * part, y), text, size, quiet, None);
    };
    if !is_slim {
        let [name_w, _, numbers_w] = BUDGET_COLUMNS;
        let bar = (header.min.x + name_w, header.max.x - numbers_w);
        ends_at((bar.0 + bar.1) * 0.5, 0.5, "100%");
        ends_at(bar.1, 1.0, "≥200%");
    }
    ends_at(header.max.x - 6.0, 1.0, "Time / budget");
}

const COUNTER_GAP: f32 = 4.0;

fn counter_rows(ui: &mut Ui, counters: &[(&str, u64)]) {
    const FIELD: f32 = 160.0;
    let width = ui.available_size().x.min(320.0);
    let height = ui.style().metrics.control_height;
    SectionTitle::new("Counters")
        .first()
        .max_width(width)
        .show(ui);
    ui.add_space(4.0);
    for (label, value) in counters {
        let row = Rect::from_min_size(ui.cursor(), Vec2::new(width, height));
        if in_view(ui, row) {
            FormRow::new(label)
                .max_field(FIELD)
                .no_reset()
                .show(ui, |ui| {
                    ReadSlot::number(&group_digits(*value), "").show(ui);
                });
        } else {
            ui.allocate(row.size());
        }
        ui.add_space(COUNTER_GAP);
    }
}

// ── popups ──────────────────────────────────────────────────────────────────

/// Of a field in the list of the target.
const FIELD: f32 = 160.0;

/// What a frame and a call may take. The presets set both.
fn limit_rows(ui: &mut Ui, settings: &mut ProfilerSettings) {
    FormRow::new("Preset").show(ui, |ui| {
        let names = PRESETS.map(|(name, ..)| name);
        let size = Vec2::new(
            segmented_width(ui, &names),
            ui.style().metrics.control_height,
        );
        let rect = ui.allocate(size);
        let current = preset_of(settings.slow_threshold_ms).unwrap_or(names.len());
        if let Some(i) = SegmentedControl::new("budget preset", &names).show(ui, rect, current) {
            let (_, slow, budget) = PRESETS[i];
            (settings.warning_threshold_ms, settings.slow_threshold_ms) = (slow, budget);
        }
    });
    let defaults = ProfilerSettings::default();
    let slow = settings.warning_threshold_ms;
    let budget = settings.slow_threshold_ms;
    for (name, about, value, default, range) in [
        (
            "Target",
            "A frame that takes longer is red above this line.",
            &mut settings.slow_threshold_ms,
            defaults.slow_threshold_ms,
            (slow + 0.1)..=1000.0,
        ),
        (
            "Warn above",
            "A call that takes longer has the sign of a warning.",
            &mut settings.warning_threshold_ms,
            defaults.warning_threshold_ms,
            0.1..=(budget - 0.1).max(0.1),
        ),
    ] {
        if name == "Warn above" {
            // It is for calls, and not for frames as what is above it.
            ui.add_space(8.0);
        }
        let help = format!("{about}\n{:.2}–{:.2} ms", range.start(), range.end());
        let reset = default.clamp(*range.start(), *range.end());
        let row = FormRow::new(name)
            .max_field(FIELD)
            .help(&help)
            .reset((*value != reset).then(|| format!("{reset:.2} ms")))
            .show(ui, |ui| {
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
}

/// How many frames there are to look at.
fn history_rows(ui: &mut Ui, settings: &mut ProfilerSettings) {
    let defaults = ProfilerSettings::default();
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
            .max_field(FIELD)
            .help(&help)
            .reset((*value != default).then(|| format!("{} {unit}", group_digits(default as u64))))
            .show(ui, |ui| {
                DragValue::int(&mut field, range)
                    .width(FIELD)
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
}

/// The lines behind the calls, and the numbers of the ruler.
fn line_rows(ui: &mut Ui, settings: &mut ProfilerSettings) {
    let defaults = ProfilerSettings::default();
    let row = FormRow::new("Smallest step")
        .help("Two numbers of the ruler are never closer than this.")
        .max_field(FIELD)
        .reset((settings.grid_spacing_ms != defaults.grid_spacing_ms).then_some("1 ms"))
        .show(ui, |ui| {
            ComboBox::new("profiler_grid_major")
                .selected_text(format!("{} ms", settings.grid_spacing_ms))
                .width(FIELD)
                .show_ui(ui, |ui| {
                    for v in [0.1f32, 0.5, 1.0, 2.0, 5.0, 10.0] {
                        let text = format!("{v} ms");
                        SelectableValue::new(&mut settings.grid_spacing_ms, v, text).show(ui);
                    }
                });
        });
    if row.reset {
        settings.grid_spacing_ms = defaults.grid_spacing_ms;
    }
    let row = FormRow::new("Lines per step")
        .help("The fine lines between two numbers of the ruler.")
        .max_field(FIELD)
        .reset((settings.sub_grid_divisions != defaults.sub_grid_divisions).then_some("4"))
        .show(ui, |ui| {
            let now = match settings.sub_grid_divisions {
                0 => "None".to_string(),
                lines => lines.to_string(),
            };
            ComboBox::new("profiler_grid_sub")
                .selected_text(now)
                .width(FIELD)
                .show_ui(ui, |ui| {
                    for (v, label) in [(0u8, "None"), (2, "2"), (4, "4"), (5, "5"), (10, "10")] {
                        SelectableValue::new(&mut settings.sub_grid_divisions, v, label).show(ui);
                    }
                });
        });
    if row.reset {
        settings.sub_grid_divisions = defaults.sub_grid_divisions;
    }
}

/// The limit for a slow call and the budget of a frame, in ms.
const PRESETS: [(&str, f32, f32); 3] = [
    ("30 FPS", 16.0, 33.33),
    ("60 FPS", 5.0, 16.67),
    ("144 FPS", 2.0, 6.94),
];

/// The preset with this budget, as far as its two decimals show.
fn preset_of(budget: f32) -> Option<usize> {
    let is_it = |(_, _, ms): &(&str, f32, f32)| (ms - budget).abs() < 0.005;
    PRESETS.iter().position(is_it)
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
            Label::new("Click a bar to pause at its frame. Scroll for older ones, right-click to sort or to clear them. Red is over the target. A slow call has the sign of a warning. A bar with a gap at its top is longer than the scale.")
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
    use super::super::test_screen::TestScreen;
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
        let settings = ProfilerSettings {
            warning_threshold_ms: 4.0,
            ..ProfilerSettings::default()
        };
        assert!(!is_slow(4.0, 8.0, &settings));
        assert!(is_slow(4.01, 8.0, &settings));
        assert_eq!(pace_words(8.0, 8.0, true), "Slow, but within the budget");
        // A budget under the limit for slow calls is the only one that counts.
        assert!(is_slow(3.0, 2.0, &settings));
        assert_eq!(pace_words(3.0, 2.0, true), "1.00 ms over the budget");
    }

    #[test]
    fn the_preset_that_is_set_is_the_one_that_shows() {
        assert_eq!(
            preset_of(ProfilerSettings::default().slow_threshold_ms),
            Some(1)
        );
        assert_eq!(preset_of(1000.0 / 60.0), Some(1));
        assert_eq!(preset_of(20.0), None);
    }

    #[test]
    fn a_budget_is_a_share_until_it_is_over() {
        assert_eq!(budget_share(1.0, 4.0), "25%");
        assert_eq!(budget_share(4.0, 4.0), "100%");
        assert_eq!(budget_share(65.9, 16.67), "4.0× the budget");
        assert_eq!(budget_share(4.01, 4.0), "Just over");
    }

    #[test]
    fn the_rows_of_the_budget_add_up_to_the_frame() {
        let step = call("physics_step", 0, 3, vec![]);
        let of = |ms| {
            frame(vec![thread(
                "main",
                1,
                vec![call("App::update", 0, ms, vec![step.clone()])],
            )])
        };
        let settings = ProfilerSettings::default();
        let rows = budgets(&of(40), &settings);
        let names: Vec<_> = rows.iter().map(|it| it.name).collect();
        assert_eq!(names, ["Frame", "Physics", "Not measured"]);
        let parts: f64 = rows[1..].iter().map(|it| it.ms).sum();
        assert!((rows[0].ms - parts).abs() < 1e-9);
        assert_eq!(rows[2].limit, None);
        // What runs at the same time, or inside of another part, takes its time once.
        let step = |from, ms| call("physics_step", from, ms, vec![]);
        let systems = call("ecs_systems", 0, 20, vec![step(5, 10)]);
        let both = frame(vec![
            thread("a", 1, vec![systems]),
            thread("b", 0, vec![step(10, 15)]),
        ]);
        let rows = budgets(&both, &settings);
        let rest = rows.last().unwrap();
        assert_eq!((rest.name, rest.ms.round()), ("Not measured", 15.0));
        let all = frame(vec![thread("a", 0, vec![step(0, 40)])]);
        assert_eq!(budgets(&all, &settings).len(), 2, "nothing is left");
    }

    /// The panel where it has `size`.
    fn panel(ui: &mut Ui, state: &mut ProfilerState, size: Vec2) {
        let rect = Rect::from_min_size(Pos2::ZERO, size);
        ui.run_at(rect, Direction::TopDown, Id::new("panel"), BARE, |ui| {
            contents(ui, state, &HashMap::new(), rect);
        });
    }

    /// With so many frames, paused at the newest one.
    fn paused_at_the_newest(count: u64) -> ProfilerState {
        let mut state = ProfilerState::default();
        state.settings.history_capacity = count as usize;
        for frame_number in 0..count {
            let work = call("physics_step", 0, 30, vec![]);
            let frame = ProfileFrame {
                frame_number: 1_000_000 + frame_number,
                ..frame(vec![thread("main", 0, vec![work])])
            };
            state.push_frame(frame.into());
        }
        state.is_paused = true;
        assert_eq!(state.selected_frame_index, Some(count as usize - 1));
        state
    }

    #[test]
    fn a_narrow_strip_has_no_room_for_the_number_and_then_for_no_line() {
        let Some(mut screen) = TestScreen::new(Vec2::new(1000.0, 900.0)) else {
            return;
        };
        for is_paused in [true, false] {
            let mut state = paused_at_the_newest(300);
            state.is_paused = is_paused;
            for width in (20..200).rev() {
                let size = Vec2::new(width as f32, 800.0);
                screen.frame(vec![], |ui| panel(ui, &mut state, size));
            }
        }
    }

    #[test]
    fn fewer_frames_to_keep_leave_the_strip_whole() {
        let Some(mut screen) = TestScreen::new(Vec2::new(1000.0, 900.0)) else {
            return;
        };
        // All but the 300 that it keeps by default go with the click on Reset.
        let mut state = paused_at_the_newest(500);
        let size = Vec2::new(300.0, 800.0);
        for button in ["frame budget", "Reset"] {
            screen.click(button, |ui| panel(ui, &mut state, size));
        }
        assert_eq!(state.frame_history.len(), 300);
        assert_eq!(state.selected_frame_index, Some(299));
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
                    render_counters: None,
                    resource_counters: None,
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
            title: plain_name(name).into(),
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
            render_counters: None,
            resource_counters: None,
            threads,
        }
    }

    #[test]
    fn every_thread_keeps_its_first_row_and_the_others_share_the_room() {
        let deep = |depth| (0..depth).fold(vec![], |inside, _| vec![call("any", 0, 40, inside)]);
        // Three rows of calls and six.
        let frame = frame(vec![
            thread("main", 2, deep(3)),
            thread("renderer", 5, deep(6)),
        ]);
        let mut state = ProfilerState::default();
        let rows = |state: &ProfilerState, height| {
            let lanes = lanes(&frame, state, 20.0, height);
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
        let places = lanes(&frame, &state, 20.0, 190.0);
        assert_eq!(places[1].y, HEADER + 3.0 * LANE + LANE_GAP);
        assert_eq!(places[1].row(1), places[1].y + HEADER + LANE);
        // Rows that earlier frames had keep their room, and are none to show.
        state.rows_seen.insert("main".into(), 6);
        assert_eq!(rows(&state, 190.0), [(3, 0), (3, 3)]);
        assert_eq!(rows(&state, 2000.0), [(6, 0), (6, 0)]);
        state.rows_seen.clear();
        // An unfolded one has all its rows, and a closed one leaves its room to the others.
        state.unfolded_threads.insert("renderer".into());
        assert_eq!(rows(&state, 190.0), [(1, 2), (6, 0)]);
        state.unfolded_threads.clear();
        state.collapsed_threads.insert("main".into());
        assert_eq!(rows(&state, 190.0), [(0, 0), (6, 0)]);
    }

    #[test]
    fn calls_too_small_to_see_are_one_bar() {
        // 1 px for 1 ms.
        let scale = 1.0;
        let small = |start| call("small", start, 1, vec![call("inner", start, 1, vec![])]);
        let row = vec![
            small(0),
            small(2),
            small(4),
            call("large", 6, 90, vec![]),
            small(97),
        ];
        assert_eq!(in_next_bar(&row, scale), 3);
        assert_eq!(in_next_bar(&row[3..], scale), 1);
        assert_eq!(in_next_bar(&row[4..], scale), 1);
        // What is in the small ones has no row of its own until they are large enough.
        assert_eq!(rows_of_bars(&row, scale), 1);
        assert_eq!(rows_of_bars(&row, 12.0), 2);
        assert_eq!(in_next_bar(&row, 12.0), 1);
        // Two that are far apart are two bars.
        let apart = [small(0), small(300)];
        assert_eq!(in_next_bar(&apart, scale), 1);
        assert_eq!((in_next_bar(&[], scale), rows_of_bars(&[], scale)), (0, 0));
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
        // The low dock of 216 px keeps it, and one that is lower still does not.
        assert_eq!(strip_height(186.0 - 28.0, 186.0), 28.0 + gaps);
        assert_eq!(strip_height(120.0, 148.0), 0.0);
    }

    #[test]
    fn the_names_of_a_table_have_what_its_numbers_leave() {
        let wide = |width, repeats| table_columns(width, repeats).map(|it| it.1);
        let [name, location, total, own, calls, mean, max] = wide(1570.0, false);
        assert_eq!(name, NAME_MOST);
        assert_eq!((location, total, own, calls), (LOCATION, TIME, TIME, COUNT));
        assert_eq!((mean, max), (0.0, 0.0));
        assert_eq!(wide(1570.0, true)[5], TIME);
        assert_eq!(wide(900.0, false)[0], 900.0 - LOCATION - 2.0 * TIME - COUNT);
        // At the side of the window only the name and its time are left.
        assert_eq!(
            wide(320.0, true),
            [320.0 - TIME, 0.0, TIME, 0.0, 0.0, 0.0, 0.0]
        );
        assert_eq!(wide(200.0, true)[..3], [200.0 - SLIM_TIME, 0.0, SLIM_TIME]);
    }

    #[test]
    fn a_time_is_named_against_its_limit() {
        assert_eq!(against(39.3, 16.7, "target"), "22.60 ms over the target");
        assert_eq!(against(8.0, 16.7, "budget"), "Within the budget");
        assert_eq!(target_text(16.67), "Target 60 FPS");
        assert_eq!(target_text(20.0), "Target 20 ms");
        assert_eq!(duration_text(0.4), "0.40 ms");
        assert_eq!(duration_text(17.04), "17.04 ms");
        assert_eq!(duration_text(999.99), "999.99 ms");
        assert_eq!(duration_text(3117.2), "3.117 s");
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
        assert_eq!(short_name("App · Render", fits(20)), "App · Render");
        assert_eq!(short_name("App · Render", fits(8)), "Render");
        assert_eq!(short_name("Record Crusty", fits(8)), "Record Crusty");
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
