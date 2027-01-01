use crate::animation::approach_half_life;
use crate::context::Ui;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::{PaintCmd, RectShape, TextureId};
use crate::response::Response;
use crate::text::FontFamily;

/// Visual role per the design system's button family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    /// Neutral chrome: `header` fill, `stroke` border.
    #[default]
    Standard,
    /// Accent-filled call to action (Save All).
    Primary,
    /// Filled destructive action (Remove) — confirm dialogs.
    Danger,
    /// Quiet destructive action: no fill, danger border + text (inline
    /// Remove / Reset All — filled danger stays in confirm dialogs).
    DangerOutline,
    /// No fill/border at rest; neutral hover fill (Cancel, menu-ish).
    Ghost,
}

/// Edge of a button's icon, and the gap between it and the label.
const ICON: f32 = 16.0;
const ICON_GAP: f32 = 6.0;
/// Room for the caret, and half its width.
const CARET: f32 = 10.0;
const CARET_HALF: f32 = 3.0;

pub struct Button {
    text: String,
    name: Option<&'static str>,
    icon: Option<TextureId>,
    icon_tint: Option<Color>,
    caret: bool,
    tooltip: Option<String>,
    tip_right_of: Option<Rect>,
    rect: Option<Rect>,
    takes_focus: bool,
    tab_stop: bool,
    size: Option<f32>,
    min_size: Option<Vec2>,
    exact_size: Option<Vec2>,
    fill: Option<Color>,
    text_color: Option<Color>,
    variant: ButtonVariant,
    toggled: bool,
    is_open: bool,
    enabled: bool,
}

