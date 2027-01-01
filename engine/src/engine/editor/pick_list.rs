//! The list that one searches and picks from: an asset, an object of the scene.
//! It opens under the field that shows what is picked.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    marked_text, paint_field_chevron, paint_slot, show_tooltip_for, EmptyState, HintStrip, Popup,
    ScrollArea, SearchField,
};

use super::icons::{own_colors, paint_icon};
use super::row_layout::FIELD_H;

pub(super) const ROW_H: f32 = 24.0;
/// The name above those of one group, with what keeps it off the row before it.
pub(super) const GROUP_H: f32 = 26.0;
/// From the edge of a row to what is in it, also of the rows below the list.
pub(super) const ROW_PAD: f32 = 8.0;
const ICON: f32 = 16.0;
/// Of the picture of an asset in a line.
pub(super) const FRAME: f32 = 20.0;
/// The least width of a list: its footer has room then.
pub(super) const LIST_W: f32 = 280.0;
/// The most that a long name makes of it: a longer one is cut.
const MOST_LIST_W: f32 = 380.0;
/// The room of the popup around its rows, and of a scroll bar.
const LIST_EDGE: f32 = 18.0;
/// The most of a row that the note at its end takes.
const NOTE_PART: f32 = 0.35;
/// Of what a list says that has no rows.
const NOTHING_H: f32 = 72.0;

/// One that can be picked.
pub(crate) struct Pick<K> {
    pub key: K,
    pub name: String,
    /// At the end of the row. Tells two of the same name apart.
    pub note: Option<String>,
    pub picture: Picture,
    /// What a script calls its row.
    pub widget: String,
    /// What the search finds it by, beside its name.
    pub words: String,
    /// Its name is above the first of them that the search finds. Those of one group are
    /// one after the other.
    pub group: String,
    /// Why it cannot be picked now.
    pub blocked: Option<&'static str>,
}

#[derive(Clone, Copy)]
pub(crate) enum Picture {
    Icon(Option<TextureId>),
    /// Of an asset: its image, or else the icon, over the colour of its type.
    Framed {
        image: Option<TextureId>,
        icon: Option<TextureId>,
        color: Color,
    },
}

pub(super) struct PickList<'a> {
    pub id: Id,
    /// The field that it opens under.
    pub anchor: Rect,
    /// The name of the row that picks nothing, if there is one.
    pub nothing: Option<&'a str>,
    /// In the empty search: `Search materials`.
    pub hint: &'a str,
    /// Stands there while there is none to pick: `No sounds yet`.
    pub empty: &'a str,
    /// It is for several that are not the same: no row is the one that is picked.
    pub mixed: bool,
    /// So many are in sight before it scrolls.
    pub rows: usize,
}

/// What the user picked.
pub(super) enum Picked<K> {
    /// The row that picks nothing.
    Nothing,
    This(K),
}

/// The field that shows what is picked.
pub(super) struct PickField<'a> {
    /// Of its list.
    pub id: Id,
    pub rect: Rect,
    /// What a script calls it.
    pub name: &'a str,
    /// What a script reads in it, such as the whole path of an asset.
    pub script_value: &'a str,
    /// What the user reads in it, such as the name of the file.
    pub shown: &'a str,
    pub color: Color,
    /// In front of the text.
    pub picture: Option<Picture>,
    /// Behind the text, small.
    pub note: Option<&'a str>,
    /// It waits for something else than the list.
    pub waits: bool,
    /// How much further right its box goes: the room of the buttons that belong to it.
    pub behind: f32,
}

