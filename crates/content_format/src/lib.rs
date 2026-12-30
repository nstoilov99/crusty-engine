//! The two forms of a content file that is not a picture, a mesh or a sound: RON, which
//! the editor saves and Git keeps, and binary, which a package has. Both are written
//! and read through the same serde types, and a reader takes either.
//!
//! The binary form is MessagePack with the names of the fields, behind a header with its
//! version and the kind of the file. So a field with a default can be left out in both.

use serde::{de::DeserializeOwned, Deserialize, Serialize};

/// What a file holds.
pub trait Content: Serialize + DeserializeOwned {
    /// For the header, such as `scene`. Two kinds have two names.
    const KIND: &'static str;
}

/// No text starts like this.
const MAGIC: &[u8] = b"\0CRC";
/// Of the header and the way in which values are written. What is in a file has a version
/// of its own, if it needs one.
const VERSION: u8 = 1;

/// The binary form.
pub fn to_binary<T: Content>(content: &T) -> Result<Vec<u8>, String> {
    to_binary_as(T::KIND, content)
}

/// [`to_binary`] for a kind whose text is not read with serde.
pub fn to_binary_as(kind: &str, content: &impl Serialize) -> Result<Vec<u8>, String> {
    let kind = kind.as_bytes();
    let length = u8::try_from(kind.len()).map_err(|e| e.to_string())?;
    let mut bytes = [MAGIC, &[VERSION, length], kind].concat();
    // As in RON, an id is text. Some types read one through a value of any type, which
    // does not know in what form it was written.
    let mut to = rmp_serde::Serializer::new(&mut bytes)
        .with_struct_map()
        .with_human_readable();
    content.serialize(&mut to).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Reads either form.
pub fn read<T: Content>(bytes: &[u8]) -> Result<T, String> {
    read_as(T::KIND, bytes)
}

/// [`read`] for a `T` that is no [`Content`] itself: it borrows from the file, or has only
/// some of its fields.
pub fn read_as<'a, T: Deserialize<'a>>(kind: &str, bytes: &'a [u8]) -> Result<T, String> {
    if let Some((found, _)) = split(bytes)? {
        if found != kind.as_bytes() {
            let found = String::from_utf8_lossy(found);
            return Err(format!("it is a {found}, and not a {kind}"));
        }
    }
    read_part(bytes)
}

/// Reads some fields of either form, of whatever kind: for a version, which is looked at
/// before the rest.
pub fn read_part<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, String> {
    match split(bytes)? {
        None => ron::de::from_bytes(bytes).map_err(|e| e.to_string()),
        Some((_, values)) => {
            let mut from = rmp_serde::Deserializer::from_read_ref(values).with_human_readable();
            T::deserialize(&mut from).map_err(|e| e.to_string())
        }
    }
}

/// Whether this is the binary form, whatever its version.
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// The kind and the values of the binary form. `None` for text.
fn split(bytes: &[u8]) -> Result<Option<(&[u8], &[u8])>, String> {
    let Some(rest) = bytes.strip_prefix(MAGIC) else {
        return Ok(None);
    };
    let cut = || "it is cut off".to_string();
    let (version, rest) = rest.split_first().ok_or_else(cut)?;
    if *version != VERSION {
        return Err(format!(
            "it has version {version} of the binary form, and this program reads version {VERSION}: make the package again"
        ));
    }
    let (length, rest) = rest.split_first().ok_or_else(cut)?;
    let both = rest.split_at_checked(usize::from(*length));
    both.map(Some).ok_or_else(cut)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Lamp {
        name: String,
        #[serde(default)]
        watts: Option<f32>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shades: Vec<Shade>,
    }

    /// As the components of a scene are.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "type")]
    enum Shade {
        Bare,
        Round { size: (f32, f32), any: ron::Value },
    }

    impl Content for Lamp {
        const KIND: &'static str = "lamp";
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Chair {
        name: String,
    }

    impl Content for Chair {
        const KIND: &'static str = "chair";
    }

    const TEXT: &str = r#"(name: "a", watts: Some(0.1), shades: [
        (type: "Bare"),
        (type: "Round", size: (1.0, -0.0), any: {"a": [1, 2.5, "x", true]}),
    ])"#;

    #[test]
    fn both_forms_give_the_same() {
        for text in [TEXT, r#"(name: "b")"#] {
            let lamp: Lamp = read(text.as_bytes()).expect("the text");
            let binary = to_binary(&lamp).expect("written");
            assert!(is_binary(&binary) && !is_binary(text.as_bytes()));
            assert_eq!(read::<Lamp>(&binary).expect("the binary form"), lamp);
        }
    }

    #[test]
    fn what_is_no_such_file_is_refused() {
        let chair = to_binary(&Chair { name: "c".into() }).expect("written");
        let error = read::<Lamp>(&chair).expect_err("another kind");
        assert_eq!(error, "it is a chair, and not a lamp");
        // A version is asked of any kind.
        assert_eq!(read_part::<Chair>(&chair).expect("read").name, "c");

        let mut newer = chair.clone();
        newer[MAGIC.len()] = VERSION + 1;
        let error = read::<Chair>(&newer).expect_err("another version");
        assert!(error.contains("version 2"), "{error}");
        for length in MAGIC.len()..chair.len() {
            assert!(read::<Chair>(&chair[..length]).is_err(), "{length}");
        }
        assert!(read::<Chair>(b"(nam").is_err() && read::<Chair>(b"\xff").is_err());
    }
}
