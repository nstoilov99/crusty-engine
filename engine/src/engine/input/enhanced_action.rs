//! Enhanced action and mapping context definitions.
//!
//! They have modifier chains for each binding and each action, and trigger
//! state machines for each action.

use std::collections::{BTreeMap, HashSet};

use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use super::action::InputSource;
use super::modifier::InputModifier;
use super::trigger::InputTrigger;
use super::value::InputValueType;

/// An enhanced input action definition. Its name is its key in
/// [`InputActionSet::actions`].
///
/// Actions define what value type they produce, and carry optional
/// per-action modifiers and triggers applied after all bindings merge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputActionDefinition {
    pub value_type: InputValueType,
    /// Modifiers applied to the merged action value (after per-binding modifiers).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<InputModifier>,
    /// Triggers evaluated on the final value. If empty, an implicit `Down` trigger is used.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<InputTrigger>,
    /// Whether this action consumes its input sources (prevents lower-priority contexts).
    #[serde(default = "default_true")]
    pub consumes_input: bool,
}

fn default_true() -> bool {
    true
}

impl InputActionDefinition {
    pub fn new(value_type: InputValueType) -> Self {
        Self {
            value_type,
            modifiers: Vec::new(),
            triggers: Vec::new(),
            consumes_input: true,
        }
    }

    pub fn with_modifier(mut self, modifier: InputModifier) -> Self {
        self.modifiers.push(modifier);
        self
    }

    pub fn with_trigger(mut self, trigger: InputTrigger) -> Self {
        self.triggers.push(trigger);
        self
    }

    pub fn with_consumes(mut self, consumes: bool) -> Self {
        self.consumes_input = consumes;
        self
    }
}

/// A single binding within a mapping context entry.
///
/// Each binding maps one input source to contribute to an action's value,
/// with optional per-binding modifiers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnhancedBinding {
    pub source: InputSource,
    /// Per-binding modifiers applied before merging into the action value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<InputModifier>,
    /// For digital-to-axis promotion: the axis contribution when the source is active.
    /// (x, y) — only relevant components are used based on the action's value_type.
    #[serde(default)]
    pub axis_contribution: (f32, f32),
}

impl EnhancedBinding {
    /// Create a digital binding (no axis contribution).
    pub fn digital(source: InputSource) -> Self {
        Self {
            source,
            modifiers: Vec::new(),
            axis_contribution: (0.0, 0.0),
        }
    }

    /// Create a 1D axis binding.
    pub fn axis_1d(source: InputSource, value: f32) -> Self {
        Self {
            source,
            modifiers: Vec::new(),
            axis_contribution: (value, 0.0),
        }
    }

    /// Create a 2D axis binding.
    pub fn axis_2d(source: InputSource, x: f32, y: f32) -> Self {
        Self {
            source,
            modifiers: Vec::new(),
            axis_contribution: (x, y),
        }
    }

    pub fn with_modifier(mut self, modifier: InputModifier) -> Self {
        self.modifiers.push(modifier);
        self
    }
}

/// An entry in a mapping context: links an action name to its bindings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappingContextEntry {
    pub action_name: String,
    pub bindings: Vec<EnhancedBinding>,
}

impl MappingContextEntry {
    pub fn new(action_name: impl Into<String>) -> Self {
        Self {
            action_name: action_name.into(),
            bindings: Vec::new(),
        }
    }

    pub fn with_binding(mut self, binding: EnhancedBinding) -> Self {
        self.bindings.push(binding);
        self
    }
}

/// A mapping context groups action bindings with a priority level.
///
/// Higher priority contexts are processed first and can consume input,
/// preventing lower-priority contexts from seeing those sources.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappingContext {
    pub name: String,
    /// Higher priority = processed first. Default 0.
    #[serde(default)]
    pub priority: i32,
    /// One for each action.
    #[serde(deserialize_with = "entries")]
    pub entries: Vec<MappingContextEntry>,
}

impl MappingContext {
    pub fn new(name: impl Into<String>, priority: i32) -> Self {
        Self {
            name: name.into(),
            priority,
            entries: Vec::new(),
        }
    }

    pub fn with_entry(mut self, entry: MappingContextEntry) -> Self {
        self.entries.push(entry);
        self
    }
}

/// Old names of actions and contexts, each with the name that it has now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Renamed {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub actions: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub contexts: BTreeMap<String, String>,
}

impl Renamed {
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty() && self.contexts.is_empty()
    }
}