impl PickField<'_> {
    /// Returns whether it was clicked, which opens or closes the list.
    pub fn show(self, ui: &mut Ui) -> bool {
        let (id, rect) = (self.id.with("field"), self.rect);
        let open = Popup::is_open(ui, self.id);
        ui.name_next(self.name);
        let (resp, focused) = ui.interact_focusable(id, rect);
        if let Some(node) = ui.record(id, WidgetKind::ComboBox, self.name, rect) {
            node.value = Some(self.script_value.to_string());
        }
        let style = ui.style();
        // Open is gray, as it is for every button with a list. Orange is the keyboard.
        let border = match (focused && !open) || self.waits {
            true => style.palette.focus_ring,
            false => style.palette.stroke,
        };
        let fill = match resp.hovered {
            _ if open => style.palette.selection_fill,
            true => style.palette.hover,
            false => style.palette.input,
        };
        // The buttons behind the name are in the same box, so that all fields of a column end at
        // one line.
        let boxed = Rect::from_min_max(rect.min, Pos2::new(rect.max.x + self.behind, rect.max.y));
        // On a node of a graph all is smaller, and a field has no edge of its own.
        let scale = (rect.height() / FIELD_H).min(1.0);
        if style.slot_fields {
            let hover = if resp.hovered { 1.0 } else { 0.0 };
            let fill = open.then_some(style.palette.selection_fill);
            paint_slot(ui, boxed, fill, hover, focused && !open);
        } else {
            ui.painter().rect_filled(boxed, 3.0, fill);
            ui.painter().rect_stroke(boxed, 3.0, 1.0, border);
        }
        let mut x = rect.min.x + 6.0 * scale;
        let center = Pos2::new(x + ICON * 0.5, rect.center().y);
        match self.picture {
            Some(Picture::Icon(Some(icon))) => {
                paint_icon(ui, icon, center, ICON, own_colors(false));
                x += ICON + 6.0;
            }
            Some(Picture::Framed { image, icon, color }) => {
                framed(ui, center, image, icon, color);
                x += ICON + 8.0;
            }
            Some(Picture::Icon(None)) | None => {}
        }
        let caret = rect.max.x - 16.0 * scale;
        let dim = style.palette.text_secondary;
        let mut end = caret - 4.0 * scale;
        if let Some(note) = self.note {
            let size = ui.painter().measure_text(note, style.fonts.small, None);
            end -= size.x + 6.0;
            let at = Pos2::new(end + 6.0, rect.center().y - size.y * 0.5);
            ui.painter().text(at, note, style.fonts.small, dim, None);
        }
        if rect.height() > FIELD_H {
            let lines = two_lines(ui, self.shown, end - x);
            let middle = rect.center().y;
            let half = font_line(ui);
            for (line, y) in lines.iter().zip([middle - half, middle]) {
                let at = Rect::from_min_max(Pos2::new(x, y), Pos2::new(end, y + half));
                name_text(ui, x, at, end - x, line, self.color);
            }
        } else {
            name_text(ui, x, rect, end - x, self.shown, self.color);
        }
        paint_field_chevron(ui, rect, open);
        if resp.clicked {
            toggle(ui, self.id);
        }
        resp.clicked
    }
}

fn font_line(ui: &mut Ui) -> f32 {
    let font = ui.style().fonts.body;
    ui.painter().measure_text("X", font, None).y
}

/// A long name in two parts, the first of which has this much room.
fn two_lines(ui: &mut Ui, name: &str, room: f32) -> [String; 2] {
    let font = ui.style().fonts.body;
    let ends = name
        .char_indices()
        .map(|(at, letter)| at + letter.len_utf8());
    let mut fits = |end: &usize| ui.painter().measure_text(&name[..*end], font, None).x <= room;
    let most = ends.take_while(|end| fits(end)).last().unwrap_or_default();
    let (first, second) = name.split_at(break_at(name, most));
    [first.to_string(), second.to_string()]
}

/// Where to go on in the next line, `most` at the latest: after a `_`, a `-` or a space if there
/// is one not far before that.
fn break_at(name: &str, most: usize) -> usize {
    let gap = name[..most].rfind(['_', '-', ' ']).map(|at| at + 1);
    gap.filter(|at| at * 2 >= most).unwrap_or(most)
}

/// The row of an open list that the arrow keys are at, among those that the search finds,
/// and what was searched then.
#[derive(Clone, PartialEq)]
struct Pointed(Option<usize>, String);

