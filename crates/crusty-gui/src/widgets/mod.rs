//! Built-in widgets. Phase 8 adds [`ComboBox`] + [`SelectableValue`], a
//! free-function tooltip helper, and a free-function context-menu
//! helper, all on top of the Phase 3–7 widget set.

mod area;
mod button;
mod button_bar;
mod canvas;
mod checkbox;
mod chip;
mod collapsing;
mod color_field;
mod color_picker;
mod combo_box;
mod context_menu;
mod drag_value;
mod empty_state;
mod form;
mod grid;
mod image;
mod key_caps;
mod label;
mod marked;
mod menu;
mod note;
mod popup;
mod progress;
mod quantity;
mod radio;
mod read_slot;
mod scroll_area;
mod search_field;
mod section_title;
mod segmented;
mod selectable;
mod slider;
mod splitter;
mod table;
mod text_edit;
mod toast;
mod toggle;
mod tooltip;
mod tree;
mod window;

pub use area::Area;
pub use button::{Button, ButtonVariant};
pub use button_bar::ButtonBar;
pub use canvas::{Canvas, CanvasOutput, CanvasScope, CanvasView};
pub use checkbox::{Checkbox, checkbox_lead, paint_checkbox};
pub use chip::{CountChip, FilterChip};
pub use collapsing::CollapsingHeader;
pub use color_field::{ColorField, hex_of};
pub use color_picker::{ColorPicker, ColorPickerOutput, EyedropperState};
pub use combo_box::{ComboBox, paint_field_chevron, paint_field_chevron_in};
pub use context_menu::{context_menu_at, context_menu_for, context_menu_opens};
pub use drag_value::{DragValue, DragValueOutput, MIXED};
pub use empty_state::EmptyState;
pub use form::{
    END_W, FormRow, FormRowOutput, LABEL_ABOVE_H, RESET_BESIDE_W, field_pair, label_width,
};
pub use grid::{Grid, GridUi};
pub use image::{Image, ImageButton};
pub use key_caps::{HintStrip, KeyCaps};
pub use label::Label;
pub use marked::{marked_parts, marked_text, marked_text_family};
pub use menu::MENU_WIDTH;
pub use note::{Note, error_sign, warning_sign};
pub use popup::Popup;
pub use progress::ProgressBar;
pub use quantity::{
    clock_text, decimals_of, format_number, group_digits, in_groups, quantity, unit_suffix,
    with_unit_of,
};
pub use radio::Radio;
pub use read_slot::ReadSlot;
pub use scroll_area::ScrollArea;
pub use search_field::SearchField;
pub use section_title::SectionTitle;
pub use segmented::{SegmentedControl, segmented_width};
pub use selectable::SelectableValue;
pub use slider::Slider;
pub use splitter::{Splitter, splitter_color};
pub use table::{Column, SortDir, Table, TableBody, TableOutput, TableRow};
pub use text_edit::{TextEdit, TextEditOutput};
pub use toast::ToastKind;
pub use toggle::Toggle;
pub use tooltip::{Tooltip, show_tooltip_for};
pub use tree::{TreeDropPos, TreeNode, TreeNodeOutput};
pub use window::{Window, WindowResponse};

use std::ops::RangeInclusive;

use crate::context::Ui;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::{PaintCmd, RectShape, TextureId};
use crate::response::Response;

/// Place a popup of `width` next to `anchor` so it stays inside the screen:
/// prefer below the anchor, then above, then beside it, and over it as a
/// last resort. It starts at the left edge of `anchor`; where it would leave
/// `panel`, the right edges meet, so that it does not cover the panel beside it. Popups are
/// laid out before their height is known, so the height comes from the popup's area size last
/// frame (`area_id`), falling back to `fallback_h` on the first open frame (one-frame
/// correction).
pub(crate) fn popup_pos(
    ui: &Ui,
    area_id: crate::id::Id,
    anchor: Rect,
    panel: Rect,
    width: f32,
    fallback_h: f32,
    gap: f32,
) -> Pos2 {
    const MARGIN: f32 = 4.0;
    let screen = ui.ctx().screen_rect();
    let h = ui
        .ctx()
        .memory
        .area(area_id)
        .map(|a| a.size.y)
        .filter(|h| *h > 0.0)
        .unwrap_or(fallback_h);
    let end = panel.max.x.min(screen.max.x);
    let x = match anchor.min.x + width <= end {
        true => anchor.min.x,
        false => anchor.max.x - width,
    };
    let x = x
        .min(screen.max.x - width - MARGIN)
        .max(screen.min.x + MARGIN);
    let below = anchor.max.y + gap;
    let above = anchor.min.y - gap - h;
    if below + h <= screen.max.y - MARGIN {
        return Pos2::new(x, below);
    }
    if above >= screen.min.y + MARGIN {
        return Pos2::new(x, above);
    }
    let (right, left) = (anchor.max.x + gap, anchor.min.x - gap - width);
    let x = if right + width <= screen.max.x - MARGIN {
        right
    } else if left >= screen.min.x + MARGIN {
        left
    } else {
        x
    };
    let lowest = (screen.max.y - MARGIN - h).max(screen.min.y + MARGIN);
    Pos2::new(x, below.min(lowest))
}

