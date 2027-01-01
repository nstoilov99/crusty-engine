//! A variable of the graph in the Details panel: all that can be set on it, the nodes that
//! use it, and the way to delete it. The list of variables only picks one.
//!
//! No edit logic here either: each change is one operation of [`GraphEditorState`], so it
//! undoes as an edit from anywhere else does. What would take something away from nodes
//! that use the variable asks first; the graph's tab puts that question.

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Rounding, Vec2};
use crusty_gui::style::Style;
use crusty_gui::widgets::{
    Button, Checkbox, ComboBox, DragValue, ReadSlot, SelectableValue, TextEdit,
};

use super::graph_dock_panels_crusty::{
    caption, header, labelled_row, name_row, node_list, section, ui_scale, value_now, BodyCtx,
};
use super::graph_editor::{
    pin_type_label, prop_display, variable_use_nodes, GraphDomain, GraphEditorState, Renamed,
    VarConfirm,
};
use super::graph_editor_crusty::{
    type_from_pick, type_pick, var_types, vector_cells, BASE_FIELD_RADIUS, BASE_VEC_GAP, NODE_TEXT,
};
use super::object_values::may_be_per_object;
use super::row_layout::{axis_colors, icon_button, ICON_BUTTON};
use super::theme::tokens::node_tone;
use crate::engine::node_graph::{PinType, PropValue, VarDecl};

/// Of the numbers in front of the entries of a list whose fields need the whole width.
const NUMBER_W: f32 = 22.0;

pub(super) fn variable_body(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    ctx: &BodyCtx,
    slug: &str,
    st: &Style,
    locate: &mut Option<u64>,
) {
    let Some(decl) = state.doc.variable(slug).cloned() else {
        return;
    };
    let root = ctx.root.with(("graph_variable", slug));
    let icon = state.library.icon("node-variable");
    let kind = format!("Variable \u{b7} {}", pin_type_label(&decl.ty));
    let tone = node_tone("Data", None);
    header(ui, icon, &tone, &decl.label, Some(&kind), st);

    let cell = labelled_row(ui, "Name", st);
    let of = Renamed::Variable(decl.slug.clone());
    name_row(ui, state, ctx.registry, of, &decl.label, cell, ctx.root);
    type_rows(ui, state, ctx, &decl, root, st);
    if let Some(group) = &decl.group {
        read_slot(ui, "Group", group, root, st);
    }
    if decl.slug != decl.label {
        read_slot(ui, "Saved as", &decl.slug, root, st);
    }

    section(ui, "Value", st);
    default_row(ui, state, ctx, &decl, root, st);
    if may_be_per_object(state.domain, &decl.ty) {
        let mut per_object = decl.per_object;
        let tip = "Each entity with this graph has its own value, in its Details";
        check_row(ui, "Set per entity", tip, &mut per_object, root, st);
        if per_object != decl.per_object {
            state.set_variable_per_object(slug, per_object, ctx.registry);
        }
    }
    value_now(ui, ctx.anim, slug, st);
    entry_rows(ui, state, ctx, &decl, root, st);

    let mut uses = variable_use_nodes(&state.doc, slug);
    uses.dedup();
    if uses.is_empty() {
        section(ui, "Used by", st);
        caption(ui, "No node uses it.", st);
    } else {
        node_list(ui, state, ctx, "Used by", &uses, st, locate);
    }

    ui.add_space(12.0 * ui_scale(st));
    let delete = Button::new("Delete Variable").danger_outline();
    if delete.show(ui).clicked {
        state.vars.confirm = Some(VarConfirm::Delete {
            slug: slug.to_string(),
            uses: state.variable_usage_count(slug),
        });
    }
}

/// Type, and whether it is a list of that type. Animation parameters have no lists: the
/// compiler refuses them.
fn type_rows(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    ctx: &BodyCtx,
    decl: &VarDecl,
    root: Id,
    st: &Style,
) {
    let domain = state.domain;
    let before = type_pick(domain, &decl.ty);
    let (mut pick, mut array) = before;
    let types = var_types(domain);
    let cell = labelled_row(ui, "Type", st);
    in_field(ui, cell, root.with("type"), |ui| {
        ui.name_next("Type");
        ComboBox::new("graph_variable_type")
            .selected_text(types[pick.min(types.len() - 1)].0)
            .width(cell.width())
            .show_ui(ui, |ui| {
                for (i, (name, _)) in types.iter().enumerate() {
                    SelectableValue::new(&mut pick, i, *name).show(ui);
                }
            });
    });
    if domain == GraphDomain::Script {
        let tip = "Holds a list of values of this type";
        check_row(ui, "Array", tip, &mut array, root, st);
    }
    let ty = type_from_pick(domain, pick, array);
    if (pick, array) == before || ty == decl.ty {
        return;
    }
    match state.variable_usage_count(&decl.slug) {
        0 => {
            state.retype_variable(&decl.slug, ty, ctx.registry);
        }
        uses => {
            let slug = decl.slug.clone();
            state.vars.confirm = Some(VarConfirm::Retype { slug, ty, uses });
        }
    }
}