/// Opens or closes the list `id`. One that opens has an empty search that takes the
/// keyboard.
pub(super) fn toggle(ui: &mut Ui, id: Id) {
    let opens = !Popup::is_open(ui, id);
    Popup::toggle(ui, id);
    let memory = &mut ui.ctx_mut().memory;
    memory.data_insert(id.with("search"), String::new());
    memory.data_insert(id.with("focus"), opens);
    memory.data_remove::<Pointed>(id.with("pointed"));
}

/// What is below the rows of a list: the line, the footer and the edge of the popup.
pub(super) const FOOTER_H: f32 = HintStrip::HEIGHT + 12.0;

/// The last line of every list with a search: how many there are, and the keys. `enter`: what
/// Enter does with the row that is marked.
pub(super) fn list_footer(ui: &mut Ui, count: &str, enter: Option<&str>) {
    let rect = ui.allocate(Vec2::new(ui.available().width(), HintStrip::HEIGHT));
    paint_list_footer(ui, rect, count, enter);
}

/// The same in `rect`, for a list that places its own parts.
pub(super) fn paint_list_footer(ui: &mut Ui, rect: Rect, count: &str, enter: Option<&str>) {
    let style = ui.style();
    let (font, dim) = (style.fonts.body, style.palette.text_secondary);
    let keys = [("Enter", enter), ("Esc", Some("Close"))];
    let mut keys: Vec<(&str, &str)> = keys
        .into_iter()
        .filter_map(|(key, does)| Some((key, does?)))
        .collect();
    // How many of what there are says more than that Esc closes it.
    let count_w = ui.painter().measure_text(count, font, None).x;
    let keys_w = HintStrip::new(&keys).width(ui).ceil();
    if keys.len() > 1 && rect.width() - 2.0 * ROW_PAD - 12.0 - keys_w < count_w {
        keys.pop();
    }
    let keys = HintStrip::new(&keys);
    let left = rect.max.x - ROW_PAD - keys.width(ui).ceil();
    keys.show_in(
        ui,
        Rect::from_min_max(Pos2::new(left, rect.min.y), rect.max),
    );
    // Only the numbers if the words have no room.
    let x = rect.min.x + ROW_PAD;
    let room = left - 12.0 - x;
    let fits = ui.painter().measure_text(count, font, None).x <= room;
    let count = match (fits, count.rsplit_once(|c: char| c.is_ascii_digit())) {
        (false, Some((_, words))) => &count[..count.len() - words.len()],
        _ => count,
    };
    let count = ui.painter().elide(count, font, room, Elide::End);
    let at = Pos2::new(x, rect.center().y - font * 0.625);
    ui.painter().text(at, &count, font, dim, None);
}

