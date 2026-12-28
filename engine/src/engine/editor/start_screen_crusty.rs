//! The start screen: a new scene, the scenes used last, and the samples, each
//! with its picture. It opens over the editor at start-up and from Help.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::math::{Color, Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::response::Response;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Checkbox, ScrollArea, Window};

use super::icons::{own_colors, paint_icon};
use super::menu_bar::MenuAction;
use super::recent_scenes::{now, RecentScene};
use super::scene_template::SceneTemplate;

const WIDTH: f32 = 960.0;
/// Free space left around it in a small window.
const MARGIN: f32 = 24.0;

/// The left side, with what to do.
const RAIL_W: f32 = 232.0;
const RAIL_PAD: f32 = 16.0;
const LOGO: f32 = 32.0;
const HEAD_H: f32 = 72.0;
const TEMPLATE_H: f32 = 61.0;
const TEMPLATE_PICTURE: Vec2 = Vec2::new(80.0, 45.0);
const ACTION_H: f32 = 32.0;
const FOOT_H: f32 = 48.0;

/// The right side, with scenes to open.
const PAD: f32 = 24.0;
const COLUMNS: usize = 3;
const GAP: f32 = 12.0;
const CARD_TEXT_H: f32 = 44.0;
const TITLE_H: f32 = 28.0;
/// Two rows of cards.
const RECENT: usize = 2 * COLUMNS;

/// Font size of a section's title.
const SECTION: f32 = 14.0;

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
        about: "Walk, run and climb stairs",
        scene: "scenes/locomotion_demo.scene",
        graph: None,
    },
    Sample {
        name: "Greybox",
        about: "A large world that streams in",
        scene: "scenes/greybox.scene",
        graph: None,
    },
    Sample {
        name: "Graph demo",
        about: "A visual script and its scene",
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
        let samples = SAMPLES
            .iter()
            .filter(|sample| exists(sample.scene) && sample.graph.is_none_or(&exists));
        Self {
            project: project.to_string(),
            recent: recent.take(RECENT).cloned().collect(),
            samples: samples.collect(),
        }
    }
}

/// What the start screen draws with, beside what it lists.
pub struct StartScreenCtx<'a> {
    pub icons: &'a HashMap<String, TextureId>,
    /// The picture of a scene, by its key in
    /// [`scene_pictures`](super::scene_pictures).
    pub picture: &'a mut dyn FnMut(&str) -> Option<TextureId>,
    /// Whether the start screen opens with the editor.
    pub at_startup: &'a mut bool,
}

/// Every choice closes it, as Escape does: `screen` is `None` then.
pub fn start_screen_panel(
    ui: &mut Ui,
    screen: &mut Option<StartScreen>,
    mut ctx: StartScreenCtx,
) -> MenuAction {
    let mut action = MenuAction::None;
    let Some(shown) = screen else {
        return action;
    };
    let space = ui.ctx().screen_rect();
    let width = WIDTH.min(space.width() - 2.0 * MARGIN);
    let (mut open, mut close) = (true, false);
    Window::new("Start")
        .open(&mut open)
        .modal(true)
        .title_bar(false)
        .resizable(false)
        .anchor_center(true)
        .auto_size(true)
        .default_size(Vec2::new(width, 500.0))
        .show(ui, |ui| {
            // The body stands off from the window's edge, the rail does not.
            let pad = ui.style().spacing.padding;
            let body = ui.available().expand(pad);
            let split = body.min.x + RAIL_W;
            let right = Rect::from_min_max(
                Pos2::new(split + PAD, body.min.y),
                Pos2::new(body.max.x - PAD, body.max.y),
            );
            let most = space.height() - 2.0 * MARGIN;
            let scenes = scenes_side(ui, shown, &mut ctx, right, most, &mut action);
            let least = HEAD_H + rail_height() + FOOT_H;
            let height = scenes.max(least).min(most);
            let rail = Rect::from_min_size(body.min, Vec2::new(RAIL_W, height));
            rail_side(ui, shown, &mut ctx, rail, &mut action);
            close = close_button(ui, ctx.icons, Pos2::new(body.max.x, body.min.y));
            // The window adds its padding again.
            ui.set_cursor(Pos2::new(
                body.min.x,
                body.min.y + height + ui.style().spacing.item - pad,
            ));
        });
    if !open || close || action != MenuAction::None {
        *screen = None;
        // What had the keyboard here is gone.
        ui.ctx_mut().clear_focus();
    }
    action
}

