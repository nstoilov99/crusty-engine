//! Shared canvas, hint and scrollable Details column for asset tabs.
use super::graph_dock_panels_crusty::header;
use super::icons::own_colors;
use super::theme::tokens::{asset_color, asset_deep_color, NodeTone};
use crate::engine::assets::import::asset_label;
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::widgets::{show_tooltip_for, CollapsingHeader, HintStrip, ScrollArea, Splitter};

pub struct DocumentFrame<'a> {
    pub path: &'a str,
    pub kind: &'a str,
    pub icon: Option<TextureId>,
    /// Asset palette key, e.g. "geometry".
    pub color: &'a str,
    /// What the mouse and the keys do in the canvas. See [`HintStrip`].
    pub hints: &'a [(&'a str, &'a str)],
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
        let result = ui.heavier_text(|ui| {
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
                                canvas(ui, body, &mut shared.borrow_mut())
                            })
                            .0
                        },
                        |ui| details(ui, &mut shared.borrow_mut()),
                    )
                    .0
            })
            .0
        });
        ui.ctx_mut().style = st;
        result
    }

    /// Also used alone for a document made of just one property sheet.
    pub fn details(&self, ui: &mut Ui, rect: Rect, body: impl FnOnce(&mut Ui)) {
        self.sheet(ui, rect, None, body);
    }

    /// Reserve a button bar outside the scroll area, aligned to the actual field edge
    /// (the scrollbar takes some of the width only when the sheet overflows).
    pub fn pinned<T>(
        &self,
        ui: &mut Ui,
        title: Option<(&str, Color)>,
        state: &mut T,
        body: impl FnOnce(&mut Ui, &mut T),
        actions: impl FnOnce(&mut Ui, &mut T),
    ) {
        let st = ui.style();
        let rect = Rect::from_min_size(ui.cursor(), ui.available_size());
        let height = st.metrics.control_height + 12.0;
        let y = (rect.max.y - height).max(rect.min.y);
        let sheet = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, y));
        let end = self.sheet(ui, sheet, title, |ui| body(ui, state));
        let foot = Rect::from_min_max(Pos2::new(rect.min.x, y), rect.max);
        ui.painter().rect_filled(foot, 0.0, st.palette.header);
        let bar = Rect::from_min_max(
            foot.min + Vec2::new(st.spacing.padding, 5.0),
            Pos2::new(end - super::row_layout::END_W, rect.max.y),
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

    fn sheet(
        &self,
        ui: &mut Ui,
        rect: Rect,
        title: Option<(&str, Color)>,
        body: impl FnOnce(&mut Ui),
    ) -> f32 {
        let mut end = rect.max.x;
        let st = ui.style();
        let pad = st.spacing.padding;
        let opts = UiOptions {
            padding: Vec2::splat(pad),
            spacing: pad * 0.5,
        };
        ui.painter().rect_filled(rect, 0.0, st.palette.panel);
        let id = details_id(self.path);
        let wanted = ui.ctx_mut().memory.data_remove::<Reveal>(id);
        ui.heavier_text(|ui| {
            ui.run_at(rect, Direction::TopDown, id, opts, |ui| {
                let area = ScrollArea::new(ui.available_size().y);
                let area = match wanted {
                    Some(Reveal { top, bottom }) => area.reveal(top, bottom),
                    None => area,
                };
                area.auto_shrink(false).inset(0.0).show(ui, |ui| {
                    end = ui.available().max.x;
                    let start = ui.cursor().y;
                    let memory = &mut ui.ctx_mut().memory;
                    memory.data_insert(id.with("start"), start);
                    let tone = NodeTone {
                        line: asset_color(self.color),
                        deep: title.map_or_else(
                            || asset_deep_color(self.color).with_alpha(0.28),
                            |(_, tint)| st.palette.panel.lerp(tint, 0.12),
                        ),
                        icon: title.map_or(own_colors(false), |(_, color)| color),
                    };
                    let top = ui.cursor();
                    header(
                        ui,
                        self.icon,
                        &tone,
                        title.map_or_else(|| asset_label(self.path), |(name, _)| name),
                        Some(self.kind),
                        &st,
                    );
                    let tip = title.map(|(name, _)| format!("{name}\n{}", self.path));
                    show_tooltip_for(
                        ui,
                        Rect::from_min_max(top, Pos2::new(ui.available().max.x, ui.cursor().y)),
                        tip.as_deref().unwrap_or(self.path),
                    );
                    body(ui);
                });
            })
        });
        ui.ctx_mut().style = st;
        end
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

pub fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    section_that_is(ui, title, true, body);
}

/// `is_open` until somebody folds it, or opens it.
pub fn section_that_is(ui: &mut Ui, title: &str, is_open: bool, body: impl FnOnce(&mut Ui)) {
    // Folding one section must not change the IDs of all the following fields.
    let id = ui.alloc_id(("properties", title));
    CollapsingHeader::new(title)
        .default_open(is_open)
        .band()
        .show(ui, |ui| {
            let opts = UiOptions {
                padding: Vec2::ZERO,
                spacing: ui.style().spacing.item,
            };
            let rect = Rect::from_min_size(ui.cursor(), ui.available_size());
            let (_, used) = ui.run_at(rect, Direction::TopDown, id, opts, body);
            ui.allocate(used.size());
        });
}
