//! The binary form of a file whose text is read as a tree, and not with serde: a scene, a
//! prefab, a table. A package has the same tree, so what each part means is read in one way
//! and cannot be another.

use std::borrow::Cow;
use std::collections::HashSet;

use schema::{Is, Node};
use serde::{Deserialize, Serialize};

pub fn to_binary(kind: &str, tree: Node) -> Result<Vec<u8>, String> {
    content_format::to_binary_as(kind, &Part::of(tree))
}

pub fn read<'a>(kind: &str, file: &'a [u8]) -> Result<Node<'a>, String> {
    content_format::read_as::<Part>(kind, file)?.into_node()
}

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
    /// A character, or a map with keys that are no text. No type that this engine knows has one.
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

    /// An error if two fields have one name, which no text has.
    fn into_node(self) -> Result<Node<'a>, String> {
        let (text, is) = match self {
            Self::Number(text) => (text, Is::Number),
            Self::Text(text) => ("", Is::Text(text)),
            Self::Name(name) => (name, Is::Name(name)),
            Self::Fields(name, parts) => {
                let mut keys = HashSet::new();
                if let Some((Key(key), _)) = parts.iter().find(|(Key(key), _)| !keys.insert(key)) {
                    return Err(format!("'{key}' is there twice"));
                }
                let fields = parts.into_iter();
                let fields = fields.map(|(Key(key), part)| Ok((key, part.into_node()?)));
                let fields = fields.collect::<Result<_, String>>()?;
                ("", Is::Fields { name, fields })
            }
            Self::Items(name, parts) => {
                let items = parts
                    .into_iter()
                    .map(Self::into_node)
                    .collect::<Result<_, _>>()?;
                ("", Is::Items { name, items })
            }
            Self::Other(text) => (text, Is::Other),
        };
        Ok(Node { text, at: 0, is })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As no text has it, but a damaged file could.
    #[test]
    fn a_number_without_a_digit_is_no_number() {
        for number in ["", "-", "+", "0x"] {
            let node = Part::Number(number).into_node().expect("a node");
            assert_eq!(node.as_int(), None, "{number}");
        }
    }

    #[test]
    fn two_fields_of_one_name_are_an_error() {
        let field = |key: &'static str| (Key(key.into()), Part::Number("1"));
        let file = |keys: [&'static str; 2]| {
            let fields = Part::Fields(None, keys.map(field).into());
            content_format::to_binary_as("table", &Part::Items(None, vec![fields]))
        };
        let read = |file: Vec<u8>| read("table", &file).map(|_| ());
        assert_eq!(read(file(["a", "b"]).expect("written")), Ok(()));
        let error = read(file(["a", "a"]).expect("written"));
        assert_eq!(error, Err("'a' is there twice".to_string()));
    }
}
