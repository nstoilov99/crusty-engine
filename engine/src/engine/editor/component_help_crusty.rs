//! The help on components, which F1 opens: what each is for, and what its fields mean. All
//! of it comes from their descriptions, and so from the doc comments in the code.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{ScrollArea, Window};
use schema::{Angle, Case, Field, Kind, Name, Shape, Step, Type, Value};

use super::component_looks::icon_of;
use super::icons::{own_colors, paint_icon};
use super::pick_list::{group_row, line_text, GROUP_H};
use super::row_layout::{in_words, label_of};
use super::rows::field_label;
use crate::engine::ecs::ComponentRegistry;

const SIZE: Vec2 = Vec2::new(720.0, 520.0);
const MIN_SIZE: Vec2 = Vec2::new(420.0, 200.0);
const LIST_W: f32 = 196.0;
const ROW_H: f32 = 24.0;
const PAD: f32 = 16.0;
/// A field of a field is this much further right.
const INDENT: f32 = 16.0;
const TITLE: f32 = 16.0;
const TITLE_H: f32 = 40.0;

/// The page that is open, or was last.
#[derive(Default)]
pub struct ComponentHelp {
    is_open: bool,
    component: Option<Name>,
    /// The field that it was opened for. Empty: for the component.
    field: Vec<Step>,
    /// It is not in view yet.
    goes_there: bool,
    /// Where that field is in the page, once it was drawn.
    place: Option<f32>,
}

impl ComponentHelp {
    /// Opens the page of `component` where it is about the field at `path`.
    pub fn show(&mut self, component: Name, path: &[Step]) {
        // One item of a list is as good as another.
        let is_named = |step: &&Step| matches!(step, Step::Field(_) | Step::Case(_));
        *self = Self {
            is_open: true,
            component: Some(component),
            field: path.iter().filter(is_named).cloned().collect(),
            goes_there: true,
            place: None,
        };
    }

    /// Closes it, or opens it where it was. The first time: at the first component.
    pub fn toggle(&mut self) {
        self.is_open = !self.is_open;
    }

    pub fn open(&mut self) {
        self.is_open = true;
    }

    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// It was opened for something that it has not shown yet.
    pub fn is_asked(&self) -> bool {
        self.is_open && self.goes_there
    }
}

/// The window with the list of all components, and the page of one.
pub fn component_help_window(
    ui: &mut Ui,
    help: &mut ComponentHelp,
    registry: &ComponentRegistry,
    icons: &HashMap<String, TextureId>,
) {
    if !help.is_open {
        return;
    }
    let is_known = |key: &Name| registry.get(key).is_some();
    if !help.component.as_ref().is_some_and(is_known) {
        help.component = registry.iter().next().map(|it| it.ty.key.clone());
    }
    let Some(ty) = help.component.as_ref().and_then(|key| registry.get(key)) else {
        return;
    };
    let ty = ty.ty;
    let mut is_open = true;
    let screen = ui.ctx().screen_rect();
    let at = screen.center() - SIZE * 0.5;
    Window::new("Component Help")
        .open(&mut is_open)
        .default_pos(Pos2::new(at.x.round(), at.y.round()))
        .default_size(SIZE)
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
            let palette = ui.style().palette;
            ui.painter().rect_filled(list, 0.0, palette.window);
            let (from, to) = (Pos2::new(middle, room.min.y), Pos2::new(middle, room.max.y));
            ui.painter().line_segment(from, to, 1.0, palette.stroke);
            let chosen = component_list(ui, list, ty, registry, icons, help.goes_there);
            component_page(ui, page, help, ty, icons);
            if let Some(chosen) = chosen {
                help.show(chosen, &[]);
            }
        });
    help.is_open = is_open;
}

