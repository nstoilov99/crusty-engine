//! The file that says what each key does.

use super::enhanced_action::InputActionSet;
use crate::engine::assets::asset_source;
#[cfg(feature = "asset-disk")]
use crate::engine::assets::asset_source::AssetFiles;

/// The project's actions and mapping contexts, below the content folder. Project
/// Settings ▸ Input edits it.
pub const INPUT_FILE: &str = "input/default.input";
/// How messages name it.
pub const INPUT_FILE_SHOWN: &str = "content/input/default.input";

impl content_format::Content for InputActionSet {
    const KIND: &'static str = "input";
}

/// What the game's [`INPUT_FILE`] says. An error names the file, and the line if it has
/// a mistake.
pub fn load() -> Result<InputActionSet, String> {
    let file = asset_source::read_bytes(INPUT_FILE).map_err(|e| e.to_string())?;
    content_format::read(&file).map_err(|e| format!("{INPUT_FILE_SHOWN}: {e}"))
}

/// [`load`], or an empty set if there is no such file: the first save makes one.
#[cfg(feature = "asset-disk")]
pub fn load_or_new() -> Result<InputActionSet, String> {
    if asset_source::exists(INPUT_FILE) {
        load()
    } else {
        Ok(InputActionSet::new())
    }
}

/// Into the folder of `files`. An error names the file.
#[cfg(feature = "asset-disk")]
pub fn save(files: &AssetFiles, set: &InputActionSet) -> Result<(), String> {
    write(files, set).map_err(|e| format!("{INPUT_FILE_SHOWN}: {e}"))
}

#[cfg(feature = "asset-disk")]
fn write(files: &AssetFiles, set: &InputActionSet) -> Result<(), Box<dyn std::error::Error>> {
    let root = files.folder().ok_or("the game files are packed")?;
    let path = root.join(INPUT_FILE);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    crate::engine::utils::atomic_file::atomic_write(&path, text_of(set)?)?;
    Ok(())
}

/// What the file has of it.
#[cfg(feature = "asset-disk")]
pub fn text_of(set: &InputActionSet) -> ron::Result<String> {
    Ok(ron::ser::to_string_pretty(set, crate::engine::utils::project_ron::pretty())? + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::input::action::{InputSource, KeyCode};

    /// The game and its graphs ask for these by name.
    #[test]
    fn the_projects_file_has_every_action_with_an_input() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../content");
        let file = std::fs::read(file.join(INPUT_FILE)).expect("the file");
        let set: InputActionSet = content_format::read(&file).expect("no mistake");
        let global = ["debug_overlay", "pause", "screenshot"];
        let combat = [
            "ability_1",
            "ability_2",
            "ability_3",
            "ability_4",
            "next_target",
        ];
        let mut gameplay = ["interact", "jump", "look", "move", "sprint"].to_vec();
        gameplay.extend(combat);
        gameplay.sort();
        let mut known = [&global[..], &gameplay].concat();
        known.sort();
        assert!(set.actions.keys().eq(known), "{:?}", set.actions.keys());
        for (context, actions) in [("global", &global[..]), ("gameplay", &gameplay)] {
            let context = set.context(context).expect(context);
            let mut bound = Vec::new();
            for entry in &context.entries {
                assert!(!entry.bindings.is_empty(), "{}", entry.action_name);
                bound.push(entry.action_name.as_str());
            }
            bound.sort();
            assert_eq!(bound, actions);
        }
        let keys = |action: &str| -> Vec<_> {
            let mut entries = set.contexts.iter().flat_map(|context| &context.entries);
            let entry = entries.find(|entry| entry.action_name == action);
            let bindings = entry.expect(action).bindings.iter();
            bindings
                .filter_map(|binding| match binding.source {
                    InputSource::Key(key) => Some((key, binding.axis_contribution)),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(keys("jump"), [(KeyCode::Space, (0.0, 0.0))]);
        let wasd = [
            (KeyCode::KeyW, (0.0, 1.0)),
            (KeyCode::KeyS, (0.0, -1.0)),
            (KeyCode::KeyA, (-1.0, 0.0)),
            (KeyCode::KeyD, (1.0, 0.0)),
        ];
        assert_eq!(keys("move"), wasd);
    }

    #[test]
    fn a_mistake_is_told_with_its_line() {
        let action = "(value_type: Digital)";
        let entry = "(action_name: \"jump\", bindings: [])";
        let context = |entries: &str| format!("(name: \"gameplay\", entries: [{entries}])");
        let once = context(entry);
        for (actions, contexts, says) in [
            ("3".to_string(), String::new(), "2:"),
            (
                format!("{{\"jump\": {action},\n\"jump\": {action}}}"),
                String::new(),
                "3:",
            ),
            (
                "{\"jump\": (value_type: Digital, trigers: [])}".into(),
                String::new(),
                "trigers",
            ),
            (
                "{\"jump\": (value_type: Digital, triggers: [Held(duration: 0.5, duraton: 2.0)])}"
                    .into(),
                String::new(),
                "duraton",
            ),
            (
                "{}".into(),
                format!("{once}, {once}"),
                "'gameplay' is there twice",
            ),
            (
                "{}".into(),
                context(&format!("{entry}, {entry}")),
                "'jump' is there twice",
            ),
        ] {
            let text = format!("(\nactions: {actions},\ncontexts: [{contexts}])");
            let error = content_format::read::<InputActionSet>(text.as_bytes());
            let error = error.expect_err(says).to_string();
            assert!(error.contains(says), "{says}: {error}");
        }
    }
}
