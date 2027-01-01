//! The state of Project Settings ▸ Input, which `input_editors_crusty` draws.

pub(super) mod scene;
use crate::engine::input::action::{InputSource, KeyCode};
use crate::engine::input::enhanced_action::{
    EnhancedBinding, InputActionDefinition, InputActionSet, MappingContext, MappingContextEntry,
};
use crate::engine::input::input_file::{self, INPUT_FILE_SHOWN};
use crate::engine::input::value::InputValueType;
pub use scene::InputRename;

use super::input_labels::{first_way, pretty_name, ways};

pub(super) const CHANGED_OUTSIDE: &str = "Another program changed the file.";

/// The project's input actions and mapping contexts. Like the rest of Project
/// Settings, they are used once they are saved.
pub struct InputPage {
    edited: InputActionSet,
    saved: InputActionSet,
    /// Why the file cannot be read, if it is there. Saving would replace what only has
    /// to be repaired.
    broken: Option<String>,
    /// Another program changed the file while the page had edits.
    changed_outside: bool,
    /// What the right side of the page shows.
    pub(super) selected: Option<Selected>,
    /// Reveal a link once, then leave both scroll positions to the user.
    pub(super) reveal: bool,
    pub(super) search: String,
    pub(super) unbound_only: bool,
    pub(super) users: Option<scene::InputUsers>,
    /// Repairs of saved settings are immediate. Other changes wait for a successful save.
    pub(super) rename: Option<InputRename>,
    pub(super) renames: Vec<scene::Rename>,
    saved_renames: Vec<scene::Rename>,
    saved_remaining: Vec<RemainingUse>,
    targets: scene::Targets,
    ready: std::collections::VecDeque<InputRename>,
    pub(super) repaired: Option<(String, super::commands::State, String)>,
    pub(super) remaining: Vec<RemainingUse>,
    pub(super) open_file: Option<String>,
    refresh_uses: bool,
    pub(super) naming: Option<Naming>,
    pub(super) deleting: Option<Selected>,
    pub(super) renamed_to: Option<String>,
    pub(super) undo_rename: bool,
    pub(super) listening: Option<Listening>,
    /// A new binding whose key is picked from the list.
    pub(super) picking: Option<BindingAt>,
    /// A new binding of an action with more than one axis: which way it goes is asked for.
    pub(super) asks_way: Option<BindingAt>,
    /// What the footer has a link to: it comes into view and gets the keyboard.
    pub(super) goes_to: Option<Place>,
    /// Held since a binding took it.
    heard_key: Option<KeyCode>,
}

/// A scene or prefab that still refers to the previous name.
#[derive(Clone, PartialEq)]
pub(super) struct RemainingUse {
    pub from: Selected,
    pub to: Selected,
    pub path: String,
}

/// The dialog that asks for a name.
pub(super) struct Naming {
    pub what: Named,
    pub name: String,
    pub just_opened: bool,
}

impl Naming {
    pub fn unchanged(&self) -> bool {
        matches!(&self.what, Named::Action(old) | Named::Context(old) if *old == self.saved_as())
    }

    /// Opening a rename and accepting the display name must preserve the exact existing key.
    pub fn saved_as(&self) -> String {
        let text = self.name.trim();
        match &self.what {
            Named::Action(old) | Named::Context(old) if pretty_name(old) == text => old.clone(),
            Named::Action(_) | Named::Context(_) => text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("_")
                .to_lowercase(),
            _ => text.to_string(),
        }
    }
}

/// What gets the name.
#[derive(Clone, PartialEq, Hash)]
pub(super) enum Named {
    NewAction,
    Action(String),
    NewContext,
    Context(String),
}

/// A link from a field. Empty or mixed values lead to the list.
#[derive(Clone, Debug, PartialEq)]
pub struct InputLink(pub(super) Option<Selected>);

/// An action or a context, by its name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Selected {
    Action(String),
    Context(String),
}

/// A binding of an action in a context. One after the last is a new one.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct BindingAt {
    pub context: usize,
    pub action: String,
    pub binding: usize,
}

/// Where something is wrong. The numbers are places in the lists of modifiers and triggers.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Place {
    Name(Selected),
    Key(BindingAt, usize),
    Modifier(String, usize),
    Trigger(String, usize),
}

/// A binding that waits for its input.
pub(super) struct Listening {
    pub binding: BindingAt,
    pub heard: Option<InputSource>,
    /// Of the gamepad, held since it began: what is pressed is something else.
    held: Option<Vec<InputSource>>,
}