impl PickList<'_> {
    /// `12 materials`, and `2 of 12 materials` with a search.
    fn count(&self, found: usize, all: usize) -> String {
        let what = self.hint.strip_prefix("Search ").unwrap_or_default();
        // What can be added is of many kinds, which have no name together.
        let what = match what {
            "what to add" => "kinds",
            _ => what.strip_suffix(" to add").unwrap_or(what),
        };
        match found == all {
            true => format!("{all} {what}"),
            false => format!("{found} of {all} {what}"),
        }
    }

    /// As wide as its field, or as its longest name.
    pub fn width<K>(&self, ui: &mut Ui, picks: &[Pick<K>]) -> f32 {
        // A field can have a whole row: its list needs no more than the names.
        let least = self.anchor.width().clamp(LIST_W, 2.0 * LIST_W);
        if !Popup::is_open(ui, self.id) {
            return least;
        }
        // The one with the most letters stands for all: a scene can have thousands.
        let letters = |pick: &&Pick<K>| pick.name.len();
        let widths = [false, true].map(|has_note| {
            let of_kind = picks.iter().filter(|it| it.note.is_some() == has_note);
            let Some(longest) = of_kind.max_by_key(letters) else {
                return 0.0;
            };
            let font = ui.style().fonts.body;
            let name = ui.painter().measure_text(&longest.name, font, None).x;
            let part = if has_note { 1.0 - NOTE_PART } else { 1.0 };
            (name + ICON + 3.0 * ROW_PAD + LIST_EDGE) / part
        });
        least.max(widths[0].max(widths[1]).min(MOST_LIST_W))
    }

    /// `None` while the user has not picked. `below` draws under the list, and gets how
    /// many the search found.
    pub fn show<K: Clone + PartialEq>(
        self,
        ui: &mut Ui,
        picks: &[Pick<K>],
        current: Option<&K>,
        below: impl FnOnce(&mut Ui, usize),
    ) -> Option<Picked<K>> {
        let popup = Popup::new(self.id, self.anchor, self.width(ui, picks));
        self.show_in(ui, popup, picks, current, below)
    }

    pub fn show_in<K: Clone + PartialEq>(
        self,
        ui: &mut Ui,
        popup: Popup,
        picks: &[Pick<K>],
        current: Option<&K>,
        below: impl FnOnce(&mut Ui, usize),
    ) -> Option<Picked<K>> {
        let id = self.id;
        let (search_id, focus_id) = (id.with("search"), id.with("focus"));
        let pointed_id = id.with("pointed");
        let memory = &ui.ctx().memory;
        let mut search: String = memory.data_get(search_id).cloned().unwrap_or_default();
        let focus = memory.data_get(focus_id).copied().unwrap_or(false);
        let last = memory.data_get::<Pointed>(pointed_id).cloned();
        let mut pointed = None;

        let mut chosen = None;
        let mut field = None;
        let mut clears = false;
        popup.show(ui, |ui| {
            let width = ui.available().width();
            let edit = SearchField::new(&mut search, self.hint)
                .width(width)
                .request_focus(focus)
                .show(ui);
            field = Some(edit.response.id);
            let is_submitted = edit.submitted;
            // After the field: a frame can have the last key and the Enter.
            let wanted = search.to_lowercase();
            let found = found_in(picks, &wanted);
            // The one way back to nothing, out of the way of the search.
            let nothing = self.nothing.filter(|_| wanted.is_empty());
            let is_first = |at: usize| {
                let group = |at: usize| &found[at].1.group;
                !group(at).is_empty() && (at == 0 || group(at) != group(at - 1))
            };
            let groups = (0..found.len()).filter(|at| is_first(*at)).count();
            // The list opens on the current one, and a search starts at the first it finds. Up
            // and Down go on from there, and Enter takes it.
            let head = usize::from(nothing.is_some());
            let count = head + found.len();
            let is_free = |at: usize| at < head || found[at - head].1.blocked.is_none();
            let here = last.as_ref().filter(|last| last.1 == search);
            let mut at = match here {
                Some(last) => last.0.filter(|at| *at < count),
                None if !wanted.is_empty() => (0..count).find(|at| is_free(*at)),
                None if self.mixed => None,
                None => match current {
                    Some(key) => {
                        (found.iter().position(|(_, it)| it.key == *key)).map(|at| at + head)
                    }
                    None => (0..count).find(|at| is_free(*at)),
                },
            };
            let mut moved = here.is_none();
            let pressed = |key| ui.ctx().input.key_pressed(key);
            let next = match (pressed(Key::ArrowDown), pressed(Key::ArrowUp)) {
                (true, _) => (at.map_or(0, |at| at + 1)..count).find(|at| is_free(*at)),
                (_, true) => (0..at.unwrap_or(0)).rev().find(|at| is_free(*at)),
                _ => None,
            };
            if next.is_some() {
                (at, moved) = (next, true);
            }
            if let Some(at) = at.filter(|at| is_submitted && is_free(*at)) {
                chosen = Some(match at.checked_sub(head) {
                    Some(at) => Picked::This(found[at].1.key.clone()),
                    None => Picked::Nothing,
                });
            }
            pointed = Some(Pointed(at, search.clone()));
            let height = (found.len() + usize::from(nothing.is_some())) as f32 * ROW_H;
            let height = height + groups as f32 * GROUP_H;
            if found.is_empty() {
                let state = match picks.is_empty() {
                    true => EmptyState::new(self.empty),
                    false => EmptyState::nothing_matches(&search),
                };
                let room = ui.allocate(Vec2::new(width, NOTHING_H));
                if state.show(ui, room) {
                    search.clear();
                    clears = true;
                }
            }
            let height = height.min(self.rows as f32 * ROW_H);
            let mut area = ScrollArea::new(height).inset(0.0).spacing(0.0);
            if let Some(at) = at.filter(|_| moved) {
                let above = (0..found.len()).filter(|it| it + head <= at && is_first(*it));
                let top = at as f32 * ROW_H + above.count() as f32 * GROUP_H;
                // With what is beside it.
                area = area.reveal(top - ROW_H, top + 2.0 * ROW_H);
            }
            area.show(ui, |ui| {
                if let Some(name) = nothing {
                    let is_current = current.is_none() && !self.mixed;
                    let marks = (is_current, at.map_or(is_current, |at| at == 0));
                    if nothing_row(ui, id.with("nothing"), name, marks) {
                        chosen = Some(Picked::Nothing);
                    }
                }
                for (row, &(place, pick)) in found.iter().enumerate() {
                    if is_first(row) {
                        group_row(ui, &pick.group);
                    }
                    let is_current = current == Some(&pick.key);
                    let marks = (is_current, at.map_or(is_current, |at| at == row + head));
                    if pick_row(ui, id.with(("pick", place)), pick, &search, marks) {
                        chosen = Some(Picked::This(pick.key.clone()));
                    }
                }
            });
            below(ui, found.len());
            ui.separator();
            let enter = at.is_some_and(is_free).then_some("Select");
            list_footer(ui, &self.count(found.len(), picks.len()), enter);
        });
        let memory = &mut ui.ctx_mut().memory;
        memory.data_insert(search_id, search);
        memory.data_insert(focus_id, clears);
        if let Some(pointed) = pointed {
            memory.data_insert(pointed_id, pointed);
        }
        if chosen.is_some() {
            Popup::close(ui, id);
        }
        // The field of a list that closed has the keys no more: Ctrl+Z must still undo.
        let field_id = id.with("field of the search");
        let is_open = Popup::is_open(ui, id);
        let memory = &mut ui.ctx_mut().memory;
        let last = memory.data_remove::<Id>(field_id);
        match field.or(last) {
            Some(field) if is_open => memory.data_insert(field_id, field),
            gone if gone.is_some() && memory.focused_widget == gone => memory.focused_widget = None,
            _ => {}
        }
        chosen
    }
}