/// Shared keyboard-focus plumbing: registers `id` as focusable in the
/// Ui's scope, claims focus when clicked, and reports Enter/Space
/// activation while focused. Call after pointer click detection and merge
/// the returned `activated` into the click handling. Returns
/// `(focused, activated)`.
pub(crate) fn focus_interact(ui: &mut Ui, id: crate::id::Id, clicked: bool) -> (bool, bool) {
    let scope = ui.area();
    ui.ctx_mut().memory.register_focusable(id, scope);
    if clicked {
        ui.ctx_mut().memory.focused_widget = Some(id);
    }
    let focused = ui.ctx().memory.focused_widget == Some(id);
    (focused, focused && is_activated(ui))
}

/// Whether Enter or Space went down. One that is held is no second click: what it did may have
/// put another button in this place.
fn is_activated(ui: &Ui) -> bool {
    let input = &ui.ctx().input;
    input.key_pressed_initial(crate::input::Key::Enter)
        || input.key_pressed_initial(crate::input::Key::Space)
}

/// [`focus_interact`] for a widget of a toolbar: Tab reaches it, and Enter or
/// Space is a click then. A click with the pointer leaves the keyboard where it
/// was, so that the host's shortcuts go on, and Escape gives it back. Returns
/// `(focused, activated)`.
pub fn tab_stop_interact(ui: &mut Ui, id: crate::id::Id) -> (bool, bool) {
    use crate::input::Key;
    let scope = ui.area();
    ui.ctx_mut().memory.register_focusable(id, scope);
    let focused = ui.ctx().memory.focused_widget == Some(id);
    let activated = focused && is_activated(ui);
    if focused && ui.ctx().input.key_pressed(Key::Escape) {
        ui.ctx_mut().memory.focused_widget = None;
    }
    (focused, activated)
}

/// [`tab_stop_interact`] for a list that the arrow keys go through: it is one stop, and the host's
/// shortcuts go on for what is chosen in it, as after a click on a row. Only if they are
/// `for_this`: those of another panel would act on what is chosen there. Returns whether it has
/// the keyboard.
pub fn list_stop_interact(ui: &mut Ui, id: crate::id::Id, for_this: bool) -> bool {
    let (focused, _) = tab_stop_interact(ui, id);
    if focused && for_this {
        ui.ctx_mut().memory.list_focus = Some(id);
    }
    focused
}

/// The ground of a field drawn as a slot ([`Style::slot_fields`]
/// (crate::style::Style::slot_fields)): dark, lighter with a thin edge under
/// the pointer, an accent edge while it is `busy` (typed in, or open).
pub fn paint_slot(ui: &mut Ui, rect: Rect, fill: Option<Color>, hover: f32, busy: bool) {
    let style = ui.style();
    let p = &style.palette;
    let hover = if busy { 0.0 } else { hover };
    let mut shape = RectShape::fill(
        rect,
        style.rounding.widget,
        fill.unwrap_or(p.input).lerp(p.hover, hover),
    );
    if busy {
        shape = shape.with_stroke(style.metrics.border * 1.5, p.accent_active);
    } else if hover > 0.01 {
        let edge = p.stroke_strong;
        shape = shape.with_stroke(style.metrics.border, edge.with_alpha(edge.a * hover));
    }
    ui.ctx_mut().paint.push(PaintCmd::Rrect(shape));
}

/// Which way a [`paint_chevron`] points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChevronDirection {
    Up,
    Down,
    Left,
    Right,
}

impl ChevronDirection {
    /// The disclosure convention: down when `open`, right when closed.
    pub fn disclosure(open: bool) -> Self {
        if open { Self::Down } else { Self::Right }
    }
}

