//! The start screen: a new scene, the scenes used last, and the samples, each
//! with its picture. It opens over the editor at start-up and from Help.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::response::Response;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Checkbox, ScrollArea, Window};

use super::icons::{own_colors, paint_icon};
use super::menu_bar::MenuAction;
use super::recent_scenes::{now, remember_scene, RecentScene};
use super::scene_pictures::{GRAPH_SQUARE, SQUARE_CUT};
use super::scene_template::SceneTemplate;
use crate::engine::assets::asset_source::file_name;

const WIDTH: f32 = 1024.0;
/// Free space left around it in a small window.
const MARGIN: f32 = 24.0;

/// The left side, with what to do.
const RAIL_W: f32 = 256.0;
const RAIL_PAD: f32 = 16.0;
/// From the edge of its rows to a card of the rail: the rows are wider, for
/// what lights up under the pointer.
const RAIL_INSET: f32 = 8.0;
const LOGO: f32 = 32.0;
const HEAD_H: f32 = 72.0;
const TEMPLATE_H: f32 = 76.0;
const TEMPLATE_GAP: f32 = 6.0;
const TEMPLATE_PICTURE: Vec2 = Vec2::new(96.0, 54.0);
const ACTION_H: f32 = 32.0;
/// "Open Scene…", which has the edge of the cards above it: it is what one does most.
const OPEN_H: f32 = 36.0;
const FOOT_H: f32 = 48.0;

/// The right side, with scenes to open.
const PAD: f32 = 24.0;
/// So that the first heading is on the line of the way back.
const TOP: f32 = 11.0;
const RECENT_COLUMNS: usize = 4;
const SAMPLE_COLUMNS: usize = 3;
const GAP: f32 = 12.0;
/// Below a list, and its last row has the gap to the next row too.
const LIST_GAP: f32 = 10.0;
const CARD_TEXT_H: f32 = 52.0;
const MIN_CARD_W: f32 = 120.0;
const TITLE_H: f32 = 28.0;

const HEADING: f32 = 16.0;
/// "Create scene" and the lists beside it.
const SECTION: f32 = 14.0;
const NAME: f32 = 14.0;
/// What a card says about its scene, under the name.
const ABOUT: f32 = 13.0;
/// The way back, at the top right: as high as a heading beside it.
const BACK_H: f32 = 28.0;
/// The row at the bottom, where the check box of the rail is.
const FOOT_ROW: f32 = 32.0;
/// Shown where a scene has no picture yet.
const NO_PICTURE: &str = "No picture yet";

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
        about: "A character that walks and climbs",
        scene: "scenes/locomotion_demo.scene",
        graph: None,
    },
    Sample {
        name: "Greybox",
        about: "A world that loads as you go",
        scene: "scenes/greybox.scene",
        graph: None,
    },
    Sample {
        name: "Graph Demo",
        about: "A graph that makes a duck hop",
        scene: "scenes/main.scene",
        graph: Some("graphs/runner_demo.graph"),
    },
];

/// What the open start screen lists. Read once, when it opens.
pub struct StartScreen {
    recent: Vec<RecentScene>,
    /// The first of them is the one that is open.
    is_first_open: bool,
    samples: Vec<&'static Sample>,
    /// What had the keyboard in the last frame.
    focused: Option<Id>,
    /// Until its first frame, which gives the keyboard to the first template:
    /// Enter makes a scene.
    opens: bool,
    /// What Tab went to, for the side that it is in.
    reveal: [Option<(f32, f32)>; 2],
    /// A key was used here: from then on what has the keyboard shows it.
    /// Before, the ring on the first template looked like a choice made.
    keys: bool,
}

impl StartScreen {
    /// Without recent scenes the samples have the room to themselves, and
    /// larger pictures.
    fn square(&self) -> bool {
        self.recent.is_empty()
    }

