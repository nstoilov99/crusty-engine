//! Project Settings ▸ Input, drawn with crusty-gui.
//!
//! Its state is in `input_page`; `input_labels` is what the rows call things.

use crusty_gui::context::Ui;
use crusty_gui::input::MouseButton as CMouseButton;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::widgets::{
    show_tooltip_for, Button, ButtonBar, Checkbox, CollapsingHeader, ComboBox, DragValue, Label,
    SelectableValue, TextEdit,
};

use super::dialogs_crusty::{dialog_window, name_dialog, NameAnswer, NameState};
use super::input_labels;
use super::input_page::{BindingAt, InputPage, Named, CHANGED_OUTSIDE};
use crate::engine::input::action::{GamepadAxisType, GamepadButton, MouseAxisType};
use crate::engine::input::action::{InputSource, KeyCode, MouseButton};
use crate::engine::input::enhanced_action::{EnhancedBinding, InputActionSet, MappingContextEntry};
use crate::engine::input::modifier::{CurveType, DeadZoneKind, InputModifier, SwizzleOrder};
use crate::engine::input::trigger::InputTrigger;
use crate::engine::input::value::InputValueType;

// ── small helpers ───────────────────────────────────────────────────────────

/// Top-left y so text of `font` px sits vertically centered in `rect`.
fn text_y(rect: Rect, font: f32) -> f32 {
    rect.min.y + (rect.height() - font * 1.25) * 0.5
}

/// A label vertically centered against button-height rows.
fn row_label(ui: &mut Ui, text: &str, font: f32, color: Color) {
    let style = ui.style();
    let row_h = style.fonts.body * 1.25 + style.spacing.button_padding.y * 2.0;
    let w = ui.text_mut().measure(text, font, None).x;
    let rect = ui.allocate(Vec2::new(w, row_h));
    ui.painter().text(
        Pos2::new(rect.min.x, text_y(rect, font)),
        text,
        font,
        color,
        None,
    );
}

fn small_button(ui: &mut Ui, text: &str) -> bool {
    let small = ui.style().fonts.small;
    Button::new(text).size(small).show(ui).clicked
}

fn small_red_button(ui: &mut Ui, text: &str) -> bool {
    let small = ui.style().fonts.small;
    Button::new(text).size(small).danger().show(ui).clicked
}

/// Indented block.
fn indent<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        ui.vertical(f)
    })
}

/// One clickable row in a combo popup ("selectable_label" pattern).
fn combo_item(ui: &mut Ui, selected: bool, label: &str) -> bool {
    let mut sel = selected;
    SelectableValue::new(&mut sel, true, label).show(ui).clicked
}

/// Debug-formatted enum combo.
fn enum_combo<T: Copy + PartialEq + std::fmt::Debug>(
    ui: &mut Ui,
    id: String,
    current: &mut T,
    variants: &[T],
    width: f32,
) {
    ComboBox::new(id)
        .selected_text(format!("{:?}", current))
        .width(width)
        .show_ui(ui, |ui| {
            for v in variants {
                SelectableValue::new(current, *v, format!("{:?}", v)).show(ui);
            }
        });
}

fn value_type_combo(ui: &mut Ui, id: String, vt: &mut InputValueType, width: f32) {
    ComboBox::new(id)
        .selected_text(input_labels::format_value_type(*vt))
        .width(width)
        .show_ui(ui, |ui| {
            for v in input_labels::VALUE_TYPES {
                SelectableValue::new(vt, *v, input_labels::format_value_type(*v)).show(ui);
            }
        });
}

/// Combo over string options. Returns true if the value changed.
fn string_combo(ui: &mut Ui, id: String, value: &mut String, options: &[String], width: f32) {
    ComboBox::new(id)
        .selected_text(value.clone())
        .width(width)
        .show_ui(ui, |ui| {
            for opt in options {
                if combo_item(ui, *opt == *value, opt) {
                    *value = opt.clone();
                }
            }
        });
}

fn key_group(ui: &mut Ui, title: &str, keys: &[KeyCode], current: &mut KeyCode) {
    let style = ui.style();
    Label::new(title).size(style.fonts.small).show(ui);
    for k in keys {
        SelectableValue::new(current, *k, format!("{:?}", k)).show(ui);
    }
}

