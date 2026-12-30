//! Tables: files with rows of one Rust struct, which hold the numbers of the game (ADR
//! 0008, decision 15). Reading, checking, writing and the hash are here, the same for
//! the game, the server module, the editor and the tools.
//!
//! ```ron
//! (
//!     table: "Ability",
//!     version: 1,
//!     rows: {
//!         "strike": (
//!             name: "Strike",
//!         ),
//!     },
//! )
//! ```

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, LazyLock};

use schema::{Choice, Field, Is, Kept, Kind, Name, New, Node, Schema, Shape, Step, Type};
use schema::{Value, Writer};

use crate::hash::fnv1a_64;

/// All tables that there are.
pub fn types() -> &'static [TableType] {
    static TYPES: LazyLock<Vec<TableType>> =
        LazyLock::new(|| vec![TableType::of::<crate::combat::Ability>()]);
    &TYPES
}

/// A row of a table. Its fields are flat: numbers, texts, `bool`, choices whose cases have
/// no fields, and an `Option` of one of these. The limits of their descriptions hold.
///
/// A file must have each field, so that no number is forgotten. For a new field, either
/// give it `#[schema(missing = …)]`, which is what the older files mean then, or write it
/// into them.
pub trait TableRow: Schema + 'static {
    /// Where the file is in the content folder.
    const PATH: &'static str;
    /// Goes up when an older program would read the new files and take them for something
    /// else than they mean. It refuses them then. An older file is brought to the new form
    /// by `#[schema(upgrade = …)]`, which knows it by its fields and leaves a new one as
    /// it is: it sees each row at each read.
    const VERSION: u32 = 1;
    /// A data asset: always exactly one row, of settings that there are only once.
    const IS_ASSET: bool = false;

    /// What the descriptions of the fields cannot say, of single rows and of all together.
    /// Each row is right on its own by them.
    fn check(rows: &BTreeMap<String, Self>) -> Vec<Mistake> {
        let _ = rows;
        Vec::new()
    }
}

/// A [`TableRow`] for those who do not know its Rust type.
#[derive(Clone)]
pub struct TableType {
    pub row: &'static Arc<Type>,
    pub path: &'static str,
    pub version: u32,
    pub is_asset: bool,
    check: fn(&Table) -> Vec<Mistake>,
}

impl TableType {
    /// Panics for a struct whose fields a table cannot have.
    pub fn of<R: TableRow>() -> Self {
        let row = R::describe();
        assert!(
            matches!(row.shape, Shape::Struct(_)),
            "only a struct is a row, and not {}",
            row.key
        );
        for field in row.fields() {
            let is_flat = is_flat(inner_kind(&field.kind)) && !field.transient;
            // One without quotes, or what is written could not be read.
            let is_written = schema::is_name(&field.key);
            assert!(
                is_flat && is_written,
                "no table can have {}.{}",
                row.key,
                field.key
            );
        }
        Self {
            row,
            path: R::PATH,
            version: R::VERSION,
            is_asset: R::IS_ASSET,
            check: |table| match table.typed::<R>() {
                Ok(rows) => R::check(&rows),
                Err(mistakes) => mistakes,
            },
        }
    }
}

/// The kind of what is there, if it may be missing.
pub fn inner_kind(kind: &Kind) -> &Kind {
    match kind {
        Kind::Optional(kind) => kind,
        kind => kind,
    }
}

fn is_flat(kind: &Kind) -> bool {
    match kind {
        // It has another size on the server.
        Kind::Int(schema::IntType::Usize) => false,
        Kind::Bool | Kind::Int(_) | Kind::F32 | Kind::Angle(_) | Kind::Text => true,
        kind => choice(kind).is_some_and(|it| it.cases.iter().all(|case| case.fields.is_empty())),
    }
}

