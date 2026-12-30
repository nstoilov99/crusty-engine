//! A [`Table`] as CSV, for a spreadsheet, and back. The cells of the grid in the editor
//! have the same texts.
//!
//! The first column has the key of the row, the others the fields by their keys. An empty
//! cell is no text of a field that may be missing: such a text stands in quotes there,
//! `""`. What a spreadsheet makes of the quotes of CSV itself does not matter.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use game_shared::table::{describe_kind, inner_kind, Mistake, Table};
use schema::{Field, Kind, Node, Value, Writer};

/// No field can have a name with a space.
const KEY: &str = "row key";
/// Without it Excel takes the file for one of an older encoding.
const BOM: char = '\u{feff}';

/// The text of a cell. `None` for what no field of this kind can have.
pub fn text_of(kind: &Kind, value: &Value) -> Option<String> {
    let is_optional = matches!(kind, Kind::Optional(_));
    Some(match value {
        Value::Bool(value) => value.to_string(),
        Value::Int(int) => int.value.to_string(),
        // As in the file: the shortest one that is read as the same number.
        Value::F32(number) => format!("{number:?}"),
        Value::Text(text) if is_optional && (text.is_empty() || text.starts_with('"')) => {
            let mut writer = Writer::new();
            writer.text(text);
            writer.finish()
        }
        Value::Text(text) => text.clone(),
        Value::Choice(case, _) => case.to_string(),
        Value::None => String::new(),
        Value::List(_) | Value::Map(_) | Value::Struct(_) | Value::Raw(_) => return None,
    })
}

/// What a cell with this text says. The limits of the field are not looked at.
pub fn value_of(kind: &Kind, text: &str) -> Result<Value, String> {
    let inner = inner_kind(kind);
    let is_optional = matches!(kind, Kind::Optional(_));
    if is_optional && text.is_empty() {
        return Ok(Value::None);
    }
    let word = text.trim();
    let value = match inner {
        Kind::Text if is_optional && text.starts_with('"') => {
            let node = Node::parse(text).ok();
            let text = node.as_ref().and_then(Node::as_text);
            text.map(|text| Value::Text(text.into()))
        }
        Kind::Text => Some(Value::Text(text.into())),
        // A spreadsheet writes them in capitals.
        Kind::Bool if word.eq_ignore_ascii_case("true") => Some(Value::Bool(true)),
        Kind::Bool if word.eq_ignore_ascii_case("false") => Some(Value::Bool(false)),
        Kind::Int(ty) => {
            let int = word.parse().ok().and_then(|int| ty.of(int));
            int.map(Value::Int)
        }
        Kind::F32 | Kind::Angle(_) => word.parse().ok().map(Value::F32),
        Kind::Type(ty) => {
            let case = ty.case(word);
            case.map(|case| Value::Choice(case.key.clone(), Vec::new()))
        }
        _ => None,
    };
    value.ok_or_else(|| match (inner, word.contains(',')) {
        (Kind::F32 | Kind::Angle(_), true) => {
            format!("'{word}' is no number: it needs a point and not a comma")
        }
        _ if word.is_empty() => format!("it is empty, and has to be {}", describe_kind(kind)),
        _ => format!("it is '{word}', and has to be {}", describe_kind(kind)),
    })
}

/// The rows in the order of the file. An error names what no cell can have.
pub fn write(table: &Table) -> Result<String, Vec<Mistake>> {
    let unknown = unknown(table);
    if !unknown.is_empty() {
        return Err(unknown);
    }
    let fields = table.ty().row.fields();
    let mut writer = csv::Writer::from_writer(Vec::new());
    let mut mistakes = Vec::new();
    let header = std::iter::once(KEY).chain(fields.iter().map(|field| &*field.key));
    let mut records = vec![header.map(String::from).collect::<Vec<_>>()];
    for (key, row) in table.rows() {
        let mut cells = vec![key.clone()];
        for field in fields {
            let value = row.field(&field.key);
            match value.and_then(|value| text_of(&field.kind, value)) {
                Some(text) => cells.push(text),
                None => mistakes.push(Mistake {
                    row: Some(key.clone()),
                    field: Some(field.key.clone()),
                    place: None,
                    message: format!("it has to be {}", describe_kind(&field.kind)),
                }),
            }
        }
        records.push(cells);
    }
    if !mistakes.is_empty() {
        return Err(mistakes);
    }
    for record in records {
        writer
            .write_record(record)
            .expect("each has all columns, and memory takes them");
    }
    let bytes = writer.into_inner().expect("memory takes them");
    let text = String::from_utf8(bytes).expect("it was made of texts");
    Ok(format!("{BOM}{text}"))
}

