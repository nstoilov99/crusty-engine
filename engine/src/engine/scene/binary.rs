//! A scene or a prefab as a package has it.

use super::editor_data;
use super::scene_format::check_version;
use crate::engine::assets::packed_tree;
use schema::{Is, Node};

pub(super) const SCENE: &str = "scene";
pub(super) const PREFAB: &str = "prefab";

/// The binary form of the text of a scene, with what this engine does not know in it, which
/// does nothing in a game, and without [what is for the editor](super::EditorData).
pub fn scene_to_binary(text: &[u8]) -> Result<Vec<u8>, String> {
    to_binary(SCENE, text)
}

/// As [`scene_to_binary`].
pub fn prefab_to_binary(text: &[u8]) -> Result<Vec<u8>, String> {
    to_binary(PREFAB, text)
}

fn to_binary(kind: &str, text: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(text).map_err(|e| e.to_string())?;
    let mut node = Node::parse(text).map_err(|e| e.to_string())?;
    if let Is::Fields { fields, .. } = &mut node.is {
        fields.retain(|(key, _)| key != editor_data::FIELD);
    }
    // The game would refuse it.
    check_version(&node)?;
    packed_tree::to_binary(kind, node)
}