    /// Lists only what `exists` says is there, and drops the rest from
    /// `recent`, where it would take the place of another scene. `open`: the path and the
    /// name of the scene that is open, which comes first.
    pub fn new(
        recent: &mut Vec<RecentScene>,
        open: (&str, &str),
        exists: impl Fn(&str) -> bool,
    ) -> Self {
        recent.retain(|scene| exists(&scene.path));
        let mut shown = recent.clone();
        // A new scene has no file yet.
        let is_first_open = !open.0.is_empty() && exists(open.0);
        if is_first_open {
            remember_scene(&mut shown, open.0, open.1);
        }
        let samples = SAMPLES
            .iter()
            .filter(|sample| exists(sample.scene) && sample.graph.is_none_or(&exists));
        Self {
            recent: shown,
            is_first_open,
            samples: samples.collect(),
            focused: None,
            opens: true,
            reveal: [None; 2],
            keys: false,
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
    let moved = ui.ctx().memory.focused_widget != shown.focused;
    if !shown.opens && (moved || !ui.ctx().input.key_presses.is_empty()) {
        shown.keys = true;
    }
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
            let height = scenes_height(shown, right.width()).max(rail_height());
            let height = height.min(most);
            let rail = Rect::from_min_size(body.min, Vec2::new(RAIL_W, height));
            // In the order that Tab goes through them.
            rail_side(ui, shown, &mut ctx, rail, &mut action);
            scenes_side(ui, shown, &mut ctx, right, height, &mut action);
            shown.focused = ui.ctx().memory.focused_widget;
            shown.opens = false;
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
    let templates = TEMPLATE_H * SceneTemplate::ALL.len() as f32;
    HEAD_H + TITLE_H + templates + OPEN_H + 17.0 + ACTION_H * 2.0 + FOOT_H
}

fn scenes_height(screen: &StartScreen, width: f32) -> f32 {
    let lists = [
        (screen.recent.len(), RECENT_COLUMNS),
        (screen.samples.len(), SAMPLE_COLUMNS),
    ];
    let lists = lists.into_iter().filter(|&(cards, _)| cards > 0);
    let heights = lists.map(|(cards, columns)| {
        let columns = self::columns(width, columns);
        let rows = cards.div_ceil(columns) as f32;
        let card = card_size(width, columns, screen.square());
        TITLE_H + rows * (card.y + GAP) + LIST_GAP
    });
    TOP + heights.sum::<f32>()
}

/// Fewer in a narrow window.
fn columns(width: f32, most: usize) -> usize {
    let fit = (width + GAP) / (MIN_CARD_W + GAP);
    (fit as usize).clamp(1, most)
}

fn card_size(width: f32, columns: usize, square: bool) -> Vec2 {
    let columns = columns as f32;
    let width = (width - GAP * (columns - 1.0)) / columns;
    Vec2::new(width, picture_height(width, square) + CARD_TEXT_H)
}

fn picture_height(width: f32, square: bool) -> f32 {
    match square {
        true => width,
        false => (width * 9.0 / 16.0).round(),
    }
}

fn rail_side(
    ui: &mut Ui,
    screen: &mut StartScreen,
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

    let logo = Rect::from_min_size(
        rail.min + Vec2::new(RAIL_PAD - 4.0, 20.0),
        Vec2::splat(LOGO),
    );
    if let Some(&texture) = ctx.icons.get("logo") {
        image(ui, logo, texture, style.palette.accent_active);
    }
    let x = logo.max.x + 8.0;
    let at = Pos2::new(x, logo.center().y - HEADING * 0.625);
    let (color, medium) = (style.palette.text, FontFamily::Medium);
    ui.painter()
        .text_family(at, "Crusty Engine", HEADING, color, None, medium);

    let rows = Rect::from_min_max(
        Pos2::new(rail.min.x + 8.0, rail.min.y + HEAD_H),
        Pos2::new(rail.max.x - 8.0, rail.max.y - FOOT_H),
    );
    let mut reveal = screen.reveal[0].take();
    scrolled(ui, "rail", rows, screen.focused, &mut reveal, |ui| {
        let head = ui.allocate(Vec2::new(ui.available().width(), TITLE_H));
        let (at, color) = (head.min + Vec2::new(8.0, 2.0), ui.style().palette.text);
        let medium = FontFamily::Medium;
        ui.painter()
            .text_family(at, "Create scene", SECTION, color, None, medium);
        for template in SceneTemplate::ALL {
            let picture = (ctx.picture)(template.picture());
            let first = screen.opens && template == SceneTemplate::ALL[0];
            if template_row(ui, ctx.icons, template, picture, (first, screen.keys)).clicked {
                *action = MenuAction::NewScene(template);
            }
        }
        if open_row(ui, ctx.icons, screen.keys).clicked {
            *action = MenuAction::OpenScene;
        }
        ui.add_space(8.0);
        // As wide as the cards over it.
        let line = ui.allocate(Vec2::new(ui.available().width(), 1.0));
        let (from, to) = (line.min.x + RAIL_INSET, line.max.x - RAIL_INSET);
        let (y, stroke) = (line.center().y, ui.style().palette.stroke);
        ui.painter()
            .line_segment(Pos2::new(from, y), Pos2::new(to, y), 1.0, stroke);
        ui.add_space(8.0);
        let actions = [
            (
                "settings",
                "Project Settings\u{2026}",
                MenuAction::OpenProjectSettings,
            ),
            ("info", "Component Help", MenuAction::OpenComponentHelp),
        ];
        for (icon, label, does) in actions {
            if action_row(ui, ctx.icons, icon, label, screen.keys).clicked {
                *action = does;
            }
        }
    });
    screen.reveal[0] = reveal;

    // The check box is of the start screen, not one more thing to do.
    let rule = rail.max.y - FOOT_H + 0.5;
    let (from, to) = (rail.min.x + RAIL_PAD, rail.max.x - RAIL_PAD);
    let (line, stroke) = (style.metrics.border, style.palette.stroke);
    ui.painter()
        .line_segment(Pos2::new(from, rule), Pos2::new(to, rule), line, stroke);
    let foot = Rect::from_min_max(
        Pos2::new(rail.min.x + RAIL_PAD, rail.max.y - FOOT_ROW),
        Pos2::new(rail.max.x, rail.max.y),
    );
    column(ui, "foot", foot, |ui| {
        Checkbox::new(ctx.at_startup, "Show when the editor starts").show(ui);
    });
}

fn scenes_side(
    ui: &mut Ui,
    screen: &mut StartScreen,
    ctx: &mut StartScreenCtx,
    rect: Rect,
    height: f32,
    action: &mut MenuAction,
) {
    let rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), height));
    // Decided here: beside a scrollbar the cards are smaller, and then the
    // scrollbar could be gone in every second frame.
    let scrolls = scenes_height(screen, rect.width()) - LIST_GAP > height;
    let gutter = if scrolls { ScrollArea::GUTTER } else { 0.0 };
    let width = rect.width() - gutter;
    let mut reveal = screen.reveal[1].take();
    scrolled(ui, "scenes", rect, screen.focused, &mut reveal, |ui| {
        ui.add_space(TOP);
        if !screen.recent.is_empty() {
            section(ui, "Recent scenes");
            let now = now();
            let is_first_open = screen.is_first_open;
            let cards = screen.recent.iter().enumerate().map(|(i, scene)| Card {
                key: &scene.path,
                name: scene_name(scene),
                about: match i == 0 && is_first_open {
                    true => "Open now".to_string(),
                    false => ago(now.saturating_sub(scene.used)),
                },
                tooltip: Some(&scene.path),
                picture: &scene.path,
                ring: screen.keys,
            });
            let picked = card_grid(ui, "recent", (width, RECENT_COLUMNS), false, cards, ctx);
            if let Some(scene) = picked.and_then(|i| screen.recent.get(i)) {
                *action = MenuAction::OpenSceneFile(scene.path.clone());
            }
            ui.add_space(LIST_GAP);
        }
        if !screen.samples.is_empty() {
            let square = screen.square();
            section(ui, "Samples");
            let cards = screen.samples.iter().map(|sample| Card {
                key: sample.name,
                name: sample.name,
                about: sample.about.to_string(),
                tooltip: None,
                picture: match (sample.graph, square) {
                    (Some(_), true) => GRAPH_SQUARE,
                    (graph, _) => graph.unwrap_or(sample.scene),
                },
                ring: screen.keys,
            });
            let picked = card_grid(ui, "samples", (width, SAMPLE_COLUMNS), square, cards, ctx);
            if let Some(sample) = picked.and_then(|i| screen.samples.get(i)) {
                *action = MenuAction::OpenSample(sample);
            }
            ui.add_space(LIST_GAP);
        }
    });
    screen.reveal[1] = reveal;
}

