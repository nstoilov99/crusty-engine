//! The start screen: a new scene, the scenes used last, and the samples. It
//! opens over the editor at start-up and from Help.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::Painter;
use crusty_gui::response::Response;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Button, Checkbox, Label, Window};
use serde::{Deserialize, Serialize};

use super::menu_bar::MenuAction;

/// Scenes remembered, and shown: as many as fit beside the samples.
const RECENT: usize = 6;
const WIDTH: f32 = 680.0;
const LEFT_W: f32 = 210.0;
const GAP: f32 = 24.0;
const BUTTON_H: f32 = 30.0;
const SAMPLE_H: f32 = 26.0;
const RECENT_H: f32 = 44.0;
const TITLE_H: f32 = 26.0;
/// Font size of a section's title.
const SECTION: f32 = 14.0;

/// A scene the user opened or saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentScene {
    /// Content-relative.
    pub path: String,
    /// Seconds since 1970.
    pub used: u64,
}

/// Put the scene at `path` first in `recent`.
pub fn remember_scene(recent: &mut Vec<RecentScene>, path: &str) {
    recent.retain(|scene| scene.path != path);
    let path = path.to_string();
    recent.insert(0, RecentScene { path, used: now() });
    recent.truncate(RECENT);
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or(Duration::ZERO).as_secs()
}

/// Something that comes with the engine to look at.
#[derive(Debug, PartialEq)]
pub struct Sample {
    name: &'static str,
    about: &'static str,
    pub scene: &'static str,
    /// Opened after the scene that runs it.
    pub graph: Option<&'static str>,
}

static SAMPLES: [Sample; 3] = [
    Sample {
        name: "Locomotion",
        about: "A character that walks, runs and climbs stairs",
        scene: "scenes/locomotion_demo.scene",
        graph: None,
    },
    Sample {
        name: "Greybox",
        about: "A large world that loads around the camera",
        scene: "scenes/greybox.scene",
        graph: None,
    },
    Sample {
        name: "Graph demo",
        about: "A visual script, and the scene that runs it",
        scene: "scenes/main.scene",
        graph: Some("graphs/runner_demo.graph"),
    },
];

/// What the open start screen lists. Read once, when it opens.
pub struct StartScreen {
    project: String,
    recent: Vec<RecentScene>,
    samples: Vec<&'static Sample>,
}

impl StartScreen {
    /// Lists only what `exists` says is there.
    pub fn new(project: &str, recent: &[RecentScene], exists: impl Fn(&str) -> bool) -> Self {
        let recent = recent.iter().filter(|scene| exists(&scene.path));
        let samples = SAMPLES.iter().filter(|sample| exists(sample.scene));
        Self {
            project: project.to_string(),
            recent: recent.cloned().collect(),
            samples: samples.collect(),
        }
    }
}

/// Every choice closes it, as Escape does: `screen` is `None` then.
pub fn start_screen_panel(
    ui: &mut Ui,
    screen: &mut Option<StartScreen>,
    at_startup: &mut bool,
) -> MenuAction {
    let mut action = MenuAction::None;
    let Some(shown) = screen else {
        return action;
    };
    let mut open = true;
    Window::new("Start")
        .open(&mut open)
        .modal(true)
        .resizable(false)
        .collapsible(false)
        .anchor_center(true)
        .auto_size(true)
        .default_size(Vec2::new(WIDTH, 380.0))
        .show(ui, |ui| {
            let body = ui.available();
            let left = Rect::from_min_size(body.min, Vec2::new(LEFT_W, body.height()));
            let right = Rect::from_min_max(Pos2::new(left.max.x + GAP, body.min.y), body.max);
            let left = column(ui, "left", left, |ui| start_column(ui, shown, &mut action));
            let right = column(ui, "right", right, |ui| {
                recent_column(ui, &shown.recent, &mut action)
            });
            ui.set_cursor(Pos2::new(body.min.x, left.max(right)));
            ui.add_space(12.0);
            ui.separator();
            Checkbox::new(at_startup, "Show this when the editor starts").show(ui);
        });
    if !open || action != MenuAction::None {
        *screen = None;
    }
    action
}

/// Returns where it ends.
fn column(ui: &mut Ui, id: &str, rect: Rect, body: impl FnOnce(&mut Ui)) -> f32 {
    let id = ui.alloc_id(id);
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 6.0,
    };
    let ((), used) = ui.run_at(rect, Direction::TopDown, id, options, body);
    rect.min.y + used.height()
}

fn start_column(ui: &mut Ui, screen: &StartScreen, action: &mut MenuAction) {
    let size = ui.style().fonts.title;
    title(ui, &screen.project, size);
    let buttons = [
        (Button::new("New Scene").primary(), MenuAction::NewScene),
        (Button::new("Open Scene\u{2026}"), MenuAction::OpenScene),
        (
            Button::new("Project Settings\u{2026}"),
            MenuAction::OpenProjectSettings,
        ),
    ];
    for (button, does) in buttons {
        let size = Vec2::new(LEFT_W, BUTTON_H);
        if button.exact_size(size).show(ui).clicked {
            *action = does;
        }
    }
    if screen.samples.is_empty() {
        return;
    }
    ui.add_space(12.0);
    title(ui, "Samples", SECTION);
    let size = ui.style().fonts.body;
    for sample in &screen.samples {
        let row = row(
            ui,
            "samples",
            sample.name,
            SAMPLE_H,
            |painter, rect, text| {
                let y = rect.center().y - size * 0.625;
                painter.text(
                    Pos2::new(rect.min.x + 8.0, y),
                    sample.name,
                    size,
                    text,
                    None,
                );
            },
        );
        if row.hovered {
            show_tooltip_for(ui, row.rect, sample.about);
        }
        if row.clicked {
            *action = MenuAction::OpenSample(sample);
        }
    }
}

