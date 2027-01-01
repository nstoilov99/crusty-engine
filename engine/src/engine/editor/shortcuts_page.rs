//! Editor Preferences ▸ Keyboard Shortcuts. All rows come from `Keymap::rows`, so every
//! action is here without a list of them that somebody has to extend.

use super::input_binding::KeyField;
use super::pick_list::{Pick, PickList, Picked, Picture};
use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers};
use crusty_gui::math::{Rect, Vec2};
use crusty_gui::widgets::{Button, Checkbox, FormRow, KeyCaps, Label, Note, Popup};

use super::keymap::{Action, ActionStatus, Chord, Context, Keymap, MouseProfile, Preset};
use super::settings_rows::{below, Found, Rows, FIELD_W, GAP, LABEL_W};

const SLOT_W: f32 = super::settings_rows::CHOICE_W;

/// What the page waits for.
#[derive(Default)]
pub(super) struct Rebinding {
    /// The action that gets the next key.
    pub waiting: Option<Action>,
    /// The chosen alternative. None replaces the whole list after confirmation.
    index: Option<usize>,
    /// Before listening or applying a pick on a row with two shortcuts.
    replace: Option<(Action, BindingChange)>,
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

#[derive(Clone, Copy)]
enum BindingChange {
    Listen,
    Pick(Chord),
}

impl Rebinding {
    fn change_one(&mut self, keys: &mut Keymap, action: Action, at: usize, change: BindingChange) {
        *self = Self {
            index: Some(at),
            ..Self::default()
        };
        apply_pick(keys, self, action, change);
    }

    fn changed(&self, keys: &Keymap, action: Action, chord: Option<Chord>) -> Vec<Chord> {
        let Some(at) = self.index else {
            return chord.into_iter().collect();
        };
        let mut chords = keys.chords_for(action).to_vec();
        if at < chords.len() {
            chords.remove(at);
        }
        if let Some(chord) = chord {
            if !chords.contains(&chord) {
                chords.insert(at.min(chords.len()), chord);
            }
        }
        chords
    }

    fn request(&mut self, keys: &mut Keymap, action: Action, change: BindingChange) {
        *self = Self::default();
        if keys.chords_for(action).len() > 1 {
            self.replace = Some((action, change));
        } else {
            apply_pick(keys, self, action, change);
        }
    }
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
) -> bool {
    if rows.is_page_shown() {
        Note::new("Click a shortcut or press Enter, then press new keys. Esc cancels.").show(ui);
        ui.add_space(8.0);
    }
    let wants_reset = presets(ui, rows, keymap);
    let is_searching = rows.is_searching();
    if !is_searching && !rows.is_page_shown() {
        *state = Rebinding::default();
        return wants_reset;
    }
    // A shortcut is found by its name or its key: those are there already.
    if !rows.is_first_pass() {
        return wants_reset;
    }
    let by_name = is_searching && rows.finds("", &[]) == Some(Found::ByName);
    let query = if by_name { "" } else { rows.query() };
    let query = query.to_string();
    let found = keymap.rows_matching(&query).into_iter();
    let found: Vec<Action> = found.map(|row| row.action).collect();
    rows.found[super::prefs_pages::SHORTCUTS_PAGE] += found.len();
    // All fields of the window are in one line.
    let left = ui.cursor().x;
    for (place, contexts) in PLACES {
        let groups = groups_of(contexts, &found);
        if groups.is_empty() {
            continue;
        }
        for (group, actions) in groups {
            let title = format!("{place} · {group}");
            let name = if place == "Everywhere" { group } else { &title };
            rows.title(ui, name);
            ui.add_space(GAP);
            for action in actions {
                let label_w = LABEL_W - (ui.cursor().x - left);
                shortcut(ui, label_w, keymap, action, state, &query);
            }
        }
    }
    wants_reset
}

/// The rows above the shortcuts.
fn presets(ui: &mut Ui, rows: &mut Rows, keymap: &mut Keymap) -> bool {
    rows.section("Style");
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
        let why = "No shortcuts of your own yet";
        // Red is for the question that it asks first.
        let reset = Button::new("Reset Shortcuts\u{2026}");
        let reset = reset.blocked((!is_own).then_some(why));
        wants_reset = reset.show(ui).clicked;
        if !is_own {
            let dim = ui.style().palette.text_secondary;
            Label::new(why).color(dim).wrap(false).show(ui);
        }
        false
    });
    let counts = is_own && rows.is_first_pass();
    rows.changed[super::prefs_pages::SHORTCUTS_PAGE] += usize::from(counts);
    wants_reset
}

