//! Profiler panel rendered with crusty-gui.
//!
//! Toolbar, frame history and flamegraph follow the reference design; Table
//! and Budget views are redesigned (user-approved deviation). Settings /
//! Info / Tracy popups are real floating windows.

use super::widgets::{bar_button, segmented_control};
use crusty_gui::context::{Align, Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::paint::{PaintCmd, Painter, RectShape};
use crusty_gui::text::Elide;
use crusty_gui::widgets::{
    paint_chevron, show_tooltip_for, Button, ChevronDirection, ComboBox, DragValue, EmptyState,
    Label, Popup, ScrollArea, SearchField, SelectableValue, Window,
};
use std::collections::HashMap;

use super::profiler::data::{
    FrameBarScale, FrameHistoryMode, FrameStatistics, ProfileFrame, ProfileScope, ProfilerSettings,
    ProfilerState, ProfilerView, SortColumn, SortDirection,
};
use super::profiler::scope_colors::scope_category;
use super::profiler::{budget, ProfilerPanel};
use super::theme::Palette;

/// Threshold color for table time cells (settings-driven).
fn time_color(ms: f64, settings: &ProfilerSettings) -> Color {
    let st = Palette::invariant_status();
    if ms < settings.fast_threshold_ms as f64 {
        st.success
    } else if ms < settings.warning_threshold_ms as f64 {
        st.warning
    } else if ms < settings.slow_threshold_ms as f64 {
        st.overridden
    } else {
        st.error
    }
}

/// Top-left y so text of `font` px sits vertically centered in `rect`.
fn text_y(rect: Rect, font: f32) -> f32 {
    rect.min.y + (rect.height() - font * 1.25) * 0.5
}

/// A label vertically centered against button-height rows. A plain `Label`
/// allocates only its text height and so rides high next to padded buttons.
fn row_label(ui: &mut Ui, text: &str, font: f32, color: Color) {
    let style = ui.style();
    let row_h = style.fonts.body * 1.25 + style.spacing.button_padding.y * 2.0;
    let w = ui.text_mut().measure(text, font, None).x;
    let rect = ui.allocate(Vec2::new(w, row_h));
    ui.painter().text(
        Pos2::new(rect.min.x, text_y(rect, font)),
        text,
        font,
        color,
        None,
    );
}

fn fmt_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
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
        padding: Vec2::new(4.0 * s, 0.0),
        spacing: 0.0,
    };
    ui.run_at(
        rect,
        Direction::TopDown,
        Id::new("engine_profiler_panel"),
        opts,
        |ui| {
            if !puffin::are_scopes_on() {
                disabled_screen(ui, s);
                return;
            }
            let state = &mut panel.state;

            let anchor = toolbar(ui, state, icons);
            frame_history(ui, s, state);
            if state.frame_history.is_empty() {
                let rect = Rect::from_min_max(ui.cursor(), ui.available().max);
                let mut empty = EmptyState::new("No frames captured");
                if state.is_paused {
                    empty = empty.button(Button::new("Resume capture"));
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
            settings_popup(ui, s, state, anchor);
            info_popup(ui, s, state, anchor);
            tracy_popup(ui, s, state, anchor);
        },
    );
}

fn disabled_screen(ui: &mut Ui, s: f32) {
    let style = ui.style();
    ui.add_space((ui.available_size().y * 0.35).max(20.0 * s));
    ui.horizontal_aligned(Align::Center, |ui| {
        Label::new("Profiling is disabled").size(16.0 * s).show(ui);
    });
    ui.add_space(10.0 * s);
    ui.horizontal_aligned(Align::Center, |ui| {
        Label::new("Press F12 to enable profiling")
            .color(style.palette.text_secondary)
            .show(ui);
    });
    ui.add_space(10.0 * s);
    ui.horizontal_aligned(Align::Center, |ui| {
        if Button::new("Enable Profiling").show(ui).clicked {
            puffin::set_scopes_on(true);
        }
    });
}

// ── toolbar ─────────────────────────────────────────────────────────────────

fn toolbar(ui: &mut Ui, state: &mut ProfilerState, icons: &HashMap<String, TextureId>) -> Pos2 {
    let style = ui.style();
    let size = style.metrics.control_height;
    let width = ui.available_size().x;
    let narrow = width < 440.0;
    let has_zoom = width >= 600.0 && state.current_view == ProfilerView::Flamegraph;
    let stats = state.frame_statistics();
    let icon = |stem: &str, tip: &str| {
        bar_button(icons.get(stem), "")
            .exact_size(Vec2::splat(size))
            .ghost()
            .tooltip(tip)
    };
    ui.row(size + 4.0, |ui| {
        ui.set_spacing(4.0);
        ui.name_next("pause");
        let pause = if state.is_paused {
            icon("play", "Resume capture (Space)")
        } else {
            icon("pause", "Pause capture (Space)")
        };
        if pause.toggled(state.is_paused).show(ui).clicked {
            state.toggle_pause();
        }
        ui.name_next("Clear");
        if icon("delete", "Clear captured frames").show(ui).clicked {
            state.clear();
        }
        let views = [
            ProfilerView::Flamegraph,
            ProfilerView::Table,
            ProfilerView::Budget,
        ];
        let labels = ["Flamegraph", "Table", "Budget"];
        let current = state.current_view as usize;
        if narrow {
            ui.name_next("view");
            ComboBox::new("profiler_view")
                .width(97.0)
                .selected_text(labels[current])
                .show_ui(ui, |ui| {
                    for (name, view) in labels.into_iter().zip(views) {
                        SelectableValue::new(&mut state.current_view, view, name).show(ui);
                    }
                });
        } else {
            let rect = ui.allocate(Vec2::new(246.0, size));
            if let Some(i) = segmented_control(ui, "profiler_mode", rect, &labels, current, true) {
                state.current_view = views[i];
            }
        }
        let reserve = if has_zoom { 142.0 } else { 0.0 };
        let room = ui.available_size().x - size - 4.0 - reserve;
        let hint = if room < 124.0 {
            "Find"
        } else if state.current_view == ProfilerView::Budget {
            "Search budgets"
        } else {
            "Search scopes"
        };
        SearchField::new(&mut state.filter_text, hint)
            .name("filter")
            .width(room.clamp(40.0, 200.0))
            .show(ui);
        if has_zoom {
            if bar_button(icons.get("focus"), "Fit")
                .ghost()
                .tooltip("Fit frame (R)")
                .show(ui)
                .clicked
            {
                state.reset_flamegraph_view();
            }
            for (name, factor, hint) in [("½×", 0.5, "Zoom out (-)"), ("2×", 2.0, "Zoom in (+)")]
            {
                if Button::new(name)
                    .exact_size(Vec2::new(32.0, size))
                    .ghost()
                    .tooltip(hint)
                    .show(ui)
                    .clicked
                {
                    zoom_center(state, width, factor);
                }
            }
        }
        let room = (ui.available_size().x - size - 4.0).max(0.0);
        if let Some(frame) = state.selected_frame() {
            let dur = frame.duration_ms();
            let text = format!(
                "{dur:.2} ms  ·  {:.0} FPS  ·  Avg {:.2} ms",
                1000.0 / dur,
                stats.avg_duration_ms
            );
            let font = style.fonts.body;
            let sz = ui.painter().measure_text(&text, font, None);
            if room > sz.x + 8.0 {
                ui.add_space(room - sz.x - 8.0);
                let rect = ui.allocate(Vec2::new(sz.x + 8.0, size));
                ui.painter().text(
                    Pos2::new(rect.min.x, rect.center().y - sz.y * 0.5),
                    &text,
                    font,
                    style.palette.text,
                    None,
                );
                if ui.contains_pointer(rect) {
                    ui.tooltip_for(rect, &frame_info(frame, &stats));
                }
            } else {
                ui.add_space(room + 4.0);
            }
        } else {
            ui.add_space(room + 4.0);
        }
        ui.name_next("options");
        let button = icon("settings", "Profiler options and help").show(ui);
        let id = Id::new("profiler_options");
        if button.clicked {
            Popup::toggle(ui, id);
        }
        Popup::new(id, button.rect, 220.0).show(ui, |ui| {
            ui.menu_group_header("Frame history");
            for (name, mode) in [
                ("Live", FrameHistoryMode::Live),
                ("Slowest", FrameHistoryMode::Slowest),
            ] {
                if ui.menu_choice(name, state.frame_history_mode == mode) {
                    state.frame_history_mode = mode;
                    state.is_paused = mode == FrameHistoryMode::Slowest;
                    state.frame_history_scroll = 0;
                    if !state.is_paused {
                        state.selected_frame_index = state.frame_history.len().checked_sub(1);
                    }
                }
            }
            ui.separator();
            if !has_zoom && state.current_view == ProfilerView::Flamegraph {
                if ui.menu_item_shortcut("Fit frame", "R", true) {
                    state.reset_flamegraph_view();
                }
                if ui.menu_item_shortcut("Zoom in", "+", true) {
                    zoom_center(state, width, 2.0);
                }
                if ui.menu_item_shortcut("Zoom out", "-", true) {
                    zoom_center(state, width, 0.5);
                }
                ui.separator();
            }
            if ui.menu_item("Settings…") {
                state.show_settings = true;
            }
            if ui.menu_item("Keys and help") {
                state.show_info = true;
            }
            if ui.menu_item("Connect Tracy…") {
                state.show_tracy_popup = true;
            }
        });
        Pos2::new(button.rect.max.x, button.rect.max.y + 4.0)
    })
}

fn frame_info(frame: &ProfileFrame, stats: &FrameStatistics) -> String {
    let dur = frame.duration_ms();
    format!("Frame #{}  ·  {dur:.2} ms ({:.0} FPS)\n{} threads, {} scopes  ·  {:.1} KB captured\n{} frames  ·  Avg {:.2} ms ({:.0} FPS)\nMin {:.2} ms  ·  Max {:.2} ms",
        frame.frame_number,1000.0/dur,frame.thread_count(),frame.total_scopes,frame.data_size_bytes as f64/1024.0,
        stats.frame_count,stats.avg_duration_ms,stats.avg_fps,stats.min_duration_ms,stats.max_duration_ms)
}

// A startup outlier should not flatten the rest of the capture. Mark clipped bars.
fn history_scale(display: &[(usize, f64)], scale: FrameBarScale) -> f64 {
    if scale == FrameBarScale::Fixed {
        return 50.0;
    }
    let mut durations: Vec<_> = display.iter().map(|(_, ms)| *ms).collect();
    let index = durations.len().saturating_mul(95) / 100;
    if durations.is_empty() {
        return 36.0;
    }
    let (_, high, _) = durations.select_nth_unstable_by(index, f64::total_cmp);
    (*high * 1.12).max(36.0)
}

fn frame_history(ui: &mut Ui, s: f32, state: &mut ProfilerState) {
    let style = ui.style();
    if state.frame_history.is_empty() {
        return;
    }
    let chart_h = 32.0 * s;
    let area = ui.allocate(Vec2::new(ui.available_size().x, chart_h));
    let chart = Rect::from_min_max(
        area.min,
        Pos2::new((area.max.x - 56.0).max(area.min.x + 3.0), area.max.y),
    );
    let total = state.frame_history.len();
    let mut max_bars = ((chart.width() / 3.0) as usize).max(1);
    if state.settings.max_display_bars != 0 {
        max_bars = max_bars.min(state.settings.max_display_bars);
    }
    let n = max_bars.min(total).max(1);
    let overflow = total.saturating_sub(n);

    if !state.is_paused {
        state.frame_history_scroll = 0;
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
    let max_ms = history_scale(&display, state.settings.frame_bar_scale);
    ui.name_next("frame history");
    let resp = ui.interact(Id::new("profiler_frame_history"), chart);
    let pointer = ui.ctx().input.pointer_pos;
    let stride = chart.width() / n as f32;
    let mut hovered_bar = None;
    let status = Palette::invariant_status();
    let palette = style.palette;
    let mut p = ui.painter();
    p.rect_filled(area, 0.0, palette.window);
    let base = super::theme::ramp()[7].deep;
    for (i, &(orig, dur)) in display.iter().enumerate() {
        let x = chart.min.x + i as f32 * stride;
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
        let color = if selected {
            palette.stroke_strong
        } else if hover {
            base.lerp(palette.text, 0.18)
        } else {
            base
        };
        p.rect_filled(bar, style.rounding.small, color);
        if dur > state.settings.slow_threshold_ms as f64 {
            let cap = if dur > max_ms {
                4.0
            } else {
                style.metrics.edge_accent
            };
            let cap = Rect::from_min_size(bar.min, Vec2::new(bar.width(), cap.min(height)));
            p.rect_filled(cap, 0.0, status.error);
        }
        if selected {
            p.selection_line(bar, &style);
        }
    }
    for (ms, label, offset) in [(16.67, "16.6 ms", 0.75), (33.33, "33.3 ms", 0.25)] {
        let y = chart.max.y - (ms / max_ms) as f32 * chart_h;
        let label_y = chart.min.y + chart_h * offset;
        let line = palette.text_secondary.with_alpha(0.65);
        p.line_segment(
            Pos2::new(chart.min.x, y),
            Pos2::new(chart.max.x, y),
            1.0,
            line,
        );
        p.line_segment(
            Pos2::new(chart.max.x, y),
            Pos2::new(chart.max.x + 9.0, label_y),
            1.0,
            line,
        );
        let sz = p.measure_text(label, style.fonts.small, None);
        p.text(
            Pos2::new(chart.max.x + 12.0, label_y - sz.y * 0.5),
            label,
            style.fonts.small,
            palette.text_secondary,
            None,
        );
    }
    if let Some((i, hit)) = hovered_bar {
        let (orig, _) = display[i];
        let frame = &state.frame_history[orig];
        let range = match state.frame_history_mode {
            FrameHistoryMode::Live => format!(
                "Frames {}–{} of {total}",
                overflow - state.frame_history_scroll + 1,
                total - state.frame_history_scroll
            ),
            FrameHistoryMode::Slowest => format!("Slowest {n} of {total} frames"),
        };
        let text = format!(
            "{}\n{range}\nClick to select and pause · Scroll for older frames",
            frame_info(frame, &stats)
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
        let width = (width - 8.0).max(1.0);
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
    neutral: Color,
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
    s: f32,
}

struct HoveredScope {
    name: String,
    location: String,
    start_ms: f64,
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
    if state.user_zoomed {
        (state.flamegraph_zoom.max(1e-9), state.flamegraph_pan_ms)
    } else {
        (width as f64 / time_range, 0.0)
    }
}

fn zoom_about(state: &mut ProfilerState, factor: f64, center_ms: f64, width: f32, time_range: f64) {
    let (zoom, start) = effective_view(state, width, time_range);
    let auto = width as f64 / time_range;
    let new_zoom = (zoom * factor).clamp((auto * 0.1).min(10_000_000.0), 10_000_000.0);
    let px = (center_ms - start) * zoom;
    state.flamegraph_pan_ms = center_ms - px / new_zoom;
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
    } else if ms >= 1000.0 {
        format!("{:.1} s", ms / 1000.0)
    } else if spacing >= 1.0 {
        format!("{ms:.0} ms")
    } else if spacing >= 0.1 {
        format!("{ms:.1} ms")
    } else {
        format!("{ms:.2} ms")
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

fn flamegraph(ui: &mut Ui, s: f32, state: &mut ProfilerState) {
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
            if EmptyState::new("No matching scopes")
                .button(Button::new("Clear search"))
                .show(ui, rect)
            {
                state.filter_text.clear();
            }
            return;
        }
    }
    if frame.threads.iter().all(|t| t.scopes.is_empty()) {
        centered_message(ui, "No profiling data in this frame");
        return;
    }

    let left_margin = 8.0 * s;
    let row_h = 20.0 * s;
    let header_h = 22.0 * s;

    // Breadcrumb bar.
    if !state.breadcrumb_path.is_empty() {
        let bc_h = 26.0 * s;
        let avail_w = ui.available_size().x;
        let bc_rect = ui.allocate(Vec2::new(avail_w, bc_h));
        let bc_style = ui.style();
        let bc_bg = bc_style.palette.header;
        let bc_text = bc_style.palette.text_secondary;
        let bc_text_dim = bc_style.palette.stroke_strong;
        {
            let mut p = ui.painter();
            p.rect_filled(bc_rect, 0.0, bc_bg);
        }
        let content_w = avail_w - left_margin;
        let mut nav: Option<usize> = None;
        let mut reset = false;
        let bopts = UiOptions {
            padding: Vec2::new(4.0 * s, 1.0 * s),
            spacing: 4.0 * s,
        };
        ui.run_at(
            bc_rect,
            Direction::LeftToRight,
            Id::new("fg_breadcrumb"),
            bopts,
            |ui| {
                if Button::new("Frame").text_color(bc_text).show(ui).clicked {
                    reset = true;
                }
                for (i, item) in state.breadcrumb_path.iter().enumerate() {
                    let font = ui.style().fonts.body;
                    if ui.available_size().x < 72.0 {
                        break;
                    }
                    let sep = ui.allocate(Vec2::new(12.0, bc_h - 2.0));
                    paint_chevron(
                        ui.painter().paint_mut(),
                        sep.center(),
                        3.5,
                        1.5,
                        ChevronDirection::Right,
                        bc_text_dim,
                    );
                    let room = (ui.available_size().x - 20.0).min(160.0);
                    let name = ui.painter().elide(&item.name, font, room, Elide::End);
                    ui.name_next(&format!("scope {i}"));
                    let r = Button::new(name).text_color(bc_text).show(ui);
                    if r.hovered {
                        show_tooltip_for(
                            ui,
                            r.rect,
                            &format!("{} ({:.2} ms)", item.name, item.duration_ms),
                        );
                    }
                    if r.clicked {
                        nav = Some(i);
                    }
                }
            },
        );
        if reset {
            state.reset_flamegraph_view();
        }
        if let Some(i) = nav {
            state.navigate_to_breadcrumb(i, content_w);
        }
    }

    // From the cursor down — `available()` alone spans the whole panel and
    // would paint over the toolbar rows above.
    let remaining = Rect::from_min_max(ui.cursor(), ui.available().max);
    let axis_h = 18.0 * s;
    let axis_rect = Rect::from_min_size(remaining.min, Vec2::new(remaining.width(), axis_h));
    let content = Rect::from_min_max(Pos2::new(remaining.min.x, axis_rect.max.y), remaining.max);
    if content.height() < row_h {
        return;
    }
    ui.allocate(remaining.size());

    // Content height → vertical scroll clamp.
    let mut total_h = 0.0f32;
    for t in &frame.threads {
        total_h += header_h;
        total_h += if state.collapsed_threads.contains(&t.name) {
            4.0 * s
        } else {
            (t.max_depth + 1) as f32 * row_h + 8.0 * s
        };
    }
    let max_scroll = (total_h - content.height()).max(0.0);
    state.scroll_offset_y = state.scroll_offset_y.clamp(0.0, max_scroll);

    let width = (content.width() - left_margin).max(1.0);
    // Scope timestamps are absolute; normalize to the earliest scope start
    // across threads and auto-fit to the actual span.
    let (t0_ns, time_range) = frame_range(&frame);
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
        neutral: style.palette.stroke_strong,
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
        s,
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

    // ── content pass
    ui.ctx_mut().paint.push(PaintCmd::PushClip(content));
    {
        let mut p = ui.painter();
        p.rect_filled(content, 0.0, fg_bg);

        // Grid lines.
        let spacing = nice_spacing(zoom).max(state.settings.grid_spacing_ms as f64);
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
        for thread in &frame.threads {
            let header = Rect::from_min_size(
                Pos2::new(content.min.x, y),
                Vec2::new(content.width(), header_h),
            );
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
                let label = format!("{} · {} scopes", thread.name, thread.scope_count());
                let label = p.elide(&label, font, header.width() - 28.0, Elide::End);
                p.text(
                    Pos2::new(header.min.x + 23.0, text_y(header, font)),
                    &label,
                    font,
                    fg_thread_text,
                    None,
                );
                if header.width() > 610.0 && y == content.min.y {
                    let hint = "Ctrl+wheel zooms, drag moves · Shift+arrows step through scopes";
                    let size = p.measure_text(hint, font, None);
                    p.text(
                        Pos2::new(header.max.x - size.x - 6.0, text_y(header, font)),
                        hint,
                        font,
                        fg_thread_text,
                        None,
                    );
                }
            }
            headers.push((header, thread.name.clone()));
            y += header_h;
            if collapsed {
                y += 4.0 * s;
                continue;
            }
            draw_scopes(&mut p, &fg, &thread.scopes, y, false, &mut hovered);
            y += (thread.max_depth + 1) as f32 * row_h + 8.0 * s;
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
    let ax_tooltip_bg = ui.style().palette.window;
    {
        let mut p = ui.painter();
        p.rect_filled(axis_rect, 0.0, ax_bg);
        p.line_segment(
            Pos2::new(axis_rect.min.x, axis_rect.max.y),
            Pos2::new(axis_rect.max.x, axis_rect.max.y),
            1.0,
            ax_stroke,
        );
        let spacing = nice_spacing(zoom).max(state.settings.grid_spacing_ms as f64);
        let first = (start_ms / spacing).floor() * spacing;
        let visible_range = width as f64 / zoom;
        let mut t = first;
        while t < start_ms + visible_range + spacing {
            let x = fg.origin_x + ((t - start_ms) * zoom) as f32;
            if x >= axis_rect.min.x && x <= axis_rect.max.x {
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
            if content.contains(pt) || axis_rect.contains(pt) {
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
                p.line_segment(
                    Pos2::new(line_x, axis_rect.min.y),
                    Pos2::new(line_x, content.max.y),
                    1.0,
                    line_color,
                );
                let t_ms = start_ms + (line_x - fg.origin_x) as f64 / zoom;
                let label = format!("{t_ms:.3} ms");
                let sz = p.measure_text(&label, 11.0 * s, None);
                let lx =
                    (line_x - sz.x * 0.5).clamp(axis_rect.min.x, axis_rect.max.x - sz.x - 4.0 * s);
                let bg = Rect::from_min_size(
                    Pos2::new(lx - 3.0 * s, axis_rect.min.y + 2.0 * s),
                    Vec2::new(sz.x + 6.0 * s, sz.y + 2.0 * s),
                );
                p.rect_filled(bg, Rounding::same(3.0 * s), ax_tooltip_bg.with_alpha(0.9));
                p.text(
                    Pos2::new(lx, axis_rect.min.y + 3.0 * s),
                    &label,
                    11.0 * s,
                    ax_text,
                    None,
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
    if resp.hovered && ui.ctx().memory.focused_widget.is_none() {
        let center_ms = start_ms + width as f64 / zoom * 0.5;
        let visible = width as f64 / zoom;
        let inp = &ui.ctx().input;
        let reset = inp.key_pressed(Key::Char('r')) || inp.key_pressed(Key::Char('R'));
        let zoom_in = inp.key_pressed(Key::Char('+')) || inp.key_pressed(Key::Char('='));
        let zoom_out = inp.key_pressed(Key::Char('-'));
        let left = inp.key_pressed(Key::ArrowLeft);
        let right = inp.key_pressed(Key::ArrowRight);
        let up = inp.key_pressed(Key::ArrowUp);
        let down = inp.key_pressed(Key::ArrowDown);
        let space = inp.key_pressed(Key::Space);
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
            step_scope(state, &frame, right, width, content.height());
        } else if left || right {
            let delta = visible * 0.1 * if left { -1.0 } else { 1.0 };
            state.flamegraph_pan_ms = start_ms + delta;
            state.flamegraph_zoom = zoom;
            state.user_zoomed = true;
        }
        if up || down {
            let delta = 50.0 * s * if up { -1.0 } else { 1.0 };
            state.scroll_offset_y = (state.scroll_offset_y + delta).clamp(0.0, max_scroll);
        }
        if space {
            state.toggle_pause();
        }
    }

    // Click: thread header toggle, or zoom-to-scope. Double-click resets.
    if resp.double_clicked(ui) {
        state.reset_flamegraph_view();
    } else if is_click {
        if let Some(pt) = pointer {
            if let Some((_, name)) = headers.iter().find(|(r, _)| r.contains(pt)) {
                if !state.collapsed_threads.remove(name) {
                    state.collapsed_threads.insert(name.clone());
                }
            } else if let Some(h) = &hovered {
                state.is_paused = true;
                state.push_breadcrumb(h.name.clone(), h.start_ms, h.duration_ms);
                let visible = h.duration_ms / 0.6;
                state.flamegraph_zoom = (width as f64 / visible).clamp(1.0, 10_000_000.0);
                state.flamegraph_pan_ms = h.start_ms + h.duration_ms * 0.5 - visible * 0.5;
                state.user_zoomed = true;
            }
        }
    }

    // Hover tooltip.
    if let Some(h) = &hovered {
        let text = format!(
            "{}\n{}\nDuration: {:.3} ms\nChildren: {}\nClick to zoom | R: reset | +/-: zoom | Arrows: pan",
            h.name, h.location, h.duration_ms, h.children,
        );
        show_tooltip_for(ui, h.rect, &text);
    }
}

fn draw_scopes(
    p: &mut Painter,
    fg: &FgCtx,
    scopes: &[ProfileScope],
    y: f32,
    ancestor_match: bool,
    hovered: &mut Option<HoveredScope>,
) {
    let row_h = 20.0 * fg.s;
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
        let next = scopes.get(i).map_or(fg.content.max.x, |s| x(s.start_ns));
        let right = if compact {
            end.max((start + 18.0).min(next))
        } else {
            end
        };
        let rect = Rect::from_min_max(
            Pos2::new(start, y),
            Pos2::new(right.max(start + 1.0), y + row_h - 2.0),
        );
        if rect.max.y >= fg.content.min.y {
            let (hue, limit) = scope_category(&scope.name);
            let budget = limit.unwrap_or(fg.settings.slow_threshold_ms as f64);
            let over = !compact && duration > budget;
            let mut fill = if compact {
                fg.neutral
            } else {
                fg.background.lerp(hue.deep, 0.44)
            };
            if faded {
                fill = fill.lerp(fg.background, 0.75);
            }
            let hover = fg.pointer.is_some_and(|pt| rect.contains(pt));
            if hover {
                fill = fill.lerp(fg.text, 0.08);
                let name = if group.len() > 1 {
                    format!("{} scopes", group.len())
                } else {
                    scope.name.to_string()
                };
                let location = if group.len() > 1 {
                    group
                        .iter()
                        .take(6)
                        .map(|s| format!("{} · {:.3} ms", s.name, s.duration_ms()))
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    format!("{}\nBudget {:.2} ms", scope.location, budget)
                };
                *hovered = Some(HoveredScope {
                    name,
                    location,
                    start_ms: (scope.start_ns - fg.t0_ns) as f64 / 1e6,
                    duration_ms: duration,
                    children: group.iter().map(|s| s.children.len()).sum(),
                    rect,
                });
            }
            p.rect_filled(rect, 2.0, fill);
            if !faded && !compact {
                let edge = Rect::from_min_size(rect.min, Vec2::new(fg.edge, rect.height()));
                p.rect_filled(edge, 0.0, if over { fg.error } else { hue.bright });
            }
            let clip = rect.intersect(fg.content);
            if clip.width() > 15.0 {
                let text = if compact {
                    "…".into()
                } else if clip.width() > 150.0 {
                    format!("{} ({duration:.2} ms)", scope.name)
                } else {
                    scope.name.to_string()
                };
                let inset = if compact { 3.0 } else { 6.0 };
                let label = p.elide(
                    &text,
                    fg.font,
                    (clip.width() - inset - 2.0).max(0.0),
                    Elide::End,
                );
                p.paint_mut().push(PaintCmd::PushClip(clip));
                p.text(
                    Pos2::new(clip.min.x + inset, text_y(rect, fg.font)),
                    &label,
                    fg.font,
                    if faded { fg.secondary } else { fg.text },
                    None,
                );
                p.paint_mut().push(PaintCmd::PopClip);
            }
        }
        for item in group {
            let matched =
                ancestor_match || (!fg.filter.is_empty() && item.matches_filter(&fg.filter));
            draw_scopes(p, fg, &item.children, y + row_h, matched, hovered);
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
    fn collect<'a>(
        list: &mut Vec<(&'a ProfileScope, f32)>,
        scopes: &'a [ProfileScope],
        y: f32,
        query: &str,
    ) {
        for scope in scopes {
            if query.is_empty() || scope.matches_filter(query) {
                list.push((scope, y));
            }
            collect(list, &scope.children, y + 20.0, query);
        }
    }
    let mut order = Vec::new();
    let mut y = 0.0;
    let query = state.filter_text.to_lowercase();
    for thread in &frame.threads {
        y += 22.0;
        if state.collapsed_threads.contains(&thread.name) {
            y += 4.0;
            continue;
        }
        collect(&mut order, &thread.scopes, y, &query);
        y += (thread.max_depth + 1) as f32 * 20.0 + 8.0;
    }
    if order.is_empty() {
        return;
    }
    let (begin, _) = frame_range(frame);
    let at = |scope: &ProfileScope| (scope.start_ns - begin) as f64 / 1e6;
    let current = state.breadcrumb_path.last().and_then(|b| {
        order
            .iter()
            .position(|(s, _)| at(s) == b.start_ms && *s.name == b.name)
    });
    let len = order.len();
    let i = if forward {
        current.map_or(0, |i| (i + 1) % len)
    } else {
        (current.unwrap_or(0) + len - 1) % len
    };
    let (scope, y) = order[i];
    state.is_paused = true;
    state.breadcrumb_path.clear();
    state.push_breadcrumb(scope.name.to_string(), at(scope), scope.duration_ms());
    state.navigate_to_breadcrumb(0, width);
    state.scroll_offset_y = (y - height * 0.5).max(0.0);
}

// ── table view (redesigned) ─────────────────────────────────────────────────

fn table_view(ui: &mut Ui, s: f32, state: &mut ProfilerState) {
    let style = ui.style();
    let tv_header_sorted_col = style.palette.accent_active;
    let tv_header_unsorted_col = style.palette.text_secondary;
    let tv_hover_overlay = style.palette.text.with_alpha(0.04);
    let tv_stripe_overlay = style.palette.text.with_alpha(0.02);
    let tv_loc_col = style.palette.text_secondary;
    let tv_count_col = style.palette.text_secondary;
    let frame_ms = state
        .selected_frame()
        .map(|f| f.duration_ms())
        .unwrap_or(0.0);

    // (label, fraction of width, right-aligned, sort key)
    let columns: [(&str, f32, bool, SortColumn); 6] = [
        ("Name", 0.28, false, SortColumn::Name),
        ("Location", 0.26, false, SortColumn::Location),
        ("Calls", 0.08, true, SortColumn::CallCount),
        ("Total", 0.14, true, SortColumn::TotalTime),
        ("Mean", 0.12, true, SortColumn::MeanTime),
        ("Max", 0.12, true, SortColumn::MaxTime),
    ];

    let avail_w = ui.available_size().x;
    let header_h = 22.0 * s;
    let header = ui.allocate(Vec2::new(avail_w, header_h));
    let pointer = ui.ctx().input.pointer_pos;
    ui.name_next("table header");
    let clicked = ui
        .interact(Id::new("profiler_table_header"), header)
        .clicked;

    // Header cells: flat labels, hover highlight, accent + arrow when sorted.
    {
        let mut x = header.min.x;
        for (label, frac, right, key) in columns {
            let w = frac * avail_w;
            let cell = Rect::from_min_size(Pos2::new(x, header.min.y), Vec2::new(w, header_h));
            let hover = pointer.is_some_and(|pt| cell.contains(pt));
            let sorted = state.sort_column == key;
            if clicked && hover {
                if sorted {
                    state.sort_direction = match state.sort_direction {
                        SortDirection::Descending => SortDirection::Ascending,
                        SortDirection::Ascending => SortDirection::Descending,
                    };
                } else {
                    state.sort_column = key;
                    state.sort_direction = SortDirection::Descending;
                }
                state.invalidate_stats_cache();
            }
            let sorted = state.sort_column == key;
            let text = label.to_string();
            let mut p = ui.painter();
            if hover {
                p.rect_filled(cell, Rounding::same(2.0 * s), tv_hover_overlay);
            }
            let color = if sorted {
                tv_header_sorted_col
            } else {
                tv_header_unsorted_col
            };
            if sorted {
                let dir = if state.sort_direction == SortDirection::Descending {
                    ChevronDirection::Down
                } else {
                    ChevronDirection::Up
                };
                let ax = if right {
                    cell.min.x + 8.0
                } else {
                    cell.max.x - 8.0
                };
                paint_chevron(
                    p.paint_mut(),
                    Pos2::new(ax, cell.center().y),
                    3.5,
                    1.5,
                    dir,
                    color,
                );
            }
            let tw = p.measure_text(&text, style.fonts.small, None).x;
            let tx = if right {
                cell.max.x - tw - 6.0 * s
            } else {
                cell.min.x + 6.0 * s
            };
            p.text(
                Pos2::new(tx, text_y(cell, style.fonts.small)),
                &text,
                style.fonts.small,
                color,
                None,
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
    let settings = state.settings.clone();
    let filter_empty = state.filter_text.is_empty();
    let list_h = ui.available_size().y;
    let stats = state.get_scope_stats();
    if stats.is_empty() {
        let msg = if filter_empty {
            "No scope data available"
        } else {
            "No scopes match filter"
        };
        centered_message(ui, msg);
        return;
    }
    let row_h = 22.0 * s;
    ScrollArea::new(list_h)
        .auto_shrink(false)
        .inset(0.0)
        .show(ui, |ui| {
            for (i, st) in stats.iter().enumerate() {
                let row = ui.allocate(Vec2::new(ui.available_size().x.max(avail_w), row_h));
                let hover = ui.contains_pointer(row);
                let mut p = ui.painter();
                if hover {
                    p.rect_filled(row, 0.0, tv_hover_overlay);
                } else if i % 2 == 1 {
                    p.rect_filled(row, 0.0, tv_stripe_overlay);
                }
                let mut x = row.min.x;
                for (ci, (_, frac, right, _)) in columns.iter().enumerate() {
                    let w = frac * avail_w;
                    let cell = Rect::from_min_size(Pos2::new(x, row.min.y), Vec2::new(w, row_h));
                    let (text, color, font) = match ci {
                        0 => (st.name.to_string(), style.palette.text, style.fonts.body),
                        1 => (st.location.to_string(), tv_loc_col, style.fonts.small),
                        2 => (st.call_count.to_string(), tv_count_col, style.fonts.body),
                        3 => (
                            format!("{:.3} ms", st.total_time_ms()),
                            time_color(st.total_time_ms(), &settings),
                            style.fonts.body,
                        ),
                        4 => (
                            format!("{:.3} ms", st.mean_time_ms()),
                            time_color(st.mean_time_ms(), &settings),
                            style.fonts.body,
                        ),
                        _ => (
                            format!("{:.3} ms", st.max_time_ms()),
                            time_color(st.max_time_ms(), &settings),
                            style.fonts.body,
                        ),
                    };
                    // Heat bar behind the Total cell: share of the frame.
                    if ci == 3 && frame_ms > 0.0 {
                        let f = (st.total_time_ms() / frame_ms).clamp(0.0, 1.0) as f32;
                        if f > 0.01 {
                            let bar = Rect::from_min_max(
                                Pos2::new(cell.max.x - (w - 8.0 * s) * f, cell.min.y + 3.0 * s),
                                Pos2::new(cell.max.x - 2.0 * s, cell.max.y - 3.0 * s),
                            );
                            let mut bc = time_color(st.total_time_ms(), &settings);
                            bc.a = 0.13;
                            p.rect_filled(bar, Rounding::same(2.0 * s), bc);
                        }
                    }
                    let tw = p.measure_text(&text, font, None).x;
                    let tx = if *right {
                        cell.max.x - tw - 6.0 * s
                    } else {
                        cell.min.x + 6.0 * s
                    };
                    p.paint_mut().push(PaintCmd::PushClip(cell));
                    p.text(Pos2::new(tx, text_y(cell, font)), &text, font, color, None);
                    p.paint_mut().push(PaintCmd::PopClip);
                    x += w;
                }
            }
        });
}

// ── budget view (redesigned) ────────────────────────────────────────────────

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
        .show(ui, |ui| budget_body(ui, s, state));
}

fn budget_body(ui: &mut Ui, s: f32, state: &mut ProfilerState) {
    let style = ui.style();
    let bv_status = Palette::invariant_status();
    let bv_track_bg = style.palette.header;
    let bv_marker = style.palette.text_secondary;
    let bv_label_col = style.palette.text_secondary;
    let bv_card_label_col = style.palette.text_secondary;
    let Some(frame) = state.selected_frame().cloned() else {
        centered_message(ui, "Select a captured frame to inspect budgets");
        return;
    };
    let fb = &budget::FRAME_BUDGET;
    let dur = frame.duration_ms();
    let frame_color = if dur <= fb.total_budget_ms {
        bv_status.success
    } else if dur <= 33.33 {
        bv_status.warning
    } else {
        bv_status.error
    };

    ui.add_space(4.0 * s);

    // Header row: title left, value right.
    let avail_w = ui.available_size().x;
    let hrow = ui.allocate(Vec2::new(avail_w, style.fonts.body + 6.0 * s));
    {
        let mut p = ui.painter();
        p.text(
            Pos2::new(hrow.min.x + 2.0 * s, text_y(hrow, style.fonts.body)),
            "Frame Budget",
            style.fonts.body,
            style.palette.text,
            None,
        );
        let value = format!(
            "{:.2} / {:.2} ms  ({:.0} FPS)",
            dur,
            fb.total_budget_ms,
            1000.0 / dur
        );
        let vw = p.measure_text(&value, style.fonts.body, None).x;
        p.text(
            Pos2::new(hrow.max.x - vw - 2.0 * s, text_y(hrow, style.fonts.body)),
            &value,
            style.fonts.body,
            frame_color,
            None,
        );
    }
    let bar = ui.allocate(Vec2::new(avail_w, 14.0 * s));
    {
        let mut p = ui.painter();
        budget_bar(
            &mut p,
            bar,
            dur,
            fb.total_budget_ms,
            frame_color,
            s,
            bv_track_bg,
            bv_marker,
        );
    }

    ui.add_space(10.0 * s);
    Label::new("Category Budgets")
        .color(bv_label_col)
        .size(style.fonts.small)
        .show(ui);
    ui.add_space(4.0 * s);

    let label_w = 96.0 * s;
    let value_w = 107.0 * s;
    let filter = state.filter_text.to_lowercase();
    for category in fb.categories {
        if !category.name.to_lowercase().contains(&filter) {
            continue;
        }
        let actual = budget::scope_total_ms(&frame, category.scopes);
        let color = if actual <= category.budget_ms {
            bv_status.success
        } else if actual <= category.budget_ms * 1.5 {
            bv_status.warning
        } else {
            bv_status.error
        };
        let row = ui.allocate(Vec2::new(avail_w, 18.0 * s));
        let mut p = ui.painter();
        p.text(
            Pos2::new(row.min.x + 2.0 * s, text_y(row, style.fonts.body)),
            category.name,
            style.fonts.body,
            style.palette.text,
            None,
        );
        let bar = Rect::from_min_max(
            Pos2::new(row.min.x + label_w, row.min.y + 4.0 * s),
            Pos2::new(row.max.x - value_w, row.max.y - 4.0 * s),
        );
        budget_bar(
            &mut p,
            bar,
            actual,
            category.budget_ms,
            color,
            s,
            bv_track_bg,
            bv_marker,
        );
        let value = format!("{:.2} / {:.2} ms", actual, category.budget_ms);
        let vw = p.measure_text(&value, style.fonts.small, None).x;
        p.text(
            Pos2::new(row.max.x - vw - 2.0 * s, text_y(row, style.fonts.small)),
            &value,
            style.fonts.small,
            color,
            None,
        );
        ui.add_space(2.0 * s);
    }

    ui.add_space(10.0 * s);
    Label::new("Runtime Counters")
        .color(bv_label_col)
        .size(style.fonts.small)
        .show(ui);
    ui.add_space(4.0 * s);

    // 4-across stat cards.
    let rc = state.latest_render_counters.clone();
    let xc = state.latest_resource_counters.clone();
    let counters: [(&str, u64); 8] = [
        ("Draw Calls", rc.draw_calls as u64),
        ("Triangles", rc.triangles as u64),
        ("Material Changes", rc.material_changes as u64),
        ("Visible Entities", rc.visible_entities as u64),
        ("Entities", xc.entity_count as u64),
        ("Meshes", xc.mesh_count as u64),
        ("Textures", xc.texture_count as u64),
        ("Rigid Bodies", xc.rigid_body_count as u64),
    ];
    let counters: Vec<_> = counters
        .into_iter()
        .filter(|(label, _)| label.to_lowercase().contains(&filter))
        .collect();
    let gap = 6.0 * s;
    let columns = ((avail_w / 128.0) as usize).clamp(1, 4);
    let card_w = (avail_w + gap) / columns as f32 - gap;
    let card_h = 36.0 * s;
    for chunk in counters.chunks(columns) {
        let row = ui.allocate(Vec2::new(avail_w, card_h));
        let mut p = ui.painter();
        for (i, (label, value)) in chunk.iter().enumerate() {
            let x = row.min.x + i as f32 * (card_w + gap);
            let card = Rect::from_min_size(Pos2::new(x, row.min.y), Vec2::new(card_w, card_h));
            p.rect_filled(card, style.rounding.small, style.palette.input);
            p.text(
                Pos2::new(card.min.x + 8.0 * s, card.min.y + 4.0 * s),
                label,
                style.fonts.small,
                bv_card_label_col,
                None,
            );
            p.text(
                Pos2::new(
                    card.min.x + 8.0 * s,
                    card.min.y + 5.0 * s + style.fonts.small * 1.2,
                ),
                &fmt_thousands(*value),
                style.fonts.body,
                style.palette.text,
                None,
            );
        }
        ui.add_space(gap);
    }
}

// ── popups ──────────────────────────────────────────────────────────────────

/// Framed group inside a popup: content on a `surface`-colored rounded card.
fn section<R>(ui: &mut Ui, s: f32, id: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    let style = ui.style();
    let top = ui.cursor();
    let avail = ui.available();
    let insert_at = ui.ctx().paint.len();
    let pad = 8.0 * s;
    let inner = Rect::from_min_max(top, Pos2::new(avail.max.x, avail.max.y));
    let opts = UiOptions {
        padding: Vec2::new(pad, pad),
        spacing: style.spacing.item,
    };
    let (r, used) = ui.run_at(
        inner,
        Direction::TopDown,
        Id::new(("profiler_section", id)),
        opts,
        f,
    );
    let bg = Rect::from_min_max(top, Pos2::new(avail.max.x, used.max.y + pad));
    let sec_bg = ui.style().palette.header;
    ui.ctx_mut().paint.insert(
        insert_at,
        PaintCmd::Rrect(RectShape::fill(bg, Rounding::same(4.0 * s), sec_bg)),
    );
    ui.allocate(Vec2::new(bg.width(), bg.height()));
    r
}

fn popup_heading(ui: &mut Ui, s: f32, text: &str) {
    let style = ui.style();
    Label::new(text).size(style.fonts.body + 1.0 * s).show(ui);
    ui.add_space(2.0 * s);
}

fn settings_popup(ui: &mut Ui, s: f32, state: &mut ProfilerState, anchor: Pos2) {
    if !state.show_settings {
        return;
    }
    let style = ui.style();
    let mut close = false;
    let mut resize_to: Option<usize> = None;
    let width = 330.0 * s;
    let pos = Pos2::new(anchor.x - width, anchor.y);
    let settings = &mut state.settings;
    let show = &mut state.show_settings;
    Window::new("Profiler Settings")
        .open(show)
        .default_pos(pos)
        .default_size(Vec2::new(width, 470.0 * s))
        .resizable(false)
        .collapsible(false)
        .auto_size(true)
        .show(ui, |ui| {
            popup_heading(ui, s, "Frame History");
            section(ui, s, "history", |ui| {
                ui.horizontal(|ui| {
                    {
                        let (f, c) = {
                            let st = ui.style();
                            (st.fonts.body, st.palette.text)
                        };
                        row_label(ui, "Capacity:", f, c);
                    }
                    let mut cap = settings.history_capacity as f32;
                    DragValue::new(&mut cap)
                        .speed(50.0)
                        .range(100.0..=10000.0)
                        .decimals(0)
                        .unit("frames")
                        .width(110.0 * s)
                        .show(ui);
                    if cap as usize != settings.history_capacity {
                        resize_to = Some(cap as usize);
                    }
                });
                ui.horizontal(|ui| {
                    {
                        let (f, c) = {
                            let st = ui.style();
                            (st.fonts.body, st.palette.text)
                        };
                        row_label(ui, "Max bars:", f, c);
                    }
                    let mut mb = settings.max_display_bars as f32;
                    DragValue::new(&mut mb)
                        .speed(10.0)
                        .range(50.0..=500.0)
                        .decimals(0)
                        .width(80.0 * s)
                        .show(ui);
                    settings.max_display_bars = mb as usize;
                });
            });
            ui.add_space(8.0 * s);

            popup_heading(ui, s, "Performance Thresholds");
            Label::new("Affects bar colors + flamegraph")
                .size(style.fonts.small)
                .color(style.palette.text_secondary)
                .show(ui);
            ui.add_space(2.0 * s);
            section(ui, s, "thresholds", |ui| {
                ui.horizontal(|ui| {
                    {
                        let (f, c) = {
                            let st = ui.style();
                            (st.fonts.body, st.palette.text)
                        };
                        row_label(ui, "Presets:", f, c);
                    }
                    if Button::new("60 FPS").show(ui).clicked {
                        settings.fast_threshold_ms = 1.0;
                        settings.warning_threshold_ms = 5.0;
                        settings.slow_threshold_ms = 16.67;
                    }
                    if Button::new("30 FPS").show(ui).clicked {
                        settings.fast_threshold_ms = 5.0;
                        settings.warning_threshold_ms = 16.0;
                        settings.slow_threshold_ms = 33.33;
                    }
                    if Button::new("144 FPS").show(ui).clicked {
                        settings.fast_threshold_ms = 0.5;
                        settings.warning_threshold_ms = 2.0;
                        settings.slow_threshold_ms = 6.9;
                    }
                });
                ui.add_space(4.0 * s);
                let tr_status = Palette::invariant_status();
                let warn = settings.warning_threshold_ms;
                threshold_row(
                    ui,
                    s,
                    tr_status.success,
                    "Fast <",
                    &mut settings.fast_threshold_ms,
                    0.1,
                    0.1..=(warn - 0.1).max(0.2),
                );
                let fast = settings.fast_threshold_ms;
                let slow = settings.slow_threshold_ms;
                threshold_row(
                    ui,
                    s,
                    tr_status.warning,
                    "Warning <",
                    &mut settings.warning_threshold_ms,
                    0.5,
                    (fast + 0.1)..=(slow - 0.1).max(fast + 0.2),
                );
                let warn = settings.warning_threshold_ms;
                threshold_row(
                    ui,
                    s,
                    tr_status.error,
                    "Slow >=",
                    &mut settings.slow_threshold_ms,
                    1.0,
                    (warn + 0.1)..=100.0,
                );
            });
            ui.add_space(8.0 * s);

            popup_heading(ui, s, "Flamegraph Grid");
            section(ui, s, "grid", |ui| {
                ui.horizontal(|ui| {
                    {
                        let (f, c) = {
                            let st = ui.style();
                            (st.fonts.body, st.palette.text)
                        };
                        row_label(ui, "Major grid:", f, c);
                    }
                    ComboBox::new("profiler_grid_major")
                        .selected_text(format!("{} ms", settings.grid_spacing_ms))
                        .width(90.0 * s)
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
                ui.horizontal(|ui| {
                    {
                        let (f, c) = {
                            let st = ui.style();
                            (st.fonts.body, st.palette.text)
                        };
                        row_label(ui, "Sub-div:", f, c);
                    }
                    let cur = if settings.sub_grid_divisions == 0 {
                        "None".to_string()
                    } else {
                        settings.sub_grid_divisions.to_string()
                    };
                    ComboBox::new("profiler_grid_sub")
                        .selected_text(cur)
                        .width(70.0 * s)
                        .show_ui(ui, |ui| {
                            for (v, label) in
                                [(0u8, "None"), (2, "2"), (4, "4"), (5, "5"), (10, "10")]
                            {
                                SelectableValue::new(&mut settings.sub_grid_divisions, v, label)
                                    .show(ui);
                            }
                        });
                });
            });
            ui.add_space(10.0 * s);

            ui.horizontal(|ui| {
                if Button::new("Reset to Defaults").show(ui).clicked {
                    *settings = ProfilerSettings::default();
                    resize_to = Some(settings.history_capacity);
                }
                if Button::new("Close").show(ui).clicked {
                    close = true;
                }
            });
        });
    if close {
        state.show_settings = false;
    }
    if let Some(cap) = resize_to {
        state.resize_history(cap);
    }
}

fn threshold_row(
    ui: &mut Ui,
    s: f32,
    color: Color,
    label: &str,
    value: &mut f32,
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
) {
    ui.horizontal(|ui| {
        let (font, tc, row_h) = {
            let st = ui.style();
            (
                st.fonts.body,
                st.palette.text,
                st.fonts.body * 1.25 + st.spacing.button_padding.y * 2.0,
            )
        };
        // Swatch centered in the row (a bare 12px allocation would top-align).
        let slot = ui.allocate(Vec2::new(12.0 * s, row_h));
        let cy = (slot.min.y + slot.max.y) * 0.5;
        let sw = Rect::from_min_max(
            Pos2::new(slot.min.x, cy - 6.0 * s),
            Pos2::new(slot.max.x, cy + 6.0 * s),
        );
        let mut p = ui.painter();
        p.rect_filled(sw, Rounding::same(2.0 * s), color);
        row_label(ui, label, font, tc);
        DragValue::new(value)
            .speed(speed)
            .range(range)
            .unit("ms")
            .width(80.0 * s)
            .show(ui);
    });
}

fn info_popup(ui: &mut Ui, s: f32, state: &mut ProfilerState, anchor: Pos2) {
    if !state.show_info {
        return;
    }
    let style = ui.style();
    let mut close = false;
    let width = 300.0 * s;
    let pos = Pos2::new(anchor.x - width, anchor.y);
    let dim = style.palette.text_secondary;
    let show = &mut state.show_info;
    Window::new("Profiler Help")
        .open(show)
        .default_pos(pos)
        .default_size(Vec2::new(width, 360.0 * s))
        .resizable(false)
        .collapsible(false)
        .auto_size(true)
        .show(ui, |ui| {
            popup_heading(ui, s, "Keyboard Shortcuts");
            section(ui, s, "keys", |ui| {
                Label::new("Space - Pause/Resume capture")
                    .color(dim)
                    .show(ui);
                Label::new("F12 - Toggle profiler visibility")
                    .color(dim)
                    .show(ui);
            });
            ui.add_space(6.0 * s);
            popup_heading(ui, s, "Flamegraph Controls");
            section(ui, s, "flame", |ui| {
                Label::new("Drag - Pan the view").color(dim).show(ui);
                Label::new("Ctrl+Scroll - Zoom at cursor")
                    .color(dim)
                    .show(ui);
                Label::new("Shift+Left or Right - Step through scopes")
                    .color(dim)
                    .show(ui);
                Label::new("Click scope - Zoom to fit").color(dim).show(ui);
                Label::new("Double-click - Reset view").color(dim).show(ui);
            });
            ui.add_space(6.0 * s);
            popup_heading(ui, s, "Frame History");
            section(ui, s, "hist", |ui| {
                Label::new("Click bar - Select frame and pause")
                    .color(dim)
                    .show(ui);
            });
            ui.add_space(6.0 * s);
            popup_heading(ui, s, "Table View");
            section(ui, s, "table", |ui| {
                Label::new("Click header - Sort by column")
                    .color(dim)
                    .show(ui);
                Label::new("Type in filter - Search scopes")
                    .color(dim)
                    .show(ui);
            });
            ui.add_space(8.0 * s);
            if Button::new("Close").show(ui).clicked {
                close = true;
            }
            let _ = style;
        });
    if close {
        state.show_info = false;
    }
}

fn tracy_popup(ui: &mut Ui, s: f32, state: &mut ProfilerState, anchor: Pos2) {
    if !state.show_tracy_popup {
        return;
    }
    let style = ui.style();
    let tp_status = Palette::invariant_status();
    let mut close = false;
    let width = 330.0 * s;
    let pos = Pos2::new(anchor.x - width, anchor.y);
    let connected = state.tracy_state.is_connected();
    let dim = style.palette.text_secondary;
    let dim2 = style.palette.text_secondary;
    let label_col = style.palette.text_secondary;
    let show = &mut state.show_tracy_popup;
    Window::new("Tracy Profiler")
        .open(show)
        .default_pos(pos)
        .default_size(Vec2::new(width, 330.0 * s))
        .resizable(false)
        .collapsible(false)
        .auto_size(true)
        .show(ui, |ui| {
            popup_heading(ui, s, "Status");
            let style2 = ui.style();
            section(ui, s, "status", |ui| {
                if connected {
                    Label::new("Tracy active").color(tp_status.success).show(ui);
                } else {
                    Label::new("Tracy is unavailable in this build")
                        .color(style2.palette.text_secondary)
                        .show(ui);
                    Label::new("Build with the tracy feature to connect")
                        .size(style2.fonts.small)
                        .color(style2.palette.text_secondary)
                        .show(ui);
                }
            });
            ui.add_space(6.0 * s);
            popup_heading(ui, s, "About Tracy");
            section(ui, s, "about", |ui| {
                Label::new("- Nanosecond-precision timing")
                    .color(dim)
                    .show(ui);
                Label::new("- Memory allocation tracking")
                    .color(dim)
                    .show(ui);
                Label::new("- GPU profiling support").color(dim).show(ui);
                Label::new("- Lock contention analysis").color(dim).show(ui);
                ui.add_space(4.0 * s);
                Label::new("Puffin").color(label_col).show(ui);
                Label::new("Quick in-app overview")
                    .size(style2.fonts.small)
                    .color(dim2)
                    .show(ui);
                Label::new("Tracy").color(label_col).show(ui);
                Label::new("Deep investigation tool")
                    .size(style2.fonts.small)
                    .color(dim2)
                    .show(ui);
            });
            ui.add_space(8.0 * s);
            if Button::new("Close").show(ui).clicked {
                close = true;
            }
        });
    if close {
        state.show_tracy_popup = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_preserves_detail_with_a_single_slow_frame() {
        let mut frames = vec![(0, 100.0); 40];
        frames[0].1 = 800.0;
        let scale = history_scale(&frames, FrameBarScale::Auto);
        assert!(scale > 100.0 && scale < 120.0);
        assert_eq!(history_scale(&frames, FrameBarScale::Fixed), 50.0);
        assert!(history_scale(&[(0, 1.0)], FrameBarScale::Auto) > 33.3);
    }
}
