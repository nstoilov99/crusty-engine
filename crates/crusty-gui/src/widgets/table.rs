use crate::context::{Direction, Ui, UiOptions};
use crate::id::Id;
use crate::input::Modifiers;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::PaintCmd;
use crate::widgets::scroll_area::{ScrollArea, scrollbar};

/// Sort direction reported for a sortable column.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SortDir {
    Ascending,
    Descending,
}

/// Specification for a single [`Table`] column.
pub struct Column {
    header: String,
    width: f32,
    min_width: f32,
    resizable: bool,
    sortable: bool,
    numeric: bool,
    indent: f32,
    help: String,
    fill: bool,
}

impl Column {
    /// A column with the given header and initial width (pixels).
    pub fn new(header: impl Into<String>, width: f32) -> Self {
        Self {
            header: header.into(),
            width,
            min_width: 24.0,
            resizable: false,
            sortable: false,
            numeric: false,
            indent: 0.0,
            help: String::new(),
            fill: false,
        }
    }

    /// Allow the user to drag this column's right border to resize it.
    pub fn resizable(mut self, v: bool) -> Self {
        self.resizable = v;
        self
    }

    /// Allow clicking this column's header to sort by it.
    pub fn sortable(mut self, v: bool) -> Self {
        self.sortable = v;
        self
    }

    /// Align the heading to the right edge of a number column.
    pub fn numeric(mut self, numeric: bool) -> Self {
        self.numeric = numeric;
        self
    }

    /// The heading begins this far into the column: over the text of cells that have a
    /// picture before it.
    pub fn indent(mut self, indent: f32) -> Self {
        self.indent = indent;
        self
    }

    /// A description for the header, in addition to the sort hint.
    pub fn help(mut self, text: impl Into<String>) -> Self {
        self.help = text.into();
        self
    }

    /// Take any space left over in the viewport, without saving that extra
    /// width as a user resize.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Smallest width the column can be dragged to.
    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }
}

/// Persistent table state kept in the typed [`Memory`](crate::context::Memory)
/// store: live column widths (so resizes survive frames), the active sort,
/// and how far it is scrolled.
#[derive(Clone, Debug, Default)]
struct TableState {
    resized: Vec<Option<f32>>,
    sort: Sort,
    offset: Vec2,
}

/// The column, and in which direction.
type Sort = Option<(usize, SortDir)>;

/// A column-based data table with optionally resizable / sortable columns
/// and a vertically virtualized body — only rows intersecting the viewport
/// are built each frame, so very long tables (the profiler) stay cheap.
/// With a [`max_width`](Self::max_width) wider columns scroll sideways, and
/// the first one stays.
///
/// A click on a sortable header sorts by it, a second one the other way
/// round, a third one not at all.
///
/// ```ignore
/// let out = Table::new("entities")
///     .row_height(20.0)
///     .max_height(240.0)
///     .column(Column::new("Name", 160.0).resizable(true).sortable(true))
///     .column(Column::new("Kind", 100.0).sortable(true))
///     .show(ui, |body| {
///         if let Some((col, dir)) = body.sort() { /* sort your data */ }
///         body.rows(rows.len(), |i, row| {
///             row.cell(|ui| { ui.label(&rows[i].name); });
///             row.cell(|ui| { ui.label(&rows[i].kind); });
///         });
///     });
/// ```
pub struct Table {
    id_source: String,
    columns: Vec<Column>,
    row_height: f32,
    max_height: f32,
    max_width: Option<f32>,
    striped: bool,
    sort: Option<Sort>,
    reveal_row: Option<usize>,
    reveal_column: Option<usize>,
    whole_columns: bool,
    foot_rows: usize,
}

/// Result of [`Table::show`] — the active sort, also handed to the body
/// closure via [`TableBody::sort`].
#[derive(Clone, Copy, Debug)]
pub struct TableOutput {
    pub sort: Option<(usize, SortDir)>,
}

impl Table {
    pub fn new(id_source: impl Into<String>) -> Self {
        Self {
            id_source: id_source.into(),
            columns: Vec::new(),
            row_height: 22.0,
            max_height: 240.0,
            max_width: None,
            striped: true,
            sort: None,
            reveal_row: None,
            reveal_column: None,
            whole_columns: false,
            foot_rows: 0,
        }
    }

    pub fn column(mut self, col: Column) -> Self {
        self.columns.push(col);
        self
    }

    /// Height of every body row (drives virtualization math).
    pub fn row_height(mut self, h: f32) -> Self {
        self.row_height = h;
        self
    }

