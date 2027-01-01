//! What a panel says when there is nothing in it.

use std::borrow::Cow;

use super::Button;
use crate::context::Ui;
use crate::math::{Pos2, Rect, Vec2};
use crate::paint::TextureId;
use crate::text::FontFamily;
use crate::ui_tree::WidgetKind;

/// What a panel says when there is nothing in it: what is missing, how to get it, and
/// a button for that if there is one.
pub struct EmptyState<'a> {
    title: Cow<'a, str>,
    /// What a script calls the title and the button.
    names: Option<[&'static str; 2]>,
    hint: &'a str,
    icon: Option<TextureId>,
    button: Option<Button>,
}

impl<'a> EmptyState<'a> {
    pub fn new(title: &'a str) -> Self {
        Self {
            title: Cow::Borrowed(title),
            names: None,
            hint: "",
            icon: None,
            button: None,
        }
    }

    /// For a search without a result, with a button that clears it: [`show`](Self::show)
    /// returns whether to do so.
    pub fn nothing_matches(text: &str) -> Self {
        const MOST: usize = 40;
        let text = text.trim();
        let mut shown: String = text.chars().take(MOST).collect();
        if shown.len() < text.len() {
            shown.push('\u{2026}');
        }
        let mut state = Self::new("").button(Button::new("Clear Search"));
        state.title = Cow::Owned(format!("Nothing matches \u{201C}{shown}\u{201D}"));
        state.names = Some(["nothing_found", "clear_search"]);
        state
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    pub fn icon(mut self, icon: Option<TextureId>) -> Self {
        self.icon = icon;
        self
    }

    pub fn button(mut self, button: Button) -> Self {
        self.button = Some(button);
        self
    }

    /// In the middle of `rect`. Returns whether its button was clicked.
    pub fn show(self, ui: &mut Ui, rect: Rect) -> bool {
        const ICON: f32 = 32.0;
        let style = ui.style();
        let palette = style.palette;
        let font = style.fonts.body;
        let medium = FontFamily::Medium;
        let room = (rect.width() - 24.0).clamp(40.0, 360.0);
        let title = ui
            .painter()
            .measure_text_family(&self.title, font, Some(room), medium);
        let hint = match self.hint {
            "" => Vec2::ZERO,
            hint => ui.painter().measure_text(hint, font, Some(room)),
        };
        let button = self.button.as_ref().map(|button| button.desired_size(ui));
        let icon_h = if self.icon.is_some() {
            ICON + 10.0
        } else {
            0.0
        };
        let hint_h = if hint.y > 0.0 { hint.y + 4.0 } else { 0.0 };
        let button_h = button.map_or(0.0, |size| size.y + 12.0);
        let height = icon_h + title.y + hint_h + button_h;
        let middle = rect.center().x;
        let mut y = (rect.center().y - height * 0.5).max(rect.min.y + 8.0);
        if let Some(icon) = self.icon {
            let center = Pos2::new(middle, y + ICON * 0.5);
            let place = ui.ctx().snap_square(center, ICON);
            ui.painter()
                .image(place, icon, palette.text_secondary.with_alpha(0.7));
            y += icon_h;
        }
        let at = Pos2::new(middle - title.x * 0.5, y);
        ui.painter()
            .text_family(at, &self.title, font, palette.text, Some(room), medium);
        if let Some([name, _]) = self.names {
            let id = ui.alloc_id("empty title");
            ui.name_next(name);
            ui.record(
                id,
                WidgetKind::Label,
                &self.title,
                Rect::from_min_size(at, title),
            );
        }
        y += title.y;
        if hint_h > 0.0 {
            let at = Pos2::new(middle - hint.x * 0.5, y + 4.0);
            ui.painter()
                .text(at, self.hint, font, palette.text_secondary, Some(room));
            y += hint_h;
        }
        let (Some(button), Some(size)) = (self.button, button) else {
            return false;
        };
        let at = Pos2::new(middle - size.x * 0.5, y + 12.0);
        if let Some([_, name]) = self.names {
            ui.name_next(name);
        }
        button.at(Rect::from_min_size(at, size)).show(ui).clicked
    }
}
