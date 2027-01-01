//! Shared canvas, hint and scrollable Details column for asset tabs.
use std::collections::HashMap;
use std::time::Instant;

use super::asset_browser::BrowserKind;
use super::asset_browser_crusty::type_color;
use super::file_menu::{self, FileMenu};
use super::hints::leave_hints;
use super::property_panel::{self, header, rows_area, Bar, Tile};
use super::row_layout::icon_button;
use crate::engine::assets::asset_source::{folder_shown, with_slashes};
use crate::engine::assets::import::asset_label;
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::widgets::{show_tooltip_for, Popup, Splitter};

pub struct DocumentFrame<'a> {
    pub path: &'a str,
    /// The picture, the colour and the words of the header, as in the asset browser.
    pub kind: BrowserKind,
    pub icons: &'a HashMap<String, TextureId>,
    /// What the mouse and the keys do in the canvas. See [`leave_hints`].
    pub hints: &'a [(&'a str, &'a str)],
    /// What can be done with the file. The caller does it, after the frame is drawn.
    pub file: &'a FileMenu,
    /// What the details are about, if that is only a part of the document.
    pub part: Option<Part<'a>>,
}

/// A row of a table, for the header of the details.
pub struct Part<'a> {
    pub name: &'a str,
    /// Where it is: `Row 3 of abilities`.
    pub kind: &'a str,
    /// A file stem in `engine/icons`.
    pub icon: &'a str,
    pub color: Color,
    /// What can be done with it, at the end of the header.
    pub menu: Option<PartMenu<'a>>,
}

/// The menu of a part of a document: three dots at the end of its header, as the menu of a
/// file has where the header is that of the file.
pub struct PartMenu<'a> {
    /// Its name for a script: `Row`.
    pub word: &'a str,
    pub tip: &'a str,
    /// The rows of the menu.
    pub entries: &'a dyn Fn(&mut Ui),
}

/// The least width of the menu of a part.
const PART_MENU_W: f32 = 196.0;

