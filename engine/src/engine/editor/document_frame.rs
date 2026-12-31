//! Shared canvas, hint and scrollable Details column for asset tabs.
use std::collections::HashMap;

use super::asset_browser::BrowserKind;
use super::asset_browser_crusty::type_color;
use super::file_menu::{self, FileMenu};
use super::property_panel::{self, header, rows_area, Bar, Tile};
use super::row_layout::{END_W, MARGIN};
use crate::engine::assets::asset_source::{folder_shown, with_slashes};
use crate::engine::assets::import::asset_label;
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::widgets::{show_tooltip_for, HintStrip, ScrollArea, Splitter};

pub struct DocumentFrame<'a> {
    pub path: &'a str,
    /// The picture, the colour and the words of the header, as in the asset browser.
    pub kind: BrowserKind,
    pub icons: &'a HashMap<String, TextureId>,
    /// What the mouse and the keys do in the canvas. See [`HintStrip`].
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
}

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

    /// The unscrolled column is also useful for sheets with pinned actions.
    pub fn split<T, R>(
        &self,
        ui: &mut Ui,
        rect: Rect,
        state: &mut T,
        canvas: impl FnOnce(&mut Ui, Rect, &mut T) -> R,
        details: impl FnOnce(&mut Ui, &mut T),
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
                .show(
                    ui,
                    |ui| {
                        let room = ui.available();
                        let bottom = (room.max.y - HintStrip::HEIGHT).max(room.min.y);
                        let body = Rect::from_min_max(room.min, Pos2::new(room.max.x, bottom));
                        let foot = Rect::from_min_max(Pos2::new(room.min.x, bottom), room.max);
                        let pad = st.spacing.padding;
                        ui.painter().rect_filled(foot, 0.0, st.palette.header);
                        let inside = Rect::from_min_max(
                            Pos2::new(foot.min.x + pad, foot.min.y),
                            Pos2::new(foot.max.x - pad, foot.max.y),
                        );
                        HintStrip::new(self.hints).show_in(ui, inside);
                        ui.run_at(body, Direction::TopDown, id.with("canvas"), opts, |ui| {
                            ui.set_clip(body.intersect(ui.clip_rect()));
                            // Small text on a picture or a grid.
                            ui.heavier_text(|ui| canvas(ui, body, &mut shared.borrow_mut()))
                        })
                        .0
                    },
                    |ui| details(ui, &mut shared.borrow_mut()),
                )
                .0
        })
        .0
    }

    /// [`details`](Self::details) with a button bar below them, which ends where the fields do.
    pub fn pinned<T>(
        &self,
        ui: &mut Ui,
        state: &mut T,
        body: impl FnOnce(&mut Ui, &mut T),
        actions: impl FnOnce(&mut Ui, &mut T),
    ) {
        let st = ui.style();
        let rect = Rect::from_min_size(ui.cursor(), ui.available_size());
        let height = st.metrics.control_height + 12.0;
        let y = (rect.max.y - height).max(rect.min.y);
        let sheet = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, y));
        self.details(ui, sheet, |ui| body(ui, state));
        let foot = Rect::from_min_max(Pos2::new(rect.min.x, y), rect.max);
        ui.painter().rect_filled(foot, 0.0, st.palette.header);
        let bar = Rect::from_min_max(
            foot.min + Vec2::new(MARGIN, 5.0),
            Pos2::new(rect.max.x - ScrollArea::GUTTER - END_W, rect.max.y),
        );
        let opts = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        ui.run_at(
            bar,
            Direction::TopDown,
            details_id(self.path).with("footer"),
            opts,
            |ui| actions(ui, state),
        );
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
        let size = file_menu::SIZE;
        let middle = (header.line.min.y + header.small.max.y) * 0.5;
        let button = Pos2::new(header.line.max.x - size.x, middle - size.y * 0.5);
        for line in [&mut header.line, &mut header.small] {
            line.max.x = (button.x - 6.0).max(line.min.x);
        }
        header.say(ui, name, kind);
        let more = icon("more");
        self.file.show(ui, Rect::from_min_size(button, size), more);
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

/// A bar over the full width, and rows below it: `body` draws one after the other.
pub fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    section_that_is(ui, title, true, body);
}

/// `is_open` until somebody folds it, or opens it.
pub fn section_that_is(ui: &mut Ui, title: &str, is_open: bool, body: impl FnOnce(&mut Ui)) {
    let id = ui.alloc_id(("properties", title));
    let bar = Bar {
        id: Some(id),
        is_open,
        ..Bar::new(None, title)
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