fn choice(kind: &Kind) -> Option<&Choice> {
    match kind {
        Kind::Type(ty) => match &ty.shape {
            Shape::Choice(choice) => Some(choice),
            Shape::Struct(_) => None,
        },
        _ => None,
    }
}

/// What is wrong with a table, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistake {
    /// The key of the row.
    pub row: Option<String>,
    pub field: Option<Name>,
    /// Line and column, from 1. `None` for what was not read from a text.
    pub place: Option<(usize, usize)>,
    pub message: String,
}

impl Mistake {
    /// For a [`TableRow::check`], which knows no place.
    pub fn new(row: &str, field: Option<&'static str>, message: impl Into<String>) -> Self {
        Self::at(Some(row), field.map(Name::from).as_ref(), message)
    }

    /// One of the table and not of a row.
    pub fn whole(message: impl Into<String>) -> Self {
        Self::at(None, None, message)
    }

    /// Of a field that this program does not know, where that is one.
    pub fn unknown(row: &str, field: &str) -> Self {
        let field = field.to_string().into();
        Self::at(
            Some(row),
            Some(&field),
            "this program does not know the field",
        )
    }

    fn at(row: Option<&str>, field: Option<&Name>, message: impl Into<String>) -> Self {
        Self {
            row: row.map(String::from),
            field: field.cloned(),
            place: None,
            message: message.into(),
        }
    }
}

impl fmt::Display for Mistake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some((line, column)) = self.place {
            write!(f, "line {line}, column {column}: ")?;
        }
        match (&self.row, &self.field) {
            (Some(row), Some(field)) => write!(f, "{row}, {field}: ")?,
            (Some(row), None) => write!(f, "{row}: ")?,
            _ => {}
        }
        f.write_str(&self.message)
    }
}

impl std::error::Error for Mistake {}

/// What a file has, with its mistakes and with what this program does not know: a save
/// writes both back. Only a [`CheckedTable`] is for the game.
#[derive(Clone)]
pub struct Table {
    ty: TableType,
    /// In the order of the file.
    rows: Vec<(String, Value)>,
}

/// The place of each row and each of its fields in the text, in bytes.
type Places = HashMap<(String, Option<Name>), usize>;

impl Table {
    /// Reads a text, and finds all that is wrong with it. One that is no RON, or no table
    /// of one of `types`, has a single mistake and nothing else.
    pub fn parse(text: &str, types: &[TableType]) -> Result<(Self, Vec<Mistake>), Mistake> {
        let node = Node::parse(text).map_err(|error| Mistake {
            place: Some((error.line, error.column)),
            ..Mistake::at(None, None, error.message)
        })?;
        let line_ends: Vec<_> = text.match_indices('\n').map(|(at, _)| at).collect();
        Self::read(&node, types, |at| {
            let line = line_ends.partition_point(|end| *end < at);
            let start = line.checked_sub(1).map_or(0, |line| line_ends[line] + 1);
            Some((line + 1, text[start..at].chars().count() + 1))
        })
    }

    /// As [`parse`](Self::parse), of the tree that a package has. No mistake has a place.
    pub fn from_node(node: &Node, types: &[TableType]) -> Result<(Self, Vec<Mistake>), Mistake> {
        Self::read(node, types, |_| None)
    }

