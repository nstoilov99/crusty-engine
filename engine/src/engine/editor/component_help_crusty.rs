//! The help on components, which F1 opens: what each is for, and what its fields mean. All
//! of it comes from their descriptions, and so from the doc comments in the code.

use std::collections::HashMap;

use crusty_gui::context::CursorIcon;
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers, Shortcut};
use crusty_gui::math::{Color, Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    decimals_of, format_number, marked_text_family, unit_suffix, with_unit_of, Button, EmptyState,
    ScrollArea, SearchField, Window,
};
use glam::Quat;
use schema::{Angle, Case, Field, Kind, Name, Shape, Step, Type, Value};

use super::component_looks::icon_of;
use super::icons::{own_colors, paint_icon};
use super::inspector_panel::quaternion_to_euler_degrees;
use super::menu_bar::MenuAction;
use super::pick_list::{found_text, group_row, line_text, GROUP_H};
use super::row_layout::{in_words, label_of, sentence};
use super::rows::{field_label, numbers};
use super::settings_crusty::PAGE_TITLE;
use crate::engine::ecs::{ComponentRegistry, ComponentType};

const SIZE: Vec2 = Vec2::new(720.0, 600.0);
/// In a small window of the editor, which it would hide.
const SMALL_SIZE: Vec2 = Vec2::new(640.0, 520.0);
/// Between the window and the edges of the panels that it opens over.
const AROUND: f32 = 24.0;
/// Between the window and the Inspector.
const BESIDE: f32 = 8.0;
/// From the top of the page to the field that it was opened for.
const LANDS: f32 = 12.0;
/// The band at the top of a page that says which field the text below it is in.
const PARENT_H: f32 = 24.0;
/// After the last row of the list.
const LIST_END: f32 = 24.0;
const MIN_SIZE: Vec2 = Vec2::new(460.0, 240.0);
const LIST_W: f32 = 224.0;
const ROW_H: f32 = 24.0;
/// A field that is inside of another one: that is told in a second line.
const TALL_ROW_H: f32 = 38.0;
/// The way to the keyboard shortcuts, below the list.
const SHORTCUTS_H: f32 = 36.0;
const PAD: f32 = 16.0;
/// What a link has to hit.
const LINK_H: f32 = 24.0;
/// At the bottom of a page that goes on.
const FADE_H: f32 = 16.0;
/// A field of a field is this much further right.
const INDENT: f32 = 16.0;
const TITLE_H: f32 = 40.0;
/// The name of a group of fields: larger than the fields under it.
const GROUP: f32 = 14.0;
/// What is read: the names of the fields and what they are for.
const TEXT: f32 = 13.0;
/// A way back or forward again, before the title.
const WAY: f32 = 24.0;
/// What a search without a result says, right below it.
const NOTHING_H: f32 = 136.0;
/// Around the search, above the list.
const SEARCH_PAD: f32 = 8.0;
/// Below the line under the name of a component that says what it is for.
const ABOUT_GAP: f32 = 8.0;

/// The page that is open, or was last.
#[derive(Default)]
pub struct ComponentHelp {
    is_open: bool,
    component: Option<Name>,
    /// The field that it was opened for. Empty: for the component.
    field: Vec<Step>,
    /// It is not in view yet.
    goes_there: bool,
    /// How far the page scrolls to show that field, once it was drawn.
    place: Option<f32>,
    /// What the list is searched for: a component or a field.
    search: String,
    /// The search takes the keyboard in the next frame, for typing and for
    /// the arrow keys.
    takes_keys: bool,
    /// What is typed is nowhere: the page has no field that is marked.
    finds_nothing: bool,
    /// The search has the keyboard now.
    has_keys: bool,
    /// The pages that led here, and those that Back left: a link, a row or F1
    /// leads on, and Back comes home.
    back: Vec<(Name, Vec<Step>)>,
    forward: Vec<(Name, Vec<Step>)>,
    /// The page that was open before the search went to what it found: one of the way back
    /// once something is chosen.
    before_search: Option<(Name, Vec<Step>)>,
    /// The field that the Inspector is asked to show. It takes this.
    pub(super) shows_in_panel: Option<(Name, Vec<Step>)>,
}

impl ComponentHelp {
    /// The field that the page marks. That of a case that is in use is the choice above it.
    fn asked(&self) -> &[Step] {
        match self.field.split_last() {
            _ if self.finds_nothing => &[],
            Some((Step::Case(_), choice)) => choice,
            _ => &self.field[..],
        }
    }

    /// Opens the page of `component` where it is about the field at `path`. A path that
    /// ends in a case is about the choice above it, which has that case now.
    pub fn show(&mut self, component: Name, path: &[Step]) {
        self.search.clear();
        self.takes_keys = true;
        self.visit(component, path);
    }

    /// Goes on to another page, and keeps this one for the way back.
    fn visit(&mut self, component: Name, path: &[Step]) {
        let left = [self.before_search.take(), self.page()];
        self.go_to(component, path);
        for page in left.into_iter().flatten() {
            let is_open = Some(&page) == self.page().as_ref();
            if !is_open && self.back.last() != Some(&page) {
                self.back.push(page);
                self.forward.clear();
            }
        }
    }

    fn page(&self) -> Option<(Name, Vec<Step>)> {
        let component = self.component.clone()?;
        Some((component, self.field.clone()))
    }

    /// Shows what the search found while somebody types.
    fn preview(&mut self, component: Name, path: &[Step]) {
        self.before_search = self.before_search.take().or_else(|| self.page());
        self.go_to(component, path);
    }

    /// Back to the page before this one, or forward again to the one that Back left.
    fn step(&mut self, back: bool) {
        if let Some(page) = self.before_search.take() {
            if Some(&page) != self.page().as_ref() {
                self.back.push(page);
            }
        }
        let (from, to) = match back {
            true => (&mut self.back, &mut self.forward),
            false => (&mut self.forward, &mut self.back),
        };
        let Some((component, field)) = from.pop() else {
            return;
        };
        if let Some(now) = self.component.clone() {
            to.push((now, std::mem::take(&mut self.field)));
        }
        self.go_to(component, &field);
        // A page that was open at no field is where it was left.
        self.goes_there = !self.field.is_empty();
    }

    /// The same, without a way back: for what the search and the arrow keys go through.
    fn go_to(&mut self, component: Name, path: &[Step]) {
        // One item of a list is as good as another.
        let is_named = |step: &&Step| matches!(step, Step::Field(_) | Step::Case(_));
        self.is_open = true;
        self.component = Some(component);
        self.field = path.iter().filter(is_named).cloned().collect();
        self.goes_there = true;
        self.place = None;
    }

    /// Closes it, or opens it where it was. The first time: at the first component.
    pub fn toggle(&mut self) {
        self.is_open = !self.is_open;
        self.takes_keys = self.is_open;
    }

    pub fn open(&mut self) {
        self.is_open = true;
        self.takes_keys = true;
    }

    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// It was opened for something that it has not shown yet.
    pub fn is_asked(&self) -> bool {
        self.is_open && self.goes_there
    }
}

/// A row of the list: a component, or a field of one that the search found.
struct Entry<'a> {
    ty: &'a Type,
    /// Empty for the component itself.
    path: Vec<Step>,
    label: String,
    /// Of a field: what it is in, as `Shape › Capsule`.
    within: String,
}

impl Entry<'_> {
    fn height(&self) -> f32 {
        match self.within.is_empty() {
            true => ROW_H,
            false => TALL_ROW_H,
        }
    }
}

/// The fields of `ty` and of what is in them whose name has `wanted` in it, which is in
/// lower case.
fn fields_with<'a>(ty: &'a Type, wanted: &str) -> Vec<Entry<'a>> {
    fn walk<'a>(
        ty: &'a Type,
        fields: &[Field],
        wanted: &str,
        path: &mut Vec<Step>,
        within: &mut Vec<String>,
        found: &mut Vec<Entry<'a>>,
    ) {
        for field in fields.iter().filter(|field| !field.is_flagged_hidden()) {
            let label = field_label(field);
            path.push(Step::Field(field.key.clone()));
            if label.to_lowercase().contains(wanted) {
                found.push(Entry {
                    ty,
                    path: path.clone(),
                    label: label.clone(),
                    within: within.join(" \u{203a} "),
                });
            }
            within.push(label);
            match inner_type(&field.kind).map(|inner| &inner.shape) {
                Some(Shape::Struct(inner)) => walk(ty, inner, wanted, path, within, found),
                Some(Shape::Choice(choice)) => {
                    for case in &choice.cases {
                        path.push(Step::Case(case.key.clone()));
                        within.push(sentence(&case.key));
                        walk(ty, &case.fields, wanted, path, within, found);
                        within.pop();
                        path.pop();
                    }
                }
                None => {}
            }
            within.pop();
            path.pop();
        }
    }
    let mut found = Vec::new();
    walk(
        ty,
        ty.fields(),
        wanted,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut found,
    );
    found
}