/// All components by their groups. Returns the one that was clicked.
fn component_list(
    ui: &mut Ui,
    rect: Rect,
    current: &Type,
    registry: &ComponentRegistry,
    icons: &HashMap<String, TextureId>,
    goes_there: bool,
) -> Option<Name> {
    let mut groups: Vec<(&str, Vec<&Type>)> = Vec::new();
    for component in registry.iter() {
        let ty: &Type = component.ty;
        match groups.iter_mut().find(|(group, _)| *group == &*ty.group) {
            Some((_, all)) => all.push(ty),
            None => groups.push((&ty.group, vec![ty])),
        }
    }
    // Where the current one is in the list.
    let mut place = 0.0;
    let mut y = 0.0;
    for (_, all) in &groups {
        y += GROUP_H;
        for ty in all {
            if ty.key == current.key {
                place = y;
            }
            y += ROW_H;
        }
    }
    let options = UiOptions {
        padding: Vec2::new(0.0, 4.0),
        spacing: 0.0,
    };
    let id = Id::new("component_help_list");
    let mut chosen = None;
    ui.run_at(rect, Direction::TopDown, id, options, |ui| {
        let mut area = ScrollArea::new(ui.available_size().y)
            .auto_shrink(false)
            .inset(0.0)
            .spacing(0.0);
        if goes_there {
            area = area.reveal(place - GROUP_H, place + ROW_H);
        }
        ui.named("components", |ui| {
            area.show(ui, |ui| {
                for (group, all) in groups {
                    group_row(ui, group);
                    for ty in all {
                        if component_row(ui, ty, ty.key == current.key, icons) {
                            chosen = Some(ty.key.clone());
                        }
                    }
                }
            })
        });
    });
    chosen
}

fn component_row(
    ui: &mut Ui,
    ty: &Type,
    is_current: bool,
    icons: &HashMap<String, TextureId>,
) -> bool {
    let style = ui.style();
    let row = ui.allocate(Vec2::new(ui.available_size().x, ROW_H));
    let id = Id::new("component_help_row").with(&*ty.key);
    let title = label_of(&ty.key);
    ui.name_next(&title);
    let response = ui.interact(id, row);
    if let Some(node) = ui.record(id, WidgetKind::Selectable, &title, row) {
        node.checked = Some(is_current);
    }
    if is_current {
        ui.painter().selected_row(row, 0.0, &style);
    } else if response.hovered {
        ui.painter().rect_filled(row, 0.0, style.palette.hover);
    }
    if let Some(&icon) = icons.get(icon_of(&ty.key)) {
        let center = Pos2::new(row.min.x + 26.0, row.center().y);
        paint_icon(ui, icon, center, 16.0, own_colors(false));
    }
    let color = match is_current {
        true => style.palette.selection_text,
        false => style.palette.text,
    };
    let x = row.min.x + 40.0;
    line_text(ui, x, row, row.max.x - x - 6.0, &title, color);
    response.clicked
}

fn component_page(
    ui: &mut Ui,
    rect: Rect,
    help: &mut ComponentHelp,
    ty: &Type,
    icons: &HashMap<String, TextureId>,
) {
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    // Each page has its own place to scroll to.
    let id = Id::new("component_help_page").with(&*ty.key);
    ui.run_at(rect, Direction::TopDown, id, options, |ui| {
        // It stays in view, whichever field the page is at.
        page_title(ui, ty, icons);
        let height = ui.available_size().y;
        let mut area = ScrollArea::new(height)
            .auto_shrink(false)
            .keep_gutter()
            .inset(0.0)
            .spacing(0.0);
        if help.goes_there {
            // Close to the top, where the eye begins.
            if let Some(place) = help.place {
                area = area.reveal(place - PAD, place - PAD + height);
                help.goes_there = false;
            } else if help.field.is_empty() {
                area = area.reveal(0.0, height);
                help.goes_there = false;
            }
        }
        let mut place = None;
        ui.named("page", |ui| {
            area.show(ui, |ui| {
                let top = ui.cursor().y;
                let mut page = Page {
                    asked: &help.field,
                    path: Vec::new(),
                    place: None,
                    left: ui.cursor().x + PAD,
                    right: ui.available().max.x - 4.0,
                };
                ui.add_space(PAD - 4.0);
                page.component(ui, ty);
                ui.allocate(Vec2::new(1.0, PAD));
                place = page.place.map(|y| y - top);
            })
        });
        // A field that the page does not have.
        help.goes_there &= place.is_some();
        help.place = place;
    });
}

fn page_title(ui: &mut Ui, ty: &Type, icons: &HashMap<String, TextureId>) {
    let palette = ui.style().palette;
    let row = ui.allocate(Vec2::new(ui.available_size().x, TITLE_H));
    let mut x = row.min.x + PAD;
    let middle = row.center().y;
    if let Some(&icon) = icons.get(icon_of(&ty.key)) {
        let center = Pos2::new(x + 10.0, middle);
        paint_icon(ui, icon, center, 20.0, own_colors(false));
        x += 28.0;
    }
    let (title, medium) = (label_of(&ty.key), FontFamily::Medium);
    let height = ui
        .painter()
        .measure_text_family(&title, TITLE, None, medium)
        .y;
    let at = Pos2::new(x, middle - height * 0.5);
    ui.painter()
        .text_family(at, &title, TITLE, palette.text, None, medium);
    let line = row.max.y - 0.5;
    let (from, to) = (Pos2::new(row.min.x, line), Pos2::new(row.max.x, line));
    ui.painter().line_segment(from, to, 1.0, palette.stroke);
}

