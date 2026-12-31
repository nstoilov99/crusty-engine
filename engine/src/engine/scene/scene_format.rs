//! What a scene file and a prefab hold, and how it is read and written: RON, with the
//! components in the form that their descriptions give them (ADR 0008).

use glam::{Quat, Vec3};
use schema::{Data, Fields, Is, Kind, Name, Node, Schema, Step, TextError, Type, Value, Writer};
use std::collections::HashSet;
use uuid::Uuid;

use super::binary::{PREFAB, SCENE};
use super::editor_data::{self, EditorData};
use super::links::{Change, Link, Override, Part};
use crate::engine::assets::packed_tree;
use crate::engine::ecs::registry::{
    ComponentRegistry, UnknownFields, PARENT_KEY as PARENT, TYPE_FIELD as TYPE,
};

/// Top-level scene file structure
#[derive(Debug, Clone)]
pub struct SceneFile {
    pub name: String,
    pub entities: Vec<EntityData>,
    /// Not for the game.
    pub editor: EditorData,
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
    pub unknown: UnknownFields,
    /// To the prefab that it stands for. Then it has no components of its own.
    pub link: Option<Link>,
}

/// How an entity names its parent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParentData {
    /// All that the oldest files have.
    pub name: String,
    pub guid: Option<String>,
    /// Where the parent is a part of an instance: the id of that, as this file sees it. The
    /// other one is computed from it, and does not tell it once the prefab lost the part.
    pub instance: Option<String>,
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

    /// Has the ids of other entities in it, that of the parent too, be those that `new`
    /// gives for them.
    pub(super) fn change_ids(
        &mut self,
        registry: &ComponentRegistry,
        new: &dyn Fn(Uuid) -> Option<Uuid>,
    ) {
        let change = &mut |id: &mut String| {
            // A file may write an id in capitals.
            if let Some(new) = parse_id(id).and_then(new) {
                *id = new.to_string();
            }
        };
        if let Some(parent) = &mut self.parent {
            let ids = [&mut parent.guid, &mut parent.instance];
            ids.into_iter().flatten().for_each(&mut *change);
        }
        self.each_id(registry, change);
    }

    /// Calls `each` with the ids of other entities in its values, and in those of its link.
    pub(crate) fn each_id(
        &mut self,
        registry: &ComponentRegistry,
        each: &mut dyn FnMut(&mut String),
    ) {
        for (key, value) in &mut self.components {
            if let Some(component) = registry.get(key) {
                component.ty.entities(value, each);
            }
        }
        if let Some(link) = &mut self.link {
            link.entities(registry, each);
        }
    }
}

/// The version of a scene or prefab file, a whole number. Older files have
/// "1.0", which is 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FileVersion(pub u32);

impl FileVersion {
    pub const FIRST: Self = Self(1);
    /// The first with links to prefabs, and with prefabs of several entities.
    pub const LINKS: Self = Self(2);
    /// The newest that this build reads.
    pub const CURRENT: Self = Self::LINKS;