/// Key-code combo with grouped sections.
/// Tall content scrolls via the ComboBox popup height cap.
fn key_combo(ui: &mut Ui, id: String, current: &mut KeyCode) {
    ComboBox::new(id)
        .selected_text(format!("{:?}", current))
        .width(110.0)
        .show_ui(ui, |ui| {
            key_group(ui, "Letters", input_labels::KEY_LETTERS, current);
            ui.separator();
            key_group(ui, "Digits", input_labels::KEY_DIGITS, current);
            ui.separator();
            key_group(ui, "Function", input_labels::KEY_FUNCTION, current);
            ui.separator();
            key_group(ui, "Navigation", input_labels::KEY_NAV, current);
            ui.separator();
            key_group(ui, "Modifiers", input_labels::KEY_MODIFIERS, current);
            ui.separator();
            key_group(ui, "Punctuation", input_labels::KEY_PUNCTUATION, current);
        });
}

/// i32 DragValue (crusty's DragValue is f32-only).
fn drag_i32(ui: &mut Ui, v: &mut i32, min: i32, max: i32, tooltip: Option<&str>) {
    let mut f = *v as f32;
    let r = DragValue::new(&mut f)
        .speed(1.0)
        .decimals(0)
        .range(min as f32..=max as f32)
        .show(ui);
    if let Some(tip) = tooltip {
        if r.hovered {
            show_tooltip_for(ui, r.rect, tip);
        }
    }
    if f != *v as f32 {
        *v = f.round() as i32;
    }
}

fn drag_u32(ui: &mut Ui, v: &mut u32, prefix: &str) {
    let mut f = *v as f32;
    DragValue::new(&mut f)
        .speed(1.0)
        .decimals(0)
        .range(0.0..=1_000_000.0)
        .prefix(prefix)
        .show(ui);
    // Not every number is an f32: one that nobody touched stays as it is.
    if f != *v as f32 {
        *v = f.round().max(0.0) as u32;
    }
}

// ── Project Settings ▸ Input ────────────────────────────────────────────────

/// The rows of the page. The window saves it, with its other pages.
pub(super) fn draw_input_page(ui: &mut Ui, page: &mut InputPage) {
    let spacing = ui.style().spacing.item;
    // The window's own rows have no space between them.
    ui.vertical(|ui| {
        ui.set_spacing(spacing);
        if let Some(why) = page.broken() {
            let error = super::theme::Palette::invariant_status().error;
            Label::new(why).color(error).show(ui);
            Label::new("Repair the file, and the page is here again.").show(ui);
            return;
        }
        let revert = Button::new("Revert")
            .enabled(page.dirty())
            .tooltip("Discard the unsaved changes on this page");
        if revert.show(ui).clicked {
            page.revert();
        }
        if page.changed_outside() {
            let warning = super::theme::Palette::invariant_status().warning;
            Label::new(CHANGED_OUTSIDE).color(warning).show(ui);
            Label::new("Revert takes what it says now. A save is refused until you choose.")
                .show(ui);
            let keep = Button::new("Keep Mine").tooltip("The next save replaces the file");
            if keep.show(ui).clicked {
                page.keep_edits();
            }
        }
        let mut ask = None;
        CollapsingHeader::new("Actions")
            .default_open(true)
            .show(ui, |ui| ask = actions_section(ui, page.edited_mut()));
        let mut listen = None;
        CollapsingHeader::new("Mapping Contexts")
            .default_open(true)
            .show(ui, |ui| {
                let clicked = contexts_section(ui, page.edited_mut());
                ask = ask.take().or(clicked.ask);
                listen = clicked.listen;
            });
        if let Some(what) = ask {
            page.ask_for_name(what);
        }
        if let Some(binding) = listen {
            page.listen(binding);
        }
    });
}

/// The dialogs of the page. Before the window, which reads the same keys.
pub(super) fn input_page_dialogs(ui: &mut Ui, page: &mut InputPage) {
    if page.listening.is_some() {
        listen_dialog(ui, page);
    }
    let Some(mut naming) = page.naming.take() else {
        return;
    };
    let title = match naming.what {
        Named::NewAction => "New Action",
        Named::Action(_) => "Rename Action",
        Named::NewContext => "New Mapping Context",
        Named::Context(_) => "Rename Mapping Context",
    };
    let answer = name_dialog(
        ui,
        [title, "Save", "Name:"],
        &mut naming,
        |naming| (&mut naming.name, &mut naming.just_opened),
        |naming| match naming.name.trim() {
            "" => NameState::Incomplete,
            _ if page.is_taken(naming) => {
                NameState::Blocked("Another one has this name.".to_string())
            }
            _ => NameState::Free,
        },
    );
    match answer {
        None => page.naming = Some(naming),
        Some(answer) => {
            if answer != NameAnswer::Cancel {
                page.give_name(naming);
            }
            ui.ctx_mut().input.consume_keys_and_presses();
            ui.ctx_mut().clear_focus();
        }
    }
}