/// The complete input action configuration.
///
/// Contains all action definitions and all available mapping contexts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputActionSet {
    /// By name, and in its order: the file is the same after each save.
    #[serde(deserialize_with = "actions")]
    pub actions: BTreeMap<String, InputActionDefinition>,
    #[serde(deserialize_with = "contexts")]
    pub contexts: Vec<MappingContext>,
    /// For the editor: a scene that still has an old name can be brought up to date.
    #[serde(default, skip_serializing_if = "Renamed::is_empty")]
    pub renamed: Renamed,
}

// The next save would drop what is there twice, and what is misspelled.

fn actions<'de, D: Deserializer<'de>>(
    file: D,
) -> Result<BTreeMap<String, InputActionDefinition>, D::Error> {
    struct Actions;
    impl<'de> Visitor<'de> for Actions {
        type Value = BTreeMap<String, InputActionDefinition>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("actions by name")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut actions = BTreeMap::new();
            while let Some(name) = map.next_key::<String>()? {
                if actions.contains_key(&name) {
                    return Err(twice(&name));
                }
                actions.insert(name, map.next_value()?);
            }
            Ok(actions)
        }
    }
    file.deserialize_map(Actions)
}

fn contexts<'de, D: Deserializer<'de>>(file: D) -> Result<Vec<MappingContext>, D::Error> {
    let contexts = Vec::<MappingContext>::deserialize(file)?;
    each_once(contexts.iter().map(|context| &context.name))?;
    Ok(contexts)
}

fn entries<'de, D: Deserializer<'de>>(file: D) -> Result<Vec<MappingContextEntry>, D::Error> {
    let entries = Vec::<MappingContextEntry>::deserialize(file)?;
    each_once(entries.iter().map(|entry| &entry.action_name))?;
    Ok(entries)
}

fn each_once<'a, E: Error>(names: impl Iterator<Item = &'a String>) -> Result<(), E> {
    let mut seen = HashSet::new();
    for name in names {
        if !seen.insert(name) {
            return Err(twice(name));
        }
    }
    Ok(())
}

fn twice<E: Error>(name: &str) -> E {
    E::custom(format!("'{name}' is there twice"))
}

impl InputActionSet {
    pub fn new() -> Self {
        Self {
            actions: BTreeMap::new(),
            contexts: Vec::new(),
            renamed: Renamed::default(),
        }
    }

    pub fn add_action(&mut self, name: impl Into<String>, action: InputActionDefinition) {
        self.actions.insert(name.into(), action);
    }

    /// Whether there is an action of this name, or something is bound to one that is not
    /// there.
    pub fn names_action(&self, name: &str) -> bool {
        let mut entries = self.contexts.iter().flat_map(|c| &c.entries);
        self.actions.contains_key(name) || entries.any(|e| e.action_name == name)
    }

    /// Also wherever the set names it.
    pub fn rename_action(&mut self, old: &str, new: &str) {
        let Some(action) = self.actions.remove(old) else {
            return;
        };
        self.add_action(new, action);
        let entries = self.contexts.iter_mut().flat_map(|c| &mut c.entries);
        let bound = entries.map(|entry| &mut entry.action_name);
        let triggers = self.actions.values_mut().flat_map(|a| &mut a.triggers);
        let chords = triggers.filter_map(|trigger| match trigger {
            InputTrigger::ChordAction { action_name } => Some(action_name),
            _ => None,
        });
        for name in bound.chain(chords).filter(|name| *name == old) {
            *name = new.to_string();
        }
    }

    /// Also what is bound to it, and the chords with it.
    pub fn remove_action(&mut self, name: &str) {
        self.actions.remove(name);
        for context in &mut self.contexts {
            context.entries.retain(|entry| entry.action_name != name);
        }
        for action in self.actions.values_mut() {
            action.triggers.retain(|trigger| {
                !matches!(trigger, InputTrigger::ChordAction { action_name } if action_name == name)
            });
        }
    }

    pub fn add_context(&mut self, context: MappingContext) {
        self.contexts.push(context);
    }

    pub fn context(&self, name: &str) -> Option<&MappingContext> {
        self.contexts.iter().find(|c| c.name == name)
    }

    pub fn context_mut(&mut self, name: &str) -> Option<&mut MappingContext> {
        self.contexts.iter_mut().find(|c| c.name == name)
    }
}

impl Default for InputActionSet {
    fn default() -> Self {
        Self::new()
    }
}
