//! The pages of Editor Preferences. Keyboard Shortcuts is in `shortcuts_page`.

use crusty_gui::context::Ui;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::widgets::Checkbox;

use super::editor_prefs::{EditorPrefs, ThemePreset, UI_SCALE_MAX, UI_SCALE_MIN};
use super::graph_prefs::{TurnAnchor, WirePrefs, WireStyle};
use super::graph_wire_router::{self as router, RouteMeta};
use super::play_settings::{NetPlayMode, PlaySettings};
use super::settings_rows::{number, Rows, Span, FIELD_W, GAP, LABEL_W};
use super::theme::{wire_color, Density};
use super::viewport::{GRID_SNAP_RANGE, ROTATION_SNAP_RANGE, SCALE_SNAP_RANGE};
use crate::engine::node_graph::PinType;
use crate::engine::utils::window_config::VSyncMode;

pub(super) const PAGES: [&str; 5] = ["General", "Viewport", "Panels", SHORTCUTS, "Graph"];
pub(super) const SHORTCUTS: &str = "Keyboard Shortcuts";
pub(super) const SHORTCUTS_PAGE: usize = 3;

const _: () = assert!(matches!(
    PAGES[SHORTCUTS_PAGE].as_bytes(),
    b"Keyboard Shortcuts"
));

/// All rows but those of the shortcuts.
pub(super) fn show(
    ui: &mut Ui,
    rows: &mut Rows,
    prefs: &mut EditorPrefs,
    vsync: &mut VSyncMode,
    waits_for_restart: bool,
) {
    let default = EditorPrefs::default();
    rows.page(0);
    general(ui, rows, prefs, &default);
    play(ui, rows, &mut prefs.play, &default.play);
    frames(ui, rows, vsync, waits_for_restart);
    rows.page(1);
    viewport(ui, rows, prefs, &default);
    rows.page(2);
    panels(ui, rows, prefs, &default);
    rows.page(4);
    graph(ui, rows, prefs, &default);
}

fn general(ui: &mut Ui, rows: &mut Rows, p: &mut EditorPrefs, d: &EditorPrefs) {
    rows.section("Appearance");
    // Rusty is only for the pictures of the brand.
    let themes = ThemePreset::USER_SELECTABLE;
    let words = ["Theme", "The colours of the editor"];
    let label = |theme: ThemePreset| theme.label();
    rows.choice(
        ui,
        words,
        &mut p.theme_preset,
        d.theme_preset,
        &themes,
        label,
    );
    let words = [
        "Density",
        "How much room text and buttons have. Each is a UI scale",
    ];
    let mut density = Density::from_ui_scale(p.ui_scale);
    let before = density;
    let all = Density::ALL.map(Some);
    let label = |density: Option<Density>| density.map_or("Custom", Density::label);
    rows.choice(
        ui,
        words,
        &mut density,
        Some(Density::default()),
        &all,
        label,
    );
    if let Some(density) = density.filter(|_| density != before) {
        p.ui_scale = density.ui_scale();
    }
    let words = [
        "UI scale",
        "The size of all panels, on top of the display scaling of the monitor",
    ];
    let span = Span {
        range: UI_SCALE_MIN..=UI_SCALE_MAX,
        unit: "x",
        decimals: 2,
    };
    rows.number(ui, words, &mut p.ui_scale, d.ui_scale, span);
    let words = [
        "Translucent menus",
        "What is behind a menu or a list shines through it",
    ];
    rows.check(ui, words, &mut p.popover_translucent, d.popover_translucent);
    let words = [
        "Start screen",
        "Show the recent scenes when the editor starts",
    ];
    rows.check(ui, words, &mut p.show_start_screen, d.show_start_screen);

    rows.section("Editing");
    let words = ["Undo steps", "So many changes of a scene can be taken back"];
    rows.count(
        ui,
        words,
        &mut p.undo_limit,
        d.undo_limit,
        10..=1000,
        "steps",
    );
    let words = [
        "Copy unsaved work every",
        "The copies are offered when the editor starts after a crash. 0 is never",
    ];
    let minutes = &mut p.autosave_minutes;
    rows.count(ui, words, minutes, d.autosave_minutes, 0..=60, "min");
    if p.autosave_minutes == 0 {
        rows.note(ui, "Unsaved work is lost if the editor crashes.", true);
    }
}

