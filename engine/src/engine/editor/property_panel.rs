//! The frame that every panel with properties has: a header with the picture of what it shows,
//! bars over its full width that open and close, and the rows below them. The Inspector and
//! the details of a document are made of these, so their labels and fields are in one line.

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{context_menu_opens, group_digits, Button, ScrollArea};

use super::hierarchy_crusty::CHANGED_DOT;
use super::icons::{own_colors, paint_icon};
use super::pick_list::{found_text, line_text};
use super::row_layout::{label_width, END_W, FIELD_H, MARGIN};

const TILE: f32 = 40.0;
/// Of a bar, and of a line that says something about the whole panel.
pub(super) const BAR_H: f32 = 26.0;
/// Of a button that is not as high as a field: in a bar, and in the list of what an instance
/// changes.
pub(super) const SMALL_H: f32 = 22.0;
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
        let start = ui.ctx().paint.len();
        body(ui);
        // The edge of the panel does not touch the last row.
        ui.add_space(8.0);
        let view = ui.clip_rect();
        let drawn = &ui.ctx().paint[start..];
        if let Some(top) = sliver_top(drawn, view.max.y) {
            let rest = Rect::from_min_max(Pos2::new(view.min.x, top), view.max);
            let ground = ui.style().palette.panel;
            ui.painter().rect_filled(rest, 0.0, ground);
        }
    });
}

/// Where a row begins of which the panel, that ends at `bottom`, shows no more than an edge: that
/// looks like a fault, and says nothing.
fn sliver_top(drawn: &[PaintCmd], bottom: f32) -> Option<f32> {
    /// Less than this cuts the text of a row, so that nobody can read it.
    const LEAST: f32 = 17.0;
    /// Higher ones are the ground of several rows.
    const ROW: f32 = 60.0;
    let shapes = drawn.iter().filter_map(|it| match it {
        PaintCmd::Rect { rect, .. }
        | PaintCmd::Image { rect, .. }
        | PaintCmd::Glyph { rect, .. } => Some(*rect),
        PaintCmd::Rrect(shape) => Some(shape.rect),
        PaintCmd::Line { from, to, .. } if from.y == to.y => Some(Rect::from_min_max(*from, *to)),
        _ => None,
    });
    let shapes = shapes.filter(|it| it.height() < ROW && it.min.y < bottom);
    let tops = shapes.clone().map(|it| it.min.y);
    let top = tops
        .filter(|top| *top > bottom - LEAST)
        .fold(bottom, f32::min);
    // What ends before the edge is whole.
    let goes_on = shapes
        .clone()
        .any(|it| it.min.y >= top && it.max.y > bottom);
    // Part of a row that began further up.
    let mut all = shapes;
    let is_cut = all.any(|it| it.min.y < top && it.max.y > top + 1.0);
    (top < bottom && goes_on && !is_cut).then_some(top)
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
    /// A small button at its end while it is open, which does something with all of its rows:
    /// `Show fewer`. Scripts call it `more`. See [`Section::is_asked`].
    pub button: Option<&'a str>,
    /// While it is open and one of its rows is in sight, it is at the top of the panel: what comes
    /// after its rows pushes it out. Its rows are [`whole_row`]s.
    pub stays: bool,
    /// A button for its menu, with this picture. See [`Section::opens_menu`].
    pub more: Option<Option<TextureId>>,
    /// What the tooltip of that button says.
    pub more_tip: &'a str,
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
    /// The place where it is drawn, for one that [`stays`](Bar::stays).
    drawn: Rect,
    /// Where such a one keeps how high its rows are.
    height: Option<Id>,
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
            stays: false,
            more: None,
            more_tip: "Component Menu",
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
        let place = ui.allocate(Vec2::new(room.width(), BAR_H));
        let id = self.id.unwrap_or(Self::id_of(self.title));
        // Before `interact`, which itself creates the memory entry.
        let known = ui.ctx().memory.get(id).map(|it| it.bool_state);
        let is_new = known.is_none();
        let height = self.stays.then(|| id.with("height"));
        let down = match height.filter(|_| known.unwrap_or(self.is_open)) {
            Some(height) => {
                // Of the frame before. Not known yet: its rows were not there.
                let rows = ui.ctx_mut().memory.data_get_mut::<f32>(height);
                let rows = rows.map_or(0.0, |it| *it);
                (ui.clip_rect().min.y - place.min.y).clamp(0.0, rows)
            }
            None => 0.0,
        };
        let row = place.translate(Vec2::new(0.0, down));
        // The button of the menu is where the arrows of the rows are, and no part of what
        // opens and closes the section.
        let menu = Rect::from_min_size(
            Pos2::new(right - END_W, row.min.y + (BAR_H - END_W) * 0.5),
            Vec2::splat(END_W),
        );
        let end = match self.more {
            Some(_) => menu.min.x - 2.0,
            None => right - MARGIN,
        };
        let button = self.button.filter(|_| known.unwrap_or(self.is_open));
        let button = button.map(|label| Button::new(label).takes_focus(false));
        // It ends where the fields do.
        let button = button.map(|button| {
            let size = Vec2::new(button.desired_size(ui).x.ceil(), SMALL_H);
            let at = Pos2::new(right - END_W - size.x, row.min.y + (BAR_H - SMALL_H) * 0.5);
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
            let button = button.tooltip(self.more_tip).takes_focus(false);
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
            row: place,
            drawn: row,
            height,
            clicked: clicked.then_some(below),
            is_asked,
        }
    }
}

