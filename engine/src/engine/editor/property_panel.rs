//! The frame that every panel with properties has: a header with the picture of what it shows,
//! bars over its full width that open and close, and the rows below them. The Inspector and
//! the details of a document are made of these, so their labels and fields are in one line.

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{context_menu_opens, show_tooltip_for, Button, ScrollArea};

use super::hierarchy_crusty::CHANGED_DOT;
use super::icons::{own_colors, paint_icon};
use super::pick_list::{found_text, line_text};
use super::row_layout::{label_width, END_W, FIELD_H, MARGIN};

const TILE: f32 = 40.0;
/// Of a bar, and of a line that says something about the whole panel.
pub(super) const BAR_H: f32 = 26.0;
/// How far right the rows of a section begin, below its picture.
pub(super) const BODY_X: f32 = 24.0;
/// Where the mark is that opens and closes one.
pub(super) const CHEVRON_X: f32 = 13.0;
/// Between two rows: with a field that is one each 28 px.
const ROW_GAP: f32 = 4.0;

/// The picture of what the panel shows, on a tile in the colour of its type.
#[derive(Clone, Copy)]
pub(super) struct Tile {
    pub icon: Option<TextureId>,
    pub color: Color,
}

/// Where the header of a panel is, for what it says about its thing.
pub(super) struct Header {
    /// For the name, beside the tile.
    pub line: Rect,
    /// For small text below that.
    pub small: Rect,
}

/// The tile of the header, for a thing that has a kind. What it says is up to the caller: see
/// [`Header::say`].
pub(super) fn header(ui: &mut Ui, tile: impl Into<Option<Tile>>) -> Header {
    let style = ui.style();
    let palette = style.palette;
    let room = ui.available();
    let at = Pos2::new(room.min.x + MARGIN, ui.cursor().y + 4.0);
    ui.allocate(Vec2::new(room.width(), TILE + 10.0));
    let rect = Rect::from_min_size(at, Vec2::splat(TILE));
    let tile = tile.into();
    if let Some(tile) = tile {
        let (ground, edge) = (
            palette.panel.lerp(tile.color, 0.22),
            palette.panel.lerp(tile.color, 0.45),
        );
        let rounding = style.rounding.widget;
        ui.painter().rect_filled(rect, rounding, ground);
        ui.painter()
            .rect_stroke(rect, rounding, style.metrics.border, edge);
        if let Some(icon) = tile.icon {
            paint_icon(ui, icon, rect.center(), 24.0, own_colors(false));
        }
    }
    let left = match tile {
        Some(_) => rect.max.x + 8.0,
        None => rect.min.x,
    };
    let right = (room.max.x - MARGIN).max(left);
    let small = rect.max.y - style.fonts.small - 3.0;
    Header {
        line: Rect::from_min_max(
            Pos2::new(left, rect.min.y),
            Pos2::new(right, rect.min.y + FIELD_H),
        ),
        small: Rect::from_min_max(Pos2::new(left, small), Pos2::new(right, rect.max.y)),
    }
}

impl Header {
    /// The name, and below it what kind of thing it is.
    pub fn say(&self, ui: &mut Ui, name: &str, kind: &str) {
        let color = ui.style().palette.text;
        line_text(
            ui,
            self.line.min.x,
            self.line,
            self.line.width(),
            name,
            color,
        );
        self.say_small(ui, kind);
    }

    pub fn say_small(&self, ui: &mut Ui, text: &str) {
        let style = ui.style();
        let (font, color) = (style.fonts.small, style.palette.text_secondary);
        let mut painter = ui.painter();
        let text = painter.elide(text, font, self.small.width(), crusty_gui::text::Elide::End);
        painter.text(self.small.min, &text, font, color, None);
    }
}

/// All bars and rows of the panel. The scroll bar has its room always, so that nothing moves
/// when a section opens. `reveal`: what is to come into sight, from the top of it.
pub(super) fn rows_area(ui: &mut Ui, reveal: Option<(f32, f32)>, body: impl FnOnce(&mut Ui)) {
    let area = ScrollArea::new(ui.available_size().y).auto_shrink(false);
    let area = area.keep_gutter().inset(0.0).spacing(ROW_GAP);
    let area = match reveal {
        Some((top, bottom)) => area.reveal(top, bottom),
        None => area,
    };
    area.show(ui, |ui| {
        body(ui);
        // The edge of the panel does not touch the last row.
        ui.add_space(8.0);
    });
}

