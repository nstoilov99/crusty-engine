//! The switch and the list of steps of one kind of snapping, for every editor
//! that snaps, and the button of two parts that it is made of.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::response::Response;
use crusty_gui::widgets::{
    checkbox_lead, format_number, paint_checkbox, paint_chevron, with_unit_of, ChevronDirection,
    DragValue, Label, Popup, SelectableValue, Tooltip,
};

use super::icons::paint_icon;

const SWITCH_W: f32 = 24.0;
/// The least for the value of a split button and the arrow after it.
const LIST_W: f32 = 36.0;
/// Before the value of a split button, and after it to and with the arrow.
const VALUE_PAD: [f32; 2] = [6.0, 16.0];
/// The size of the value in a split button: as the labels of the other tools.
const VALUE_FONT: f32 = 12.0;
/// Between the word of a checkbox and the list of its steps.
const WORD_GAP: f32 = 6.0;
/// How high a tool is.
pub(super) const TOOL_H: f32 = 24.0;
/// Between two kinds of snapping, each of which is two parts already.
pub(super) const SNAP_GAP: f32 = 4.0;
/// A uniform size of icon, centered with padding.
const ICON_PX: f32 = 16.0;
const MENU_W: f32 = 148.0;
const CUSTOM_STEP_W: f32 = 76.0;

/// The line around the tool that has the keyboard.
pub(super) fn focus_ring(ui: &mut Ui, rect: Rect, rounding: Rounding) {
    let style = ui.style();
    ui.painter().focus_ring(rect, rounding, &style);
}

/// The name of a tool under it, for the pointer and for the keyboard.
pub(super) fn tool_tooltip(ui: &mut Ui, rect: Rect, text: &str, focused: bool) {
    let tooltip = Tooltip::new(text);
    if ui.contains_pointer(rect) {
        tooltip.under(rect).show_for(ui, rect);
    } else if focused {
        tooltip.show_focused(ui, rect);
    }
}

/// How a button was asked to open its list.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Opens {
    No,
    ByPointer,
    /// The list takes the keyboard then.
    ByKey,
}

impl Opens {
    /// For a button that says only that it was pressed.
    pub fn by(ui: &Ui, clicked: bool) -> Self {
        match (clicked, ui.ctx().input.pointer_released) {
            (false, _) => Self::No,
            (true, true) => Self::ByPointer,
            (true, false) => Self::ByKey,
        }
    }
}

pub(super) fn paint_icon_centered(
    ui: &mut Ui,
    rect: Rect,
    icon: Option<TextureId>,
    fallback: &str,
    tint: Color,
) {
    if let Some(texture) = icon {
        paint_icon(ui, texture, rect.center(), ICON_PX, tint);
    } else {
        let font = 12.0;
        let size = ui.painter().measure_text(fallback, font, None);
        let c = rect.center();
        ui.painter().text(
            Pos2::new(c.x - size.x * 0.5, c.y - font * 1.25 * 0.5),
            fallback,
            font,
            tint,
            None,
        );
    }
}

/// One kind of snapping: a button that switches it, and the menu of its steps. Every
/// editor that snaps has this one.
pub(super) struct SnapTool {
    pub id: Id,
    /// Its path in the UI tree.
    pub name: &'static str,
    pub tooltip: &'static str,
    pub icon: &'static str,
    /// The word of the checkbox that it is without an `icon`.
    pub word: &'static str,
    pub unit: &'static str,
    pub steps: &'static [f32],
    pub range: RangeInclusive<f32>,
    /// Of a drag over the custom step.
    pub speed: f64,
}

impl SnapTool {
    /// How wide it is: as its longest step needs, whatever `step` is now, so that choosing
    /// another moves nothing beside it. Only a longer one that somebody typed makes it wider.
    pub fn width(&self, ui: &mut Ui, step: f32) -> f32 {
        let switch_w = self.switch_width(ui);
        let steps = self.steps.iter().copied().chain([step]);
        let widths = steps.map(|step| split_width(ui, switch_w, &self.text(step)));
        widths.fold(0.0, f32::max)
    }

    fn switch_width(&self, ui: &mut Ui) -> f32 {
        if !self.icon.is_empty() {
            return SWITCH_W;
        }
        let word = ui.painter().measure_text(self.word, VALUE_FONT, None).x;
        checkbox_lead(&ui.style()) + word.ceil() + WORD_GAP
    }