    fn read(
        node: &Node,
        types: &[TableType],
        place: impl Fn(usize) -> Option<(usize, usize)>,
    ) -> Result<(Self, Vec<Mistake>), Mistake> {
        let wrong = |at, message: String| Mistake {
            place: place(at),
            ..Mistake::at(None, None, message)
        };
        if fields_in(node, '(').is_none() {
            let message = "this is no table: a table stands in round brackets";
            return Err(wrong(node.at, message.into()));
        }
        let part = |key: &str| {
            node.field(key)
                .ok_or_else(|| wrong(node.at, format!("this is no table: it has no '{key}'")))
        };
        let (table, version, rows) = (part("table")?, part("version")?, part("rows")?);
        let key = table.as_text();
        let ty = types.iter().find(|ty| key == Some(&ty.row.key));
        let ty = ty.ok_or_else(|| {
            let known: Vec<_> = types.iter().map(|ty| &*ty.row.key).collect();
            let key = key.unwrap_or(table.text);
            let message = format!(
                "no table is called '{key}': there is \"{}\"",
                known.join("\", \"")
            );
            wrong(table.at, message)
        })?;
        match version.as_int() {
            Some(found) if found > ty.version.into() => {
                let message = format!(
                    "it has version {found}, and this program knows version {}: it needs a newer program",
                    ty.version
                );
                return Err(wrong(version.at, message));
            }
            Some(1..) => {}
            _ => return Err(wrong(version.at, "the version is a number from 1".into())),
        }
        let found = fields_in(rows, '{').ok_or_else(|| {
            let message = "the rows stand in curly brackets, each with its key in quotes";
            wrong(rows.at, message.into())
        })?;

        let known = ["table", "version", "rows"];
        let mut parts = fields_in(node, '(').into_iter().flatten();
        // A save would lose it.
        if let Some((key, node)) = parts.find(|(key, _)| !known.contains(&&**key)) {
            return Err(wrong(node.at, format!("a table has no '{key}'")));
        }

        let mut mistakes = Vec::new();
        let mut places = Places::new();
        let row = |(key, node): &(Cow<str>, Node)| {
            let key = String::from(&**key);
            let value = read_row(ty.row, &key, node, &mut places);
            (key, value)
        };
        let table = Self {
            ty: ty.clone(),
            rows: found.iter().map(row).collect(),
        };
        for mut mistake in table.mistakes() {
            let row = mistake.row.clone().unwrap_or_default();
            let whole = (row, None);
            // A field that is missing is nowhere.
            let at = places.get(&(whole.0.clone(), mistake.field.clone()));
            mistake.place = at.or(places.get(&whole)).and_then(|at| place(*at));
            mistakes.push(mistake);
        }
        // Those of a package have no place, and stay as they are.
        mistakes.sort_by_key(|mistake| mistake.place);
        Ok((table, mistakes))
    }

    /// A table of `rows`, such as those that somebody sends to the server.
    pub fn of<R: TableRow>(rows: &BTreeMap<String, R>) -> Self {
        let rows = rows.iter().map(|(key, row)| (key.clone(), row.to_value()));
        Self {
            ty: TableType::of::<R>(),
            rows: rows.collect(),
        }
    }

    /// The same for values, in this order. An error if two have one key.
    pub fn of_rows(ty: TableType, rows: Vec<(String, Value)>) -> Result<Self, Mistake> {
        let mut keys = HashSet::new();
        if let Some((key, _)) = rows.iter().find(|(key, _)| !keys.insert(&**key)) {
            return Err(Mistake::at(Some(key), None, "the key is there twice"));
        }
        Ok(Self { ty, rows })
    }

    pub fn ty(&self) -> &TableType {
        &self.ty
    }

    /// The rows by their keys, in the order of the file.
    pub fn rows(&self) -> &[(String, Value)] {
        &self.rows
    }

    /// Gives a field another value. Returns what it had. An error if there is no such row or
    /// field, or if the field is of another kind.
    pub fn set(&mut self, row: &str, field: &str, value: Value) -> Result<Option<Value>, Mistake> {
        let known = self.ty.row.fields();
        let at = known.iter().position(|it| it.key == field);
        let name = Name::from(field.to_string());
        let wrong = |message: String| Mistake::at(Some(row), Some(&name), message);
        let at = at.ok_or_else(|| wrong("there is no such field".into()))?;
        let kind = &known[at].kind;
        if !kind.is_of(&value) || matches!(value, Value::Raw(_)) {
            return Err(wrong(format!("it has to be {}", describe_kind(kind))));
        }
        let found = self.rows.iter_mut().find(|(key, _)| key == row);
        let (_, held) =
            found.ok_or_else(|| Mistake::at(Some(row), None, "there is no such row"))?;
        let old = held.field(field).cloned();
        // One that was missing comes where the description has it.
        let is_before = |key: &&Name| known[..at].iter().any(|it| it.key == **key);
        let keys = held.fields().into_iter().flatten().map(|(key, _)| key);
        let before = keys.filter(|key| !is_before(key)).cloned().collect();
        let step = Step::Field(known[at].key.clone());
        match held.change(&[step], New::Value { value, before }) {
            true => Ok(old),
            false => Err(wrong("the row has no fields".into())),
        }
    }

