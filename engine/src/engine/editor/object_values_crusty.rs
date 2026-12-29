//! The fields for what an object sets the variables of its graph to, in the
//! Graph Runner section of the inspector: one row for each variable, and for
//! one that is an object a list of the scene's objects and an eyedropper.

use std::collections::HashMap;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    show_tooltip_for, Button, Checkbox, DragValue, Label, Popup, ScrollArea, TextEdit,
};
use hecs::{Entity, World};

use super::graph_editor::prop_display;
use super::hierarchy_panel::HierarchyPanel;
use super::icons::{own_colors, paint_icon};
use super::inspector_crusty::{FIELD_H, PROP_LABEL_W};
use super::object_values::ObjectPick;
use super::theme::Palette;
use crate::engine::ecs::components::{name_of, EntityGuid, Name};
use crate::engine::ecs::guid::objects_by_id;
use crate::engine::ecs::hierarchy::Parent;
use crate::engine::node_graph::{PinType, PropValue, VarDecl};
use crate::engine::scripting::{ObjectValue, ObjectValues};
use crate::engine::world::StreamedCell;

const GAP: f32 = 4.0;
const ICON: f32 = 16.0;
/// Rows of the list before it scrolls.
const LIST_ROWS: usize = 10;
const LIST_ROW_H: f32 = 24.0;

/// An object as the list shows it.
pub(crate) struct Choice {
    entity: Entity,
    name: String,
    /// The object it belongs to, which tells two of the same name apart.
    parent: Option<String>,
    icon: Option<TextureId>,
}

/// What the rows need to know of the scene. Read before the component is
/// borrowed for writing.
pub(super) struct ObjectRows<'a> {
    /// The object of each variable that has one, if the scene has it.
    objects: HashMap<String, Option<Choice>>,
    /// The scene's objects by name, while a list is open.
    choices: &'a [Choice],
}

fn list_id(slug: &str) -> Id {
    Id::new("object_value_list").with(slug)
}

fn choice(world: &World, entity: Entity, icons: &HashMap<String, TextureId>) -> Choice {
    let parent = world.get::<&Parent>(entity).ok().map(|p| p.0);
    Choice {
        entity,
        name: name_of(world, entity),
        parent: parent.map(|parent| name_of(world, parent)),
        icon: icons
            .get(HierarchyPanel::entity_icon_stem(world, entity))
            .copied(),
    }
}

impl<'a> ObjectRows<'a> {
    pub fn new(
        ui: &Ui,
        world: &World,
        variables: &[VarDecl],
        values: &ObjectValues,
        choices: &'a mut Vec<Choice>,
        icons: &HashMap<String, TextureId>,
    ) -> Self {
        let ids: HashMap<&String, Option<EntityGuid>> = values
            .iter()
            .filter_map(|(slug, value)| match value {
                ObjectValue::Object { id } => Some((slug, EntityGuid::from_string(id))),
                _ => None,
            })
            .collect();
        let found = match ids.is_empty() {
            true => HashMap::new(),
            false => objects_by_id(world, |id| ids.values().flatten().any(|other| other == id)),
        };
        let objects = ids.into_iter().map(|(slug, id)| {
            let object = id.and_then(|id| found.get(&id));
            (slug.clone(), object.map(|&e| choice(world, e, icons)))
        });
        let objects = objects.collect();
        // Made when a list opens: nothing else happens while it is.
        if !variables
            .iter()
            .any(|v| Popup::is_open(ui, list_id(&v.slug)))
        {
            choices.clear();
        } else if choices.is_empty() {
            let mut objects = world.query::<&Name>().without::<&StreamedCell>();
            choices.extend(objects.iter().map(|(e, _)| choice(world, e, icons)));
            let key = |c: &Choice| (c.name.to_lowercase(), c.parent.clone(), c.entity);
            choices.sort_by_cached_key(key);
        }
        Self { objects, choices }
    }
}

/// What the user did in the rows that the component cannot take itself.
pub(super) enum ObjectRequest {
    Set {
        slug: String,
        object: Entity,
    },
    /// Take up the eyedropper for this variable.
    Pick {
        slug: String,
    },
    StopPicking,
}