    /// Maximum body height before the rows scroll.
    pub fn max_height(mut self, h: f32) -> Self {
        self.max_height = h;
        self
    }

    /// The width of the whole, scrollbar included. Wider columns scroll sideways.
    pub fn max_width(mut self, w: f32) -> Self {
        self.max_width = Some(w);
        self
    }

    pub fn striped(mut self, v: bool) -> Self {
        self.striped = v;
        self
    }

    /// For a caller that keeps the sort itself: the one to show. The output has the one
    /// after this frame's clicks.
    pub fn sort(mut self, sort: Option<(usize, SortDir)>) -> Self {
        self.sort = Some(sort);
        self
    }

    /// Scroll as little as needed to show this row. For the frame in which a key moved the
    /// selection there; on every frame it would hold the wheel back.
    pub fn reveal_row(mut self, row: Option<usize>) -> Self {
        self.reveal_row = row;
        self
    }

    /// The same for a column.
    pub fn reveal_column(mut self, column: Option<usize>) -> Self {
        self.reveal_column = column;
        self
    }

    /// Sideways the columns come whole: none is seen half beside the first one, which stays.
    /// How many there are beyond an edge is a small button at the right end of the head,
    /// "1 left" before "2 right", which goes to the next one and names them in its tooltip.
    pub fn whole_columns(mut self) -> Self {
        self.whole_columns = true;
        self
    }

    /// The last `count` rows are no rows of the list, as one with a button that adds a row:
    /// the line after the first column, which stays, ends before them.
    pub fn foot_rows(mut self, count: usize) -> Self {
        self.foot_rows = count;
        self
    }