/// Binds the next key, button or gamepad input. Every key counts, also Escape. The app
/// tells of the keys (`SettingsState::hear`), which the UI knows by their letter and not
/// by their place.
fn listen_dialog(ui: &mut Ui, page: &mut InputPage) {
    let Some(listening) = &mut page.listening else {
        return;
    };
    let heard = listening.heard.take();
    let answer = dialog_window("Listening for Input", 360.0).show(ui, |ui| {
        Label::new("Press a key, a mouse button or a gamepad input.").show(ui);
        ui.add_space(8.0);
        // The row of the button: a press beside it there is no answer.
        let bar = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, 26.0));
        if ButtonBar::new()
            .right(Button::new("Cancel"))
            .show(ui)
            .is_some()
        {
            return Some(None);
        }
        let is_on_bar = ui.contains_pointer(bar);
        let source = heard.or_else(|| (!is_on_bar).then(|| detect_mouse(ui))?);
        source.map(Some)
    });
    let Some(source) = answer.and_then(|answer| answer.inner).flatten() else {
        return;
    };
    if let (Some(source), Some(binding)) = (source, page.listening_binding()) {
        binding.source = source;
    }
    page.listening = None;
    ui.ctx_mut().input.consume_keys_and_presses();
}

/// What was clicked that asks for a name.
fn actions_section(ui: &mut Ui, set: &mut InputActionSet) -> Option<Named> {
    let style = ui.style();
    let mut remove_action: Option<String> = None;
    let mut ask = None;

    for (name, action) in &mut set.actions {
        let id = format!("action_{name}");
        CollapsingHeader::new(name.as_str()).show(ui, |ui| {
            ui.horizontal(|ui| {
                row_label(ui, "Value Type:", style.fonts.body, style.palette.text);
                ui.name_next("Value Type");
                value_type_combo(ui, format!("{id}_vt"), &mut action.value_type, 80.0);
                Checkbox::new(&mut action.consumes_input, "Consumes Input").show(ui);
            });

            Label::new("Triggers:").show(ui);
            trigger_list(ui, &mut action.triggers, &format!("{id}_trig"));

            Label::new("Modifiers:").show(ui);
            modifier_list(ui, &mut action.modifiers, &format!("{id}_mod"));

            ui.horizontal(|ui| {
                let rename = Button::new("Rename…")
                    .size(style.fonts.small)
                    .tooltip("Graphs and the game find an action by its name");
                if rename.show(ui).clicked {
                    ask = Some(Named::Action(name.clone()));
                }
                if small_red_button(ui, "Delete Action") {
                    remove_action = Some(name.clone());
                }
            });
        });
    }

    if let Some(name) = remove_action {
        set.remove_action(&name);
    }

    if Button::new("+ New Action").show(ui).clicked {
        ask = Some(Named::NewAction);
    }
    ask
}

/// What was clicked in the contexts.
#[derive(Default)]
struct ContextClicks {
    ask: Option<Named>,
    listen: Option<BindingAt>,
}

