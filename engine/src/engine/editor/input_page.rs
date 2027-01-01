//! The state of Project Settings ▸ Input, which `input_editors_crusty` draws.

pub(super) mod scene;
use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::input::action::{InputSource, KeyCode};
use crate::engine::input::enhanced_action::{
    EnhancedBinding, InputActionDefinition, InputActionSet, MappingContext, MappingContextEntry,
    Renamed,
};
use crate::engine::input::input_file::{self, INPUT_FILE_SHOWN};
use crate::engine::input::value::InputValueType;
pub use scene::InputRename;

use super::console::LogMessage;
use super::input_labels::{first_way, pretty_name, ways};
use std::collections::{BTreeMap, BTreeSet};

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
    /// Of one open scene, at once.
    pub(super) repair: Option<InputRename>,
    /// What a save has renamed, for all open scenes.
    ready: Renamed,
    /// Who is who: an action or a context keeps its number when it is renamed, and through
    /// undo. What a save renames in the scenes is the difference to `saved_ids`.
    ids: Ids,
    /// By the names that scenes have.
    saved_ids: Ids,
    next_id: u32,
    /// Those whose scenes the user wants to leave as they are.
    keeps_scenes: BTreeSet<u32>,
    /// The old names that the file has.
    renamed: Renamed,
    targets: scene::Targets,
    /// What a save did to files that are not open.
    messages: Vec<LogMessage>,
    pub(super) repaired: Option<(String, super::commands::State, String)>,
    /// The scenes and prefabs that still have an old name.
    pub(super) remaining: Vec<RemainingUse>,
    pub(super) open_file: Option<String>,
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

pub(super) type Ids = BTreeMap<Selected, u32>;

