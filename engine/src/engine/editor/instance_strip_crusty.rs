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
use uuid::Uuid;

use super::asset_browser::AssetBrowserPanel;
use super::asset_field_crusty::AssetField;
use super::edits::Targets;
use super::icons::{own_colors, paint_icon};
use super::inspector_crusty::ground;
use super::instance_look::{changes, line_of, Line};
use super::instances::Target;
use super::pick_list::line_text;
use super::prefab_apply::{part_there, Applied};
use super::property_panel::{chevron, BODY_X, CHEVRON_X};
use super::row_layout::{draw_label, label_width, LabelOf, END_W, FIELD_H, GAP};
use super::theme::Palette;
use crate::engine::assets::asset_source::file_name;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::ecs::ComponentRegistry;
use crate::engine::scene::instance::{part_of, Instance};
use crate::engine::scene::links::Override;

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
    let all = instance.link.overrides.iter();
    let mut strip = Strip {
        root: targets.scene.id_of(outer)?,
        changes: all.filter(|it| it.at.starts_with(&at)).collect(),
        at: &at,
        prefab,
        instance: &instance,
        registry: targets.registry,
        waiting,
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
    /// What waits for a save of its prefab.
    waiting: &'a [Applied],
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

    /// Whether it is applied, and waits for that to be saved.
    fn waits(&self, it: &Override) -> bool {
        let mut waiting = self.waiting.iter();
        waiting.any(|own| own.is_of(self.root, self.instance, it))
    }

    /// Which one it is of.
    fn prefab(&mut self, ui: &mut Ui, assets: &mut AssetBrowserPanel) {
        let field = AssetField {
            help: "What this is an instance of. Another one keeps the changes that fit it.",
            can_be_none: false, // A prefab has no picture but its icon.
            is_compact: true,
            ..AssetField::new(self.id("prefab of"), "Prefab", &[AssetType::Prefab])
        };
        // In a narrow panel the label is above: the button is in the line of the field.
        let width = ui.available_size().x;
        let at = ui.cursor() + Vec2::new(0.0, field.label_above(width));
        let line = Rect::from_min_size(at, Vec2::new(width, FIELD_H));
        let (_, new) = field.show(ui, self.prefab, assets, self.icons);
        // Somebody can paste nothing.
        let new = new.filter(|new| !new.is_empty() && new != self.prefab);
        self.asked = new.map(|new| InstanceEdit::Relink(self.root, new));
        self.open(ui, line);
    }

    /// The button at the end of `line` that leads to the prefab itself.
    fn open(&mut self, ui: &mut Ui, line: Rect) {
        let at = Pos2::new(line.max.x - END_W + 2.0, line.min.y);
        let at = Rect::from_min_size(at, Vec2::new(END_W - 4.0, FIELD_H));
        // A variant opens without the prefab that it is made from.
        let trouble = self.instance.trouble_at(self.at);
        let file = file_name(self.prefab);
        let open = Button::new("").icon(self.icon("arrow-right")).ghost();
        let open = open.icon_tint(ui.style().palette.text_secondary);
        let open = open.tooltip(format!("Open Prefab\nOpens {file} in a tab of its own."));
        let open = open.takes_focus(false).at(at);
        let open = open.enabled(trouble.is_none_or(|it| it.path() != self.prefab));
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let id = self.id("open");
        let (is_clicked, _) = ui.run_at(line, Direction::LeftToRight, id, options, |ui| {
            ui.name_next("open");
            open.show(ui).clicked
        });
        if is_clicked {
            self.asked = Some(InstanceEdit::Open(self.prefab.to_string()));
        }
    }

    /// The same, where only the prefab around it can change that.
    fn prefab_inside(&mut self, ui: &mut Ui, around: &str) {
        let width = ui.available_size().x;
        let row = ui.allocate(Vec2::new(width, FIELD_H));
        let start = label_width(width);
        let help = format!("What this is an instance of. It is set in {around}.");
        let label = LabelOf {
            text: "Prefab",
            help: &help,
            ..Default::default()
        };
        draw_label(ui, row, row, label, start);
        let (left, font) = (row.min.x + start, ui.style().fonts.body);
        let room = row.max.x - END_W - left;
        let path = ui.painter().elide(self.prefab, font, room, Elide::Start);
        line_text(ui, left, row, room, &path, ui.style().palette.text);
        ui.name_next("Prefab");
        ui.record(self.id("prefab"), WidgetKind::Label, self.prefab, row);
        self.open(ui, row);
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
        let text = match count {
            0 => "No changes".to_string(),
            count => changes(count),
        };
        // No button here has the keys after a click: Ctrl+Z must still undo.
        let revert = Button::new("Revert All").takes_focus(false);
        let revert = revert.tooltip("Revert All\nMakes all of it as it is in the prefab.");
        let revert_w = revert.desired_size(ui).x.ceil();
        // Into the prefab around it, if it is inside one.
        let file = file_name(&self.instance.link.prefab);
        let apply = Button::new("Apply All").takes_focus(false);
        let apply = apply.tooltip(format!("Apply All\nMakes {file} as this is."));
        let unused = self.unused();
        let can_apply = |it: &&Override| {
            let is_unused = unused.contains(&std::ptr::from_ref(*it));
            part_there(it, is_unused, file).is_ok() && !self.waits(it)
        };
        let apply = apply.enabled(self.changes.iter().any(can_apply));
        let apply_w = apply.desired_size(ui).x.ceil();
        let font = ui.style().fonts.body;
        let text_w = ui.painter().measure_text(&text, font, None).x;
        let width = ui.available_size().x;
        // In a narrow panel the two buttons are below the count: nothing of them is cut.
        let buttons_w = apply_w + GAP + revert_w;
        let is_below = count > 0 && text_w + 2.0 * GAP + buttons_w > width - END_W;
        let lines = if is_below { 2.0 } else { 1.0 };
        let all = ui.allocate(Vec2::new(width, lines * FIELD_H + (lines - 1.0) * GAP));
        let row = Rect::from_min_size(all.min, Vec2::new(width, FIELD_H));
        let end = row.max.x - END_W;
        let more = Pos2::new(end + 2.0, row.min.y);
        let more = Rect::from_min_size(more, Vec2::new(END_W - 4.0, FIELD_H));
        let buttons_y = all.max.y - FIELD_H;
        let revert_at = Pos2::new(end - revert_w, buttons_y);
        let revert_at = Rect::from_min_size(revert_at, Vec2::new(revert_w, FIELD_H));
        let apply_at = Pos2::new(revert_at.min.x - GAP - apply_w, buttons_y);
        let apply_at = Rect::from_min_size(apply_at, Vec2::new(apply_w, FIELD_H));
        // Left of the words, as in the title of a section.
        let fold = Pos2::new(row.min.x - BODY_X, row.min.y);
        let buttons_x = match count {
            0 => end,
            _ if is_below => end,
            _ => apply_at.min.x,
        };
        let fold = Rect::from_min_max(fold, Pos2::new(buttons_x - GAP, row.max.y));

        ui.name_next("changes");
        let fold_id = self.id("changes of");
        let resp = ui.interact(fold_id, fold);
        let style = ui.style();
        let color = match (count, resp.hovered) {
            (count, true) if count > 0 => style.palette.text,
            _ => style.palette.text_secondary,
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
        let ((applies, does_revert), _) = ui.run_at(all, across, buttons, options, |ui| {
            if self.at.is_empty() {
                self.more(ui, more);
            }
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
            let new = self.changes.iter().filter(|it| !self.waits(it));
            let targets = new.map(|it| Target::of(it)).collect();
            self.asked = Some(InstanceEdit::Apply(self.root, targets));
        }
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
                let why = (!can_unlink).then_some("The file of the prefab is not there");
                unlinks = ui.menu_item_blocked("Unlink Prefab", None, why);
            });
        });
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

    fn line(&self, ui: &mut Ui, line: &Line, of: &Override) -> Option<InstanceEdit> {
        // Not by its place in the list, which another one can have by the end of a click.
        let id = self.id("change").with(&of.at);
        let id = id.with(format!("{:?} {:?}", of.part, of.path));
        let row = ui.allocate(Vec2::new(ui.available_size().x, FIELD_H));
        let style = ui.style();
        let (place, value) = match line.is_used {
            true => (style.palette.text_secondary, style.palette.text),
            // Still to be read: it says what is left over.
            false => (style.palette.text_secondary, style.palette.text_secondary),
        };
        let shown = match line.is_used {
            true => &*line.value,
            false => "not in prefab",
        };
        let end = row.max.x - 2.0 * END_W;
        let room = (end - row.min.x).max(0.0);
        let font = style.fonts.body;
        let value_w = ui.painter().measure_text(shown, font, None).x.ceil();
        let value_w = value_w.min(room * 0.45);
        line_text(ui, end - GAP - value_w, row, value_w + 1.0, shown, value);
        let room = room - value_w - 3.0 * GAP;
        let words = place_in(line, ui, room);
        line_text(ui, row.min.x, row, room + 1.0, &words, place);

        let slot = |place: f32| {
            let at = Pos2::new(end + 2.0 + place * END_W, row.min.y);
            Rect::from_min_size(at, Vec2::new(END_W - 4.0, FIELD_H))
        };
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
        let button = Button::new("").icon(self.icon(icon)).ghost().at(slot(1.0));
        let button = button.icon_tint(color).tooltip(tip).takes_focus(false);
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let prefab = file_name(&self.instance.link.prefab);
        let waits = self.waits(of);
        let quiet = style.palette.text_secondary;
        let (icon, color, tip) = match waits {
            true => (
                "save-changes",
                Palette::invariant_status().warning,
                format!("Applied. Save {prefab} to update the others."),
            ),
            false => ("arrow-up", quiet, format!("Apply to {prefab}")),
        };
        let apply = Button::new("").icon(self.icon(icon)).ghost().at(slot(0.0));
        let apply = apply.icon_tint(color);
        let apply = apply.tooltip(tip).takes_focus(false);
        let can_apply = part_there(of, !line.is_used, prefab).is_ok();
        let (asked, _) = ui.run_at(row, Direction::LeftToRight, id, options, |ui| {
            let targets = || vec![Target::of(of)];
            if can_apply {
                ui.name_next("apply");
                if apply.show(ui).clicked {
                    return Some(match waits {
                        true => InstanceEdit::Save(self.root),
                        false => InstanceEdit::Apply(self.root, targets()),
                    });
                }
            }
            ui.name_next("reset");
            let is_clicked = button.show(ui).clicked;
            is_clicked.then(|| InstanceEdit::Revert(self.root, targets()))
        });
        asked
    }
}

/// The place of `line`, without the first words where there is no room for them.
fn place_in(line: &Line, ui: &mut Ui, room: f32) -> String {
    let font = ui.style().fonts.body;
    for start in 0..line.words.len() {
        let mut text = line.words[start..].join(" / ");
        if start > 0 {
            text.insert_str(0, "\u{2026} / ");
        }
        if ui.painter().measure_text(&text, font, None).x <= room {
            return text;
        }
    }
    let last = line.words.last().map_or("", |last| last);
    ui.painter().elide(last, font, room, Elide::End)
}