fn contexts_section(ui: &mut Ui, set: &mut InputActionSet) -> ContextClicks {
    let style = ui.style();
    let action_names: Vec<String> = set.actions.keys().cloned().collect();
    let mut clicks = ContextClicks::default();

    let mut remove_ctx = None;
    for (ctx_idx, mctx) in set.contexts.iter_mut().enumerate() {
        let ctx_id = format!("ctx_{}", mctx.name);
        let header = format!("{} (priority: {})", mctx.name, mctx.priority);

        // The header shows the priority too; the name is the context's.
        ui.name_next(&mctx.name);
        CollapsingHeader::new(header)
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    row_label(ui, "Priority:", style.fonts.body, style.palette.text);
                    ui.name_next("Priority");
                    drag_i32(
                        ui,
                        &mut mctx.priority,
                        -1000,
                        1000,
                        Some(
                            "Contexts with a higher priority come first. Their actions that \
                             consume input keep it from the others.",
                        ),
                    );
                });

                let bound: Vec<_> = mctx.entries.iter().map(|e| e.action_name.clone()).collect();
                let mut free = action_names.clone();
                free.retain(|name| !bound.contains(name));
                let mut remove_entry = None;
                for (entry_idx, entry) in mctx.entries.iter_mut().enumerate() {
                    let entry_id = format!("{}_{}", ctx_id, entry.action_name);

                    ui.name_next(&format!("entry {}", entry_idx + 1));
                    CollapsingHeader::new(entry.action_name.as_str()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            row_label(ui, "Action:", style.fonts.body, style.palette.text);
                            ui.name_next("action");
                            string_combo(
                                ui,
                                format!("{entry_id}_an"),
                                &mut entry.action_name,
                                &free,
                                120.0,
                            );
                        });

                        Label::new("Bindings:").show(ui);
                        let value_type = set
                            .actions
                            .get(&entry.action_name)
                            .map_or(InputValueType::Digital, |action| action.value_type);

                        let mut remove_bind = None;
                        for (bi, binding) in entry.bindings.iter_mut().enumerate() {
                            let bind_id = format!("{entry_id}_b{bi}");
                            ui.named(&format!("binding {}", bi + 1), |ui| {
                                ui.horizontal(|ui| {
                                    binding_editor(ui, binding, &bind_id, value_type);
                                    let listen = Button::new("Listen")
                                        .size(style.fonts.small)
                                        .tooltip("Press the input to bind");
                                    if listen.show(ui).clicked {
                                        clicks.listen = Some(BindingAt {
                                            context: ctx_idx,
                                            entry: entry_idx,
                                            binding: bi,
                                        });
                                    }
                                    ui.name_next("remove");
                                    if small_red_button(ui, "X") {
                                        remove_bind = Some(bi);
                                    }
                                });
                                indent(ui, |ui| binding_details(ui, binding, &bind_id));
                            });
                        }
                        if let Some(idx) = remove_bind {
                            entry.bindings.remove(idx);
                        }

                        if small_button(ui, "+ Add Binding") {
                            entry
                                .bindings
                                .push(EnhancedBinding::digital(InputSource::Key(KeyCode::Space)));
                        }
                        if small_red_button(ui, "Remove Entry") {
                            remove_entry = Some(entry_idx);
                        }
                    });
                }
                if let Some(idx) = remove_entry {
                    mctx.entries.remove(idx);
                }

                // An action has one entry in a context, with all its bindings.
                if let Some(name) = free.first() {
                    if small_button(ui, "+ Add Entry") {
                        mctx.entries.push(MappingContextEntry::new(name));
                    }
                }
                ui.horizontal(|ui| {
                    let rename = Button::new("Rename…").size(style.fonts.small).tooltip(
                        "The game turns a context on by its name. global is always on, and \
                         gameplay while it is played",
                    );
                    if rename.show(ui).clicked {
                        clicks.ask = Some(Named::Context(mctx.name.clone()));
                    }
                    if small_red_button(ui, "Delete Context") {
                        remove_ctx = Some(ctx_idx);
                    }
                });
            });
    }
    if let Some(idx) = remove_ctx {
        set.contexts.remove(idx);
    }

    if Button::new("+ New Context").show(ui).clicked {
        clicks.ask = Some(Named::NewContext);
    }
    clicks
}

/// The modifiers of one binding, shown at once if it has any.
fn binding_details(ui: &mut Ui, binding: &mut EnhancedBinding, id: &str) {
    let style = ui.style();
    let modifiers = binding.modifiers.len();
    ui.name_next("details");
    CollapsingHeader::new(format!("Modifiers ({modifiers})"))
        .default_open(modifiers > 0)
        .text_size(style.fonts.small)
        .text_color(style.palette.text_secondary)
        .fit_width(true)
        .show(ui, |ui| {
            modifier_list(ui, &mut binding.modifiers, &format!("{id}_mod"));
        });
}

// ── Binding editor ──────────────────────────────────────────────────────────

