//! What is wrong with the input actions of a project, so that they cannot be saved. That one
//! key does two things is only advice, and the rows say it.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;

use super::field_errors::FieldError;
use super::input_labels::{modifier_label, pretty_name, source_label, trigger_label};
use super::input_page::{BindingAt, InputPage, Named, Place, Selected};
use super::settings_crusty::ProjectPage;
use crate::engine::input::enhanced_action::InputActionSet;
use crate::engine::input::modifier::InputModifier;
use crate::engine::input::trigger::InputTrigger;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct InputError {
    pub place: Place,
    field: &'static str,
    pub why: String,
    /// The key that has it, as its row calls it. An action can have many.
    key: Option<String>,
}

/// Of the fields of a trigger, whatever it is.
pub(super) const TRIGGER: &str = "Trigger";
const NAME: &str = "Name";

pub(super) fn modifier_problem(modifier: &InputModifier) -> Option<&'static str> {
    match modifier {
        InputModifier::DeadZone { lower, upper, .. } => {
            (lower >= upper).then_some("Outer must exceed Inner.")
        }
        InputModifier::Clamp { min, max } => {
            let is_wrong = min.cmpgt(*max).any();
            is_wrong.then_some("The lower limit is above the upper one.")
        }
        _ => None,
    }
}

/// `own` is the action that has the trigger, and `is_there` says whether another one exists.
pub(super) fn trigger_problem(
    trigger: &InputTrigger,
    own: &str,
    is_there: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    let InputTrigger::ChordAction { action_name } = trigger else {
        return None;
    };
    match action_name.as_str() {
        "" => Some("Choose the action that has to happen, too."),
        name if name == own => Some("An action cannot wait for itself."),
        name if !is_there(name) => Some("This action is not there any more. Choose another one."),
        _ => None,
    }
}

/// Every trigger has to fire in the same frame. Tap and Released fire on
/// release, all other kinds need active input. Timing alone is not exclusive:
/// even a hold or pulse can fire on the first frame if its interval is short.
pub(super) fn trigger_conflict(
    before: &[InputTrigger],
    candidate: &InputTrigger,
    after: &[InputTrigger],
) -> Option<String> {
    use InputTrigger::{Released, Tap};
    let on_release = |trigger: &InputTrigger| matches!(trigger, Released | Tap { .. });
    let conflict = |a: &InputTrigger, b: &InputTrigger| {
        // evaluate_triggers stops at Idle. A tap after Released never sees the press.
        if matches!((a, b), (Released, Tap { .. })) {
            return Some("Tap must come before Released to see the press".to_owned());
        }
        (on_release(a) != on_release(b)).then(|| {
            format!(
                "{} and {} are never true at once",
                trigger_label(a),
                trigger_label(b)
            )
        })
    };
    before
        .iter()
        .find_map(|it| conflict(it, candidate))
        .or_else(|| after.iter().find_map(|it| conflict(candidate, it)))
}

/// In the order of the page.
pub(super) fn errors(set: &InputActionSet) -> Vec<InputError> {
    let mut all = Vec::new();
    let mut add = |place: Place, field: &'static str, why: Option<&str>| {
        let key = match &place {
            Place::Key(at, _) => set.contexts[at.context]
                .entries
                .iter()
                .find(|entry| entry.action_name == at.action)
                .and_then(|entry| entry.bindings.get(at.binding))
                .map(|binding| source_label(&binding.source)),
            _ => None,
        };
        let error = |why: &str| InputError {
            place,
            field,
            why: why.to_owned(),
            key,
        };
        all.extend(why.map(error));
    };
    let is_there = |name: &str| set.actions.contains_key(name);
    for (name, action) in &set.actions {
        let is_empty = name.trim().is_empty();
        let place = Place::Name(Selected::Action(name.clone()));
        add(place, NAME, is_empty.then_some("An action needs a name."));
        for (at, context) in set.contexts.iter().enumerate() {
            let entry = context.entries.iter().find(|it| it.action_name == *name);
            let bindings = entry.map_or(&[][..], |entry| &entry.bindings);
            for (binding, of) in bindings.iter().enumerate() {
                for (item, modifier) in of.modifiers.iter().enumerate() {
                    let key = BindingAt {
                        context: at,
                        action: name.clone(),
                        binding,
                    };
                    let why = modifier_problem(modifier);
                    add(Place::Key(key, item), modifier_label(modifier), why);
                }
            }
        }
        for (at, trigger) in action.triggers.iter().enumerate() {
            let conflict = trigger_conflict(&action.triggers[..at], trigger, &[]);
            let why = conflict
                .as_deref()
                .or_else(|| trigger_problem(trigger, name, is_there));
            add(Place::Trigger(name.clone(), at), TRIGGER, why);
        }
        for (at, modifier) in action.modifiers.iter().enumerate() {
            let why = modifier_problem(modifier);
            let place = Place::Modifier(name.clone(), at);
            add(place, modifier_label(modifier), why);
        }
    }
    for (at, context) in set.contexts.iter().enumerate() {
        let name = &context.name;
        let why = match name.trim() {
            "" => Some("A context needs a name."),
            _ if set.contexts[..at].iter().any(|it| it.name == *name) => {
                Some("Two contexts have this name, and the game finds only one of them.")
            }
            _ => None,
        };
        add(Place::Name(Selected::Context(name.clone())), NAME, why);
    }
    all
}

