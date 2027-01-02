//! What plays a sound or a clip: the buttons, the field with the time and the keys, which are
//! the same for both.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{Button, ButtonVariant, DragValue};
use std::collections::HashMap;

use super::timeline::time_in_words;
use super::{bar_button, in_place, Panel};
use crate::engine::editor::icons::{own_colors, paint_icon};
use crate::engine::editor::pick_list::line_text;

/// Of the field with a time.
pub(super) const TIME_W: f32 = 84.0;
/// The bar has the buttons for a step if it is at least this wide.
const STEPS_FROM: f32 = 420.0;
/// How far an arrow key goes in a clip and a curve: one frame at the preview rate.
pub(super) const STEP: f32 = 1.0 / 30.0;

/// How far one step goes, and what the tooltip says of it.
#[derive(Clone, Copy)]
pub(super) struct Step {
    pub seconds: f32,
    pub words: &'static str,
}

pub(crate) struct Transport {
    pub id: Id,
    /// What it plays, for the tooltip: the toolbar of the editor plays the scene.
    pub what: &'static str,
    pub is_running: bool,
    pub is_looped: bool,
    /// In seconds.
    pub now: f32,
    pub length: f32,
    /// Why it cannot play now: the tooltip of Play, which is off.
    pub blocked: Option<&'static str>,
    /// What stands beside the time while it is blocked, with the sign of a warning. The
    /// tooltip of Play is at the right of these words then, and goes on with what to do:
    /// what is below the bar stays to be read.
    pub beside: Option<&'static str>,
}

/// What the user wants of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Wish {
    PlayOrPause,
    /// And stay there.
    ToStart,
    GoTo(f32),
    /// Start again at the end, or not.
    Loop(bool),
}

impl Transport {
    /// At the left end of `bar`. Returns where the rest of the bar begins.
    pub(super) fn show(self, ui: &mut Ui, bar: Rect, panel: &Panel) -> (Option<Wish>, f32) {
        let frame = Step {
            seconds: STEP,
            words: "1 frame (1/30 s)",
        };
        self.with_step(ui, bar, panel, frame)
    }

    /// The same with steps of this length.
    pub(super) fn with_step(
        self,
        ui: &mut Ui,
        bar: Rect,
        panel: &Panel,
        step: Step,
    ) -> (Option<Wish>, f32) {
        self.controls_with_step(ui, bar, panel.icons, panel.has_keys, false, step)
    }

    /// Curve authors can also place a key past the current end.
    pub fn controls(
        self,
        ui: &mut Ui,
        bar: Rect,
        icons: &HashMap<String, TextureId>,
        has_keys: bool,
        extend: bool,
    ) -> (Option<Wish>, f32) {
        let step = Step {
            seconds: STEP,
            words: "1/30 s",
        };
        self.controls_with_step(ui, bar, icons, has_keys, extend, step)
    }

    fn controls_with_step(
        self,
        ui: &mut Ui,
        bar: Rect,
        icons: &HashMap<String, TextureId>,
        has_keys: bool,
        extend: bool,
        by: Step,
    ) -> (Option<Wish>, f32) {
        let icon_for = |name: &str| icons.get(name).copied();
        let style = ui.style();
        let (pad, height) = (style.spacing.padding, style.metrics.control_height);
        let step = height + 4.0;
        let mut left = bar.min.x + pad;
        let mut wish = self.by_key(ui, has_keys, by.seconds);

        // Play comes last: its tooltip can go by what is after the time.
        let at_play = left;
        left += step;
        if start_button(ui, bar, left, icon_for("step")) {
            wish = Some(Wish::ToStart);
        }
        left += step;
        let steps = [
            ("Step back", "arrow-left", "Step Back (Left)", -by.seconds),
            (
                "Step forward",
                "arrow-right",
                "Step Forward (Right)",
                by.seconds,
            ),
        ];
        // The keys are left in a narrow tab.
        let steps = steps.iter().filter(|_| bar.width() >= STEPS_FROM);
        for (name, icon, tip, seconds) in steps {
            let tip = format!("{tip}\n{}", by.words);
            let button = bar_button(ui, bar, left, name, icon_for(icon), &tip);
            if button.show(ui).clicked {
                wish = Some(self.go(self.now + seconds));
            }
            left += step;
        }
        let tip = match self.is_looped {
            true => "Loop\nStarts again at the end. Click to play it once",
            false => "Loop\nPlays once now. Click to start again at the end",
        };
        let icon = icon_for("loop");
        let button = bar_button(ui, bar, left, "Loop", icon, tip).toggled(self.is_looped);
        if button.show(ui).clicked {
            wish = Some(Wish::Loop(!self.is_looped));
        }
        left += step + pad;

        let min = Pos2::new(left, bar.center().y - height * 0.5);
        let place = Rect::from_min_size(min, Vec2::new(TIME_W, height));
        let mut now = self.now;
        let is_set = in_place(ui, self.id, place, |ui| {
            ui.name_next("now");
            time_field(&mut now, if extend { f32::MAX } else { self.length })
                .show_full(ui)
                .changed
        });
        if is_set {
            wish = Some(Wish::GoTo(now));
        }
        left = place.max.x + 6.0;
        let text = format!("of {}", time_in_words(self.length));
        let size = ui.painter().measure_text(&text, style.fonts.body, None).x;
        let color = style.palette.text_secondary;
        line_text(ui, left, bar, size + 1.0, &text, color);
        left += size + 2.0 * pad;
        let why = self.beside.filter(|_| self.blocked.is_some()).map(|why| {
            let words = why_not(ui, bar, left, why, icon_for("warning"));
            left = words.max.x + 2.0 * pad;
            words
        });

        // Not the green one of the toolbar, which plays the game.
        let (icon, tip) = match (self.blocked, self.is_running) {
            (Some(why), _) => ("caret-right", why.to_string()),
            (None, true) => ("pause", format!("Pause {} (Space)", self.what)),
            (None, false) => ("caret-right", format!("Play {} (Space)", self.what)),
        };
        let play = bar_button(ui, bar, at_play, "Play", icon_for(icon), &tip);
        // The one that has a ground of its own while nothing is on: it is what most come
        // for, and its small arrow alone is lost beside the others.
        let play = play.variant(ButtonVariant::Standard);
        let play = match (self.blocked, why) {
            (None, _) => play.icon_tint(style.palette.text),
            (Some(_), None) => play.icon_tint(style.palette.text_disabled).enabled(false),
            (Some(_), Some(words)) => play
                .icon_tint(style.palette.text_disabled)
                .enabled(false)
                .tooltip_right_of(words),
        };
        if play.show(ui).clicked {
            wish = Some(Wish::PlayOrPause);
        }
        (wish, left)
    }

