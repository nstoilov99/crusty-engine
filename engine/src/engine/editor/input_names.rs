//! The contexts and the actions of the project's input settings as a list, for what has the
//! name of one: a field of a component, or the event of a graph. What is stored is the name
//! alone, as a text: one that is not there any more stays, and the field says so.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::Rect;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Popup, MIXED};
use schema::Name;

use super::asset_field_crusty::action_row;
use super::input_labels::{pretty_name, value_type_label, VALUE_TYPES};
use super::input_page::{InputLink, Selected};
use super::pick_list::{Pick, PickField, PickList, Picked, Picture};
use crate::engine::input::enhanced_action::InputActionSet;
use crate::engine::input::value::InputValueType;

const NONE: &str = "None";

/// What a text is the name of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum InputName {
    Context,
    /// With the kind of value that its reader asks it for, if that is known.
    Action(Option<InputValueType>),
}

impl InputName {
    /// By the marks of a field: `flags("input_context")`, `flags("input_action")` or, with
    /// what it is asked for, `flags("input_action", "Axis2D")`.
    pub fn of(flags: &[Name]) -> Option<Self> {
        let has = |mark: &str| flags.iter().any(|flag| flag == mark);
        if has("input_context") {
            return Some(Self::Context);
        }
        let mut types = VALUE_TYPES.iter().copied();
        has("input_action").then(|| Self::Action(types.find(|ty| has(&format!("{ty:?}")))))
    }

    fn is_in(self, input: &InputActionSet, name: &str) -> bool {
        match self {
            Self::Context => input.contexts.iter().any(|it| it.name == name),
            Self::Action(_) => input.actions.contains_key(name),
        }
    }

    /// `name` as its field shows it, and whether it is missing.
    pub fn shown(self, input: &InputActionSet, name: &str) -> (String, bool) {
        match name {
            "" => (NONE.to_string(), false),
            name if !self.is_in(input, name) => (name.to_string(), true),
            name => (pretty_name(name), false),
        }
    }

    /// All there are. The actions that fit are first.
    fn picks(self, input: &InputActionSet) -> Vec<Pick<String>> {
        let pick = |name: &String, other: Option<InputValueType>| Pick {
            key: name.clone(),
            name: pretty_name(name),
            note: other.map(|ty| value_type_label(ty).to_string()),
            picture: Picture::Icon(None),
            widget: name.clone(),
            words: name.clone(),
            group: other.map_or("", |_| "Other kinds of value").to_string(),
            blocked: None,
        };
        let wanted = match self {
            Self::Context => {
                let contexts = input.contexts.iter();
                return contexts.map(|it| pick(&it.name, None)).collect();
            }
            Self::Action(wanted) => wanted,
        };
        let actions = input.actions.iter().map(|(name, action)| {
            let ty = action.value_type;
            pick(name, wanted.is_some_and(|it| it != ty).then_some(ty))
        });
        let (mut fit, others): (Vec<_>, Vec<_>) = actions.partition(|it| it.note.is_none());
        fit.extend(others);
        fit
    }
}

/// The field that shows the name, and opens the list.
pub(super) struct InputNameField<'a> {
    pub id: Id,
    pub rect: Rect,
    pub what: InputName,
    /// Those that are saved: the game knows no others.
    pub input: &'a InputActionSet,
    pub current: &'a str,
    /// It stands for several that are not the same.
    pub mixed: bool,
}

/// What the user did in it.
#[derive(Debug, PartialEq)]
pub(super) enum InputPick {
    /// This name, which is empty for none.
    Name(String),
    /// To the Input page of Project Settings.
    OpenSettings(InputLink),
}