    pub fn show(self, ui: &mut Ui, add_body: impl FnOnce(&mut TableBody)) -> TableOutput {
        let style = ui.style();
        let table_id = ui.alloc_id(("table", &self.id_source));

        // Load (or seed) persistent state.
        let mut state = ui
            .ctx()
            .memory
            .data_get::<TableState>(table_id)
            .cloned()
            .unwrap_or_default();
        // Appending or hiding trailing columns preserves the user's widths.
        // Unresized columns can still follow changes to their content.
        if state.resized.len() < self.columns.len() {
            state.resized.resize(self.columns.len(), None);
        }
        let mut widths: Vec<_> = self
            .columns
            .iter()
            .zip(&state.resized)
            .map(|(column, width)| width.unwrap_or(column.width))
            .collect();
        if let Some(sort) = self.sort {
            state.sort = sort;
        }

        let origin = ui.cursor();
        let header_h = self
            .row_height
            .min(style.metrics.control_height + 4.0)
            .max(style.fonts.body + 8.0);

        // --- Column resize handles (right border of each resizable column). ---
        // Which one is dragged comes before the edges are known, so that the column
        // follows the pointer in the same frame.
        let pointer_pos = ui.ctx().input.pointer_pos;
        let pointer_down = ui.ctx().input.pointer_down;
        let handle_id = |i: usize| table_id.with(("resize", i as u64));
        let active = ui.ctx().memory.active_widget;
        let resizing = (0..self.columns.len()).find(|i| active == Some(handle_id(*i)));
        let total = |widths: &[f32]| widths.iter().sum::<f32>();
        let fill = self.columns.iter().position(|c| c.fill);
        let extra = self
            .max_width
            .map_or(0.0, |w| (w - ScrollArea::GUTTER - total(&widths)).max(0.0));
        if let (Some(i), true, Some(p)) = (resizing, pointer_down, pointer_pos) {
            let before = total(&widths[..i]);
            let scrolled = if i > 0 { state.offset.x } else { 0.0 };
            let extra = if fill.is_some_and(|at| at < i) {
                extra
            } else {
                0.0
            };
            let left = origin.x + before + extra - scrolled;
            widths[i] = (p.x - left).max(self.columns[i].min_width);
            state.resized[i] = Some(widths[i]);
        }

        // --- Sideways scroll. ---

        if let (Some(index), Some(outer)) = (fill, self.max_width) {
            let extra = (outer - ScrollArea::GUTTER - total(&widths)).max(0.0);
            widths[index] += extra;
        }
        let total_w = total(&widths);
        let outer_w = self.max_width.unwrap_or(total_w);
        let view_w = match self.max_width {
            Some(_) => (outer_w - ScrollArea::GUTTER).max(1.0),
            None => total_w,
        };
        let pinned_w = widths.first().copied().unwrap_or(0.0).min(view_w);
        let mut max_x = (total_w - view_w).max(0.0);
        let stops = match self.whole_columns {
            true => stops(&widths),
            false => Vec::new(),
        };
        // The buttons that say how many columns are beyond an edge, each with the gap after
        // it. They stand at the right end of the head, and have their room there first.
        let font = style.fonts.body;
        let more_w = |ui: &mut Ui, count: usize, side: Side| {
            let words = more_text(count, side);
            ui.painter().measure_text(&words, font, None).x + 2.0 * MORE_PAD + MORE_GAP
        };
        let most = stops.len().saturating_sub(1).max(1);
        let most_before = more_w(ui, most, Side::Left);
        if !stops.is_empty() && max_x > 0.0 {
            // At the end the one for the columns at the left is there, too.
            max_x += most_before;
        }
        // The last stop shows the end of the last column, with room left over.
        max_x = stop_from(&stops, max_x).unwrap_or(max_x);
        if let Some(column) = self.reveal_column.filter(|column| *column > 0) {
            let left = total(&widths[..column.min(widths.len())]) - pinned_w;
            let width = widths.get(column).copied().unwrap_or(0.0);
            let buttons = match stops.is_empty() {
                true => 0.0,
                false => most_before + more_w(ui, most, Side::Right),
            };
            let room = view_w - pinned_w - buttons;
            state.offset.x = state.offset.x.max(left + width - room).min(left);
            state.offset.x = stop_from(&stops, state.offset.x).unwrap_or(state.offset.x);
        }
        state.offset.x = state.offset.x.clamp(0.0, max_x);
        // A dragged bar, or columns that became wider, leave it between two.
        state.offset.x = stop_near(&stops, state.offset.x).unwrap_or(state.offset.x);

        // Whole columns at the right edge too: one that is cut there is not drawn.
        let before = stops.iter().filter(|stop| **stop < state.offset.x - 0.5);
        let before = before.count();
        let before_w = match before {
            0 => 0.0,
            count => more_w(ui, count, Side::Left),
        };
        let mut seen_w = view_w;
        let (mut after, mut after_w) = (0, 0.0);
        if self.whole_columns {
            seen_w = whole_end(&widths, state.offset.x, view_w - before_w);
            after = beyond(&widths, state.offset.x, view_w - before_w);
        }
        if after > 0 {
            // One more can give way to the button.
            after_w = more_w(ui, after + 1, Side::Right);
            seen_w = whole_end(&widths, state.offset.x, view_w - before_w - after_w);
            after = beyond(&widths, state.offset.x, seen_w);
        }
        let end = origin.x + view_w;
        let more = |left: f32, width: f32| more_rect(left, width - MORE_GAP, origin.y, header_h);
        let more_after = (after > 0).then(|| more(end - after_w, after_w));
        let more_before = (before > 0).then(|| more(end - after_w - before_w, before_w));
        let on_more = [more_before, more_after]
            .iter()
            .flatten()
            .any(|rect| ui.contains_pointer(*rect));
        let mut columns = Columns {
            left: Vec::with_capacity(self.columns.len()),
            widths: widths.clone(),
            pinned: Rect::from_min_size(origin, Vec2::new(pinned_w, f32::INFINITY)),
            scrolled: Rect::from_min_max(
                Pos2::new(origin.x + pinned_w, origin.y),
                Pos2::new(origin.x + seen_w, f32::INFINITY),
            ),
        };
        let mut x = origin.x;
        for (i, w) in widths.iter().enumerate() {
            columns
                .left
                .push(if i == 0 { x } else { x - state.offset.x });
            x += *w;
        }

        let header_rect = Rect::from_min_size(origin, Vec2::new(outer_w, header_h));
        let _ = ui.allocate(header_rect.size());
        ui.ctx_mut().paint.push(PaintCmd::Rect {
            rect: header_rect,
            color: style.palette.header,
        });

        let pointer_pressed = ui.ctx().input.pointer_pressed;
        let pointer_released = ui.ctx().input.pointer_released;

        // --- Header labels + sort handling. ---
        for (i, col) in self.columns.iter().enumerate() {
            let cell = columns.cell(i, origin.y, header_h);
            let seen = cell.intersect(columns.clip(i)).intersect(header_rect);
            if col.sortable {
                ui.record(
                    table_id.with(("header", i as u64)),
                    crate::ui_tree::WidgetKind::Column,
                    &col.header,
                    seen,
                );
            }
            if seen.width() <= 0.0 {
                continue;
            }
            let handle = Rect::from_min_max(
                Pos2::new(cell.max.x - 8.0, cell.min.y),
                Pos2::new(cell.max.x, cell.max.y),
            );
            let on_handle =
                col.resizable && !on_more && ui.contains_pointer(handle.intersect(seen));
            if on_handle && pointer_pressed {
                ui.ctx_mut().memory.active_widget = Some(handle_id(i));
            }
            // Sort click (ignore the click if we were dragging a border).
            let is_click = pointer_released && resizing.is_none() && !on_handle && !on_more;
            if col.sortable && is_click && ui.contains_pointer(seen) {
                state.sort = match state.sort {
                    Some((by, SortDir::Ascending)) if by == i => Some((i, SortDir::Descending)),
                    Some((by, SortDir::Descending)) if by == i => None,
                    _ => Some((i, SortDir::Ascending)),
                };
            }

            ui.ctx_mut().paint.push(PaintCmd::PushClip(seen));
            let is_pointed = col.sortable && resizing.is_none() && !on_handle && !on_more;
            if is_pointed && ui.contains_pointer(seen) {
                ui.ctx_mut().paint.push(PaintCmd::Rect {
                    rect: seen,
                    color: style.palette.hover,
                });
            }
            // Where the heading is does not change with the order, or under the pointer.
            let room = (cell.width() - 12.0 - col.indent).max(0.0);
            let shown = ui
                .painter()
                .elide(&col.header, font, room, crate::text::Elide::End);
            let size = ui.painter().measure_text(&shown, font, None);
            let text_w = size.x;
            let left = cell.min.x + 6.0 + col.indent;
            let x = if col.numeric {
                left + room - text_w
            } else {
                left
            };
            let text_pos = Pos2::new(x, cell.center().y - size.y * 0.5);
            ui.painter()
                .text(text_pos, &shown, font, style.palette.text_secondary, None);
            if ui.contains_pointer(seen) && !on_more {
                if on_handle {
                    super::show_tooltip_for(ui, handle, "Drag to resize column");
                } else if !col.help.is_empty() {
                    let hint = if col.sortable {
                        format!("{}\nClick to sort by {}", col.help, col.header)
                    } else {
                        col.help.clone()
                    };
                    super::show_tooltip_for(ui, seen, &hint);
                } else if col.sortable {
                    super::show_tooltip_for(ui, seen, &format!("Sort by {}", col.header));
                }
            }
            // Sort indicator: an up chevron (^) for ascending, a down chevron (v) for
            // descending. Under the pointer a heading that is not sorted shows the one that
            // a click gives, fainter: that it sorts is seen before the click.
            let sorted = state.sort.filter(|(by, _)| *by == i).map(|(_, dir)| dir);
            let offered = (is_pointed && ui.contains_pointer(seen)).then_some(SortDir::Ascending);
            let strength = if sorted.is_some() { 1.0 } else { OFFERED };
            if let Some(dir) = sorted.or(offered) {
                let half = style.fonts.small * 0.4;
                let width = (style.fonts.small * 0.12).max(1.5);
                let color = style.palette.text;
                let color = color.with_alpha(color.a * strength);
                // After the words, or over the end of long ones. Before a number's, which
                // end where the numbers do.
                let cx = match col.numeric {
                    true => (text_pos.x - 6.0 - half).max(cell.min.x + 9.0),
                    false => (text_pos.x + text_w + 6.0 + half).min(cell.max.x - 9.0),
                };
                let cy = cell.min.y + header_h * 0.5;
                // Outer arms sit on one side of `cy`, the tip on the other.
                let up = if dir == SortDir::Ascending {
                    half
                } else {
                    -half
                };
                let (arm_y, tip_y) = (cy + up * 0.5, cy - up * 0.5);
                let left = Pos2::new(cx - half, arm_y);
                let mid = Pos2::new(cx, tip_y);
                let right = Pos2::new(cx + half, arm_y);
                let paint = &mut ui.ctx_mut().paint;
                paint.push(PaintCmd::Line {
                    from: left,
                    to: mid,
                    width,
                    color,
                });
                paint.push(PaintCmd::Line {
                    from: mid,
                    to: right,
                    width,
                    color,
                });
            }
            // Only the edge that the pointer can pull shows: all of them at once would be
            // louder than the headings. It has the accent while it is pulled, as every
            // line that divides.
            if on_handle || resizing == Some(i) {
                let color = match resizing == Some(i) {
                    true => style.palette.accent_active,
                    false => style.palette.stroke_strong,
                };
                ui.ctx_mut().paint.push(PaintCmd::Rect {
                    rect: Rect::from_min_max(Pos2::new(cell.max.x - 2.0, cell.min.y), cell.max),
                    color,
                });
            }
            ui.ctx_mut().paint.push(PaintCmd::PopClip);
        }

        ui.painter().line_segment(
            Pos2::new(header_rect.min.x, header_rect.max.y - 0.5),
            Pos2::new(header_rect.max.x, header_rect.max.y - 0.5),
            1.0,
            style.palette.stroke_strong,
        );
        // Over the headings: where it stands no column is.
        let mut goes_to = None;
        let headers = |columns: &[Column]| {
            let names: Vec<_> = columns.iter().map(|it| it.header.as_str()).collect();
            names.join(", ")
        };
        let last = self.columns.len();
        let mores = [
            (more_before, before, Side::Left, 1..(1 + before).min(last)),
            (more_after, after, Side::Right, last - after.min(last)..last),
        ];
        for (rect, count, side, beyond) in mores {
            let Some(rect) = rect else { continue };
            ui.name_next(match side {
                Side::Left => "earlier columns",
                Side::Right => "more columns",
            });
            // Which ones they are, and then how to get there.
            let tip = format!(
                "{}\nClick to show the next one. Shift and the wheel scroll too",
                headers(&self.columns[beyond])
            );
            let button = super::Button::new(more_text(count, side)).tooltip(tip);
            if !button.at(rect).show(ui).clicked {
                continue;
            }
            goes_to = match side {
                Side::Right => stops.iter().find(|stop| **stop > state.offset.x + 0.5),
                Side::Left => stops.iter().rfind(|stop| **stop < state.offset.x - 0.5),
            };
        }
        let goes_to = goes_to.copied();
        // --- Virtualized body. ---
        let mut body = TableBody {
            ui,
            table_id,
            origin: Pos2::new(origin.x, origin.y + header_h),
            columns,
            outer_w,
            view_w,
            max_x,
            row_height: self.row_height,
            max_height: self.max_height,
            foot_rows: self.foot_rows,
            header_h,
            striped: self.striped,
            stripe_color: {
                let mut c = style.palette.hover;
                c.a *= 0.5;
                c
            },
            sort: state.sort,
            reveal: self.reveal_row,
            offset: state.offset,
            stops,
        };
        add_body(&mut body);
        state.offset = body.offset;
        // From the next frame on: the headings of this one are drawn.
        state.offset.x = goes_to.unwrap_or(state.offset.x);

        let sort = state.sort;
        ui.ctx_mut()
            .memory
            .data_insert::<TableState>(table_id, state);
        TableOutput { sort }
    }
}