/// A scene or prefab that still refers to the previous name.
#[derive(Debug, PartialEq)]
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
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
            repair: None,
            ready: Renamed::default(),
            ids: Ids::new(),
            saved_ids: Ids::new(),
            next_id: 0,
            keeps_scenes: BTreeSet::new(),
            renamed: Renamed::default(),
            targets: Default::default(),
            messages: Vec::new(),
            repaired: None,
            remaining: Vec::new(),
            open_file: None,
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
            Ok(mut set) => {
                self.broken = None;
                self.renamed = std::mem::take(&mut set.renamed);
                self.targets.look_again();
                if set == self.saved {
                    return;
                }
                self.changed_outside = self.dirty();
                for name in names_of(&set) {
                    if !self.saved_ids.contains_key(&name) {
                        let known = self.ids.get(&name).copied();
                        let id = known.unwrap_or_else(|| self.new_id());
                        self.saved_ids.insert(name, id);
                    }
                }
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

    /// What undo goes back to.
    pub(super) fn step(&self) -> (InputActionSet, Ids) {
        (self.edited.clone(), self.ids.clone())
    }

    /// Follow the selected action or context through undo, redo and revert.
    pub(super) fn restore(&mut self, (input, ids): (InputActionSet, Ids)) {
        let id = self.selected.as_ref().and_then(|it| self.ids.get(it));
        self.edited = input;
        let now = id.and_then(|id| {
            ids.iter()
                .find(|(name, it)| *it == id && self.contains(name))
        });
        if let Some((now, _)) = now.filter(|(now, _)| Some(*now) != self.selected.as_ref()) {
            self.selected = Some(now.clone());
            self.reveal = true;
        }
        self.ids = ids;
    }

    pub(crate) fn revert(&mut self) {
        self.restore((self.saved.clone(), self.saved_ids.clone()));
        self.changed_outside = false;
        self.stop_asking();
    }

    pub(crate) fn save(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.may_replace(input_file::load_or_new())?;
        if self.dirty() {
            self.write(&AssetFiles::game())?;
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
        let (Selected::Action(old) | Selected::Context(old)) = &from;
        if *old != to {
            let id = self.id_of(&from);
            if self.users.as_ref().is_some_and(|users| !users.rename) {
                self.keeps_scenes.insert(id);
            } else {
                self.keeps_scenes.remove(&id);
            }
        }
        self.give_name(naming);
    }

    fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    fn id_of(&mut self, row: &Selected) -> u32 {
        if let Some(id) = self.ids.get(row) {
            return *id;
        }
        let id = self.new_id();
        self.ids.insert(row.clone(), id);
        id
    }

    pub(super) fn give_name(&mut self, naming: Naming) {
        let name = naming.saved_as();
        let from = match &naming.what {
            Named::Action(old) => Some(Selected::Action(old.clone())),
            Named::Context(old) => Some(Selected::Context(old.clone())),
            Named::NewAction | Named::NewContext => None,
        };
        let to = match &naming.what {
            Named::NewAction | Named::Action(_) => Selected::Action(name.clone()),
            Named::NewContext | Named::Context(_) => Selected::Context(name.clone()),
        };
        let id = match from {
            Some(from) => {
                let id = self.id_of(&from);
                self.ids.remove(&from);
                id
            }
            None => self.new_id(),
        };
        self.ids.insert(to.clone(), id);
        self.selected = Some(to);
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

/// Everything in the set that scenes can name.
fn names_of(set: &InputActionSet) -> impl Iterator<Item = Selected> + '_ {
    let actions = set.actions.keys().cloned().map(Selected::Action);
    let contexts = set.contexts.iter().map(|it| it.name.clone());
    actions.chain(contexts.map(Selected::Context))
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
    use crate::engine::editor::settings_crusty::{ProjectPage, SettingsState};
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

    const CLOSED: &str = "scenes/closed.scene";
    const OPEN: &str = "scenes/open.scene";

    fn action(name: &str) -> Selected {
        Selected::Action(name.into())
    }

    /// A project on the disk with a page that knows its scenes, as `input_users` tells them.
    struct Project {
        files: AssetFiles,
        components: std::sync::Arc<crate::engine::ecs::ComponentRegistry>,
        assets: crate::engine::editor::asset_browser::AssetRegistry,
        settings: SettingsState,
        open: hecs::World,
        root: std::path::PathBuf,
    }

    impl Project {
        /// Two scenes in which the player jumps, one of them open.
        fn new() -> Self {
            use game_shared::components::PlayerInput;
            let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
            let content = root.join("content");
            std::fs::create_dir_all(content.join("scenes")).unwrap();
            crate::engine::assets::asset_source::init_filesystem_if_unset("content".into());
            let mut settings = SettingsState::new(
                Default::default(),
                Default::default(),
                Ok(InputActionSet::new()),
                Default::default(),
            );
            settings.input = page();
            let mut open = hecs::World::new();
            let id = crate::engine::ecs::components::EntityGuid::new();
            open.spawn((id, PlayerInput::default()));
            let mut project = Self {
                files: AssetFiles::in_folder(&content),
                components: std::sync::Arc::new(crate::engine::ecs::ComponentRegistry::engine()),
                assets: crate::engine::editor::asset_browser::AssetRegistry::new(content),
                settings,
                open,
                root,
            };
            let player = r#"(name: "A", components: [(type: "PlayerInput")])"#;
            for path in [CLOSED, OPEN] {
                project.put(path, player);
            }
            project
        }

        fn put(&mut self, path: &str, entity: &str) {
            let text = format!(r#"(name: "Test", entities: [{entity}])"#);
            self.put_text(path, &text);
        }

        fn put_text(&mut self, path: &str, text: &str) {
            std::fs::write(self.files.folder().unwrap().join(path), text).unwrap();
            self.assets.scan_directory();
        }

        fn remove(&mut self, path: &str) {
            std::fs::remove_file(self.files.folder().unwrap().join(path)).unwrap();
        }

        fn text(&self, path: &str) -> String {
            String::from_utf8(self.files.read_bytes(path).unwrap()).unwrap()
        }

        fn page(&mut self) -> &mut InputPage {
            &mut self.settings.input
        }

        fn frame(&mut self, playing: bool) {
            let open = [(OPEN, "Open", &self.open)].into_iter();
            let (components, files) = (&self.components, &self.files);
            (self.settings).input_users(components, files, &self.assets, open, playing);
        }

        /// As the user does it, with the box for the scenes as it comes or off.
        fn rename(&mut self, old: &str, new: &str, in_scenes: bool) {
            self.settings.open_project(ProjectPage::Input);
            self.page().ask_for_name(Named::Action(old.into()));
            self.frame(false);
            self.page().users.as_mut().unwrap().rename &= in_scenes;
            let mut naming = self.page().naming.take().unwrap();
            naming.name = new.into();
            self.page().rename_input(action(old), naming);
        }

        fn save(&mut self) {
            self.frame(false);
            let files = self.files.clone();
            self.page().write(&files).unwrap();
        }

        /// The input file as the next start reads it.
        fn start_again(&mut self) {
            let set = self.files.read_content(input_file::INPUT_FILE);
            self.settings.input = InputPage::new(set);
            self.settings.open_project(ProjectPage::Input);
            self.frame(false);
        }

        fn said(&mut self) -> Vec<String> {
            let messages = self.settings.take_input_messages().into_iter();
            messages.map(|it| it.text).collect()
        }

        /// Who still has an old name: the file, that name and the new one.
        fn left(&mut self) -> Vec<(String, String, String)> {
            self.frame(false);
            let left = self.page().remaining.iter();
            let name = |it: &Selected| it.name().to_string();
            left.map(|it| (it.path.clone(), name(&it.from), name(&it.to)))
                .collect()
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn left(path: &str, from: &str, to: &str) -> (String, String, String) {
        (path.into(), from.into(), to.into())
    }

    #[test]
    fn rename_on_save() {
        let mut project = Project::new();
        let original = project.text(CLOSED);
        project.rename("jump", "Hop", true);
        assert!(project.settings.take_input_rename(false).is_none());
        project.page().revert();
        project.rename("jump", "Hop", true);
        project.rename("hop", "Spring", true);
        assert_eq!(project.text(CLOSED), original, "only a save writes");
        project.save();
        assert_eq!(project.text(OPEN), original, "its tab has it");
        assert!(project.text(CLOSED).contains(r#"jump_action: "spring""#));
        assert_eq!(
            project.said(),
            [format!("Saved scene: {CLOSED} (renamed inputs)")]
        );
        let set: InputActionSet = project.files.read_content(input_file::INPUT_FILE).unwrap();
        assert!(set.actions.contains_key("spring"));
        let ready = project.settings.take_input_rename(false).unwrap();
        assert_eq!(ready.names, Renamed::one(&action("jump"), "spring"));
        assert!(project.settings.take_input_rename(false).is_none());
    }

    /// The names go round in a circle, and then back over the save.
    #[test]
    fn two_names_can_be_exchanged_and_undone_across_a_save() {
        let mut project = Project::new();
        let scene = |jump: &str, sprint: &str| {
            format!(r#"jump_action: "{jump}", sprint_action: "{sprint}""#)
        };
        let player =
            |names: &str| format!(r#"(name: "A", components: [(type: "PlayerInput", {names})])"#);
        project.put(CLOSED, &player(&scene("jump", "dive")));
        let before = project.page().step();
        project.rename("jump", "Other", true);
        project.rename("dive", "Jump", true);
        project.rename("other", "Dive", true);
        project.save();
        let text = project.text(CLOSED);
        assert!(text.contains(r#"jump_action: "dive""#), "{text}");
        assert!(text.contains(r#"sprint_action: "jump""#), "{text}");
        project.page().restore(before);
        project.save();
        let text = project.text(CLOSED);
        assert!(!text.contains(r#"jump_action: "dive""#), "{text}");
        assert!(text.contains(r#"sprint_action: "dive""#), "{text}");
    }

    #[test]
    fn a_rename_survives_a_crash() {
        let mut project = Project::new();
        project.rename("jump", "Hop", true);
        let copy = project.settings.input_text().unwrap();
        project.settings.input = page();
        project.settings.restore_input(&copy).unwrap();
        project.save();
        assert!(project.text(CLOSED).contains(r#"jump_action: "hop""#));
    }

    #[test]
    fn a_rename_while_playing_reaches_all_scenes() {
        let mut project = Project::new();
        project.rename("jump", "Hop", true);
        project.frame(true);
        project.page().ask_for_name(Named::Action("hop".into()));
        project.frame(true);
        let users = project.page().users.as_ref().unwrap();
        assert!(users.playing && users.other == [CLOSED], "by the old name");
        let mut naming = project.page().naming.take().unwrap();
        naming.name = "Spring".into();
        project.page().rename_input(action("hop"), naming);
        project.frame(true);
        let files = project.files.clone();
        project.page().write(&files).unwrap();
        assert!(project.text(CLOSED).contains(r#"jump_action: "spring""#));
        assert!(project.settings.take_input_rename(true).is_none());
        project.frame(true);
        assert!(project.page().remaining.is_empty(), "the tab only waits");
        let ready = project.settings.take_input_rename(false).unwrap();
        assert_eq!(ready.names, Renamed::one(&action("jump"), "spring"));
    }

    /// Its tab was closed without saving, or it came from somebody else.
    #[test]
    fn a_scene_with_an_old_name_is_offered_until_it_has_the_new_one() {
        let mut project = Project::new();
        project.rename("jump", "Hop", true);
        project.save();
        project.start_again();
        assert_eq!(project.left(), [left(OPEN, "jump", "hop")]);
        project.rename("hop", "Spring", true);
        project.save();
        project.start_again();
        assert_eq!(project.left(), [left(OPEN, "jump", "spring")]);
        for (_, player) in project
            .open
            .query_mut::<&mut game_shared::components::PlayerInput>()
        {
            player.jump_action = "spring".into();
        }
        project.settings.project_open = false;
        project.frame(false);
        project.settings.open_project(ProjectPage::Input);
        assert!(project.left().is_empty());
    }

    #[test]
    fn a_scene_that_the_user_leaves_alone_is_not_written() {
        let mut project = Project::new();
        let original = project.text(CLOSED);
        project.rename("jump", "Hop", false);
        project.save();
        assert_eq!(project.text(CLOSED), original);
        assert!(project.text(input_file::INPUT_FILE).contains(r#""hop""#));
        assert!(project.settings.take_input_rename(false).is_none());
        let both = [left(OPEN, "jump", "hop"), left(CLOSED, "jump", "hop")];
        assert_eq!(project.left(), both);
    }

    #[test]
    fn a_scene_that_is_gone_or_broken_does_not_block_the_save() {
        let mut project = Project::new();
        let original = project.text(CLOSED);
        let other = "scenes/other.scene";
        project.put_text(other, &original);
        project.rename("jump", "Hop", true);
        project.remove(CLOSED);
        project.put_text(other, r#"broken "jump""#);
        project.put_text("scenes/moved.scene", &original);
        project.save();
        assert!(!project.files.exists(CLOSED));
        assert!(project
            .text("scenes/moved.scene")
            .contains(r#"jump_action: "hop""#));
        let said = project.said();
        assert!(said.iter().any(|it| it.contains(&format!("in {other}:"))));
        // Once it is repaired, it is one that was left.
        project.put_text(other, &original);
        assert!(project.left().contains(&left(other, "jump", "hop")));
    }

    #[test]
    fn an_instance_with_a_name_of_its_own_is_renamed() {
        let mut project = Project::new();
        let instance = |change: &str| {
            format!(
                r#"(name: "A", guid: Some("{}"), prefab: "p.prefab", overrides: [{change}])"#,
                uuid::Uuid::nil()
            )
        };
        for change in [
            r#"Set(at: [], path: [Component("PlayerInput"), Field("jump_action")], value: "jump")"#,
            r#"Add(at: [], path: [Component("PlayerInput")], value: (type: "PlayerInput", jump_action: "jump"))"#,
        ] {
            project.put(CLOSED, &instance(change));
            project.settings.input = page();
            project.rename("jump", "Hop", true);
            project.save();
            let text = project.text(CLOSED);
            assert!(
                text.contains(r#""hop""#) && !text.contains(r#""jump""#),
                "{text}"
            );
        }
    }

    #[test]
    fn a_rename_there_and_back_does_nothing() {
        let mut project = Project::new();
        let original = project.text(CLOSED);
        project.rename("jump", "Hop", true);
        project.rename("hop", "Jump", true);
        assert!(!project.page().dirty());
        project.page().edited_mut().contexts[0].priority = 3;
        assert!(project.page().renames().iter().all(Renamed::is_empty));
        assert_eq!(project.text(CLOSED), original);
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
