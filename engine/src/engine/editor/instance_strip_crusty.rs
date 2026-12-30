//! What the Inspector says of an instance of a prefab as a whole, above its components: which
//! prefab it is of, and all that is different about it.

use std::collections::{HashMap, HashSet};

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::{unique_segments, WidgetKind};
use crusty_gui::widgets::{show_tooltip_for, Button, ScrollArea};
use uuid::Uuid;

use super::asset_browser::AssetBrowserPanel;
use super::asset_field_crusty::AssetField;
use super::edits::Targets;
use super::inspector_crusty::{chevron, ground};
use super::instance_look::changes;
use super::instances::Target;
use super::pick_list::line_text;
use super::row_layout::{in_words, label_of, END_W, FIELD_H, GAP, MARGIN};
use super::rows::words_of;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::ecs::ComponentRegistry;
use crate::engine::scene::instance::Instance;
use crate::engine::scene::links::{Change, Override, Part};

/// More than these scroll.
const MOST_LINES: f32 = 8.0;

/// What the user does with an instance as a whole. Each has the id of its root.
#[derive(Debug, Clone, PartialEq)]
pub enum InstanceEdit {
    /// These are as the prefab has them again.
    Revert(Uuid, Vec<Target>),
    /// Plain entities, which follow no prefab.
    Unlink(Uuid),
    /// An instance of this prefab instead.
    Relink(Uuid, String),
}

/// One thing that is different about an instance, in words.
struct Line {
    /// `Bulb / Point Light / Intensity`.
    place: String,
    value: String,
    /// The prefab has a place for it.
    is_used: bool,
}

fn line_of(
    registry: &ComponentRegistry,
    instance: &Instance,
    it: &Override,
    is_used: bool,
) -> Line {
    let base = instance.base.as_ref();
    let part = base.and_then(|base| base.part(&it.at));
    let mut words = Vec::new();
    if !it.at.is_empty() {
        words.push(part.map_or("A part".into(), |part| part.name.clone()));
    }
    match &it.part {
        Part::Entity => {}
        Part::Name => words.push("Name".into()),
        Part::Component(key) => {
            words.push(label_of(key));
            let known = registry.get(key).map(|known| words_of(known.ty, &it.path));
            words.extend(known.filter(|path| !path.is_empty()));
        }
    }
    let value = match &it.change {
        Change::Set(value) => in_words(value),
        Change::Add(_) => "added".into(),
        Change::Remove => "removed".into(),
    };
    Line {
        place: words.join(" / "),
        value,
        is_used,
    }
}

/// Returns what the user wants to do with the instance `targets`, if it is one. `is_open`: with
/// a line for each change.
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
    let root = targets.scene.id_of(entity)?;
    let instance = targets.scene.get::<&Instance>(entity).ok()?;
    let (top, below) = (ui.cursor().y, ui.ctx().paint.len());
    let mut strip = Strip {
        root,
        instance: &instance,
        registry: targets.registry,
        icons,
        asked: None,
    };
    ui.add_space(4.0);
    ui.named("Instance", |ui| {
        ui.horizontal(|ui| {
            ui.add_space(MARGIN);
            ui.vertical(|ui| {
                strip.prefab(ui, assets);
                strip.changes(ui, is_open);
            });
        });
    });
    let asked = strip.asked;
    ground(ui, top, below, ui.style().palette.header);
    asked
}

struct Strip<'a> {
    root: Uuid,
    instance: &'a Instance,
    registry: &'a ComponentRegistry,
    icons: &'a HashMap<String, TextureId>,
    asked: Option<InstanceEdit>,
}

