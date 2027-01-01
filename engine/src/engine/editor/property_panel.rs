//! The frame that every panel with properties has: a header with the picture of what it shows,
//! bars over its full width that open and close, and the rows below them. The Inspector and
//! the details of a document are made of these, so their labels and fields are in one line.

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{context_menu_opens, group_digits, Button, ScrollArea};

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

impl Tile {
    /// What is behind the picture of a tile in `color`, in a panel with the ground `panel`.
    pub fn ground(panel: Color, color: Color) -> Color {
        panel.lerp(color, 0.22)
    }

    /// On `rect`, with a picture of `icon` px. A row of a list that has its own picture draws
    /// it with this too: it is the one of the header, smaller.
    pub fn paint(self, ui: &mut Ui, rect: Rect, icon: f32) {
        let style = ui.style();
        let panel = style.palette.panel;
        let (ground, edge) = (
            Self::ground(panel, self.color),
            panel.lerp(self.color, 0.45),
        );
        let rounding = style.rounding.widget;
        ui.painter().rect_filled(rect, rounding, ground);
        ui.painter()
            .rect_stroke(rect, rounding, style.metrics.border, edge);
        if let Some(texture) = self.icon {
            paint_icon(ui, texture, rect.center(), icon, own_colors(false));
        }
    }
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
    let room = ui.available();
    let at = Pos2::new(room.min.x + MARGIN, ui.cursor().y + 4.0);
    ui.allocate(Vec2::new(room.width(), TILE + 10.0));
    let rect = Rect::from_min_size(at, Vec2::splat(TILE));
    let tile = tile.into();
    if let Some(tile) = tile {
        tile.paint(ui, rect, 24.0);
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
    /// With the gray dot of something that is not as in the prefab.
    pub is_changed: bool,
    /// What a search is for, to be marked in the title.
    pub mark: &'a str,
    /// Behind the title, quieter: the state that it is in.
    pub state: Option<&'a str>,
    /// There while it is closed: how much is in it.
    pub count: Option<usize>,
    /// What it says behind the title while it is closed.
    pub summary: Option<&'a dyn Fn() -> String>,
    /// Quiet words at its end while it is open, which do something with all of its rows:
    /// `Show fewer`. Scripts call it `more`. See [`Section::is_asked`].
    pub button: Option<&'a str>,
    /// A button for its menu, with this picture. See [`Section::opens_menu`].
    pub more: Option<Option<TextureId>>,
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
    /// Its [`button`](Bar::button) was clicked.
    pub is_asked: bool,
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
            count: None,
            summary: None,
            button: None,
            more: None,
        }
    }

    fn id_of(title: &str) -> Id {
        Id::new("inspector_section").with(title)
    }

    /// Opens the one with this title, as a click on its bar would.
    pub fn open(ui: &mut Ui, title: &str) {
        let memory = &mut ui.ctx_mut().memory;
        memory.get_or_default(Self::id_of(title)).bool_state = true;
    }

    pub fn show(self, ui: &mut Ui) -> Section<'a> {
        let style = ui.style();
        let palette = style.palette;
        let room = ui.available();
        let (left, right) = (room.min.x, room.max.x);
        let row = ui.allocate(Vec2::new(room.width(), BAR_H));
        let id = self.id.unwrap_or(Self::id_of(self.title));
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
        // Before `interact`, which itself creates the memory entry.
        let known = ui.ctx().memory.get(id).map(|it| it.bool_state);
        let is_new = known.is_none();
        let button = self.button.filter(|_| known.unwrap_or(self.is_open));
        let button = button.map(|label| Button::new(label).ghost().takes_focus(false));
        // It ends where the fields do.
        let button = button.map(|button| {
            let size = Vec2::new(button.desired_size(ui).x.ceil(), BAR_H - 4.0);
            let at = Pos2::new(right - END_W - size.x, row.min.y + 2.0);
            (button, Rect::from_min_size(at, size))
        });
        let end = button
            .as_ref()
            .map_or(end, |(_, at)| end.min(at.min.x - 2.0));
        let fold = Rect::from_min_max(row.min, Pos2::new(end, row.max.y));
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
        let room = end - dot - x;
        found_text(ui, x, row, room, self.title, self.mark, palette.text);
        let count = self.count.filter(|count| *count > 0 && !is_open);
        let count = count.map(|count| group_digits(count as u64));
        let summary = self.summary.filter(|_| !is_open).map(|say| say());
        let summary = summary.or(count).filter(|it| !it.is_empty());
        if let Some(state) = self.state.or(summary.as_deref()) {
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
            ui.painter()
                .circle_filled(at, CHANGED_DOT * 0.5, palette.text_secondary);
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
        let is_asked = button.is_some_and(|(button, at)| {
            ui.named(self.name, |ui| {
                ui.name_next("more");
                button.at(at).show(ui).clicked
            })
        });
        let below = Pos2::new(menu.min.x, menu.max.y);
        Section {
            name: self.name,
            is_open,
            row,
            clicked: clicked.then_some(below),
            is_asked,
        }
    }
}

impl Section<'_> {
    /// Where its menu opens now: its button and a right-click do that.
    pub fn opens_menu(&self, ui: &mut Ui) -> Option<Pos2> {
        context_menu_opens(ui, self.row).or(self.clicked)
    }

    /// Its rows, if it is open.
    pub fn body(self, ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
        self.body_from(ui, BODY_X, ROW_GAP, body);
    }

    /// The rows of a list, which are as wide as the panel: the selection goes from edge to edge.
    pub fn list(self, ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
        self.body_from(ui, 0.0, 0.0, body);
    }

    fn body_from(self, ui: &mut Ui, left: f32, spacing: f32, body: impl FnOnce(&mut Ui)) {
        // Folding one section must not change the ids of all that comes after it.
        let id = ui.alloc_id(("section", self.name));
        if !self.is_open {
            // The next bar begins where this one ends: one line, and not two with a gap.
            ui.set_cursor(Pos2::new(ui.cursor().x, self.row.max.y));
            return;
        }
        let room = ui.available_size();
        let place = Rect::from_min_size(
            ui.cursor() + Vec2::new(left, 0.0),
            Vec2::new((room.x - left).max(1.0), room.y),
        );
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing,
        };
        let (_, used) = ui.named(self.name, |ui| {
            ui.run_at(place, Direction::TopDown, id, options, body)
        });
        ui.allocate(Vec2::new(left + used.width(), used.height()));
        ui.add_space(2.0);
    }
}

/// What a click opens (▶) or closes (▼), drawn like in the hierarchy.
pub(super) fn chevron(ui: &mut Ui, center: Pos2, open: bool, hovered: bool) {
    let palette = ui.style().palette;
    let color = match hovered {
        true => palette.text,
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