/// Where the fields begin and end in a panel from `left` to `right`. For the one panel that
/// draws its rows itself, the Details of a graph.
pub(super) fn field_edges(left: f32, right: f32) -> (f32, f32) {
    let (start, end) = (left + BODY_X, right - ScrollArea::GUTTER);
    (start + label_width(end - start), end - END_W)
}

/// What belongs to no section, as a warning about all of it: where the rows are.
pub(super) fn beside_bars<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.add_space(BODY_X);
        ui.vertical(body)
    })
}

/// The bar of a section, over the full width of the panel. A click opens and closes it.
pub(super) struct Bar<'a> {
    pub icon: Option<TextureId>,
    pub title: &'a str,
    /// What scripts call it, and what is in it: `Transform/Position/x`.
    pub name: &'a str,
    /// Keeps whether it is open. Without one all bars with this title are one.
    pub id: Option<Id>,
    /// Until somebody clicks it.
    pub is_open: bool,
    /// With the dot of something that is not as in the prefab.
    pub is_changed: bool,
    /// What a search is for, to be marked in the title.
    pub mark: &'a str,
    /// Behind the title, quieter: the state that it is in.
    pub state: Option<&'a str>,
    /// Why its values cannot be changed while the game runs: it says at the right that this is
    /// so, and the tooltip says why.
    pub fixed: Option<&'a str>,
    /// A button for its menu, with this picture. See [`Section::opens_menu`].
    pub more: Option<Option<TextureId>>,
    /// A button before that one, which only the bar with the pointer or the keyboard shows.
    pub action: Option<BarAction<'a>>,
}

#[derive(Clone, Copy)]
pub(super) struct BarAction<'a> {
    pub label: &'a str,
    /// Where the bar has no room for that beside its title.
    pub short: &'a str,
    pub tip: &'a str,
}

/// A bar and its rows, for one that has no menu.
pub(super) fn section(ui: &mut Ui, bar: Bar<'_>, body: impl FnOnce(&mut Ui)) {
    bar.show(ui).body(ui, body);
}

/// What came of a [`Bar`].
pub(super) struct Section<'a> {
    name: &'a str,
    pub is_open: bool,
    row: Rect,
    /// Below the button of its menu, when that was clicked.
    clicked: Option<Pos2>,
    /// The button of its [`BarAction`] was clicked.
    pub is_acted: bool,
}

impl<'a> Bar<'a> {
    pub fn new(icon: Option<TextureId>, title: &'a str) -> Self {
        Self {
            icon,
            title,
            name: title,
            id: None,
            is_open: true,
            is_changed: false,
            mark: "",
            state: None,
            fixed: None,
            more: None,
            action: None,
        }
    }

    pub fn show(self, ui: &mut Ui) -> Section<'a> {
        let style = ui.style();
        let palette = style.palette;
        let room = ui.available();
        let (left, right) = (room.min.x, room.max.x);
        let row = ui.allocate(Vec2::new(room.width(), BAR_H));
        let id = Id::new("inspector_section").with(self.title);
        let id = self.id.unwrap_or(id);
        // The button of the menu is where the arrows of the rows are, and no part of what
        // opens and closes the section.
        let menu = Rect::from_min_size(
            Pos2::new(right - END_W + 4.0, row.min.y + 3.0),
            Vec2::splat(FIELD_H - 4.0),
        );
        let end = match self.more {
            Some(_) => menu.min.x - 2.0,
            None => right - MARGIN,
        };
        let act = self
            .action
            .map(|it| ActionButton::of(ui, it, id, self.title, row, end));
        // It has the room of the title only while it is shown.
        let end = match &act {
            Some(act) if act.is_shown => act.rect.min.x - 6.0,
            _ => end,
        };
        let is_acted_on = act.as_ref().is_some_and(|act| act.is_shown);
        let fixed = self.fixed.filter(|_| !is_acted_on);
        let fixed = fixed.map(|why| (why, fixed_text(ui, self.title, row, end)));
        let fold = Rect::from_min_max(row.min, Pos2::new(end, row.max.y));
        // Before `interact`, which itself creates the memory entry.
        let is_new = ui.ctx().memory.get(id).is_none();
        ui.name_next(self.name);
        let response = ui.interact(id, fold);
        let memory = ui.ctx_mut().memory.get_or_default(id);
        if is_new {
            memory.bool_state = self.is_open;
        }
        memory.seen_this_frame = true;
        memory.last_rect = row;
        memory.bool_state ^= response.clicked;
        let is_open = memory.bool_state;
        if let Some(node) = ui.record(id, WidgetKind::Header, self.title, row) {
            node.checked = Some(is_open);
        }

