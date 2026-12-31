//! Shared canvas, hint and scrollable Details column for asset tabs.
use super::graph_dock_panels_crusty::header;
use super::icons::own_colors;
use super::pick_list::line_text;
use super::theme::tokens::{asset_color, asset_deep_color, NodeTone};
use crate::engine::assets::import::asset_label;
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::widgets::{show_tooltip_for, CollapsingHeader, ScrollArea, Splitter};

pub struct DocumentFrame<'a> {
    pub path: &'a str,
    pub kind: &'a str,
    pub icon: Option<TextureId>,
    /// Asset palette key, e.g. "geometry".
    pub color: &'a str,
    pub hint: &'a str,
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
        let st = ui.style();
        let id = Id::new(("document_frame", self.path));
        let s = st.metrics.control_height / 24.0;
        let opts = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let shared = std::cell::RefCell::new(state);
        ui.ctx_mut().style.slot_fields = true;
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
                            let bottom = (room.max.y - st.metrics.control_height).max(room.min.y);
                            let body = Rect::from_min_max(room.min, Pos2::new(room.max.x, bottom));
                            let foot = Rect::from_min_max(Pos2::new(room.min.x, bottom), room.max);
                            let pad = st.spacing.padding;
                            ui.painter().rect_filled(foot, 0.0, st.palette.header);
                            line_text(
                                ui,
                                foot.min.x + pad,
                                foot,
                                (foot.width() - 2.0 * pad).max(1.0),
                                self.hint,
                                st.palette.text_secondary,
                            );
                            show_tooltip_for(ui, foot, self.hint);
                            ui.run_at(body, Direction::TopDown, id.with("canvas"), opts, |ui| {
                                ui.set_clip(body.intersect(ui.clip_rect()));
                                canvas(ui, body, &mut shared.borrow_mut())
                            })
                            .0
                        },
                        |ui| {
                            self.details(ui, ui.available(), |ui| {
                                details(ui, &mut shared.borrow_mut())
                            })
                        },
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
        let st = ui.style();
        let pad = st.spacing.padding;
        let opts = UiOptions {
            padding: Vec2::splat(pad),
            spacing: pad * 0.5,
        };
        ui.painter().rect_filled(rect, 0.0, st.palette.panel);
        let id = Id::new(("asset_details", self.path));
        ui.ctx_mut().style.slot_fields = true;
        ui.heavier_text(|ui| {
            ui.run_at(rect, Direction::TopDown, id, opts, |ui| {
                ScrollArea::new(ui.available_size().y)
                    .auto_shrink(false)
                    .inset(0.0)
                    .show(ui, |ui| {
                        let tone = NodeTone {
                            line: asset_color(self.color),
                            deep: asset_deep_color(self.color).with_alpha(0.28),
                            icon: own_colors(false),
                        };
                        let top = ui.cursor();
                        header(
                            ui,
                            self.icon,
                            &tone,
                            asset_label(self.path),
                            Some(self.kind),
                            &st,
                        );
                        show_tooltip_for(
                            ui,
                            Rect::from_min_max(top, Pos2::new(ui.available().max.x, ui.cursor().y)),
                            self.path,
                        );
                        body(ui);
                    });
            })
        });
        ui.ctx_mut().style = st;
    }
}

pub fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    // Folding one section must not change the IDs of all the following fields.
    let id = ui.alloc_id(("properties", title));
    CollapsingHeader::new(title)
        .default_open(true)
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