impl InputPage {
    /// `file` is what was read of the project's file.
    pub fn new(file: Result<InputActionSet, String>) -> Self {
        let mut page = Self {
            edited: InputActionSet::new(),
            saved: InputActionSet::new(),
            broken: None,
            changed_outside: false,
            selected: None,
            reveal: false,
            search: String::new(),
            unbound_only: false,
            users: None,
            rename: None,
            renames: Vec::new(),
            saved_renames: Vec::new(),
            saved_remaining: Vec::new(),
            targets: Default::default(),
            ready: Default::default(),
            repaired: None,
            remaining: Vec::new(),
            open_file: None,
            refresh_uses: false,
            naming: None,
            deleting: None,
            renamed_to: None,
            undo_rename: false,
            listening: None,
            picking: None,
            asks_way: None,
            goes_to: None,
            heard_key: None,
        };
        page.file_changed(file);
        page
    }

    /// Takes over what the file says now. Edits that are not saved stay.
    pub(crate) fn file_changed(&mut self, file: Result<InputActionSet, String>) {
        match file {
            Ok(set) => {
                self.broken = None;
                if set == self.saved {
                    return;
                }
                self.changed_outside = self.dirty();
                self.saved = set;
                if !self.changed_outside {
                    self.revert();
                }
            }
            Err(why) => {
                self.broken = Some(why);
                self.stop_asking();
            }
        }
    }

    /// What is asked for has its place in rows that are not there any more.
    fn stop_asking(&mut self) {
        self.naming = None;
        self.deleting = None;
        self.listening = None;
        self.picking = None;
        self.asks_way = None;
        self.goes_to = None;
    }

    pub fn dirty(&self) -> bool {
        self.edited != self.saved
    }

    pub(crate) fn broken(&self) -> Option<&str> {
        self.broken.as_deref()
    }

    /// Whether a save would undo what another program wrote.
    pub(crate) fn changed_outside(&self) -> bool {
        self.changed_outside && self.dirty()
    }

    /// The next save may.
    pub(super) fn keep_edits(&mut self) {
        self.changed_outside = false;
    }

    pub(crate) fn edited(&self) -> &InputActionSet {
        &self.edited
    }

    /// The set the rows edit.
    pub(crate) fn edited_mut(&mut self) -> &mut InputActionSet {
        &mut self.edited
    }

    pub(super) fn follow(&mut self, link: InputLink) {
        self.stop_asking();
        self.search.clear();
        self.unbound_only = false;
        self.selected = link.0;
        self.reveal = true;
    }

    pub(super) fn select(&mut self, action: &str) {
        self.follow(InputLink(Some(Selected::Action(action.into()))));
    }

    /// Keep a missing destination visible instead of editing a different action.
    pub(super) fn shown(&self) -> Option<Selected> {
        self.selected.clone().or_else(|| {
            self.edited
                .actions
                .keys()
                .next()
                .cloned()
                .map(Selected::Action)
        })
    }

    pub(super) fn contains(&self, row: &Selected) -> bool {
        match row {
            Selected::Action(name) => self.edited.actions.contains_key(name),
            Selected::Context(name) => self.edited.context(name).is_some(),
        }
    }

    /// Follow the selected action or context through undo, redo and revert.
    pub(super) fn restore(
        &mut self,
        input: InputActionSet,
        renames: Vec<scene::Rename>,
        remaining: Vec<RemainingUse>,
    ) {
        let same = scene::common(&self.renames, &renames);
        let back = self.renames[same..].iter().rev().map(|r| (&r.to, &r.from));
        let next = renames[same..].iter().map(|r| (&r.from, &r.to));
        for (from, to) in back.chain(next) {
            if self.selected.as_ref() == Some(from) {
                self.selected = Some(to.clone());
                self.reveal = true;
            }
        }
        self.edited = input;
        self.renames = renames;
        self.remaining = remaining;
    }

    pub(crate) fn revert(&mut self) {
        self.restore(
            self.saved.clone(),
            self.saved_renames.clone(),
            self.saved_remaining.clone(),
        );
        self.changed_outside = false;
        self.stop_asking();
    }

