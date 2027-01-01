//! Command palette: one list of commands, entities and assets that a few letters find.

pub mod action;
mod commands;
mod matching;

pub use action::{CloseTarget, EditorAction, SaveFile};

pub(crate) use self::matching::marks;
use self::matching::{contains, match_word, Match};
use super::asset_browser::{AssetRegistry, BrowserKind};
use super::hierarchy_panel::HierarchyPanel;
use super::keymap::Keymap;
use super::menu_bar::MenuAction;
use super::new_entity;
use crate::engine::assets::asset_source::with_slashes;
use crate::engine::assets::import::asset_label;
use crate::engine::assets::AssetType;
use crate::engine::ecs::components::{EntityGuid, Name};
use crate::engine::ecs::hierarchy::Parent;
use crate::engine::ecs::SceneView;
use crate::engine::input::input_file::INPUT_FILE;
use std::borrow::Cow;
use std::collections::HashMap;

/// Rows at most: more than a project of an ordinary size has, so that all of
/// them can be scrolled through. Who does not see it there types one letter more.
const MOST: usize = 1000;

/// The command that saves the document in front.
const SAVE_ID: &str = "command:file.save";

/// Choices that the user's preferences remember.
const RECENT: usize = 8;
/// And those that are above all others until somebody types.
const LAST_USED: usize = 5;

/// What a row stands for. Of two that match as well the first kind comes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Command,
    Entity,
    Asset,
}

/// One row of the palette.
#[derive(Debug)]
pub struct Entry {
    kind: Kind,
    /// Names it in the list of recent ones.
    id: String,
    pub(crate) name: String,
    /// What a script calls its row.
    pub(crate) widget: String,
    /// Of a file: `Mesh`, behind its name, which has no ending.
    pub(crate) what: &'static str,
    /// Where it is: the menu of a command, the folder of a file, what an entity is under.
    pub(crate) detail: String,
    /// The heading that it is under until somebody types.
    group: &'static str,
    /// A file stem in `engine/icons`.
    pub(crate) icon: &'static str,
    /// The keys that do the same.
    pub(crate) keys: String,
    /// Why it cannot be done now.
    pub(crate) refused: Option<Cow<'static, str>>,
    /// Another row has this name: what is beside it is there also under a heading.
    pub(crate) has_namesake: bool,
    action: EditorAction,
    /// Its place among the recent ones.
    recent: usize,
    /// In lower case, for the search.
    name_key: String,
    rest_key: String,
}

/// Whether something opens the asset at `path`. The others are shown in the asset browser.
pub fn has_editor(kind: AssetType, path: &str) -> bool {
    use AssetType as Is;
    match kind {
        Is::Shader | Is::Unknown => false,
        // The project settings show the one that the game reads.
        Is::Input => path == INPUT_FILE,
        _ => true,
    }
}

impl Entry {
    /// What Enter does with it, `None` when it cannot.
    pub(crate) fn enter(&self) -> Option<&'static str> {
        let does = match &self.action {
            EditorAction::ShowEntity(_) => "Select",
            EditorAction::OpenAsset(path)
                if !has_editor(AssetType::from_path(path.as_ref()), path) =>
            {
                "Show"
            }
            EditorAction::OpenAsset(_) => "Open",
            EditorAction::Menu(MenuAction::AddEntity(_)) => "Add",
            _ => "Run",
        };
        self.refused.is_none().then_some(does)
    }

    /// The other rows have an icon each.
    pub(crate) fn is_command(&self) -> bool {
        self.kind == Kind::Command
    }

    /// The words of `query` that are not in its name.
    fn beside_name(&self, query: &str) -> Vec<String> {
        let query = query.to_lowercase();
        let words = query.split_whitespace();
        let rest = words.filter(|word| match_word(word, &self.name_key).is_none());
        rest.map(str::to_string).collect()
    }

    /// Those that are in its detail.
    pub(crate) fn found_in_detail(&self, query: &str) -> String {
        let detail = self.detail.to_lowercase();
        let mut words = self.beside_name(query);
        words.retain(|word| contains(word, &detail));
        words.join(" ")
    }

    /// The hidden words that found it: without them nobody knows why it is in the list.
    pub(crate) fn found_by(&self, query: &str) -> Vec<&str> {
        let detail = self.detail.to_lowercase();
        let mut words = self.beside_name(query);
        words.retain(|word| !contains(word, &detail));
        let hidden = |word: &String| {
            let mut all = self.rest_key.split_whitespace();
            all.find(|it| contains(word, it))
        };
        // A path that was pasted needs no reason, and "Add" says "new" by itself.
        let is_plain = |word: &&str| word.contains('/') || ["new", "create"].contains(word);
        let mut said: Vec<&str> = words.iter().filter_map(hidden).collect();
        said.retain(|word| !is_plain(word));
        said.dedup();
        said
    }

    fn new(kind: Kind, id: String, name: String, detail: String, action: EditorAction) -> Self {
        Self {
            kind,
            id,
            name_key: name.to_lowercase(),
            rest_key: detail.to_lowercase(),
            widget: name.clone(),
            name,
            what: "",
            detail,
            group: match kind {
                Kind::Command => "",
                Kind::Entity => "Entities",
                Kind::Asset => "Assets",
            },
            icon: "",
            keys: String::new(),
            refused: None,
            has_namesake: false,
            recent: usize::MAX,
            action,
        }
    }
}