/// One page while it is drawn.
struct Page<'a> {
    /// The field that is marked.
    asked: &'a [Step],
    /// Of what is drawn now.
    path: Vec<Step>,
    /// Where the marked one begins.
    place: Option<f32>,
    left: f32,
    right: f32,
}

impl Page<'_> {
    fn component(&mut self, ui: &mut Ui, ty: &Type) {
        let color = ui.style().palette.text;
        self.help(ui, &ty.help, color);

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
        let font = ui.style().fonts.small;
        self.text(ui, text, font, palette.text_secondary, FontFamily::Medium);
    }

    fn field(&mut self, ui: &mut Ui, field: &Field) {
        self.path.push(Step::Field(field.key.clone()));
        let (label, about) = (field_label(field), about_field(field));
        self.part(ui, &label, &about, &field.help);
        ui.named(&label, |ui| self.inside(ui, &field.kind));
        self.path.pop();
    }

    /// The name of a field or a case, what kind it is, and its help.
    fn part(&mut self, ui: &mut Ui, label: &str, about: &str, help: &str) {
        let style = ui.style();
        let palette = style.palette;
        ui.add_space(12.0);
        let (top, below) = (ui.cursor().y, ui.ctx().paint.len());
        let name = self.text(
            ui,
            label,
            style.fonts.body,
            palette.text,
            FontFamily::Medium,
        );
        let id = ui.alloc_id(label);
        if let Some(node) = ui.record(id, WidgetKind::Label, label, name) {
            node.value = Some(about.into());
            node.checked = Some(self.path == self.asked);
        }
        if !about.is_empty() {
            let font = style.fonts.small;
            let at = Pos2::new(name.max.x + 10.0, name.center().y - font * 0.625);
            let width = ui.painter().measure_text(about, font, None).x;
            // Below the name if there is no room beside it.
            if at.x + width <= self.right {
                let dim = palette.text_secondary;
                ui.painter().text(at, about, font, dim, None);
            } else {
                self.text(ui, about, font, palette.text_secondary, FontFamily::Ui);
            }
        }
        ui.add_space(2.0);
        self.help(ui, help, palette.text_secondary);
        if self.path != self.asked {
            return;
        }
        self.place = Some(top);
        let mark = Rect::from_min_max(
            Pos2::new(self.left - 10.0, top - 5.0),
            Pos2::new(self.right, ui.cursor().y + 5.0),
        );
        let text = ui.ctx_mut().paint.split_off(below);
        ui.painter().rect_filled(mark, 0.0, palette.hover);
        let edge = Rect::from_min_size(mark.min, Vec2::new(2.0, mark.height()));
        ui.painter().rect_filled(edge, 0.0, palette.accent_active);
        ui.ctx_mut().paint.extend(text);
    }

    /// The fields and cases of what a field holds.
    fn inside(&mut self, ui: &mut Ui, kind: &Kind) {
        let ty = match kind {
            Kind::Optional(inner)
            | Kind::List(inner)
            | Kind::Array(inner, _)
            | Kind::Map(inner) => return self.inside(ui, inner),
            Kind::Type(ty) => ty,
            _ => return,
        };
        let left = self.left;
        self.left += INDENT;
        match &ty.shape {
            Shape::Struct(fields) => self.fields(ui, fields),
            Shape::Choice(choice) => {
                for case in &choice.cases {
                    self.case(ui, case);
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

    fn case(&mut self, ui: &mut Ui, case: &Case) {
        self.path.push(Step::Case(case.key.clone()));
        let label = label_of(&case.key);
        self.part(ui, &label, "", &case.help);
        let left = self.left;
        self.left += INDENT;
        ui.named(&label, |ui| self.fields(ui, &case.fields));
        self.left = left;
        self.path.pop();
    }

    /// A help text, with a gap after each paragraph.
    fn help(&mut self, ui: &mut Ui, help: &str, color: Color) {
        let font = ui.style().fonts.body;
        for (count, text) in help.split('\n').filter(|it| !it.is_empty()).enumerate() {
            if count > 0 {
                ui.add_space(6.0);
            }
            self.text(ui, text, font, color, FontFamily::Ui);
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
        let wrap = Some((self.right - self.left).max(40.0));
        let size = ui.painter().measure_text_family(text, font, wrap, family);
        let line = ui.allocate(Vec2::new(ui.available_size().x, size.y));
        let at = Rect::from_min_size(Pos2::new(self.left, line.min.y), size);
        ui.painter()
            .text_family(at.min, text, font, color, wrap, family);
        at
    }
}

/// What a field takes, in a line: `Number · 0 to 10 m · default 2.5`.
fn about_field(field: &Field) -> String {
    let mut all = vec![words_of_kind(&field.kind)];
    let unit = match (&*field.unit, &field.kind) {
        ("", Kind::Angle(_)) => "°",
        (unit, _) => unit,
    };
    let with_unit = |text: String| match unit {
        "" | "°" => format!("{text}{unit}"),
        unit => format!("{text} {unit}"),
    };
    let shown = |limit: f64| match field.kind {
        Kind::Angle(Angle::Radians) => in_degrees(limit),
        _ => limit,
    };
    let limits = match (field.range.min.map(shown), field.range.max.map(shown)) {
        (Some(min), Some(max)) => Some(format!("{min} to {max}")),
        (Some(min), None) => Some(format!("{min} or more")),
        (None, Some(max)) => Some(format!("up to {max}")),
        (None, None) => None,
    };
    match limits {
        Some(limits) => all.push(with_unit(limits)),
        None if !unit.is_empty() => all.push(format!("in {unit}")),
        None => {}
    }
    if let Some(default) = words_of_default(field) {
        all.push(format!("default {default}"));
    }
    all.join(" · ")
}

/// To one decimal.
fn in_degrees(radians: f64) -> f64 {
    (radians.to_degrees() * 10.0).round() / 10.0
}

/// What a new one has there, if that is short to say.
fn words_of_default(field: &Field) -> Option<String> {
    if field.transient {
        return None;
    }
    match (&field.kind, &field.default) {
        (Kind::Angle(Angle::Radians), Value::F32(angle)) => {
            Some(format!("{}°", in_degrees(f64::from(*angle))))
        }
        (Kind::Angle(Angle::Degrees), Value::F32(angle)) => Some(format!("{angle}°")),
        (_, Value::Bool(_) | Value::Int(_) | Value::F32(_)) => Some(in_words(&field.default)),
        (Kind::Vector(_), Value::List(items)) if !items.is_empty() => {
            Some(in_words(&field.default))
        }
        (Kind::Type(_), Value::Choice(..)) => Some(in_words(&field.default)),
        _ => None,
    }
}

fn words_of_kind(kind: &Kind) -> String {
    match kind {
        Kind::Bool => "On or off".into(),
        Kind::Int(_) => "Whole number".into(),
        Kind::F32 => "Number".into(),
        Kind::Text => "Text".into(),
        Kind::Vector(count) => format!("{count} numbers"),
        Kind::Color(3) => "Colour".into(),
        Kind::Color(_) => "Colour with opacity".into(),
        Kind::Rotation => "Rotation".into(),
        Kind::Angle(_) => "Angle".into(),
        Kind::Asset(of) => format!("File, {of}"),
        Kind::Entity { .. } => "Object of the scene".into(),
        Kind::Optional(inner) => format!("{}, or none", words_of_kind(inner)),
        Kind::List(inner) => format!("List: {}", words_of_kind(inner).to_lowercase()),
        Kind::Array(inner, count) => {
            format!("{count} times: {}", words_of_kind(inner).to_lowercase())
        }
        Kind::Map(inner) => format!("By name: {}", words_of_kind(inner).to_lowercase()),
        Kind::Type(ty) => match &ty.shape {
            Shape::Struct(_) => "Several values".into(),
            Shape::Choice(choice) => format!("One of {}", choice.cases.len()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::components::{Camera, SpawnShape};
    use schema::{Range, Schema};

    #[test]
    fn an_angle_is_told_in_degrees_however_it_is_kept() {
        let Shape::Choice(choice) = &SpawnShape::describe().shape else {
            panic!("it is a choice");
        };
        let mut fields = choice.cases.iter().flat_map(|it| &it.fields);
        let mut angle = fields.find(|it| it.key == "angle_rad").unwrap().clone();
        assert_eq!(about_field(&angle), "Angle · in ° · default 28.6°");
        angle.range = Range {
            min: Some(0.0),
            max: Some(std::f64::consts::FRAC_PI_2),
        };
        assert_eq!(about_field(&angle), "Angle · 0 to 90° · default 28.6°");

        let fields = Camera::describe().fields();
        let fov = fields.iter().find(|it| it.key == "fov").unwrap();
        assert_eq!(about_field(fov), "Angle · 30 to 120° · default 60°");
    }
}