        let ground = match response.hovered {
            true => palette.hover,
            false => palette.header,
        };
        // To the edge of the panel, below the scroll bar: all bars end at one edge.
        let edge = ui.clip_rect().max.x.max(right);
        let ground_of = Rect::from_min_max(row.min, Pos2::new(edge, row.max.y));
        ui.painter().rect_filled(ground_of, 0.0, ground);
        for y in [row.min.y, row.max.y] {
            let (from, to) = (Pos2::new(left, y), Pos2::new(edge, y));
            ui.painter().line_segment(from, to, 1.0, palette.stroke);
        }
        let center = Pos2::new(left + CHEVRON_X, row.center().y);
        chevron(ui, center, is_open, response.hovered);

        let mut x = left + BODY_X;
        if let Some(icon) = self.icon {
            let center = Pos2::new(x + 8.0, row.center().y);
            paint_icon(ui, icon, center, 16.0, own_colors(false));
            x += 22.0;
        }
        let dot = if self.is_changed {
            CHANGED_DOT + 8.0
        } else {
            0.0
        };
        let end = match &fixed {
            Some((_, (_, width))) => end - width - 8.0,
            None => end,
        };
        let room = end - dot - x;
        found_text(ui, x, row, room, self.title, self.mark, palette.text);
        if let Some(state) = self.state {
            let font = style.fonts.body;
            let x = x + ui.painter().measure_text(self.title, font, None).x + 8.0;
            line_text(ui, x, row, end - x, state, palette.text_secondary);
            let id = ui.alloc_id(("state", self.title));
            ui.named(self.name, |ui| {
                ui.name_next("state");
                ui.record(id, WidgetKind::Label, state, row);
            });
        }
        if self.is_changed {
            // Beside the button of the menu, above the arrows.
            let at = Pos2::new(end - CHANGED_DOT, row.center().y);
            let color = palette.accent_active;
            ui.painter().circle_filled(at, CHANGED_DOT * 0.5, color);
        }
        if let Some((why, (text, width))) = fixed {
            let at = Pos2::new(end + 8.0, row.min.y);
            let room = Rect::from_min_size(at, Vec2::new(width, BAR_H));
            line_text(ui, at.x, row, width, text, palette.text_secondary);
            let id = ui.alloc_id(("fixed", self.title));
            ui.named(self.name, |ui| {
                ui.name_next("fixed");
                ui.record(id, WidgetKind::Label, text, room);
            });
            if ui.contains_pointer(room) {
                show_tooltip_for(ui, room, &format!("{}\n{why}", FIXED[0]));
            }
        }
        let clicked = self.more.is_some_and(|icon| {
            let button = Button::new("").icon(icon).ghost();
            // The keys stay where they are: Ctrl+Z must still undo.
            let button = button.tooltip("Component Menu").takes_focus(false);
            ui.named(self.name, |ui| {
                ui.name_next("menu");
                button.at(menu).show(ui).clicked
            })
        });
        let is_acted = act.is_some_and(|act| ui.named(self.name, |ui| act.show(ui)));
        let below = Pos2::new(menu.min.x, menu.max.y);
        Section {
            name: self.name,
            is_open,
            row,
            clicked: clicked.then_some(below),
            is_acted,
        }
    }
}

/// What a bar says of values that cannot be changed while the game runs.
const FIXED: [&str; 2] = ["Read only while playing", "Read only"];

/// The one of them that has room beside the title in the bar at `row`, and its width.
fn fixed_text(ui: &mut Ui, title: &str, row: Rect, end: f32) -> (&'static str, f32) {
    let font = ui.style().fonts.body;
    let mut painter = ui.painter();
    let mut width = |text: &str| painter.measure_text(text, font, None).x.ceil();
    let room = end - (row.min.x + BODY_X + 22.0 + width(title) + 16.0 + CHANGED_DOT);
    let [long, short] = FIXED.map(|text| (text, width(text)));
    if long.1 <= room {
        long
    } else {
        short
    }
}