    /// That of a whole file, which may have none.
    fn read(file: &Node) -> Result<Self, String> {
        let Some(version) = file.field("version") else {
            return Ok(Self::FIRST);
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
pub(crate) fn parse_id(id: &str) -> Option<Uuid> {
    Uuid::parse_str(id).ok().filter(|id| !id.is_nil())
}

/// What is wrong with a file, and where in its text.
#[derive(Debug)]
pub(super) struct Wrong {
    at: usize,
    message: String,
}

pub(super) type Read<T> = Result<T, Wrong>;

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
        true => ("", packed_tree::read(kind, file)?),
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

/// The fields that are not `known`, for [`write_unknown`], and says that there are some.
pub(super) fn read_unknown(
    node: &Node,
    known: &[&str],
    whose: &str,
    messages: &mut Vec<String>,
) -> Read<Fields> {
    let Is::Fields { fields, .. } = &node.is else {
        return Ok(Fields::new());
    };
    let unknown = fields.iter().filter(|(key, _)| !known.contains(&&**key));
    let unknown = unknown.map(|(key, value)| {
        // In curly brackets it may be any text, and what is written here has none.
        if !schema::is_name(key) {
            return wrong(value, format!("{whose} has '{key}', which is no name"));
        }
        messages.push(format!(
            "{whose} has '{key}', which this engine does not know: it does nothing, and it stays \
             in the file"
        ));
        Ok((key.to_string().into(), schema::raw(value)))
    });
    unknown.collect()
}

pub(super) fn write_unknown(writer: &mut Writer, unknown: &Fields) {
    for (key, value) in unknown {
        writer.field(key);
        writer.value(&Kind::Text, value);
        writer.end_line();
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
        if node.field("prefab").is_some() {
            return Self::read_link(name, node, registry, messages);
        }
        let known = ["name", "guid", "components"];
        let mut unknown = UnknownFields {
            entity: read_unknown(node, &known, &format!("'{name}'"), messages)?,
            ..UnknownFields::default()
        };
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
                let (known, others) = read_parent(node, &name, messages)?;
                (parent, unknown.parent) = (Some(known), others);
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
            unknown,
            link: None,
        })
    }

    fn read_link(
        name: String,
        node: &Node,
        registry: &ComponentRegistry,
        messages: &mut Vec<String>,
    ) -> Read<Self> {
        let known = [
            "name",
            "guid",
            "prefab",
            "parent",
            "position",
            "rotation",
            "overrides",
        ];
        if let Some(node) = node.field("components") {
            let why = "is an instance of a prefab, which has changes and no 'components'";
            return wrong(node, format!("'{name}' {why}"));
        }
        let entity = read_unknown(node, &known, &format!("'{name}'"), messages)?;
        let parent = node.field("parent");
        if let Some(node) = parent.and_then(|parent| parent.field(TYPE)) {
            let why = "has a 'type' in its parent, which only a component has";
            return wrong(node, format!("'{name}' {why}"));
        }
        let parent = parent.map(|parent| read_parent(parent, &name, messages));
        let (parent, others) = parent.transpose()?.unzip();
        let overrides = match node.field("overrides") {
            Some(_) => items(node, "overrides")?,
            None => &[],
        };
        let mut link = Link {
            prefab: text(node, "prefab")?,
            position: optional::<Vec3>(node, "position")?,
            rotation: optional::<Quat>(node, "rotation")?,
            ..Link::default()
        };
        for node in overrides {
            let new = read_override(node, &name, registry, messages)?;
            let same =
                |old: &Override| (&old.at, &old.part, &old.path) == (&new.at, &new.part, &new.path);
            if link.overrides.iter().any(same) {
                return wrong(node, format!("'{name}' has two changes of one thing"));
            }
            if new.is_of_the_place() {
                let why = "an instance is there, and its name, position and rotation are its own: no change";
                return wrong(node, format!("'{name}': {why}"));
            }
            link.overrides.push(new);
        }
        Ok(Self {
            guid: optional_text(node, "guid")?,
            name,
            parent,
            components: Vec::new(),
            unknown: UnknownFields {
                entity,
                parent: others.unwrap_or_default(),
            },
            link: Some(link),
        })
    }

    fn write(&self, writer: &mut Writer, registry: &ComponentRegistry) {
        writer.open('(');
        text_field(writer, "name", &self.name);
        if let Some(guid) = &self.guid {
            optional_text_field(writer, "guid", guid);
        }
        if let Some(link) = &self.link {
            self.write_link(writer, link, registry);
            write_unknown(writer, &self.unknown.entity);
            return writer.close(')');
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
        if let Some(parent) = &self.parent {
            writer.item();
            writer.open('(');
            text_field(writer, TYPE, PARENT);
            write_parent(writer, parent, &self.unknown.parent);
            writer.close(')');
            writer.end_line();
        }
        writer.close(']');
        writer.end_line();
        write_unknown(writer, &self.unknown.entity);
        writer.close(')');
    }

    fn write_link(&self, writer: &mut Writer, link: &Link, registry: &ComponentRegistry) {
        text_field(writer, "prefab", &link.prefab);
        if let Some(parent) = &self.parent {
            writer.field("parent");
            writer.open('(');
            write_parent(writer, parent, &self.unknown.parent);
            writer.close(')');
            writer.end_line();
        }
        let place = [
            (
                "position",
                link.position.map(|it| (Vec3::kind(), it.to_value())),
            ),
            (
                "rotation",
                link.rotation.map(|it| (Quat::kind(), it.to_value())),
            ),
        ];
        for (key, value) in place {
            if let Some((kind, value)) = value {
                writer.field(key);
                writer.value(&kind, &value);
                writer.end_line();
            }
        }
        writer.field("overrides");
        writer.open('[');
        for change in &link.overrides {
            writer.item();
            write_override(writer, change, registry);
            writer.end_line();
        }
        writer.close(']');
        writer.end_line();
    }
}

/// And the fields of it that this build does not know.
fn read_parent(node: &Node, whose: &str, messages: &mut Vec<String>) -> Read<(ParentData, Fields)> {
    let known = [TYPE, "parent_name", "parent_guid", "parent_instance"];
    let unknown = read_unknown(node, &known, &format!("the parent of '{whose}'"), messages)?;
    let parent = ParentData {
        name: text(node, "parent_name")?,
        guid: optional_text(node, "parent_guid")?,
        instance: optional_text(node, "parent_instance")?,
    };
    Ok((parent, unknown))
}

fn write_parent(writer: &mut Writer, parent: &ParentData, unknown: &Fields) {
    text_field(writer, "parent_name", &parent.name);
    let ids = [
        ("parent_guid", &parent.guid),
        ("parent_instance", &parent.instance),
    ];
    for (key, id) in ids {
        if let Some(id) = id {
            optional_text_field(writer, key, id);
        }
    }
    write_unknown(writer, unknown);
}

/// The field `key`, if it is there.
fn optional<T: Data>(node: &Node, key: &str) -> Read<Option<T>> {
    let Some(node) = node.field(key) else {
        return Ok(None);
    };
    match T::from_value(&T::kind().read(node), &mut Default::default()) {
        Some(value) => Ok(Some(value)),
        None => wrong(node, format!("'{key}' is something else")),
    }
}

/// One of the steps in `path`: like `Field("scale")`, or `Name`, which has no key.
fn read_step<'n>(node: &'n Node) -> Read<(&'n str, Option<&'n str>)> {
    if let Is::Name(name) = node.is {
        return Ok((name, None));
    }
    if let Is::Items {
        name: Some(name),
        items,
    } = &node.is
    {
        if let [Node {
            is: Is::Text(key), ..
        }] = &items[..]
        {
            return Ok((name, Some(key)));
        }
    }
    wrong(node, "this is no step, like Field(\"scale\")")
}

/// More than any path has. What looks at one takes a turn for each step.
const MOST_STEPS: usize = 64;

fn read_override(
    node: &Node,
    whose: &str,
    registry: &ComponentRegistry,
    messages: &mut Vec<String>,
) -> Read<Override> {
    let Is::Fields {
        name: Some(change), ..
    } = node.is
    else {
        return wrong(node, "this is no change, like Set(…)");
    };
    if let Some(node) = node.field("value").filter(|_| change == "Remove") {
        return wrong(node, "a 'Remove' has no value");
    }
    let known = match change {
        "Remove" => &["at", "path"][..],
        _ => &["at", "path", "value"],
    };
    let unknown = read_unknown(node, known, &format!("a change of '{whose}'"), messages)?;
    for key in ["at", "path"] {
        if items(node, key)?.len() > MOST_STEPS {
            return wrong(node, format!("'{key}' has more than {MOST_STEPS} steps"));
        }
    }
    let mut at = Vec::new();
    for node in items(node, "at")? {
        match node.as_text().and_then(parse_id) {
            Some(id) => at.push(id),
            None => return wrong(node, "this is no id"),
        }
    }
    let mut steps = items(node, "path")?.iter();
    let part = match steps.next() {
        None => Part::Entity,
        Some(first) => match read_step(first)? {
            ("Name", None) => Part::Name,
            ("Component", Some(PARENT)) => {
                return wrong(first, "a part of a prefab stays below its parent");
            }
            ("Component", Some(key)) => match registry.get(key) {
                Some(known) => Part::Component(known.ty.key.clone()),
                None => Part::Component(key.to_string().into()),
            },
            _ => return wrong(first, "a path starts with Component(\"…\") or Name"),
        },
    };
    let mut path = Vec::new();
    for node in steps {
        path.push(match read_step(node)? {
            ("Field", Some(key)) => Step::Field(key.to_string().into()),
            ("Case", Some(key)) => Step::Case(key.to_string().into()),
            ("Key", Some(key)) => Step::Key(key.into()),
            (other, _) => return wrong(node, format!("'{other}' is no step")),
        });
    }
    if part == Part::Name && !path.is_empty() {
        return wrong(node, "a name has nothing in it");
    }
    let ty = match &part {
        Part::Component(key) => registry.get(key).map(|known| known.ty),
        _ => None,
    };
    if let Some(ty) = ty {
        ty.update(&mut path);
        check_end(ty, &path).or_else(|why| wrong(node, why))?;
    }
    let change = match (change, &part) {
        ("Set", Part::Name) => Change::Set(Value::Text(text(node, "value")?)),
        ("Set", Part::Component(_)) if !path.is_empty() => {
            let node = field(node, "value")?;
            let value = match ty.and_then(|ty| ty.kind_at(&path)) {
                Some(kind) => kind.read(node),
                None => Value::Raw(node.text.into()),
            };
            match (path.last(), &value) {
                (Some(Step::Case(case)), Value::Choice(other, _)) if case != other => {
                    return wrong(node, format!("this is no '{case}'"));
                }
                _ => Change::Set(value),
            }
        }
        ("Add", Part::Component(key)) if path.is_empty() => {
            let value = field(node, "value")?;
            if read_component(value, key)? != key {
                return wrong(value, format!("this is no '{key}'"));
            }
            Change::Add(match ty {
                Some(ty) => ty.read(value, TYPE),
                None => Value::Raw(value.text.into()),
            })
        }
        ("Remove", Part::Entity | Part::Component(_)) => Change::Remove,
        _ => return wrong(node, format!("'{change}' cannot be done to this")),
    };
    Ok(Override {
        at,
        part,
        path,
        change,
        unknown,
    })
}

/// What an entry of a map is goes with its key, or the change of a number would be made to
/// the object that has the name today. Nothing else ends with a case.
fn check_end(ty: &Type, path: &[Step]) -> Result<(), &'static str> {
    match path {
        [.., Step::Key(_), Step::Case(_)] => Ok(()),
        [.., Step::Case(_)] => Err("a path ends with a case only after a key"),
        [.., Step::Key(_)] => match ty.kind_at(path) {
            Some(Kind::Type(item)) if !item.cases().is_empty() => {
                Err("the key needs what it is of, like Case(\"Int\")")
            }
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

fn write_override(writer: &mut Writer, it: &Override, registry: &ComponentRegistry) {
    let known = match &it.part {
        Part::Component(key) => registry.get(key),
        _ => None,
    };
    writer.name(match it.change {
        Change::Set(_) => "Set",
        Change::Add(_) => "Add",
        Change::Remove => "Remove",
    });
    writer.open('(');
    writer.field("at");
    writer.list(&it.at, |writer, id| writer.text(&id.to_string()));
    writer.end_line();
    let first = match &it.part {
        Part::Entity => None,
        Part::Name => Some(("Name", None)),
        Part::Component(key) => Some(("Component", Some(&**key))),
    };
    let steps = it.path.iter().map(|step| match step {
        Step::Field(key) => ("Field", Some(&**key)),
        Step::Case(key) => ("Case", Some(&**key)),
        Step::Key(key) => ("Key", Some(&**key)),
        // A list is one value, so no path of an override goes into it.
        Step::Index(_) => unreachable!("an override of an item of a list"),
    });
    let steps: Vec<_> = first.into_iter().chain(steps).collect();
    writer.field("path");
    writer.list(&steps, |writer, (step, key)| {
        writer.call(step, *key);
    });
    writer.end_line();
    match (&it.change, known) {
        (Change::Remove, _) => {}
        (Change::Add(value), Some(known)) => {
            writer.field("value");
            writer.component(known.ty, value, (TYPE, &known.ty.key));
            writer.end_line();
        }
        (Change::Add(value) | Change::Set(value), known) => {
            let kind = known.and_then(|known| known.ty.kind_at(&it.path));
            writer.field("value");
            writer.value(kind.unwrap_or(&Kind::Text), value);
            writer.end_line();
        }
    }
    write_unknown(writer, &it.unknown);
    writer.close(')');
}

pub(super) fn text_field(writer: &mut Writer, key: &str, text: &str) {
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
            let known = ["version", "name", "entities", editor_data::FIELD];
            let unknown = read_unknown(node, &known, "the scene", messages)?;
            let entities = items(node, "entities")?.iter();
            let entities = entities.map(|node| EntityData::read(node, registry, messages));
            let entities = entities.collect::<Read<Vec<_>>>()?;
            report_unknown(&entities, registry, messages);
            Ok(Self {
                name: text(node, "name")?,
                entities,
                editor: EditorData::read(node, unknown, messages)?,
            })
        })
    }