impl InputError {
    /// The action or the context that has it.
    pub fn owner(&self) -> Selected {
        match &self.place {
            Place::Name(it) => it.clone(),
            Place::Key(BindingAt { action, .. }, _)
            | Place::Modifier(action, _)
            | Place::Trigger(action, _) => Selected::Action(action.clone()),
        }
    }

    pub fn as_field(&self) -> FieldError {
        let (Selected::Action(owner) | Selected::Context(owner)) = self.owner();
        let owner = pretty_name(owner.trim());
        FieldError {
            page: ProjectPage::Input as usize,
            // Of the keys of an action the link says which one.
            thing: match &self.key {
                Some(key) => format!("{owner} \u{25b8} {key}"),
                None => owner,
            },
            field: self.field,
            why: self.why.clone(),
        }
    }
}

pub(super) fn advanced_id(action: &str) -> Id {
    Id::new("advanced input").with(action)
}

/// Of the bar above the triggers of an action, which keeps whether it is open.
pub(super) fn triggers_id(action: &str) -> Id {
    Id::new("triggers of an action").with(action)
}

/// The same for its modifiers.
pub(super) fn modifiers_id(action: &str) -> Id {
    Id::new("modifiers of an action").with(action)
}

impl InputPage {
    /// Shows the thing at this place among those that are wrong: a link of the footer leads
    /// there.
    pub(super) fn go_to_error(&mut self, ui: &mut Ui, nth: usize) {
        let Some(error) = errors(self.edited()).into_iter().nth(nth) else {
            return;
        };
        self.stop_listening();
        self.search.clear();
        self.selected = Some(error.owner());
        self.reveal = true;
        if let Place::Modifier(action, _) | Place::Trigger(action, _) = &error.place {
            open_bar(ui, advanced_id(action));
        }
        match &error.place {
            Place::Name(Selected::Action(name)) => self.ask_for_name(Named::Action(name.clone())),
            Place::Name(Selected::Context(name)) => {
                self.ask_for_name(Named::Context(name.clone()));
            }
            Place::Modifier(action, _) => open_bar(ui, modifiers_id(action)),
            Place::Trigger(action, _) => open_bar(ui, triggers_id(action)),
            Place::Key(..) => {}
        }
        self.goes_to = Some(error.place);
    }
}