fn frames(ui: &mut Ui, rows: &mut Rows, vsync: &mut VSyncMode, waits_for_restart: bool) {
    rows.section("Performance");
    let words = [
        "VSync",
        "Whether a frame waits for the monitor. Without it a picture can be torn, but the \
         mouse feels quicker",
    ];
    let modes = [VSyncMode::Off, VSyncMode::Mailbox, VSyncMode::On];
    rows.choice(
        ui,
        words,
        vsync,
        VSyncMode::default(),
        &modes,
        |mode| match mode {
            VSyncMode::Off => "Off",
            VSyncMode::Mailbox => "Fast",
            VSyncMode::On => "On",
        },
    );
    if waits_for_restart {
        rows.note(ui, "Used when the editor starts the next time.", true);
    }
}

fn viewport(ui: &mut Ui, rows: &mut Rows, p: &mut EditorPrefs, d: &EditorPrefs) {
    let times = |range| Span {
        range,
        unit: "x",
        decimals: 2,
    };
    rows.section("Camera");
    let words = [
        "Fly speed",
        "How fast the camera flies with the right mouse button and W, A, S, D",
    ];
    let speed = &mut p.camera_speed;
    rows.number(ui, words, speed, d.camera_speed, times(0.1..=10.0));
    let words = [
        "Speed multiplier",
        "On top of the fly speed, for very large scenes",
    ];
    let speed = &mut p.camera_speed_scalar;
    rows.number(ui, words, speed, d.camera_speed_scalar, times(0.1..=10.0));
    // The saved value is radians for each pixel, with nothing before the third digit.
    let shown = |saved: f32| saved * 1000.0;
    let mut look = shown(p.mouse_sensitivity);
    let before = look;
    let words = [
        "Look sensitivity",
        "How far the camera turns when the mouse moves",
    ];
    let span = Span {
        range: 0.5..=10.0,
        unit: "",
        decimals: 1,
    };
    rows.number(ui, words, &mut look, shown(d.mouse_sensitivity), span);
    if look != before {
        p.mouse_sensitivity = look / 1000.0;
    }
    let words = [
        "Invert look up and down",
        "The camera looks up when the mouse moves down",
    ];
    rows.check(ui, words, &mut p.invert_y, d.invert_y);
    let words = ["Field of view", "How much the camera sees at once"];
    let span = Span {
        range: 30.0..=110.0,
        unit: "\u{b0}",
        decimals: 0,
    };
    rows.number(ui, words, &mut p.fov_deg, d.fov_deg, span);

    rows.section("Grid and gizmos");
    let words = ["Show grid", "The lines on the ground"];
    rows.check(ui, words, &mut p.grid_visible, d.grid_visible);
    let words = ["Gizmo size", "Of the arrows that move an object"];
    let span = Span {
        range: 40.0..=120.0,
        unit: "px",
        decimals: 0,
    };
    rows.number(ui, words, &mut p.gizmo_size, d.gizmo_size, span);

    rows.section("Snapping");
    let snaps = [
        (
            ["Move in steps", "Objects move by so much at once"],
            (&mut p.grid_snap_enabled, d.grid_snap_enabled),
            (&mut p.snap_translate, d.snap_translate),
            (GRID_SNAP_RANGE, "m", 2),
        ),
        (
            ["Rotate in steps", "Objects turn by so much at once"],
            (&mut p.rotation_snap_enabled, d.rotation_snap_enabled),
            (&mut p.snap_rotate, d.snap_rotate),
            (ROTATION_SNAP_RANGE, "\u{b0}", 1),
        ),
        (
            ["Scale in steps", "Objects grow by so much at once"],
            (&mut p.scale_snap_enabled, d.scale_snap_enabled),
            (&mut p.snap_scale, d.snap_scale),
            (SCALE_SNAP_RANGE, "x", 2),
        ),
    ];
    for (words, (on, on_default), (step, step_default), (range, unit, decimals)) in snaps {
        let span = Span {
            range,
            unit,
            decimals,
        };
        let is_changed = *on != on_default || *step != step_default;
        let say = || {
            let on = if on_default { "on" } else { "off" };
            format!("{on}, {}", span.words(step_default))
        };
        let back = rows.row(ui, words, is_changed, say, |ui| {
            Checkbox::new(on, "").show(ui);
            ui.name_next("value");
            number(ui, step, &span);
        });
        if back {
            (*on, *step) = (on_default, step_default);
        }
    }
}