    /// Puts a row in, instead of the one with this key if there is one, or else at the place
    /// `at`. With `None` the row goes. Returns what was there. A key that no row can have
    /// ([`is_key`]) is a mistake then, as in a file.
    pub fn put_row(&mut self, at: usize, key: &str, value: Option<Value>) -> Option<Value> {
        let found = self.rows.iter().position(|(it, _)| it == key);
        match (found, value) {
            (Some(found), Some(value)) => Some(std::mem::replace(&mut self.rows[found].1, value)),
            (Some(found), None) => Some(self.rows.remove(found).1),
            (None, None) => None,
            (None, Some(value)) => {
                let at = at.min(self.rows.len());
                self.rows.insert(at, (key.into(), value));
                None
            }
        }
    }

    /// A row as a new one is.
    pub fn new_row(&self) -> Value {
        let fields = self.ty.row.fields().iter();
        Value::Struct(
            fields
                .map(|field| (field.key.clone(), field.default.clone()))
                .collect(),
        )
    }

    /// The fields that this program does not know, each with its row. They are kept, and
    /// the game goes without them: one can be a known field that is written wrong.
    pub fn unknown_fields(&self) -> impl Iterator<Item = (&str, &str)> {
        self.rows.iter().flat_map(|(row, value)| {
            let fields = value.fields().into_iter().flatten();
            let unknown = fields.filter(|(key, _)| !self.knows(key));
            unknown.map(|(key, _)| (&**row, &**key))
        })
    }

    fn knows(&self, key: &str) -> bool {
        self.ty.row.fields().iter().any(|field| field.key == key)
    }

    /// All that is wrong with the rows.
    pub fn mistakes(&self) -> Vec<Mistake> {
        let mut mistakes = Vec::new();
        if self.ty.is_asset && self.rows.len() != 1 {
            let message = format!("it has {} rows, and has to have one", self.rows.len());
            mistakes.push(Mistake::at(None, None, message));
        }
        for (key, value) in &self.rows {
            if !is_key(key) {
                mistakes.push(Mistake::at(Some(key), None, WRONG_KEY));
            }
            check_row(self.ty.row.fields(), key, value, &mut mistakes);
        }
        if mistakes.is_empty() {
            mistakes = (self.ty.check)(self);
        }
        mistakes
    }

    /// For the game and for the server. With all mistakes, if there is one.
    pub fn checked(self) -> Result<CheckedTable, Vec<Mistake>> {
        let mistakes = self.mistakes();
        match mistakes.is_empty() {
            true => Ok(CheckedTable(self)),
            false => Err(mistakes),
        }
    }

    /// The text of its file: the only form that there is of these rows in this order.
    pub fn write(&self) -> String {
        self.write_with(|_| true)
    }

    fn write_with(&self, is_wanted: impl Fn(&str) -> bool) -> String {
        let kind = Kind::Type(self.ty.row.clone());
        let mut writer = Writer::new();
        writer.open('(');
        writer.field("table");
        writer.text(&self.ty.row.key);
        writer.end_line();
        writer.field("version");
        writer.number(self.ty.version);
        writer.end_line();
        writer.field("rows");
        writer.open('{');
        for (key, value) in &self.rows {
            let mut value = value.clone();
            if let Some(fields) = value.fields_mut() {
                fields.retain(|(key, _)| is_wanted(key));
            }
            writer.entry(key);
            writer.value(&kind, &value);
            writer.end_line();
        }
        writer.close('}');
        writer.end_line();
        writer.close(')');
        writer.finish() + "\n"
    }