/// What is in a bar that is folded cannot take the keyboard.
fn open_bar(ui: &mut Ui, id: Id) {
    ui.ctx_mut().memory.get_or_default(id).bool_state = true;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::input::action::{InputSource, KeyCode};
    use crate::engine::input::enhanced_action::{
        EnhancedBinding, InputActionDefinition, MappingContext, MappingContextEntry,
    };
    use crate::engine::input::modifier::DeadZoneKind;
    use crate::engine::input::value::InputValueType;

    fn dead_zone(lower: f32, upper: f32) -> InputModifier {
        InputModifier::DeadZone {
            lower,
            upper,
            kind: DeadZoneKind::Radial,
        }
    }

    fn with(action: &str) -> InputTrigger {
        InputTrigger::ChordAction {
            action_name: action.into(),
        }
    }

    fn links(set: &InputActionSet) -> Vec<String> {
        let fields = errors(set).into_iter().map(|it| it.as_field());
        fields.map(|it| it.link(&["", "", "", "Input"])).collect()
    }

    #[test]
    fn pressed_and_released_can_never_fire_together() {
        use crate::engine::input::pipeline::evaluate_triggers;
        use crate::engine::input::trigger::TriggerState;
        use crate::engine::input::value::InputValue;
        let mut jump = InputActionDefinition::new(InputValueType::Digital)
            .with_trigger(InputTrigger::Pressed)
            .with_trigger(InputTrigger::Released);
        for was_active in [false, true] {
            for active in [false, true] {
                assert_ne!(
                    evaluate_triggers(
                        &mut jump.triggers,
                        &InputValue::Digital(active),
                        was_active,
                        0.016,
                        &|_| false
                    ),
                    TriggerState::Triggered
                );
            }
        }
        let mut set = InputActionSet::new();
        set.add_action("jump", jump);
        assert_eq!(links(&set), ["Fix Input ▸ Jump ▸ Trigger"]);
        let error = errors(&set).remove(0);
        assert_eq!(error.place, Place::Trigger("jump".into(), 1));
        assert_eq!(error.why, "Pressed and Released are never true at once");
    }

    #[test]
    fn release_triggers_exclude_active_input_in_either_slot() {
        use InputTrigger::*;
        let tap = Tap {
            max_duration: 0.3,
            elapsed: 0.0,
            was_active: false,
        };
        let held = Held {
            duration: 0.1,
            elapsed: 0.0,
            fired: false,
        };
        let pulse = Pulse {
            interval: 0.1,
            trigger_limit: 0,
            elapsed: 0.0,
            pulse_count: 0,
        };
        for active in [Pressed, Down, held, pulse, with("fly")] {
            for release in [&Released, &tap] {
                let one = std::slice::from_ref(release);
                assert!(trigger_conflict(one, &active, &[]).is_some());
                assert!(trigger_conflict(&[], &active, one).is_some());
            }
            assert!(trigger_conflict(&[Down], &active, &[Pressed]).is_none());
        }
        assert!(trigger_conflict(&[Released], &tap, &[]).is_some());
        assert!(trigger_conflict(&[tap], &Released, &[]).is_none());
    }

    #[test]
    fn only_a_tap_before_released_sees_the_press() {
        use crate::engine::input::pipeline::evaluate_triggers;
        use crate::engine::input::trigger::TriggerState;
        use crate::engine::input::value::InputValue;
        let tap = InputTrigger::Tap {
            max_duration: 0.3,
            elapsed: 0.0,
            was_active: false,
        };
        let fires = |mut pair: [InputTrigger; 2]| {
            for active in [true, false] {
                let state = evaluate_triggers(
                    &mut pair,
                    &InputValue::Digital(active),
                    !active,
                    0.01,
                    &|_| false,
                );
                if state == TriggerState::Triggered {
                    return true;
                }
            }
            false
        };
        assert!(!fires([InputTrigger::Released, tap.clone()]));
        assert!(fires([tap, InputTrigger::Released]));
    }

    #[test]
    fn the_link_names_the_action_and_the_field() {
        let mut set = InputActionSet::new();
        let jump = InputActionDefinition::new(InputValueType::Digital);
        set.add_action("jump", jump.with_trigger(with("fly")));
        let mut key = EnhancedBinding::digital(InputSource::Key(KeyCode::Space));
        key.modifiers = vec![dead_zone(0.1, 0.9), dead_zone(0.9, 0.9)];
        let mut entry = MappingContextEntry::new("jump");
        entry.bindings.push(key);
        set.add_context(MappingContext::new("gameplay", 0).with_entry(entry));
        assert_eq!(
            links(&set),
            [
                "Fix Input \u{25b8} Jump \u{25b8} Space \u{25b8} Dead zone",
                "Fix Input \u{25b8} Jump \u{25b8} Trigger",
            ]
        );
        let place = errors(&set).remove(0).place;
        assert!(matches!(place, Place::Key(_, 1)), "{place:?}");
    }

    #[test]
    fn a_trigger_waits_for_another_action_that_is_there() {
        let problem = |of: &str| trigger_problem(&with(of), "jump", |name| name == "fly");
        assert_eq!(problem("fly"), None);
        for wrong in ["", "jump", "gone"] {
            assert!(problem(wrong).is_some(), "{wrong}");
        }
        assert_eq!(
            trigger_problem(&InputTrigger::Down, "jump", |_| false),
            None
        );
    }

    #[test]
    fn a_limit_ends_above_its_beginning() {
        let limit = |min, max| InputModifier::Clamp {
            min: glam::Vec3::splat(min),
            max: glam::Vec3::splat(max),
        };
        assert_eq!(modifier_problem(&limit(0.0, 0.0)), None);
        assert!(modifier_problem(&limit(0.5, 0.0)).is_some());
    }

    #[test]
    fn a_context_has_a_name_of_its_own() {
        let mut set = InputActionSet::new();
        for name in ["menu", " ", "menu"] {
            set.contexts.push(MappingContext::new(name, 0));
        }
        let links = links(&set);
        assert_eq!(links[0], "Fix Input \u{25b8} Name");
        assert_eq!(links[1], "Fix Input \u{25b8} Menu \u{25b8} Name");
        assert_eq!(links.len(), 2);
    }
}