fn panels(ui: &mut Ui, rows: &mut Rows, p: &mut EditorPrefs, d: &EditorPrefs) {
    rows.section("Assets");
    let words = ["Thumbnail size", "Of the pictures in the Assets panel"];
    let span = Span {
        range: 48.0..=192.0,
        unit: "px",
        decimals: 0,
    };
    rows.number(ui, words, &mut p.thumbnail_size, d.thumbnail_size, span);

    rows.section("Console");
    let words = ["Keep the last", "Older lines go away"];
    let lines = &mut p.console_max_lines;
    rows.count(ui, words, lines, d.console_max_lines, 100..=20000, "lines");
    let words = ["Show information", "Lines that only say what happened"];
    rows.check(ui, words, &mut p.console_show_info, d.console_show_info);
    let words = ["Show warnings", "Lines about what may be wrong"];
    let on = &mut p.console_show_warning;
    rows.check(ui, words, on, d.console_show_warning);
    let words = ["Show errors", "Lines about what did not work"];
    rows.check(ui, words, &mut p.console_show_error, d.console_show_error);
}

fn play(ui: &mut Ui, rows: &mut Rows, p: &mut PlaySettings, d: &PlaySettings) {
    rows.section("Play");
    let words = [
        "Play as",
        "What the Play button starts on this computer: the game alone, a player who joins a \
         server, or a server with a player",
    ];
    let modes = [
        NetPlayMode::Standalone,
        NetPlayMode::Client,
        NetPlayMode::ListenServer,
    ];
    let label = |mode: NetPlayMode| match mode {
        NetPlayMode::Standalone => "Alone",
        NetPlayMode::Client => "Client",
        NetPlayMode::ListenServer => "Server",
    };
    rows.choice(ui, words, &mut p.mode, d.mode, &modes, label);
    let is_alone = p.mode == NetPlayMode::Standalone;
    rows.idle(is_alone.then_some("Not used when you play alone"));
    let words = [
        "Players",
        "So many windows of the game open, each with a player",
    ];
    let players = &mut p.player_count;
    rows.count(ui, words, players, d.player_count, 1..=4, "");
    let words = ["Server address", "Where the Play button finds the server"];
    rows.text(ui, words, &mut p.host, &d.host);
    let words = ["Module name", "Of the server's program in SpacetimeDB"];
    rows.text(ui, words, &mut p.module, &d.module);
    rows.idle(None);
    if rows.is_page_shown() && !is_alone {
        let where_else = "A game that players get uses Project Settings \u{25b8} Networking.";
        rows.note(ui, where_else, false);
    }
}

/// Only those that something reads: `graph_prefs` has more, for what is not built yet.
fn graph(ui: &mut Ui, rows: &mut Rows, p: &mut EditorPrefs, d: &EditorPrefs) {
    let wires = &mut p.graph.wires;
    let default = &d.graph.wires;
    let px = |range| Span {
        range,
        unit: "px",
        decimals: 1,
    };

    rows.section("Wires");
    let words = [
        "Wire style",
        "Spline is a curve. Manhattan and Subway have corners",
    ];
    let label = WireStyle::label;
    rows.choice(
        ui,
        words,
        &mut wires.style,
        default.style,
        &WireStyle::ALL,
        label,
    );
    if rows.is_page_shown() {
        wire_preview(ui, wires);
    }
    let has_corners = wires.style.is_orthogonal();
    rows.idle((!has_corners).then_some("Not used by curves"));
    let words = ["Distance to the turn", "How far from the node a wire turns"];
    let offset = &mut wires.horizontal_offset;
    rows.number(ui, words, offset, default.horizontal_offset, px(0.0..=64.0));
    let words = ["Turn near", "Which of the two nodes a wire turns close to"];
    let label = |anchor| match anchor {
        TurnAnchor::Target => "The end",
        TurnAnchor::Source => "The start",
    };
    let (anchor, all) = (&mut wires.turn_anchor, &TurnAnchor::ALL);
    rows.choice(ui, words, anchor, default.turn_anchor, all, label);
    let words = ["Corner radius", "How round the corners are"];
    let radius = &mut wires.corner_radius;
    rows.number(ui, words, radius, default.corner_radius, px(0.0..=32.0));
    let is_side_by_side = wires.style == WireStyle::Manhattan;
    rows.idle((!is_side_by_side).then_some("Only for Manhattan"));
    let words = [
        "Distance side by side",
        "Between the wires that go to one node",
    ];
    let offset = &mut wires.bundle_offset;
    rows.number(ui, words, offset, default.bundle_offset, px(0.0..=16.0));
    let words = [
        "Most side by side",
        "More wires than this lie on each other again",
    ];
    let most = &mut wires.bundle_max;
    rows.count(ui, words, most, default.bundle_max, 1..=32, "wires");

    rows.section("Canvas");
    rows.idle(None);
    let times = |range| Span {
        range,
        unit: "x",
        decimals: 2,
    };
    let words = ["Smallest zoom", "The farthest away with the mouse wheel"];
    let zoom = &mut p.graph.zoom_min;
    rows.number(ui, words, zoom, d.graph.zoom_min, times(0.05..=1.0));
    let words = [
        "Largest zoom",
        "The closest with Ctrl and the mouse wheel. The wheel alone stops at 2.2x",
    ];
    let zoom = &mut p.graph.zoom_max;
    rows.number(ui, words, zoom, d.graph.zoom_max, times(2.2..=8.0));
}