    fn typed<R: TableRow>(&self) -> Result<BTreeMap<String, R>, Vec<Mistake>> {
        let mut mistakes = Vec::new();
        let mut rows = BTreeMap::new();
        for (key, value) in &self.rows {
            let mut kept = Kept::default();
            let row = R::from_value(value, &mut kept);
            // Its type can refuse one that its description allows.
            let mut refused: Vec<_> = kept
                .fields()
                .filter(|it| self.knows(it))
                .map(Some)
                .collect();
            match row {
                Some(row) if refused.is_empty() => {
                    rows.insert(key.clone(), row);
                    continue;
                }
                None if refused.is_empty() => refused.push(None),
                _ => {}
            }
            let message = "the game cannot take this value";
            let refused = refused.into_iter();
            mistakes.extend(refused.map(|field| Mistake::at(Some(key), field, message)));
        }
        match mistakes.is_empty() {
            true => Ok(rows),
            false => Err(mistakes),
        }
    }
}

/// A table without a mistake.
#[derive(Clone)]
pub struct CheckedTable(Table);

impl CheckedTable {
    /// Reads a text that has to be right.
    pub fn parse(text: &str, types: &[TableType]) -> Result<Self, Vec<Mistake>> {
        Self::of_read(Table::parse(text, types))
    }

    /// As [`parse`](Self::parse), of the tree that a package has.
    pub fn from_node(node: &Node, types: &[TableType]) -> Result<Self, Vec<Mistake>> {
        Self::of_read(Table::from_node(node, types))
    }

    fn of_read(read: Result<(Table, Vec<Mistake>), Mistake>) -> Result<Self, Vec<Mistake>> {
        let (table, mistakes) = read.map_err(|mistake| vec![mistake])?;
        match mistakes.is_empty() {
            true => Ok(Self(table)),
            false => Err(mistakes),
        }
    }

    pub fn table(&self) -> &Table {
        &self.0
    }

    /// The rows by their keys. `None` if this is another table.
    pub fn rows<R: TableRow>(&self) -> Option<BTreeMap<String, R>> {
        let is_its = Arc::ptr_eq(self.0.ty.row, R::describe());
        is_its.then(|| self.0.typed().ok()).flatten()
    }

    /// The text without the fields that this program does not know.
    pub fn write_known(&self) -> String {
        self.0.write_with(|key| self.0.knows(key))
    }

    /// The same for two tables that mean the same to this program, on every machine: it
    /// knows no order of the rows and of the fields, and nothing of unknown fields.
    pub fn hash(&self) -> u64 {
        fnv1a_64(&self.hashed())
    }

    fn hashed(&self) -> Vec<u8> {
        let mut fields: Vec<_> = self.0.ty.row.fields().iter().collect();
        fields.sort_by(|a, b| a.key.cmp(&b.key));
        let mut rows: Vec<_> = self.0.rows.iter().collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));

        let mut bytes = Vec::new();
        add_text(&mut bytes, &self.0.ty.row.key);
        add_count(&mut bytes, rows.len());
        for (key, value) in rows {
            add_text(&mut bytes, key);
            add_count(&mut bytes, fields.len());
            for field in &fields {
                add_text(&mut bytes, &field.key);
                add_value(&mut bytes, value.field(&field.key).unwrap_or(&Value::None));
            }
        }
        bytes
    }
}

fn add_count(bytes: &mut Vec<u8>, count: usize) {
    bytes.extend((count as u32).to_le_bytes());
}