/// What goes on beyond an edge fades into the ground there, over this width.
const FADE_W: f32 = 16.0;
/// The button that says how many columns are beyond an edge: how high it is, what it has
/// beside its words, and how far it is from what is next to it.
const MORE_H: f32 = 22.0;
const MORE_PAD: f32 = 8.0;
const MORE_GAP: f32 = 4.0;
/// How strong the arrow of a heading is that is not sorted, under the pointer.
const OFFERED: f32 = 0.4;

/// Beyond which edge columns are.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
}

/// `2 left`, `1 right`: how many columns are beyond that edge.
fn more_text(count: usize, side: Side) -> String {
    match side {
        Side::Left => format!("{count} left"),
        Side::Right => format!("{count} right"),
    }
}

fn more_rect(left: f32, width: f32, top: f32, header_h: f32) -> Rect {
    let min = Pos2::new(left, top + (header_h - MORE_H) * 0.5);
    Rect::from_min_size(min, Vec2::new(width, MORE_H))
}

/// Where the columns are, with the sideways scroll in it.
struct Columns {
    left: Vec<f32>,
    widths: Vec<f32>,
    /// Where the first one is seen, and where the others are.
    pinned: Rect,
    scrolled: Rect,
}

impl Columns {
    fn cell(&self, column: usize, top: f32, height: f32) -> Rect {
        let size = Vec2::new(self.widths[column], height);
        Rect::from_min_size(Pos2::new(self.left[column], top), size)
    }

