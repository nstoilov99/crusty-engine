//! Editor Preferences ▸ Keyboard Shortcuts. All rows come from `Keymap::rows`, so every
//! action is here without a list of them that somebody has to extend.

use std::collections::HashMap;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    show_tooltip_for, Button, CollapsingHeader, FormRow, KeyCaps, Label, Note, SectionTitle,
};

use super::icons::paint_icon;
use super::keymap::{Action, ActionStatus, Chord, Context, Keymap, MouseProfile, Preset};
use super::settings_rows::{below, Found, Rows, FIELD_W, GAP, LABEL_W};

/// What the page waits for.
#[derive(Default)]
pub(super) struct Rebinding {
    /// The action that gets the next key.
    pub waiting: Option<Action>,
    /// The key it got, which another action has. Nobody loses a key without a yes.
    taken: Option<(Action, Chord, Action)>,
    /// The last key that went from one action to another.
    moved: Option<Moved>,
}

/// `to` has the key of `from` now, which can be taken back until something else changes.
struct Moved {
    to: Action,
    from: Action,
    before: Keymap,
    after: Keymap,
}

/// The parts of the page. The two contexts of a graph are one place for the user.
const PLACES: [(&str, &[Context]); 4] = [
    ("Everywhere", &[Context::Global]),
    ("Graph editors", &[Context::GraphTab, Context::Canvas]),
    ("While you sculpt", &[Context::Sculpting]),
    ("While you type", &[Context::TextEntry]),
];

/// The actions of a place with the names of their groups, in the order of the table of all
/// actions: Undo comes before Redo.
fn groups_of(contexts: &[Context], found: &[Action]) -> Vec<(&'static str, Vec<Action>)> {
    let mut groups: Vec<(&str, Vec<Action>)> = Vec::new();
    let mut found: Vec<Action> = found.to_vec();
    found.sort();
    for action in found {
        if !contexts.contains(&action.context()) {
            continue;
        }
        let group = action.group();
        match groups.iter_mut().find(|(name, _)| *name == group) {
            Some((_, actions)) => actions.push(action),
            None => groups.push((group, vec![action])),
        }
    }
    // What one looks for first.
    groups.sort_by_key(|(name, _)| *name != "General");
    groups
}

/// Returns whether the user wants all shortcuts back, which has to be asked for.
pub(super) fn show(
    ui: &mut Ui,
    rows: &mut Rows,
    keymap: &mut Keymap,
    state: &mut Rebinding,
    icons: &HashMap<String, TextureId>,
) -> bool {
    let wants_reset = presets(ui, rows, keymap);
    let is_searching = rows.is_searching();
    if !is_searching && !rows.is_page_shown() {
        *state = Rebinding::default();
        return wants_reset;
    }
    let by_name = is_searching && rows.finds("", &[]) == Some(Found::ByName);
    let query = if by_name { "" } else { rows.query() };
    let query = query.to_string();
    let found: Vec<Action> = match rows.is_first_round() {
        true => keymap
            .rows_matching(&query)
            .into_iter()
            .map(|row| row.action)
            .collect(),
        false => Vec::new(),
    };
    rows.found[super::prefs_pages::SHORTCUTS_PAGE] += found.len();
    // All fields of the window are in one line.
    let left = ui.cursor().x;
    for (place, contexts) in PLACES {
        let groups = groups_of(contexts, &found);
        if groups.is_empty() {
            continue;
        }
        let mut list = |ui: &mut Ui| {
            for (at, (group, actions)) in groups.iter().enumerate() {
                let title = SectionTitle::new(group).group();
                if at == 0 { title.first() } else { title }.show(ui);
                ui.add_space(GAP);
                for action in actions {
                    let label_w = LABEL_W - (ui.cursor().x - left);
                    shortcut(ui, label_w, keymap, *action, state, &query, icons);
                }
            }
        };
        if is_searching {
            rows.title(ui, &format!("Keyboard Shortcuts \u{b7} {place}"));
            list(ui);
        } else {
            ui.add_space(GAP);
            let header = CollapsingHeader::new(place).band();
            let header = header.id(Id::new("shortcuts of").with(place));
            header.default_open(true).show(ui, |ui| {
                ui.add_space(GAP);
                list(ui);
            });
        }
    }
    wants_reset
}