impl Strip<'_> {
    fn icon(&self, stem: &str) -> Option<TextureId> {
        self.icons.get(stem).copied()
    }

    /// Which one it is of.
    fn prefab(&mut self, ui: &mut Ui, assets: &mut AssetBrowserPanel) {
        let prefab = &self.instance.link.prefab;
        let field = AssetField {
            id: Id::new("prefab of").with(self.root),
            label: "Prefab",
            help: "What this is an instance of. Another one keeps the changes that fit it.",
            indent: 0.0,
            types: &[AssetType::Prefab],
            mixed: false,
            is_own: false,
            end: None,
        };
        let (_, new) = field.show(ui, prefab, assets, self.icons);
        // It is always one of some prefab.
        let new = new.filter(|new| !new.is_empty() && new != prefab);
        self.asked = new.map(|new| InstanceEdit::Relink(self.root, new));
    }

    /// How many there are, and a line for each if that is open.
    fn changes(&mut self, ui: &mut Ui, is_open: &mut bool) {
        let all = &self.instance.link.overrides;
        let can_edit = self.instance.base.is_some();
        let id = Id::new("changes of").with(self.root);
        let row = ui.allocate(Vec2::new(ui.available_size().x, FIELD_H));
        let row = Rect::from_min_max(row.min, Pos2::new(row.max.x - MARGIN, row.max.y));
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: GAP,
        };
        let across = Direction::LeftToRight;
        let text = match all.len() {
            0 => "No changes".to_string(),
            count => changes(count),
        };
        let revert = Button::new("Revert all").ghost();
        let revert = revert.tooltip("Make all of it as it is in the prefab");
        let unlink = Button::new("Unlink").ghost();
        let unlink = unlink.tooltip("Make plain entities of it, which follow no prefab");
        let unlink_w = unlink.desired_size(ui).x;
        let revert_w = revert.desired_size(ui).x;
        let at = |right: f32, width: f32| {
            let min = Pos2::new(row.max.x - right - width, row.min.y);
            Rect::from_min_size(min, Vec2::new(width, FIELD_H))
        };
        let end = unlink_w + revert_w + 2.0 * GAP;
        let fold = Rect::from_min_max(row.min, Pos2::new(row.max.x - end, row.max.y));

        ui.name_next("changes");
        let fold_id = id.with("fold");
        let resp = ui.interact(fold_id, fold);
        let style = ui.style();
        let color = match (all.is_empty(), resp.hovered) {
            (true, _) => style.palette.text_disabled,
            (false, true) => style.palette.text,
            (false, false) => style.palette.text_secondary,
        };
        let mut left = fold.min.x;
        if !all.is_empty() {
            let at = Pos2::new(left + 5.0, fold.center().y);
            chevron(ui, at, *is_open, resp.hovered);
            left += 16.0;
        }
        line_text(ui, left, fold, fold.max.x - left, &text, color);
        if let Some(node) = ui.record(fold_id, WidgetKind::Header, &text, fold) {
            node.checked = Some(*is_open);
        }
        if resp.clicked {
            *is_open = !*is_open;
        }

        let (does_revert, does_unlink) = ui
            .run_at(row, across, id.with("buttons"), options, |ui| {
                let mut does_revert = false;
                if can_edit && !all.is_empty() {
                    ui.name_next("revert all");
                    does_revert = revert.at(at(unlink_w + GAP, revert_w)).show(ui).clicked;
                }
                ui.name_next("unlink");
                let unlink = unlink.enabled(can_edit).at(at(0.0, unlink_w));
                (does_revert, unlink.show(ui).clicked)
            })
            .0;
        if does_revert {
            let targets = all.iter().map(Target::of).collect();
            self.asked = Some(InstanceEdit::Revert(self.root, targets));
        }
        if does_unlink {
            self.asked = Some(InstanceEdit::Unlink(self.root));
        }
        if *is_open && !all.is_empty() {
            let height = FIELD_H * MOST_LINES.min(all.len() as f32);
            let area = ScrollArea::new(height).keep_gutter().inset(0.0);
            area.spacing(0.0).show(ui, |ui| self.lines(ui, can_edit));
        }
    }

    fn lines(&mut self, ui: &mut Ui, can_edit: bool) {
        let all = &self.instance.link.overrides;
        let unused: HashSet<_> = self
            .instance
            .unused()
            .into_iter()
            .map(std::ptr::from_ref)
            .collect();
        let lines = all.iter().map(|it| {
            let is_used = !unused.contains(&std::ptr::from_ref(it));
            line_of(self.registry, self.instance, it, is_used)
        });
        let lines: Vec<_> = lines.collect();
        let names = unique_segments(lines.iter().map(|line| line.place.as_str()));
        for ((line, it), name) in lines.iter().zip(all).zip(names) {
            let clicked = ui.named(&name, |ui| self.line(ui, line, &name, can_edit));
            if clicked {
                let targets = vec![Target::of(it)];
                self.asked = Some(InstanceEdit::Revert(self.root, targets));
            }
        }
    }

    /// Returns whether it is to be as in the prefab again.
    fn line(&self, ui: &mut Ui, line: &Line, name: &str, can_edit: bool) -> bool {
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
        let start = row.min.x + 16.0;
        let room = (end - start).max(0.0);
        let font = style.fonts.body;
        let value_w = ui.painter().measure_text(shown, font, None).x.ceil();
        let value_w = value_w.min(room * 0.45);
        line_text(ui, end - GAP - value_w, row, value_w + 1.0, shown, value);
        // What it is of comes last.
        let room = room - value_w - 3.0 * GAP;
        let words = ui.painter().elide(&line.place, font, room, Elide::Start);
        line_text(ui, start, row, room, &words, place);

        let at = Pos2::new(end + 2.0, row.min.y);
        let button = Rect::from_min_size(at, Vec2::new(END_W - 4.0, FIELD_H));
        let whole = Rect::from_min_max(row.min, Pos2::new(end, row.max.y));
        if ui.contains_pointer(whole) {
            let mut tip = format!("{}: {}", line.place, line.value);
            if !line.is_used {
                tip += ". The prefab does not have this any more.";
            }
            show_tooltip_for(ui, whole, &tip);
        }
        let id = Id::new("change").with(self.root).with(name);
        ui.name_next("change");
        ui.record(id, WidgetKind::Label, shown, whole);
        if !can_edit {
            return false;
        }
        let (icon, color, tip) = match line.is_used {
            true => ("undo", style.palette.accent_active, "Back to the prefab"),
            false => ("close", style.palette.text_secondary, "Forget it"),
        };
        let button = Button::new("").icon(self.icon(icon)).ghost().at(button);
        let button = button.icon_tint(color).tooltip(tip);
        ui.name_next("reset");
        button.show(ui).clicked
    }
}