impl DocumentFrame<'_> {
    /// The canvas runs first so its selection is visible in Details this frame.
    pub fn show<T, R>(
        &self,
        ui: &mut Ui,
        rect: Rect,
        state: &mut T,
        canvas: impl FnOnce(&mut Ui, Rect, &mut T) -> R,
        details: impl FnOnce(&mut Ui, &mut T),
    ) -> R {
        self.split(ui, rect, state, canvas, |ui, state| {
            self.details(ui, ui.available(), |ui| details(ui, state))
        })
    }

    /// For details that are not only [`details`](Self::details).
    pub fn split<T, R>(
        &self,
        ui: &mut Ui,
        rect: Rect,
        state: &mut T,
        canvas: impl FnOnce(&mut Ui, Rect, &mut T) -> R,
        details: impl FnOnce(&mut Ui, &mut T),
    ) -> R {
        self.split_some(ui, rect, state, canvas, Some(details))
    }

    /// [`split`](Self::split), or the canvas over the whole tab while the details are put
    /// away: `None`.
    pub fn split_some<T, R>(
        &self,
        ui: &mut Ui,
        rect: Rect,
        state: &mut T,
        canvas: impl FnOnce(&mut Ui, Rect, &mut T) -> R,
        details: Option<impl FnOnce(&mut Ui, &mut T)>,
    ) -> R {
        let st = ui.style();
        let id = Id::new(("document_frame", self.path));
        let s = st.metrics.control_height / 24.0;
        let opts = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let shared = std::cell::RefCell::new(state);
        ui.run_at(rect, Direction::TopDown, id, opts, |ui| {
            let width = rect.width().max(1.0);
            let default = (1.0 - 360.0 * s / width).max(0.35);
            Splitter::horizontal("Details")
                .default_ratio(default)
                .min_sizes(180.0 * s, 260.0 * s)
                .show_some(
                    ui,
                    |ui| {
                        let body = ui.available();
                        leave_hints(ui, body, self.hints);
                        ui.run_at(body, Direction::TopDown, id.with("canvas"), opts, |ui| {
                            ui.set_clip(body.intersect(ui.clip_rect()));
                            // Small text on a picture or a grid.
                            ui.heavier_text(|ui| canvas(ui, body, &mut shared.borrow_mut()))
                        })
                        .0
                    },
                    details.map(|details| |ui: &mut Ui| details(ui, &mut shared.borrow_mut())),
                )
                .0
        })
        .0
    }

    /// The header and the sections. Used alone for a document that is nothing else.
    pub fn details(&self, ui: &mut Ui, rect: Rect, body: impl FnOnce(&mut Ui)) {
        let options = UiOptions {
            padding: Vec2::new(0.0, 4.0),
            spacing: 0.0,
        };
        let color = ui.style().palette.panel;
        ui.painter().rect_filled(rect, 0.0, color);
        let id = details_id(self.path);
        let wanted = ui.ctx_mut().memory.data_remove::<Reveal>(id);
        ui.run_at(rect, Direction::TopDown, id, options, |ui| {
            self.header(ui);
            let wanted = wanted.map(|it| (it.top, it.bottom));
            rows_area(ui, wanted, |ui| {
                let start = ui.cursor().y;
                let memory = &mut ui.ctx_mut().memory;
                memory.data_insert(id.with("start"), start);
                body(ui);
            });
        });
    }

    fn header(&self, ui: &mut Ui) {
        let icon = |stem: &str| self.icons.get(stem).copied();
        let file = asset_label(self.path);
        // Its folder is part of what it is: files of one name are in several.
        let path = with_slashes(self.path.as_ref());
        let of_file = match path.rsplit_once('/') {
            Some((folder, _)) => format!("{} \u{B7} {folder}/", self.kind.name),
            None => format!("{} \u{B7} {}", self.kind.name, folder_shown("")),
        };
        let (tile, name, kind) = match &self.part {
            Some(part) => {
                let (icon, color) = (icon(part.icon), part.color);
                (Tile { icon, color }, part.name, part.kind)
            }
            None => {
                let (icon, color) = (icon(self.kind.icon), type_color(self.kind.ty));
                (Tile { icon, color }, file, of_file.as_str())
            }
        };
        let top = ui.cursor();
        let mut header = header(ui, tile);
        let menu = self.part.as_ref().and_then(|part| part.menu.as_ref());
        let dots = menu.map(|menu| icon_button(ui, icon("more"), menu.tip).tab_stop());
        let size = match &dots {
            None if self.file.is_elsewhere() => Vec2::ZERO,
            _ => file_menu::SIZE,
        };
        let middle = (header.line.min.y + header.small.max.y) * 0.5;
        let button = Pos2::new(header.line.max.x - size.x, middle - size.y * 0.5);
        for line in [&mut header.line, &mut header.small] {
            line.max.x = (button.x - 6.0).max(line.min.x);
        }
        header.say(ui, name, kind);
        // A menu opens under the header, and not over its second line.
        let below = ui.cursor().y;
        let place = Rect::from_min_size(button, size);
        match (menu, dots) {
            (Some(menu), Some(dots)) => {
                let list = Id::new(("part actions", self.path));
                ui.name_next(menu.word);
                let caret = dots.open(Popup::is_open(ui, list)).at(place).show(ui);
                if caret.clicked {
                    Popup::toggle(ui, list);
                }
                // The right edges meet: the panel ends there.
                let left = (place.max.x - PART_MENU_W).min(place.min.x);
                let anchor =
                    Rect::from_min_max(Pos2::new(left, place.min.y), Pos2::new(place.max.x, below));
                Popup::new(list, anchor, PART_MENU_W)
                    .opener(caret.id)
                    .show(ui, |ui| (menu.entries)(ui));
            }
            _ if self.file.is_elsewhere() => {}
            _ => self.file.show(ui, place, below, icon("more")),
        }
        let rect = Rect::from_min_max(top, Pos2::new(button.x, ui.cursor().y));
        let tip = match self.part {
            Some(_) => format!("{name}\n{}", self.path),
            None => self.path.to_string(),
        };
        show_tooltip_for(ui, rect, &tip);
    }
}