/// Those that the search for `wanted`, in small letters, finds, with their places. One with it
/// in its name is before those that only have it in their words. Those of a group stay together.
fn found_in<'a, K>(picks: &'a [Pick<K>], wanted: &str) -> Vec<(usize, &'a Pick<K>)> {
    let has = |text: &str| text.to_lowercase().contains(wanted);
    let is_other = |pick: &Pick<K>| !has(&pick.name);
    let found = picks.iter().enumerate();
    let found = found.filter(|(_, pick)| has(&pick.name) || has(&pick.words) || has(&pick.group));
    let found: Vec<_> = found.collect();
    let mut groups: Vec<Vec<(usize, &Pick<K>)>> = Vec::new();
    for one in found {
        match groups.last_mut() {
            Some(group) if group[0].1.group == one.1.group => group.push(one),
            _ => groups.push(vec![one]),
        }
    }
    for group in &mut groups {
        group.sort_by_key(|(_, pick)| is_other(pick));
    }
    groups.sort_by_key(|group| is_other(group[0].1));
    groups.into_iter().flatten().collect()
}

/// A row that one can click, and whether that happened. `None` for one that is out
/// of sight: a scene can have thousands. Marked is the one that Enter takes: at first
/// that is the current one.
fn row(
    ui: &mut Ui,
    id: Id,
    widget: &str,
    name: &str,
    (is_current, is_marked): (bool, bool),
    is_free: bool,
) -> Option<(Rect, bool)> {
    let width = ui.available().width();
    let rect = ui.allocate(Vec2::new(width, ROW_H));
    let clip = ui.clip_rect();
    if rect.max.y < clip.min.y || rect.min.y > clip.max.y {
        return None;
    }
    ui.name_next(widget);
    let resp = ui.interact(id, rect);
    if let Some(node) = ui.record(id, WidgetKind::Selectable, name, rect) {
        node.checked = Some(is_current);
        node.enabled = is_free;
    }
    let style = ui.style();
    if is_marked {
        ui.painter().selected_row(rect, 3.0, &style);
    } else if resp.hovered {
        // Also one that is off: it is the one whose reason is told.
        ui.painter().hovered_row(rect, 3.0, &style);
    }
    Some((rect, resp.clicked && is_free))
}