    pub(crate) fn save(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.may_replace(input_file::load_or_new())?;
        if self.dirty() {
            if self.renames == self.saved_renames {
                input_file::save(&self.edited)?;
            } else {
                self.write_input(&crate::engine::assets::asset_source::AssetFiles::game())?;
                self.saved_renames.clone_from(&self.renames);
            }
            self.saved_remaining.clone_from(&self.remaining);
            self.saved = self.edited.clone();
        }
        Ok(())
    }

    /// `file` is what it says at this moment: that it changed may not be known yet.
    fn may_replace(&mut self, file: Result<InputActionSet, String>) -> Result<(), String> {
        self.file_changed(file);
        if let Some(why) = &self.broken {
            return Err(format!("repair the file first: {why}"));
        }
        if self.changed_outside() {
            return Err(format!(
                "{INPUT_FILE_SHOWN}: {CHANGED_OUTSIDE} Choose which one to keep in Project \
                 Settings ▸ Input."
            ));
        }
        Ok(())
    }

    /// What the file says.
    pub(crate) fn saved(&self) -> &InputActionSet {
        &self.saved
    }

    pub(super) fn ask_for_name(&mut self, what: Named) {
        let name = match &what {
            Named::NewAction | Named::NewContext => String::new(),
            Named::Action(name) | Named::Context(name) => pretty_name(name),
        };
        self.users = None;
        self.naming = Some(Naming {
            what,
            name,
            just_opened: true,
        });
    }

    pub(super) fn renaming(&self) -> bool {
        self.naming
            .as_ref()
            .is_some_and(|it| matches!(it.what, Named::Action(_) | Named::Context(_)))
    }

    /// Check the entire change, including the renamed bindings and chord references.
    pub(super) fn missing_after_rename(&self, before: &InputActionSet) -> Option<String> {
        let Some(Selected::Action(old)) = &self.selected else {
            return None;
        };
        if self.edited.actions.contains_key(old) || !before.actions.contains_key(old) {
            return None;
        }
        let new = self
            .edited
            .actions
            .keys()
            .find(|name| !before.actions.contains_key(*name))?;
        let mut renamed = before.clone();
        renamed.rename_action(old, new);
        (renamed == self.edited).then(|| new.clone())
    }

    /// Whether another one of its kind has the name.
    pub(super) fn is_taken(&self, naming: &Naming) -> bool {
        let stored = naming.saved_as();
        let name = stored.as_str();
        match &naming.what {
            Named::Action(old) | Named::Context(old) if old == name => false,
            Named::NewAction => self.edited.actions.contains_key(name),
            Named::Action(_) => self.edited.names_action(name),
            Named::NewContext | Named::Context(_) => self.edited.context(name).is_some(),
        }
    }

    pub(super) fn free_name(&self, naming: &Naming) -> String {
        let base = naming.saved_as();
        let mut next = Naming {
            name: base.clone(),
            what: naming.what.clone(),
            just_opened: false,
        };
        let mut number = 1;
        while self.is_taken(&next) {
            next.name = format!("{base}_{number}");
            number += 1;
        }
        next.name
    }

    pub(super) fn rename_input(&mut self, from: Selected, naming: Naming) {
        let to = naming.saved_as();
        let target = match from {
            Selected::Action(_) => Selected::Action(to.clone()),
            Selected::Context(_) => Selected::Context(to.clone()),
        };
        if from != target {
            if let Some(users) = &self.users {
                // After a revert or undo, the same source name can be renamed again.
                // The new scan supersedes any previous list of its closed files.
                self.remaining.retain(|usage| usage.from != from);
                for usage in &mut self.remaining {
                    if usage.to == from {
                        usage.to = target.clone();
                    }
                }
                for path in &users.other {
                    if users.rename && !crate::engine::scene::is_prefab(path) {
                        continue;
                    }
                    self.remaining.push(RemainingUse {
                        from: from.clone(),
                        to: target.clone(),
                        path: path.clone(),
                    });
                }
                if users.rename {
                    // A second rename can have no direct uses yet.
                    let follows = self.renames.iter().rev().find(|r| r.to == from);
                    let paths: Vec<_> = users
                        .paths
                        .iter()
                        .chain(&users.other)
                        .filter(|path| !crate::engine::scene::is_prefab(path))
                        .chain(follows.into_iter().flat_map(|r| &r.paths))
                        .cloned()
                        .collect();
                    if !paths.is_empty() || !users.open.is_empty() || follows.is_some() {
                        self.renames.push(scene::Rename {
                            from,
                            to: target,
                            paths,
                        });
                    }
                }
            }
        }
        self.give_name(naming);
    }