    pub fn to_text(&self, registry: &ComponentRegistry) -> String {
        let mut writer = Writer::new();
        writer.open('(');
        // One without links stays as every engine can read it.
        let has_new = |it: &EntityData| {
            it.link.is_some() || it.parent.as_ref().is_some_and(|it| it.instance.is_some())
        };
        let version = match self.entities.iter().any(has_new) {
            true => FileVersion::LINKS,
            false => FileVersion::FIRST,
        };
        version.write(&mut writer);
        text_field(&mut writer, "name", &self.name);
        write_entities(&mut writer, &self.entities, registry);
        self.editor.write(&mut writer);
        writer.close(')');
        writer.finish()
    }
}

fn write_entities(writer: &mut Writer, entities: &[EntityData], registry: &ComponentRegistry) {
    writer.field("entities");
    writer.open('[');
    for entity in entities {
        writer.item();
        entity.write(writer, registry);
        writer.end_line();
    }
    writer.close(']');
    writer.end_line();
}

/// Prefab file format
#[derive(Debug, Clone)]
pub struct Prefab {
    pub name: String,
    pub description: String,
    /// The first one is the root, and all others are below it.
    pub entities: Vec<EntityData>,
    /// For the tab of the prefab. An instance has nothing of it.
    pub editor: EditorData,
}

