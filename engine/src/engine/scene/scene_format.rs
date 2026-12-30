//! What a scene file and a prefab hold, and how it is read and written: RON, with the
//! components in the form that their descriptions give them (ADR 0008).

use schema::{Is, Kind, Name, Node, Schema, TextError, Value, Writer};
use uuid::Uuid;

use super::binary::{read_binary, PREFAB, SCENE};
use crate::engine::ecs::registry::{ComponentRegistry, PARENT_KEY as PARENT, TYPE_FIELD as TYPE};

/// Top-level scene file structure
#[derive(Debug, Clone)]
pub struct SceneFile {
    pub name: String,
    pub entities: Vec<EntityData>,
}

/// An entity as a file has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EntityData {
    pub name: String,
    pub guid: Option<String>,
    pub parent: Option<ParentData>,
    /// By their keys, no two with the same. One that nobody knows is its source
    /// text. Any other needs its key in the registry that writes the file.
    pub components: Vec<(Name, Value)>,
}

/// How an entity names its parent.
#[derive(Debug, Clone, PartialEq)]
pub struct ParentData {
    /// All that the oldest files have.
    pub name: String,
    pub guid: Option<String>,
}

impl EntityData {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn with_id(mut self, id: impl ToString) -> Self {
        self.guid = Some(id.to_string());
        self
    }

    /// Gives it `component`, in place of one of that type, which has to be in the
    /// registry that writes the file.
    pub fn with<T: Schema>(mut self, component: &T) -> Self {
        let (key, value) = (&T::describe().key, component.to_value());
        match self.component_mut(key) {
            Some(old) => *old = value,
            None => self.components.push((key.clone(), value)),
        }
        self
    }

    pub fn component(&self, key: &str) -> Option<&Value> {
        let mut components = self.components.iter();
        components.find(|(k, _)| k == key).map(|(_, value)| value)
    }

    pub fn component_mut(&mut self, key: &str) -> Option<&mut Value> {
        let mut components = self.components.iter_mut();
        components.find(|(k, _)| k == key).map(|(_, value)| value)
    }

    /// Its component of this type, without what Rust has no place for.
    pub fn get<T: Schema>(&self) -> Option<T> {
        T::from_value(self.component(&T::describe().key)?, &mut Default::default())
    }

    /// None if the file has none, or nobody's.
    pub fn id(&self) -> Option<Uuid> {
        parse_id(self.guid.as_deref()?)
    }
}

/// The version of a scene or prefab file, a whole number. Older files have
/// "1.0", which is 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FileVersion(pub u32);

impl FileVersion {
    /// What this build writes, and the newest that it reads.
    pub const CURRENT: Self = Self(1);

    /// That of a whole file, which may have none.
    fn read(file: &Node) -> Result<Self, String> {
        let Some(version) = file.field("version") else {
            return Ok(Self::CURRENT);
        };
        let number = match &version.is {
            // "1.0" is what the first files have.
            Is::Text(text) => text.strip_suffix(".0").unwrap_or(text).parse().ok(),
            _ => version.as_int(),
        };
        match number {
            // One that does not fit is newer, whatever it is.
            Some(number @ 0..) => Ok(Self(u32::try_from(number).unwrap_or(u32::MAX))),
            _ => Err(format!("{} is no version, like 1", version.text)),
        }
    }

    /// An error if it is that of a newer build.
    fn check(self) -> Result<(), String> {
        let (Self(found), Self(known)) = (self, Self::CURRENT);
        if found > known {
            return Err(format!(
                "it was saved by a newer engine: it has version {found}, and this one reads up to {known}"
            ));
        }
        Ok(())
    }

    fn write(self, writer: &mut Writer) {
        writer.field("version");
        writer.number(self.0);
        writer.end_line();
    }
}

/// The nil id is nobody's: a lost parent without an id is written with it.
pub(super) fn parse_id(id: &str) -> Option<Uuid> {
    Uuid::parse_str(id).ok().filter(|id| !id.is_nil())
}

/// What is wrong with a file, and where in its text.
struct Wrong {
    at: usize,
    message: String,
}

type Read<T> = Result<T, Wrong>;

fn wrong<T>(node: &Node, message: impl Into<String>) -> Read<T> {
    let message = message.into();
    let at = node.at;
    Err(Wrong { at, message })
}

/// Before the rest is read: a newer file may have what this build has no name for.
pub(super) fn check_version(file: &Node) -> Result<(), String> {
    FileVersion::read(file)?.check()
}