/// The type whose fields or cases are the inside of a field of `kind`.
fn inner_type(kind: &Kind) -> Option<&Type> {
    match kind {
        Kind::Optional(inner) | Kind::List(inner) | Kind::Array(inner, _) | Kind::Map(inner) => {
            inner_type(inner)
        }
        Kind::Type(ty) => Some(ty),
        _ => None,
    }
}

/// The rows of the list by group. Without a search: every component. With one: the
/// components that it finds by name, and below each component the fields it finds.
fn entries<'a>(registry: &'a ComponentRegistry, search: &str) -> Vec<(&'a str, Vec<Entry<'a>>)> {
    let wanted = search.trim().to_lowercase();
    let mut groups: Vec<(&str, Vec<Entry>)> = Vec::new();
    for component in registry.iter() {
        let ty: &Type = component.ty;
        let label = label_of(&ty.key);
        let fields = match wanted.is_empty() {
            true => Vec::new(),
            false => fields_with(ty, &wanted),
        };
        let by_name = label.to_lowercase().contains(&wanted);
        if !by_name && fields.is_empty() {
            continue;
        }
        let own = Entry {
            ty,
            path: Vec::new(),
            label,
            within: String::new(),
        };
        let rows = [own].into_iter().chain(fields);
        match groups.iter_mut().find(|(group, _)| *group == &*ty.group) {
            Some((_, all)) => all.extend(rows),
            None => groups.push((&ty.group, rows.collect())),
        }
    }
    groups
}

/// Where the window opens: `area` is where the panels are, so that the toolbar stays free, and
/// `inspector` is the panel that it explains.
pub struct HelpPlace {
    pub area: Rect,
    pub inspector: Option<Rect>,
}

impl HelpPlace {
    /// Beside the Inspector, at its left: what is explained stays in view. At its right where
    /// there is more room, and in the middle of the panels without one.
    fn rect(&self) -> Rect {
        let area = self.area.shrink(AROUND);
        let (mut from, mut to) = (area.min.x, area.max.x);
        let mut is_left = false;
        if let Some(inspector) = self.inspector {
            is_left = inspector.min.x - from >= to - inspector.max.x;
            match is_left {
                true => to = inspector.min.x - BESIDE,
                false => from = inspector.max.x + BESIDE,
            }
        }
        let most = match area.height() < SIZE.y {
            true => SMALL_SIZE,
            false => SIZE,
        };
        let width = most.x.min((to - from).max(MIN_SIZE.x));
        let size = Vec2::new(width, most.y.min(area.height()));
        let x = match self.inspector {
            Some(_) if is_left => to - width,
            Some(_) => from,
            None => area.center().x - width * 0.5,
        };
        let y = area.center().y - size.y * 0.5;
        Rect::from_min_size(Pos2::new(x.round(), y.round()), size)
    }
}

/// The window with the list of all components, and the page of one. `now`: the component of
/// that kind that the selected entity has, whose values the page says beside the defaults, and
/// the name of that entity.
/// Returns what somebody asks for: the keyboard shortcuts, or the commands with these words.
pub fn component_help_window(
    ui: &mut Ui,
    help: &mut ComponentHelp,
    registry: &ComponentRegistry,
    icons: &HashMap<String, TextureId>,
    place: HelpPlace,
    now: impl Fn(&ComponentType) -> Option<(Value, String)>,
) -> MenuAction {
    if !help.is_open {
        return MenuAction::None;
    }
    let is_known = |key: &Name| registry.get(key).is_some();
    if !help.component.as_ref().is_some_and(is_known) {
        help.component = registry.iter().next().map(|it| it.ty.key.clone());
    }
    let mut is_open = true;
    let place = place.rect();
    let mut asks = MenuAction::None;
    let alt = |ui: &mut Ui, key| {
        let keys = Shortcut::new(Modifiers::ALT, key);
        ui.ctx_mut().input.consume_shortcut(keys)
    };
    if alt(ui, Key::ArrowLeft) {
        help.step(true);
    } else if alt(ui, Key::ArrowRight) {
        help.step(false);
    }
    let Some(ty) = help.component.as_ref().and_then(|key| registry.get(key)) else {
        return MenuAction::None;
    };
    let (now, object) = now(ty).unzip();
    let ty = ty.ty;
    Window::new("Component Help")
        .open(&mut is_open)
        .default_pos(place.min)
        .default_size(place.size())
        .min_size(MIN_SIZE)
        .collapsible(false)
        .show(ui, |ui| {
            let pad = ui.style().spacing.padding;
            let room = ui.available();
            let room = Rect::from_min_max(
                Pos2::new(room.min.x - pad, room.min.y - pad),
                Pos2::new(room.max.x + pad, room.max.y + pad),
            );
            let middle = room.min.x + LIST_W;
            let list = Rect::from_min_max(room.min, Pos2::new(middle, room.max.y));
            let page = Rect::from_min_max(Pos2::new(middle + 1.0, room.min.y), room.max);
            let style = ui.style();
            let palette = style.palette;
            // Inside the edge of the window, which its fill would hide.
            let edge = style.metrics.border;
            let fill = Rect::from_min_max(
                Pos2::new(list.min.x + edge, list.min.y),
                Pos2::new(list.max.x, list.max.y - edge),
            );
            let corner = Rounding {
                sw: style.rounding.panel.sw,
                ..Rounding::ZERO
            };
            ui.painter().rect_filled(fill, corner, palette.window);
            let (from, to) = (Pos2::new(middle, room.min.y), Pos2::new(middle, room.max.y));
            ui.painter().line_segment(from, to, 1.0, palette.stroke);
            let foot =
                Rect::from_min_max(Pos2::new(list.min.x, list.max.y - SHORTCUTS_H), list.max);
            let list = Rect::from_min_max(list.min, Pos2::new(list.max.x, foot.min.y));
            let chosen = component_list(ui, list, help, ty, registry, icons, &mut asks);
            if shortcuts_button(ui, foot) {
                asks = MenuAction::OpenKeyboardShortcuts;
            }
            // The pointer may still be on what F1 was pressed over.
            if help.has_keys && !ui.ctx().input.pointer_in(room) {
                ui.ctx_mut().hold_tooltips();
            }
            component_page(
                ui,
                page,
                help,
                // Nothing to show there for words that are nowhere.
                (
                    ty,
                    now.as_ref(),
                    object.as_deref().filter(|_| !help.finds_nothing),
                ),
                registry,
                icons,
            );
            match chosen {
                Some((component, path, Goes::Chosen)) => help.visit(component, &path),
                Some((component, path, Goes::Found)) => help.preview(component, &path),
                Some((component, path, Goes::Past)) => help.go_to(component, &path),
                None => {}
            }
        });
    help.is_open = is_open;
    asks
}

/// The keys of the editor are explained elsewhere: the way there.
fn shortcuts_button(ui: &mut Ui, foot: Rect) -> bool {
    let style = ui.style();
    let line = Pos2::new(foot.max.x, foot.min.y);
    ui.painter()
        .line_segment(foot.min, line, 1.0, style.palette.stroke);
    let button = Button::new("Keyboard Shortcuts\u{2026}");
    let size = button.desired_size(ui);
    let at = Pos2::new(foot.min.x + SEARCH_PAD, foot.center().y - size.y * 0.5);
    ui.name_next("keyboard shortcuts");
    button.at(Rect::from_min_size(at, size)).show(ui).clicked
}

/// How the list goes to a row.
#[derive(Clone, Copy)]
enum Goes {
    /// A click or Enter, which Back leads back from.
    Chosen,
    /// What is typed finds it.
    Found,
    /// The arrow keys.
    Past,
}