/// Everything that the editor can do. `save` names what Ctrl+S saves now, and
/// `refused` says why one of them cannot be done now.
pub fn commands(
    keymap: &Keymap,
    save: &str,
    refused: impl Fn(&EditorAction) -> Option<Cow<'static, str>>,
) -> Vec<Entry> {
    let all = commands::commands(save).into_iter().map(|command| {
        let (id, group) = (format!("command:{}", command.id), command.group);
        let refused = refused(&command.action);
        let entry = Entry::new(
            Kind::Command,
            id,
            command.name,
            group.into(),
            command.action,
        );
        Entry {
            keys: command.keys.label(keymap),
            group,
            refused,
            rest_key: format!("{} {}", entry.rest_key, command.keywords),
            ..entry
        }
    });
    all.collect()
}

/// What can be added to the scene, as the list of the Hierarchy has it.
pub fn additions(
    assets: &AssetRegistry,
    world: &hecs::World,
    refused: Option<&'static str>,
) -> Vec<Entry> {
    let all = new_entity::additions(assets, world).into_iter().map(|it| {
        let id = format!("add:{}", it.entity.label());
        let (path, detail) = match &it.entity {
            new_entity::NewEntity::Prefab(path) => (path.clone(), "Prefab"),
            _ => (String::new(), "Hierarchy"),
        };
        let action = EditorAction::Menu(MenuAction::AddEntity(it.entity));
        let name = format!("Add {}", it.name);
        let entry = Entry::new(Kind::Command, id, name, detail.into(), action);
        let paths = path.to_lowercase();
        let entry = Entry {
            group: "Add",
            refused: refused.or(it.blocked).map(Cow::from),
            rest_key: format!("{} new create object entity {paths}", entry.rest_key),
            ..entry
        };
        (entry, path)
    });
    let all: Vec<_> = all.collect();
    let mut times: HashMap<String, usize> = HashMap::new();
    for (entry, _) in &all {
        *times.entry(entry.name_key.clone()).or_default() += 1;
    }
    // Two folders may each have a prefab of one name: the folder tells them apart.
    let all = all.into_iter().map(|(mut entry, path)| {
        if times[&entry.name_key] > 1 && !path.is_empty() {
            entry.has_namesake = true;
            entry.widget = format!("Add {path}");
            if let Some((folder, _)) = path.rsplit_once('/') {
                entry.detail = folder.to_string();
            }
        }
        entry
    });
    all.collect()
}

/// The entities of the scene in front that have a name.
pub fn entities(scene: SceneView<'_>) -> Vec<Entry> {
    let mut query = scene.query::<(&Name, Option<&Parent>, Option<&EntityGuid>)>();
    let all = query.iter().map(|(entity, (name, parent, id))| {
        let above = parent.and_then(|parent| scene.get::<&Name>(parent.0).ok());
        // One without an id is the game's own, and gone the next time.
        let id = id.map_or(String::new(), |id| format!("entity:{}", id.0));
        let detail = above.map_or(String::new(), |above| above.0.clone());
        let action = EditorAction::ShowEntity(entity);
        Entry {
            icon: HierarchyPanel::entity_icon_stem(scene, entity),
            ..Entry::new(Kind::Entity, id, name.0.clone(), detail, action)
        }
    });
    let mut all: Vec<Entry> = all.collect();
    all.sort_by(|a, b| a.name_key.cmp(&b.name_key));
    all
}