    fn clip(&self, column: usize) -> Rect {
        if column == 0 {
            self.pinned
        } else {
            self.scrolled
        }
    }
}

/// How far the columns after the first one can be scrolled so that one of them begins at the
/// edge of the first: 0, the width of the second, of the second and the third, and so on.
fn stops(widths: &[f32]) -> Vec<f32> {
    let mut left = 0.0;
    let stops = widths.iter().skip(1).map(|width| {
        let stop = left;
        left += width;
        stop
    });
    stops.collect()
}

/// Where the last column ends that is whole in a view of `view` width, scrolled by `offset`.
/// All of `view` where not even the first one after the pinned column has room.
fn whole_end(widths: &[f32], offset: f32, view: f32) -> f32 {
    let Some((pinned, others)) = widths.split_first() else {
        return view;
    };
    let mut left = pinned - offset;
    let mut end = None;
    for width in others {
        let right = left + width;
        if left >= pinned - 0.5 && right <= view + 0.5 {
            end = Some(right);
        }
        left = right;
    }
    end.unwrap_or(view)
}

/// How many of the columns after the first one end beyond a view of `view` width, scrolled
/// by `offset`.
fn beyond(widths: &[f32], offset: f32, view: f32) -> usize {
    let Some((pinned, others)) = widths.split_first() else {
        return 0;
    };
    let mut right = pinned - offset;
    let ends_beyond = |width: &&f32| {
        right += **width;
        right > view + 0.5
    };
    others.iter().filter(ends_beyond).count()
}