/// What of the details is to come into sight, from where they begin.
#[derive(Clone, Copy)]
struct Reveal {
    top: f32,
    bottom: f32,
}

fn details_id(path: &str) -> Id {
    Id::new(("asset_details", path))
}

/// In the next frame the details of the document at `path` scroll to `rect`, which is in them.
pub fn reveal(ui: &mut Ui, path: &str, rect: Rect) {
    let id = details_id(path);
    let memory = &mut ui.ctx_mut().memory;
    if let Some(start) = memory.data_get::<f32>(id.with("start")).copied() {
        let (top, bottom) = (rect.min.y - start, rect.max.y - start);
        memory.data_insert(id, Reveal { top, bottom });
    }
}

/// How long a note of what was done is there.
const NOTE_MS: f32 = 1800.0;

/// "Undone: Move Key" and what is like it, at the middle of the bottom of the `document`,
/// in every editor at the same place. It goes by itself, and is taken out of `note` then.
pub fn done_note(ui: &mut Ui, document: Rect, note: &mut Option<(String, Instant)>) {
    let Some((text, at)) = note.clone() else {
        return;
    };
    let age = crate::engine::utils::clock::elapsed(at).as_millis() as f32 / NOTE_MS;
    if age >= 1.0 {
        *note = None;
        return;
    }
    // It holds, then fades over the last third.
    let alpha = (1.0 - (age - 0.66) / 0.34).clamp(0.0, 1.0);
    let style = ui.style();
    let font = style.fonts.body;
    let pad = style.spacing.padding;
    let height = style.metrics.control_height;
    let mut painter = ui.painter();
    let words = painter.measure_text(&text, font, None);
    let width = words.x + pad * 2.0;
    let chip = Rect::from_min_size(
        Pos2::new(
            document.center().x - width * 0.5,
            document.max.y - 12.0 - height,
        ),
        Vec2::new(width, height),
    );
    // No edge, so that it does not look like a button.
    let ground = style.palette.elevated.with_alpha(alpha);
    painter.rect_filled(chip, style.rounding.small, ground);
    let at = Pos2::new(chip.min.x + pad, chip.center().y - words.y * 0.5);
    let color = style.palette.text_secondary.with_alpha(alpha);
    painter.text(at, &text, font, color, None);
}

/// A bar over the full width, and rows below it: `body` draws one after the other.
pub fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    section_that_is(ui, title, None, None, body);
}

/// With the `state` that it is in behind the title, and while it is closed with how many are in it.
pub fn section_that_is(
    ui: &mut Ui,
    title: &str,
    state: Option<&str>,
    count: Option<usize>,
    body: impl FnOnce(&mut Ui),
) {
    let id = ui.alloc_id(("properties", title));
    let bar = Bar {
        id: Some(id),
        state,
        count,
        ..Bar::new(None, title)
    };
    property_panel::section(ui, bar, body);
}

/// Who has the file in it. Many of them are folded, and the bar says how many. `count` is `None`
/// until somebody looked.
pub fn section_of_users(ui: &mut Ui, count: Option<usize>, body: impl FnOnce(&mut Ui)) {
    const MOST: usize = 3;
    // Another section until then: it opens by what was found.
    let id = ui.alloc_id(("properties", "Used by", count.is_some()));
    let bar = Bar {
        id: Some(id),
        count,
        is_open: count.is_none_or(|count| count <= MOST),
        ..Bar::new(None, "Used by")
    };
    property_panel::section(ui, bar, body);
}

/// For a `title` that changes: it stays open or closed, and scripts always find it as `name`.
pub fn section_named(ui: &mut Ui, name: &str, title: &str, body: impl FnOnce(&mut Ui)) {
    let id = ui.alloc_id(("properties", name));
    let bar = Bar {
        id: Some(id),
        name,
        ..Bar::new(None, title)
    };
    property_panel::section(ui, bar, body);
}