/// Append a chevron centered at `center`, pointing `toward`. `half` is the
/// half-extent of the glyph; `width` the stroke width. Drawn as two strokes
/// so it never depends on a font's arrow glyph — which some fonts substitute
/// with a color emoji.
pub fn paint_chevron(
    paint: &mut Vec<PaintCmd>,
    center: Pos2,
    half: f32,
    width: f32,
    toward: ChevronDirection,
    color: Color,
) {
    let (cx, cy) = (center.x, center.y);
    // The tip is a quarter-glyph from the center; the feet the other way.
    let q = half * 0.5;
    let (a, mid, b) = match toward {
        ChevronDirection::Down => (
            Pos2::new(cx - half, cy - q),
            Pos2::new(cx, cy + q),
            Pos2::new(cx + half, cy - q),
        ),
        ChevronDirection::Up => (
            Pos2::new(cx - half, cy + q),
            Pos2::new(cx, cy - q),
            Pos2::new(cx + half, cy + q),
        ),
        ChevronDirection::Right => (
            Pos2::new(cx - q, cy - half),
            Pos2::new(cx + q, cy),
            Pos2::new(cx - q, cy + half),
        ),
        ChevronDirection::Left => (
            Pos2::new(cx + q, cy - half),
            Pos2::new(cx - q, cy),
            Pos2::new(cx + q, cy + half),
        ),
    };
    paint.push(PaintCmd::Line {
        from: a,
        to: mid,
        width,
        color,
    });
    paint.push(PaintCmd::Line {
        from: mid,
        to: b,
        width,
        color,
    });
}

/// A cross of two lines, `half` of it on each side of `center`: closes or clears.
pub fn paint_cross(paint: &mut Vec<PaintCmd>, center: Pos2, half: f32, color: Color) {
    for slope in [1.0, -1.0] {
        paint.push(PaintCmd::Line {
            from: Pos2::new(center.x - half, center.y - half * slope),
            to: Pos2::new(center.x + half, center.y + half * slope),
            width: 1.5,
            color,
        });
    }
}

impl Ui<'_> {
    pub fn label(&mut self, text: impl Into<String>) -> Response {
        Label::new(text).show(self)
    }

    /// Label in the bundled mono family, at the style's mono size —
    /// values, paths, shortcuts, logs.
    pub fn mono_label(&mut self, text: impl Into<String>) -> Response {
        let size = self.style().fonts.mono;
        Label::new(text).mono().size(size).show(self)
    }

    pub fn button(&mut self, text: impl Into<String>) -> Response {
        Button::new(text).show(self)
    }

    pub fn checkbox(&mut self, value: &mut bool, label: impl Into<String>) -> Response {
        Checkbox::new(value, label).show(self)
    }

    pub fn radio_value<T: PartialEq + Copy>(
        &mut self,
        selection: &mut T,
        option: T,
        label: impl Into<String>,
    ) -> Response {
        Radio::new(selection, option, label).show(self)
    }

    pub fn slider(&mut self, value: &mut f32, range: RangeInclusive<f32>) -> Response {
        Slider::new(value, range).show(self)
    }

    pub fn drag_value(&mut self, value: &mut f32) -> Response {
        DragValue::new(value).show(self)
    }

    pub fn progress_bar(&mut self, progress: f32) -> Response {
        ProgressBar::new(progress).show(self)
    }

    pub fn image(&mut self, texture: TextureId, size: Vec2) -> Response {
        Image::new(texture, size).show(self)
    }

    pub fn image_button(&mut self, texture: TextureId, size: Vec2) -> Response {
        ImageButton::new(texture, size).show(self)
    }

    pub fn text_edit(&mut self, value: &mut String) -> Response {
        TextEdit::new(value).show(self)
    }

    pub fn collapsing<R>(
        &mut self,
        label: impl Into<String>,
        body: impl FnOnce(&mut Ui) -> R,
    ) -> Response {
        CollapsingHeader::new(label).show(self, body)
    }

    pub fn scroll_area<R>(&mut self, max_height: f32, body: impl FnOnce(&mut Ui) -> R) -> R {
        ScrollArea::new(max_height).show(self, body)
    }

    pub fn grid<R>(
        &mut self,
        id_source: impl Into<String>,
        body: impl FnOnce(&mut GridUi) -> R,
    ) -> R {
        Grid::new(id_source).show(self, body)
    }

    pub fn table(
        &mut self,
        builder: Table,
        body: impl FnOnce(&mut crate::widgets::TableBody),
    ) -> TableOutput {
        builder.show(self, body)
    }

    pub fn selectable_value<T: PartialEq + Copy>(
        &mut self,
        value: &mut T,
        option: T,
        label: impl Into<String>,
    ) -> Response {
        SelectableValue::new(value, option, label).show(self)
    }

    pub fn tooltip_for(&mut self, rect: Rect, text: &str) {
        show_tooltip_for(self, rect, text);
    }

    pub fn context_menu_for(
        &mut self,
        id_source: impl std::hash::Hash,
        rect: Rect,
        body: impl FnOnce(&mut Ui),
    ) {
        context_menu_for(self, id_source, rect, body);
    }

    pub fn tree_node<T, R>(
        &mut self,
        selection: &mut T,
        value: T,
        label: impl Into<String>,
        body: impl FnOnce(&mut Ui, &mut T) -> R,
    ) -> Response
    where
        T: PartialEq + Copy + 'static,
    {
        TreeNode::new(selection, value, label).show(self, body)
    }
}