    fn go(&self, to: f32) -> Wish {
        Wish::GoTo(to.clamp(0.0, self.length))
    }

    fn by_key(&self, ui: &Ui, has_keys: bool, step: f32) -> Option<Wish> {
        if !has_keys || !ui.ctx().input.modifiers.is_empty() {
            return None;
        }
        if ui.ctx().input.key_pressed(Key::Space) && self.blocked.is_none() {
            return Some(Wish::PlayOrPause);
        }
        // The arrows are for the control that has the keyboard, if one has.
        if ui.ctx().memory.focused_widget.is_some() {
            return None;
        }
        let keys = [
            (Key::Home, Wish::ToStart),
            (Key::End, self.go(self.length)),
            (Key::ArrowLeft, self.go(self.now - step)),
            (Key::ArrowRight, self.go(self.now + step)),
        ];
        let mut pressed = keys
            .into_iter()
            .filter(|(key, _)| ui.ctx().input.key_pressed(*key));
        pressed.next().map(|(_, wish)| wish)
    }
}

/// Why nothing plays, in the bar from `left` on: the sign of a warning and its words.
/// Returns where they are.
fn why_not(ui: &mut Ui, bar: Rect, left: f32, why: &str, sign: Option<TextureId>) -> Rect {
    const SIGN: f32 = 16.0;
    const GAP: f32 = 6.0;
    let style = ui.style();
    let words = ui.painter().measure_text(why, style.fonts.body, None).x;
    let mut at = left;
    if let Some(sign) = sign {
        let center = Pos2::new(at + SIGN * 0.5, bar.center().y);
        paint_icon(ui, sign, center, SIGN, own_colors(false));
        at += SIGN + GAP;
    }
    line_text(ui, at, bar, words + 1.0, why, style.palette.text);
    let rect = Rect::from_min_max(Pos2::new(left, bar.min.y), Pos2::new(at + words, bar.max.y));
    ui.name_next("why not");
    let id = Id::new(("why it does not play", left.to_bits()));
    ui.record_named(id, WidgetKind::Label, why, rect);
    rect
}

/// The icon of one step on, the other way round.
fn start_button(ui: &mut Ui, bar: Rect, left: f32, icon: Option<TextureId>) -> bool {
    const ICON: f32 = 16.0;
    let size = ui.style().metrics.control_height;
    let at = Pos2::new(left, bar.center().y - size * 0.5);
    ui.name_next("To start");
    let button = Button::new("").ghost().takes_focus(false);
    let button = button.tooltip("To Start (Home)");
    let button = button.at(Rect::from_min_size(at, Vec2::splat(size)));
    let response = button.show(ui);
    if let Some(texture) = icon {
        let palette = ui.style().palette;
        let tint = match response.hovered {
            true => palette.text,
            false => palette.text_secondary,
        };
        let rect = ui.ctx().snap_square(response.rect.center(), ICON);
        ui.ctx_mut().paint.push(PaintCmd::Image {
            rect,
            uv_min: Pos2::new(1.0, 0.0),
            uv_max: Pos2::new(0.0, 1.0),
            tint,
            texture,
        });
    }
    response.clicked
}

pub(super) fn time_field(time: &mut f32, length: f32) -> DragValue<'_> {
    DragValue::new(time)
        .range(0.0..=length)
        .speed(0.005)
        .unit("s")
        .width(TIME_W)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::editor::panel_input_tests::Screen;
    use crusty_gui::input::Modifiers;
    #[test]
    fn plain_keys() {
        let Some(mut screen) = Screen::new(0, |ui, _, count, _| {
            let play = Transport {
                id: Id::new("test"),
                what: "clip",
                is_running: false,
                is_looped: false,
                now: 0.0,
                length: 1.0,
                blocked: None,
                beside: None,
            };
            if play.by_key(ui, true, STEP).is_some() || super::super::plain_key(ui, Key::Char('f'))
            {
                *count += 1;
            }
        }) else {
            return;
        };
        screen.key(Key::Space, Modifiers::SHIFT);
        screen.key(Key::Char('f'), Modifiers::CTRL);
        assert_eq!(screen.state, 0);
        screen.key(Key::Space, Modifiers::empty());
        screen.key(Key::Char('f'), Modifiers::empty());
        assert_eq!(screen.state, 2);
    }
}