/// Reads the whole of `file`, text or binary, with `read`.
fn parse<T>(kind: &str, file: &[u8], read: impl FnOnce(&Node) -> Read<T>) -> Result<T, String> {
    // What is wrong with the binary form has no place in a text.
    let (text, node) = match content_format::is_binary(file) {
        true => ("", read_binary(kind, file)?),
        false => {
            let text = std::str::from_utf8(file).map_err(|error| error.to_string())?;
            (text, Node::parse(text).map_err(|error| error.to_string())?)
        }
    };
    check_version(&node)?;
    read(&node).map_err(|Wrong { at, message }| TextError::new(text, at, message).to_string())
}

/// The field `key`, which has to be there.
fn field<'n, 'a>(node: &'n Node<'a>, key: &str) -> Read<&'n Node<'a>> {
    match node.field(key) {
        Some(value) => Ok(value),
        None => wrong(node, format!("'{key}' is missing here")),
    }
}

fn text(node: &Node, key: &str) -> Read<String> {
    let value = field(node, key)?;
    match value.unwrapped().as_text() {
        Some(text) => Ok(text.to_string()),
        None => wrong(value, format!("'{key}' is no text")),
    }
}

fn optional_text(node: &Node, key: &str) -> Read<Option<String>> {
    match node.field(key) {
        None => Ok(None),
        Some(value) if value.is == Is::Name("None") => Ok(None),
        Some(_) => text(node, key).map(Some),
    }
}

fn items<'n, 'a>(node: &'n Node<'a>, key: &str) -> Read<&'n [Node<'a>]> {
    let value = field(node, key)?;
    match &value.is {
        Is::Items { name: None, items } => Ok(items),
        _ => wrong(value, format!("'{key}' is no list")),
    }
}

/// Says that the file has fields that are lost when it is saved.
fn report_others(node: &Node, known: &[&str], whose: &str, messages: &mut Vec<String>) {
    let Is::Fields { fields, .. } = &node.is else {
        return;
    };
    for (key, _) in fields.iter().filter(|(key, _)| !known.contains(&&**key)) {
        messages.push(format!(
            "{whose} has '{key}', which this engine does not know: it is gone when this is saved"
        ));
    }
}

fn read_component<'n>(node: &'n Node, whose: &str) -> Read<&'n str> {
    match node.field(TYPE).and_then(Node::as_text) {
        Some(key) => Ok(key),
        None => wrong(
            node,
            format!("'{whose}' has a component without its 'type'"),
        ),
    }
}

impl EntityData {
    fn read(node: &Node, registry: &ComponentRegistry, messages: &mut Vec<String>) -> Read<Self> {
        let name = text(node, "name")?;
        let known = ["name", "guid", "components"];
        report_others(node, &known, &format!("'{name}'"), messages);
        let (mut parent, mut components) = (None, Vec::<(Name, Value)>::new());
        for node in items(node, "components")? {
            let key = read_component(node, &name)?;
            let is_twice = match key {
                PARENT => parent.is_some(),
                key => components.iter().any(|(other, _)| other == key),
            };
            if is_twice {
                return wrong(node, format!("'{name}' has the component '{key}' twice"));
            }
            if key == PARENT {
                let known = [TYPE, "parent_name", "parent_guid"];
                report_others(node, &known, &format!("the parent of '{name}'"), messages);
                parent = Some(ParentData {
                    name: text(node, "parent_name")?,
                    guid: optional_text(node, "parent_guid")?,
                });
                continue;
            }
            components.push(match registry.get(key) {
                Some(component) => (component.ty.key.clone(), component.ty.read(node, TYPE)),
                None => (key.to_string().into(), Value::Raw(node.text.into())),
            });
        }
        Ok(Self {
            guid: optional_text(node, "guid")?,
            name,
            parent,
            components,
        })
    }

    fn write(&self, writer: &mut Writer, registry: &ComponentRegistry) {
        writer.open('(');
        text_field(writer, "name", &self.name);
        if let Some(guid) = &self.guid {
            optional_text_field(writer, "guid", guid);
        }
        writer.field("components");
        writer.open('[');
        for (key, value) in &self.components {
            writer.item();
            match registry.get(key) {
                Some(component) => writer.component(component.ty, value, (TYPE, key)),
                None => match value {
                    Value::Raw(_) => writer.value(&Kind::Text, value),
                    // Written as nothing, its data would be lost.
                    _ => panic!(
                        "the component '{key}' of '{}' is written without its registry",
                        self.name
                    ),
                },
            }
            writer.end_line();
        }
        if let Some(ParentData { name, guid }) = &self.parent {
            writer.item();
            writer.open('(');
            text_field(writer, TYPE, PARENT);
            text_field(writer, "parent_name", name);
            if let Some(guid) = guid {
                optional_text_field(writer, "parent_guid", guid);
            }
            writer.close(')');
            writer.end_line();
        }
        writer.close(']');
        writer.end_line();
        writer.close(')');
    }
}