/// One row for each variable the graph leaves to its objects.
pub(super) fn object_value_rows(
    ui: &mut Ui,
    variables: &[VarDecl],
    values: &mut ObjectValues,
    rows: &ObjectRows<'_>,
    pick: Option<&ObjectPick>,
    icons: &HashMap<String, TextureId>,
) -> Option<ObjectRequest> {
    let mut request = None;
    for variable in variables {
        let slug = &variable.slug;
        row(ui, &variable.label, |ui, cell| {
            if variable.ty == PinType::Entity {
                let picking = pick.is_some_and(|pick| pick.slug == *slug);
                let asked = object_field(ui, cell, variable, values, rows, picking, icons);
                request = asked.or(request.take());
            } else {
                value_field(ui, cell, variable, values);
            }
        });
    }
    request
}

/// The label, and the rest of the line for the field.
fn row(ui: &mut Ui, label: &str, field: impl FnOnce(&mut Ui, Rect)) {
    let width = ui.available_size().x;
    let line = ui.allocate(Vec2::new(width, FIELD_H));
    let (font, dim) = {
        let style = ui.style();
        (style.fonts.body, style.palette.text_secondary)
    };
    let name = Rect::from_min_size(line.min, Vec2::new(PROP_LABEL_W - GAP, FIELD_H));
    let shown = ui.painter().elide(label, font, name.width(), Elide::End);
    let at = Pos2::new(name.min.x, name.min.y + 3.0);
    ui.painter().text(at, &shown, font, dim, None);
    if shown != label && ui.contains_pointer(name) {
        show_tooltip_for(ui, name, label);
    }
    let cell = Rect::from_min_max(
        Pos2::new(line.min.x + PROP_LABEL_W, line.min.y),
        Pos2::new(
            (line.max.x - GAP).max(line.min.x + PROP_LABEL_W + 60.0),
            line.max.y,
        ),
    );
    ui.named_field(label, |ui| field(ui, cell));
}

/// Number, text, checkbox or vector: what the object has, else the default of
/// the graph. One that is its own has a button back to the default.
fn value_field(ui: &mut Ui, cell: Rect, variable: &VarDecl, values: &mut ObjectValues) {
    let default = variable
        .default
        .clone()
        .or_else(|| PropValue::zero_of(&variable.ty));
    let own = values
        .get(&variable.slug)
        .and_then(ObjectValue::constant)
        .filter(|value| value.matches_type(&variable.ty));
    let is_own = own.is_some();
    let Some(before) = own.or_else(|| default.clone()) else {
        return;
    };

    let reset = Rect::from_min_size(
        Pos2::new(cell.max.x - FIELD_H, cell.min.y),
        Vec2::splat(FIELD_H),
    );
    let room = reset.min.x - GAP - cell.min.x;
    let mut value = before.clone();
    let at = Rect::from_min_size(cell.min, Vec2::new(room, FIELD_H));
    ui.run_at(
        at,
        crusty_gui::context::Direction::LeftToRight,
        Id::new("object_value").with(&variable.slug),
        crusty_gui::context::UiOptions {
            padding: Vec2::ZERO,
            spacing: GAP,
        },
        |ui| edit(ui, &mut value, room),
    );
    if value != before {
        if let Some(value) = ObjectValue::of(value) {
            values.insert(variable.slug.clone(), value);
        }
    }

    if is_own {
        ui.name_next("reset");
        let tip = match &default {
            Some(default) => format!("Back to the graph's default: {}", prop_display(default)),
            None => "Back to the graph's default".to_string(),
        };
        if Button::new("R").at(reset).tooltip(tip).show(ui).clicked {
            values.remove(&variable.slug);
        }
    }
}

fn edit(ui: &mut Ui, value: &mut PropValue, room: f32) {
    let fill = ui.style().palette.input;
    let drag = |value| DragValue::new(value).height(FIELD_H).fill(fill);
    match value {
        PropValue::Float(x) => {
            drag(x).speed(0.05).width(room.min(80.0)).show(ui);
        }
        PropValue::Int(i) => {
            // Only a change goes back: a large number does not fit an f32.
            let before = *i as f32;
            let mut x = before;
            drag(&mut x)
                .speed(0.05)
                .whole()
                .width(room.min(80.0))
                .show(ui);
            if x != before {
                *i = x.round() as i32;
            }
        }
        PropValue::Bool(on) => {
            Checkbox::new(on, "").show(ui);
        }
        PropValue::Str(text) => {
            TextEdit::new(text)
                .width(room)
                .height(FIELD_H)
                .fill(fill)
                .show(ui);
        }
        PropValue::Vec3(v) => {
            let axis = Palette::invariant_axis();
            let width = (room - 2.0 * GAP) / 3.0;
            let axes = [("X", axis.x), ("Y", axis.y), ("Z", axis.z)];
            for (x, (name, color)) in v.iter_mut().zip(axes) {
                ui.name_next(&name.to_lowercase());
                drag(x).speed(0.05).width(width).axis(name, color).show(ui);
            }
        }
        _ => {}
    }
}