fn rail_height() -> f32 {
    TITLE_H + TEMPLATE_H * SceneTemplate::ALL.len() as f32 + 17.0 + ACTION_H * 2.0
}

fn rail_side(
    ui: &mut Ui,
    screen: &StartScreen,
    ctx: &mut StartScreenCtx,
    rail: Rect,
    action: &mut MenuAction,
) {
    let style = ui.style();
    let corner = style.rounding.panel.nw;
    let rounding = Rounding {
        nw: corner,
        sw: corner,
        ne: 0.0,
        se: 0.0,
    };
    let fill = rail.shrink(style.metrics.border);
    ui.painter()
        .rect_filled(fill, rounding, style.palette.window);

    // Whose editor this is.
    let logo = Rect::from_min_size(rail.min + Vec2::new(RAIL_PAD, 20.0), Vec2::splat(LOGO));
    if let Some(&texture) = ctx.icons.get("logo") {
        image(ui, logo, texture, style.palette.accent_active);
    }
    let x = logo.max.x + 10.0;
    let mut painter = ui.painter();
    let room = rail.max.x - RAIL_PAD - x;
    let name = painter.elide(&screen.project, SECTION, room, Elide::End);
    let y = logo.min.y - 1.0;
    painter.text(Pos2::new(x, y), &name, SECTION, style.palette.text, None);
    let small = style.fonts.small;
    let dim = style.palette.text_secondary;
    painter.text(Pos2::new(x, y + 19.0), "Crusty Engine", small, dim, None);

    let rows = Rect::from_min_max(
        Pos2::new(rail.min.x + 8.0, rail.min.y + HEAD_H),
        Pos2::new(rail.max.x - 8.0, rail.max.y - FOOT_H),
    );
    column(ui, "rail", rows, |ui| {
        section(ui, "New scene", 8.0);
        for template in SceneTemplate::ALL {
            let picture = (ctx.picture)(template.picture());
            if template_row(ui, ctx.icons, template, picture).clicked {
                *action = MenuAction::NewScene(template);
            }
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        let actions = [
            ("folder-open", "Open Scene\u{2026}", MenuAction::OpenScene),
            (
                "settings",
                "Project Settings\u{2026}",
                MenuAction::OpenProjectSettings,
            ),
        ];
        for (icon, label, does) in actions {
            if action_row(ui, ctx.icons, icon, label).clicked {
                *action = does;
            }
        }
    });

    let foot = Rect::from_min_max(
        Pos2::new(rail.min.x + RAIL_PAD, rail.max.y - 32.0),
        Pos2::new(rail.max.x, rail.max.y),
    );
    column(ui, "foot", foot, |ui| {
        Checkbox::new(ctx.at_startup, "Show when the editor starts").show(ui);
    });
}

/// Returns how high the window has to be for it, at most `most`.
fn scenes_side(
    ui: &mut Ui,
    screen: &StartScreen,
    ctx: &mut StartScreenCtx,
    rect: Rect,
    most: f32,
    action: &mut MenuAction,
) -> f32 {
    let mut content = 0.0;
    column(ui, "scenes", rect, |ui| {
        let area = ScrollArea::new(most).inset(0.0).spacing(0.0);
        area.show(ui, |ui| {
            let start = ui.cursor().y;
            ui.add_space(16.0);
            if !screen.recent.is_empty() {
                section(ui, "Recent scenes", 0.0);
                let now = now();
                let cards = screen.recent.iter().map(|scene| Card {
                    key: &scene.path,
                    name: scene_name(&scene.path),
                    about: ago(now.saturating_sub(scene.used)),
                    scene: &scene.path,
                });
                let picked = card_grid(ui, "recent", cards, ctx);
                if let Some(scene) = picked.and_then(|i| screen.recent.get(i)) {
                    *action = MenuAction::OpenSceneFile(scene.path.clone());
                }
                ui.add_space(8.0);
            }
            if !screen.samples.is_empty() {
                section(ui, "Samples", 0.0);
                let cards = screen.samples.iter().map(|sample| Card {
                    key: sample.name,
                    name: sample.name,
                    about: sample.about.to_string(),
                    scene: sample.scene,
                });
                let picked = card_grid(ui, "samples", cards, ctx);
                if let Some(sample) = picked.and_then(|i| screen.samples.get(i)) {
                    *action = MenuAction::OpenSample(sample);
                }
            }
            ui.add_space(PAD - GAP);
            content = ui.cursor().y - start;
        });
    });
    content
}

struct Card<'a> {
    /// What it is called in the UI tree.
    key: &'a str,
    name: &'a str,
    about: String,
    scene: &'a str,
}