/// The rows above the shortcuts.
fn presets(ui: &mut Ui, rows: &mut Rows, keymap: &mut Keymap) -> bool {
    rows.section(super::prefs_pages::SHORTCUTS);
    let words = [
        "Shortcut style",
        "Takes all the shortcuts that are usual there. Your own are gone then",
    ];
    let is_own = keymap.is_customized();
    let mut preset = keymap.preset;
    let label = Preset::label;
    rows.choice(
        ui,
        words,
        &mut preset,
        Preset::default(),
        &Preset::ALL,
        label,
    );
    if preset != keymap.preset {
        *keymap = Keymap::from_preset(preset);
    }
    if is_own {
        rows.note(
            ui,
            "Another style replaces all shortcuts below, also those you changed.",
        );
    }
    let words = [
        "Mouse style",
        "Crusty adds to a selection with Shift and a click, Unreal Engine with Ctrl",
    ];
    let default = Keymap::from_preset(keymap.preset).mouse_profile;
    let label = MouseProfile::label;
    let profile = &mut keymap.mouse_profile;
    rows.choice(ui, words, profile, default, &MouseProfile::ALL, label);
    let adds = match keymap.mouse_profile {
        MouseProfile::Crusty => "Shift and a click adds to the selection in a graph.",
        MouseProfile::Unreal => "Ctrl and a click adds to the selection in a graph.",
    };
    rows.note(ui, adds);
    let words = [
        "Your own shortcuts",
        "Takes back all that you changed on this page",
    ];
    let mut wants_reset = false;
    rows.row(ui, words, false, String::new, |ui| {
        let why = (!is_own).then_some("You have not changed a shortcut yet");
        let reset = Button::new("Reset Shortcuts\u{2026}").blocked(why);
        wants_reset = reset.show(ui).clicked;
    });
    rows.changed[super::prefs_pages::SHORTCUTS_PAGE] += usize::from(is_own);
    if rows.is_page_shown() {
        rows.note(ui, "Click a shortcut below, and press the new keys.");
    }
    wants_reset
}

fn shortcut(
    ui: &mut Ui,
    label_w: f32,
    keymap: &mut Keymap,
    action: Action,
    state: &mut Rebinding,
    query: &str,
    icons: &HashMap<String, TextureId>,
) {
    let preset = Keymap::from_preset(keymap.preset);
    let default = preset.chords_for(action);
    let chords = keymap.chords_for(action).to_vec();
    let words = |chords: &[Chord]| match chords {
        [] => "no key".to_string(),
        chords => {
            let chords: Vec<_> = chords.iter().map(Chord::label).collect();
            chords.join(" or ")
        }
    };
    // A script finds a shortcut by the id of its action: `graph.frame_selection`.
    let row = FormRow::new(action.name())
        .name(action.id())
        .mark(query)
        .label_width(label_w)
        .max_field(FIELD_W)
        .reset((chords != default).then(|| words(default)))
        .show(ui, |ui| {
            slot(ui, action, &chords, state.waiting == Some(action), icons)
        });
    ui.add_space(GAP);
    if row.inner {
        *state = Rebinding {
            waiting: Some(action),
            ..Rebinding::default()
        };
    }
    if row.reset {
        keymap.reset(action);
    }
    if let Some((_, chord, other)) = state.taken.filter(|(of, ..)| *of == action) {
        below(ui, label_w, FIELD_W, |ui| {
            ask_to_move(ui, keymap, state, (action, chord, other))
        });
    }
    let Some(moved) = state.moved.as_ref().filter(|moved| moved.to == action) else {
        return;
    };
    // Something else has changed since.
    if *keymap != moved.after {
        state.moved = None;
        return;
    }
    let text = format!("{} has no shortcut now.", moved.from.name());
    let undoes = below(ui, label_w, FIELD_W, |ui| {
        Note::new(&text).warning().button(Some("Undo")).show(ui)
    });
    if undoes {
        keymap.clone_from(&moved.before);
        state.moved = None;
    }
}

/// The question before `other` loses its key to `action`: what both of them have after it.
fn ask_to_move(
    ui: &mut Ui,
    keymap: &mut Keymap,
    state: &mut Rebinding,
    (action, chord, other): (Action, Chord, Action),
) {
    let keys = chord.label();
    let mut left = keymap.chords_for(other).to_vec();
    left.retain(|it| *it != chord);
    let question = format!("{keys} belongs to {} now.", other.name());
    Note::new(&question).warning().show(ui);
    ui.add_space(GAP);
    let rest = left.first().map(Chord::label);
    for (of, keys) in [(action, Some(&keys)), (other, rest.as_ref())] {
        let row = FormRow::new(of.name()).label_width(140.0);
        row.no_reset().show(ui, |ui| {
            Label::new("gets").wrap(false).show(ui);
            match keys {
                Some(keys) => {
                    KeyCaps::new(keys).show(ui);
                }
                None => {
                    Label::new("no shortcut").wrap(false).show(ui);
                }
            }
        });
    }
    ui.add_space(GAP);
    ui.horizontal(|ui| {
        ui.set_spacing(GAP * 2.0);
        ui.name_next("Rebind anyway");
        if Button::new(format!("Reassign {keys}")).show(ui).clicked {
            let before = keymap.clone();
            keymap.set_chords(other, left.clone());
            keymap.set_chords(action, vec![chord]);
            state.taken = None;
            state.moved = left.is_empty().then(|| Moved {
                to: action,
                from: other,
                before,
                after: keymap.clone(),
            });
        }
        if ui.button("Cancel").clicked {
            state.taken = None;
        }
    });
}