/// The value the variable starts with. For a list, how many there are: they are below.
fn default_row(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    ctx: &BodyCtx,
    decl: &VarDecl,
    root: Id,
    st: &Style,
) {
    if PropValue::zero_of(&decl.ty).is_none() {
        // Nothing can be written down for this type.
        let text = match (state.domain, decl.per_object) {
            (GraphDomain::Script, true) => "On each entity",
            (GraphDomain::Script, false) => "None",
            _ => "Fired by game",
        };
        return read_slot(ui, "Default", text, root, st);
    }
    let value = match (&decl.ty, &decl.default) {
        (PinType::Array(_), value) => {
            let text = match entries_of(value) {
                [_] => "1 entry".to_string(),
                all => format!("{} entries", all.len()),
            };
            return read_slot(ui, "Default", &text, root, st);
        }
        (_, None) => return read_slot(ui, "Default", "Not set", root, st),
        (_, Some(value)) => value,
    };
    let cell = labelled_row(ui, "Default", st);
    let id = root.with("default");
    let changed = ui.named_field("Default", |ui| literal(ui, cell, &decl.ty, value, id));
    if changed.is_some() {
        state.set_variable_default(&decl.slug, changed, ctx.registry);
    }
}

fn entries_of(default: &Option<PropValue>) -> &[PropValue] {
    match default {
        Some(PropValue::Array(entries)) => entries,
        _ => &[],
    }
}

/// What to do with an entry of a list.
enum EntryEdit {
    Set(PropValue),
    MoveUp,
    Remove,
}

/// One row for each entry of a list, and the button that adds one.
fn entry_rows(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    ctx: &BodyCtx,
    decl: &VarDecl,
    root: Id,
    st: &Style,
) {
    let PinType::Array(ty) = &decl.ty else {
        return;
    };
    if PropValue::zero_of(ty).is_none() {
        return;
    }
    let mut edit = None;
    for (i, entry) in entries_of(&decl.default).iter().enumerate() {
        let left = ui.available().min.x;
        let mut cell = labelled_row(ui, &(i + 1).to_string(), st);
        // Three numbers do not fit in the column of the fields.
        if **ty == PinType::Vec3 {
            cell.min.x = left + NUMBER_W * ui_scale(st);
        }
        let key = ICON_BUTTON * ui_scale(st);
        let keys = Rect::from_min_max(Pos2::new(cell.max.x - key * 2.0, cell.min.y), cell.max);
        cell.max.x = keys.min.x - st.spacing.item * 0.5;
        let id = root.with(("entry", i));
        ui.named(&format!("entry {}", i + 1), |ui| {
            if let Some(value) = literal(ui, cell, ty, entry, id) {
                edit = Some((i, EntryEdit::Set(value)));
            }
            let mut up = icon_button(ui, state.library.icon("arrow-up"), "Move up");
            if i == 0 {
                up = up.enabled(false).icon_tint(st.palette.text_disabled);
            }
            let remove = icon_button(ui, state.library.icon("delete"), "Remove");
            let size = Vec2::splat(key);
            in_cell(ui, keys, id.with("keys"), |ui| {
                ui.name_next("move up");
                if up.exact_size(size).show(ui).clicked {
                    edit = Some((i, EntryEdit::MoveUp));
                }
                ui.name_next("remove");
                if remove.exact_size(size).show(ui).clicked {
                    edit = Some((i, EntryEdit::Remove));
                }
            });
        });
    }
    let slug = &decl.slug;
    match edit {
        Some((i, EntryEdit::Set(value))) => state.set_array_entry(slug, i, value, ctx.registry),
        Some((i, EntryEdit::MoveUp)) => state.move_array_entry(slug, i, i - 1, ctx.registry),
        Some((i, EntryEdit::Remove)) => state.remove_array_entry(slug, i, ctx.registry),
        None => false,
    };
    if Button::add(ui, "Add Entry").show(ui).clicked {
        state.add_array_entry(slug, ctx.registry);
    }
}