/// Returns the card that was chosen.
fn card_grid<'a>(
    ui: &mut Ui,
    list: &str,
    cards: impl Iterator<Item = Card<'a>>,
    ctx: &mut StartScreenCtx,
) -> Option<usize> {
    let left = ui.available().min.x;
    let columns = COLUMNS as f32;
    let width = (ui.available().width() - GAP * (columns - 1.0)) / columns;
    let height = width * 9.0 / 16.0 + CARD_TEXT_H;
    let mut row = Rect::from_min_size(Pos2::new(left, 0.0), Vec2::ZERO);
    let mut picked = None;
    for (i, card) in cards.enumerate() {
        let column = i % COLUMNS;
        if column == 0 {
            row = ui.allocate(Vec2::new(ui.available().width(), height + GAP));
        }
        let x = left + column as f32 * (width + GAP);
        let rect = Rect::from_min_size(Pos2::new(x, row.min.y), Vec2::new(width, height));
        let picture = (ctx.picture)(card.scene);
        let shown = scene_card(ui, list, &card, rect, picture, ctx.icons);
        if shown.hovered && list == "recent" {
            show_tooltip_for(ui, rect, card.scene);
        }
        if shown.clicked {
            picked = Some(i);
        }
    }
    picked
}

fn scene_card(
    ui: &mut Ui,
    list: &str,
    card: &Card,
    rect: Rect,
    picture: Option<TextureId>,
    icons: &HashMap<String, TextureId>,
) -> Response {
    let style = ui.style();
    let pal = style.palette;
    let (response, focused) = choice(ui, list, card.key, rect);
    let (fill, border) = if response.hovered {
        (pal.hover, pal.stroke_strong)
    } else {
        (pal.header, pal.stroke)
    };
    ui.painter().rect_filled(rect, style.rounding.widget, fill);

    let edge = style.metrics.border;
    let well = Rect::from_min_size(
        rect.min + Vec2::splat(edge),
        Vec2::new(rect.width() - 2.0 * edge, rect.width() * 9.0 / 16.0),
    );
    match picture {
        Some(texture) => image(ui, well, texture, Color::WHITE),
        None => {
            ui.painter().rect_filled(well, 0.0, pal.input);
            if let Some(&texture) = icons.get("scene") {
                paint_icon(ui, texture, well.center(), 32.0, own_colors(false));
            }
        }
    }
    let border = if focused { pal.focus_ring } else { border };
    let mut painter = ui.painter();
    painter.rect_stroke(rect, style.rounding.widget, edge, border);

    let (body, small) = (style.fonts.body, style.fonts.small);
    let (x, y) = (rect.min.x + 10.0, well.max.y + 6.0);
    let room = rect.width() - 20.0;
    let name = painter.elide(card.name, body, room, Elide::End);
    painter.text(Pos2::new(x, y), &name, body, pal.text, None);
    let about = painter.elide(&card.about, small, room, Elide::End);
    painter.text(
        Pos2::new(x, y + 17.0),
        &about,
        small,
        pal.text_secondary,
        None,
    );
    response
}

fn template_row(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    template: SceneTemplate,
    picture: Option<TextureId>,
) -> Response {
    let style = ui.style();
    let pal = style.palette;
    let rect = ui.allocate(Vec2::new(ui.available().width(), TEMPLATE_H));
    let row = rail_choice(ui, "new scene", template.name(), rect);
    let well = Rect::from_center_size(
        Pos2::new(rect.min.x + 8.0 + TEMPLATE_PICTURE.x * 0.5, rect.center().y),
        TEMPLATE_PICTURE,
    );
    match picture {
        Some(texture) => image(ui, well, texture, Color::WHITE),
        None => {
            if let Some(&texture) = icons.get("scene") {
                paint_icon(ui, texture, well.center(), 20.0, own_colors(false));
            }
        }
    }
    let mut painter = ui.painter();
    painter.rect_stroke(well, 0.0, style.metrics.border, pal.stroke);
    let (x, y) = (well.max.x + 10.0, rect.center().y - 18.0);
    let (body, small) = (style.fonts.body, style.fonts.small);
    painter.text(Pos2::new(x, y + 1.0), template.name(), body, pal.text, None);
    let dim = pal.text_secondary;
    painter.text(Pos2::new(x, y + 18.0), template.about(), small, dim, None);
    row
}