fn add_text(bytes: &mut Vec<u8>, text: &str) {
    add_count(bytes, text.len());
    bytes.extend(text.as_bytes());
}

/// These numbers never change, or old and new programs see two tables in one.
fn add_value(bytes: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Bool(value) => bytes.extend([1, u8::from(*value)]),
        Value::Int(int) => {
            bytes.push(2);
            bytes.extend(int.value.to_le_bytes());
        }
        Value::F32(number) => {
            bytes.push(3);
            // Adding 0 makes 0 of -0, which is the same number to everybody who compares.
            bytes.extend((number + 0.0).to_bits().to_le_bytes());
        }
        Value::Text(text) => {
            bytes.push(4);
            add_text(bytes, text);
        }
        Value::Choice(case, _) => {
            bytes.push(5);
            add_text(bytes, case);
        }
        // No checked table has one of the others.
        Value::None | Value::List(_) | Value::Map(_) | Value::Struct(_) | Value::Raw(_) => {
            bytes.push(0);
        }
    }
}

/// What is wrong with a key that is none.
pub const WRONG_KEY: &str = "a key has only a to z, 0 to 9 and _";

/// So no two differ in their case only, and all that sort them do it in the same way.
pub fn is_key(key: &str) -> bool {
    let fits = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_';
    !key.is_empty() && key.bytes().all(fits)
}

/// What stands with its names in such brackets. `None` for anything else.
fn fields_in<'n, 'a>(node: &'n Node<'a>, bracket: char) -> Option<&'n [(Cow<'a, str>, Node<'a>)]> {
    // The tree of a package has no text, so nothing says which brackets it had.
    if !node.text.is_empty() && !node.text.starts_with(bracket) {
        return None;
    }
    match &node.is {
        Is::Fields { name: None, fields } => Some(fields),
        Is::Items { name: None, items } if items.is_empty() => Some(&[]),
        _ => None,
    }
}

/// The fields as the file has them. One that is not there is not in the value either.
fn read_row(ty: &Type, key: &str, node: &Node, places: &mut Places) -> Value {
    places.insert((key.into(), None), node.at);
    let mut newer = node.clone();
    if let Some(upgrade) = ty.upgrade {
        upgrade(&mut newer);
    }
    let Some(found) = fields_in(&newer, '(') else {
        return schema::raw(node);
    };
    let mut used = vec![false; found.len()];
    let mut fields = schema::Fields::new();
    for field in ty.fields() {
        let by_key = found.iter().position(|(name, _)| *name == *field.key);
        let at = by_key.or_else(|| found.iter().position(|(name, _)| field.is_called(name)));
        let value = match at {
            Some(at) => {
                used[at] = true;
                let node = &found[at].1;
                places.insert((key.into(), Some(field.key.clone())), node.at);
                read_value(&field.kind, node)
            }
            None if field.missing.is_some() || field.omit => field.when_missing().clone(),
            None => continue,
        };
        fields.push((field.key.clone(), value));
    }
    for ((name, node), _) in found.iter().zip(used).filter(|(_, used)| !used) {
        if !ty.gone.iter().any(|gone| gone == name) {
            let name = Name::from(name.to_string());
            places.insert((key.into(), Some(name.clone())), node.at);
            fields.push((name, schema::raw(node)));
        }
    }
    Value::Struct(fields)
}

fn read_value(kind: &Kind, node: &Node) -> Value {
    let is_optional = matches!(kind, Kind::Optional(_));
    let inner = if is_optional { node.unwrapped() } else { node };
    let is_word = matches!(inner.is, Is::Text(_) | Is::Name(_));
    // What the reader of scenes takes, too, and what would be lost by a save.
    let is_wrapped = matches!(inner.is, Is::Items { .. });
    match is_wrapped || choice(inner_kind(kind)).is_some() && !is_word {
        true => schema::raw(node),
        false => kind.read(node),
    }
}