fn recent_column(ui: &mut Ui, recent: &[RecentScene], action: &mut MenuAction) {
    title(ui, "Recent scenes", SECTION);
    let style = ui.style();
    let dim = style.palette.text_secondary;
    if recent.is_empty() {
        Label::new("Scenes you open or save are listed here.")
            .color(dim)
            .show(ui);
    }
    let (body, small) = (style.fonts.body, style.fonts.small);
    let now = now();
    for scene in recent {
        let when = ago(now.saturating_sub(scene.used));
        let row = row(
            ui,
            "recent",
            &scene.path,
            RECENT_H,
            |painter, rect, text| {
                let [x, right] = [rect.min.x + 8.0, rect.max.x - 8.0];
                let when_w = painter.measure_text(&when, small, None).x;
                let y = rect.min.y + 6.0;
                painter.text(Pos2::new(right - when_w, y + 1.0), &when, small, dim, None);
                let name = painter.elide(
                    scene_name(&scene.path),
                    body,
                    right - when_w - 8.0 - x,
                    Elide::End,
                );
                painter.text(Pos2::new(x, y), &name, body, text, None);
                let path = painter.elide(&scene.path, small, right - x, Elide::Start);
                painter.text(Pos2::new(x, y + 18.0), &path, small, dim, None);
            },
        );
        if row.clicked {
            *action = MenuAction::OpenSceneFile(scene.path.clone());
        }
    }
}

fn title(ui: &mut Ui, text: &str, size: f32) {
    let style = ui.style();
    let rect = ui.allocate(Vec2::new(ui.available().width(), TITLE_H));
    let mut painter = ui.painter();
    let text = painter.elide(text, size, rect.width(), Elide::End);
    let y = rect.min.y + (TITLE_H - 4.0) * 0.5 - size * 0.625;
    let at = Pos2::new(rect.min.x, y);
    painter.text(at, &text, size, style.palette.text, None);
}

/// A row to click, as `list/name`. `paint` gets its rectangle and text colour.
fn row(
    ui: &mut Ui,
    list: &str,
    name: &str,
    height: f32,
    paint: impl FnOnce(&mut Painter<'_>, Rect, Color),
) -> Response {
    let style = ui.style();
    let rect = ui.allocate(Vec2::new(ui.available().width(), height));
    ui.named(list, |ui| {
        let id = ui.alloc_id(name);
        let row = ui.interact(id, rect);
        ui.record(id, WidgetKind::Button, name, rect);
        let mut painter = ui.painter();
        if row.hovered {
            painter.rect_filled(rect, style.rounding.small, style.palette.hover);
        }
        paint(&mut painter, rect, style.palette.text);
        row
    })
}

fn scene_name(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.strip_suffix(".scene").unwrap_or(file)
}

fn ago(seconds: u64) -> String {
    let [minutes, hours, days] = [seconds / 60, seconds / 3600, seconds / 86400];
    match (minutes, hours, days) {
        // Long enough for a slow run of the harness.
        (0..5, ..) => "Just now".to_string(),
        (_, 0, _) => format!("{minutes} minutes ago"),
        (_, 1, _) => "1 hour ago".to_string(),
        (_, _, 0) => format!("{hours} hours ago"),
        (_, _, 1) => "1 day ago".to_string(),
        _ => format!("{days} days ago"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scene_used_last_comes_first_and_only_once() {
        let mut recent = Vec::new();
        for path in ["a", "b", "c", "a"] {
            remember_scene(&mut recent, path);
        }
        let paths = |recent: &[RecentScene]| -> Vec<String> {
            recent.iter().map(|scene| scene.path.clone()).collect()
        };
        assert_eq!(paths(&recent), ["a", "c", "b"]);
        for n in 0..RECENT {
            remember_scene(&mut recent, &n.to_string());
        }
        assert_eq!(recent.len(), RECENT);
        assert!(!paths(&recent).contains(&"a".to_string()));
    }

    #[test]
    fn it_lists_what_is_there() {
        let exists = |path: &str| std::path::Path::new("../content").join(path).exists();
        let mut recent = Vec::new();
        remember_scene(&mut recent, "scenes/demo.scene");
        remember_scene(&mut recent, "scenes/no_such.scene");
        let screen = StartScreen::new("p", &recent, exists);
        assert_eq!(screen.recent, recent[1..]);
        assert_eq!(screen.samples.len(), SAMPLES.len());
        let mut graphs = SAMPLES.iter().filter_map(|sample| sample.graph);
        assert!(graphs.all(exists));
    }

    #[test]
    fn times_are_told_in_the_largest_unit_that_fits() {
        let told = [59, 299, 300, 3599, 3600, 7200, 86_399, 86_400, 200_000].map(ago);
        assert_eq!(
            told,
            [
                "Just now",
                "Just now",
                "5 minutes ago",
                "59 minutes ago",
                "1 hour ago",
                "2 hours ago",
                "23 hours ago",
                "1 day ago",
                "2 days ago",
            ]
        );
    }
}
