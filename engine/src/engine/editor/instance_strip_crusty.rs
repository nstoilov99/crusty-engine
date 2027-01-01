//! What the Inspector says of an instance of a prefab as a whole, above its components: which
//! prefab it is of, and all that is different about it.

use std::collections::{HashMap, HashSet};

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::{unique_segments, WidgetKind};
use crusty_gui::widgets::{show_tooltip_for, Button, Note, Popup};
use schema::Kind;
use uuid::Uuid;

use super::asset_browser::AssetBrowserPanel;
use super::asset_field_crusty::{asset_name, AssetField};
use super::edits::Targets;
use super::icons::{own_colors, paint_icon};
use super::instance_look::{line_of, overrides, Line};
use super::instances::Target;
use super::object_values_crusty::SceneObjects;
use super::pick_list::line_text;
use super::prefab_apply::{part_there, Applied};
use super::property_panel::{chevron, section, Bar, SMALL_H};
use super::read_rows::{read_out, slot, word, ReadRows};
use super::row_layout::{END_W, FIELD_H, GAP, LABEL_ABOVE_H};
use super::theme::Palette;
use crate::engine::assets::asset_source::file_name;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::ecs::ComponentRegistry;
use crate::engine::scene::instance::{part_of, Instance};
use crate::engine::scene::links::Override;

/// Between two small buttons.
const BUTTON_GAP: f32 = 6.0;
/// Of the mark that opens the list, before the count.
const FOLD_W: f32 = 14.0;
/// What a change says that the prefab has no place for.
const NOT_THERE: &str = "not in prefab";

/// What the user does with an instance as a whole, by the id of its root.
#[derive(Debug, Clone, PartialEq)]
pub enum InstanceEdit {
    /// These are as the prefab has them again.
    Revert(Uuid, Vec<Target>),
    /// The prefab is to have these, too.
    Apply(Uuid, Vec<Target>),
    /// What was applied to the prefab is to be saved there.
    Save(Uuid),
    /// Plain entities, which follow no prefab.
    Unlink(Uuid),
    /// An instance of this prefab instead.
    Relink(Uuid, String),
    /// Nothing about the instance: this prefab, in a tab of its own.
    Open(String),
}

/// Returns what the user wants to do with the instance `targets`, if it is one, also one
/// inside another. `is_open`: with a line for each change.
pub(super) fn instance_strip(
    ui: &mut Ui,
    targets: &Targets<'_>,
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    waiting: &[Applied],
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
    let root = targets.scene.id_of(outer)?;
    let all = instance.link.overrides.iter();
    let all = all.filter(|it| it.at.starts_with(&at));
    // Whether it is applied, and waits for that to be saved: the prefab has it already.
    let waits = |it: &&Override| waiting.iter().any(|own| own.is_of(root, &instance, it));
    let (applied, changes): (Vec<_>, Vec<_>) = all.partition(waits);
    let mut strip = Strip {
        root,
        changes,
        has_applied: !applied.is_empty(),
        at: &at,
        prefab,
        instance: &instance,
        registry: targets.registry,
        objects: SceneObjects::new(targets.scene, targets.registry, icons),
        icons,
        asked: None,
    };
    section(ui, Bar::new(strip.icon("prefab"), "Instance"), |ui| {
        match strip.at {
            [] => strip.prefab(ui, assets),
            _ => strip.prefab_inside(ui, around, assets),
        }
        strip.trouble(ui);
        strip.changes(ui, is_open);
    });
    strip.asked
}