/// The object: its icon and name, which open the list, and the eyedropper.
fn object_field(
    ui: &mut Ui,
    cell: Rect,
    variable: &VarDecl,
    values: &mut ObjectValues,
    rows: &ObjectRows<'_>,
    picking: bool,
    icons: &HashMap<String, TextureId>,
) -> Option<ObjectRequest> {
    let slug = &variable.slug;
    let id = list_id(slug);
    let style = ui.style();
    let object = rows.objects.get(slug);
    let eye = Rect::from_min_size(
        Pos2::new(cell.max.x - FIELD_H, cell.min.y),
        Vec2::splat(FIELD_H),
    );
    let field = Rect::from_min_max(cell.min, Pos2::new(eye.min.x - GAP, cell.max.y));

    let open = Popup::is_open(ui, id);
    ui.name_next("object");
    let resp = ui.interact(id.with("field"), field);
    let (text, color, icon) = match object {
        _ if picking => ("Click an object", style.palette.accent_active, None),
        None => ("Not set", style.palette.text_secondary, None),
        Some(None) => ("Not in the scene", Palette::invariant_status().error, None),
        Some(Some(it)) => (it.name.as_str(), style.palette.text, it.icon),
    };
    if let Some(node) = ui.record(id.with("field"), WidgetKind::ComboBox, "object", field) {
        node.value = Some(text.to_string());
    }
    let border = match open || picking {
        true => style.palette.focus_ring,
        false => style.palette.stroke,
    };
    let fill = match resp.hovered {
        true => style.palette.hover,
        false => style.palette.input,
    };
    ui.painter().rect_filled(field, 3.0, fill);
    ui.painter().rect_stroke(field, 3.0, 1.0, border);
    let mut x = field.min.x + 6.0;
    if let Some(icon) = icon {
        let center = Pos2::new(x + ICON * 0.5, field.center().y);
        paint_icon(ui, icon, center, ICON, own_colors(false));
        x += ICON + 6.0;
    }
    let caret = field.max.x - 16.0;
    line_text(ui, x, field, caret - GAP - x, text, color);
    let glyph = if open { "\u{25B2}" } else { "\u{25BC}" };
    let at = Pos2::new(caret, field.min.y + 6.0);
    let dim = style.palette.text_secondary;
    ui.painter().text(at, glyph, 8.0, dim, None);
    let mut request = None;
    if resp.clicked {
        request = Some(ObjectRequest::StopPicking);
        Popup::toggle(ui, id);
        let memory = &mut ui.ctx_mut().memory;
        memory.data_insert(id.with("search"), String::new());
        memory.data_insert(id.with("focus"), !open);
    }

    ui.name_next("pick");
    let pipette = Button::new("")
        .icon(icons.get("eyedropper").copied())
        .toggled(picking)
        .takes_focus(false)
        .tooltip("Pick it in the scene")
        .at(eye);
    if pipette.show(ui).clicked {
        let slug = slug.clone();
        request = Some(match picking {
            true => ObjectRequest::StopPicking,
            false => ObjectRequest::Pick { slug },
        });
    }

    if Popup::is_open(ui, id) {
        let current = object.and_then(Option::as_ref).map(|it| it.entity);
        match object_list(ui, id, field, rows.choices, current, object.is_some()) {
            Some(Some(object)) => {
                let slug = slug.clone();
                request = Some(ObjectRequest::Set { slug, object });
            }
            Some(None) => {
                values.remove(slug);
            }
            None => {}
        }
    }
    request
}

/// One line of text in the middle of `rect`, cut to `room`.
fn line_text(ui: &mut Ui, x: f32, rect: Rect, room: f32, text: &str, color: Color) {
    let font = ui.style().fonts.body;
    let shown = ui.painter().elide(text, font, room, Elide::End);
    let height = ui.painter().measure_text(&shown, font, None).y;
    let at = Pos2::new(x, rect.center().y - height * 0.5);
    ui.painter().text(at, &shown, font, color, None);
}