/// The first stop that shows all of what `x` shows at the right. `None` without stops.
fn stop_from(stops: &[f32], x: f32) -> Option<f32> {
    let from = stops.iter().find(|stop| **stop >= x - 0.5);
    from.or(stops.last()).copied()
}

/// The stop that is nearest to `x`. `None` without stops.
fn stop_near(stops: &[f32], x: f32) -> Option<f32> {
    let distance = |stop: &&f32| (**stop - x).abs();
    stops
        .iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .copied()
}

/// Handle passed to a [`Table`]'s body closure. Read [`sort`](Self::sort)
/// to order your data, then call [`rows`](Self::rows) once with the row
/// count; only visible rows are actually built.
pub struct TableBody<'ui, 'p> {
    ui: &'p mut Ui<'ui>,
    table_id: Id,
    origin: Pos2,
    columns: Columns,
    outer_w: f32,
    view_w: f32,
    max_x: f32,
    row_height: f32,
    max_height: f32,
    foot_rows: usize,
    header_h: f32,
    striped: bool,
    stripe_color: Color,
    sort: Sort,
    reveal: Option<usize>,
    offset: Vec2,
    /// See [`stops`]. Empty: the columns scroll by pixels.
    stops: Vec<f32>,
}

impl TableBody<'_, '_> {
    /// The active sort, if any — apply it to your data before `rows`.
    pub fn sort(&self) -> Option<(usize, SortDir)> {
        self.sort
    }

    /// Build `num_rows` rows, virtualized: `add_row` is only invoked for the
    /// rows currently intersecting the (scrolled) viewport.
    ///
    /// Each row is `row<n>`, by index: a sort or a filter moves what is under
    /// `row3`, and an open list or a text field stays at its place. Use
    /// [`rows_named`](Self::rows_named) for rows with widgets in them.
    pub fn rows(&mut self, num_rows: usize, add_row: impl FnMut(usize, &mut TableRow)) {
        self.rows_named(num_rows, |r| format!("row{r}"), add_row);
    }