fn nothing_row(ui: &mut Ui, id: Id, name: &str, marks: (bool, bool)) -> bool {
    let Some((rect, clicked)) = row(ui, id, name, name, marks, true) else {
        return false;
    };
    let palette = ui.style().palette;
    let color = match marks.0 || marks.1 {
        true => palette.selection_text,
        false => palette.text_secondary,
    };
    let x = rect.min.x + ROW_PAD;
    line_text(ui, x, rect, rect.max.x - ROW_PAD - x, name, color);
    clicked
}

/// The caption above those of one group.
pub(super) fn group_row(ui: &mut Ui, name: &str) {
    let width = ui.available().width();
    let rect = ui.allocate(Vec2::new(width, GROUP_H));
    let style = ui.style();
    let (font, dim) = (style.fonts.small, style.palette.text_secondary);
    let (name, mono) = (name.to_uppercase(), FontFamily::Mono);
    let size = ui.painter().measure_text_family(&name, font, None, mono);
    let at = Pos2::new(rect.min.x + ROW_PAD, rect.max.y - 3.0 - size.y);
    ui.painter().text_family(at, &name, font, dim, None, mono);
}

fn pick_row<K>(ui: &mut Ui, id: Id, pick: &Pick<K>, search: &str, marks: (bool, bool)) -> bool {
    let is_free = pick.blocked.is_none();
    let Some((rect, clicked)) = row(ui, id, &pick.widget, &pick.name, marks, is_free) else {
        return false;
    };
    if let Some(why) = pick.blocked.filter(|_| ui.contains_pointer(rect)) {
        show_tooltip_for(ui, rect, why);
    }
    let style = ui.style();
    let mut x = rect.min.x + ROW_PAD;
    let center = Pos2::new(x + ICON * 0.5, rect.center().y);
    match pick.picture {
        Picture::Icon(Some(icon)) => paint_icon(ui, icon, center, ICON, own_colors(false)),
        // Nothing to make room for.
        Picture::Icon(None) => x -= ICON + 8.0,
        Picture::Framed { image, icon, color } => framed(ui, center, image, icon, color),
    }
    x += ICON + 8.0;
    let mut end = rect.max.x - ROW_PAD;
    let font = style.fonts.small;
    // Why it cannot be picked, where that has room beside the name.
    let name_w = (ui
        .painter()
        .measure_text(&pick.name, style.fonts.body, None))
    .x;
    let why = pick.blocked.filter(|why| {
        let why_w = ui.painter().measure_text(why, font, None).x;
        x + name_w + 8.0 + why_w <= end
    });
    if let Some(note) = pick.note.as_deref().or(why) {
        // That is to be read whole.
        let room = match is_free {
            true => rect.width() * NOTE_PART,
            false => end - x - name_w - 8.0,
        };
        let shown = ui.painter().elide(note, font, room, Elide::End);
        let size = ui.painter().measure_text(&shown, font, None);
        let at = Pos2::new(end - size.x, rect.center().y - size.y * 0.5);
        let dim = style.palette.text_secondary;
        ui.painter().text(at, &shown, font, dim, None);
        end = at.x - 8.0;
    }
    let color = match marks.0 || marks.1 {
        true => style.palette.selection_text,
        false if !is_free => style.palette.text_disabled,
        false => style.palette.text,
    };
    found_text(ui, x, rect, end - x, &pick.name, search, color);
    clicked
}