/// The search and, below it, the components by their groups. Returns the row that was
/// clicked, or that a key or the search went to.
fn component_list(
    ui: &mut Ui,
    rect: Rect,
    help: &mut ComponentHelp,
    current: &Type,
    registry: &ComponentRegistry,
    icons: &HashMap<String, TextureId>,
    asks: &mut MenuAction,
) -> Option<(Name, Vec<Step>, Goes)> {
    let options = UiOptions {
        padding: Vec2::new(0.0, SEARCH_PAD),
        spacing: 0.0,
    };
    let id = Id::new("component_help_list");
    let mut chosen = None;
    ui.run_at(rect, Direction::TopDown, id, options, |ui| {
        let before = help.search.clone();
        let keys = ui.horizontal(|ui| {
            ui.add_space(SEARCH_PAD);
            let width = ui.available_size().x - SEARCH_PAD;
            let focus = std::mem::take(&mut help.takes_keys);
            SearchField::new(&mut help.search, "Search components and fields")
                .width(width)
                .request_focus(focus)
                .show(ui)
        });
        ui.add_space(SEARCH_PAD - 2.0);
        help.has_keys = keys.focused;
        let groups = entries(registry, &help.search);
        help.finds_nothing = groups.is_empty();
        if groups.is_empty() {
            let size = Vec2::new(ui.available_size().x, NOTHING_H);
            let rest = ui.allocate(size);
            nothing_found(ui, rest, help);
            // They may be the name of a command, or of an entity.
            let button = Button::new("Search Commands");
            let size = button.desired_size(ui);
            let at = Pos2::new(rest.center().x - size.x * 0.5, rest.max.y - 10.0);
            ui.name_next("search commands");
            if button.at(Rect::from_min_size(at, size)).show(ui).clicked {
                *asks = MenuAction::SearchCommands(help.search.trim().to_string());
            }
            return;
        }
        let rows = || groups.iter().flat_map(|(_, rows)| rows);
        // The row that is open, or else that of its component.
        let of_current = |row: &Entry| row.ty.key == current.key;
        let open = rows()
            .position(|row| of_current(row) && row.path == help.field)
            .or_else(|| rows().position(of_current));
        // What is typed goes to the first field that it finds, and to a component if
        // it finds no field: the answer shows while it is typed. Up and down go
        // through the rows, and Enter chooses the one that is open.
        let typed = help.search != before && !help.search.trim().is_empty();
        let found = || rows().position(|row| !row.path.is_empty()).unwrap_or(0);
        let step = i32::from(keys.nav_down) - i32::from(keys.nav_up);
        let to = match (open, step) {
            _ if typed => Some(found()),
            (open, 0) => keys.submitted.then(|| open.unwrap_or_else(found)),
            (None, _) => Some(0),
            (Some(open), step) => Some(open.saturating_add_signed(step as isize)),
        };
        if let Some(row) = to.and_then(|to| rows().nth(to.min(rows().count() - 1))) {
            let goes = match typed {
                _ if keys.submitted => Goes::Chosen,
                true => Goes::Found,
                false => Goes::Past,
            };
            chosen = Some((row.ty.key.clone(), row.path.clone(), goes));
        }
        // Enter took the keyboard from the search: the arrow keys go on from there.
        help.takes_keys |= keys.submitted;
        // With room for the scroll bar also while there is none: a row is as wide
        // with a search as without.
        let heights = || {
            groups.iter().flat_map(|(_, rows)| {
                let rows = rows.iter().map(|row| (row.height(), true));
                [(GROUP_H, false)].into_iter().chain(rows)
            })
        };
        let room = whole_rows(heights(), ui.available_size().y);
        let only = || heights().map(|(height, _)| height);
        let total: f32 = only().sum();
        // So that the end of the list also begins with a whole row.
        let last = whole_from(only(), (total, total), room);
        let list_end = (last + room - total).max(if last > 0.0 { LIST_END } else { 0.0 });
        let mut area = ScrollArea::new(room)
            .auto_shrink(false)
            .keep_gutter()
            .inset(0.0)
            .spacing(0.0);
        if let Some(open) = open.filter(|_| help.goes_there) {
            // Above it: the rows before it, and the caption of each group up to its own.
            let mut before = 0;
            let captions = groups.iter().take_while(|(_, rows)| {
                let is_above = before <= open;
                before += rows.len();
                is_above
            });
            let above: f32 = rows().take(open).map(Entry::height).sum();
            let top = captions.count() as f32 * GROUP_H + above;
            let from = whole_from(only(), (top, top + TALL_ROW_H), room);
            // And what stands right before it.
            let starts = only().scan(0.0, |end, height| {
                let start = *end;
                *end += height;
                Some(start)
            });
            let before = starts.take_while(|start| *start < top).last();
            area = area.reveal(before.unwrap_or(0.0), from + room);
        }
        ui.named("components", |ui| {
            area.show(ui, |ui| {
                let mut place = 0;
                for (group, rows) in &groups {
                    group_row(ui, group);
                    for row in rows {
                        if entry_row(ui, row, open == Some(place), &help.search, icons) {
                            chosen = Some((row.ty.key.clone(), row.path.clone(), Goes::Chosen));
                            // The click took the keyboard from the search.
                            help.takes_keys = true;
                        }
                        place += 1;
                    }
                }
                ui.allocate(Vec2::new(1.0, list_end));
            })
        });
    });
    chosen
}

/// Where the list is scrolled to for the row from `top` to `bottom`: what comes before it is in
/// view too, and the first thing in view is a whole row. `heights` are those of all rows and
/// captions, and `room` that of the view.
fn whole_from(heights: impl Iterator<Item = f32>, (top, bottom): (f32, f32), room: f32) -> f32 {
    let mut start = 0.0;
    for height in heights {
        if start + room >= bottom || start + height > top {
            break;
        }
        start += height;
    }
    start
}

/// As much of `room` as the list fills with whole rows, so that it does not open with a part of
/// one. `rows`: the height of each, and whether the list may end with it: not with a caption.
fn whole_rows(rows: impl Iterator<Item = (f32, bool)>, room: f32) -> f32 {
    let (mut end, mut whole) = (0.0, 0.0);
    for (height, may_end) in rows {
        end += height;
        if end > room {
            return whole;
        }
        if may_end {
            whole = end;
        }
    }
    room
}

/// A component with its icon, or a field that the search found with what it is in.
fn entry_row(
    ui: &mut Ui,
    entry: &Entry,
    is_open: bool,
    search: &str,
    icons: &HashMap<String, TextureId>,
) -> bool {
    let style = ui.style();
    let row = ui.allocate(Vec2::new(ui.available_size().x, entry.height()));
    let component = label_of(&entry.ty.key);
    let is_field = !entry.path.is_empty();
    let name = match is_field {
        false => component,
        true if entry.within.is_empty() => format!("{component} \u{203a} {}", entry.label),
        true => format!(
            "{component} \u{203a} {} \u{203a} {}",
            entry.within, entry.label
        ),
    };
    let id = Id::new("component_help_row").with(name.as_str());
    ui.name_next(&name);
    let response = ui.interact(id, row);
    if let Some(node) = ui.record(id, WidgetKind::Selectable, &name, row) {
        node.checked = Some(is_open);
    }
    // The line of the window is at its left edge.
    let inside = Pos2::new(row.min.x + style.metrics.border, row.min.y);
    let inside = Rect::from_min_max(inside, row.max);
    if is_open {
        ui.painter().selected_row(inside, 0.0, &style);
    } else if response.hovered {
        ui.painter().hovered_row(inside, 0.0, &style);
    }
    let color = match is_open {
        true => style.palette.selection_text,
        false => style.palette.text,
    };
    let x = row.min.x + 40.0;
    let room = row.max.x - x - 6.0;
    if !is_field {
        if let Some(&icon) = icons.get(icon_of(&entry.ty.key)) {
            let center = Pos2::new(row.min.x + 26.0, row.center().y);
            paint_icon(ui, icon, center, 16.0, own_colors(false));
        }
        found_text(ui, x, row, room, &entry.label, search, color);
        return response.clicked;
    }
    if entry.within.is_empty() {
        found_text(ui, x, row, room, &entry.label, search, color);
        return response.clicked;
    }
    let middle = row.center().y;
    let line =
        |top: f32| Rect::from_min_size(Pos2::new(row.min.x, top), Vec2::new(row.width(), 16.0));
    let top = line(middle - 16.0);
    found_text(ui, x, top, room, &entry.label, search, color);
    let dim = style.palette.text_secondary;
    line_text(ui, x, line(middle), room, &entry.within, dim);
    response.clicked
}