/// The button of a [`BarAction`]. It is always there for Tab, and painted only at times.
struct ActionButton {
    id: Id,
    button: Button,
    rect: Rect,
    is_shown: bool,
}

impl ActionButton {
    /// Before `end`, in the bar at `row` whose title is this one.
    fn of(ui: &mut Ui, it: BarAction<'_>, bar: Id, title: &str, row: Rect, end: f32) -> Self {
        const HEIGHT: f32 = 20.0;
        let font = ui.style().fonts.body;
        let title = ui.painter().measure_text(title, font, None).x;
        // Behind the picture and the title.
        let start = row.min.x + BODY_X + 22.0 + title + 8.0;
        let mut button = Button::new(it.label);
        let mut width = button.desired_size(ui).x;
        if start + width > end {
            button = Button::new(it.short);
            width = button.desired_size(ui).x;
        }
        let at = Pos2::new(end - width, row.center().y - HEIGHT * 0.5);
        let id = bar.with("action");
        let has_keys = ui.ctx().memory.data_get(id).copied().unwrap_or(false);
        Self {
            id,
            // A click leaves the keys where they are: the game can have them.
            button: button.tooltip(it.tip).takes_focus(false).tab_stop(),
            rect: Rect::from_min_size(at, Vec2::new(width, HEIGHT)),
            is_shown: has_keys || ui.contains_pointer(row),
        }
    }

    fn show(self, ui: &mut Ui) -> bool {
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        if !self.is_shown {
            let nothing = Rect::from_min_size(self.rect.min, Vec2::ZERO);
            ui.ctx_mut().paint.push(PaintCmd::PushClip(nothing));
        }
        let across = Direction::LeftToRight;
        let (response, _) = ui.run_at(self.rect, across, self.id, options, |ui| {
            ui.name_next("action");
            self.button.at(self.rect).show(ui)
        });
        if !self.is_shown {
            ui.ctx_mut().paint.push(PaintCmd::PopClip);
        }
        let memory = &mut ui.ctx_mut().memory;
        let has_keys = memory.focused_widget == Some(response.id);
        memory.data_insert(self.id, has_keys);
        response.clicked
    }
}

impl Section<'_> {
    /// Where its menu opens now: its button and a right-click do that.
    pub fn opens_menu(&self, ui: &mut Ui) -> Option<Pos2> {
        context_menu_opens(ui, self.row).or(self.clicked)
    }

    /// Its rows, if it is open.
    pub fn body(self, ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
        // Folding one section must not change the ids of all that comes after it.
        let id = ui.alloc_id(("section", self.name));
        if !self.is_open {
            // The next bar begins where this one ends: one line, and not two with a gap.
            ui.set_cursor(Pos2::new(ui.cursor().x, self.row.max.y));
            return;
        }
        let room = ui.available_size();
        let place = Rect::from_min_size(
            ui.cursor() + Vec2::new(BODY_X, 0.0),
            Vec2::new((room.x - BODY_X).max(1.0), room.y),
        );
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: ROW_GAP,
        };
        let (_, used) = ui.named(self.name, |ui| {
            ui.run_at(place, Direction::TopDown, id, options, body)
        });
        ui.allocate(Vec2::new(BODY_X + used.width(), used.height()));
        ui.add_space(2.0);
    }
}

/// What a click opens (▶) or closes (▼), drawn like in the hierarchy.
pub(super) fn chevron(ui: &mut Ui, center: Pos2, open: bool, hovered: bool) {
    let palette = ui.style().palette;
    let color = match hovered {
        true => palette.accent_active,
        false => palette.text_secondary,
    };
    let s = 3.5;
    let points = match open {
        true => [(-s, -s * 0.45), (0.0, s * 0.55), (s, -s * 0.45)],
        false => [(-s * 0.45, -s), (s * 0.55, 0.0), (-s * 0.45, s)],
    };
    let [a, m, b] = points.map(|(x, y)| Pos2::new(center.x + x, center.y + y));
    ui.painter().line_segment(a, m, 1.5, color);
    ui.painter().line_segment(m, b, 1.5, color);
}