impl InputNameField<'_> {
    pub fn show(self, ui: &mut Ui) -> Option<InputPick> {
        self.field(ui);
        self.list(ui)
    }

    /// The closed field alone, in the style of where it stands: a node of a graph has another
    /// size with each zoom. What it opens is for [`list`](Self::list).
    pub fn field(&self, ui: &mut Ui) {
        let (id, rect, current) = (self.id, self.rect, self.current);
        let style = ui.style();
        let (shown, is_missing) = match self.mixed {
            true => (MIXED.to_string(), false),
            false => self.what.shown(self.input, current),
        };
        let color = match self.mixed || current.is_empty() {
            true => style.palette.text_secondary,
            false => style.palette.text,
        };
        let field = PickField {
            id,
            rect,
            name: "name",
            script_value: if self.mixed { MIXED } else { current },
            shown: &shown,
            color,
            picture: None,
            note: None,
            waits: false,
            behind: 0.0,
        };
        field.show(ui);
        if is_missing {
            crusty_gui::widgets::warning_sign(ui, rect);
        }
    }

    /// Its list while that is open, and else the tooltip of a name that is missing.
    pub fn list(self, ui: &mut Ui) -> Option<InputPick> {
        let (id, rect, current) = (self.id, self.rect, self.current);
        if !self.mixed && self.what.shown(self.input, current).1 {
            let kind = match self.what {
                InputName::Context => "context",
                InputName::Action(_) => "action",
            };
            let text = format!("The input settings have no {kind} \"{current}\"");
            ui.name_next("missing");
            ui.record(id.with("missing"), WidgetKind::Label, &text, rect);
            if !Popup::is_open(ui, id) {
                let tip = format!("{text}\nPick another one, or add it there.");
                show_tooltip_for(ui, rect, &tip);
            }
        }
        if !Popup::is_open(ui, id) {
            return None;
        }

        let (hint, empty) = match self.what {
            InputName::Context => ("Search contexts", "No contexts yet"),
            InputName::Action(_) => ("Search actions", "No actions yet"),
        };
        let list = PickList {
            id,
            anchor: rect,
            nothing: Some(NONE),
            hint,
            empty,
            mixed: self.mixed,
            rows: 10,
        };
        let picks = self.what.picks(self.input);
        let key = Some(current.to_string()).filter(|it| !it.is_empty() && !self.mixed);
        let mut opens = false;
        let picked = list.show(ui, &picks, key.as_ref(), |ui, _| {
            ui.separator();
            opens = action_row(ui, id.with("settings"), "Open Input Settings\u{2026}", None);
        });
        if opens {
            Popup::close(ui, id);
            let target = key.map(|name| match self.what {
                InputName::Action(_) => Selected::Action(name),
                InputName::Context => Selected::Context(name),
            });
            return Some(InputPick::OpenSettings(InputLink(target)));
        }
        Some(InputPick::Name(match picked? {
            Picked::This(name) => name,
            Picked::Nothing => String::new(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::input::enhanced_action::{InputActionDefinition, MappingContext};

    fn flags(of: &[&'static str]) -> Vec<Name> {
        of.iter().map(|flag| Name::Borrowed(*flag)).collect()
    }

    #[test]
    fn the_marks_of_a_field_say_what_its_text_names() {
        let of = |marks: &[&'static str]| InputName::of(&flags(marks));
        let axes = InputName::Action(Some(InputValueType::Axis2D));
        assert_eq!(of(&["input_context"]), Some(InputName::Context));
        assert_eq!(of(&["input_action"]), Some(InputName::Action(None)));
        assert_eq!(of(&["input_action", "Axis2D"]), Some(axes));
        assert_eq!(of(&["hidden"]), None);
    }

    #[test]
    fn the_actions_that_fit_are_first() {
        let mut input = InputActionSet::new();
        input.contexts.push(MappingContext::new("in_menu", 0));
        for (name, ty) in [
            ("jump", InputValueType::Digital),
            ("look_around", InputValueType::Axis2D),
            ("zoom", InputValueType::Axis1D),
        ] {
            input.add_action(name, InputActionDefinition::new(ty));
        }
        let names = |what: InputName| {
            let picks = what.picks(&input).into_iter();
            let picks = picks.map(|it| (it.name, it.note.unwrap_or_default()));
            picks.collect::<Vec<_>>()
        };
        let text = |name: &str, note: &str| (name.to_string(), note.to_string());
        assert_eq!(
            names(InputName::Action(Some(InputValueType::Axis2D))),
            [
                text("Look around", ""),
                text("Jump", "On or off"),
                text("Zoom", "1 axis")
            ]
        );
        assert_eq!(names(InputName::Action(None)).len(), 3);
        assert_eq!(names(InputName::Context), [text("In menu", "")]);
    }
}