/// Live preview strip, in points.
const PREVIEW_W: f32 = 300.0;
const PREVIEW_H: f32 = 120.0;

/// The strip's three demonstrations, as `(from, to, target pin row)` in
/// strip-local units. Pinned here (and asserted in tests) because each exists
/// to show a *specific* router behaviour, and a casual coordinate nudge could
/// silently turn it into an ordinary route:
///
/// - `[0]` a normal forward span (drawn exec, so both stroke weights show);
/// - `[1]`/`[2]` two wires into adjacent pins of one node from sources at
///   different distances — acceptance test 1, parallelism, made visible;
/// - `[3]` the residual stub (`|dx| < 24` and `|dy| < 20`), which draws
///   straight in every orthogonal mode. It leans slightly *backward* because
///   that is the only place the stub is reachable in Manhattan *and* Subway.
///   (The panels doc asked for "a span just under `min_dist`"; `min_dist` is
///   deleted, and this is the exception that actually exists.)
const PREVIEW_SAMPLES: [([f32; 2], [f32; 2], usize); 4] = [
    ([24.0, 14.0], [276.0, 40.0], 0),
    ([24.0, 50.0], [276.0, 74.0], 0),
    ([150.0, 60.0], [276.0, 96.0], 1),
    ([220.0, 110.0], [208.0, 114.0], 0),
];