    pub(super) fn give_name(&mut self, naming: Naming) {
        let name = naming.saved_as();
        self.selected = Some(match naming.what {
            Named::NewAction | Named::Action(_) => Selected::Action(name.clone()),
            Named::NewContext | Named::Context(_) => Selected::Context(name.clone()),
        });
        self.search.clear();
        self.reveal = true;
        let set = &mut self.edited;
        match naming.what {
            Named::NewAction => {
                set.add_action(name, InputActionDefinition::new(InputValueType::Digital));
            }
            Named::NewContext => set.add_context(MappingContext::new(name, 0)),
            Named::Context(old) => {
                if let Some(context) = set.context_mut(&old) {
                    context.name = name;
                }
            }
            Named::Action(old) => set.rename_action(&old, &name),
        }
    }

    /// This binding waits for its input.
    pub(super) fn listen(&mut self, binding: BindingAt) {
        self.listening = Some(Listening {
            binding,
            heard: None,
            held: None,
        });
    }

    pub(super) fn stop_listening(&mut self) {
        self.listening = None;
    }

    /// The binding that waits gets what it has heard. Returns whether it has.
    pub(super) fn bind_heard(&mut self) -> bool {
        let Some(listening) = &mut self.listening else {
            return false;
        };
        let Some(source) = listening.heard.take() else {
            return false;
        };
        let at = listening.binding.clone();
        self.listening = None;
        self.bind(&at, source);
        true
    }

    /// The binding gets this input, and is there from now on if it is a new one.
    pub(super) fn bind(&mut self, at: &BindingAt, source: InputSource) {
        let action = self.edited.actions.get(&at.action);
        let value_type = action.map_or(InputValueType::Digital, |it| it.value_type);
        let Some(context) = self.edited.contexts.get_mut(at.context) else {
            return;
        };
        let entries = &mut context.entries;
        let entry = entries.iter().position(|it| it.action_name == at.action);
        let entry = entry.unwrap_or_else(|| {
            entries.push(MappingContextEntry::new(&at.action));
            entries.len() - 1
        });
        let bindings = &mut entries[entry].bindings;
        match bindings.get_mut(at.binding) {
            Some(binding) => binding.source = source,
            None if value_type == InputValueType::Digital => {
                bindings.push(EnhancedBinding::digital(source));
            }
            None => {
                let (x, y) = first_way(&source, value_type, bindings);
                let has_ways = !ways(&source, value_type).is_empty();
                self.asks_way = has_ways.then(|| BindingAt {
                    binding: bindings.len(),
                    ..at.clone()
                });
                bindings.push(EnhancedBinding::axis_2d(source, x, y));
            }
        }
    }

    /// The other actions that the same input does in this context.
    pub(super) fn others_with(&self, at: &BindingAt, source: &InputSource) -> Vec<&str> {
        let context = self.edited.contexts.get(at.context);
        let entries = context.into_iter().flat_map(|it| &it.entries);
        let others = entries.filter(|it| it.action_name != at.action);
        let others = others.filter(|it| it.bindings.iter().any(|it| it.source == *source));
        others.map(|it| it.action_name.as_str()).collect()
    }

    /// The input it waits for. False if none waits, or no longer.
    pub(super) fn hear(&mut self, source: InputSource) -> bool {
        match &mut self.listening {
            Some(listening) if listening.heard.is_none() => {
                listening.heard = Some(source);
                true
            }
            _ => false,
        }
    }

    /// Whether this change of a key does nothing else: it is for the binding that waits,
    /// or of the key that one has just taken and that is still held.
    pub(super) fn hear_key(&mut self, key: Option<KeyCode>, pressed: bool, repeat: bool) -> bool {
        if pressed && self.listening.is_some() {
            // A key that repeats was held before it listened.
            if let Some(key) = key.filter(|_| !repeat) {
                if self.hear(InputSource::Key(key)) {
                    self.heard_key = Some(key);
                }
            }
            return true;
        }
        if key.is_none() || key != self.heard_key {
            return false;
        }
        // Pressed anew, it was let go while another window had the keys.
        let still_held = pressed && repeat;
        if !still_held {
            self.heard_key = None;
        }
        still_held
    }
}

