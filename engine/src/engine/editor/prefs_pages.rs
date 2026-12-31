//! The pages of Editor Preferences. Keyboard Shortcuts is in `shortcuts_page`.

use crusty_gui::context::Ui;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::widgets::{format_number, Checkbox};
use game_shared::net::local::{local_port, LOCAL_HOST};

use super::editor_prefs::{EditorPrefs, ThemePreset, UI_SCALE_MAX, UI_SCALE_MIN};
use super::graph_prefs::{TurnAnchor, WirePrefs, WireStyle};
use super::graph_wire_router::{self as router, RouteMeta};
use super::play_settings::{NetPlayMode, PlaySettings};
use super::settings_rows::{
    address_problem, module_problem, number, with_https, Idle, Rows, Span, ADD_HTTPS, FIELD_W, GAP,
    LABEL_W, LIST_W,
};
use super::theme::{wire_color, Density};
use super::viewport::{GRID_SNAP_RANGE, ROTATION_SNAP_RANGE, SCALE_SNAP_RANGE};
use crate::engine::node_graph::PinType;
use crate::engine::utils::window_config::VSyncMode;

pub(super) const PAGES: [&str; 4] = ["General", "Viewport", "Graph", SHORTCUTS];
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
    panels(ui, rows, prefs, &default);
    rows.page(1);
    viewport(ui, rows, prefs, &default);
    rows.page(2);
    graph(ui, rows, prefs, &default);
}

fn general(ui: &mut Ui, rows: &mut Rows, p: &mut EditorPrefs, d: &EditorPrefs) {
    rows.section("Appearance");
    // Rusty is only for the pictures of the brand.
    let themes = ThemePreset::USER_SELECTABLE;
    let words = ["Theme", "The colors of the editor"];
    let (theme, usual) = (&mut p.theme_preset, d.theme_preset);
    let say = || usual.label().to_string();
    let back = rows.row(ui, words, *theme != usual, say, |ui| {
        let start = ui.cursor();
        let width = LIST_W.min(ui.available_size().x);
        let each = width / themes.len() as f32;
        let rect = ui.allocate(Vec2::new(width, ui.style().metrics.control_height));
        let labels = themes.map(|theme| format!("      {}", theme.label()));
        let named = std::array::from_fn::<_, 3, _>(|i| (themes[i].label(), labels[i].as_str()));
        let active = themes.iter().position(|it| it == theme).unwrap_or_default();
        if let Some(index) =
            crusty_gui::widgets::segmented_control_named(ui, "theme", rect, &named, active, true)
        {
            *theme = themes[index];
        }
        for (at, theme) in themes.iter().enumerate() {
            swatch(ui, start + Vec2::new(each * at as f32, 0.0), *theme);
        }
    });
    if back {
        *theme = usual;
    }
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
        unit: "\u{d7}",
        decimals: 2,
    };
    rows.number(ui, words, &mut p.ui_scale, d.ui_scale, span);
    let words = [
        "Translucent menus",
        "What is behind a menu or a list shines through it",
    ];
    rows.check(ui, words, &mut p.popover_translucent, d.popover_translucent);
    let words = [
        "Show the start screen",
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
        "Auto-save every",
        "The copies are offered when the editor starts after a crash. 0 turns it off",
    ];
    let usual = d.autosave_minutes;
    let is_off = p.autosave_minutes == 0;
    let why = is_off.then_some("Never: unsaved work is lost if the editor crashes.");
    rows.problem(why, Some(format!("Use {usual} min")));
    let minutes = &mut p.autosave_minutes;
    rows.count(ui, words, minutes, usual, 0..=60, "min");
    if rows.is_fixed() {
        p.autosave_minutes = usual;
    }
}

/// What a theme looks like, at the left end of its part of the choice that begins at `start`.
fn swatch(ui: &mut Ui, start: Pos2, theme: ThemePreset) {
    const SIZE: f32 = 20.0;
    let style = ui.style();
    let palette = theme.theme().palette;
    let top = (style.metrics.control_height - SIZE) * 0.5;
    let place = Rect::from_min_size(start + Vec2::new(4.0, top), Vec2::splat(SIZE));
    let accent = Rect::from_min_max(Pos2::new(place.center().x, place.min.y), place.max);
    let mut painter = ui.painter();
    painter.rect_filled(place, 0.0, palette.surfaces.active);
    painter.rect_filled(accent, 0.0, palette.accents.accent_active);
    painter.rect_stroke(
        place,
        0.0,
        style.metrics.border,
        style.palette.stroke_strong,
    );
}