/// The live preview strip: three fixed sample wires drawn through the **real**
/// router, so it can never drift from what the canvas does.
///
/// (a) a normal forward span · (b) a pair from adjacent pins to targets at
/// different distances, which is acceptance test 1 (parallelism / anchoring)
/// made visible · (c) the residual stub case, `|dx| < 24` and `|dy| < 20`,
/// which is the documented straight-line exception made visible. (The panels
/// doc's third sample was "just under min_dist"; `min_dist` is deleted, and
/// the residual stub is the exception that actually exists.)
fn wire_preview(ui: &mut Ui, prefs: &WirePrefs) {
    let style = ui.style();
    let s = (style.metrics.row_height / 22.0).max(0.1);
    // As wide as a row, with the wires in its middle.
    let whole = ui.allocate(Vec2::new(LABEL_W + FIELD_W, PREVIEW_H * s));
    let rect = Rect::from_center_size(whole.center(), Vec2::new(PREVIEW_W * s, PREVIEW_H * s));
    ui.painter()
        .rect_filled(whole, style.rounding.widget, style.palette.input);
    ui.painter().rect_stroke(
        whole,
        style.rounding.widget,
        style.metrics.border,
        style.palette.stroke,
    );

    // Sample geometry in preview-local space, then offset into the strip.
    // Endpoints are pin positions; the rects are the notional nodes they sit
    // on, so the router sees the same shape of input the canvas gives it.
    let node = |x: f32, y: f32| {
        Rect::from_min_max(
            Pos2::new(x - 40.0 * s, y - 14.0 * s),
            Pos2::new(x + 40.0 * s, y + 14.0 * s),
        )
    };
    let p = |x: f32, y: f32| Pos2::new(rect.min.x + x * s, rect.min.y + y * s);

    let ty = [
        PinType::Exec,
        PinType::Float,
        PinType::Float,
        PinType::Float,
    ];
    let samples: Vec<(Pos2, Pos2, usize, PinType)> = PREVIEW_SAMPLES
        .iter()
        .zip(ty)
        .map(|((a, b, bi), t)| (p(a[0], a[1]), p(b[0], b[1]), *bi, t))
        .collect();
    let rects: Vec<Rect> = samples
        .iter()
        .flat_map(|(a, b, _, _)| [node(a.x, a.y), node(b.x, b.y)])
        .collect();

    let mut painter = ui.painter();
    for (a, b, bi, ty) in samples {
        let meta = RouteMeta {
            src_rect: Some(node(a.x, a.y)),
            dst_rect: Some(node(b.x, b.y)),
            target_pin_index: bi,
            // The preview draws one wire per row, never a converging pair.
            converge_index: 0,
            node_rects: &rects,
        };
        let color = wire_color(None, &ty);
        let width = if ty == PinType::Exec { 2.4 } else { 1.9 };
        if prefs.style.is_orthogonal() {
            // The preview strip draws at 1:1, so its already-scaled radius
            // is the screen radius.
            let pts = router::round_corners(
                &router::route(a, b, prefs, &meta),
                prefs.corner_radius * s,
                1.0,
            );
            painter.polyline(&pts, width, color);
        } else {
            let (c1, c2) = router::spline_controls(a, b, prefs.curve);
            painter.bezier_cubic(a, c1, c2, b, width, color);
        }
        // Pin dots, so the strip reads as wires between pins.
        for (end, filled) in [(a, true), (b, false)] {
            if filled {
                painter.circle_filled(end, 3.0 * s, color);
            } else {
                painter.circle_stroke(end, 3.0 * s, 1.5, color);
            }
        }
    }
    ui.add_space(GAP * 2.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route_sample(i: usize, style: WireStyle) -> Vec<Pos2> {
        let prefs = WirePrefs {
            style,
            ..Default::default()
        };
        let (a, b, bi) = PREVIEW_SAMPLES[i];
        let rects = [];
        router::route(
            Pos2::new(a[0], a[1]),
            Pos2::new(b[0], b[1]),
            &prefs,
            &RouteMeta {
                src_rect: None,
                dst_rect: None,
                target_pin_index: bi,
                converge_index: 0,
                node_rects: &rects,
            },
        )
    }

    /// The preview strip must demonstrate what it claims to. Each sample is
    /// checked against the *real* router, so a coordinate nudge that turned a
    /// sample into an ordinary route fails here rather than quietly making
    /// the strip lie about the router.
    #[test]
    fn preview_samples_demonstrate_their_documented_cases() {
        for style in [WireStyle::Manhattan, WireStyle::Subway] {
            // [0..2] are real routes with turns, not the near-horizontal
            // shortcut (which would collapse them to a 2-point line).
            for i in 0..3 {
                let pts = route_sample(i, style);
                assert!(
                    pts.len() > 2,
                    "{style:?}: preview sample {i} collapsed to a straight line"
                );
            }
            // [3] is the residual stub: straight, in both orthogonal modes.
            assert_eq!(
                route_sample(3, style).len(),
                2,
                "{style:?}: preview sample 3 is no longer the residual stub"
            );
        }

        let turn = |p: &[Pos2]| p[p.len() - 2].x;
        // [1] and [2] arrive at adjacent pins of one node from sources at
        // different distances. Subway anchors both turns at the same x...
        let s1 = route_sample(1, WireStyle::Subway);
        let s2 = route_sample(2, WireStyle::Subway);
        assert!(
            (turn(&s1) - turn(&s2)).abs() < 1e-3,
            "the parallelism sample stopped being parallel"
        );
        // ...and Manhattan staggers them by a bundle_offset, which is the
        // other half of what the pair is there to show.
        let m1 = route_sample(1, WireStyle::Manhattan);
        let m2 = route_sample(2, WireStyle::Manhattan);
        let d = WirePrefs::default();
        assert!(
            (turn(&m1) - turn(&m2)).abs() >= d.bundle_offset - 1e-3,
            "the Manhattan stagger is no longer visible in the preview"
        );
    }

    /// Every sample stays inside the strip, so nothing draws outside the box.
    #[test]
    fn preview_samples_fit_the_strip() {
        for (i, (a, b, _)) in PREVIEW_SAMPLES.iter().enumerate() {
            for q in [a, b] {
                assert!(
                    q[0] >= 0.0 && q[0] <= PREVIEW_W && q[1] >= 0.0 && q[1] <= PREVIEW_H,
                    "preview sample {i} endpoint {q:?} escapes the strip"
                );
            }
        }
    }
}