impl Button {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            name: None,
            icon: None,
            icon_tint: None,
            caret: false,
            tooltip: None,
            tip_right_of: None,
            rect: None,
            takes_focus: true,
            tab_stop: false,
            size: None,
            min_size: None,
            exact_size: None,
            fill: None,
            text_color: None,
            variant: ButtonVariant::Standard,
            toggled: false,
            is_open: false,
            enabled: true,
        }
    }

    /// What scripts call it, for one whose text changes: `Keep 2 of 3`.
    pub fn name(mut self, name: &'static str) -> Self {
        self.name = Some(name);
        self
    }

    pub fn size(mut self, font_size: f32) -> Self {
        self.size = Some(font_size);
        self
    }

    /// Lower bound on the button rect (text + padding still wins when
    /// larger). Useful for square icon-ish buttons with narrow labels.
    pub fn min_size(mut self, size: Vec2) -> Self {
        self.min_size = Some(size);
        self
    }

    /// Pin the button rect to this size regardless of text metrics
    /// (like egui's `add_sized`). The label stays centered.
    pub fn exact_size(mut self, size: Vec2) -> Self {
        self.exact_size = Some(size);
        self
    }

    /// An icon before the label, or alone when the label is empty. It takes
    /// the label's colour.
    pub fn icon(mut self, icon: Option<TextureId>) -> Self {
        self.icon = icon;
        self
    }

    /// It makes something new: `+ Add` in the bar of a panel, and `+ Add Track` below the
    /// list that gets one more, at its left edge. In both it is as wide as its words.
    pub fn add(ui: &Ui, label: impl Into<String>) -> Self {
        Self::new(label).icon(ui.ctx().icons.add)
    }

    /// Override the icon's colour: white for one with colours of its own.
    pub fn icon_tint(mut self, tint: Color) -> Self {
        self.icon_tint = Some(tint);
        self
    }

    /// A small triangle after the label: the button opens a menu.
    pub fn caret(mut self) -> Self {
        self.caret = true;
        self
    }

    /// Shown while the pointer is over the button, also when it is disabled.
    /// It names a button without a label.
    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Draw it here instead of at the layout's cursor, which stays.
    pub fn at(mut self, rect: Rect) -> Self {
        self.rect = Some(rect);
        self
    }

    /// Leave the keyboard to whatever has it. A focused widget keeps the
    /// host's shortcuts from working, and Space or Enter presses it again:
    /// right in a dialog, wrong in a toolbar.
    pub fn takes_focus(mut self, takes_focus: bool) -> Self {
        self.takes_focus = takes_focus;
        self
    }

    /// Its tooltip is at the right of `item`, see [`Tooltip::right_of`](super::Tooltip::right_of),
    /// and not under the button.
    pub fn tooltip_right_of(mut self, item: Rect) -> Self {
        self.tip_right_of = Some(item);
        self
    }

    /// For a button of a toolbar, with [`takes_focus(false)`](Self::takes_focus):
    /// Tab still reaches it, and Enter or Space presses it then. Its tooltip is
    /// under it, also while it has the keyboard.
    pub fn tab_stop(mut self) -> Self {
        self.tab_stop = true;
        self
    }

    /// Override the background fill (hover/press lighten it slightly).
    pub fn fill(mut self, color: Color) -> Self {
        self.fill = Some(color);
        self
    }

    /// Override the label color.
    pub fn text_color(mut self, color: Color) -> Self {
        self.text_color = Some(color);
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn primary(self) -> Self {
        self.variant(ButtonVariant::Primary)
    }

    pub fn danger(self) -> Self {
        self.variant(ButtonVariant::Danger)
    }

    pub fn danger_outline(self) -> Self {
        self.variant(ButtonVariant::DangerOutline)
    }

    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    /// The button is on: the gray ground of what is chosen, with the accent line
    /// at its bottom. The same with and without a label.
    pub fn toggled(mut self, on: bool) -> Self {
        self.toggled = on;
        self
    }

    /// Its menu or list is open: only the gray of what is chosen, since nothing is.
    pub fn open(mut self, is_open: bool) -> Self {
        self.is_open = is_open;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Off while there is a reason, which its tooltip then says:
    /// `Select one object to rename it`.
    pub fn blocked(mut self, why: Option<impl Into<String>>) -> Self {
        if let Some(why) = why {
            self.enabled = false;
            self.tooltip = Some(why.into());
        }
        self
    }

    /// The size `show` takes when no rect is given: icon, label and caret
    /// with the style's padding, or `min_size`/`exact_size` when set. For a
    /// host that places its buttons itself (`at`) and sizes the row to them.
    pub fn desired_size(&self, ui: &mut Ui) -> Vec2 {
        self.measure(ui).size
    }

    fn family(&self) -> FontFamily {
        match self.variant {
            ButtonVariant::Primary => FontFamily::Medium,
            _ => FontFamily::Ui,
        }
    }

    fn measure(&self, ui: &mut Ui) -> Measured {
        let style = ui.style();
        let font_size = self.size.unwrap_or(style.fonts.body);
        let text = ui
            .text_mut()
            .measure_family(&self.text, font_size, None, self.family());
        let icon_w = match (self.icon, self.text.is_empty()) {
            (None, _) => 0.0,
            (Some(_), true) => ICON,
            (Some(_), false) => ICON + ICON_GAP,
        };
        let content_w = icon_w + text.x + if self.caret { CARET } else { 0.0 };
        let min = self.min_size.unwrap_or(Vec2::ZERO);
        let size = self.exact_size.unwrap_or(Vec2::new(
            (content_w + style.spacing.button_padding.x * 2.0).max(min.x),
            match self.size {
                // As high as the fields beside it.
                None => style.metrics.control_height.max(min.y),
                Some(_) => (text.y + style.spacing.button_padding.y * 2.0).max(min.y),
            },
        ));
        Measured {
            font_size,
            text,
            icon_w,
            content_w,
            size,
        }
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let style = ui.style();
        let id = ui.alloc_id(self.name.unwrap_or(&self.text));

        let Measured {
            font_size,
            text: text_size,
            icon_w,
            content_w,
            size: button_size,
        } = self.measure(ui);
        let rect = self.rect.unwrap_or_else(|| ui.allocate(button_size));

        let pointed_at = ui.contains_pointer(rect);
        let hovered = self.enabled && pointed_at;
        let pointer_pressed = ui.ctx().input.pointer_pressed;
        let pointer_released = ui.ctx().input.pointer_released;
        let pointer_down = ui.ctx().input.pointer_down;
        let active_id = ui.ctx().memory.active_widget;
        let mut clicked = false;
        if pointer_pressed && hovered {
            ui.ctx_mut().memory.active_widget = Some(id);
        }
        let is_active = self.enabled && (active_id == Some(id) || (pointer_pressed && hovered));
        let pressed = is_active && pointer_down;
        if pointer_released && is_active && hovered {
            clicked = true;
        }
        let (focused, activated) = if self.takes_focus {
            crate::widgets::focus_interact(ui, id, clicked)
        } else if self.tab_stop {
            crate::widgets::tab_stop_interact(ui, id)
        } else {
            (false, false)
        };
        if self.enabled && activated {
            clicked = true;
        }

        let dt = ui.ctx().dt();
        let mem = ui.ctx_mut().memory.get_or_default(id);
        mem.seen_this_frame = true;
        mem.last_rect = rect;
        let target_hover = if hovered { 1.0 } else { 0.0 };
        let target_press = if pressed { 1.0 } else { 0.0 };
        mem.hover_anim = approach_half_life(
            mem.hover_anim,
            target_hover,
            dt,
            style.motion.hover_half_life,
        );
        mem.press_anim = approach_half_life(
            mem.press_anim,
            target_press,
            dt,
            style.motion.press_half_life,
        );
        let hover_anim = mem.hover_anim;
        let press_anim = mem.press_anim;

        // State ladder: hover = fill one step lighter + stroke_strong;
        // pressed = one step darker; disabled = header fill, 50% stroke,
        // disabled text. Flat — no glow, no border widening.
        let p = &style.palette;
        struct Colors {
            base: Color,
            hover: Color,
            press: Color,
            border: Color,
            border_hover: Color,
            text: Color,
        }
        let c = if !self.enabled && self.variant == ButtonVariant::Ghost {
            Colors {
                base: Color::TRANSPARENT,
                hover: Color::TRANSPARENT,
                press: Color::TRANSPARENT,
                border: Color::TRANSPARENT,
                border_hover: Color::TRANSPARENT,
                text: p.text_disabled,
            }
        } else if !self.enabled {
            Colors {
                base: p.header,
                hover: p.header,
                press: p.header,
                border: p.stroke.with_alpha(p.stroke.a * 0.5),
                border_hover: p.stroke.with_alpha(p.stroke.a * 0.5),
                text: p.text_disabled,
            }
        } else if self.toggled {
            Colors {
                base: p.selection_fill,
                hover: p.selection_fill,
                press: p.selection_fill,
                border: Color::TRANSPARENT,
                border_hover: Color::TRANSPARENT,
                text: p.selection_text,
            }
        } else {
            match self.variant {
                ButtonVariant::Standard => Colors {
                    base: self.fill.unwrap_or(p.header),
                    hover: self.fill.map(|f| lighten(f, 0.05)).unwrap_or(p.hover),
                    press: self.fill.map(|f| darken(f, 0.04)).unwrap_or(p.panel),
                    border: p.stroke,
                    border_hover: p.stroke_strong,
                    text: p.text,
                },
                ButtonVariant::Primary => Colors {
                    base: p.accent_active,
                    hover: lighten(p.accent_active, 0.09),
                    press: darken(p.accent_active, 0.07),
                    border: p.accent_active,
                    border_hover: lighten(p.accent_active, 0.09),
                    text: p.accent_text,
                },
                ButtonVariant::Danger => Colors {
                    base: p.danger,
                    hover: lighten(p.danger, 0.07),
                    press: darken(p.danger, 0.07),
                    border: p.danger,
                    border_hover: lighten(p.danger, 0.07),
                    text: Color::WHITE,
                },
                ButtonVariant::DangerOutline => Colors {
                    base: p.header,
                    hover: p.hover,
                    press: p.panel,
                    border: p.stroke,
                    border_hover: p.stroke_strong,
                    text: p.danger_text,
                },
                ButtonVariant::Ghost => Colors {
                    base: p.hover.with_alpha(0.0),
                    hover: p.hover,
                    press: darken(p.hover, 0.04),
                    border: Color::TRANSPARENT,
                    border_hover: Color::TRANSPARENT,
                    text: p.text_secondary,
                },
            }
        };

        let is_open = self.is_open && self.enabled;
        let mut fill = c.base.lerp(c.hover, hover_anim);
        fill = fill.lerp(c.press, press_anim);
        if is_open {
            fill = p.selection_fill;
        }
        let stroke = c.border.lerp(c.border_hover, hover_anim);
        // A plain fill is opaque whatever its alpha says: this one shows what is
        // under it.
        let see_through = self.variant == ButtonVariant::Ghost && !self.toggled && !is_open;
        let shape = if see_through {
            RectShape::fill_translucent(rect, style.rounding.widget, fill)
        } else {
            RectShape::fill(rect, style.rounding.widget, fill)
        }
        .with_stroke(style.metrics.border, stroke);
        if self.toggled && self.enabled {
            let rounding = style.rounding.widget;
            ui.painter().selected_segment(rect, rounding, &style);
        } else {
            ui.ctx_mut().paint.push(PaintCmd::Rrect(shape));
        }
        // One of a toolbar shows where the keyboard is even while it is off:
        // its tooltip says why.
        if focused && !is_open && (self.enabled || self.tab_stop) {
            ui.painter().focus_ring(rect, style.rounding.widget, &style);
        }

        let text_color = self.text_color.unwrap_or(
            if self.enabled && self.variant == ButtonVariant::Ghost && !self.toggled {
                c.text.lerp(p.text, if is_open { 1.0 } else { hover_anim })
            } else {
                c.text
            },
        );
        let left = rect.min.x + (rect.width() - content_w) * 0.5;
        let mid_y = rect.center().y + press_anim * 1.0;
        if let Some(texture) = self.icon {
            let center = Pos2::new(left + ICON * 0.5, mid_y);
            let icon = PaintCmd::Image {
                rect: ui.ctx().snap_square(center, ICON),
                uv_min: Pos2::new(0.0, 0.0),
                uv_max: Pos2::new(1.0, 1.0),
                tint: match self.toggled {
                    true => text_color,
                    false => self.icon_tint.unwrap_or(text_color),
                },
                texture,
            };
            ui.ctx_mut().paint.push(icon);
        }
        if self.caret {
            let c = Pos2::new(left + content_w - CARET_HALF, mid_y);
            // As in a field with a list.
            super::paint_chevron(
                &mut ui.ctx_mut().paint,
                c,
                CARET_HALF,
                style.fonts.body * 0.11,
                super::ChevronDirection::Down,
                text_color,
            );
        }
        let text_pos = Pos2::new(
            left + icon_w,
            rect.min.y + (rect.height() - text_size.y) * 0.5 + press_anim * 1.0,
        );
        let family = self.family();
        let Ui { ctx, text, .. } = ui;
        text.add_text_family(
            &mut ctx.paint,
            &self.text,
            font_size,
            text_pos,
            text_color,
            None,
            family,
        );

        let label = match &self.tooltip {
            Some(tooltip) if self.text.is_empty() => tooltip,
            _ => &self.text,
        };
        if let Some(name) = self.name {
            ui.name_next(name);
        }
        if let Some(node) = ui.record(id, crate::ui_tree::WidgetKind::Button, label, rect) {
            node.enabled = self.enabled;
            node.checked = self.toggled.then_some(true);
        }
        match (self.tooltip, self.tip_right_of) {
            (Some(tooltip), Some(item)) if pointed_at => {
                super::Tooltip::new(tooltip)
                    .right_of(item)
                    .show_for(ui, rect);
            }
            (Some(tooltip), _) if self.tab_stop && pointed_at => {
                super::Tooltip::new(tooltip).under(rect).show_for(ui, rect);
            }
            (Some(tooltip), _) if self.tab_stop && focused => {
                super::Tooltip::new(tooltip).show_focused(ui, rect);
            }
            (Some(tooltip), _) if pointed_at => super::show_tooltip_for(ui, rect, &tooltip),
            _ => {}
        }
        Response {
            id,
            rect,
            hovered,
            pressed,
            clicked,
            hover_anim,
            press_anim,
        }
    }
}

/// What a button's content measures, and the rect that fits it.
struct Measured {
    font_size: f32,
    text: Vec2,
    icon_w: f32,
    content_w: f32,
    size: Vec2,
}

pub(crate) fn lighten(c: Color, amt: f32) -> Color {
    Color::rgba(
        (c.r + amt).min(1.0),
        (c.g + amt).min(1.0),
        (c.b + amt).min(1.0),
        c.a,
    )
}

pub(crate) fn darken(c: Color, amt: f32) -> Color {
    Color::rgba(
        (c.r - amt).max(0.0),
        (c.g - amt).max(0.0),
        (c.b - amt).max(0.0),
        c.a,
    )
}