/// Search, and the objects by name. Returns the chosen one, `Some(None)` for
/// none.
fn object_list(
    ui: &mut Ui,
    id: Id,
    field: Rect,
    choices: &[Choice],
    current: Option<Entity>,
    is_set: bool,
) -> Option<Option<Entity>> {
    let search_id = id.with("search");
    let memory = &ui.ctx().memory;
    let mut search = memory
        .data_get::<String>(search_id)
        .cloned()
        .unwrap_or_default();
    let focus = memory.data_get::<bool>(id.with("focus")).copied();
    let wanted = search.to_lowercase();
    let found: Vec<&Choice> = choices
        .iter()
        .filter(|c| c.name.to_lowercase().contains(&wanted))
        .collect();

    let mut chosen = None;
    Popup::new(id, field, field.width().max(220.0)).show(ui, |ui| {
        let width = ui.available().width();
        ui.name_next("search");
        TextEdit::new(&mut search)
            .width(width)
            .height(FIELD_H)
            .hint("Search...")
            .request_focus(focus.unwrap_or(false))
            .show_full(ui);
        // The one way back to nothing, out of the way of the search.
        let clear = is_set && wanted.is_empty();
        let rows = found.len() + usize::from(clear);
        if rows == 0 {
            let dim = ui.style().palette.text_secondary;
            Label::new("No object found").color(dim).show(ui);
            return;
        }
        let height = rows.min(LIST_ROWS) as f32 * LIST_ROW_H;
        ScrollArea::new(height).spacing(0.0).show(ui, |ui| {
            if clear && list_row(ui, id.with("clear"), None, false) {
                chosen = Some(None);
            }
            for &it in &found {
                let row = id.with(it.entity.to_bits().get());
                if list_row(ui, row, Some(it), current == Some(it.entity)) {
                    chosen = Some(Some(it.entity));
                }
            }
        });
    });
    let memory = &mut ui.ctx_mut().memory;
    memory.data_insert(search_id, search);
    memory.data_insert(id.with("focus"), false);
    if chosen.is_some() {
        Popup::close(ui, id);
    }
    chosen
}

/// One object of the list, `None` for "Not set".
fn list_row(ui: &mut Ui, id: Id, choice: Option<&Choice>, is_current: bool) -> bool {
    let width = ui.available().width();
    let rect = ui.allocate(Vec2::new(width, LIST_ROW_H));
    // A scene can have thousands.
    let clip = ui.clip_rect();
    if rect.max.y < clip.min.y || rect.min.y > clip.max.y {
        return false;
    }
    let style = ui.style();
    let name = choice.map_or("Not set", |c| c.name.as_str());
    ui.name_next(name);
    let resp = ui.interact(id, rect);
    if let Some(node) = ui.record(id, WidgetKind::Selectable, name, rect) {
        node.checked = Some(is_current);
    }
    if is_current {
        ui.painter().selected_row(rect, 3.0, &style);
    } else if resp.hovered {
        ui.painter().rect_filled(rect, 3.0, style.palette.hover);
    }
    let mut x = rect.min.x + 8.0;
    if let Some(icon) = choice.and_then(|c| c.icon) {
        let center = Pos2::new(x + ICON * 0.5, rect.center().y);
        paint_icon(ui, icon, center, ICON, own_colors(false));
    }
    if choice.is_some() {
        x += ICON + 8.0;
    }
    let mut end = rect.max.x - 8.0;
    if let Some(parent) = choice.and_then(|c| c.parent.as_deref()) {
        let font = style.fonts.small;
        let shown = ui.painter().elide(parent, font, width * 0.35, Elide::End);
        let size = ui.painter().measure_text(&shown, font, None);
        let at = Pos2::new(end - size.x, rect.center().y - size.y * 0.5);
        let dim = style.palette.text_disabled;
        ui.painter().text(at, &shown, font, dim, None);
        end = at.x - 8.0;
    }
    let color = match (choice, is_current) {
        (None, _) => style.palette.text_secondary,
        (_, true) => style.palette.selection_text,
        (_, false) => style.palette.text,
    };
    line_text(ui, x, rect, end - x, name, color);
    resp.clicked
}