/// The keys of an action, or what to do while it waits for new ones. Returns whether it was
/// clicked.
fn slot(
    ui: &mut Ui,
    action: Action,
    chords: &[Chord],
    waits: bool,
    icons: &HashMap<String, TextureId>,
) -> bool {
    let style = ui.style();
    let palette = style.palette;
    let rect = ui.allocate(Vec2::new(
        ui.available_size().x,
        style.metrics.control_height,
    ));
    let id = Id::new(("shortcut", action.id()));
    let resp = ui.interact(id, rect);
    let labels: Vec<_> = chords.iter().map(Chord::label).collect();
    let is_free = action.status() == ActionStatus::Live;
    if let Some(node) = ui.record(id, WidgetKind::Button, action.name(), rect) {
        node.value = Some(labels.join(", "));
        node.enabled = is_free;
    }
    let round = style.rounding.widget;
    if is_free {
        let fill = match resp.hovered {
            true => palette.hover,
            false => palette.input,
        };
        let border = match waits {
            true => palette.focus_ring,
            false => palette.stroke,
        };
        ui.painter().rect_filled(rect, round, fill);
        ui.painter()
            .rect_stroke(rect, round, style.metrics.border, border);
    } else {
        ui.painter().rect_filled(rect, round, style.read_ground());
    }
    let middle = rect.center().y;
    let mut x = rect.min.x + 6.0;
    let say = |ui: &mut Ui, text: &str, color, x: f32| {
        let size = ui.painter().measure_text(text, style.fonts.body, None);
        let at = Pos2::new(x, middle - size.y * 0.5);
        ui.painter().text(at, text, style.fonts.body, color, None);
    };
    if waits {
        let hint = "Press the keys\u{2026}  Esc: cancel, Del: no key";
        say(ui, hint, palette.text, x);
        return false;
    }
    if labels.is_empty() {
        say(ui, "No key", palette.text_secondary, x);
    }
    for (at, label) in labels.iter().enumerate() {
        if at > 0 {
            say(ui, "or", palette.text_secondary, x);
            x += ui.painter().measure_text("or", style.fonts.body, None).x + 8.0;
        }
        let caps = KeyCaps::new(label);
        let width = caps.width(ui);
        caps.paint(ui, Pos2::new(x, middle));
        x += width + 8.0;
    }
    let (text, why) = match action.status() {
        ActionStatus::Live => {
            if resp.hovered {
                show_tooltip_for(ui, rect, "Click, then press the new keys");
            }
            return resp.clicked;
        }
        ActionStatus::Unimplemented => ("Not built yet", "Nothing happens with this key yet"),
        ActionStatus::Fixed => (
            "Can\u{2019}t be changed",
            "This key closes a window or a menu, ends a drag and leaves a field everywhere",
        ),
    };
    let size = ui.painter().measure_text(text, style.fonts.body, None);
    let mut right = rect.max.x - 8.0;
    if let Some(lock) = icons.get("lock") {
        const ICON: f32 = 14.0;
        let center = Pos2::new(right - ICON * 0.5, middle);
        paint_icon(ui, *lock, center, ICON, palette.text_secondary);
        right -= ICON + 4.0;
    }
    say(ui, text, palette.text_secondary, right - size.x);
    if resp.hovered {
        show_tooltip_for(ui, rect, why);
    }
    false
}

/// Before the window, which would close with Escape.
pub(super) fn hear(ui: &mut Ui, keymap: &mut Keymap, state: &mut Rebinding) {
    let Some(action) = state.waiting else {
        return;
    };
    // Ctrl or Shift alone comes as a key without a name: more is to follow.
    let mut presses = ui.ctx().input.key_presses.iter();
    let Some(press) = presses.find(|it| it.key != Key::Unknown).cloned() else {
        return;
    };
    ui.ctx_mut().input.consume_keys_and_presses();
    state.waiting = None;
    match press.key {
        Key::Escape => {}
        Key::Delete => keymap.set_chords(action, Vec::new()),
        key => {
            let chord = Chord::new(key, press.modifiers);
            let mut wanted = keymap.clone();
            wanted.set_chords(action, vec![chord]);
            let clashes = wanted.conflicts();
            let clash = clashes
                .iter()
                .find(|clash| clash.first == action || clash.second == action);
            match clash {
                Some(clash) if clash.first == action => {
                    state.taken = Some((action, chord, clash.second));
                }
                Some(clash) => state.taken = Some((action, chord, clash.first)),
                None => *keymap = wanted,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_is_in_one_place() {
        let all: Vec<Action> = Action::all().collect();
        let places = PLACES.iter().map(|(_, contexts)| groups_of(contexts, &all));
        let mut shown: Vec<Action> = places.flatten().flat_map(|(_, actions)| actions).collect();
        shown.sort();
        assert_eq!(shown, all);
    }

    #[test]
    fn the_first_group_has_undo_before_redo() {
        let all: Vec<Action> = Action::all().collect();
        let groups = groups_of(PLACES[0].1, &all);
        let (name, actions) = &groups[0];
        let place = |of: Action| actions.iter().position(|it| *it == of);
        assert_eq!(*name, "General");
        assert!(place(Action::UNDO) < place(Action::REDO));
    }
}