/// What a file would make of a table.
pub struct Import {
    pub rows: Vec<(String, Value)>,
    pub changed: usize,
    pub new: usize,
    /// The keys of the rows that it does not have.
    pub gone: Vec<String>,
}

/// A file cannot have them, so they would be lost.
fn unknown(table: &Table) -> Vec<Mistake> {
    let fields = table.unknown_fields().map(|(row, field)| Mistake {
        row: Some(row.into()),
        field: Some(field.to_string().into()),
        place: None,
        message: "no CSV file can have a field that this version does not know".into(),
    });
    fields.collect()
}

/// Reads all rows of `table` anew. The place of a mistake is the line and the column of the
/// cells, from 1.
pub fn read(text: &str, table: &Table) -> Result<Import, Vec<Mistake>> {
    let text = text.strip_prefix(BOM).unwrap_or(text);
    let unknown = unknown(table);
    if !unknown.is_empty() {
        return Err(unknown);
    }
    let wrong = |place, message: String| Mistake {
        row: None,
        field: None,
        place,
        message,
    };
    let first = text.lines().next().unwrap_or_default();
    let count = |mark: &u8| first.bytes().filter(|byte| byte == mark).count();
    // Where numbers are written with a comma, a spreadsheet has other marks between cells.
    let delimiter = b"\t;,".iter().copied().max_by_key(count);
    let delimiter = delimiter.unwrap_or(b',');
    if let Some((line, message)) = wrong_quote(text, delimiter) {
        return Err(vec![wrong(Some((line, 1)), message.into())]);
    }
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .from_reader(text.as_bytes());
    let records: Result<Vec<_>, _> = reader.records().collect();
    let mut records = records.map_err(|error| vec![wrong(None, error.to_string())])?;
    // A spreadsheet can write empty ones at the end.
    records.retain(|record| record.iter().any(|cell| !cell.is_empty()));
    let line = |record: &csv::StringRecord| record.position().map_or(0, |it| it.line() as usize);

    let mut records = records.iter();
    let Some(header) = records.next() else {
        return Err(vec![wrong(None, "it is empty".into())]);
    };
    let fields = table.ty().row.fields();
    let columns = columns(header, line(header), fields)?;

    let mut mistakes = Vec::new();
    let mut places = HashMap::new();
    let mut rows = Vec::new();
    for record in records {
        let line = line(record);
        if record.len() != header.len() {
            let message = format!(
                "it has {} cells, and the first line has {}",
                record.len(),
                header.len()
            );
            mistakes.push(wrong(Some((line, 1)), message));
            continue;
        }
        let key = record[columns[0]].trim();
        let mut cells = Vec::with_capacity(fields.len());
        for (field, &column) in fields.iter().zip(&columns[1..]) {
            let place = (line, column + 1);
            places.insert((key.to_string(), Some(field.key.clone())), place);
            let mut text = Cow::from(&record[column]);
            let is_number = matches!(inner_kind(&field.kind), Kind::F32 | Kind::Angle(_));
            // Whoever writes `;` between the cells does so for this comma.
            if delimiter == b';' && is_number && !text.contains('.') {
                text = text.replacen(',', ".", 1).into();
            }
            match value_of(&field.kind, &text) {
                Ok(value) => cells.push((field.key.clone(), value)),
                Err(message) => mistakes.push(Mistake {
                    row: Some(key.into()),
                    field: Some(field.key.clone()),
                    place: Some(place),
                    message,
                }),
            }
        }
        let place = (line, columns[0] + 1);
        if places.insert((key.to_string(), None), place).is_some() {
            mistakes.push(Mistake {
                row: Some(key.into()),
                ..wrong(Some(place), "the key is there twice".into())
            });
        }
        rows.push((key.to_string(), Value::Struct(cells)));
    }
    if !mistakes.is_empty() {
        return Err(mistakes);
    }
    let new = Table::of_rows(table.ty().clone(), rows).map_err(|mistake| vec![mistake])?;
    let mut mistakes = new.mistakes();
    for mistake in &mut mistakes {
        let row = mistake.row.clone().unwrap_or_default();
        mistake.place = places.get(&(row, mistake.field.clone())).copied();
    }
    if !mistakes.is_empty() {
        mistakes.sort_by_key(|mistake| mistake.place);
        return Err(mistakes);
    }
    Ok(Import::new(table, new.rows().to_vec()))
}