fn binding_editor(
    ui: &mut Ui,
    binding: &mut EnhancedBinding,
    id: &str,
    value_type: InputValueType,
) {
    // Source type selector
    let src_label = input_labels::source_type_label(&binding.source);
    ui.name_next("source");
    ComboBox::new(format!("{id}_type"))
        .selected_text(src_label)
        .width(90.0)
        .show_ui(ui, |ui| {
            if combo_item(ui, matches!(binding.source, InputSource::Key(_)), "Key") {
                binding.source = InputSource::Key(KeyCode::Space);
            }
            if combo_item(
                ui,
                matches!(binding.source, InputSource::MouseButton(_)),
                "Mouse Btn",
            ) {
                binding.source = InputSource::MouseButton(MouseButton::Left);
            }
            if combo_item(
                ui,
                matches!(binding.source, InputSource::MouseAxis(_)),
                "Mouse Axis",
            ) {
                binding.source = InputSource::MouseAxis(MouseAxisType::MoveX);
            }
            if combo_item(
                ui,
                matches!(binding.source, InputSource::GamepadButton(_)),
                "GP Button",
            ) {
                binding.source = InputSource::GamepadButton(GamepadButton::South);
            }
            if combo_item(
                ui,
                matches!(binding.source, InputSource::GamepadAxis(_)),
                "GP Axis",
            ) {
                binding.source = InputSource::GamepadAxis(GamepadAxisType::LeftStickX);
            }
        });

    // Value selector
    let val_id = format!("{id}_val");
    ui.name_next("input");
    match &mut binding.source {
        InputSource::Key(key) => key_combo(ui, val_id, key),
        InputSource::MouseButton(btn) => {
            enum_combo(ui, val_id, btn, input_labels::MOUSE_BUTTONS, 110.0)
        }
        InputSource::MouseAxis(axis) => {
            enum_combo(ui, val_id, axis, input_labels::MOUSE_AXES, 110.0)
        }
        InputSource::GamepadButton(btn) => {
            enum_combo(ui, val_id, btn, input_labels::GAMEPAD_BUTTONS, 110.0)
        }
        InputSource::GamepadAxis(axis) => {
            enum_combo(ui, val_id, axis, input_labels::GAMEPAD_AXES, 110.0)
        }
    }

    // Axis contribution
    match value_type {
        InputValueType::Axis1D => {
            ui.name_next("scale");
            DragValue::new(&mut binding.axis_contribution.0)
                .range(-10.0..=10.0)
                .speed(0.1)
                .prefix("val: ")
                .show(ui);
        }
        InputValueType::Axis2D | InputValueType::Axis3D => {
            ui.name_next("x");
            DragValue::new(&mut binding.axis_contribution.0)
                .range(-10.0..=10.0)
                .speed(0.1)
                .prefix("x: ")
                .show(ui);
            ui.name_next("y");
            DragValue::new(&mut binding.axis_contribution.1)
                .range(-10.0..=10.0)
                .speed(0.1)
                .prefix("y: ")
                .show(ui);
        }
        InputValueType::Digital => {}
    }
}

// ── Modifier list editor ────────────────────────────────────────────────────

/// The modifiers of an action or a binding, under `modifiers` in the UI
/// tree: `modifiers/1/lower`, `modifiers/1/remove`, `modifiers/add`.
fn modifier_list(ui: &mut Ui, modifiers: &mut Vec<InputModifier>, id: &str) {
    ui.named("modifiers", |ui| modifier_rows(ui, modifiers, id));
}