fn frames(ui: &mut Ui, rows: &mut Rows, vsync: &mut VSyncMode, waits_for_restart: bool) {
    rows.section("Performance");
    let words = [
        "VSync",
        "Whether a frame waits for the monitor. Without it the picture can tear, but the \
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
    // Nobody can choose among three words without it.
    let does = match vsync {
        VSyncMode::Off => "Frames are shown at once. The picture can tear.",
        VSyncMode::Mailbox => "No tearing, and the mouse stays quick. Uses more power.",
        VSyncMode::On => "Frames wait for the monitor. No tearing.",
    };
    match waits_for_restart {
        true => rows.note(ui, &format!("{does} Used the next time the editor starts.")),
        false => rows.note(ui, does),
    }
}

fn viewport(ui: &mut Ui, rows: &mut Rows, p: &mut EditorPrefs, d: &EditorPrefs) {
    rows.section("Camera");
    // As the speed button of the viewport writes it.
    let as_there = format_number(p.camera_speed, 0, 2) + "\u{d7}";
    let help = format!(
        "How fast the camera flies with the right mouse button and W, A, S, D. The speed \
         button of the viewport shows it as {as_there}"
    );
    let words = ["Fly speed", help.as_str()];
    let shown = |saved: f32| saved * FLY_SPEED;
    let mut speed = shown(p.camera_speed);
    let before = speed;
    let span = Span {
        range: 0.3..=80.0,
        unit: "m/s",
        decimals: 1,
    };
    rows.number(ui, words, &mut speed, shown(d.camera_speed), span);
    if speed != before {
        p.camera_speed = speed / FLY_SPEED;
    }
    let words = [
        "Speed with Shift",
        "The fly speed times this, for very large scenes. 1\u{d7} leaves it as it is",
    ];
    let speed = &mut p.camera_speed_scalar;
    rows.number(
        ui,
        words,
        speed,
        d.camera_speed_scalar,
        Span::times(0.1..=10.0),
    );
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
            (SCALE_SNAP_RANGE, "\u{d7}", 2),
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
        // The step can be set before it is used: the box only turns it on.
        let back = rows.row(ui, words, is_changed, say, |ui| {
            Checkbox::new(on, "").show(ui);
            ui.name_next("value");
            number(ui, step, &span, is_changed);
        });
        if back {
            (*on, *step) = (on_default, step_default);
        }
    }
}

