//! A scene or a prefab as a package has it: the tree of its text. What each part means is
//! read from the same tree as in the editor, so it cannot be another.

use std::borrow::Cow;

use super::scene_format::check_version;
use schema::{Is, Node};
use serde::{Deserialize, Serialize};

pub(super) const SCENE: &str = "scene";
pub(super) const PREFAB: &str = "prefab";

/// A [`Node`] without its place in the text. The names are short, for each part of a file
/// has one.
#[derive(Serialize, Deserialize)]
enum Part<'a> {
    /// As it is written, for only the reader knows how wide it is.
    #[serde(rename = "0")]
    Number(&'a str),
    #[serde(rename = "t", borrow)]
    Text(Cow<'a, str>),
    #[serde(rename = "n")]
    Name(&'a str),
    #[serde(rename = "f")]
    Fields(
        #[serde(borrow)] Option<&'a str>,
        #[serde(borrow)] Vec<(Key<'a>, Part<'a>)>,
    ),
    #[serde(rename = "i")]
    Items(
        #[serde(borrow)] Option<&'a str>,
        #[serde(borrow)] Vec<Part<'a>>,
    ),
    /// A character, or a map with keys that are no text. No component that this engine knows has one.
    #[serde(rename = "o")]
    Other(&'a str),
}

/// Serde borrows a `Cow` only as a field.
#[derive(Serialize, Deserialize)]
struct Key<'a>(#[serde(borrow)] Cow<'a, str>);

impl<'a> Part<'a> {
    fn of(node: Node<'a>) -> Self {
        match node.is {
            Is::Number => Self::Number(node.text),
            Is::Text(text) => Self::Text(text),
            Is::Name(name) => Self::Name(name),
            Is::Fields { name, fields } => {
                let fields = fields.into_iter();
                let parts = fields.map(|(key, node)| (Key(key), Self::of(node)));
                Self::Fields(name, parts.collect())
            }
            Is::Items { name, items } => {
                Self::Items(name, items.into_iter().map(Self::of).collect())
            }
            Is::Other => Self::Other(node.text),
        }
    }

    fn into_node(self) -> Node<'a> {
        let (text, is) = match self {
            Self::Number(text) => (text, Is::Number),
            Self::Text(text) => ("", Is::Text(text)),
            Self::Name(name) => (name, Is::Name(name)),
            Self::Fields(name, parts) => {
                let parts = parts.into_iter();
                let fields = parts
                    .map(|(Key(key), part)| (key, part.into_node()))
                    .collect();
                ("", Is::Fields { name, fields })
            }
            Self::Items(name, parts) => {
                let items = parts.into_iter().map(Self::into_node).collect();
                ("", Is::Items { name, items })
            }
            Self::Other(text) => (text, Is::Other),
        };
        Node { text, at: 0, is }
    }
}

/// The binary form of the text of a scene, with what this engine does not know in it. That
/// does nothing in a game.
pub fn scene_to_binary(text: &[u8]) -> Result<Vec<u8>, String> {
    to_binary(SCENE, text)
}

/// As [`scene_to_binary`].
pub fn prefab_to_binary(text: &[u8]) -> Result<Vec<u8>, String> {
    to_binary(PREFAB, text)
}

fn to_binary(kind: &str, text: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(text).map_err(|e| e.to_string())?;
    let node = Node::parse(text).map_err(|e| e.to_string())?;
    // The game would refuse it.
    check_version(&node)?;
    content_format::to_binary_as(kind, &Part::of(node))
}

pub(super) fn read_binary<'a>(kind: &str, file: &'a [u8]) -> Result<Node<'a>, String> {
    content_format::read_as(kind, file).map(Part::into_node)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As no text has it, but a damaged file could.
    #[test]
    fn a_number_without_a_digit_is_no_number() {
        for number in ["", "-", "+", "0x"] {
            let node = Part::Number(number).into_node();
            assert_eq!(node.as_int(), None, "{number}");
        }
    }
}