    /// [`rows`](Self::rows), with each row named by the row's own data, such as
    /// the asset's name: its widgets keep their state, and its scope in the UI
    /// tree its path, wherever a sort puts it. No two rows have one name.
    pub fn rows_named(
        &mut self,
        num_rows: usize,
        mut name: impl FnMut(usize) -> String,
        mut add_row: impl FnMut(usize, &mut TableRow),
    ) {
        let style = self.ui.style();
        let total_h = num_rows as f32 * self.row_height;
        let bar_h = if self.max_x > 0.5 {
            ScrollArea::GUTTER
        } else {
            0.0
        };
        let body_h = total_h.min((self.max_height - bar_h).max(0.0));
        let body = Rect::from_min_size(self.origin, Vec2::new(self.view_w, body_h));
        // The bar that scrolls sideways is at the lower edge of the room, where the bar of
        // every panel is: under a few rows it would stand in the middle of nothing.
        let room_h = body_h.max(self.max_height);
        let outer = Rect::from_min_size(self.origin, Vec2::new(self.outer_w, room_h));
        let _ = self.ui.allocate(Vec2::new(self.outer_w, body_h));

        // Scroll handling.
        let max_y = (total_h - body_h).max(0.0);
        if self.ui.contains_pointer(outer) {
            let input = &self.ui.ctx().input;
            let mut wheel = input.scroll_delta;
            if input.modifiers.contains(Modifiers::SHIFT) {
                wheel = Vec2::new(wheel.x + wheel.y, 0.0);
            }
            // A notch of the wheel is one column where they come whole.
            let next = match wheel.x {
                x if x < 0.0 => self.stops.iter().find(|stop| **stop > self.offset.x + 0.5),
                x if x > 0.0 => self.stops.iter().rfind(|stop| **stop < self.offset.x - 0.5),
                _ => None,
            };
            if let Some(next) = next.copied() {
                self.offset.x = next;
                wheel.x = 0.0;
            }
            self.offset -= wheel * 30.0;
        }
        if let Some(row) = self.reveal {
            let top = row as f32 * self.row_height;
            let bottom = top + self.row_height;
            self.offset.y = self.offset.y.max(bottom - body_h).min(top);
        }
        self.offset.x = self.offset.x.clamp(0.0, self.max_x);
        self.offset.y = self.offset.y.clamp(0.0, max_y);
        let offset = self.offset.y;
        // A row goes on to the edge if no bar is there.
        let row_w = if max_y > 0.5 {
            self.view_w
        } else {
            self.outer_w
        };
        let rows = Rect::from_min_size(body.min, Vec2::new(row_w, body_h));

        self.ui.ctx_mut().paint.push(PaintCmd::PushClip(rows));

        // Visible row range.
        let first = (offset / self.row_height).floor() as usize;
        let last = (((offset + body_h) / self.row_height).ceil() as usize).min(num_rows);

        for r in first..last {
            let row_top = body.min.y - offset + r as f32 * self.row_height;
            let row_rect = Rect::from_min_size(
                Pos2::new(body.min.x, row_top),
                Vec2::new(row_w, self.row_height),
            );
            if self.striped && r % 2 == 1 {
                self.ui.ctx_mut().paint.push(PaintCmd::Rect {
                    rect: row_rect,
                    color: self.stripe_color,
                });
            }

            let name = name(r);
            let mut row = TableRow {
                ui: self.ui,
                row_id: self.table_id.with(("row", &*name)),
                columns: &self.columns,
                body,
                rect: row_rect,
                col: 0,
                spacing: style.spacing.item,
            };
            // Rows repeat the same widgets, so each is a scope.
            let naming = row.ui.ctx().recording();
            if naming {
                row.ui.ctx_mut().push_name(&name);
            }
            add_row(r, &mut row);
            if naming {
                row.ui.ctx_mut().pop_name();
            }
        }

        self.ui.ctx_mut().paint.push(PaintCmd::PopClip);

        // At an edge beyond which there are more columns, what is seen fades into the
        // ground: the rows to where their ground ends, and the head where its words are
        // cut. Whole columns begin at the first one: nothing is cut there, the line says
        // that they go on below it, and the head has its button for those beyond.
        let top = body.min.y - self.header_h;
        let foot = body.max.y;
        // The rows of the list, without those at its foot.
        let listed = num_rows.saturating_sub(self.foot_rows) as f32 * self.row_height;
        let list_end = (body.min.y - offset + listed).clamp(body.min.y, foot);
        let grounds = [
            (top, style.palette.header),
            (body.min.y, style.palette.panel),
        ];
        let ends = [body.min.y, foot];
        let cuts = self.stops.is_empty();
        let fade = |ui: &mut Ui, from: f32, to: f32| {
            let parts = grounds.into_iter().zip(ends);
            for ((top, ground), foot) in parts.skip(usize::from(!cuts)) {
                let part =
                    Rect::from_min_max(Pos2::new(from.min(to), top), Pos2::new(from.max(to), foot));
                let clear = ground.with_alpha(0.0);
                match from < to {
                    true => ui.painter().gradient_h(part, ground, clear),
                    false => ui.painter().gradient_h(part, clear, ground),
                }
            }
        };
        if self.offset.x > 0.0 {
            let x = self.columns.pinned.max.x;
            self.ui.ctx_mut().paint.push(PaintCmd::Rect {
                rect: Rect::from_min_max(Pos2::new(x - 1.0, body.min.y), Pos2::new(x, list_end)),
                color: style.palette.stroke_strong,
            });
            if cuts {
                fade(self.ui, x, x + FADE_W);
            }
        }
        if self.offset.x < self.max_x - 0.5 {
            fade(self.ui, rows.max.x, rows.max.x - FADE_W);
        }

        if self.outer_w > self.view_w {
            let track = Rect::from_min_max(
                Pos2::new(outer.max.x - ScrollArea::GUTTER, body.min.y),
                Pos2::new(outer.max.x, body.max.y),
            );
            let id = self.table_id.with("thumb");
            self.offset.y = scrollbar(self.ui, id, track, false, total_h, offset);
        }
        if bar_h > 0.0 {
            // The first column does not scroll, and has none of the bar.
            let pinned_w = self.columns.pinned.width();
            let track = Rect::from_min_max(
                Pos2::new(body.min.x + pinned_w, outer.max.y - bar_h),
                Pos2::new(body.max.x, outer.max.y),
            );
            let id = self.table_id.with("thumb x");
            let content = self.view_w + self.max_x - pinned_w;
            self.offset.x = scrollbar(self.ui, id, track, true, content, self.offset.x);
        }
    }
}