/// In place of the list, when the search finds no component and no field. The page stays.
fn nothing_found(ui: &mut Ui, rect: Rect, help: &mut ComponentHelp) {
    let none = EmptyState::nothing_matches(&help.search)
        .hint("Only components and their fields are explained here.");
    let cleared = none.show(ui, rect);
    if cleared {
        help.search.clear();
        help.takes_keys = true;
    }
}

fn component_page(
    ui: &mut Ui,
    rect: Rect,
    help: &mut ComponentHelp,
    (ty, now, object): (&Type, Option<&Value>, Option<&str>),
    registry: &ComponentRegistry,
    icons: &HashMap<String, TextureId>,
) {
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let mut clicked = None;
    let ways = [!help.back.is_empty(), !help.forward.is_empty()];
    // Each page has its own place to scroll to.
    let id = Id::new("component_help_page").with(&*ty.key);
    ui.run_at(rect, Direction::TopDown, id, options, |ui| {
        // It stays in view, whichever field the page is at.
        let is_whole = page_title(ui, (ty, object), registry, icons, ways, &mut clicked);
        let height = ui.available_size().y;
        let page_top = ui.cursor().y;
        let asked = &help.asked().to_vec()[..];
        let mut area = ScrollArea::new(height)
            .auto_shrink(false)
            .keep_gutter()
            .inset(0.0)
            .spacing(0.0);
        if help.goes_there {
            if let Some(place) = help.place {
                area = area.reveal(place, place + height);
                help.goes_there = false;
            } else if help.field.is_empty() {
                area = area.reveal(0.0, height);
                help.goes_there = false;
            }
        }
        let mut place = None;
        let mut is_in_view = false;
        let mut parent = None;
        let mut goes_on = false;
        ui.named("page", |ui| {
            area.show(ui, |ui| {
                let top = ui.cursor().y;
                let mut page = Page {
                    search: &help.search,
                    asked,
                    used: &help.field,
                    now,
                    path: Vec::new(),
                    names: Vec::new(),
                    rows: Vec::new(),
                    place: None,
                    group: None,
                    case: None,
                    left: ui.cursor().x + PAD,
                    right: ui.available().max.x - 4.0,
                };
                ui.add_space(4.0);
                page.component(ui, ty, is_whole);
                let asked = match (page.place, page.case) {
                    // The case in use if the page is too short for both.
                    (Some((from, _)), Some((case, end))) => match end - from > height - PAD {
                        true => Some((case, end)),
                        false => Some((from, end)),
                    },
                    (field, _) => field,
                };
                // The page of a link and of F1 may show it already.
                let covered = if top < page_top { PARENT_H } else { 0.0 };
                let end = ui.cursor().y - top;
                goes_on = top + end > page_top + height + 1.0;
                // What is under the fade cannot be read.
                let faded = if goes_on { FADE_H } else { 0.0 };
                let view = [page_top + covered, page_top + height - faded];
                // One looks for it at the top.
                let third = height / 3.0;
                is_in_view =
                    asked.is_some_and(|it| is_within(it, view) && it.0 <= page_top + third);
                // From the name of what it is in, if both have room. Else close to the top, and
                // below the band that has that name then.
                place = asked.map(|(y, end)| match page.group {
                    Some(group) if y - group <= third - LANDS && end - group <= height - PAD => {
                        group - LANDS - top
                    }
                    Some(_) => y - LANDS - PARENT_H - top,
                    None => y - LANDS - top,
                });
                // So long that also the last one can be at the top.
                let rest = place.map_or(0.0, |place| height - (end - place));
                ui.allocate(Vec2::new(1.0, rest.max(PAD)));
                parent = page.parent_in([page_top, page_top + height]);
            })
        });
        if let Some(parent) = parent {
            let band = Rect::from_min_max(
                Pos2::new(rect.min.x, page_top),
                Pos2::new(rect.max.x - ScrollArea::GUTTER, page_top + PARENT_H),
            );
            parent_band(ui, band, &parent);
        }
        if goes_on {
            let ground = ui.style().palette.elevated;
            let fade = Rect::from_min_max(
                Pos2::new(rect.min.x, page_top + height - FADE_H),
                Pos2::new(rect.max.x - ScrollArea::GUTTER, page_top + height),
            );
            ui.painter()
                .gradient_v(fade, ground.with_alpha(0.0), ground);
        }
        // A field that the page does not have.
        help.goes_there &= place.is_some() && !is_in_view;
        help.place = place;
    });
    match clicked {
        Some(TitleClick::Link(component)) => help.visit(component, &[]),
        Some(TitleClick::Back) => help.step(true),
        Some(TitleClick::Forward) => help.step(false),
        Some(TitleClick::ShowInPanel) => {
            help.shows_in_panel = Some((ty.key.clone(), help.asked().to_vec()));
        }
        None => {}
    }
}

/// Whether all of a field is in view, or as much of it as there is room for.
fn is_within((from, to): (f32, f32), [top, bottom]: [f32; 2]) -> bool {
    from >= top && to.min(from + bottom - top) <= bottom
}

/// What a click in the title of a page asks for.
enum TitleClick {
    /// The field of the page, in the Inspector.
    ShowInPanel,
    /// The page of a component that the text names.
    Link(Name),
    Back,
    Forward,
}

/// Over the top of a page that is scrolled into a field with fields of its
/// own: the name of that field, which is out of view.
fn parent_band(ui: &mut Ui, band: Rect, parent: &str) {
    let style = ui.style();
    let palette = style.palette;
    ui.painter().rect_filled(band, 0.0, palette.elevated);
    // As the name of a field on the page, which it is: over what is below it.
    let (font, medium) = (TEXT, FontFamily::Medium);
    let size = ui.painter().measure_text_family(parent, font, None, medium);
    let at = Pos2::new(band.min.x + PAD, band.center().y - size.y * 0.5);
    ui.painter()
        .text_family(at, parent, font, palette.text, None, medium);
    let line = band.max.y - 0.5;
    let (from, to) = (Pos2::new(band.min.x, line), Pos2::new(band.max.x, line));
    ui.painter().line_segment(from, to, 1.0, palette.stroke);
}

/// A word of the line under the name of a component, where it stands, and the
/// component that it names a part of.
struct AboutWord<'a> {
    text: &'a str,
    at: Vec2,
    width: f32,
    link: Option<&'a Name>,
    /// Which part of the text it is of: the words of one name have the same.
    run: usize,
}

/// The words of `about` in lines no wider than `room`. Where it names another
/// component, those words lead to its page. Also returns the height of all lines.
fn about_words<'a>(
    ui: &mut Ui,
    about: &'a str,
    room: f32,
    others: &'a [(String, Name)],
) -> (Vec<AboutWord<'a>>, f32) {
    let font = TEXT;
    let space = ui.painter().measure_text("a a", font, None).x
        - ui.painter().measure_text("aa", font, None).x;
    let line_h = ui.painter().measure_text("Ag", font, None).y;
    // The parts of the text that are the name of a component, and those between.
    let mut runs: Vec<(&str, Option<&Name>)> = Vec::new();
    let mut rest = about;
    while !rest.is_empty() {
        let named = |(label, key): &'a (String, Name)| {
            let at = rest.match_indices(label.as_str()).find(|(at, _)| {
                let is_letter = |c: char| c.is_alphanumeric();
                let before = rest[..*at].chars().next_back().is_some_and(is_letter);
                let after = rest[at + label.len()..]
                    .chars()
                    .next()
                    .is_some_and(is_letter);
                !before && !after
            })?;
            Some((at.0, label.len(), key))
        };
        // The first, and of two that begin together the longer.
        let first = others
            .iter()
            .filter_map(named)
            .min_by_key(|it| (it.0, usize::MAX - it.1));
        let Some((at, len, key)) = first else {
            runs.push((rest, None));
            break;
        };
        runs.push((&rest[..at], None));
        runs.push((&rest[at..at + len], Some(key)));
        rest = &rest[at + len..];
    }
    let mut words = Vec::new();
    let mut at = Vec2::ZERO;
    for (run, (part, link)) in runs.into_iter().enumerate() {
        for text in part.split(' ').filter(|it| !it.is_empty()) {
            let width = ui.painter().measure_text(text, font, None).x;
            // A sign after a name stays with it.
            let joins = text.starts_with(|c: char| ",.;:)".contains(c)) && at.x > 0.0;
            if joins {
                at.x -= space;
            } else if at.x > 0.0 && at.x + width > room {
                at = Vec2::new(0.0, at.y + line_h);
            }
            let word = AboutWord {
                text,
                at,
                width,
                link,
                run,
            };
            words.push(word);
            at.x += width + space;
        }
    }
    let height = if words.is_empty() { 0.0 } else { at.y + line_h };
    (words, height)
}