impl Prefab {
    /// As [`SceneFile::parse`].
    pub fn parse(
        registry: &ComponentRegistry,
        file: impl AsRef<[u8]>,
        messages: &mut Vec<String>,
    ) -> Result<Self, String> {
        parse(PREFAB, file.as_ref(), |node| {
            let known = [
                "version",
                "name",
                "description",
                "template",
                "entities",
                editor_data::FIELD,
            ];
            let unknown = read_unknown(node, &known, "the prefab", messages)?;
            let entities = match node.field("template") {
                // Before version 2 it was one entity.
                Some(only) if node.field("entities").is_none() => std::slice::from_ref(only),
                Some(_) => return wrong(node, "a prefab has a 'template' or 'entities'"),
                None => items(node, "entities")?,
            };
            let entities = entities.iter();
            let mut ids = HashSet::new();
            let entities = entities.enumerate().map(|(place, node)| {
                let entity = EntityData::read(node, registry, messages)?;
                // One from its place would be that of another as soon as something is put in
                // front. No one asks for that of the root.
                match entity.id() {
                    None if place == 0 => Ok(entity),
                    Some(id) if ids.insert(id) => Ok(entity),
                    _ => wrong(node, format!("'{}' has no id of its own", entity.name)),
                }
            });
            let entities = entities.collect::<Read<Vec<_>>>()?;
            report_unknown(&entities, registry, messages);
            Ok(Self {
                name: text(node, "name")?,
                description: text(node, "description")?,
                entities,
                editor: EditorData::read(node, unknown, messages)?,
            })
        })
    }

    pub fn to_text(&self, registry: &ComponentRegistry) -> String {
        let mut writer = Writer::new();
        writer.open('(');
        FileVersion::LINKS.write(&mut writer);
        text_field(&mut writer, "name", &self.name);
        text_field(&mut writer, "description", &self.description);
        write_entities(&mut writer, &self.entities, registry);
        self.editor.write(&mut writer);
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
