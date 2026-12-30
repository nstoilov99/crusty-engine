//! The list that one searches and picks from: an asset, an object of the scene.
//! It opens under the field that shows what is picked.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{Label, Popup, ScrollArea, TextEdit};

use super::icons::{own_colors, paint_icon};
use super::row_layout::FIELD_H;

pub(super) const ROW_H: f32 = 24.0;
/// Rows of the list before it scrolls.
const ROWS: usize = 10;
const ICON: f32 = 16.0;

/// One that can be picked.
pub(crate) struct Pick<K> {
    pub key: K,
    pub name: String,
    /// At the end of the row. Tells two of the same name apart.
    pub note: Option<String>,
    pub picture: Picture,
    /// What a script calls its row.
    pub widget: String,
    /// What the search finds it by, beside its name.
    pub words: String,
}

#[derive(Clone, Copy)]
pub(crate) enum Picture {
    Icon(Option<TextureId>),
    /// Of an asset: its image, or else the icon, over the colour of its type.
    Framed {
        image: Option<TextureId>,
        icon: Option<TextureId>,
        color: Color,
    },
}

pub(super) struct PickList<'a> {
    pub id: Id,
    /// The field that it opens under.
    pub anchor: Rect,
    /// The name of the row that picks nothing.
    pub nothing: &'a str,
    /// Stands there when the search finds none.
    pub empty: &'a str,
    /// Beside the search: what all of them are.
    pub chip: Option<(String, Color)>,
}

/// What the user picked.
pub(super) enum Picked<K> {
    /// The row that picks nothing.
    Nothing,
    This(K),
}

/// The field that shows what is picked.
pub(super) struct PickField<'a> {
    /// Of its list.
    pub id: Id,
    pub rect: Rect,
    /// What a script calls it.
    pub name: &'a str,
    /// What a script reads in it, such as the whole path of an asset.
    pub script_value: &'a str,
    /// What the user reads in it, such as the name of the file.
    pub shown: &'a str,
    pub color: Color,
    pub icon: Option<TextureId>,
    /// Behind the text, small.
    pub note: Option<&'a str>,
    /// It waits for something else than the list.
    pub waits: bool,
}

impl PickField<'_> {
    /// Returns whether it was clicked, which opens or closes the list.
    pub fn show(self, ui: &mut Ui) -> bool {
        let (id, rect) = (self.id.with("field"), self.rect);
        let open = Popup::is_open(ui, self.id);
        ui.name_next(self.name);
        let resp = ui.interact(id, rect);
        if let Some(node) = ui.record(id, WidgetKind::ComboBox, self.name, rect) {
            node.value = Some(self.script_value.to_string());
        }
        let style = ui.style();
        let border = match open || self.waits {
            true => style.palette.focus_ring,
            false => style.palette.stroke,
        };
        let fill = match resp.hovered {
            true => style.palette.hover,
            false => style.palette.input,
        };
        ui.painter().rect_filled(rect, 3.0, fill);
        ui.painter().rect_stroke(rect, 3.0, 1.0, border);
        let mut x = rect.min.x + 6.0;
        if let Some(icon) = self.icon {
            let center = Pos2::new(x + ICON * 0.5, rect.center().y);
            paint_icon(ui, icon, center, ICON, own_colors(false));
            x += ICON + 6.0;
        }
        let caret = rect.max.x - 16.0;
        let dim = style.palette.text_secondary;
        let mut end = caret - 4.0;
        if let Some(note) = self.note {
            let size = ui.painter().measure_text(note, style.fonts.small, None);
            end -= size.x + 6.0;
            let at = Pos2::new(end + 6.0, rect.center().y - size.y * 0.5);
            ui.painter().text(at, note, style.fonts.small, dim, None);
        }
        line_text(ui, x, rect, end - x, self.shown, self.color);
        let glyph = if open { "\u{25B2}" } else { "\u{25BC}" };
        let at = Pos2::new(caret, rect.min.y + 6.0);
        ui.painter().text(at, glyph, 8.0, dim, None);
        if resp.clicked {
            toggle(ui, self.id);
        }
        resp.clicked
    }
}