fn check_row(known: &[Field], key: &str, value: &Value, mistakes: &mut Vec<Mistake>) {
    let Value::Struct(fields) = value else {
        let message = "a row has its fields in round brackets";
        return mistakes.push(Mistake::at(Some(key), None, message));
    };
    let mut wrong = |field, message| mistakes.push(Mistake::at(Some(key), Some(field), message));
    for field in known {
        match value.field(&field.key) {
            None => wrong(&field.key, "it is missing".to_string()),
            Some(found) => {
                if let Some(message) = wrong_value(field, found, value) {
                    wrong(&field.key, message);
                }
            }
        }
    }
    for (name, _) in fields {
        let field = known.iter().find(|field| field.is_called(name));
        if let Some(field) = field.filter(|field| field.key != *name) {
            wrong(
                name,
                format!("it is called '{}' now, and is there too", field.key),
            );
        }
    }
}

/// Why `value` cannot be in `field` of `row`.
fn wrong_value(field: &Field, value: &Value, row: &Value) -> Option<String> {
    let has_payload = matches!(value, Value::Choice(_, fields) if !fields.is_empty());
    if matches!(value, Value::Raw(_)) || !field.kind.is_of(value) || has_payload {
        return Some(match value {
            Value::Raw(text) => {
                format!(
                    "it is {}, and has to be {}",
                    short(text),
                    describe_kind(&field.kind)
                )
            }
            _ => format!("it has to be {}", describe_kind(&field.kind)),
        });
    }
    if matches!(value, Value::F32(number) if !number.is_finite()) {
        return Some("it has to be a finite number".into());
    }
    let most = field.at_most.as_ref();
    let most = most.and_then(|most| Some((most, row.field(most)?)));
    let is_above = |most: &Value| match (value, most) {
        (Value::F32(value), Value::F32(most)) => value > most,
        (Value::Int(value), Value::Int(most)) => value.value > most.value,
        _ => false,
    };
    if let Some((most, _)) = most.filter(|(_, value)| is_above(value)) {
        return Some(format!("it is above '{most}'"));
    }
    // In the type of the field: 0.1 as `f32` is above 0.1 as `f64`.
    let is_outside = match value {
        Value::F32(value) => {
            let (min, max) = (field.range.min, field.range.max);
            min.is_some_and(|min| *value < min as f32) || max.is_some_and(|max| *value > max as f32)
        }
        Value::Int(value) => {
            let min = field.range.min.map(|min| min.ceil() as i128);
            let max = field.range.max.map(|max| max.floor() as i128);
            min.is_some_and(|min| value.value < min) || max.is_some_and(|max| value.value > max)
        }
        _ => false,
    };
    is_outside.then(|| match (field.range.min, field.range.max) {
        (Some(min), Some(max)) => format!("it has to be from {min} to {max}"),
        (Some(min), None) => format!("it has to be at least {min}"),
        (_, max) => format!("it has to be at most {}", max.unwrap_or_default()),
    })
}

/// What a field of this kind has, for people.
pub fn describe_kind(kind: &Kind) -> String {
    match kind {
        Kind::Optional(kind) => format!("None or {}", describe_kind(kind)),
        Kind::Bool => "true or false".into(),
        Kind::Int(ty) => format!("a whole number from {} to {}", ty.min(), ty.max()),
        Kind::F32 | Kind::Angle(_) => "a number".into(),
        Kind::Text => "a text in quotes".into(),
        kind => {
            let cases = choice(kind).into_iter().flat_map(|choice| &choice.cases);
            let cases: Vec<_> = cases.map(|case| format!("\"{}\"", case.key)).collect();
            format!("one of {}", cases.join(", "))
        }
    }
}

/// The start of a text of a file.
fn short(text: &str) -> String {
    match text.char_indices().nth(40) {
        Some((end, _)) => format!("{}\u{2026}", &text[..end]),
        None => text.into(),
    }
}