/// The name of the component, the `object` that has the values on the page, and, below it, what
/// it is for in a line. Returns whether
/// that line is all there is to say. Before the name are the two arrows, which are off
/// without a way back or forward (`ways`). `clicked` is what was asked for here: an arrow, or
/// the component whose name in that line was clicked.
fn page_title(
    ui: &mut Ui,
    (ty, object): (&Type, Option<&str>),
    registry: &ComponentRegistry,
    icons: &HashMap<String, TextureId>,
    ways: [bool; 2],
    clicked: &mut Option<TitleClick>,
) -> bool {
    let style = ui.style();
    let palette = style.palette;
    let about = ty.help.split('\n').find(|it| !it.is_empty()).unwrap_or("");
    let font = TEXT;
    let others = registry.iter().filter(|it| it.ty.key != ty.key);
    let others: Vec<(String, Name)> = others
        .map(|it| (label_of(&it.ty.key), it.ty.key.clone()))
        .collect();
    // In as many lines as it needs: help does not cut its own text.
    let room = ui.available_size().x - 2.0 * PAD;
    let (words, about_h) = about_words(ui, about, room, &others);
    let height = match about.is_empty() {
        true => TITLE_H,
        false => TITLE_H + about_h + ABOUT_GAP,
    };
    let row = ui.allocate(Vec2::new(ui.available_size().x, height));
    let mut x = row.min.x + PAD;
    let middle = row.min.y + TITLE_H * 0.5 + 2.0;
    let arrows = [
        ("arrow-left", "back", "Back (Alt+Left)", TitleClick::Back),
        (
            "arrow-right",
            "forward",
            "Forward (Alt+Right)",
            TitleClick::Forward,
        ),
    ];
    // From the edge of the text below, as far as the picture of the arrow goes.
    x -= 4.0;
    for ((icon, name, tip, does), is_there) in arrows.into_iter().zip(ways) {
        let rect = Rect::from_center_size(Pos2::new(x + WAY * 0.5, middle), Vec2::splat(WAY));
        let palette = ui.style().palette;
        let tint = if is_there {
            palette.text
        } else {
            palette.text_disabled
        };
        let arrow = Button::new("").icon(icons.get(icon).copied()).ghost();
        let arrow = arrow.icon_tint(tint);
        ui.name_next(name);
        if arrow
            .tooltip(tip)
            .enabled(is_there)
            .at(rect)
            .show(ui)
            .clicked
        {
            *clicked = Some(does);
        }
        x += WAY;
    }
    x += 8.0;
    let (title, medium) = (label_of(&ty.key), FontFamily::Medium);
    let size = ui
        .painter()
        .measure_text_family(&title, PAGE_TITLE, None, medium);
    let at = Pos2::new(x, middle - size.y * 0.5);
    ui.painter()
        .text_family(at, &title, PAGE_TITLE, palette.text, None, medium);
    if let Some(object) = object {
        // Whose values the page has, and the way to them.
        let room = row.max.x - PAD - (at.x + size.x + 12.0) - 2.0 * PAD;
        let font = style.fonts.body;
        let words = match object {
            "" => "Show in the Inspector".to_string(),
            name => format!("Show on {name}"),
        };
        let shown = ui.painter().elide(&words, font, room.max(0.0), Elide::End);
        let button = Button::new(shown).tooltip(format!("{words}\nGoes there in the Inspector."));
        let size = Vec2::new(button.desired_size(ui).x, WAY);
        let at = Pos2::new(row.max.x - PAD - size.x, middle - WAY * 0.5);
        ui.name_next("show on entity");
        if button.at(Rect::from_min_size(at, size)).show(ui).clicked {
            *clicked = Some(TitleClick::ShowInPanel);
        }
    }
    let origin = Pos2::new(row.min.x + PAD, row.min.y + TITLE_H);
    let line_h = ui.painter().measure_text("Ag", font, None).y;
    ui.named("links", |ui| {
        let mut next = 0;
        while let Some(word) = words.get(next) {
            let at = origin + word.at;
            let Some(key) = word.link else {
                ui.painter().text(at, word.text, font, palette.text, None);
                next += 1;
                continue;
            };
            // The words of the name that are in this line are one link.
            let same = |other: &&AboutWord| other.run == word.run && other.at.y == word.at.y;
            let part: Vec<&AboutWord> = words[next..].iter().take_while(same).collect();
            let is_first = next == 0 || words[next - 1].run != word.run;
            next += part.len();
            let end = part.last().map_or(word.at.x, |last| last.at.x + last.width);
            let place = Rect::from_min_size(at, Vec2::new(end - word.at.x, line_h));
            let id = ui.alloc_id((&**key, word.at.x as i32, word.at.y as i32));
            // As high as all that one clicks, also where the lines are closer.
            let hit = place.shrink2(Vec2::new(-2.0, (line_h - LINK_H).min(0.0) * 0.5));
            let (link, focused) = ui.interact_focusable(id, hit);
            // A name that goes on in the next line is still one name.
            if is_first {
                let name = label_of(key);
                ui.name_next(&name);
                ui.record(id, WidgetKind::Button, &name, hit);
            }
            for word in part {
                let at = origin + word.at;
                ui.painter().text(at, word.text, font, palette.text, None);
            }
            // Always, and not only under the pointer: its colour alone does not say
            // that it leads somewhere.
            let under = place.max.y - 1.5;
            let (from, to) = (Pos2::new(place.min.x, under), Pos2::new(place.max.x, under));
            let line = match link.hovered || focused {
                true => palette.text,
                false => palette.text.with_alpha(0.5),
            };
            ui.painter().line_segment(from, to, 1.0, line);
            if link.hovered {
                ui.ctx_mut().set_cursor_icon(CursorIcon::Pointer);
            }
            if link.clicked {
                *clicked = Some(TitleClick::Link(key.clone()));
            }
        }
    });
    let line = row.max.y - 0.5;
    let (from, to) = (Pos2::new(row.min.x, line), Pos2::new(row.max.x, line));
    ui.painter().line_segment(from, to, 1.0, palette.stroke);
    about == ty.help.trim()
}

/// What a field is in: its name in words, and where that begins on the page.
#[derive(Clone, Debug, PartialEq)]
struct Parent {
    words: String,
    top: f32,
}

/// What the band over the page says in a `view` from its top to its bottom: what the marked
/// row is in, or else the first row that is whole below the band. `None` if that is in nothing,
/// or in something whose own name is in view.
fn parent_in(rows: &[(f32, Option<Parent>)], marked: Option<f32>, view: [f32; 2]) -> Option<&str> {
    let [top, bottom] = [view[0] + PARENT_H, view[1]];
    let is_marked = |row: &&(f32, Option<Parent>)| marked == Some(row.0) && row.0 < bottom;
    let mut below = rows.iter().filter(|row| row.0 >= top);
    let row = below.clone().find(is_marked).or_else(|| below.next())?;
    let parent = row.1.as_ref().filter(|parent| parent.top < view[0])?;
    Some(&parent.words)
}

/// One page while it is drawn.
struct Page<'a> {
    /// It is marked in the names of the fields, as in the list.
    search: &'a str,
    /// The field that is marked.
    asked: &'a [Step],
    /// What the page was opened for: a case on the way there is the one in use.
    used: &'a [Step],
    /// The component of the selected entity, if it has one of this kind.
    now: Option<&'a Value>,
    /// Of what is drawn now.
    path: Vec<Step>,
    /// The same in words, as far as it is fields and cases with a name, and where each begins.
    names: Vec<(String, f32)>,
    /// The fields and cases by where they begin, each with what it is in.
    rows: Vec<(f32, Option<Parent>)>,
    /// Where the marked one begins, and where what is said of it ends.
    place: Option<(f32, f32)>,
    /// Where that begins that the marked one is in.
    group: Option<f32>,
    /// Where the case of the marked one that is in use begins and ends.
    case: Option<(f32, f32)>,
    left: f32,
    right: f32,
}