struct Strip<'a> {
    /// The id of the outer instance, which has the changes.
    root: Uuid,
    instance: &'a Instance,
    /// Where the one that is shown is in it.
    at: &'a [Uuid],
    prefab: &'a str,
    /// Of this one and all in it, as far as the prefab does not have them.
    changes: Vec<&'a Override>,
    /// The prefab has some, and has to be saved.
    has_applied: bool,
    registry: &'a ComponentRegistry,
    objects: SceneObjects<'a>,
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
            help: "What this is an instance of. Another one keeps the changes that fit it.",
            can_be_none: false,
            ..AssetField::new(self.id("prefab of"), "Prefab", &[AssetType::Prefab])
        };
        let (_, new) = field.show(ui, self.prefab, assets, self.icons);
        // Somebody can paste nothing.
        let new = new.filter(|new| !new.is_empty() && new != self.prefab);
        self.asked = new.map(|new| InstanceEdit::Relink(self.root, new));
    }

    /// The same, where only the prefab around it can change that.
    fn prefab_inside(&mut self, ui: &mut Ui, around: &str, assets: &mut AssetBrowserPanel) {
        let field = AssetField {
            help: "What this is an instance of.",
            parent: Some(file_name(around)),
            is_read_only: true,
            ..AssetField::new(self.id("prefab of"), "Prefab", &[AssetType::Prefab])
        };
        field.show(ui, self.prefab, assets, self.icons);
    }

    /// Why it has nothing of its prefab.
    fn trouble(&self, ui: &mut Ui) {
        let Some(trouble) = self.instance.trouble_at(self.at) else {
            return;
        };
        let text = trouble.to_string();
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
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: GAP,
        };
        let across = Direction::LeftToRight;
        // Into the prefab around it, if it is inside one.
        let file = file_name(&self.instance.link.prefab);
        let these = match count {
            1 => "this override".to_string(),
            count => format!("these {}", overrides(count)),
        };
        let unused = self.unused();
        let can_apply = |it: &&Override| {
            let is_unused = unused.contains(&std::ptr::from_ref(*it));
            part_there(it, is_unused, file).is_ok()
        };
        let can_apply = self.changes.iter().any(can_apply);
        // No button here has the keys after a click: Ctrl+Z must still undo.
        let revert = Button::new("Revert All").takes_focus(false);
        let revert = revert.tooltip("Revert All\nMakes this as it is in the prefab again");
        let apply = Button::new("Apply All").takes_focus(false);
        let apply = apply.enabled(can_apply);
        let apply = apply.tooltip(format!("Apply All\nWrites {these} into {file}"));
        let width_of = |ui: &mut Ui, button: &Button| button.desired_size(ui).x.ceil();
        let (revert_w, apply_w) = (width_of(ui, &revert), width_of(ui, &apply));
        let width = ui.available_size().x;
        let font = ui.style().fonts.body;
        let room = width - END_W - revert_w - apply_w - BUTTON_GAP - 2.0 * GAP - FOLD_W;
        let fits = |text: &String| ui.painter().measure_text(text, font, None).x <= room;
        // The prefab is in the row above, too: the words go before the buttons are below them.
        let whole = match count {
            0 => overrides(0),
            count => format!("{} of {}", overrides(count), asset_name(file)),
        };
        let texts = [whole.clone(), overrides(count)];
        let text = texts.into_iter().find(fits);
        let is_below = count > 0 && text.is_none();
        let text = text.unwrap_or(whole);
        let lines = if is_below { 2.0 } else { 1.0 };
        let all = ui.allocate(Vec2::new(width, lines * FIELD_H + (lines - 1.0) * GAP));
        let row = Rect::from_min_size(all.min, Vec2::new(width, FIELD_H));
        let end = row.max.x - END_W;
        let more = Pos2::new(end + 2.0, row.min.y);
        let more = Rect::from_min_size(more, Vec2::new(END_W - 4.0, FIELD_H));
        let buttons_y = all.max.y - (FIELD_H + SMALL_H) * 0.5;
        let revert_at = Pos2::new(end - revert_w, buttons_y);
        let revert_at = Rect::from_min_size(revert_at, Vec2::new(revert_w, SMALL_H));
        let apply_at = Pos2::new(revert_at.min.x - BUTTON_GAP - apply_w, buttons_y);
        let apply_at = Rect::from_min_size(apply_at, Vec2::new(apply_w, SMALL_H));
        let buttons_x = match count {
            0 => end,
            _ if is_below => end,
            _ => apply_at.min.x,
        };
        let fold = Rect::from_min_max(row.min, Pos2::new(buttons_x - GAP, row.max.y));

        ui.name_next("changes");
        let fold_id = self.id("changes of");
        let resp = ui.interact(fold_id, fold);
        let style = ui.style();
        let color = match count {
            0 => style.palette.text_secondary,
            _ => style.palette.text,
        };
        let mut text_x = row.min.x;
        if count > 0 {
            let at = Pos2::new(row.min.x + 5.0, fold.center().y);
            chevron(ui, at, *is_open, resp.hovered);
            text_x += FOLD_W;
        }
        line_text(ui, text_x, fold, fold.max.x - text_x, &text, color);
        // For scripts the same in a wide panel and in a narrow one.
        if let Some(node) = ui.record(fold_id, WidgetKind::Header, &overrides(count), fold) {
            node.checked = Some(*is_open);
        }
        if resp.clicked {
            *is_open = !*is_open;
        }

        let buttons = self.id("buttons");
        let ((applies, does_revert), _) = ui.run_at(all, across, buttons, options, |ui| {
            self.more(ui, more);
            if count == 0 {
                return (false, false);
            }
            ui.name_next("apply all");
            let applies = apply.at(apply_at).show(ui).clicked;
            ui.name_next("revert all");
            (applies, revert.at(revert_at).show(ui).clicked)
        });
        if applies {
            // Also what cannot be: the user is told why.
            let targets = self.changes.iter().map(|it| Target::of(it)).collect();
            self.asked = Some(InstanceEdit::Apply(self.root, targets));
        }
        if does_revert {
            let targets = self.changes.iter().map(|it| Target::of(it)).collect();
            self.asked = Some(InstanceEdit::Revert(self.root, targets));
        }
        self.save_prefab(ui, asset_name(file));
        if *is_open && count > 0 {
            self.lines(ui);
        }
        ui.add_space(4.0);
    }

    /// What was applied is in the open prefab and not in its file: the other instances still
    /// have the old one.
    fn save_prefab(&mut self, ui: &mut Ui, prefab: &str) {
        if !self.has_applied {
            return;
        }
        let text = format!("{prefab} has unsaved changes");
        let save = format!("Save {prefab}");
        let note = Note::new(&text).button(Some(&save));
        if ui.named("applied", |ui| note.show(ui)) {
            self.asked = Some(InstanceEdit::Save(self.root));
        }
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
        const NOT_THERE: &str = "The file of the prefab is not there";
        // A variant opens without the prefab that it is made from.
        let trouble = self.instance.trouble_at(self.at);
        let is_gone = trouble.is_some_and(|it| it.path() == self.prefab);
        let can_unlink = self.instance.base.is_some();
        let (mut unlinks, mut opens) = (false, false);
        ui.named("more", |ui| {
            Popup::new(popup, at, 0.0).show(ui, |ui| {
                opens = ui.menu_item_blocked("Open Prefab", None, is_gone.then_some(NOT_THERE));
                // One inside another belongs to the prefab around it.
                if self.at.is_empty() {
                    ui.separator();
                    let why = (!can_unlink).then_some(NOT_THERE);
                    unlinks = ui.menu_item_blocked("Unlink Prefab", None, why);
                }
            });
        });
        if opens {
            self.asked = Some(InstanceEdit::Open(self.prefab.to_string()));
        }
        if unlinks {
            self.asked = Some(InstanceEdit::Unlink(self.root));
        }
    }

    /// Those that the prefab has no place for.
    fn unused(&self) -> HashSet<*const Override> {
        let unused = self.instance.unused().into_iter();
        unused.map(std::ptr::from_ref).collect()
    }

    fn lines(&mut self, ui: &mut Ui) {
        let unused = self.unused();
        let lines = self.changes.iter().map(|it| {
            let is_used = !unused.contains(&std::ptr::from_ref(*it));
            line_of(self.registry, self.instance, self.at, it, is_used)
        });
        let lines: Vec<_> = lines.collect();
        let places: Vec<_> = lines.iter().map(Line::place).collect();
        let names = unique_segments(places.iter().map(String::as_str));
        let mut asked = None;
        for ((line, it), name) in lines.iter().zip(&self.changes).zip(names) {
            asked = ui.named(&name, |ui| self.line(ui, line, it)).or(asked);
        }
        self.asked = asked.or(self.asked.take());
    }

    /// The name of what is changed, with where it is, and below that its value to read, at the end
    /// of which is what can be done with it.
    fn line(&self, ui: &mut Ui, line: &Line<'_>, of: &Override) -> Option<InstanceEdit> {
        // Not by its place in the list, which another one can have by the end of a click.
        let id = self.id("change").with(&of.at);
        let id = id.with(format!("{:?} {:?}", of.part, of.path));
        let prefab = file_name(&self.instance.link.prefab);
        let (back, tip) = match line.is_used {
            true => ("Revert", "Revert\nBack to the prefab"),
            false => ("Remove", "Remove this override"),
        };
        // A click leaves the keys where they are: Ctrl+Z must still undo.
        let small = |label: &str, tip: &str| {
            let button = Button::new(label).tooltip(tip);
            button.takes_focus(false).tab_stop()
        };
        let back = small(back, tip);
        let apply = small("Apply", &format!("Apply\nWrites it into {prefab}"));
        let can_apply = part_there(of, !line.is_used, prefab).is_ok();

        let width = ui.available_size().x;
        let name = ui.allocate(Vec2::new(width, LABEL_ABOVE_H));
        let style = ui.style();
        let font = style.fonts.body;
        let (place, whole) = (line.place(), width - END_W);
        let shown = match ui.painter().measure_text(&place, font, None).x <= whole {
            true => place.clone(),
            false => words_in(&line.words(), ui, font, whole),
        };
        let first = name.min.x;
        line_text(ui, first, name, whole, &shown, style.palette.text);
        if shown != place && ui.contains_pointer(name) {
            show_tooltip_for(ui, name, &place);
        }

        // The buttons end where the fields do.
        let row = Rect::from_min_size(ui.cursor(), Vec2::new(width, FIELD_H));
        let mut end = row.max.x - END_W;
        let mut place = |ui: &mut Ui, button: &Button| {
            let width = button.desired_size(ui).x.ceil();
            let at = Pos2::new(end - width, row.min.y + (FIELD_H - SMALL_H) * 0.5);
            end = at.x - BUTTON_GAP;
            Rect::from_min_size(at, Vec2::new(width, SMALL_H))
        };
        let back_at = place(ui, &back);
        let apply_at = can_apply.then(|| place(ui, &apply));
        let value = Rect::from_min_max(row.min, Pos2::new(end, row.max.y));
        let options = || UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        ui.allocate(Vec2::new(width, FIELD_H));
        ui.run_at(
            value,
            Direction::TopDown,
            id.with("value"),
            options(),
            |ui| self.value(ui, line),
        );
        ui.name_next("change");
        let shown = match line.is_used {
            true => &*line.value,
            false => NOT_THERE,
        };
        let whole = Rect::from_min_max(name.min, row.max);
        ui.record(id, WidgetKind::Label, shown, whole);

        let across = Direction::LeftToRight;
        let (asked, _) = ui.run_at(row, across, id.with("buttons"), options(), |ui| {
            let applies = apply_at.is_some_and(|at| {
                ui.name_next("apply");
                apply.at(at).show(ui).clicked
            });
            ui.name_next("reset");
            let reverts = back.at(back_at).show(ui).clicked;
            let all = || vec![Target::of(of)];
            match (applies, reverts) {
                (true, _) => Some(InstanceEdit::Apply(self.root, all())),
                (_, true) => Some(InstanceEdit::Revert(self.root, all())),
                _ => None,
            }
        });
        ui.add_space(GAP);
        asked
    }

    /// The value, to read: a colour with its swatch, a vector with its axes, and what has rows of
    /// its own in words.
    fn value(&self, ui: &mut Ui, line: &Line<'_>) {
        let has_rows = |kind: &Kind| {
            matches!(
                kind,
                Kind::Type(_) | Kind::List(_) | Kind::Array(..) | Kind::Map(_)
            )
        };
        let field = line.field.filter(|(field, _)| !has_rows(&field.kind));
        if let Some((field, value)) = field.filter(|_| line.is_used) {
            let mut rows = ReadRows::new(&self.objects, &[]);
            rows.is_bare = true;
            rows.called(ui, &line.name, field, value);
            return;
        }
        let palette = ui.style().palette;
        let (text, color) = match line.is_used {
            true => (&*line.value, palette.text),
            false => (NOT_THERE, palette.text_secondary),
        };
        let room = slot(ui, ui.available());
        if !line.is_used {
            show_tooltip_for(ui, room, "The prefab does not have this any more");
        }
        ui.named_field(&line.name, |ui| {
            read_out(ui, room, &[word(text, color)], text);
        });
    }
}

/// `Bulb / Point Light`, without the first words where there is no room for them.
fn words_in(words: &[&str], ui: &mut Ui, font: f32, room: f32) -> String {
    for start in 0..words.len() {
        let mut text = words[start..].join(" / ");
        if start > 0 {
            text.insert_str(0, "\u{2026} / ");
        }
        if ui.painter().measure_text(&text, font, None).x <= room {
            return text;
        }
    }
    let last = words.last().map_or("", |last| last);
    ui.painter().elide(last, font, room, Elide::Middle)
}