/// Opens or closes the list `id`. One that opens has an empty search that takes the
/// keyboard.
fn toggle(ui: &mut Ui, id: Id) {
    let opens = !Popup::is_open(ui, id);
    Popup::toggle(ui, id);
    let memory = &mut ui.ctx_mut().memory;
    memory.data_insert(id.with("search"), String::new());
    memory.data_insert(id.with("focus"), opens);
}

impl PickList<'_> {
    /// `None` while the user has not picked. `below` draws under the list, and gets how
    /// many the search found.
    pub fn show<K: Clone + PartialEq>(
        self,
        ui: &mut Ui,
        picks: &[Pick<K>],
        current: Option<&K>,
        below: impl FnOnce(&mut Ui, usize),
    ) -> Option<Picked<K>> {
        let id = self.id;
        let (search_id, focus_id) = (id.with("search"), id.with("focus"));
        let memory = &ui.ctx().memory;
        let mut search: String = memory.data_get(search_id).cloned().unwrap_or_default();
        let focus = memory.data_get(focus_id).copied().unwrap_or(false);
        let wanted = search.to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&wanted);
        let found = picks.iter().enumerate();
        let found: Vec<_> = found
            .filter(|(_, pick)| has(&pick.name) || has(&pick.words))
            .collect();

        let mut chosen = None;
        Popup::new(id, self.anchor, self.anchor.width().max(220.0)).show(ui, |ui| {
            let width = ui.available().width();
            ui.horizontal(|ui| {
                let chip = self.chip.as_ref().map(|(text, color)| {
                    let mono = FontFamily::Mono;
                    let size = ui.painter().measure_text_family(text, 9.5, None, mono);
                    (text, *color, size)
                });
                let room = chip.map_or(0.0, |(.., size)| size.x + 20.0);
                ui.name_next("search");
                TextEdit::new(&mut search)
                    .width(width - room)
                    .height(FIELD_H)
                    .hint("Search...")
                    .request_focus(focus)
                    .show_full(ui);
                if let Some((text, color, size)) = chip {
                    draw_chip(ui, text, color, size);
                }
            });
            // The one way back to nothing, out of the way of the search.
            let nothing = wanted.is_empty();
            let rows = found.len() + usize::from(nothing);
            if found.is_empty() {
                let dim = ui.style().palette.text_secondary;
                Label::new(self.empty).color(dim).show(ui);
            }
            let height = rows.min(ROWS) as f32 * ROW_H;
            ScrollArea::new(height).spacing(0.0).show(ui, |ui| {
                if nothing && nothing_row(ui, id.with("nothing"), self.nothing, current.is_none()) {
                    chosen = Some(Picked::Nothing);
                }
                for &(place, pick) in &found {
                    if pick_row(
                        ui,
                        id.with(("pick", place)),
                        pick,
                        current == Some(&pick.key),
                    ) {
                        chosen = Some(Picked::This(pick.key.clone()));
                    }
                }
            });
            below(ui, found.len());
        });
        let memory = &mut ui.ctx_mut().memory;
        memory.data_insert(search_id, search);
        memory.data_insert(focus_id, false);
        if chosen.is_some() {
            Popup::close(ui, id);
        }
        chosen
    }
}

fn draw_chip(ui: &mut Ui, text: &str, color: Color, size: Vec2) {
    let rect = ui.allocate(Vec2::new(size.x + 14.0, 20.0));
    ui.painter().rect_filled(rect, 3.0, color.with_alpha(0.12));
    ui.painter()
        .rect_stroke(rect, 3.0, 1.0, color.with_alpha(0.45));
    let at = Pos2::new(
        rect.center().x - size.x * 0.5,
        rect.center().y - size.y * 0.5,
    );
    ui.painter()
        .text_family(at, text, 9.5, color, None, FontFamily::Mono);
}