impl Page<'_> {
    fn parent_in(&self, view: [f32; 2]) -> Option<String> {
        let marked = self.place.map(|(top, _)| top);
        parent_in(&self.rows, marked, view).map(String::from)
    }

    /// A field or a case that begins at `top`, in what is drawn now.
    fn begins(&mut self, top: f32) {
        let parent = self.names.last().map(|(_, top)| Parent {
            words: self
                .names
                .iter()
                .map(|it| &*it.0)
                .collect::<Vec<_>>()
                .join(" \u{203a} "),
            top: *top,
        });
        self.rows.push((top, parent));
    }

    /// `is_told`: the title says all of its help already.
    fn component(&mut self, ui: &mut Ui, ty: &Type, is_told: bool) {
        if !is_told {
            let color = ui.style().palette.text;
            self.help(ui, &ty.help, color);
        }

        let shown = |field: &&Field| !field.is_flagged_hidden();
        let (live, saved): (Vec<&Field>, Vec<&Field>) = ty
            .fields()
            .iter()
            .filter(shown)
            .partition(|it| it.transient);
        let mut group = "";
        for field in saved {
            if field.group != group {
                group = &field.group;
                self.heading(ui, group);
            }
            self.field(ui, field);
        }
        if !live.is_empty() {
            self.heading(ui, "While the game runs");
            for field in live {
                self.field(ui, field);
            }
        }
    }

    fn heading(&mut self, ui: &mut Ui, text: &str) {
        let palette = ui.style().palette;
        ui.add_space(18.0);
        let line = ui.cursor().y;
        let (from, to) = (Pos2::new(self.left, line), Pos2::new(self.right, line));
        ui.painter().line_segment(from, to, 1.0, palette.stroke);
        ui.add_space(8.0);
        // Over its fields, and so larger and no dimmer than their names.
        self.text(ui, text, GROUP, palette.text, FontFamily::Medium);
    }

    /// The name of a field, what it takes in a line of its own, and its help.
    fn field(&mut self, ui: &mut Ui, field: &Field) {
        self.path.push(Step::Field(field.key.clone()));
        let style = ui.style();
        let palette = style.palette;
        let label = field_label(field);
        let is_asked = self.path == self.asked;
        ui.add_space(12.0);
        let (top, below) = (ui.cursor().y, ui.ctx().paint.len());
        self.begins(top);
        let medium = FontFamily::Medium;
        let name = self.place(ui, &label, TEXT, medium);
        marked_text_family(
            ui,
            name.min,
            &label,
            self.search,
            TEXT,
            palette.text,
            medium,
        );
        let id = ui.alloc_id(&label);
        let now = self.now.and_then(|now| now.at(&self.path));
        let facts = facts_of(field, now);
        if let Some(node) = ui.record(id, WidgetKind::Label, &label, name) {
            node.value = Some(facts.line());
            node.checked = Some(is_asked);
        }
        ui.add_space(3.0);
        self.help(ui, &field.help, palette.text);
        // The cases of a choice say it themselves.
        let is_choice = inner_type(&field.kind).is_some_and(|ty| !ty.cases().is_empty());
        if !is_choice {
            self.facts(ui, &facts);
        }
        if is_asked {
            self.place = Some((top, ui.cursor().y));
            self.group = self.names.last().map(|(_, top)| *top);
            let mark = Rect::from_min_max(
                Pos2::new(self.left - 10.0, top - 5.0),
                Pos2::new(self.right, ui.cursor().y + 5.0),
            );
            let text = ui.ctx_mut().paint.split_off(below);
            let fill = palette.hover.with_alpha(0.65);
            ui.painter().rect_filled_translucent(mark, 0.0, fill);
            let mut line = mark;
            line.max.x = line.min.x + style.metrics.edge_accent;
            ui.painter().rect_filled(line, 0.0, palette.accent_active);
            ui.ctx_mut().paint.extend(text);
        }
        self.names.push((label.clone(), top));
        ui.named(&label, |ui| self.inside(ui, &field.kind, &field.default));
        self.names.pop();
        self.path.pop();
    }

    /// What the selected entity has there now, what a new one has and how far it goes, in one
    /// line below what the field is for.
    fn facts(&mut self, ui: &mut Ui, facts: &Facts) {
        let line = facts.line();
        if line.is_empty() {
            return;
        }
        ui.add_space(3.0);
        let style = ui.style();
        let (font, palette) = (style.fonts.body, style.palette);
        let dim = palette.text_secondary;
        let medium = FontFamily::Medium;
        let now = facts.values.first().filter(|_| facts.has_now);
        let Some(now) = now else {
            self.text(ui, &line, font, dim, FontFamily::Ui);
            return;
        };
        // What it has now is what one looks for. The rest goes below it where the room is small.
        let rest = &line[now.len()..];
        let mut painter = ui.painter();
        let from = painter.measure_text_family(now, font, None, medium).x;
        let wide = from + painter.measure_text(rest, font, None).x;
        let at = self.text(ui, now, font, palette.text, medium);
        if rest.is_empty() {
        } else if wide <= self.room() {
            let at = Pos2::new(at.min.x + from, at.min.y);
            ui.painter().text(at, rest, font, dim, None);
        } else {
            let rest = rest.trim_start_matches(" \u{b7} ");
            self.text(ui, rest, font, dim, FontFamily::Ui);
        }
    }

    /// The fields and cases of what a field holds.
    fn inside(&mut self, ui: &mut Ui, kind: &Kind, default: &Value) {
        let Some(ty) = inner_type(kind) else {
            return;
        };
        let left = self.left;
        self.left += INDENT;
        match &ty.shape {
            Shape::Struct(fields) => self.fields(ui, fields),
            Shape::Choice(choice) => {
                for case in &choice.cases {
                    let is_default = matches!(default, Value::Choice(key, _) if *key == case.key);
                    self.case(ui, case, is_default);
                }
            }
        }
        self.left = left;
    }

    fn fields(&mut self, ui: &mut Ui, fields: &[Field]) {
        for field in fields.iter().filter(|field| !field.is_flagged_hidden()) {
            self.field(ui, field);
        }
    }

    /// One of the cases of a choice: its name, its help, and a line beside all that belongs to
    /// it. The one in use says so, and the one that a new one has.
    fn case(&mut self, ui: &mut Ui, case: &Case, is_default: bool) {
        self.path.push(Step::Case(case.key.clone()));
        let style = ui.style();
        let palette = style.palette;
        let label = sentence(&case.key);
        // The one that the object has, or without an object the one that the page was opened for.
        let is_used = match self.now {
            Some(now) => now.at(&self.path).is_some(),
            None => self.used.starts_with(&self.path),
        };
        ui.add_space(12.0);
        let top = ui.cursor().y;
        self.begins(top);
        // The words that the Inspector has for it, and as there: no box, which looked like a key
        // or a button.
        let medium = FontFamily::Medium;
        let name = self.place(ui, &label, TEXT, medium);
        ui.painter()
            .text_family(name.min, &label, TEXT, palette.text, None, medium);
        let state = match (is_used, is_default) {
            (true, true) => "In use \u{b7} Default",
            (true, false) => "In use",
            (false, true) => "Default",
            (false, false) => "",
        };
        if !state.is_empty() {
            let font = style.fonts.body;
            let height = ui.painter().measure_text(state, font, None).y;
            let at = Pos2::new(name.max.x + 8.0, name.center().y - height * 0.5);
            ui.painter()
                .text(at, state, font, palette.text_secondary, None);
        }
        let id = ui.alloc_id(&label);
        if let Some(node) = ui.record(id, WidgetKind::Label, &label, name) {
            node.checked = Some(is_used);
        }
        let left = self.left;
        self.left += INDENT;
        if !case.help.is_empty() {
            ui.add_space(2.0);
            self.help(ui, &case.help, palette.text);
        }
        self.names.push((label.clone(), top));
        ui.named(&label, |ui| self.fields(ui, &case.fields));
        self.names.pop();
        self.left = left;
        let end = ui.cursor().y;
        // Joins the case with what is its own.
        if end > name.max.y + 4.0 {
            let x = left + 1.0;
            let (from, to) = (Pos2::new(x, name.max.y + 4.0), Pos2::new(x, end));
            ui.painter().line_segment(from, to, 1.0, palette.stroke);
        }
        // That of another field says nothing of the marked one.
        let choice = self.path.split_last().map(|(_, choice)| choice);
        if is_used && choice == Some(self.asked) {
            self.case = Some((top, end));
        }
        self.path.pop();
    }

    /// A help text, with a gap after each paragraph.
    fn help(&mut self, ui: &mut Ui, help: &str, color: Color) {
        let font = TEXT;
        for (count, text) in help.split('\n').filter(|it| !it.is_empty()).enumerate() {
            if count > 0 {
                ui.add_space(6.0);
            }
            self.text(ui, &keep_sums(text), font, color, FontFamily::Ui);
        }
    }

    /// Text in lines as long as there is room. Returns where it is.
    fn text(
        &mut self,
        ui: &mut Ui,
        text: &str,
        font: f32,
        color: Color,
        family: FontFamily,
    ) -> Rect {
        let at = self.place(ui, text, font, family);
        let wrap = Some(self.room());
        ui.painter()
            .text_family(at.min, text, font, color, wrap, family);
        at
    }

    fn room(&self) -> f32 {
        (self.right - self.left).max(40.0)
    }

    /// The next free place that a text fits in.
    fn place(&self, ui: &mut Ui, text: &str, font: f32, family: FontFamily) -> Rect {
        let wrap = Some(self.room());
        let size = ui.painter().measure_text_family(text, font, wrap, family);
        let line = ui.allocate(Vec2::new(ui.available_size().x, size.y));
        Rect::from_min_size(Pos2::new(self.left, line.min.y), size)
    }
}