fn shortcut(
    ui: &mut Ui,
    label_w: f32,
    keymap: &mut Keymap,
    action: Action,
    state: &mut Rebinding,
    query: &str,
) {
    let preset = Keymap::from_preset(keymap.preset);
    let default = preset.chords_for(action);
    let chords = keymap.chords_for(action).to_vec();
    let words = |chords: &[Chord]| match chords {
        [] => "No shortcut".to_string(),
        chords => {
            let chords: Vec<_> = chords.iter().map(Chord::label).collect();
            chords.join(" or ")
        }
    };
    let is_own = chords != default;
    // A script finds a shortcut by the id of its action: `graph.frame_selection`.
    let row = FormRow::new(action.name())
        .name(action.id())
        .mark(query)
        .label_width(label_w)
        .max_field(FIELD_W)
        .resets_beside()
        .reset(is_own.then(|| words(default)))
        .show(ui, |ui| {
            let listening = (state.waiting == Some(action)).then_some(state.index.unwrap_or(0));
            let adding = chords.len() == 1
                && (listening == Some(1) || Popup::is_open(ui, slot_id(action, 1).with("list")));
            let count = if adding { 2 } else { chords.len().max(1) };
            let width =
                (ui.available_size().x.min(SLOT_W) - 8.0 * (count - 1) as f32) / count as f32;
            ui.set_spacing(8.0);
            let mut selected = None;
            for at in 0..count {
                let waits = listening == Some(at);
                if let Some(change) = slot(ui, action, &chords, at, waits, width) {
                    selected = Some(change);
                }
            }
            selected
        });
    ui.add_space(GAP);
    if state.waiting == Some(action) && ui.ctx().input.pointer_released {
        state.waiting = None;
    }
    if let Some((at, pick)) = row.inner {
        if let Some(at) = at {
            state.change_one(keymap, action, at, pick);
        } else {
            state.request(keymap, action, pick);
        }
    }
    if state.waiting == Some(action) {
        below(ui, label_w, FIELD_W, |ui| {
            ui.row(ui.style().metrics.control_height, |ui| {
                ui.set_spacing(GAP);
                for (key, does) in [("Esc", "Cancel"), ("Del", "No shortcut")] {
                    KeyCaps::new(key).show(ui);
                    Label::new(does).wrap(false).show(ui);
                    ui.add_space(8.0);
                }
            });
        });
    }
    if row.reset {
        keymap.reset(action);
        *state = Rebinding::default();
    }
    if let Some((_, pick)) = state.replace.filter(|(of, _)| *of == action) {
        let replace = if chords.len() == 2 {
            "Replace both"
        } else {
            "Replace all"
        };
        let prompt = match pick {
            BindingChange::Pick(chord) => format!("{replace} shortcuts with {}?", chord.label()),
            BindingChange::Listen => format!("{replace} shortcuts with one?"),
        };
        let buttons = below(ui, label_w, FIELD_W, |ui| {
            Note::new(&prompt).show(ui);
            ui.add_space(GAP);
            ui.horizontal(|ui| {
                ui.set_spacing(8.0);
                [
                    Button::new("Cancel").show(ui).clicked,
                    Button::new(replace).primary().show(ui).clicked,
                ]
            })
        });
        if buttons[0] || buttons[1] {
            state.replace = None;
        }
        if buttons[1] {
            apply_pick(keymap, state, action, pick);
        }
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
    let after = state.changed(keymap, action, Some(chord));
    for (of, chords) in [(action, &after), (other, &left)] {
        let row = FormRow::new(of.name()).label_width(140.0);
        row.no_reset().show(ui, |ui| {
            Label::new("gets").wrap(false).show(ui);
            if chords.is_empty() {
                Label::new("No shortcut").wrap(false).show(ui);
            }
            for chord in chords {
                KeyCaps::new(&chord.label()).show(ui);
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
            keymap.set_chords(action, after);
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

fn slot_id(action: Action, at: usize) -> Id {
    Id::new(("shortcut", action.id(), at))
}

/// A press starts capture. A pick from the arrow has the chord already.
fn slot(
    ui: &mut Ui,
    action: Action,
    chords: &[Chord],
    at: usize,
    waits: bool,
    width: f32,
) -> Option<(Option<usize>, BindingChange)> {
    let label = chords.get(at).map(Chord::label);
    let rect = ui.allocate(Vec2::new(
        width.min(ui.available_size().x),
        ui.style().metrics.control_height,
    ));
    let id = slot_id(action, at);
    let enabled = action.status() == ActionStatus::Live;
    let field = KeyField {
        id,
        rect,
        label: label.as_deref(),
        shortcut: Some(action.name()),
        waits,
        enabled,
        name: "",
        chooser: "choose",
    };
    let (listen, opened) = if at == 0 {
        field.show(ui)
    } else {
        ui.named_field(&format!("alternative {}", at + 1), |ui| field.show(ui))
    };
    if opened {
        ui.ctx_mut()
            .memory
            .data_remove::<Modifiers>(id.with("list").with("modifiers"));
    }
    if listen {
        return Some((Some(at), BindingChange::Listen));
    }
    let list = id.with("list");
    if enabled && Popup::is_open(ui, list) {
        return choose(ui, list, rect, chords, at);
    }
    None
}

fn choose(
    ui: &mut Ui,
    id: Id,
    anchor: Rect,
    chords: &[Chord],
    at: usize,
) -> Option<(Option<usize>, BindingChange)> {
    let current = chords.get(at).copied();
    let count = chords.len();
    let modifiers = id.with("modifiers");
    let mut mods = ui
        .ctx()
        .memory
        .data_get(modifiers)
        .copied()
        .unwrap_or_else(|| current.map_or(Modifiers::empty(), |it| it.mods));
    let keys = "abcdefghijklmnopqrstuvwxyz0123456789,./;-=[]"
        .chars()
        .map(Key::of_char)
        .chain((1..=24).map(Key::F))
        .chain([
            Key::Space,
            Key::Enter,
            Key::Tab,
            Key::Backspace,
            Key::Insert,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
        ]);
    let picks: Vec<_> = keys
        .map(|key| {
            let chord = Chord::new(key, mods);
            Pick {
                key: chord,
                name: chord.label(),
                note: None,
                picture: Picture::KeyCaps,
                widget: chord.label(),
                words: String::new(),
                group: String::new(),
                blocked: None,
            }
        })
        .collect();
    let list = PickList {
        id,
        anchor,
        nothing: None,
        hint: "Search keys",
        empty: "No matching keys",
        mixed: false,
        rows: 8,
    };
    let mut listen = None;
    let picked = list.show(ui, &picks, current.as_ref(), |ui, _| {
        ui.row(ui.style().metrics.control_height, |ui| {
            ui.set_spacing(12.0);
            for (flag, name) in [
                (Modifiers::CTRL, "Ctrl"),
                (Modifiers::ALT, "Alt"),
                (Modifiers::SHIFT, "Shift"),
                (Modifiers::META, "Win"),
            ] {
                let mut on = mods.contains(flag);
                Checkbox::new(&mut on, name).show(ui);
                mods.set(flag, on);
            }
        });
        if count == 1 && at == 0 {
            if Button::add(ui, "Add Another Shortcut").show(ui).clicked {
                listen = Some((Some(count), BindingChange::Listen));
            }
        } else if count > 1 {
            let label = if count == 2 {
                "Replace both…"
            } else {
                "Replace all…"
            };
            if Button::new(label).show(ui).clicked {
                listen = Some((None, BindingChange::Listen));
            }
        }
    });
    if listen.is_some() {
        Popup::close(ui, id);
        ui.ctx_mut().clear_focus();
    }
    ui.ctx_mut().memory.data_insert(modifiers, mods);
    match picked {
        Some(Picked::This(chord)) => Some((Some(at), BindingChange::Pick(chord))),
        _ => listen,
    }
}

fn apply_pick(keymap: &mut Keymap, state: &mut Rebinding, action: Action, pick: BindingChange) {
    let BindingChange::Pick(chord) = pick else {
        state.waiting = Some(action);
        return;
    };
    let mut wanted = keymap.clone();
    wanted.set_chords(action, state.changed(keymap, action, Some(chord)));
    let clashes = wanted.conflicts();
    let clash = clashes
        .iter()
        .find(|clash| clash.chord == chord && (clash.first == action || clash.second == action));
    match clash {
        Some(clash) if clash.first == action => state.taken = Some((action, chord, clash.second)),
        Some(clash) => state.taken = Some((action, chord, clash.first)),
        None => *keymap = wanted,
    }
}

/// Before the window, which would close with Escape.
pub(super) fn hear(ui: &mut Ui, keymap: &mut Keymap, state: &mut Rebinding) {
    if state.replace.is_some() && ui.ctx().input.key_pressed(Key::Escape) {
        state.replace = None;
        ui.ctx_mut().input.consume_keys_and_presses();
        return;
    }
    let Some(action) = state.waiting else {
        return;
    };
    if ui.ctx().input.pointer_pressed {
        // Keep the new field until release. Otherwise its arrow lands on the
        // first field when that one grows back to fill the row.
        if state.index != Some(1) || keymap.chords_for(action).len() != 1 {
            state.waiting = None;
        }
        return;
    }
    // Ctrl or Shift alone comes as a key without a name: more is to follow.
    let mut presses = ui.ctx().input.key_presses.iter();
    let Some(press) = presses.find(|it| it.key != Key::Unknown).cloned() else {
        return;
    };
    ui.ctx_mut().input.consume_keys_and_presses();
    state.waiting = None;
    match press.key {
        Key::Escape => {}
        Key::Delete => keymap.set_chords(action, state.changed(keymap, action, None)),
        key => apply_pick(
            keymap,
            state,
            action,
            BindingChange::Pick(Chord::new(key, press.modifiers)),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_back_a_cleared_alternative_checks_conflicts_before_appending() {
        let mut keys = Keymap::default();
        let mut state = Rebinding::default();
        let redo = Action::REDO;
        let first = keys.chords_for(redo)[0];
        keys.set_chords(redo, vec![first]);
        let before = keys.clone();
        let save = keys.chords_for(Action::SAVE)[0];
        state.change_one(&mut keys, redo, 1, BindingChange::Listen);
        assert_eq!(state.waiting.take(), Some(redo));
        assert_eq!(state.changed(&keys, redo, None), [first]);
        apply_pick(&mut keys, &mut state, redo, BindingChange::Pick(save));
        assert_eq!(keys, before);
        assert_eq!(state.taken, Some((redo, save, Action::SAVE)));
        let extra = Chord::plain(Key::F(20));
        state.change_one(&mut keys, redo, 1, BindingChange::Pick(extra));
        assert_eq!(keys.chords_for(redo), [first, extra]);
    }

    #[test]
    fn editing_one_shortcut_preserves_the_other_and_never_duplicates_it() {
        let mut keys = Keymap::default();
        let mut state = Rebinding::default();
        let redo = Action::REDO;
        let first = keys.chords_for(redo)[0];
        let chord = Chord::plain(Key::F(20));
        state.change_one(&mut keys, redo, 1, BindingChange::Pick(chord));
        assert_eq!(keys.chords_for(redo), &[first, chord]);
        assert_eq!(state.changed(&keys, redo, None), &[first]);
        state.change_one(&mut keys, redo, 0, BindingChange::Pick(chord));
        assert_eq!(keys.chords_for(redo), &[chord]);
    }

    #[test]
    fn replacing_two_chords_waits_for_confirmation_for_both_entry_points() {
        let mut keys = Keymap::default();
        let before = keys.clone();
        let mut state = Rebinding::default();
        let chord = Chord::plain(Key::F(20));
        for change in [BindingChange::Listen, BindingChange::Pick(chord)] {
            state.request(&mut keys, Action::REDO, change);
            assert!(state.waiting.is_none());
            assert_eq!(keys, before);
            let (action, pick) = state.replace.take().unwrap();
            apply_pick(&mut keys, &mut state, action, pick);
            if matches!(change, BindingChange::Listen) {
                assert_eq!(state.waiting, Some(Action::REDO));
            }
        }
        assert_eq!(keys.chords_for(Action::REDO), &[chord]);
    }

    #[test]
    fn reassigning_the_second_chord_keeps_the_first() {
        let mut keys = Keymap::default();
        let before = keys.clone();
        let mut state = Rebinding::default();
        let save = keys.chords_for(Action::SAVE)[0];
        let first = keys.chords_for(Action::REDO)[0];
        state.change_one(&mut keys, Action::REDO, 1, BindingChange::Pick(save));
        assert_eq!(keys, before);
        assert_eq!(state.taken, Some((Action::REDO, save, Action::SAVE)));
        assert_eq!(
            state.changed(&keys, Action::REDO, Some(save)),
            &[first, save]
        );
    }

    #[test]
    fn picking_another_actions_shortcut_leaves_both_intact_until_confirmed() {
        let mut keys = Keymap::default();
        let mut state = Rebinding::default();
        let before = keys.clone();
        let save = keys.chords_for(Action::SAVE)[0];
        state.request(&mut keys, Action::UNDO, BindingChange::Pick(save));
        assert_eq!(state.taken, Some((Action::UNDO, save, Action::SAVE)));
        assert_eq!(keys, before);
    }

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