/// The field for one value of the type `ty`. A list that was edited by hand can hold others:
/// they are shown, never rewritten.
fn literal(ui: &mut Ui, cell: Rect, ty: &PinType, value: &PropValue, id: Id) -> Option<PropValue> {
    let width = cell.width();
    match (ty, value) {
        (PinType::Bool, PropValue::Bool(before)) => {
            let mut now = *before;
            in_field(ui, middle_of(ui, cell), id, |ui| {
                Checkbox::new(&mut now, "").show(ui);
            });
            (now != *before).then_some(PropValue::Bool(now))
        }
        (PinType::Float, PropValue::Float(before)) => {
            let mut now = *before;
            in_field(ui, cell, id, |ui| {
                DragValue::new(&mut now).width(width).show(ui);
            });
            // By bits: a NaN never equals itself.
            (now.to_bits() != before.to_bits()).then_some(PropValue::Float(now))
        }
        (PinType::Int, PropValue::Int(before)) => {
            let mut now = *before;
            in_field(ui, cell, id, |ui| {
                let field = DragValue::int(&mut now, i32::MIN..=i32::MAX);
                field.speed(0.05).width(width).show(ui);
            });
            (now != *before).then_some(PropValue::Int(now))
        }
        (PinType::String, PropValue::Str(before)) => {
            let mut now = before.clone();
            in_field(ui, cell, id, |ui| {
                TextEdit::new(&mut now).width(width).show(ui);
            });
            (now != *before).then_some(PropValue::Str(now))
        }
        (PinType::Vec3, PropValue::Vec3(before)) => {
            let mut now = *before;
            let gap = BASE_VEC_GAP * ui_scale(&ui.style());
            let axes = ["X", "Y", "Z"].into_iter().zip(axis_colors());
            for ((part, x), (axis, color)) in vector_cells(cell, 3, gap).zip(&mut now).zip(axes) {
                in_field(ui, part, id.with(axis), |ui| {
                    ui.name_next(&axis.to_lowercase());
                    let field = DragValue::new(x).axis(axis, color);
                    field.width(part.width()).show(ui);
                });
            }
            (now.map(f32::to_bits) != before.map(f32::to_bits)).then_some(PropValue::Vec3(now))
        }
        (_, other) => {
            in_field(ui, cell, id, |ui| {
                ReadSlot::new(&prop_display(other)).show(ui);
            });
            None
        }
    }
}

/// What can only be read, on the ground of a slot.
fn read_slot(ui: &mut Ui, label: &str, text: &str, root: Id, st: &Style) {
    let cell = labelled_row(ui, label, st);
    in_field(ui, cell, root.with(label), |ui| {
        ui.name_next(label);
        ReadSlot::new(text).show(ui);
    });
}

fn check_row(ui: &mut Ui, label: &str, tip: &str, on: &mut bool, root: Id, st: &Style) {
    let left = ui.available().min.x;
    let cell = labelled_row(ui, label, st);
    in_field(ui, middle_of(ui, cell), root.with(label), |ui| {
        ui.name_next(label);
        Checkbox::new(on, "").show(ui);
    });
    let row = Rect::from_min_max(Pos2::new(left, cell.min.y), cell.max);
    if ui.contains_pointer(row) {
        ui.tooltip_for(row, tip);
    }
}

/// Where a check box is in `cell`: it is less high than other fields.
fn middle_of(ui: &Ui, cell: Rect) -> Rect {
    let side = ui.style().sizes.checkbox;
    let at = Pos2::new(cell.min.x, cell.center().y - side * 0.5);
    Rect::from_min_size(at, Vec2::new(cell.width(), side))
}

/// Draw a field in `cell` as the values of a node are drawn.
pub(super) fn in_field(ui: &mut Ui, cell: Rect, id: Id, field: impl FnOnce(&mut Ui)) {
    let saved = ui.ctx().style;
    let style = &mut ui.ctx_mut().style;
    style.fonts.body *= NODE_TEXT;
    style.rounding.widget = Rounding::same(BASE_FIELD_RADIUS * ui_scale(&saved));
    style.slot_fields = true;
    in_cell(ui, cell, id, field);
    ui.ctx_mut().style = saved;
}

fn in_cell(ui: &mut Ui, cell: Rect, id: Id, content: impl FnOnce(&mut Ui)) {
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    ui.run_at(cell, Direction::LeftToRight, id, options, content);
}