    /// That of the list of its steps alone.
    pub fn list_width(&self, ui: &mut Ui, step: f32) -> f32 {
        self.width(ui, step) - self.switch_width(ui)
    }

    /// In a menu, over the whole of `row`, with a list `list_w` wide at its right end.
    pub fn show_row(
        &self,
        ui: &mut Ui,
        row: Rect,
        list_w: f32,
        icons: &HashMap<String, TextureId>,
        on: &mut bool,
        step: &mut f32,
    ) {
        self.show_in(ui, row, row.width() - list_w, icons, on, step, None);
    }

    /// Draws it with its top left at `at`, and says how wide it is. `off`: why it cannot be
    /// used now.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &self,
        ui: &mut Ui,
        at: Pos2,
        icons: &HashMap<String, TextureId>,
        on: &mut bool,
        step: &mut f32,
        off: Option<&str>,
    ) -> f32 {
        let width = self.width(ui, *step);
        let switch_w = self.switch_width(ui);
        let rect = Rect::from_min_size(at, Vec2::new(width, TOOL_H));
        self.show_in(ui, rect, switch_w, icons, on, step, off);
        width
    }

    #[allow(clippy::too_many_arguments)]
    fn show_in(
        &self,
        ui: &mut Ui,
        rect: Rect,
        switch_w: f32,
        icons: &HashMap<String, TextureId>,
        on: &mut bool,
        step: &mut f32,
        off: Option<&str>,
    ) {
        let id = self.id;
        // The state in words too: the colour alone must not say it.
        let (state, turn, hint) = match *on {
            true => ("on", "off", "Snapping is on."),
            false => ("off", "on", "Snapping is off. Choosing a step turns it on."),
        };
        let tooltip = format!(
            "{}: {state}\nClick or press Space to turn it {turn}. Hold Ctrl for the opposite.",
            self.tooltip
        );
        let steps = format!("{} step: {}\n{hint}", self.tooltip, self.text(*step));
        let split = split_button_chrome(
            ui,
            rect,
            match self.icon {
                "" => Face::Checkbox(self.word),
                icon => Face::Icon(icons.get(icon).copied(), "\u{2022}"),
            },
            Some((*on, switch_w)),
            &self.text(*step),
            self.name,
            [&tooltip, &steps],
            id,
            off,
        );
        if split.switched {
            *on = !*on;
        }
        let before = *step;
        // A list that a key opened has the keyboard on the step that is chosen.
        popup(ui, id, &split.list, MENU_W, split.opens, |ui, starts| {
            ui.named(self.name, |ui| {
                for &offered in self.steps {
                    let is_current = *step == offered;
                    let row = SelectableValue::new(step, offered, self.text(offered)).show(ui);
                    if starts && is_current {
                        ui.ctx_mut().memory.focused_widget = Some(row.id);
                    }
                }
                ui.separator();
                let height = ui.style().metrics.control_height;
                if !self.steps.contains(step) {
                    let size = Vec2::new(ui.available().width(), height);
                    let row = Rect::from_min_size(ui.cursor(), size);
                    let style = ui.style();
                    let rounding = style.rounding.small;
                    ui.painter().selected_row(row, rounding, &style);
                }
                // A row, so that the word is level with the number in its field.
                ui.row(height, |ui| {
                    // Under the numbers above it.
                    ui.add_space(8.0);
                    Label::new("Custom").show(ui);
                    ui.name_next("custom");
                    DragValue::new(step)
                        .range(self.range.clone())
                        .speed(self.speed)
                        .min_decimals(0)
                        .decimals(5)
                        .unit(self.unit)
                        .width(CUSTOM_STEP_W)
                        .show(ui);
                });
            });
        });
        // Somebody who chooses a step wants it used.
        if *step != before {
            *on = true;
        }
    }

    /// The step with its unit, short enough for the button. The field in the menu has all
    /// digits.
    fn text(&self, step: f32) -> String {
        with_unit_of(&format_number(step, 0, 2), self.unit)
    }
}