/// The line of a quote that is not where one can be, which the reader takes in some way: up to
/// all that follows as the text of one cell.
fn wrong_quote(text: &str, delimiter: u8) -> Option<(usize, &'static str)> {
    let ends = |byte: u8| byte == delimiter || byte == b'\n' || byte == b'\r';
    let mut bytes = text.bytes().peekable();
    let (mut line, mut is_start) = (1, true);
    while let Some(byte) = bytes.next() {
        if byte == b'"' && !is_start {
            return Some((line, "a quote inside a cell has to be there twice"));
        }
        if byte == b'"' {
            let first = line;
            loop {
                match bytes.next() {
                    None => return Some((first, "a quote is not closed")),
                    Some(b'"') if bytes.peek() == Some(&b'"') => {
                        bytes.next();
                    }
                    Some(b'"') => break,
                    Some(byte) => line += usize::from(byte == b'\n'),
                }
            }
            if bytes.peek().is_some_and(|byte| !ends(*byte)) {
                return Some((line, "something follows a cell in quotes"));
            }
            is_start = false;
            continue;
        }
        line += usize::from(byte == b'\n');
        is_start = ends(byte);
    }
    None
}

/// Where the key is, and each of `fields`.
fn columns(
    header: &csv::StringRecord,
    line: usize,
    fields: &[Field],
) -> Result<Vec<usize>, Vec<Mistake>> {
    let known: Vec<&str> = std::iter::once(KEY)
        .chain(fields.iter().map(|field| &*field.key))
        .collect();
    let mut found = vec![None; known.len()];
    let mut mistakes = Vec::new();
    let mut wrong = |place, message| {
        mistakes.push(Mistake {
            row: None,
            field: None,
            place: Some((line, place)),
            message,
        })
    };
    for (at, name) in header.iter().enumerate() {
        let name = name.trim();
        match known.iter().position(|known| *known == name) {
            Some(column) if found[column].is_some() => {
                wrong(at + 1, format!("the column '{name}' is there twice"));
            }
            Some(column) => found[column] = Some(at),
            None => wrong(at + 1, format!("the table has no field '{name}'")),
        }
    }
    for (name, _) in known.iter().zip(&found).filter(|(_, at)| at.is_none()) {
        wrong(1, format!("the column '{name}' is missing"));
    }
    match mistakes.is_empty() {
        true => Ok(found.into_iter().flatten().collect()),
        false => Err(mistakes),
    }
}

impl Import {
    fn new(table: &Table, rows: Vec<(String, Value)>) -> Self {
        let old: HashMap<_, _> = table.rows().iter().map(|(key, row)| (key, row)).collect();
        let is_new = |(key, _): &&(String, Value)| !old.contains_key(key);
        let is_changed =
            |(key, row): &&(String, Value)| old.get(key).is_some_and(|old| *old != row);
        let (new, changed) = (
            rows.iter().filter(is_new).count(),
            rows.iter().filter(is_changed).count(),
        );
        let keys: HashSet<_> = rows.iter().map(|(key, _)| key).collect();
        let gone = table.rows().iter().map(|(key, _)| key);
        let gone = gone.filter(|key| !keys.contains(key)).cloned().collect();
        Self {
            rows,
            changed,
            new,
            gone,
        }
    }
}