struct Card<'a> {
    /// What it is called in the UI tree.
    key: &'a str,
    name: &'a str,
    about: String,
    tooltip: Option<&'a str>,
    /// The key of its picture.
    picture: &'a str,
    /// Whether the keyboard shows where it is.
    ring: bool,
}

/// Returns the card that was chosen.
fn card_grid<'a>(
    ui: &mut Ui,
    list: &str,
    (width, most): (f32, usize),
    square: bool,
    cards: impl Iterator<Item = Card<'a>>,
    ctx: &mut StartScreenCtx,
) -> Option<usize> {
    let left = ui.available().min.x;
    let columns = columns(width, most);
    let size = card_size(width, columns, square);
    let mut row = Rect::from_min_size(Pos2::new(left, 0.0), Vec2::ZERO);
    let mut picked = None;
    for (i, card) in cards.enumerate() {
        let column = i % columns;
        if column == 0 {
            row = ui.allocate(Vec2::new(width, size.y + GAP));
        }
        let x = left + column as f32 * (size.x + GAP);
        let rect = Rect::from_min_size(Pos2::new(x, row.min.y), size);
        let picture = (ctx.picture)(card.picture);
        let shown = scene_card(ui, list, &card, rect, square, picture, ctx.icons);
        if let (true, Some(tooltip)) = (shown.hovered, card.tooltip) {
            show_tooltip_for(ui, rect, tooltip);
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
    square: bool,
    picture: Option<TextureId>,
    icons: &HashMap<String, TextureId>,
) -> Response {
    let style = ui.style();
    let pal = style.palette;
    let (response, focused) = choice(ui, list, card.key, rect, false);
    let (fill, border) = if response.hovered {
        (pal.hover, pal.stroke_strong)
    } else {
        (pal.header, pal.stroke)
    };
    ui.painter().rect_filled(rect, style.rounding.widget, fill);

    let edge = style.metrics.border;
    let well = Rect::from_min_size(
        rect.min + Vec2::splat(edge),
        Vec2::new(rect.width() - 2.0 * edge, rect.height() - CARD_TEXT_H),
    );
    match picture {
        Some(texture) => {
            let whole = !square || card.picture == GRAPH_SQUARE;
            let cut = if whole { 0.0 } else { SQUARE_CUT };
            image_cut(ui, well, texture, Color::WHITE, cut)
        }
        None => no_picture(ui, well, icons),
    }
    let border = match focused && card.ring {
        true => pal.focus_ring,
        false => border,
    };
    let mut painter = ui.painter();
    painter.rect_stroke(rect, style.rounding.widget, edge, border);

    let body = ABOUT;
    let (x, y) = (rect.min.x + 10.0, well.max.y + 7.0);
    let room = rect.width() - 20.0;
    let name = painter.elide(card.name, NAME, room, Elide::End);
    let medium = FontFamily::Medium;
    painter.text_family(Pos2::new(x, y), &name, NAME, pal.text, None, medium);
    let about = painter.elide(&card.about, body, room, Elide::End);
    let dim = pal.text_secondary;
    painter.text(Pos2::new(x, y + 20.0), &about, body, dim, None);
    response
}

/// In place of the picture of a scene that has none: it gets one when it is saved.
fn no_picture(ui: &mut Ui, well: Rect, icons: &HashMap<String, TextureId>) {
    let style = ui.style();
    let pal = style.palette;
    ui.painter().rect_filled(well, 0.0, pal.input);
    // Lines as of a floor, so that it is a place and not a hole.
    let step = 24.0;
    let mut x = well.min.x + step;
    while x < well.max.x {
        let (from, to) = (Pos2::new(x, well.min.y), Pos2::new(x, well.max.y));
        ui.painter().line_segment(from, to, 1.0, pal.window);
        x += step;
    }
    let mut y = well.min.y + step;
    while y < well.max.y {
        let (from, to) = (Pos2::new(well.min.x, y), Pos2::new(well.max.x, y));
        ui.painter().line_segment(from, to, 1.0, pal.window);
        y += step;
    }
    let has_room = well.height() >= 72.0;
    let middle = match has_room {
        true => well.center() - Vec2::new(0.0, 10.0),
        false => well.center(),
    };
    if let Some(&texture) = icons.get("scene") {
        paint_icon(ui, texture, middle, 32.0, own_colors(true));
    }
    if has_room {
        let font = style.fonts.body;
        let size = ui.painter().measure_text(NO_PICTURE, font, None);
        let at = Pos2::new(well.center().x - size.x * 0.5, middle.y + 22.0);
        ui.painter()
            .text(at, NO_PICTURE, font, pal.text_secondary, None);
    }
}

/// `first`: it takes the keyboard. `ring`: the keyboard shows where it is.
fn template_row(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    template: SceneTemplate,
    picture: Option<TextureId>,
    (first, ring): (bool, bool),
) -> Response {
    let style = ui.style();
    let pal = style.palette;
    let rect = ui.allocate(Vec2::new(ui.available().width(), TEMPLATE_H));
    // A card as those of the scenes, with a gap to the next: from where the
    // headings and the icons of the rail begin.
    let rect = Rect::from_min_max(
        Pos2::new(rect.min.x + RAIL_INSET, rect.min.y),
        Pos2::new(rect.max.x - RAIL_INSET, rect.max.y - TEMPLATE_GAP),
    );
    let (rounding, edge) = (style.rounding.widget, style.metrics.border);
    let (row, focused) = choice(ui, "new scene", template.name(), rect, first);
    let (fill, border) = match (focused && ring, row.hovered) {
        (true, hovered) if hovered => (pal.hover, pal.focus_ring),
        (true, _) => (pal.header, pal.focus_ring),
        (false, true) => (pal.hover, pal.stroke_strong),
        (false, false) => (pal.header, pal.stroke),
    };
    ui.painter().rect_filled(rect, rounding, fill);
    ui.painter().rect_stroke(rect, rounding, edge, border);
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
    let (x, y) = (well.max.x + 10.0, rect.center().y - 19.0);
    let (name, medium) = (template.name(), FontFamily::Medium);
    painter.text_family(Pos2::new(x, y), name, NAME, pal.text, None, medium);
    let (body, dim) = (ABOUT, pal.text_secondary);
    let room = rect.max.x - 8.0 - x;
    let about = painter.elide(template.about(), body, room, Elide::End);
    painter.text(Pos2::new(x, y + 20.0), &about, body, dim, None);
    row
}

fn action_row(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    icon: &str,
    label: &str,
    ring: bool,
) -> Response {
    let rect = ui.allocate(Vec2::new(ui.available().width(), ACTION_H));
    let row = rail_choice(ui, "actions", label, rect, ring);
    action_words(ui, icons, icon, label, rect, row.hovered);
    row
}

/// A scene from a file, right below the cards that make a new one.
fn open_row(ui: &mut Ui, icons: &HashMap<String, TextureId>, ring: bool) -> Response {
    let style = ui.style();
    let (pal, rounding) = (style.palette, style.rounding.widget);
    let rect = ui.allocate(Vec2::new(ui.available().width(), OPEN_H));
    let rect = Rect::from_min_max(
        Pos2::new(rect.min.x + RAIL_INSET, rect.min.y),
        Pos2::new(rect.max.x - RAIL_INSET, rect.max.y - TEMPLATE_GAP),
    );
    let label = "Open Scene\u{2026}";
    let (row, focused) = choice(ui, "actions", label, rect, false);
    let (fill, edge) = match row.hovered {
        true => (pal.hover, pal.stroke_strong),
        false => (pal.header, pal.stroke),
    };
    let edge = if focused && ring {
        pal.focus_ring
    } else {
        edge
    };
    ui.painter().rect_filled(rect, rounding, fill);
    ui.painter()
        .rect_stroke(rect, rounding, style.metrics.border, edge);
    // A file: the folder has the colours of a kind in a list.
    action_words(ui, icons, "file", label, rect, row.hovered);
    row
}

fn action_words(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    icon: &str,
    label: &str,
    rect: Rect,
    is_hovered: bool,
) {
    let style = ui.style();
    // All in one colour: beside a command a folder is a sign, not a thing.
    let color = match is_hovered {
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
}

/// A row of the rail, lit under the pointer.
fn rail_choice(ui: &mut Ui, list: &str, name: &str, rect: Rect, ring: bool) -> Response {
    let style = ui.style();
    let (row, focused) = choice(ui, list, name, rect, false);
    let rounding = style.rounding.widget;
    let mut painter = ui.painter();
    if row.hovered {
        painter.hovered_row(rect, rounding, &style);
    }
    if focused && ring {
        let width = style.metrics.border;
        painter.rect_stroke(rect, rounding, width, style.palette.focus_ring);
    }
    row
}

/// Something to click or to reach with Tab, as `list/name`. Also says whether
/// it has the keyboard, which it takes when it is the `first` of a start
/// screen that opens.
fn choice(ui: &mut Ui, list: &str, name: &str, rect: Rect, first: bool) -> (Response, bool) {
    ui.named(list, |ui| {
        let id = ui.alloc_id((list, name));
        if first {
            ui.ctx_mut().memory.focused_widget = Some(id);
        }
        let choice = ui.interact_focusable(id, rect);
        ui.record(id, WidgetKind::Button, name, rect);
        choice
    })
}

/// The way back to the editor, which is open behind.
fn close_button(ui: &mut Ui, icons: &HashMap<String, TextureId>, corner: Pos2) -> bool {
    let style = ui.style();
    let at = Pos2::new(corner.x - 8.0 - BACK_H, corner.y + 8.0);
    let rect = Rect::from_min_size(at, Vec2::splat(BACK_H));
    let id = ui.alloc_id("close");
    let (button, focused) = ui.interact_focusable(id, rect);
    ui.record(id, WidgetKind::Button, "close", rect);
    let color = match button.hovered {
        true => style.palette.text,
        false => style.palette.text_secondary,
    };
    if button.hovered {
        ui.painter()
            .rect_filled(rect, style.rounding.widget, style.palette.hover);
        show_tooltip_for(ui, rect, "Back to the Editor (Esc)");
    }
    if focused {
        ui.painter().focus_ring(rect, style.rounding.widget, &style);
    }
    if let Some(&texture) = icons.get("close") {
        paint_icon(ui, texture, rect.center(), 12.0, color);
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

/// A column that scrolls when it is too long, also to what Tab goes to:
/// `reveal` is where that is, for the next frame.
fn scrolled(
    ui: &mut Ui,
    id: &str,
    rect: Rect,
    had_focus: Option<Id>,
    reveal: &mut Option<(f32, f32)>,
    body: impl FnOnce(&mut Ui),
) {
    column(ui, id, rect, |ui| {
        let mut area = ScrollArea::new(rect.height()).inset(0.0).spacing(0.0);
        if let Some((top, bottom)) = reveal.take() {
            area = area.reveal(top, bottom);
        }
        area.show(ui, |ui| {
            let top = ui.available().min.y;
            body(ui);
            let memory = &ui.ctx().memory;
            let focused = memory.focused_widget.filter(|&id| Some(id) != had_focus);
            let place = focused.and_then(|id| memory.get(id)).map(|w| w.last_rect);
            // Not what is on the other side.
            let place = place.filter(|at| at.min.x >= rect.min.x && at.max.x <= rect.max.x);
            *reveal = place.map(|at| (at.min.y - top, at.max.y - top));
        });
    });
}

fn section(ui: &mut Ui, text: &str) {
    let style = ui.style();
    let color = style.palette.text;
    let rect = ui.allocate(Vec2::new(ui.available().width(), TITLE_H));
    let at = rect.min + Vec2::new(0.0, 2.0);
    let medium = FontFamily::Medium;
    ui.painter()
        .text_family(at, text, SECTION, color, None, medium);
}

fn image(ui: &mut Ui, rect: Rect, texture: TextureId, tint: Color) {
    image_cut(ui, rect, texture, tint, 0.0);
}

/// Without `cut` of its width at each side.
fn image_cut(ui: &mut Ui, rect: Rect, texture: TextureId, tint: Color, cut: f32) {
    ui.ctx_mut().paint.push(PaintCmd::Image {
        rect,
        uv_min: Pos2::new(cut, 0.0),
        uv_max: Pos2::new(1.0 - cut, 1.0),
        tint,
        texture,
    });
}

fn scene_name(scene: &RecentScene) -> &str {
    if !scene.name.is_empty() {
        return &scene.name;
    }
    let file = file_name(&scene.path);
    file.strip_suffix(".scene").unwrap_or(file)
}

/// How long ago something was, for a list.
pub fn ago(seconds: u64) -> String {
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
        remember_scene(&mut recent, "scenes/demo.scene", "Demo");
        remember_scene(&mut recent, "scenes/no_such.scene", "");
        remember_scene(&mut recent, r"scenes\demo.scene", "Demo");
        assert_eq!(recent.len(), 2);
        let none = ("", "");
        let screen = StartScreen::new(&mut recent, none, exists);
        assert_eq!(recent.len(), 1);
        assert_eq!(screen.recent, recent);
        // The one that is open comes first, and is no recent one by that alone.
        let open = ("scenes/main.scene", "Main");
        let shown = StartScreen::new(&mut recent, open, exists);
        let paths: Vec<_> = shown.recent.iter().map(|it| it.path.as_str()).collect();
        assert_eq!(paths, ["scenes/main.scene", "scenes/demo.scene"]);
        assert!(shown.is_first_open && !screen.is_first_open);
        assert_eq!(recent.len(), 1);
        assert_eq!(screen.samples.len(), SAMPLES.len());
        let without_graphs =
            StartScreen::new(&mut Vec::new(), none, |path| path.ends_with(".scene"));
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