/// The small picture of an asset in a line of text, [`FRAME`] wide.
pub(super) fn framed(
    ui: &mut Ui,
    center: Pos2,
    image: Option<TextureId>,
    icon: Option<TextureId>,
    color: Color,
) {
    let palette = ui.style().palette;
    let rect = Rect::from_center_size(center, Vec2::splat(FRAME));
    ui.painter().rect_filled(rect, 2.0, palette.window);
    ui.painter().rect_stroke(rect, 2.0, 1.0, palette.stroke);
    if let Some(texture) = image {
        ui.ctx_mut().paint.push(PaintCmd::Image {
            rect,
            uv_min: Pos2::new(0.0, 0.0),
            uv_max: Pos2::new(1.0, 1.0),
            tint: Color::WHITE,
            texture,
        });
    } else if let Some(icon) = icon {
        paint_icon(ui, icon, center, ICON, own_colors(false));
    }
    let edge = Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - 2.0), rect.max);
    ui.painter().rect_filled(edge, 0.0, color);
}

/// One line of text in the middle of `rect`, cut to `room` at its end.
pub(super) fn line_text(ui: &mut Ui, x: f32, rect: Rect, room: f32, text: &str, color: Color) {
    cut_text(ui, x, rect, room, text, "", color, Elide::End);
}

/// The same for a name, which is cut in the middle: the ends of long ones tell them apart.
pub(super) fn name_text(ui: &mut Ui, x: f32, rect: Rect, room: f32, text: &str, color: Color) {
    found_text(ui, x, rect, room, text, "", color);
}

/// A name in which what somebody typed in a `search` is marked, see [`marked_text`].
pub(super) fn found_text(
    ui: &mut Ui,
    x: f32,
    rect: Rect,
    room: f32,
    text: &str,
    search: &str,
    color: Color,
) {
    cut_text(ui, x, rect, room, text, search, color, Elide::Middle);
}

fn cut_text(
    ui: &mut Ui,
    x: f32,
    rect: Rect,
    room: f32,
    text: &str,
    search: &str,
    color: Color,
    cut: Elide,
) {
    let font = ui.style().fonts.body;
    let shown = ui.painter().elide(text, font, room, cut);
    let height = ui.painter().measure_text(&shown, font, None).y;
    let at = Pos2::new(x, rect.center().y - height * 0.5);
    marked_text(ui, at, &shown, search, font, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_breaks_between_its_words() {
        let parts = |name: &'static str, most| name.split_at(break_at(name, most));
        assert_eq!(parts("Alpha_Body_MAT", 12), ("Alpha_Body_", "MAT"));
        // Half a line would be empty.
        assert_eq!(parts("A_Bodymaterial", 10), ("A_Bodymate", "rial"));
        assert_eq!(parts("Bodymaterial", 8), ("Bodymate", "rial"));
    }

    #[test]
    fn a_name_is_found_before_words_and_groups_stay_together() {
        let pick = |group: &str, name: &str, words: &str| Pick {
            key: (),
            name: name.into(),
            note: None,
            picture: Picture::Icon(None),
            widget: name.into(),
            words: words.into(),
            group: group.into(),
            blocked: None,
        };
        let picks = [
            pick("Look", "Camera", "sees the light"),
            pick("Lights", "Sun", "a light"),
            pick("Lights", "Point Light", ""),
            pick("Other", "Collider", ""),
        ];
        let names = |wanted: &str| {
            let found = found_in(&picks, wanted).into_iter();
            found.map(|(_, it)| it.name.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(names("light"), ["Point Light", "Sun", "Camera"]);
        assert_eq!(names(""), ["Camera", "Sun", "Point Light", "Collider"]);
    }
}