fn text_field(writer: &mut Writer, key: &str, text: &str) {
    writer.field(key);
    writer.text(text);
    writer.end_line();
}

fn optional_text_field(writer: &mut Writer, key: &str, text: &str) {
    writer.field(key);
    writer.some(|writer| writer.text(text));
    writer.end_line();
}

impl SceneFile {
    /// Reads a scene file, text or binary. `messages` gets what the user should know of
    /// it.
    pub fn parse(
        registry: &ComponentRegistry,
        file: impl AsRef<[u8]>,
        messages: &mut Vec<String>,
    ) -> Result<Self, String> {
        parse(SCENE, file.as_ref(), |node| {
            let known = ["version", "name", "entities"];
            report_others(node, &known, "the scene", messages);
            let entities = items(node, "entities")?.iter();
            let entities = entities.map(|node| EntityData::read(node, registry, messages));
            let entities = entities.collect::<Read<Vec<_>>>()?;
            report_unknown(&entities, registry, messages);
            Ok(Self {
                name: text(node, "name")?,
                entities,
            })
        })
    }

    pub fn to_text(&self, registry: &ComponentRegistry) -> String {
        let mut writer = Writer::new();
        writer.open('(');
        FileVersion::CURRENT.write(&mut writer);
        text_field(&mut writer, "name", &self.name);
        writer.field("entities");
        writer.open('[');
        for entity in &self.entities {
            writer.item();
            entity.write(&mut writer, registry);
            writer.end_line();
        }
        writer.close(']');
        writer.end_line();
        writer.close(')');
        writer.finish()
    }
}

/// Prefab file format
#[derive(Debug, Clone)]
pub struct Prefab {
    pub name: String,
    pub description: String,
    pub template: EntityData,
}

impl Prefab {
    /// As [`SceneFile::parse`].
    pub fn parse(
        registry: &ComponentRegistry,
        file: impl AsRef<[u8]>,
        messages: &mut Vec<String>,
    ) -> Result<Self, String> {
        parse(PREFAB, file.as_ref(), |node| {
            let known = ["version", "name", "description", "template"];
            report_others(node, &known, "the prefab", messages);
            let template = EntityData::read(field(node, "template")?, registry, messages)?;
            report_unknown(std::slice::from_ref(&template), registry, messages);
            Ok(Self {
                name: text(node, "name")?,
                description: text(node, "description")?,
                template,
            })
        })
    }

    pub fn to_text(&self, registry: &ComponentRegistry) -> String {
        let mut writer = Writer::new();
        writer.open('(');
        FileVersion::CURRENT.write(&mut writer);
        text_field(&mut writer, "name", &self.name);
        text_field(&mut writer, "description", &self.description);
        writer.field("template");
        self.template.write(&mut writer, registry);
        writer.end_line();
        writer.close(')');
        writer.finish()
    }
}

/// Says what is not known in the components, once for each kind of it.
fn report_unknown(
    entities: &[EntityData],
    registry: &ComponentRegistry,
    messages: &mut Vec<String>,
) {
    const NOTHING: &str = "it does nothing";
    const STAND_IN: &str = "a default or nothing stands in for it";
    // What, what becomes of it, the first entity that has it, and how many others do.
    let mut found: Vec<(String, &str, &str, usize)> = Vec::new();
    for entity in entities {
        let mut note =
            |what: String, effect| match found.iter_mut().find(|(other, ..)| *other == what) {
                Some((.., others)) => *others += 1,
                None => found.push((what, effect, &entity.name, 0)),
            };
        for (key, value) in &entity.components {
            let component = registry.get(key);
            let fields = component.and_then(|known| Some((known.ty, known.unknown_in(value)?)));
            let Some((ty, fields)) = fields else {
                note(format!("the component '{key}'"), NOTHING);
                continue;
            };
            for field in fields {
                let is_known = ty.fields().iter().any(|known| known.key == field);
                let effect = if is_known { STAND_IN } else { NOTHING };
                note(format!("what '{field}' in a '{key}' says"), effect);
            }
        }
    }
    for (what, effect, first, others) in found {
        let whose = match others {
            0 => format!("'{first}' has it"),
            1 => format!("'{first}' and another one have it"),
            _ => format!("'{first}' and {others} others have it"),
        };
        messages.push(format!(
            "this engine does not know {what} ({whose}): {effect}, and it stays in the file"
        ));
    }
}