/// What the first part of a split button shows.
#[derive(Clone, Copy)]
pub(super) enum Face<'a> {
    /// A picture, or these letters until it is loaded.
    Icon(Option<TextureId>, &'a str),
    /// A checkbox with this word: what is only a word does not look as if it were on or off.
    Checkbox(&'a str),
}

/// What happened to a split button, and where its list hangs.
pub(super) struct Split {
    /// Its switch was pressed.
    pub switched: bool,
    pub opens: Opens,
    /// The part that opens the list, which gets the keyboard back from it.
    pub list: Response,
}

/// How wide a split button is for `value` beside a part of `switch_w`.
pub(super) fn split_width(ui: &mut Ui, switch_w: f32, value: &str) -> f32 {
    let text = ui.painter().measure_text(value, VALUE_FONT, None).x;
    let [before, after] = VALUE_PAD;
    (switch_w + before + text.ceil() + after).max(switch_w + LIST_W)
}

/// Shared chrome for split buttons: an icon that switches something and,
/// beside it, a value with the arrow of a list. Tab goes to each of the two:
/// Enter or Space presses it, and Alt+Down opens the list from either.
/// `switch` is the state and the width of one whose icon switches something, and `None` for one
/// that is only a value: its two parts are one button then. `tooltips` are
/// those of the switch and of the list. `off`: why it cannot be used now.
#[allow(clippy::too_many_arguments)]
pub(super) fn split_button_chrome(
    ui: &mut Ui,
    total_rect: Rect,
    face: Face,
    switch: Option<(bool, f32)>,
    value_text: &str,
    name: &str,
    tooltips: [&str; 2],
    id: Id,
    off: Option<&str>,
) -> Split {
    let on = switch.map(|(on, _)| on);
    let enabled = on == Some(true);
    let between = total_rect.min.x + switch.map_or(SWITCH_W, |(_, width)| width);
    let icon_rect = Rect::from_min_max(total_rect.min, Pos2::new(between, total_rect.max.y));
    let dropdown_rect = match on {
        Some(_) => Rect::from_min_max(Pos2::new(between, total_rect.min.y), total_rect.max),
        None => total_rect,
    };
    let [switch_tip, list_tip] = tooltips;

    // The toggle is `name` and holds its dropdown, `<name>/value`. The
    // tooltip is only its text: copy may be reworded, a path may not.
    ui.name_next(name);
    let usable = off.is_none();
    // One that only shows a value has no switch to stop at.
    let switch = on.map(|_| ui.interact_tab_stop(id.with("icon"), icon_rect));
    ui.record_scope(
        id.with("icon"),
        crusty_gui::ui_tree::WidgetKind::Toggle,
        switch_tip,
        icon_rect,
        |node| {
            node.checked = Some(enabled);
            node.enabled = usable;
        },
    );
    ui.name_next("value");
    let (list, list_focused) = ui.interact_tab_stop(id.with("dd"), dropdown_rect);
    if let Some(node) = ui.record(
        id.with("dd"),
        crusty_gui::ui_tree::WidgetKind::ComboBox,
        list_tip,
        dropdown_rect,
    ) {
        node.value = Some(value_text.to_string());
        node.enabled = usable;
    }
    ui.end_scope();
    let switch_focused = switch.as_ref().is_some_and(|(_, focused)| *focused);
    let switch = switch.map(|(response, _)| response);
    let switch_hovered = switch.as_ref().is_some_and(|it| it.hovered);

    let style = ui.style();
    let r = style.rounding.small.nw;
    let rounding = Rounding::same(r);
    let (left, right) = (
        Rounding {
            nw: r,
            sw: r,
            ne: 0.0,
            se: 0.0,
        },
        Rounding {
            nw: 0.0,
            sw: 0.0,
            ne: r,
            se: r,
        },
    );
    let is_box = matches!(face, Face::Checkbox(_));
    let list_rounding = match on {
        Some(_) if !is_box => right,
        _ => rounding,
    };
    // The list of a checkbox is a field of its own beside it.
    let ground = if is_box { dropdown_rect } else { total_rect };
    let fill = match is_box && usable {
        true => style.palette.input,
        false => style.palette.header,
    };
    // Off it has no ground, as every tool that is off.
    if is_box || on != Some(false) {
        ui.painter().rect_filled(ground, rounding, fill);
    }
    if is_box {
        let (width, edge) = (style.metrics.border, style.palette.stroke);
        ui.painter().rect_stroke(ground, rounding, width, edge);
    }
    // On: the look of every tool that is on, under the switch alone. The list beside it is
    // used in the same way in both states.
    if enabled && usable && !is_box {
        ui.painter().selected_segment(icon_rect, left, &style);
    }
    if on.is_some() && !is_box {
        ui.painter().line_segment(
            Pos2::new(icon_rect.max.x, icon_rect.min.y),
            Pos2::new(icon_rect.max.x, icon_rect.max.y),
            1.0,
            style.palette.stroke,
        );
    }

    // Only what cannot be used now is as dim as something disabled: the step of a
    // snapping that is switched off can still be read, and changed.
    let palette = style.palette;
    let tint = match (usable, enabled) {
        (false, _) => palette.text_disabled,
        (true, true) => palette.text,
        (true, false) => palette.text_secondary,
    };
    match face {
        Face::Icon(icon, fallback) => paint_icon_centered(ui, icon_rect, icon, fallback, tint),
        Face::Checkbox(word) => {
            paint_checkbox(ui, icon_rect, enabled, switch_hovered && usable, usable);
            let height = ui.painter().measure_text(word, VALUE_FONT, None).y;
            let at = Pos2::new(
                icon_rect.min.x + checkbox_lead(&style),
                (icon_rect.center().y - height * 0.5).round(),
            );
            let color = if usable { palette.text } else { tint };
            ui.painter().text(at, word, VALUE_FONT, color, None);
        }
    }
    let value_color = match on {
        Some(_) if !is_box => tint,
        _ if usable => palette.text,
        _ => palette.text_disabled,
    };
    let text_h = ui.painter().measure_text(value_text, VALUE_FONT, None).y;
    let value_at = Pos2::new(
        between + VALUE_PAD[0],
        (total_rect.center().y - text_h * 0.5).round(),
    );
    ui.painter()
        .text(value_at, value_text, VALUE_FONT, value_color, None);

    // The thin arrow of a list.
    let cc = Pos2::new(total_rect.max.x - 8.0, total_rect.center().y);
    let arrow = match usable {
        true => palette.text_secondary,
        false => palette.text_disabled,
    };
    let down = ChevronDirection::Down;
    paint_chevron(ui.painter().paint_mut(), cc, 3.0, 1.2, down, arrow);

    if usable && switch_hovered && !is_box {
        ui.painter()
            .rect_stroke(icon_rect, left, 1.0, style.palette.stroke_strong);
    } else if usable && list.hovered {
        ui.painter().rect_stroke(
            dropdown_rect,
            list_rounding,
            1.0,
            style.palette.stroke_strong,
        );
    }
    if switch_focused {
        focus_ring(ui, icon_rect, left);
    }
    if list_focused {
        focus_ring(ui, dropdown_rect, list_rounding);
    }
    if on.is_some() {
        tool_tooltip(ui, icon_rect, off.unwrap_or(switch_tip), switch_focused);
    }
    tool_tooltip(ui, dropdown_rect, off.unwrap_or(list_tip), list_focused);

    // Alt+Down opens a list from its button, as in a form.
    let input = &ui.ctx().input;
    let alt_down = (switch_focused || list_focused)
        && input.modifiers.contains(Modifiers::ALT)
        && input.key_pressed(Key::ArrowDown);
    let opens = match (usable, alt_down) {
        (false, _) => Opens::No,
        (true, true) => Opens::ByKey,
        (true, false) => Opens::by(ui, list.clicked),
    };
    Split {
        switched: usable && switch.is_some_and(|it| it.clicked),
        opens,
        list,
    }
}

/// The list of the button `opener`, hanging under it: opened or closed as
/// `opens` says, then drawn if it is open. One that a key opened takes the
/// keyboard, and gives it back to its button when it closes.
/// `body` hears whether a key opened it in this frame: it may give the
/// keyboard to the widget of the value that is chosen. Else the first has it.
pub(super) fn popup(
    ui: &mut Ui,
    id: Id,
    opener: &Response,
    width: f32,
    opens: Opens,
    body: impl FnOnce(&mut Ui, bool),
) {
    match opens {
        Opens::No | Opens::ByKey => {}
        Opens::ByPointer => Popup::toggle(ui, id),
    }
    let had_keys = ui.ctx().memory.focused_widget;
    if opens == Opens::ByKey {
        Popup::toggle(ui, id);
    }
    let starts = opens == Opens::ByKey && Popup::is_open(ui, id);
    Popup::new(id, opener.rect, width)
        .opener(opener.id)
        .show(ui, |ui| body(ui, starts));
    if starts && ui.ctx().memory.focused_widget == had_keys {
        ui.ctx_mut().memory.focus_scope_requested = Some(id.with("popup_area"));
    }
}