/// `text` with no line break inside of a sum: `2 × (half height + radius)`.
fn keep_sums(text: &str) -> String {
    let text = text.replace(" \u{d7} ", "\u{a0}\u{d7}\u{a0}");
    text.replace(" + ", "\u{a0}+\u{a0}")
}

/// What is told of the value of a field. What kind of a value it is, and its unit, one sees by
/// these.
#[derive(Debug, Default, PartialEq)]
struct Facts {
    /// What it has now and what a new one has, always in this order.
    values: Vec<String>,
    /// The first of these is what it has now.
    has_now: bool,
    range: Option<String>,
}

impl Facts {
    fn line(&self) -> String {
        let all = [self.values.as_slice(), self.range.as_slice()];
        all.concat().join(" \u{b7} ")
    }
}

/// `now`: what the selected entity has there.
fn facts_of(field: &Field, now: Option<&Value>) -> Facts {
    let unit = unit_of(field);
    let shown = |limit: f64| match field.kind {
        Kind::Angle(Angle::Radians) => in_degrees(limit),
        _ => limit,
    };
    let limits = match (field.range.min.map(shown), field.range.max.map(shown)) {
        (Some(min), Some(max)) => Some(format!("from {} to {}", minus(min), minus(max))),
        (Some(min), None) => Some(format!("{} or more", minus(min))),
        (None, Some(max)) => Some(format!("up to {}", minus(max))),
        (None, None) => None,
    };
    let now = now.and_then(|now| words_of(field, now));
    let default = words_of_default(field);
    let has_now = now.is_some();
    let now = now.map(|now| format!("Now {now}"));
    let default = default.map(|default| format!("Default {default}"));
    Facts {
        values: now.into_iter().chain(default).collect(),
        has_now,
        range: limits.map(|text| with_unit_of(&text, unit)),
    }
}

/// A limit with a minus, which is as wide as a digit, and not with a hyphen.
fn minus(limit: f64) -> String {
    limit.to_string().replace('-', "\u{2212}")
}

/// To one decimal.
fn in_degrees(radians: f64) -> f64 {
    (radians.to_degrees() * 10.0).round() / 10.0
}

/// What a new one has there, if that is short to say.
fn words_of_default(field: &Field) -> Option<String> {
    match field.transient {
        true => None,
        false => words_of(field, &field.default),
    }
}

fn unit_of(field: &Field) -> &str {
    match (&*field.unit, &field.kind) {
        ("", Kind::Angle(_) | Kind::Rotation) => "\u{b0}",
        (unit, _) => unit,
    }
}