/// A row that one can click, and whether that happened. `None` for one that is out
/// of sight: a scene can have thousands.
fn row(ui: &mut Ui, id: Id, widget: &str, name: &str, is_current: bool) -> Option<(Rect, bool)> {
    let width = ui.available().width();
    let rect = ui.allocate(Vec2::new(width, ROW_H));
    let clip = ui.clip_rect();
    if rect.max.y < clip.min.y || rect.min.y > clip.max.y {
        return None;
    }
    ui.name_next(widget);
    let resp = ui.interact(id, rect);
    if let Some(node) = ui.record(id, WidgetKind::Selectable, name, rect) {
        node.checked = Some(is_current);
    }
    let style = ui.style();
    if is_current {
        ui.painter().selected_row(rect, 3.0, &style);
    } else if resp.hovered {
        ui.painter().rect_filled(rect, 3.0, style.palette.hover);
    }
    Some((rect, resp.clicked))
}

fn nothing_row(ui: &mut Ui, id: Id, name: &str, is_current: bool) -> bool {
    let Some((rect, clicked)) = row(ui, id, name, name, is_current) else {
        return false;
    };
    let palette = ui.style().palette;
    let color = match is_current {
        true => palette.selection_text,
        false => palette.text_secondary,
    };
    let x = rect.min.x + 8.0;
    line_text(ui, x, rect, rect.max.x - 8.0 - x, name, color);
    clicked
}

fn pick_row<K>(ui: &mut Ui, id: Id, pick: &Pick<K>, is_current: bool) -> bool {
    let Some((rect, clicked)) = row(ui, id, &pick.widget, &pick.name, is_current) else {
        return false;
    };
    let style = ui.style();
    let mut x = rect.min.x + 8.0;
    let center = Pos2::new(x + ICON * 0.5, rect.center().y);
    match pick.picture {
        Picture::Icon(Some(icon)) => paint_icon(ui, icon, center, ICON, own_colors(false)),
        Picture::Icon(None) => {}
        Picture::Framed { image, icon, color } => framed(ui, center, image, icon, color),
    }
    x += ICON + 8.0;
    let mut end = rect.max.x - 8.0;
    if let Some(note) = &pick.note {
        let font = style.fonts.small;
        let room = rect.width() * 0.35;
        let shown = ui.painter().elide(note, font, room, Elide::End);
        let size = ui.painter().measure_text(&shown, font, None);
        let at = Pos2::new(end - size.x, rect.center().y - size.y * 0.5);
        let dim = style.palette.text_disabled;
        ui.painter().text(at, &shown, font, dim, None);
        end = at.x - 8.0;
    }
    let color = match is_current {
        true => style.palette.selection_text,
        false => style.palette.text,
    };
    line_text(ui, x, rect, end - x, &pick.name, color);
    clicked
}

fn framed(
    ui: &mut Ui,
    center: Pos2,
    image: Option<TextureId>,
    icon: Option<TextureId>,
    color: Color,
) {
    let palette = ui.style().palette;
    let rect = Rect::from_center_size(center, Vec2::splat(18.0));
    ui.painter().rect_filled(rect, 2.0, palette.window);
    ui.painter().rect_stroke(rect, 2.0, 1.0, palette.stroke);
    if let Some(texture) = image {
        ui.ctx_mut().paint.push(PaintCmd::Image {
            rect,
            uv_min: Pos2::new(0.0, 0.0),
            uv_max: Pos2::new(1.0, 1.0),
            tint: Color::WHITE,
            texture,
        });
    } else if let Some(icon) = icon {
        paint_icon(ui, icon, center, ICON, own_colors(false));
    }
    let edge = Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - 2.0), rect.max);
    ui.painter().rect_filled(edge, 0.0, color);
}

/// One line of text in the middle of `rect`, cut to `room`.
pub(super) fn line_text(ui: &mut Ui, x: f32, rect: Rect, room: f32, text: &str, color: Color) {
    let font = ui.style().fonts.body;
    let shown = ui.painter().elide(text, font, room, Elide::End);
    let height = ui.painter().measure_text(&shown, font, None).y;
    let at = Pos2::new(x, rect.center().y - height * 0.5);
    ui.painter().text(at, &shown, font, color, None);
}