/// The assets of the project, or those of one type. `refused` says why one of a type cannot be
/// opened now.
pub fn assets(
    registry: &AssetRegistry,
    of: Option<AssetType>,
    refused: impl Fn(AssetType) -> Option<&'static str>,
) -> Vec<Entry> {
    let known = registry
        .all()
        .filter(|it| of.is_none_or(|of| it.asset_type == of));
    let all = known.map(|asset| {
        let kind = BrowserKind::of_file(registry, asset);
        let path = with_slashes(&asset.path);
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
        let (folder, widget) = (folder.to_string(), name.to_string());
        let name = asset_label(name).to_string();
        let id = format!("asset:{path}");
        Entry {
            widget,
            what: kind.name,
            icon: kind.icon,
            refused: refused(asset.asset_type).map(Cow::from),
            // Also for one who pastes all of it.
            rest_key: path.to_lowercase(),
            ..Entry::new(Kind::Asset, id, name, folder, EditorAction::OpenAsset(path))
        }
    });
    let mut all: Vec<Entry> = all.collect();
    all.sort_by(|a, b| (&a.detail, &a.widget).cmp(&(&b.detail, &b.widget)));
    all
}

/// The words of a palette, for what it is a list of.
#[derive(Debug)]
pub struct PaletteWords {
    /// Its widgets are under this name.
    pub name: &'static str,
    pub hint: &'static str,
    /// While there is nothing to search in.
    pub empty: &'static str,
}

pub const ALL_WORDS: PaletteWords = PaletteWords {
    name: "command palette",
    hint: "Search commands, entities and assets\u{2026}",
    empty: "No commands",
};

pub const SCENE_WORDS: PaletteWords = PaletteWords {
    name: "open scene",
    hint: "Open a scene\u{2026}",
    empty: "No scenes yet",
};

pub const ENTITY_WORDS: PaletteWords = PaletteWords {
    name: "find entity",
    hint: "Find an entity\u{2026}",
    empty: "No entities yet",
};

/// Closed as long as it has no words.
#[derive(Debug, Default)]
pub struct CommandPalette {
    pub(crate) words: Option<&'static PaletteWords>,
    pub(crate) query: String,
    /// A row, which is an index into `found`.
    pub(crate) selected: usize,
    pub(crate) just_opened: bool,
    /// The search field takes the keyboard in the next frame.
    pub(crate) takes_keys: bool,
    entries: Vec<Entry>,
    found: Vec<usize>,
    /// So many of them, the first, are there because they were used last.
    last_used: usize,
    /// Nobody typed yet: the rows are in groups.
    has_groups: bool,
    /// How many are found beside those.
    pub(crate) more: usize,
}

impl CommandPalette {
    /// Shows `entries`. Those with an id in `recent` come first.
    pub fn open(
        &mut self,
        words: &'static PaletteWords,
        mut entries: Vec<Entry>,
        recent: &[String],
    ) {
        for entry in entries.iter_mut().filter(|entry| entry.refused.is_none()) {
            let place = recent.iter().position(|id| *id == entry.id);
            entry.recent = place.unwrap_or(usize::MAX);
        }
        *self = Self {
            words: Some(words),
            just_opened: true,
            takes_keys: true,
            entries,
            ..Self::default()
        };
        self.search();
    }

    /// As if `text` was typed.
    pub fn search_for(&mut self, text: String) {
        self.query = text;
        self.search();
    }

    pub fn is_open_as(&self, words: &PaletteWords) -> bool {
        self.words.is_some_and(|open| open.name == words.name)
    }

    pub fn is_open(&self) -> bool {
        self.words.is_some()
    }