/// Handle for one visible table row. Call [`cell`](Self::cell) once per
/// column in order.
pub struct TableRow<'a, 'ui, 'p> {
    ui: &'p mut Ui<'ui>,
    row_id: Id,
    columns: &'a Columns,
    body: Rect,
    rect: Rect,
    col: usize,
    spacing: f32,
}

impl TableRow<'_, '_, '_> {
    /// Draws behind the cells, such as for a selected row. Call it before them.
    pub fn background(&mut self, draw: impl FnOnce(&mut Ui, Rect)) {
        draw(self.ui, self.rect);
    }

    /// Render the next column's cell. Content is clipped to the column, and
    /// what is not seen of it cannot be clicked. A cell of which nothing is
    /// seen is not built.
    pub fn cell<R>(&mut self, f: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        let c = self.col;
        self.col += 1;
        if c >= self.columns.left.len() {
            return None;
        }
        let rect = self.columns.cell(c, self.rect.min.y, self.rect.height());
        let seen = rect.intersect(self.columns.clip(c)).intersect(self.body);
        if seen.width() <= 0.0 || seen.height() <= 0.0 {
            return None;
        }
        let opts = UiOptions {
            padding: Vec2::new(6.0, 3.0),
            spacing: self.spacing,
        };
        self.ui.ctx_mut().paint.push(PaintCmd::PushClip(seen));
        let id = self.row_id.with(c as u64);
        let (result, _) = self.ui.run_at(rect, Direction::TopDown, id, opts, |ui| {
            ui.set_clip(ui.clip_rect().intersect(seen));
            f(ui)
        });
        self.ui.ctx_mut().paint.push(PaintCmd::PopClip);
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::{Side, beyond, more_text, stop_from, stop_near, stops, whole_end};

    #[test]
    fn each_edge_says_how_many_columns_are_beyond_it() {
        assert_eq!(more_text(1, Side::Left), "1 left");
        assert_eq!(more_text(2, Side::Right), "2 right");
    }

    #[test]
    fn whole_columns_stop_where_a_column_begins() {
        // The first column stays, so it is no part of the way.
        let stops = stops(&[100.0, 50.0, 80.0, 60.0]);
        assert_eq!(stops, [0.0, 50.0, 130.0]);
        // What is needed to see the end comes whole, and a little more of the way with it.
        assert_eq!(stop_from(&stops, 40.0), Some(50.0));
        assert_eq!(stop_from(&stops, 50.0), Some(50.0));
        assert_eq!(stop_from(&stops, 500.0), Some(130.0));
        assert_eq!(stop_near(&stops, 20.0), Some(0.0));
        assert_eq!(stop_near(&stops, 100.0), Some(130.0));
        // At the right edge a column that is cut is left out: here the last of 60.
        let widths = [100.0, 50.0, 80.0, 60.0];
        assert_eq!(whole_end(&widths, 0.0, 250.0), 230.0);
        assert_eq!(whole_end(&widths, 50.0, 250.0), 240.0);
        assert_eq!(whole_end(&widths, 0.0, 290.0), 290.0);
        // One that is wider than the room is shown as far as it goes.
        assert_eq!(whole_end(&widths, 0.0, 120.0), 120.0);
        // What ends beyond the view is counted for the button in the head.
        assert_eq!(beyond(&widths, 0.0, 250.0), 1);
        assert_eq!(beyond(&widths, 0.0, 180.0), 2);
        assert_eq!(beyond(&widths, 50.0, 250.0), 0);
        // Without them the table scrolls as it always did.
        assert_eq!(stop_from(&[], 40.0), None);
        assert_eq!(stop_near(&[], 40.0), None);
    }
}