fn modifier_rows(ui: &mut Ui, modifiers: &mut Vec<InputModifier>, id: &str) {
    let style = ui.style();
    let mut remove_idx = None;
    for (i, modifier) in modifiers.iter_mut().enumerate() {
        let mod_id = format!("{id}_{i}");
        ui.named(&(i + 1).to_string(), |ui| {
            ui.horizontal(|ui| {
                row_label(
                    ui,
                    input_labels::modifier_label(modifier),
                    style.fonts.small,
                    style.palette.text,
                );
                modifier_params(ui, modifier, &mod_id);
                ui.name_next("remove");
                if small_red_button(ui, "X") {
                    remove_idx = Some(i);
                }
            })
        });
    }
    if let Some(idx) = remove_idx {
        modifiers.remove(idx);
    }

    ui.name_next("add");
    ComboBox::new(format!("{id}_add"))
        .selected_text("+ Add Modifier")
        .width(120.0)
        .show_ui(ui, |ui| {
            if combo_item(ui, false, "Negate") {
                modifiers.push(InputModifier::Negate {
                    x: true,
                    y: false,
                    z: false,
                });
            }
            if combo_item(ui, false, "Swizzle") {
                modifiers.push(InputModifier::Swizzle {
                    order: SwizzleOrder::YXZ,
                });
            }
            if combo_item(ui, false, "DeadZone") {
                modifiers.push(InputModifier::DeadZone {
                    lower: 0.15,
                    upper: 0.95,
                    kind: DeadZoneKind::Radial,
                });
            }
            if combo_item(ui, false, "Scale") {
                modifiers.push(InputModifier::Scale {
                    factor: glam::Vec3::ONE,
                });
            }
            if combo_item(ui, false, "Smooth") {
                modifiers.push(InputModifier::Smooth {
                    speed: 10.0,
                    previous: None,
                });
            }
            if combo_item(ui, false, "ResponseCurve") {
                modifiers.push(InputModifier::ResponseCurve {
                    curve: CurveType::Linear,
                });
            }
            if combo_item(ui, false, "Clamp") {
                modifiers.push(InputModifier::Clamp {
                    min: glam::Vec3::splat(-1.0),
                    max: glam::Vec3::splat(1.0),
                });
            }
        });
}

fn modifier_params(ui: &mut Ui, modifier: &mut InputModifier, id: &str) {
    match modifier {
        InputModifier::Negate { x, y, z } => {
            Checkbox::new(x, "X").show(ui);
            Checkbox::new(y, "Y").show(ui);
            Checkbox::new(z, "Z").show(ui);
        }
        InputModifier::DeadZone { lower, upper, kind } => {
            ui.name_next("lower");
            DragValue::new(lower)
                .range(0.0..=1.0)
                .speed(0.01)
                .prefix("lo:")
                .show(ui);
            ui.name_next("upper");
            DragValue::new(upper)
                .range(0.0..=1.0)
                .speed(0.01)
                .prefix("hi:")
                .show(ui);
            ui.name_next("kind");
            enum_combo(
                ui,
                format!("{id}_dzk"),
                kind,
                &[DeadZoneKind::Radial, DeadZoneKind::PerAxis],
                60.0,
            );
        }
        InputModifier::Scale { factor } => {
            ui.name_next("x");
            DragValue::new(&mut factor.x)
                .speed(0.1)
                .prefix("x:")
                .show(ui);
            ui.name_next("y");
            DragValue::new(&mut factor.y)
                .speed(0.1)
                .prefix("y:")
                .show(ui);
            ui.name_next("z");
            DragValue::new(&mut factor.z)
                .speed(0.1)
                .prefix("z:")
                .show(ui);
        }
        InputModifier::Smooth { speed, .. } => {
            ui.name_next("speed");
            DragValue::new(speed)
                .range(0.1..=100.0)
                .speed(0.5)
                .prefix("spd:")
                .show(ui);
        }
        InputModifier::ResponseCurve { curve } => {
            ui.name_next("curve");
            ComboBox::new(format!("{id}_curve"))
                .selected_text(input_labels::curve_label(curve))
                .width(80.0)
                .show_ui(ui, |ui| {
                    if combo_item(ui, matches!(curve, CurveType::Linear), "Linear") {
                        *curve = CurveType::Linear;
                    }
                    if combo_item(ui, matches!(curve, CurveType::Quadratic), "Quadratic") {
                        *curve = CurveType::Quadratic;
                    }
                    if combo_item(ui, matches!(curve, CurveType::Cubic), "Cubic") {
                        *curve = CurveType::Cubic;
                    }
                });
        }
        InputModifier::Clamp { min, max } => {
            ui.name_next("min");
            DragValue::new(&mut min.x)
                .speed(0.1)
                .prefix("min:")
                .show(ui);
            ui.name_next("max");
            DragValue::new(&mut max.x)
                .speed(0.1)
                .prefix("max:")
                .show(ui);
        }
        InputModifier::Swizzle { order } => {
            ui.name_next("order");
            enum_combo(
                ui,
                format!("{id}_sw"),
                order,
                input_labels::SWIZZLE_ORDERS,
                60.0,
            );
        }
    }
}

// ── Trigger list editor ─────────────────────────────────────────────────────