impl Section<'_> {
    /// Where it is, if it stays at the top and its own place is above that.
    fn stuck(&self) -> Option<Rect> {
        (self.is_open && self.drawn != self.row).then_some(self.drawn)
    }

    /// Brings its own place into sight.
    pub fn show_all(&self, ui: &mut Ui) {
        ui.scroll_to(self.row);
    }

    /// Where its menu opens now: its button and a right-click do that.
    pub fn opens_menu(&self, ui: &mut Ui) -> Option<Pos2> {
        context_menu_opens(ui, self.drawn).or(self.clicked)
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
        let (stuck, top) = (self.stuck(), ui.cursor().y);
        let (_, used) = below(ui, stuck, |ui| {
            ui.named(self.name, |ui| {
                ui.run_at(place, Direction::TopDown, id, options, body)
            })
        });
        ui.allocate(Vec2::new(left + used.width(), used.height()));
        ui.add_space(2.0);
        if let Some(id) = self.height {
            let rows = ui.cursor().y - top;
            ui.ctx_mut().memory.data_insert(id, rows);
        }
    }
}

/// Draws `rest` below a bar that stays at the top: nothing of it is over the bar `stuck`, or under it
/// for the pointer.
fn below<R>(ui: &mut Ui, stuck: Option<Rect>, rest: impl FnOnce(&mut Ui) -> R) -> R {
    let Some(bar) = stuck else {
        return rest(ui);
    };
    let view = ui.clip_rect();
    let top = Pos2::new(view.min.x, bar.max.y.max(view.min.y).min(view.max.y));
    clipped(ui, Rect::from_min_max(top, view.max), rest)
}

fn clipped<R>(ui: &mut Ui, clip: Rect, body: impl FnOnce(&mut Ui) -> R) -> R {
    let view = ui.clip_rect();
    ui.set_clip(clip);
    ui.ctx_mut().paint.push(PaintCmd::PushClip(clip));
    let result = body(ui);
    ui.set_clip(view);
    ui.ctx_mut().paint.push(PaintCmd::PopClip);
    result
}