fn panels(ui: &mut Ui, rows: &mut Rows, p: &mut EditorPrefs, d: &EditorPrefs) {
    rows.section("Assets panel");
    let words = ["Thumbnail size", "Of the pictures in the Assets panel"];
    let span = Span {
        range: 48.0..=192.0,
        unit: "px",
        decimals: 0,
    };
    rows.number(ui, words, &mut p.thumbnail_size, d.thumbnail_size, span);

    rows.section("Console");
    let words = ["Console lines to keep", "Older lines go away"];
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
    let modes = NetPlayMode::ALL;
    rows.choice(ui, words, &mut p.mode, d.mode, &modes, NetPlayMode::label);
    let does = match p.mode {
        NetPlayMode::Standalone => "Play runs the game in the editor, without a server.",
        NetPlayMode::Client => "Play connects to the server below. Start it first.",
        NetPlayMode::ListenServer => {
            "Play starts a server on this computer and joins it. Others can join, too."
        }
    };
    rows.note(ui, does);
    let is_alone = p.mode == NetPlayMode::Standalone;
    rows.idle(is_alone.then_some(Idle {
        why: "Used when Play joins or hosts a game.",
        row: "Play as",
        shows: "Show Play As",
    }));
    let words = [
        "Players",
        "So many windows of the game open, each with a player",
    ];
    let players = &mut p.player_count;
    rows.count(ui, words, players, d.player_count, 1..=4, "");
    let words = ["Server address", "Where the Play button finds the server"];
    let (mut why, mut fix) = (address_problem(&p.host), None);
    if p.mode == NetPlayMode::ListenServer && local_port(&p.host).is_none() {
        why = Some("Host a Game runs the server here, and this address is another computer.");
        fix = Some("Use This Computer".to_string());
    }
    let with_https = with_https(&p.host);
    if why.is_some() && fix.is_none() {
        fix = Some("Use This Computer".to_string());
        rows.also_solved_by(with_https.as_ref().map(|_| ADD_HTTPS));
    }
    rows.problem(why, fix);
    rows.address(ui, words, &mut p.host, &d.host);
    if rows.is_fixed() {
        p.host = LOCAL_HOST.into();
    } else if let Some(host) = with_https.filter(|_| rows.is_also_fixed()) {
        p.host = host;
    }
    let words = [
        "Module name",
        "The name that the game has on the server. One server can run several games",
    ];
    rows.problem(module_problem(&p.module), None);
    rows.text(ui, words, &mut p.module, &d.module);
    rows.idle(None);
    if !is_alone {
        let other = "The game that you build has an address of its own.";
        rows.note_of_other(ui, other, "Project Settings");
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
    rows.idle((!has_corners).then_some(Idle {
        why: "Used by the wire styles Manhattan and Subway.",
        row: "Wire style",
        shows: "Show Wire Style",
    }));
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
    rows.idle((!is_side_by_side).then_some(Idle {
        why: "Used by the wire style Manhattan.",
        row: "Wire style",
        shows: "Show Wire Style",
    }));
    let words = [
        "Wire spacing",
        "Between wires side by side that go to one node",
    ];
    let offset = &mut wires.bundle_offset;
    rows.number(ui, words, offset, default.bundle_offset, px(0.0..=16.0));
    let words = [
        "Max parallel wires",
        "Of those that go to one node. More than this lie on each other again",
    ];
    let most = &mut wires.bundle_max;
    rows.count(ui, words, most, default.bundle_max, 1..=32, "wires");

    rows.section("Canvas");
    rows.idle(None);
    let words = ["Smallest zoom", "The farthest away with the mouse wheel"];
    let zoom = &mut p.graph.zoom_min;
    rows.number(ui, words, zoom, d.graph.zoom_min, Span::times(0.05..=1.0));
    let words = [
        "Largest zoom",
        "The closest with Ctrl and the mouse wheel. The wheel alone stops at 2.2\u{d7}",
    ];
    let zoom = &mut p.graph.zoom_max;
    rows.number(ui, words, zoom, d.graph.zoom_max, Span::times(2.2..=8.0));
}

/// In meters each second: how fast the camera flies at 1×.
const FLY_SPEED: f32 = 10.0;

/// Live preview strip, in points.
const PREVIEW_W: f32 = 300.0;
const PREVIEW_H: f32 = 120.0;

/// Where the wires of the preview begin and end, with the row of the pin at their end. Two of
/// them come from different distances to pins side by side: there one sees what the distances
/// of the settings do. The tests hold them to that.
const PREVIEW_WIRES: [([f32; 2], [f32; 2], usize); 3] = [
    ([84.0, 18.0], [230.0, 50.0], 0),
    ([84.0, 48.0], [230.0, 76.0], 0),
    ([150.0, 78.0], [230.0, 100.0], 1),
];

/// The nodes of the preview: left, top, right and bottom.
const PREVIEW_NODES: [[f32; 4]; 4] = [
    [14.0, 6.0, 84.0, 30.0],
    [14.0, 36.0, 84.0, 60.0],
    [90.0, 66.0, 150.0, 90.0],
    [230.0, 36.0, 290.0, 112.0],
];

/// Wires between nodes, with the code that draws them in a graph.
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

    let p = |x: f32, y: f32| Pos2::new(rect.min.x + x * s, rect.min.y + y * s);
    let nodes = PREVIEW_NODES
        .map(|[left, top, right, bottom]| Rect::from_min_max(p(left, top), p(right, bottom)));
    for node in nodes {
        let (round, line) = (style.rounding.widget, style.metrics.border);
        ui.painter()
            .rect_filled(node, round, style.palette.elevated);
        ui.painter()
            .rect_stroke(node, round, line, style.palette.stroke_strong);
    }
    let ty = [PinType::Exec, PinType::Float, PinType::Float];
    let samples = PREVIEW_WIRES.iter().zip(nodes).zip(ty);
    let samples: Vec<_> = samples
        .map(|(((a, b, row), node), ty)| (p(a[0], a[1]), p(b[0], b[1]), node, *row, ty))
        .collect();

    let mut painter = ui.painter();
    for (a, b, node, row, ty) in samples {
        let meta = RouteMeta {
            src_rect: Some(node),
            dst_rect: Some(nodes[3]),
            target_pin_index: row,
            // The preview draws one wire per row, never a converging pair.
            converge_index: 0,
            node_rects: &nodes,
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
        for end in [a, b] {
            painter.circle_filled(end, 3.0 * s, color);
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
        let (a, b, bi) = PREVIEW_WIRES[i];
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

    /// A preview that shows straight lines, or wires that turn at one place, says nothing.
    #[test]
    fn the_preview_shows_what_the_settings_do() {
        for style in [WireStyle::Manhattan, WireStyle::Subway] {
            for i in 0..PREVIEW_WIRES.len() {
                let points = route_sample(i, style);
                assert!(points.len() > 2, "{style:?}: wire {i} is a straight line");
            }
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

    #[test]
    fn the_wires_of_the_preview_end_at_its_nodes() {
        let [.., target] = PREVIEW_NODES;
        for ((from, to, _), node) in PREVIEW_WIRES.iter().zip(PREVIEW_NODES) {
            assert_eq!((from[0], to[0]), (node[2], target[0]));
            assert!((node[1]..node[3]).contains(&from[1]));
            assert!((target[1]..target[3]).contains(&to[1]));
        }
    }
}