impl Listening {
    /// `active` is all that is pressed or pushed on the gamepad now.
    pub fn hear_gamepad(&mut self, active: Vec<InputSource>) {
        let held = self.held.get_or_insert_with(|| active.clone());
        held.retain(|source| active.contains(source));
        let new = active.into_iter().find(|source| !held.contains(source));
        self.heard = self.heard.take().or(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::input::trigger::InputTrigger;

    fn first() -> BindingAt {
        BindingAt {
            context: 0,
            action: "jump".into(),
            binding: 0,
        }
    }

    fn page() -> InputPage {
        let mut set = InputActionSet::new();
        set.add_action("jump", InputActionDefinition::new(InputValueType::Digital));
        let chord = InputTrigger::ChordAction {
            action_name: "jump".into(),
        };
        let dive = InputActionDefinition::new(InputValueType::Digital).with_trigger(chord);
        set.add_action("dive", dive);
        let context = MappingContext::new("gameplay", 0);
        set.add_context(context.with_entry(MappingContextEntry::new("jump")));
        InputPage::new(Ok(set))
    }

    #[test]
    fn only_a_rename_of_the_missing_action_offers_undo_rename() {
        let mut page = page();
        let before = page.edited.clone();
        page.give_name(naming(Named::Action("jump".into()), "leap"));
        page.select("jump");
        assert_eq!(page.missing_after_rename(&before).as_deref(), Some("leap"));
        page.edited.contexts[0].priority = 10;
        assert!(page.missing_after_rename(&before).is_none());
        page.edited = before.clone();
        page.edited.remove_action("jump");
        assert!(page.missing_after_rename(&before).is_none());
    }

    fn naming(what: Named, name: &str) -> Naming {
        Naming {
            what,
            name: name.into(),
            just_opened: false,
        }
    }

    #[test]
    fn links_follow_the_edited_set_and_never_substitute_an_unrelated_action() {
        let mut page = page();
        page.search = "dive".into();
        page.listen(first());
        let jump = Selected::Action("jump".into());
        let context = Selected::Context("gameplay".into());
        for target in [&jump, &context] {
            page.follow(InputLink(Some(target.clone())));
            assert_eq!(page.shown().as_ref(), Some(target));
            assert!(page.contains(target));
            assert!(page.search.is_empty() && page.reveal && page.listening.is_none());
            assert!(!page.dirty());
        }
        page.give_name(naming(Named::Action("jump".into()), "hop"));
        page.select("jump");
        assert_eq!(page.shown(), Some(jump.clone()));
        assert!(!page.contains(&jump));
        assert!(page.edited().actions.contains_key("hop"));
    }

    #[test]
    fn rename_edits_the_title_and_preserves_unchanged_keys() {
        let mut page = page();
        page.ask_for_name(Named::Action("jump".into()));
        let mut rename = page.naming.take().unwrap();
        assert_eq!(rename.name, "Jump");
        assert!(rename.unchanged());
        assert_eq!(rename.saved_as(), "jump");
        rename.name = "Dive".into();
        assert!(page.is_taken(&rename));
        rename.name = "Spring forward".into();
        assert_eq!(rename.saved_as(), "spring_forward");
        assert!(!rename.unchanged());
        let context = naming(Named::Context("On-Foot".into()), "On Foot");
        assert_eq!(context.saved_as(), "On-Foot");
    }

    #[test]
    fn rename_on_save() {
        use crate::engine::assets::asset_source::AssetFiles;
        use crate::engine::ecs::ComponentRegistry;
        use crate::engine::scene::{EntityData, SceneFile};
        use game_shared::components::PlayerInput;
        use std::sync::Arc;
        let root = std::env::temp_dir().join(format!("rename_input_{}", std::process::id()));
        let files = AssetFiles::in_folder(root.join("content"));
        let content = files.folder().unwrap();
        std::fs::create_dir_all(content.join("scenes")).unwrap();
        let registry = Arc::new(ComponentRegistry::engine());
        let closed = "scenes/closed.scene";
        let opened = "scenes/open.scene";
        let scene = SceneFile {
            name: "Test".into(),
            entities: vec![EntityData::new("A").with(&PlayerInput::default())],
            editor: Default::default(),
        };
        let original = scene.to_text(&registry);
        for path in [closed, opened] {
            std::fs::write(content.join(path), &original).unwrap();
        }
        let mut page = page();
        page.targets.registry = Some(registry.clone());
        page.targets.open.push(opened.into());
        let rename = |page: &mut InputPage| {
            page.users = Some(scene::InputUsers {
                open: vec!["A".into()],
                rename: true,
                other: vec![closed.into()],
                paths: vec![opened.into()],
                ..Default::default()
            });
            page.rename_input(
                Selected::Action("jump".into()),
                naming(Named::Action("jump".into()), "Hop"),
            );
        };
        rename(&mut page);
        assert!(page.rename.is_none() && page.ready.is_empty());
        page.revert();
        assert_eq!(files.read_bytes(closed).unwrap(), original.as_bytes());
        assert!(page.ready.is_empty() && page.renames.is_empty());
        rename(&mut page);
        page.users = Some(scene::InputUsers {
            rename: true,
            ..Default::default()
        });
        page.rename_input(
            Selected::Action("hop".into()),
            naming(Named::Action("hop".into()), "Spring"),
        );
        assert!(page.ready.is_empty());
        std::fs::write(content.join(closed), "broken").unwrap();
        assert!(page.write_input(&files).is_err());
        assert!(page.ready.is_empty() && !files.exists(input_file::INPUT_FILE));
        std::fs::write(content.join(closed), &original).unwrap();
        page.write_input(&files).unwrap();
        assert_eq!(files.read_bytes(opened).unwrap(), original.as_bytes());
        let saved =
            SceneFile::parse(&registry, files.read_bytes(closed).unwrap(), &mut vec![]).unwrap();
        assert_eq!(
            saved.entities[0].get::<PlayerInput>().unwrap().jump_action,
            "spring"
        );
        let set: InputActionSet = files.read_content(input_file::INPUT_FILE).unwrap();
        assert!(set.actions.contains_key("spring"));
        assert_eq!(page.ready.len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_closed_reference_follows_the_renamed_action_without_editing_the_file() {
        let mut page = page();
        let action = |name: &str| Selected::Action(name.to_owned());
        let path = "scenes/closed.scene";
        page.users = Some(scene::InputUsers {
            other: vec![path.into()],
            ..Default::default()
        });
        page.rename_input(action("jump"), naming(Named::Action("jump".into()), "Hop"));
        page.users = Some(scene::InputUsers::default());
        page.rename_input(action("hop"), naming(Named::Action("hop".into()), "Spring"));
        assert_eq!(page.remaining.len(), 1);
        assert_eq!(page.remaining[0].from, action("jump"));
        assert_eq!(page.remaining[0].to, action("spring"));
        assert_eq!(page.remaining[0].path, path);
        assert!(page.rename.is_none());
    }

    #[test]
    fn a_renamed_action_keeps_its_keys() {
        let mut page = page();
        page.give_name(naming(Named::Action("jump".into()), " hop "));
        let set = page.edited_mut();
        assert!(set.actions.keys().eq(["dive", "hop"]));
        assert_eq!(set.contexts[0].entries[0].action_name, "hop");
        let chord = InputTrigger::ChordAction {
            action_name: "hop".into(),
        };
        assert_eq!(set.actions["dive"].triggers, [chord]);
    }

    #[test]
    fn a_name_is_there_once() {
        let mut page = page();
        let bound = MappingContextEntry::new("bound");
        page.edited_mut().contexts[0].entries.push(bound);
        let duplicate = naming(Named::NewAction, "jump");
        assert_eq!(page.free_name(&duplicate), "jump_1");
        page.give_name(naming(Named::NewAction, "jump_1"));
        assert_eq!(page.free_name(&duplicate), "jump_2");
        for (what, name, taken) in [
            (Named::Action("jump".into()), "bound", true),
            (Named::NewAction, "jump ", true),
            (Named::NewAction, "gameplay", false),
            (Named::Action("jump".into()), "dive", true),
            (Named::Action("jump".into()), "jump", false),
            (Named::NewContext, "gameplay", true),
            (Named::Context("gameplay".into()), "gameplay", false),
        ] {
            assert_eq!(page.is_taken(&naming(what, name)), taken, "{name}");
        }
    }

    #[test]
    fn a_file_that_changes_leaves_the_edits() {
        let mut page = page();
        let saved = page.saved().clone();
        page.file_changed(Ok(InputActionSet::new()));
        assert!(!page.dirty() && page.edited_mut().actions.is_empty());

        page.give_name(naming(Named::NewAction, "fly"));
        page.file_changed(Ok(saved.clone()));
        assert!(page.dirty() && page.edited_mut().actions.contains_key("fly"));
        assert_eq!(*page.saved(), saved);
    }

    /// Also when the watcher has not told of the change.
    #[test]
    fn a_save_does_not_undo_what_another_program_wrote() {
        let mut page = page();
        let before = page.saved().clone();
        let mut theirs = before.clone();
        theirs.actions.remove("dive");
        page.give_name(naming(Named::NewAction, "fly"));
        assert!(page.may_replace(Ok(before.clone())).is_ok());

        assert!(page.may_replace(Err("a mistake".into())).is_err());
        assert!(page.may_replace(Ok(before)).is_ok(), "it is repaired");

        assert!(page.may_replace(Ok(theirs.clone())).is_err());
        assert!(
            page.may_replace(Ok(theirs.clone())).is_err(),
            "nobody chose"
        );
        page.revert();
        assert!(!page.dirty() && *page.edited_mut() == theirs);
        page.give_name(naming(Named::NewAction, "swim"));
        assert!(page.may_replace(Ok(theirs)).is_ok(), "it was reverted");

        assert!(page.may_replace(Ok(InputActionSet::new())).is_err());
        page.keep_edits();
        assert!(page.may_replace(Ok(InputActionSet::new())).is_ok());
    }

    #[test]
    fn a_question_ends_with_the_rows_it_is_about() {
        let mut page = page();
        page.listen(first());
        page.file_changed(Ok(page.saved().clone()));
        assert!(page.listening.is_some(), "nothing changed");
        page.file_changed(Ok(InputActionSet::new()));
        assert!(page.listening.is_none());
        page.ask_for_name(Named::NewAction);
        page.file_changed(Err("a mistake".into()));
        assert!(page.naming.is_none());
    }

    #[test]
    fn a_binding_is_there_once_its_key_is_heard() {
        let mut page = page();
        let space = InputSource::Key(KeyCode::Space);
        page.listen(first());
        assert!(!page.bind_heard() && !page.dirty(), "it waits");
        page.hear(space.clone());
        assert!(page.bind_heard() && page.listening.is_none());
        let dive = BindingAt {
            action: "dive".into(),
            ..first()
        };
        assert_eq!(page.others_with(&dive, &space), ["jump"]);
        assert!(page.others_with(&first(), &space).is_empty());
        page.listen(dive);
        page.hear(space.clone());
        page.bind_heard();
        assert_eq!(page.others_with(&first(), &space), ["dive"]);
    }

    #[test]
    fn a_deleted_action_takes_its_keys_along() {
        let mut set = page().saved().clone();
        set.remove_action("jump");
        assert!(set.contexts[0].entries.is_empty() && set.actions["dive"].triggers.is_empty());
    }

    #[test]
    fn a_key_that_a_binding_takes_does_nothing_else() {
        let mut page = page();
        let [k, space] = [Some(KeyCode::KeyK), Some(KeyCode::Space)];
        assert!(!page.hear_key(k, true, false), "nothing waits");
        page.listen(first());
        assert!(page.hear_key(k, true, true) && page.hear_key(None, true, false));
        let heard = |page: &InputPage| page.listening.as_ref().and_then(|l| l.heard.clone());
        assert_eq!(heard(&page), None, "one was held before, one has no name");
        assert!(page.hear_key(space, true, false));
        assert_eq!(heard(&page), Some(InputSource::Key(KeyCode::Space)));

        page.listening = None;
        assert!(page.hear_key(space, true, true), "it is still held");
        assert!(!page.hear_key(k, true, false), "another one");
        assert!(!page.hear_key(space, false, false), "let go");
        assert!(!page.hear_key(space, true, false), "pressed again");
        page.heard_key = space;
        assert!(!page.hear_key(space, true, false), "let go elsewhere");
    }

    #[test]
    fn a_button_that_was_held_before_is_not_heard() {
        use crate::engine::input::action::GamepadButton;
        let mut page = page();
        page.listen(first());
        let listening = page.listening.as_mut().expect("it listens");
        let [south, east] =
            [GamepadButton::South, GamepadButton::East].map(InputSource::GamepadButton);
        for (active, heard) in [
            (vec![south.clone()], None),
            (vec![south.clone(), east.clone()], Some(east)),
            (vec![], None),
            (vec![south.clone()], Some(south)),
        ] {
            listening.hear_gamepad(active);
            assert_eq!(listening.heard.take(), heard);
        }
    }
}