/// A value of this field as the field shows it, with its unit, if that is short to say.
fn words_of(field: &Field, value: &Value) -> Option<String> {
    let unit = unit_of(field);
    let (least, most) = decimals_of(unit).unwrap_or((1, 3));
    let number = |number: f32| {
        // Rounded to those digits a small one would be another number.
        let is_small = number != 0.0 && number.abs() < 0.01;
        format_number(number, least, if is_small { 6 } else { most })
    };
    let all = |numbers: &[f32]| {
        let numbers: Vec<_> = match numbers.len() {
            // As the fields of the Inspector are called.
            2..=4 => {
                let axes = ["X", "Y", "Z", "W"].into_iter().zip(numbers);
                axes.map(|(axis, it)| format!("{axis} {}", number(*it)))
                    .collect()
            }
            _ => numbers.iter().map(|it| number(*it)).collect(),
        };
        Some(numbers.join(", ") + &unit_suffix(unit))
    };
    match (&field.kind, value) {
        (Kind::Angle(Angle::Radians), Value::F32(angle)) => all(&[angle.to_degrees()]),
        (Kind::Rotation, _) => {
            let turn = numbers(value).filter(|numbers| numbers.len() == 4)?;
            all(&quaternion_to_euler_degrees(&Quat::from_slice(&turn)))
        }
        (_, Value::F32(value)) => all(&[*value]),
        (Kind::Vector(_), _) => all(&numbers(value).filter(|numbers| !numbers.is_empty())?),
        (_, Value::Int(_)) => Some(in_words(value) + &unit_suffix(unit)),
        (_, Value::Bool(_)) | (Kind::Type(_), Value::Choice(..)) => Some(in_words(value)),
        // A check box for each axis.
        (Kind::Array(_, 3), Value::List(axes)) => {
            let is_on = |axis: &Value| match axis {
                Value::Bool(is_on) => Some(*is_on),
                _ => None,
            };
            let axes: Vec<_> = axes.iter().map(is_on).collect::<Option<_>>()?;
            let on = ["X", "Y", "Z"].into_iter().zip(axes);
            let on: Vec<_> = on.filter(|(_, is_on)| *is_on).map(|it| it.0).collect();
            Some(match on.is_empty() {
                true => "off".into(),
                false => on.join(", "),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::components::{Camera, SpawnShape};
    use schema::{Range, Schema};

    /// What is told of a field, in a line: `Default 2.5 m · 0 to 10 m`.
    fn about_field(field: &Field) -> String {
        facts_of(field, None).line()
    }

    /// One word for one thing, and one spelling: as in the menus.
    #[test]
    fn the_help_says_entity_and_writes_american() {
        let not = "object objects Objects metre metres colour colours centre grey";
        for ty in ComponentRegistry::engine().iter() {
            let told = format!("{:?}", ty.ty);
            let words = told.split(|c: char| !c.is_alphanumeric() && c != '_');
            let wrong: Vec<_> = words
                .filter(|word| not.split(' ').any(|it| it == *word))
                .collect();
            assert!(wrong.is_empty(), "{}: {wrong:?}", ty.ty.key);
        }
    }

    #[test]
    fn the_list_opens_with_whole_rows() {
        let rows = [(20.0, false), (24.0, true), (20.0, false), (24.0, true)];
        let height = |room| whole_rows(rows.into_iter(), room);
        assert_eq!(height(100.0), 100.0, "all of it fits");
        assert_eq!(height(70.0), 44.0, "no caption without a row");
        // Scrolled to the third one, which has to be in view to 68.
        let heights = || rows.iter().map(|(height, _)| *height);
        assert_eq!(whole_from(heights(), (44.0, 68.0), 50.0), 20.0);
        assert_eq!(
            whole_from(heights(), (20.0, 44.0), 50.0),
            0.0,
            "it is in view"
        );
    }

    #[test]
    fn it_opens_beside_the_inspector() {
        let area = Rect::from_min_max(Pos2::new(0.0, 60.0), Pos2::new(1600.0, 860.0));
        let inspector = |from: f32, to: f32| {
            Some(Rect::from_min_max(
                Pos2::new(from, 60.0),
                Pos2::new(to, 860.0),
            ))
        };
        let place = |area, inspector| HelpPlace { area, inspector }.rect();
        assert_eq!(place(area, inspector(1250.0, 1600.0)).max.x, 1242.0);
        assert_eq!(place(area, inspector(0.0, 350.0)).min.x, 358.0);
        assert_eq!(place(area, None).center().x, 800.0);
        // With little room it is narrower, and not over the Inspector.
        let small = Rect::from_min_max(Pos2::new(0.0, 60.0), Pos2::new(1000.0, 700.0));
        let beside = place(small, inspector(650.0, 1000.0));
        assert_eq!((beside.min.x, beside.max.x), (24.0, 642.0));
    }

    #[test]
    fn a_field_tells_what_it_has_then_the_default() {
        let fields = Camera::describe().fields();
        let fov = fields.iter().find(|it| it.key == "fov").unwrap();
        let told = |now: f32| facts_of(fov, Some(&Value::F32(now))).values;
        assert_eq!(told(60.0), ["Now 60.0°", "Default 60.0°"]);
        assert_eq!(told(75.0), ["Now 75.0°", "Default 60.0°"]);
        let transform = crate::engine::ecs::components::Transform::describe();
        let scale = transform.fields().iter().find(|it| it.key == "scale");
        let about = about_field(scale.unwrap());
        assert!(about.starts_with("Default X 1.0, Y 1.0, Z 1.0"), "{about}");
    }

    #[test]
    fn check_boxes_of_the_axes_are_told_by_the_names_of_the_axes() {
        let ty = crate::engine::physics::RigidBody::describe();
        let Shape::Struct(fields) = &ty.shape else {
            panic!("it is a struct");
        };
        let lock = fields.iter().find(|it| it.key == "lock_rotation").unwrap();
        assert_eq!(about_field(lock), "Default off");
        let upright = Value::List([true, true, false].map(Value::Bool).into());
        assert_eq!(words_of(lock, &upright).as_deref(), Some("X, Y"));
    }

    #[test]
    fn an_angle_is_told_in_degrees_however_it_is_kept() {
        let Shape::Choice(choice) = &SpawnShape::describe().shape else {
            panic!("it is a choice");
        };
        let mut fields = choice.cases.iter().flat_map(|it| &it.fields);
        let mut angle = fields.find(|it| it.key == "angle_rad").unwrap().clone();
        assert_eq!(about_field(&angle), "Default 28.648°");
        angle.range = Range {
            min: Some(0.0),
            max: Some(std::f64::consts::FRAC_PI_2),
        };
        assert_eq!(about_field(&angle), "Default 28.648° · from 0 to 90°");

        let fields = Camera::describe().fields();
        let fov = fields.iter().find(|it| it.key == "fov").unwrap();
        assert_eq!(about_field(fov), "Default 60.0° · from 30 to 120°");
    }

    #[test]
    fn the_band_names_what_the_marked_or_the_first_whole_row_is_in() {
        let within = |words: &str, top| {
            let words = words.to_string();
            Some(Parent { words, top })
        };
        // Shape with two cases, and a field after it.
        let rows = [
            (0.0, None),
            (40.0, within("Shape", 0.0)),
            (80.0, within("Shape, Ball", 40.0)),
            (140.0, within("Shape", 0.0)),
            (180.0, within("Shape, Capsule", 140.0)),
            (240.0, None),
        ];
        let says = |marked, top| parent_in(&rows, marked, [top, top + 150.0]);
        assert_eq!(says(None, -10.0), None, "all names are in view");
        assert_eq!(says(None, 50.0), Some("Shape, Ball"));
        assert_eq!(says(None, 100.0), Some("Shape"));
        assert_eq!(says(Some(180.0), 50.0), None, "Capsule is in view");
        assert_eq!(says(Some(180.0), 150.0), Some("Shape, Capsule"));
        assert_eq!(says(None, 200.0), None, "the group ended");
    }

    #[test]
    fn a_field_that_is_in_view_needs_no_scrolling() {
        let view = [100.0, 300.0];
        assert!(is_within((100.0, 140.0), view));
        assert!(!is_within((90.0, 140.0), view), "begins above");
        assert!(!is_within((280.0, 320.0), view), "ends below");
        // Longer than the page: from its beginning.
        assert!(is_within((100.0, 900.0), view));
        assert!(!is_within((150.0, 900.0), view));
    }

    /// What the selected entity has now is said as its field shows it.
    #[test]
    fn what_it_has_now_is_rounded_and_found_inside_the_case_in_use() {
        let fields = Camera::describe().fields();
        let fov = fields.iter().find(|it| it.key == "fov").unwrap();
        let now = |value: f32| words_of(fov, &Value::F32(value));
        assert_eq!(now(74.96), Some("74.96°".into()));
        assert_eq!(now(75.0), Some("75.0°".into()));
        assert_eq!(now(45.5), Some("45.5°".into()));

        let Shape::Choice(choice) = &SpawnShape::describe().shape else {
            panic!("it is a choice");
        };
        let radius_of = |case: &str| {
            let case = choice.cases.iter().find(|it| it.key == case).unwrap();
            let radius = case.fields.iter().find(|it| it.key == "radius").unwrap();
            let path = [Step::Case(case.key.clone()), Step::Field("radius".into())];
            (radius.clone(), path)
        };
        let has = Value::Choice(
            "Sphere".into(),
            vec![("radius".into(), Value::F32(0.400_000_04))],
        );
        let (radius, path) = radius_of("Sphere");
        let now = has.at(&path).and_then(|it| words_of(&radius, it));
        assert_eq!(now, Some("0.4 m".into()));
        // The cone is not the case that the entity has.
        assert_eq!(has.at(&radius_of("Cone").1), None);
    }

    #[test]
    fn back_leads_to_the_page_before_and_forward_to_it_again() {
        let page = |help: &ComponentHelp| help.component.clone().unwrap_or_default();
        let mut help = ComponentHelp::default();
        // The first page has none before it.
        help.show("camera".into(), &[]);
        assert!(help.back.is_empty());
        help.visit("collider".into(), &[Step::Field("shape".into())]);
        // The same page again is no step.
        help.visit("collider".into(), &[Step::Field("shape".into())]);
        help.visit("rigid_body".into(), &[]);
        assert_eq!(help.back.len(), 2);

        help.step(true);
        assert_eq!(page(&help), "collider");
        assert_eq!(help.field, [Step::Field("shape".into())]);
        assert!(help.goes_there, "to its field again");
        help.step(true);
        assert_eq!(page(&help), "camera");
        assert!(!help.goes_there, "where it was scrolled to");
        help.step(true);
        assert_eq!(page(&help), "camera");

        help.step(false);
        assert_eq!(page(&help), "collider");
        // What the search goes through is no step, and another choice ends the way forward.
        help.go_to("sky".into(), &[]);
        assert_eq!(help.forward.len(), 1);
        help.visit("player".into(), &[]);
        assert!(help.forward.is_empty());
        help.step(true);
        assert_eq!(page(&help), "sky");
    }

    #[test]
    fn back_from_what_a_search_found_leads_to_the_page_before_it() {
        let page = |help: &ComponentHelp| help.component.clone().unwrap_or_default();
        let mut help = ComponentHelp::default();
        help.show("camera".into(), &[]);
        // Letter for letter, and then Enter on what it found last.
        for found in ["player", "sky", "rigid_body"] {
            help.preview(found.into(), &[]);
        }
        help.visit("rigid_body".into(), &[]);
        help.visit("rigid_body".into(), &[]);
        assert_eq!(help.back.len(), 1);
        help.step(true);
        assert_eq!(page(&help), "camera");
        help.step(false);
        assert_eq!(page(&help), "rigid_body");
        // A link of a page that was only found: it was read, so it is a page of its own.
        help.preview("sky".into(), &[]);
        help.visit("player".into(), &[]);
        help.step(true);
        assert_eq!(page(&help), "sky");
        help.step(true);
        assert_eq!(page(&help), "rigid_body");
        // What was there already is no step.
        help.preview("rigid_body".into(), &[]);
        help.visit("rigid_body".into(), &[]);
        assert_eq!(help.back.len(), 1);
    }

    #[test]
    fn the_search_finds_a_field_inside_a_case() {
        let ty = Type::new(
            "collider",
            vec![Field {
                key: "shape".into(),
                kind: Kind::Type(SpawnShape::describe().clone()),
                label: "".into(),
                ..Camera::describe().fields()[0].clone()
            }],
        );
        let found = fields_with(&ty, "angle");
        let [angle] = &found[..] else {
            panic!("one field has that name: {}", found.len());
        };
        assert_eq!(angle.label, "Angle");
        assert!(
            angle.within.starts_with("Shape \u{203a} "),
            "{}",
            angle.within
        );
        let [Step::Field(shape), Step::Case(_), Step::Field(key)] = &angle.path[..] else {
            panic!("through the choice and its case: {:?}", angle.path);
        };
        assert_eq!((&**shape, &**key), ("shape", "angle_rad"));
        assert!(fields_with(&ty, "no such field").is_empty());
    }
}