/// A row below a bar that [`stays`](Bar::stays). One that begins under the bar is not there, and only
/// has its room: half a label says nothing, and numbers without theirs look like those of the bar.
pub(super) fn whole_row<R>(ui: &mut Ui, row: impl FnOnce(&mut Ui) -> R) -> R {
    let view = ui.clip_rect();
    match ui.cursor().y < view.min.y {
        true => clipped(ui, Rect::from_min_max(view.max, view.max), row),
        false => row(ui),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rendering::GpuContext;
    use crusty_gui::context::Context;
    use crusty_gui::input::{Event, Modifiers, RawInput};
    use crusty_gui::text::TextRenderer;

    #[test]
    fn only_the_edge_of_a_row_is_no_part_of_the_panel() {
        let field = |top: f32, high: f32| PaintCmd::Rect {
            rect: Rect::from_min_size(Pos2::new(0.0, top), Vec2::new(100.0, high)),
            color: Color::WHITE,
        };
        let bottom = 100.0;
        let above = field(64.0, 24.0);
        assert_eq!(sliver_top(std::slice::from_ref(&above), bottom), None);
        let rows = [above.clone(), field(96.0, 24.0)];
        assert_eq!(sliver_top(&rows, bottom), Some(96.0));
        // The line under the last bar is no row.
        assert_eq!(
            sliver_top(&[field(64.0, 24.0), field(95.0, 1.0)], bottom),
            None
        );
        // With its text in sight a row says that there is more.
        assert_eq!(sliver_top(&[above, field(82.0, 24.0)], bottom), None);
        // What is in a row that began further up.
        let inner = [field(80.0, 44.0), field(95.0, 8.0)];
        assert_eq!(sliver_top(&inner, bottom), None);
    }

    /// It is at the top while one of its rows is in sight, and no row is half under it. Then the
    /// bar that comes next takes its place.
    #[test]
    fn a_bar_that_stays_is_pushed_out_by_the_next() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let (mut ctx, mut text) = (
            Context::new(),
            TextRenderer::new(gpu.device.clone(), [512, 512]),
        );
        ctx.record_ui_tree(true);
        let screen_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 200.0));
        let mut drawn = Vec::new();
        let (mut stood, mut pushed) = (false, false);
        for i in 0..60 {
            let mut events = vec![Event::PointerMoved(Pos2::new(100.0, 100.0))];
            if i > 2 {
                events.push(Event::Scroll(Vec2::new(0.0, -0.3)));
            }
            ctx.begin_frame(RawInput {
                screen_rect,
                pixels_per_point: 1.0,
                time: f64::from(i) / 60.0,
                predicted_dt: 1.0 / 60.0,
                modifiers: Modifiers::empty(),
                events,
            });
            drawn.clear();
            ctx.run_root(&mut text, screen_rect, |ui| {
                rows_area(ui, None, |ui| {
                    let bar = Bar {
                        stays: true,
                        ..Bar::new(None, "Live")
                    };
                    section(ui, bar, |ui| {
                        for _ in 0..5 {
                            let top = ui.cursor().y;
                            whole_row(ui, |ui| {
                                ui.allocate(Vec2::new(100.0, FIELD_H));
                                drawn.push((top, ui.clip_rect()));
                            });
                        }
                    });
                    section(ui, Bar::new(None, "Next"), |ui| {
                        ui.allocate(Vec2::new(100.0, 400.0));
                    });
                });
            });
            ctx.end_frame();
            let tree = ctx.ui_tree().expect("recorded");
            let of = |name: &str| tree.find(name).expect("a bar");
            let (live_seen, next_seen) = (of("Live").visible(), of("Next").visible());
            let (live, next) = (of("Live").rect, of("Next").rect);
            assert!(live.max.y <= next.min.y + 0.1, "{live:?} {next:?}");
            for (top, clip) in &drawn {
                let is_there = clip.height() > 0.0;
                assert!(!is_there || *top >= live.max.y - 0.1, "{top} {live:?}");
            }
            stood |= live.height() == BAR_H && drawn[0].0 < live.min.y;
            pushed |= !live_seen && next_seen;
        }
        assert!(stood && pushed);
    }
}