    /// With all that it knows of the scene.
    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// Looks for the query. Every word of it has to be somewhere.
    pub fn search(&mut self) {
        let query = self.query.trim().to_lowercase().replace('\\', "/");
        let words: Vec<&str> = query.split_whitespace().collect();
        let matched = |entry: &Entry| {
            let one = |word: &&str| {
                let elsewhere = || contains(word, &entry.rest_key).then_some(Match::Elsewhere);
                match_word(word, &entry.name_key).or_else(elsewhere)
            };
            let worst = words
                .iter()
                .map(one)
                .try_fold(Match::Whole, |a, b| Some(a.max(b?)));
            // `save scene` is the whole name of one, and only the start of another. And `save s`
            // is not for `Save`, which has one `s` for both words.
            let whole = match words.len() {
                0 | 1 => return worst.map(|worst| (worst, false)),
                _ => match_word(&query, &entry.name_key),
            };
            worst.map(|worst| {
                (
                    whole.map_or(worst, |whole| whole.min(worst)),
                    whole.is_none(),
                )
            })
        };
        let is_empty = words.is_empty();
        let mut recent: Vec<_> = self.entries.iter().map(|entry| entry.recent).collect();
        recent.sort_unstable();
        // Those that are not there any more, or are off, leave their place to the next.
        let last_used = recent.get(LAST_USED).copied().unwrap_or(usize::MAX);
        let rank = |(at, entry): (usize, &Entry)| {
            // Commands that match as well stay in the order of the menus.
            let length = match entry.kind {
                Kind::Command => 0,
                _ => entry.name_key.len(),
            };
            let is_refused = entry.refused.is_some();
            let matched = matched(entry)?;
            // Of all that saves, the document in front is what one mostly means.
            let is_save = !is_empty && !is_refused && entry.id == SAVE_ID;
            let (recent, kind) = (entry.recent, entry.kind);
            if is_empty {
                // In the groups nothing changes its place, also what cannot be done now.
                let recent = if recent < last_used {
                    recent
                } else {
                    usize::MAX
                };
                return Some((matched, false, recent, false, kind, 0, at));
            }
            Some((matched, !is_save, recent, is_refused, kind, length, at))
        };
        let mut found: Vec<_> = self.entries.iter().enumerate().filter_map(rank).collect();
        // A few letters here and there are a guess, for a word that is nowhere as it is typed.
        let is_guess = |matched: Match| matched == Match::Loose;
        if found.iter().any(|((matched, _), ..)| !is_guess(*matched)) {
            found.retain(|((matched, _), ..)| !is_guess(*matched));
        }
        self.more = found.len().saturating_sub(MOST);
        if self.more > 0 {
            found.select_nth_unstable(MOST);
            found.truncate(MOST);
        }
        found.sort_unstable();
        let found = found.into_iter();
        let (recent, found): (Vec<_>, Vec<_>) =
            found.map(|(_, _, recent, .., at)| (recent, at)).unzip();
        self.found = found;
        self.last_used = match is_empty {
            true => recent.iter().filter(|at| **at != usize::MAX).count(),
            false => 0,
        };
        self.has_groups = is_empty;
        // Where Enter does something, if that is anywhere.
        let free = self.rows().position(|entry| entry.refused.is_none());
        self.selected = free.filter(|_| is_empty).unwrap_or(0);
    }

    pub(crate) fn rows(&self) -> impl ExactSizeIterator<Item = &Entry> {
        self.found.iter().map(|&at| &self.entries[at])
    }

    /// The heading above a row, for the first of each group.
    pub(crate) fn heading(&self, row: usize) -> Option<&'static str> {
        let group = |row: usize| match row < self.last_used {
            true => "Last used",
            false => self.entries[self.found[row]].group,
        };
        let is_first = row == 0 || group(row - 1) != group(row);
        (self.has_groups && is_first).then(|| group(row))
    }

    /// Whether the keys have a column. It stays while one types.
    pub(crate) fn has_keys(&self) -> bool {
        self.entries.iter().any(|entry| !entry.keys.is_empty())
    }

    /// Takes a row, and closes. `None` for one that cannot be done now: that stays open.
    pub(crate) fn choose(&mut self, row: usize) -> Option<Chosen> {
        let at = *self.found.get(row)?;
        if self.entries[at].refused.is_some() {
            return None;
        }
        let entry = self.entries.swap_remove(at);
        self.close();
        Some(Chosen {
            action: entry.action,
            id: entry.id,
        })
    }
}

/// What the user took out of the palette.
#[derive(Debug)]
pub struct Chosen {
    pub action: EditorAction,
    id: String,
}

impl Chosen {
    pub fn remember(&self, recent: &mut Vec<String>) {
        if self.id.is_empty() {
            return;
        }
        recent.retain(|id| *id != self.id);
        recent.insert(0, self.id.clone());
        recent.truncate(RECENT);
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