fn action_row(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    icon: &str,
    label: &str,
) -> Response {
    let style = ui.style();
    let rect = ui.allocate(Vec2::new(ui.available().width(), ACTION_H));
    let row = rail_choice(ui, "actions", label, rect);
    let color = match row.hovered {
        true => style.palette.text,
        false => style.palette.text_secondary,
    };
    if let Some(&texture) = icons.get(icon) {
        let center = Pos2::new(rect.min.x + 16.0, rect.center().y);
        paint_icon(ui, texture, center, 16.0, color);
    }
    let body = style.fonts.body;
    let at = Pos2::new(rect.min.x + 34.0, rect.center().y - body * 0.625);
    ui.painter().text(at, label, body, style.palette.text, None);
    row
}

/// A row of the rail, lit under the pointer.
fn rail_choice(ui: &mut Ui, list: &str, name: &str, rect: Rect) -> Response {
    let style = ui.style();
    let (row, focused) = choice(ui, list, name, rect);
    let rounding = style.rounding.widget;
    let mut painter = ui.painter();
    if row.hovered {
        painter.rect_filled(rect, rounding, style.palette.elevated);
    }
    if focused {
        let width = style.metrics.border;
        painter.rect_stroke(rect, rounding, width, style.palette.focus_ring);
    }
    row
}

/// Something to click or to reach with Tab, as `list/name`. Also says whether
/// it has the keyboard.
fn choice(ui: &mut Ui, list: &str, name: &str, rect: Rect) -> (Response, bool) {
    ui.named(list, |ui| {
        let id = ui.alloc_id((list, name));
        let choice = ui.interact_focusable(id, rect);
        ui.record(id, WidgetKind::Button, name, rect);
        choice
    })
}

fn close_button(ui: &mut Ui, icons: &HashMap<String, TextureId>, corner: Pos2) -> bool {
    let rect = Rect::from_center_size(corner + Vec2::new(-22.0, 22.0), Vec2::splat(24.0));
    let style = ui.style();
    let id = ui.alloc_id("close");
    let button = ui.interact(id, rect);
    ui.record(id, WidgetKind::Button, "close", rect);
    let color = match button.hovered {
        true => style.palette.text,
        false => style.palette.text_secondary,
    };
    if button.hovered {
        ui.painter()
            .rect_filled(rect, style.rounding.widget, style.palette.hover);
    }
    if let Some(&texture) = icons.get("close") {
        paint_icon(ui, texture, rect.center(), 16.0, color);
    }
    button.clicked
}

fn column(ui: &mut Ui, id: &str, rect: Rect, body: impl FnOnce(&mut Ui)) {
    let id = ui.alloc_id(id);
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    ui.run_at(rect, Direction::TopDown, id, options, body);
}

fn section(ui: &mut Ui, text: &str, inset: f32) {
    let color = ui.style().palette.text;
    let rect = ui.allocate(Vec2::new(ui.available().width(), TITLE_H));
    let at = Pos2::new(rect.min.x + inset, rect.min.y + 2.0);
    ui.painter().text(at, text, SECTION, color, None);
}

fn image(ui: &mut Ui, rect: Rect, texture: TextureId, tint: Color) {
    ui.ctx_mut().paint.push(PaintCmd::Image {
        rect,
        uv_min: Pos2::new(0.0, 0.0),
        uv_max: Pos2::new(1.0, 1.0),
        tint,
        texture,
    });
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
    use super::super::recent_scenes::remember_scene;
    use super::*;

    #[test]
    fn it_lists_what_is_there() {
        let exists = |path: &str| std::path::Path::new("../content").join(path).exists();
        let mut recent = Vec::new();
        remember_scene(&mut recent, "scenes/demo.scene");
        remember_scene(&mut recent, "scenes/no_such.scene");
        remember_scene(&mut recent, r"scenes\demo.scene");
        let screen = StartScreen::new("p", &recent, exists);
        assert_eq!(recent.len(), 2);
        assert_eq!(screen.recent, recent[..1]);
        assert_eq!(screen.samples.len(), SAMPLES.len());
        let without_graphs = StartScreen::new("p", &[], |path| path.ends_with(".scene"));
        assert!(without_graphs.samples.iter().all(|s| s.graph.is_none()));
        assert!(without_graphs.samples.len() < SAMPLES.len());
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
