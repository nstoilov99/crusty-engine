//! Editor Preferences ▸ Keyboard Shortcuts. All rows come from `Keymap::rows`, so every
//! action is here without a list of them that somebody has to extend.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Vec2};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Button, CollapsingHeader, FormRow, KeyCaps, Label};

use super::keymap::{Action, ActionStatus, Chord, Context, Keymap, MouseProfile, Preset};
use super::settings_rows::{Rows, FIELD_W, GAP, LABEL_W};

/// What the page waits for.
#[derive(Default)]
pub(super) struct Rebinding {
    /// The action that gets the next key.
    pub waiting: Option<Action>,
    /// The key it got, which another action has. Nobody loses a key without a yes.
    taken: Option<(Action, Chord, Action)>,
}

/// Returns whether the user wants all shortcuts back, which has to be asked for.
pub(super) fn show(
    ui: &mut Ui,
    rows: &mut Rows,
    query: &str,
    keymap: &mut Keymap,
    state: &mut Rebinding,
) -> bool {
    let wants_reset = presets(ui, rows, keymap);
    let is_searching = rows.is_searching();
    if !is_searching && !rows.is_page_shown() {
        *state = Rebinding::default();
        return wants_reset;
    }
    let is_all = is_searching && rows.finds(&[]);
    let found = keymap.rows_matching(if is_all { "" } else { query });
    rows.found[super::prefs_pages::SHORTCUTS_PAGE] += found.len();
    // All fields of the window are in one line.
    let left = ui.cursor().x;
    // What works everywhere comes first.
    let contexts = [
        Context::Global,
        Context::GraphTab,
        Context::Canvas,
        Context::TextEntry,
    ];
    for context in contexts {
        let of_context = found.iter().filter(|row| row.action.context() == context);
        let actions: Vec<Action> = of_context.map(|row| row.action).collect();
        if actions.is_empty() {
            continue;
        }
        let mut list = |ui: &mut Ui| {
            for (at, action) in actions.iter().enumerate() {
                let group = action.group();
                if at == 0 || actions[at - 1].group() != group {
                    ui.add_space(GAP);
                    Label::new(group).show(ui);
                    ui.add_space(GAP);
                }
                let label_w = LABEL_W - (ui.cursor().x - left);
                shortcut(ui, label_w, keymap, *action, state);
            }
        };
        if is_searching {
            rows.title(ui, context.label());
            list(ui);
        } else {
            ui.add_space(GAP);
            let header = CollapsingHeader::new(context.label());
            let header = header.id(Id::new("shortcuts of").with(context.label()));
            header.default_open(true).show(ui, list);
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
    let words = [
        "Mouse style",
        "Crusty adds to a selection with Shift and a click, Unreal Engine with Ctrl",
    ];
    let default = Keymap::from_preset(keymap.preset).mouse_profile;
    let label = MouseProfile::label;
    let profile = &mut keymap.mouse_profile;
    rows.choice(ui, words, profile, default, &MouseProfile::ALL, label);
    let words = [
        "Your own shortcuts",
        "Takes back all that you changed on this page",
    ];
    let is_own = keymap.is_customized();
    let mut wants_reset = false;
    rows.row(ui, words, false, String::new, |ui| {
        let reset = Button::new("Reset shortcuts\u{2026}").enabled(is_own);
        wants_reset = reset.show(ui).clicked;
    });
    rows.changed[super::prefs_pages::SHORTCUTS_PAGE] |= is_own;
    if rows.is_page_shown() {
        let hint = "Click a shortcut to change it.";
        rows.note(ui, hint, false);
    }
    wants_reset
}

fn shortcut(ui: &mut Ui, label_w: f32, keymap: &mut Keymap, action: Action, state: &mut Rebinding) {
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
        .label_width(label_w)
        .max_field(FIELD_W)
        .reset((chords != default).then(|| words(default)))
        .show(ui, |ui| {
            slot(ui, action, &chords, state.waiting == Some(action))
        });
    ui.add_space(GAP);
    if row.inner {
        *state = Rebinding {
            waiting: Some(action),
            taken: None,
        };
    }
    if row.reset {
        keymap.reset(action);
    }
    let Some((_, chord, other)) = state.taken.filter(|(of, ..)| *of == action) else {
        return;
    };
    let warning = super::theme::Palette::invariant_status().warning;
    let question = format!(
        "{} already does \u{201c}{}\u{201d}",
        chord.label(),
        other.name()
    );
    ui.horizontal(|ui| {
        ui.add_space(label_w);
        ui.row(ui.style().metrics.control_height, |ui| {
            Label::new(question).color(warning).wrap(false).show(ui);
            ui.add_space(8.0);
            ui.name_next("Rebind anyway");
            let tip = format!("{} has no {} any more", other.name(), chord.label());
            if Button::new("Use it here").tooltip(tip).show(ui).clicked {
                let mut left = keymap.chords_for(other).to_vec();
                left.retain(|it| *it != chord);
                keymap.set_chords(other, left);
                keymap.set_chords(action, vec![chord]);
                state.taken = None;
            }
            ui.add_space(6.0);
            if ui.button("Cancel").clicked {
                state.taken = None;
            }
        });
    });
    ui.add_space(GAP);
}

/// The keys of an action, or what to do while it waits for new ones. Returns whether it was
/// clicked.
fn slot(ui: &mut Ui, action: Action, chords: &[Chord], waits: bool) -> bool {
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
    let fill = match resp.hovered && is_free {
        true => palette.hover,
        false => palette.input,
    };
    let border = match waits {
        true => palette.focus_ring,
        false => palette.stroke,
    };
    let round = style.rounding.widget;
    ui.painter().rect_filled(rect, round, fill);
    ui.painter()
        .rect_stroke(rect, round, style.metrics.border, border);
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
        // Menus show the first one.
        let caps = KeyCaps::new(label).dim(at > 0 || !is_free);
        let width = caps.width(ui);
        caps.paint(ui, Pos2::new(x, middle));
        x += width + 10.0;
    }
    let why = match action.status() {
        ActionStatus::Live => return resp.clicked,
        ActionStatus::Unimplemented => ("Not there yet", "Nothing happens with this key yet"),
        ActionStatus::Fixed => ("Always this", "It is a part of how the canvas works"),
    };
    let size = ui.painter().measure_text(why.0, style.fonts.body, None);
    say(ui, why.0, palette.text_secondary, rect.max.x - 8.0 - size.x);
    if resp.hovered {
        show_tooltip_for(ui, rect, why.1);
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
