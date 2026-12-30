//! What the Inspector says of an instance of a prefab as a whole, above its components: which
//! prefab it is of, and all that is different about it.

use std::collections::{HashMap, HashSet};

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::{unique_segments, WidgetKind};
use crusty_gui::widgets::{show_tooltip_for, Button, Popup};
use hecs::Entity;
use uuid::Uuid;

use super::asset_browser::AssetBrowserPanel;
use super::asset_field_crusty::AssetField;
use super::edits::Targets;
use super::icons::{own_colors, paint_icon};
use super::inspector_crusty::{chevron, ground, BODY_X, CHEVRON_X};
use super::instance_look::changes;
use super::instances::Target;
use super::pick_list::line_text;
use super::row_layout::{draw_label, in_words, label_of, label_width, END_W, FIELD_H, GAP};
use super::rows::words_of;
use super::theme::Palette;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::ecs::{ComponentRegistry, SceneView};
use crate::engine::scene::instance::{part_of, Instance};
use crate::engine::scene::links::{Change, Override, Part};

/// What the user does with an instance as a whole, by the id of its root.
#[derive(Debug, Clone, PartialEq)]
pub enum InstanceEdit {
    /// These are as the prefab has them again.
    Revert(Uuid, Vec<Target>),
    /// Plain entities, which follow no prefab.
    Unlink(Uuid),
    /// An instance of this prefab instead.
    Relink(Uuid, String),
    /// Nothing about the instance: this prefab, in a tab of its own.
    Open(String),
}

/// One thing that is different about an instance, in words.
struct Line {
    /// `Bulb`, `Point Light`, `Intensity`.
    words: Vec<String>,
    value: String,
    /// The prefab has a place for it.
    is_used: bool,
}

impl Line {
    fn place(&self) -> String {
        self.words.join(" / ")
    }

    fn text(&self) -> String {
        format!("{}: {}", self.place(), self.value)
    }

    /// The place, without the first words where there is no room for them.
    fn place_in(&self, ui: &mut Ui, room: f32) -> String {
        let font = ui.style().fonts.body;
        for start in 0..self.words.len() {
            let mut text = self.words[start..].join(" / ");
            if start > 0 {
                text.insert_str(0, "\u{2026} / ");
            }
            if ui.painter().measure_text(&text, font, None).x <= room {
                return text;
            }
        }
        let last = self.words.last().map_or("", |last| last);
        ui.painter().elide(last, font, room, Elide::End)
    }
}

/// The changes that nothing has any more once the instance `root` is unlinked, in words.
pub fn lost_when_unlinked(
    registry: &ComponentRegistry,
    scene: SceneView<'_>,
    root: Entity,
) -> Vec<String> {
    let Ok(instance) = scene.get::<&Instance>(root) else {
        return Vec::new();
    };
    let lost = instance.lost_when_unlinked().into_iter();
    lost.map(|it| line_of(registry, &instance, &[], it, false).text())
        .collect()
}

/// Returns what the user wants to do with the instance `targets`, if it is one, also one
/// inside another. `is_open`: with a line for each change.
pub(super) fn instance_strip(
    ui: &mut Ui,
    targets: &Targets<'_>,
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    is_open: &mut bool,
) -> Option<InstanceEdit> {
    let &[entity] = targets.entities else {
        return None;
    };
    let (outer, at) = part_of(targets.scene.world(), entity)?;
    let instance = targets.scene.get::<&Instance>(outer).ok()?;
    let (prefab, around) = match &at[..] {
        [] => (&*instance.link.prefab, ""),
        at => instance.prefab_at(at)?,
    };
    let all = instance.link.overrides.iter();
    let mut strip = Strip {
        root: targets.scene.id_of(outer)?,
        changes: all.filter(|it| it.at.starts_with(&at)).collect(),
        at: &at,
        prefab,
        instance: &instance,
        registry: targets.registry,
        icons,
        asked: None,
    };
    let (top, below) = (ui.cursor().y, ui.ctx().paint.len());
    ui.add_space(6.0);
    ui.named("Instance", |ui| {
        ui.horizontal(|ui| {
            ui.add_space(BODY_X);
            ui.vertical(|ui| {
                match strip.at {
                    [] => strip.prefab(ui, assets),
                    _ => strip.prefab_inside(ui, around),
                }
                strip.trouble(ui);
                strip.changes(ui, is_open);
            });
        });
    });
    let asked = strip.asked;
    ground(ui, top, below, ui.style().palette.header);
    asked
}