/// The triggers of an action, under `triggers` in the UI
/// tree, as [`modifier_list`] is.
fn trigger_list(ui: &mut Ui, triggers: &mut Vec<InputTrigger>, id: &str) {
    ui.named("triggers", |ui| trigger_rows(ui, triggers, id));
}

fn trigger_rows(ui: &mut Ui, triggers: &mut Vec<InputTrigger>, id: &str) {
    let style = ui.style();
    let mut remove_idx = None;
    for (i, trigger) in triggers.iter_mut().enumerate() {
        ui.named(&(i + 1).to_string(), |ui| {
            ui.horizontal(|ui| {
                row_label(
                    ui,
                    input_labels::trigger_label(trigger),
                    style.fonts.small,
                    style.palette.text,
                );
                trigger_params(ui, trigger);
                ui.name_next("remove");
                if small_red_button(ui, "X") {
                    remove_idx = Some(i);
                }
            })
        });
    }
    if let Some(idx) = remove_idx {
        triggers.remove(idx);
    }

    ui.name_next("add");
    ComboBox::new(format!("{id}_add"))
        .selected_text("+ Add Trigger")
        .width(110.0)
        .show_ui(ui, |ui| {
            if combo_item(ui, false, "Down") {
                triggers.push(InputTrigger::Down);
            }
            if combo_item(ui, false, "Pressed") {
                triggers.push(InputTrigger::Pressed);
            }
            if combo_item(ui, false, "Released") {
                triggers.push(InputTrigger::Released);
            }
            if combo_item(ui, false, "Held") {
                triggers.push(InputTrigger::Held {
                    duration: 0.5,
                    elapsed: 0.0,
                    fired: false,
                });
            }
            if combo_item(ui, false, "Tap") {
                triggers.push(InputTrigger::Tap {
                    max_duration: 0.3,
                    elapsed: 0.0,
                    was_active: false,
                });
            }
            if combo_item(ui, false, "Pulse") {
                triggers.push(InputTrigger::Pulse {
                    interval: 0.5,
                    trigger_limit: 0,
                    elapsed: 0.0,
                    pulse_count: 0,
                });
            }
            if combo_item(ui, false, "ChordAction") {
                triggers.push(InputTrigger::ChordAction {
                    action_name: String::new(),
                });
            }
        });
}

fn trigger_params(ui: &mut Ui, trigger: &mut InputTrigger) {
    match trigger {
        InputTrigger::Held { duration, .. } => {
            ui.name_next("duration");
            DragValue::new(duration)
                .range(0.01..=10.0)
                .speed(0.05)
                .prefix("dur: ")
                .suffix("s")
                .show(ui);
        }
        InputTrigger::Tap { max_duration, .. } => {
            ui.name_next("max duration");
            DragValue::new(max_duration)
                .range(0.01..=5.0)
                .speed(0.05)
                .prefix("max: ")
                .suffix("s")
                .show(ui);
        }
        InputTrigger::Pulse {
            interval,
            trigger_limit,
            ..
        } => {
            ui.name_next("interval");
            DragValue::new(interval)
                .range(0.01..=10.0)
                .speed(0.05)
                .prefix("int: ")
                .suffix("s")
                .show(ui);
            ui.name_next("limit");
            drag_u32(ui, trigger_limit, "lim: ");
        }
        InputTrigger::ChordAction { action_name } => {
            ui.name_next("action");
            TextEdit::new(action_name).width(120.0).show(ui);
        }
        _ => {}
    }
}

// ── Shared toolbar / status bar for the per-asset editors ──────────────────

// ── Input detection ─────────────────────────────────────────────────────────

fn detect_mouse(ui: &Ui) -> Option<InputSource> {
    let mut presses = ui.ctx().input.button_presses.iter();
    presses.find_map(|b| crusty_button_to_mouse(*b).map(InputSource::MouseButton))
}

fn crusty_button_to_mouse(b: CMouseButton) -> Option<MouseButton> {
    match b {
        CMouseButton::Primary => Some(MouseButton::Left),
        CMouseButton::Secondary => Some(MouseButton::Right),
        CMouseButton::Middle => Some(MouseButton::Middle),
        CMouseButton::Back => Some(MouseButton::Back),
        CMouseButton::Forward => Some(MouseButton::Forward),
        CMouseButton::Other(_) => None,
    }
}