struct Strip<'a> {
    /// The id of the outer instance, which has the changes.
    root: Uuid,
    instance: &'a Instance,
    /// Where the one that is shown is in it.
    at: &'a [Uuid],
    prefab: &'a str,
    /// Of this one and all in it.
    changes: Vec<&'a Override>,
    registry: &'a ComponentRegistry,
    icons: &'a HashMap<String, TextureId>,
    asked: Option<InstanceEdit>,
}

impl Strip<'_> {
    fn icon(&self, stem: &str) -> Option<TextureId> {
        self.icons.get(stem).copied()
    }

    fn id(&self, what: &str) -> Id {
        Id::new(what).with(self.root).with(self.at)
    }

    /// Which one it is of.
    fn prefab(&mut self, ui: &mut Ui, assets: &mut AssetBrowserPanel) {
        let field = AssetField {
            id: self.id("prefab of"),
            label: "Prefab",
            help: "What this is an instance of. Another one keeps the changes that fit it.",
            indent: 0.0,
            types: &[AssetType::Prefab],
            can_be_none: false,
            mixed: false,
            is_own: false,
            end: None,
        };
        let (_, new) = field.show(ui, self.prefab, assets, self.icons);
        // Somebody can paste nothing.
        let new = new.filter(|new| !new.is_empty() && new != self.prefab);
        self.asked = new.map(|new| InstanceEdit::Relink(self.root, new));
    }

    /// The same, where only the prefab around it can change that.
    fn prefab_inside(&self, ui: &mut Ui, around: &str) {
        let width = ui.available_size().x;
        let row = ui.allocate(Vec2::new(width, FIELD_H));
        let start = label_width(width);
        let help = format!("What this is an instance of. It is set in {around}.");
        draw_label(ui, row, "Prefab", &help, start, false);
        let (left, font) = (row.min.x + start, ui.style().fonts.body);
        let room = row.max.x - END_W - left;
        let path = ui.painter().elide(self.prefab, font, room, Elide::Start);
        line_text(ui, left, row, room, &path, ui.style().palette.text);
        ui.name_next("Prefab");
        ui.record(self.id("prefab"), WidgetKind::Label, self.prefab, row);
    }

    /// Why it has nothing of its prefab.
    fn trouble(&self, ui: &mut Ui) {
        let Some(text) = self.instance.trouble_at(self.at) else {
            return;
        };
        const ICON: f32 = 16.0;
        let font = ui.style().fonts.body;
        let width = ui.available_size().x;
        let wrap = Some(width - ICON - GAP - END_W);
        let size = ui.painter().measure_text(&text, font, wrap);
        let row = ui.allocate(Vec2::new(width, size.y.max(ICON) + 8.0));
        if let Some(icon) = self.icon("warning") {
            let at = Pos2::new(row.min.x + ICON * 0.5, row.min.y + 4.0 + ICON * 0.5);
            paint_icon(ui, icon, at, ICON, own_colors(false));
        }
        let at = Pos2::new(row.min.x + ICON + GAP, row.min.y + 4.0);
        let color = Palette::invariant_status().warning;
        ui.painter().text(at, &text, font, color, wrap);
        ui.name_next("trouble");
        ui.record(self.id("trouble"), WidgetKind::Label, &text, row);
    }

    /// How many there are, and a line for each if that is open.
    fn changes(&mut self, ui: &mut Ui, is_open: &mut bool) {
        let count = self.changes.len();
        let row = ui.allocate(Vec2::new(ui.available_size().x, FIELD_H));
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: GAP,
        };
        let across = Direction::LeftToRight;
        let text = match count {
            0 => "No changes".to_string(),
            count => changes(count),
        };
        // No button here has the keys after a click: Ctrl+Z must still undo.
        let revert = Button::new("Revert all").ghost().takes_focus(false);
        let revert = revert.tooltip("Make all of it as it is in the prefab");
        let revert_w = revert.desired_size(ui).x;
        let open = Button::new("Open").ghost().takes_focus(false);
        let open = open.tooltip("Open the prefab in a tab of its own");
        let open_w = open.desired_size(ui).x;
        let end = row.max.x - END_W;
        let more = Pos2::new(end + 2.0, row.min.y);
        let more = Rect::from_min_size(more, Vec2::new(END_W - 4.0, FIELD_H));
        let open_at = Pos2::new(end - open_w, row.min.y);
        let open_at = Rect::from_min_size(open_at, Vec2::new(open_w, FIELD_H));
        let revert_at = Pos2::new(open_at.min.x - revert_w, row.min.y);
        let revert_at = Rect::from_min_size(revert_at, Vec2::new(revert_w, FIELD_H));
        // Left of the words, as in the title of a section.
        let fold = Pos2::new(row.min.x - BODY_X, row.min.y);
        let fold = Rect::from_min_max(fold, Pos2::new(revert_at.min.x - GAP, row.max.y));

        ui.name_next("changes");
        let fold_id = self.id("changes of");
        let resp = ui.interact(fold_id, fold);
        let style = ui.style();
        let color = match (count, resp.hovered) {
            (0, _) => style.palette.text_disabled,
            (_, true) => style.palette.text,
            (_, false) => style.palette.text_secondary,
        };
        if count > 0 {
            let at = Pos2::new(row.min.x - BODY_X + CHEVRON_X, fold.center().y);
            chevron(ui, at, *is_open, resp.hovered);
        }
        line_text(ui, row.min.x, fold, fold.max.x - row.min.x, &text, color);
        if let Some(node) = ui.record(fold_id, WidgetKind::Header, &text, fold) {
            node.checked = Some(*is_open);
        }
        if resp.clicked {
            *is_open = !*is_open;
        }

        let buttons = self.id("buttons");
        let (does_revert, _) = ui.run_at(row, across, buttons, options, |ui| {
            if self.at.is_empty() {
                self.more(ui, more);
            }
            ui.name_next("open");
            if open.at(open_at).show(ui).clicked {
                self.asked = Some(InstanceEdit::Open(self.prefab.to_string()));
            }
            if count == 0 {
                return false;
            }
            ui.name_next("revert all");
            revert.at(revert_at).show(ui).clicked
        });
        if does_revert {
            let targets = self.changes.iter().map(|it| Target::of(it)).collect();
            self.asked = Some(InstanceEdit::Revert(self.root, targets));
        }
        if *is_open && count > 0 {
            self.lines(ui);
        }
        ui.add_space(4.0);
    }

    /// What is done once, and should not be next to what is done often.
    fn more(&mut self, ui: &mut Ui, at: Rect) {
        let popup = self.id("more");
        ui.name_next("more");
        let button = Button::new("").icon(self.icon("more")).ghost();
        let button = button.takes_focus(false);
        if button.tooltip("More").at(at).show(ui).clicked {
            Popup::toggle(ui, popup);
        }
        let can_unlink = self.instance.base.is_some();
        let mut unlinks = false;
        ui.named("more", |ui| {
            Popup::new(popup, at, 160.0).show(ui, |ui| {
                unlinks = ui.menu_item_enabled("Unlink", can_unlink);
            });
        });
        if unlinks {
            self.asked = Some(InstanceEdit::Unlink(self.root));
        }
    }

    fn lines(&mut self, ui: &mut Ui) {
        let unused = self.instance.unused().into_iter();
        let unused: HashSet<_> = unused.map(std::ptr::from_ref).collect();
        let lines = self.changes.iter().map(|it| {
            let is_used = !unused.contains(&std::ptr::from_ref(*it));
            line_of(self.registry, self.instance, self.at, it, is_used)
        });
        let lines: Vec<_> = lines.collect();
        let places: Vec<_> = lines.iter().map(Line::place).collect();
        let names = unique_segments(places.iter().map(String::as_str));
        let mut reverted = None;
        for ((line, it), name) in lines.iter().zip(&self.changes).zip(names) {
            if ui.named(&name, |ui| self.line(ui, line, it)) {
                reverted = Some(vec![Target::of(it)]);
            }
        }
        if let Some(targets) = reverted {
            self.asked = Some(InstanceEdit::Revert(self.root, targets));
        }
    }

    /// Returns whether it is to be as in the prefab again.
    fn line(&self, ui: &mut Ui, line: &Line, of: &Override) -> bool {
        // Not by its place in the list, which another one can have by the end of a click.
        let id = self.id("change").with(&of.at);
        let id = id.with(format!("{:?} {:?}", of.part, of.path));
        let row = ui.allocate(Vec2::new(ui.available_size().x, FIELD_H));
        let style = ui.style();
        let (place, value) = match line.is_used {
            true => (style.palette.text_secondary, style.palette.text),
            false => (style.palette.text_disabled, style.palette.text_disabled),
        };
        let shown = match line.is_used {
            true => &*line.value,
            false => "not in prefab",
        };
        let end = row.max.x - END_W;
        let room = (end - row.min.x).max(0.0);
        let font = style.fonts.body;
        let value_w = ui.painter().measure_text(shown, font, None).x.ceil();
        let value_w = value_w.min(room * 0.45);
        line_text(ui, end - GAP - value_w, row, value_w + 1.0, shown, value);
        let room = room - value_w - 3.0 * GAP;
        let words = line.place_in(ui, room);
        line_text(ui, row.min.x, row, room + 1.0, &words, place);

        let at = Pos2::new(end + 2.0, row.min.y);
        let button = Rect::from_min_size(at, Vec2::new(END_W - 4.0, FIELD_H));
        let whole = Rect::from_min_max(row.min, Pos2::new(end, row.max.y));
        if ui.contains_pointer(whole) {
            let mut tip = line.text();
            if !line.is_used {
                tip += ". The prefab does not have this any more.";
            }
            show_tooltip_for(ui, whole, &tip);
        }
        ui.name_next("change");
        ui.record(id, WidgetKind::Label, shown, whole);
        let (icon, color, tip) = match line.is_used {
            true => ("undo", style.palette.accent_active, "Back to the prefab"),
            false => ("close", place, "Remove this change"),
        };
        let button = Button::new("").icon(self.icon(icon)).ghost().at(button);
        let button = button.icon_tint(color).tooltip(tip).takes_focus(false);
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let (is_clicked, _) = ui.run_at(row, Direction::LeftToRight, id, options, |ui| {
            ui.name_next("reset");
            button.show(ui).clicked
        });
        is_clicked
    }
}

/// What `it` changes about `instance`, as seen from what is at `from` in it.
fn line_of(
    registry: &ComponentRegistry,
    instance: &Instance,
    from: &[Uuid],
    it: &Override,
    is_used: bool,
) -> Line {
    let base = instance.base.as_ref();
    let names = base.and_then(|base| base.names_to(from, &it.at));
    let names = names.unwrap_or_else(|| vec!["A part"]);
    let mut words: Vec<String> = names.into_iter().map(String::from).collect();
    match &it.part {
        Part::Entity => {}
        Part::Name => words.push("Name".into()),
        Part::Component(key) => {
            words.push(label_of(key));
            let known = registry.get(key);
            let known = known.map(|known| words_of(known.ty, &it.path));
            words.extend(known.filter(|path| !path.is_empty()));
        }
    }
    let value = match &it.change {
        Change::Set(value) => in_words(value),
        Change::Add(_) => "added".into(),
        Change::Remove => "removed".into(),
    };
    Line {
        words,
        value,
        is_used,
    }
}
