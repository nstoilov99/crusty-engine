//! A `.table` file that is open in the editor: its rows with undo, which of them the grid
//! shows, the cell that is open, and what to do when the file changes on disk. The grid is
//! drawn elsewhere, and asks for all of it here.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::Path;
use std::rc::Rc;

use crusty_gui::id::Id;
use game_shared::table::{inner_kind, is_key, Mistake, Table, TableType, WRONG_KEY};
use schema::{Kind, Name, Step, Value};

use super::edit_stack::{EditStack, ReversibleEdit};
use super::table_csv::{self, text_of, value_of};
use crate::engine::utils::atomic_file::atomic_write;

/// A row by its key, and one of its fields.
pub type CellId = (String, Name);

type RowList = Rc<Vec<(String, Value)>>;

/// No column is as wide as its widest value beyond this: a long text is cut in its cell.
const WIDEST: f32 = 320.0;

/// One undo step.
pub struct TableEdit {
    change: Change,
    /// What the Edit menu calls it.
    what: String,
}

enum Change {
    Rename {
        at: usize,
        old: String,
        new: String,
    },
    /// `None` is a row that is not there.
    Row {
        at: usize,
        key: String,
        before: Option<Value>,
        after: Option<Value>,
    },
    All {
        before: RowList,
        after: RowList,
    },
}

impl TableEdit {
    fn is_of(&self, row: &str) -> bool {
        matches!(&self.change, Change::Row { key, .. } if key == row)
    }

    fn put(&self, table: &mut Table, is_after: bool) {
        match &self.change {
            Change::Rename { at, old, new } => {
                let (from, to) = if is_after { (old, new) } else { (new, old) };
                let value = table.put_row(*at, from, None);
                table.put_row(*at, to, value);
            }
            Change::Row {
                at,
                key,
                before,
                after,
            } => {
                let value = if is_after { after } else { before };
                table.put_row(*at, key, value.clone());
            }
            Change::All { before, after } => {
                let rows = if is_after { after } else { before };
                // Both were in the table once.
                if let Ok(all) = Table::of_rows(table.ty().clone(), rows.to_vec()) {
                    *table = all;
                }
            }
        }
    }
}

impl ReversibleEdit for TableEdit {
    type Doc = Table;

    fn apply(&self, table: &mut Table) {
        self.put(table, true);
    }

    fn revert(&self, table: &mut Table) {
        self.put(table, false);
    }

    fn description(&self) -> String {
        self.what.clone()
    }
}

/// The cell in which somebody types. It belongs to its row, wherever the grid shows that.
pub struct OpenCell {
    pub cell: CellId,
    pub text: String,
    /// The text that it had at first.
    before: String,
    /// Why the text cannot be a value.
    pub wrong: Option<String>,
    /// Nobody has drawn it yet.
    pub is_new: bool,
    /// It had the keyboard when it was last drawn.
    pub has_keys: bool,
}

/// What somebody types in a field of a row, before it is taken. The grid and the details
/// show it in each other, so that one value is not there twice with two numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct Typed {
    pub row: String,
    /// `None`: the key of the row.
    pub field: Option<Name>,
    pub text: String,
    /// In the grid, and not in the details.
    pub in_grid: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SortBy {
    Key,
    Field(Name),
}

/// Which rows the grid shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct View {
    /// With `true` the largest is the first. `None` is the order of the file.
    pub sort: Option<(SortBy, bool)>,
    /// Each word is somewhere in the row.
    pub filter: String,
    /// Only rows in which something is wrong.
    pub only_mistakes: bool,
}

/// The file has other rows than the editor has read or written, and it cannot just take
/// them.
pub struct DiskChange {
    text: String,
    /// The rows, or why there are none.
    rows: Result<RowList, String>,
}

impl DiskChange {
    pub fn error(&self) -> Option<&str> {
        self.rows.as_ref().err().map(String::as_str)
    }
}

/// What a CSV file makes of the rows as they were when it was read.
pub struct Preview {
    pub import: table_csv::Import,
    of: u64,
}

/// The dialog over the tab.
pub enum TableDialog {
    /// The key of a new row, like another one if there is one here.
    NewRow {
        key: String,
        like: Option<String>,
        just_opened: bool,
    },
    Csv {
        file: String,
        writes: bool,
        just_opened: bool,
    },
    /// What a CSV file would do, or what is wrong with it.
    Import {
        file: String,
        found: Result<Preview, Vec<String>>,
    },
}

pub fn ability_kind(row: &Value) -> Option<&str> {
    match row.field("kind") {
        Some(Value::Choice(key, _)) => Some(key),
        _ => None,
    }
}

/// Keep unused fields in the file. If they contain a mistake, the details
/// must still let the author put it right.
pub fn uses_field(row: &Value, key: &str) -> bool {
    match (ability_kind(row), key) {
        (Some("Heal"), "range_m") | (Some("Strike" | "NovaAoe"), "cast_secs") => false,
        (Some(kind), "projectile_speed_mps") => kind == "Projectile",
        _ => true,
    }
}

pub struct TableEditorState {
    /// Where the file is in the content folder: the key of the tab.
    pub path: String,
    table: Table,
    saved: HashMap<String, Value>,
    /// The columns that the user took out of the grid, in the list "Columns".
    hidden: Vec<Name>,
    /// Whether the grid has a column for the keys beside the names: until somebody takes it
    /// out in "Columns".
    key_shown: bool,
    stack: EditStack<TableEdit>,
    pub view: View,
    /// The details of the marked row are put away: the grid has the whole tab.
    pub details_hidden: bool,
    /// The cell on which the arrow keys work. Its row is the one with the details.
    pub marked: Option<CellId>,
    open: Option<OpenCell>,
    /// Which rows the grid has at the moment, for this view and this `shape`.
    shown: Option<(View, u64, Rc<[usize]>)>,
    /// Goes up when a row comes or goes, and with `edits` when anything changes.
    shape: u64,
    edits: u64,
    /// See [`widest`](Self::widest): the size of the letters, and the widths by column.
    widths: (f32, HashMap<String, f32>),
    /// See [`unpublished`](Self::unpublished).
    published: Option<HashMap<String, Value>>,
    mistakes: Option<(u64, Rc<[Mistake]>)>,
    whole: Option<(u64, Rc<[Name]>)>,
    /// An edit of this cell goes on: the pointer is down, or somebody types.
    held: Option<CellId>,
    /// It was made since the last [`hold`](Self::hold).
    is_fresh: bool,
    /// Somebody types, chooses from a list or holds the pointer down in the tab, even if
    /// nothing changed by that yet.
    pub is_busy: bool,
    /// See [`hold_order`](Self::hold_order).
    holds_order: bool,
    /// The pointer went down in the tab, and is still down.
    pub is_pressed: bool,
    /// The list of the marked cell. If it has the keyboard, so has the grid.
    pub list: Option<Id>,
    /// A key closed the open cell in the last frame: the next one is for the grid.
    pub keys_are_back: bool,
    /// See [`Typed`]. Who draws the field says it in each frame.
    pub typed: Option<Typed>,
    /// A text that is not yet what its row holds, in a field that is not the open cell: a
    /// key, or a number in the details. Who draws the field says it in each frame. The
    /// table is unsaved from its first letter on, and a save takes it first.
    pub pending: Option<Typed>,
    /// Somebody said so in this frame.
    is_pending_now: bool,
    /// The text that was last read or written. `None`: the file is gone.
    on_disk: Option<String>,
    /// The file is not what the editor last read, and the user wants to keep the rows.
    is_behind: bool,
    disk: Option<DiskChange>,
    /// The row to which the grid has to go.
    pub reveal: Option<String>,
    /// It does so because of another sort or filter: the columns stay where they are.
    pub reveals_row_only: bool,
    /// The list of the marked cell opens.
    pub opens_list: bool,
    pub dialog: Option<TableDialog>,
    /// For the console: what was done, and what went wrong.
    pub messages: Vec<Result<String, String>>,
    /// Only for a table that a server has too: where that server is, or why it cannot get
    /// this one now.
    pub publish: Option<Result<String, String>>,
    /// The user asked for it.
    pub wants_publish: bool,
}

impl TableEditorState {
    pub fn open(file: &Path, path: &str, types: &[TableType]) -> Result<Self, String> {
        let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
        let (table, _) = Table::parse(&text, types).map_err(|mistake| mistake.to_string())?;
        let first = table.rows().first();
        let field = table.ty().row.fields().first();
        let marked = first.zip(field);
        Ok(Self {
            path: path.into(),
            marked: marked.map(|((key, _), field)| (key.clone(), field.key.clone())),
            saved: table.rows().iter().cloned().collect(),
            hidden: Vec::new(),
            key_shown: true,
            table,
            stack: EditStack::new(),
            view: View::default(),
            details_hidden: false,
            open: None,
            shown: None,
            shape: 0,
            edits: 0,
            widths: (0.0, HashMap::new()),
            published: None,
            whole: None,
            mistakes: None,
            held: None,
            is_fresh: false,
            is_busy: false,
            holds_order: false,
            is_pressed: false,
            list: None,
            keys_are_back: false,
            typed: None,
            pending: None,
            is_pending_now: false,
            publish: None,
            wants_publish: false,
            on_disk: Some(text),
            is_behind: false,
            disk: None,
            reveal: None,
            reveals_row_only: false,
            opens_list: false,
            dialog: None,
            messages: Vec::new(),
        })
    }

    pub fn abilities(&self) -> bool {
        self.table.ty().path == <game_shared::combat::Ability as game_shared::table::TableRow>::PATH
    }

    /// Every field of a row, in the order of the grid, which is that of the details: nobody
    /// looks for a value at two places.
    pub fn all_columns(&self) -> Vec<&'static schema::Field> {
        self.table.ty().row.fields().iter().collect()
    }

    /// The columns of the grid: those that the user wants to see.
    pub fn columns(&self) -> Vec<&'static schema::Field> {
        let mut columns = self.all_columns();
        columns.retain(|field| !self.hidden.contains(&field.key));
        columns
    }

    /// Whether the keys have a column of their own beside the names. The grid never takes it
    /// out for want of room: it scrolls.
    pub fn shows_key(&self) -> bool {
        self.key_shown
    }

    pub fn show_key(&mut self, shows: bool) {
        self.key_shown = shows;
    }

    pub fn is_hidden(&self, field: &Name) -> bool {
        self.hidden.contains(field)
    }

    /// Takes a column out of the grid or puts it back. The first one stays: it names the row.
    pub fn hide_column(&mut self, field: &Name, hides: bool) {
        let is_first = self
            .all_columns()
            .first()
            .is_some_and(|it| it.key == *field);
        self.hidden.retain(|it| it != field);
        if hides && !is_first {
            self.hidden.push(field.clone());
        }
        self.settle_columns();
    }

    /// The sort and the mark are for columns that are there.
    fn settle_columns(&mut self) {
        let columns = self.columns();
        let has = |field: &Name| columns.iter().any(|it| it.key == *field);
        if matches!(&self.view.sort, Some((SortBy::Field(field), _)) if !has(field)) {
            self.view.sort = None;
        }
        let first = columns.first().map(|field| field.key.clone());
        let is_gone = self.marked.as_ref().is_some_and(|(_, field)| !has(field));
        if is_gone {
            self.leave_cell();
            if let (Some(first), Some((_, field))) = (first, &mut self.marked) {
                *field = first;
            }
        }
    }

    /// How wide the widest cell of a column is, [`WIDEST`] at most. `column` is the key of
    /// its field, and "" for the column of the keys; `measure` says it for the key and the
    /// value of a row. It is kept until a value of the column changes: measuring every cell on
    /// every frame would defeat the grid's virtualization.
    pub fn widest(
        &mut self,
        font: f32,
        column: &str,
        mut measure: impl FnMut(&str, &Value) -> f32,
    ) -> f32 {
        if self.widths.0 != font {
            self.widths = (font, HashMap::new());
        }
        if let Some(width) = self.widths.1.get(column) {
            return *width;
        }
        let mut width = 0.0_f32;
        for (key, value) in self.table.rows() {
            width = width.max(measure(key, value));
            if width >= WIDEST {
                break;
            }
        }
        let width = width.min(WIDEST);
        self.widths.1.insert(column.into(), width);
        width
    }

    /// The server has the rows as they are saved now: this tab gave them to it.
    pub fn set_published(&mut self) {
        self.published = Some(self.saved.clone());
    }

    /// How many rows the server does not have as they are here: changed, new or taken out
    /// since this tab last published. `None` before that: nobody asks the server what it has.
    pub fn unpublished(&self) -> Option<usize> {
        let published = self.published.as_ref()?;
        let rows = self.table.rows();
        // Each published key starts out missing or changed. Only matching rows
        // cancel one, and only entirely new keys add one.
        let mut count = published.len();
        for (key, row) in rows {
            match published.get(key) {
                None => count += 1,
                Some(saved) if saved == row => count -= 1,
                _ => {}
            }
        }
        Some(count)
    }

    pub fn saved(&self, key: &str) -> Option<&Value> {
        self.saved.get(key)
    }

    pub fn revert_row(&mut self, key: &str) {
        let Some(saved) = self.saved(key).cloned() else {
            return;
        };
        self.replace_row(key, saved, "Revert");
    }

    pub fn table(&self) -> &Table {
        &self.table
    }

    /// For the user to choose: [`take_disk`](Self::take_disk) or [`keep_mine`](Self::keep_mine).
    pub fn disk(&self) -> Option<&DiskChange> {
        self.disk.as_ref()
    }

    pub fn row(&self, key: &str) -> Option<&Value> {
        let rows = self.table.rows().iter();
        rows.into_iter().find(|(it, _)| it == key).map(|(_, it)| it)
    }

    /// The row whose details are to be seen.
    pub fn selected(&self) -> Option<&str> {
        let (row, _) = self.marked.as_ref()?;
        self.row(row).map(|_| row.as_str())
    }

    pub fn is_dirty(&self) -> bool {
        self.stack.is_dirty() || self.is_behind
    }

    /// Whether somebody is in the middle of an edit.
    pub fn is_editing(&self) -> bool {
        let typed = |open: &OpenCell| open.text != open.before;
        self.held.is_some() || self.open.as_ref().is_some_and(typed) || self.pending.is_some()
    }

    /// What somebody types in a field that is not the open cell. It is [`pending`]
    /// (Self::pending) while it differs from what the row holds.
    pub fn types(&mut self, typed: &Typed) {
        let differs = match &typed.field {
            None => typed.text != typed.row,
            Some(name) => {
                let fields = self.table.ty().row.fields();
                let field = fields.iter().find(|field| field.key == *name);
                let held = self.row(&typed.row).and_then(|row| row.field(name));
                let held = field.zip(held);
                let text = held.and_then(|(field, value)| text_of(&field.kind, value));
                // `8` is what `8.0` is.
                let number = |text: &str| text.trim().parse::<f64>().ok();
                let is_same = |held: &str| {
                    held == typed.text
                        || number(held)
                            .zip(number(&typed.text))
                            .is_some_and(|(a, b)| a == b)
                };
                !text.as_deref().is_some_and(is_same)
            }
        };
        if differs {
            self.pending = Some(typed.clone());
            self.is_pending_now = true;
        }
    }

    /// Gives the text that somebody types in a key or in the details to its row. An error
    /// if it can be no value: then the field keeps it.
    fn take_pending(&mut self) -> Result<(), String> {
        let Some(typed) = self.pending.take() else {
            return Ok(());
        };
        let row = &typed.row;
        let Some(name) = &typed.field else {
            let renamed = self.rename_row(row, &typed.text);
            return renamed.map_err(|wrong| format!("{row}, key: {wrong}"));
        };
        let Some(value) = self.value_typed(name, &typed.text) else {
            return Ok(());
        };
        let set = value.and_then(|value| self.set(row, name, value));
        set.map_err(|wrong| format!("{row}, {name}: {wrong}"))
    }

    /// What `text` is as a value of the field. `None`: there is no such field.
    fn value_typed(&self, name: &Name, text: &str) -> Option<Result<Value, String>> {
        let fields = self.table.ty().row.fields();
        let field = fields.iter().find(|field| field.key == *name)?;
        // "nan" and "inf" are read as numbers, but no field takes them.
        let is_endless = |value: &Value| matches!(value, Value::F32(it) if !it.is_finite());
        Some(match value_of(&field.kind, text) {
            Ok(value) if is_endless(&value) => Err("it has to be a finite number".into()),
            read => read,
        })
    }

    /// Whether other rows can come without a loss, and without anybody's text or pointer
    /// being on the old ones.
    fn is_free(&self) -> bool {
        !self.is_dirty() && !self.is_busy && self.held.is_none() && self.open.is_none()
    }

    /// The fields whose numbers have no unit and are whole in every row. The grid and the
    /// details show them without ".0": a cost of 35 is not 35.0 while no row has a half.
    pub fn whole_fields(&mut self) -> Rc<[Name]> {
        if let Some((_, fields)) = self.whole.as_ref().filter(|(of, _)| *of == self.edits) {
            return fields.clone();
        }
        let rows = self.table.rows();
        let is_whole = |field: &&schema::Field| {
            let has_rule = crusty_gui::widgets::decimals_of(&field.unit).is_some();
            let numbers = rows.iter().filter_map(|(_, row)| row.field(&field.key));
            matches!(inner_kind(&field.kind), Kind::F32)
                && !has_rule
                && numbers.into_iter().all(|value| match value {
                    Value::F32(number) => number.fract() == 0.0,
                    _ => true,
                })
        };
        let fields = self.table.ty().row.fields().iter().filter(is_whole);
        let fields: Rc<[Name]> = fields.map(|field| field.key.clone()).collect();
        self.whole = Some((self.edits, fields.clone()));
        fields
    }

    /// The first file that the game would not take has its reasons here.
    pub fn mistakes(&mut self) -> Rc<[Mistake]> {
        if self
            .mistakes
            .as_ref()
            .is_none_or(|(of, _)| *of != self.edits)
        {
            self.mistakes = Some((self.edits, self.table.mistakes().into()));
        }
        let (_, mistakes) = self.mistakes.as_ref().expect("made above");
        mistakes.clone()
    }

    // ── which rows there are to see ──────────────────────────────────────

    /// The places of the rows for the grid, in its order. While somebody edits a cell its
    /// row stays where it is.
    pub fn shown(&mut self) -> Rc<[usize]> {
        let is_free = self.held.is_none() && self.open.is_none() && !self.holds_order;
        let version = if is_free { self.edits } else { self.shape };
        if let Some((view, of, rows)) = &self.shown {
            if *view == self.view && *of >= version {
                return rows.clone();
            }
        }
        let is_other = |(view, ..): &(View, _, _)| *view != self.view;
        if self.shown.as_ref().is_some_and(is_other) && self.reveal.is_none() {
            // The details go on showing its row.
            self.reveal = self.selected().map(String::from);
            self.reveals_row_only = self.reveal.is_some();
        }
        let rows: Rc<[usize]> = self.find_shown().into();
        self.shown = Some((self.view.clone(), self.edits, rows.clone()));
        rows
    }

    /// Call this before the grid is drawn. With `true` an edit moves no row in this frame: a
    /// click ends on the row on which it began, and Enter goes to the one that was below.
    pub fn hold_order(&mut self, is_held: bool) {
        self.holds_order = is_held;
    }

    fn find_shown(&mut self) -> Vec<usize> {
        let mistakes = self.view.only_mistakes.then(|| self.mistakes());
        let wrong: Option<HashSet<&str>> = mistakes
            .as_ref()
            .map(|all| all.iter().filter_map(|it| it.row.as_deref()).collect());
        let filter = self.view.filter.to_lowercase();
        let words: Vec<_> = filter.split_whitespace().collect();
        let fields = self.table.ty().row.fields();
        let has_words = |key: &str, row: &Value| {
            let mut all = key.to_string();
            for field in fields.iter().filter(|_| !words.is_empty()) {
                let value = row.field(&field.key);
                let text = value.and_then(|value| text_of(&field.kind, value));
                all.push('\n');
                all.push_str(&text.unwrap_or_default().to_lowercase());
            }
            words.iter().all(|word| all.contains(word))
        };
        let rows = self.table.rows();
        let mut shown: Vec<usize> = (0..rows.len())
            .filter(|&at| {
                let (key, row) = &rows[at];
                has_words(key, row) && wrong.as_ref().is_none_or(|wrong| wrong.contains(&**key))
            })
            .collect();
        if let Some((by, is_down)) = &self.view.sort {
            let order: HashMap<usize, Option<Order>> = shown
                .iter()
                .map(|&at| (at, Order::of(&rows[at], by)))
                .collect();
            shown.sort_by(|a, b| match (&order[a], &order[b]) {
                (Some(a), Some(b)) if *is_down => b.cmp(a),
                // What has no value is the last in both directions.
                (Some(a), Some(b)) => a.cmp(b),
                (a, b) => a.is_none().cmp(&b.is_none()),
            });
        }
        shown
    }

    // ── edits ────────────────────────────────────────────────────────────

    fn changed(&mut self, is_other_shape: bool) {
        self.edits += 1;
        if is_other_shape {
            self.shape = self.edits;
            self.widths.1.clear();
        }
    }

    fn record(&mut self, change: Change, what: String) {
        // Whatever it is, the edit of a cell before it is over.
        self.held = None;
        let is_other_shape = !matches!(
            change,
            Change::Row {
                before: Some(_),
                after: Some(_),
                ..
            }
        );
        if let Change::Row {
            before: Some(old),
            after: Some(new),
            ..
        } = &change
        {
            // The keys stay: the row is the same one.
            let same = |column: &str| column.is_empty() || old.field(column) == new.field(column);
            self.widths.1.retain(|column, _| same(column));
        }
        self.stack.record(TableEdit { change, what });
        self.changed(is_other_shape);
    }

    /// Another value for a cell. Steps of a drag, and of a text that somebody types, are one
    /// entry of the undo history: [`hold`](Self::hold).
    pub fn set(&mut self, row: &str, field: &Name, value: Value) -> Result<(), String> {
        let before = self.row(row).cloned();
        self.table
            .set(row, field, value)
            .map_err(|mistake| mistake.to_string())?;
        let after = self.row(row).cloned();
        if before == after {
            return Ok(());
        }
        self.widths.1.remove(&**field);
        let cell = (row.to_string(), field.clone());
        self.is_fresh = true;
        if self.held.as_ref() == Some(&cell) {
            if let Some(TableEdit {
                change: Change::Row { after: last, .. },
                ..
            }) = self.stack.last_unsaved().filter(|it| it.is_of(row))
            {
                *last = after;
                self.changed(false);
                return Ok(());
            }
        }
        let change = Change::Row {
            at: 0,
            key: row.into(),
            before,
            after,
        };
        self.record(change, format!("Set {field} of {row}"));
        self.held = Some(cell);
        Ok(())
    }

    /// Call this when the grid and the details were drawn. `is_held`: the pointer is down, or
    /// somebody types. `is_other`: that began in this frame, so an edit before it is over.
    pub fn hold(&mut self, is_held: bool, is_other: bool) {
        let is_fresh = std::mem::take(&mut self.is_fresh);
        if !is_held || (is_other && !is_fresh) {
            self.held = None;
        }
        // Nobody types it any more: the field took it, or dropped it.
        if !std::mem::take(&mut self.is_pending_now) {
            self.pending = None;
        }
        // It changed on disk while somebody was typing here.
        let can_come = self.disk.as_ref().is_some_and(|it| it.error().is_none());
        if can_come && self.is_free() && self.take_disk().is_ok() {
            self.messages
                .push(Ok(format!("Table reloaded: {}", self.path)));
        }
    }

    /// Shows only the rows with a mistake, or all again. What is wrong in a row is said in
    /// its details, so they come back with it.
    pub fn show_only_mistakes(&mut self, only: bool) {
        self.view.only_mistakes = only;
        self.details_hidden &= !only;
    }

    /// A data asset has one row, so that one is always marked.
    pub fn mark_only_row(&mut self) {
        if self.is_one_row() && self.selected().is_none() {
            let (key, _) = &self.table.rows()[0];
            self.go_to(&key.clone());
        }
    }

    /// Whether this is a data asset as it should be: there is nothing to choose from. One
    /// with a mistake that the details cannot show has the grid, to put it right.
    pub fn is_one_row(&self) -> bool {
        let ty = self.table.ty();
        let has_all = |row: &Value| {
            let mut fields = ty.row.fields().iter();
            fields.all(|field| !matches!(row.field(&field.key), None | Some(Value::Raw(_))))
        };
        ty.is_asset && matches!(self.table.rows(), [(_, row)] if has_all(row))
    }

    /// Why a new row cannot have this key.
    pub fn wrong_key(&self, key: &str) -> Option<String> {
        match is_key(key) {
            false => Some(WRONG_KEY.into()),
            true if self.row(key).is_some() => Some(format!("there is a row '{key}' already")),
            true => None,
        }
    }

    pub fn rename_row(&mut self, old: &str, new: &str) -> Result<(), String> {
        if old == new {
            return Ok(());
        }
        if let Some(wrong) = self.wrong_key(new) {
            return Err(wrong);
        }
        self.finish_cell()?;
        let at = self
            .table
            .rows()
            .iter()
            .position(|(key, _)| key == old)
            .ok_or("Row no longer exists")?;
        let value = self.table.put_row(at, old, None);
        self.table.put_row(at, new, value);
        self.record(
            Change::Rename {
                at,
                old: old.into(),
                new: new.into(),
            },
            format!("Rename {old} to {new}"),
        );
        self.go_to(new);
        Ok(())
    }

    /// A row with this key below the marked one, like `like` or as new ones are.
    pub fn add_row(&mut self, key: &str, like: Option<&str>) -> Result<(), String> {
        if let Some(wrong) = self.wrong_key(key) {
            return Err(wrong);
        }
        self.finish_cell()?;
        let rows = self.table.rows();
        let below = like.or(self.selected());
        let at = rows.iter().position(|(it, _)| Some(&**it) == below);
        let at = at.map_or(rows.len(), |at| at + 1);
        let copied = like.and_then(|like| self.row(like)).cloned();
        let what = match like {
            Some(like) => format!("Duplicate {like} as {key}"),
            None => format!("Add {key}"),
        };
        let after = copied.unwrap_or_else(|| self.table.new_row());
        self.table.put_row(at, key, Some(after.clone()));
        let change = Change::Row {
            at,
            key: key.into(),
            before: None,
            after: Some(after),
        };
        self.record(change, what);
        // It would not be seen.
        self.view.filter.clear();
        self.view.only_mistakes = false;
        self.go_to(key);
        Ok(())
    }

    /// Takes the row away. The mark goes to the next one that is to be seen.
    pub fn remove_row(&mut self, key: &str) {
        // What is typed in another row is not lost with this one.
        if !self.close_cell() {
            self.open = self.open.take().filter(|open| open.cell.0 != key);
        }
        let shown = self.shown();
        let rows = self.table.rows();
        let Some(at) = rows.iter().position(|(it, _)| it == key) else {
            return;
        };
        let place = shown.iter().position(|it| *it == at);
        let near = place.and_then(|it| shown.get(it + 1).or_else(|| shown.get(it.checked_sub(1)?)));
        let near = near.map(|&at| rows[at].0.clone());
        let before = self.table.put_row(at, key, None);
        let change = Change::Row {
            at,
            key: key.into(),
            before,
            after: None,
        };
        self.record(change, format!("Delete {key}"));
        match near {
            Some(near) => self.go_to(&near),
            None => self.marked = None,
        }
    }

    /// A new row instead of one that is no row or has values that nobody can read.
    pub fn reset_row(&mut self, key: &str) {
        self.replace_row(key, self.table.new_row(), "Reset");
    }

    fn replace_row(&mut self, key: &str, new: Value, verb: &str) {
        let Some(before) = self.row(key).cloned() else {
            return;
        };
        if before == new {
            return;
        }
        self.table.put_row(0, key, Some(new.clone()));
        let change = Change::Row {
            at: 0,
            key: key.into(),
            before: Some(before),
            after: Some(new),
        };
        self.record(change, format!("{verb} {key}"));
    }

    /// Takes away a field that this version does not know.
    pub fn remove_unknown(&mut self, row: &str, field: &str) {
        let is_unknown = self.table.unknown_fields().any(|it| it == (row, field));
        let before = self.row(row).cloned().filter(|_| is_unknown);
        let mut after = before.clone();
        let step = Step::Field(field.to_string().into());
        if !after.as_mut().is_some_and(|row| row.put(&[step], None)) {
            return;
        }
        self.table.put_row(0, row, after.clone());
        let change = Change::Row {
            at: 0,
            key: row.into(),
            before,
            after,
        };
        self.record(change, format!("Take {field} out of {row}"));
    }

    /// What a CSV file would make of the rows. It changes nothing.
    pub fn read_csv(&self, text: &str) -> Result<Preview, Vec<Mistake>> {
        let import = table_csv::read(text, &self.table)?;
        let of = self.edits;
        Ok(Preview { import, of })
    }

    /// The rows of a CSV file instead of these, as one undo step.
    pub fn import(&mut self, preview: Preview) -> Result<(), String> {
        // Before the text of the open cell comes in: that is no other table.
        if preview.of != self.edits {
            return Err("the table changed since the file was read: read it again".into());
        }
        self.finish_cell()?;
        self.replace(Rc::new(preview.import.rows), "Import CSV");
        Ok(())
    }

    /// `rows` were in a table once, so no key is there twice.
    fn replace(&mut self, rows: RowList, what: &str) {
        let before = Rc::new(self.table.rows().to_vec());
        if before == rows {
            return;
        }
        self.held = None;
        let after = rows;
        let edit = TableEdit {
            change: Change::All { before, after },
            what: what.into(),
        };
        edit.apply(&mut self.table);
        self.stack.record(edit);
        self.changed(true);
    }

    pub fn undo(&mut self) -> Option<String> {
        self.step(EditStack::undo)
    }

    pub fn redo(&mut self) -> Option<String> {
        self.step(EditStack::redo)
    }

    fn step(
        &mut self,
        step: impl Fn(&mut EditStack<TableEdit>, &mut Table) -> Option<String>,
    ) -> Option<String> {
        self.open = None;
        self.held = None;
        let before: HashMap<_, _> = self.table.rows().iter().cloned().collect();
        let what = step(&mut self.stack, &mut self.table)?;
        let new = |(key, row): &&(String, Value)| before.get(key) != Some(row);
        let changed = self.table.rows().iter().find(new);
        let changed = changed.map(|(key, _)| key.clone());
        self.changed(true);
        if let Some(changed) = changed {
            self.go_to(&changed);
        }
        Some(what)
    }

    pub fn stack(&self) -> &EditStack<TableEdit> {
        &self.stack
    }

    // ── the marked and the open cell ─────────────────────────────────────

    fn editable_columns(&self, key: Option<&str>) -> Vec<&'static schema::Field> {
        let mut fields = self.columns();
        if self.abilities() {
            if let Some(value) = key.and_then(|key| self.row(key)) {
                fields.retain(|field| uses_field(value, &field.key));
            }
        }
        fields
    }

    /// Goes to the next cell, or with -1 to the one before. After the last one of a row comes
    /// the next row.
    pub fn step_mark(&mut self, by: isize) {
        let fields = self.editable_columns(self.selected());
        let of = |(_, column): &CellId| fields.iter().position(|it| it.key == *column);
        let at = self.marked.as_ref().and_then(of);
        let goes_on = at.is_none_or(|at| {
            at.checked_add_signed(by)
                .is_some_and(|at| at < fields.len())
        });
        if goes_on {
            return self.move_mark(0, by);
        }
        let row = self.selected().map(String::from);
        self.move_mark(by.signum(), 0);
        if self.selected() != row.as_deref() {
            self.move_mark(0, -by.signum() * self.columns().len() as isize);
        }
    }

    /// Marks this row, in the column that is marked, and shows it.
    pub fn go_to(&mut self, row: &str) {
        let fields = self.editable_columns(Some(row));
        let first = fields.first().map(|field| field.key.clone());
        let column = self
            .marked
            .take()
            .map(|(_, column)| column)
            .filter(|column| fields.iter().any(|field| field.key == *column))
            .or(first);
        self.marked = column.map(|column| (row.to_string(), column));
        self.reveal = Some(row.into());
    }

    /// Moves the mark by so many rows of the grid and columns.
    pub fn move_mark(&mut self, rows: isize, columns: isize) {
        let shown = self.shown();
        let all = self.table.rows();
        let row = self
            .selected()
            .and_then(|row| shown.iter().position(|&at| all[at].0 == row));
        let step = |at: Option<usize>, by: isize, count: usize| match at {
            Some(at) => at
                .saturating_add_signed(by)
                .min(count.checked_sub(1)?)
                .into(),
            None => (count > 0).then_some(0),
        };
        let row = step(row, rows, shown.len()).map(|at| all[shown[at]].0.clone());
        let fields = self.editable_columns(row.as_deref());
        let column = self.marked.as_ref().and_then(|(_, column)| {
            fields
                .iter()
                .position(|field| field.key == *column)
                .or_else(|| {
                    // Moving vertically can land on a row without this field.
                    let all = self.columns();
                    let at = all.iter().position(|field| field.key == *column)?;
                    Some(
                        all[..at]
                            .iter()
                            .filter(|field| fields.iter().any(|it| it.key == field.key))
                            .count(),
                    )
                })
        });
        let column = step(column, columns, fields.len()).map(|at| fields[at].key.clone());
        if let Some((row, column)) = row.zip(column) {
            self.marked = Some((row.clone(), column));
            self.reveal = Some(row);
        }
    }

    pub fn open_cell(&mut self) -> Option<&mut OpenCell> {
        self.open.as_mut()
    }

    /// For the grid, which draws it among cells that it reads. It gives it back.
    pub fn take_open(&mut self) -> Option<OpenCell> {
        self.open.take()
    }

    pub fn give_open(&mut self, open: OpenCell) {
        self.open = Some(open);
    }

    /// The user went on to something else. A text that can be no value is not kept, since
    /// nobody sees it any more: a message says so.
    pub fn leave_cell(&mut self) {
        if !self.close_cell() {
            if let Some(open) = self.open.take() {
                let ((row, field), wrong) = (open.cell, open.wrong.unwrap_or_default());
                self.messages.push(Err(format!("{row}, {field}: {wrong}")));
            }
        }
    }

    /// The same for a key that somebody types in the grid. The view stays where it is.
    pub fn leave_key(&mut self) {
        let reveal = self.reveal.take();
        if let Err(wrong) = self.take_pending() {
            self.messages.push(Err(wrong));
        }
        self.reveal = reveal;
    }

    /// Whether the marked cell may have no value.
    pub fn can_clear(&self) -> bool {
        if self.is_one_row() {
            // Its details show no mark.
            return false;
        }
        let fields = self.table.ty().row.fields().iter();
        let marked = self.marked.as_ref().filter(|_| self.selected().is_some());
        let mut field = fields.filter(|field| marked.is_some_and(|(_, it)| *it == field.key));
        field.any(|field| matches!(field.kind, Kind::Optional(_)))
    }

    /// Takes the value out of the marked cell.
    pub fn clear_marked(&mut self) {
        if !self.can_clear() {
            return;
        }
        if let Some((row, name)) = self.marked.clone() {
            self.held = None;
            if let Err(wrong) = self.set(&row, &name, Value::None) {
                self.messages.push(Err(wrong));
            }
            self.held = None;
        }
    }

    /// Lets the user type in the marked cell. The one that is open takes its text first.
    pub fn open_marked(&mut self) {
        self.leave_cell();
        let Some(cell) = self.marked.clone() else {
            return;
        };
        let fields = self.table.ty().row.fields();
        let field = fields.iter().find(|field| field.key == cell.1);
        let Some((field, row)) = field.zip(self.row(&cell.0)) else {
            return;
        };
        let text = match row.field(&field.key) {
            Some(Value::Raw(text)) => text.to_string(),
            Some(Value::Text(text)) => text.clone(),
            Some(value) => text_of(&field.kind, value).unwrap_or_default(),
            None => String::new(),
        };
        self.reveal = Some(cell.0.clone());
        self.open = Some(OpenCell {
            cell,
            before: text.clone(),
            text,
            wrong: None,
            is_new: true,
            has_keys: false,
        });
    }

    /// Gives the text of the open cell to its row, wherever that is by now. Returns `false`
    /// if it can be no value: then the cell stays open.
    pub fn close_cell(&mut self) -> bool {
        let value = self.typed();
        let Some((open, value)) = self.open.take().zip(value) else {
            return true;
        };
        let (row, name) = &open.cell;
        // An entry of its own.
        let held = self.held.take();
        let set = value.and_then(|value| self.set(row, name, value));
        self.held = None;
        if let Err(wrong) = set {
            // This comes in each frame, and somebody can drag another value meanwhile.
            self.held = held;
            self.open = Some(OpenCell {
                wrong: Some(wrong),
                ..open
            });
            return false;
        }
        true
    }

    /// The value of the text in the open cell. `None` if that is as before, or if its row is
    /// gone.
    fn typed(&self) -> Option<Result<Value, String>> {
        let open = self.open.as_ref()?;
        let (row, name) = &open.cell;
        let fields = self.table.ty().row.fields();
        let field = fields.iter().find(|field| field.key == *name)?;
        let held = self.row(row)?.field(name);
        let is_there = matches!(held, Some(value) if !matches!(value, Value::Raw(_)));
        if is_there && open.text == open.before {
            return None;
        }
        // Here, unlike in a CSV file, quotes are only quotes.
        let is_text = matches!(inner_kind(&field.kind), Kind::Text) && !open.text.is_empty();
        Some(match is_text {
            true => Ok(Value::Text(open.text.clone())),
            false => value_of(&field.kind, &open.text),
        })
    }

    /// What a save would write now, without a text that is no value or no key. What is typed
    /// stays typed.
    pub fn text(&self) -> String {
        let mut table = self.table.clone();
        let value = self.typed().and_then(Result::ok);
        if let Some((open, value)) = self.open.as_ref().zip(value) {
            let (row, name) = &open.cell;
            // A value that the field does not take changes nothing.
            let _ = table.set(row, name, value);
        }
        if let Some(Typed {
            row, field, text, ..
        }) = &self.pending
        {
            match field {
                Some(name) => {
                    if let Some(Ok(value)) = self.value_typed(name, text) {
                        let _ = table.set(row, name, value);
                    }
                }
                None if self.wrong_key(text).is_none() => {
                    let at = table.rows().iter().position(|(key, _)| key == row);
                    if let Some(at) = at {
                        let value = table.put_row(at, row, None);
                        table.put_row(at, text, value);
                    }
                }
                None => {}
            }
        }
        table.write()
    }

    fn finish_cell(&mut self) -> Result<(), String> {
        if self.close_cell() {
            return Ok(());
        }
        let open = self.open.as_ref().expect("it stayed open");
        self.reveal = Some(open.cell.0.clone());
        let ((row, field), wrong) = (&open.cell, open.wrong.as_deref().unwrap_or_default());
        Err(format!("{row}, {field}: {wrong}"))
    }

    /// Closes the open cell without its text.
    pub fn drop_cell(&mut self) {
        self.open = None;
    }

    // ── the file ─────────────────────────────────────────────────────────

    /// The rows are not those that `file` has. The next save writes over that.
    pub fn mark_unsaved(&mut self, file: &Path) {
        self.on_disk = std::fs::read_to_string(file).ok();
        self.saved = self
            .on_disk
            .as_ref()
            .and_then(|text| Table::parse(text, std::slice::from_ref(self.table.ty())).ok())
            .map(|(table, _)| table.rows().iter().cloned().collect())
            .unwrap_or_default();
        self.is_behind = true;
    }

    /// Writes the file. An error if it has something that the editor has not read: then the
    /// user says first which one is right.
    pub fn save(&mut self, file: &Path) -> Result<(), String> {
        self.finish_cell()?;
        self.take_pending()?;
        self.look_at(file)?;
        if self.disk.is_some() {
            return Err("it changed on disk: say in its tab which rows are right".into());
        }
        if let Some(mistake) = self.mistakes().first() {
            if let Some(row) = &mistake.row {
                self.go_to(row);
            }
            // The details say what is wrong, also in a field that has no column.
            self.details_hidden = false;
            return Err(mistake.to_string());
        }
        let text = self.table.write();
        atomic_write(file, &text).map_err(|e| format!("{}: {e}", file.display()))?;
        self.on_disk = Some(text);
        self.saved = self.table.rows().iter().cloned().collect();
        self.stack.mark_saved();
        self.is_behind = false;
        self.held = None;
        Ok(())
    }

    /// Reads the file if it changed. The rows are taken over if nothing is lost by that, as
    /// a step that can be undone. Returns whether they were.
    pub fn look_at(&mut self, file: &Path) -> Result<bool, String> {
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                // A save writes it again.
                (self.on_disk, self.is_behind, self.disk) = (None, true, None);
                return Ok(false);
            }
            Err(error) => return Err(format!("{}: {error}", file.display())),
        };
        if self.on_disk.as_ref() == Some(&text) {
            self.disk = None;
            return Ok(false);
        }
        let types = std::slice::from_ref(self.table.ty());
        let rows = match Table::parse(&text, types) {
            Ok((table, _)) => Ok(Rc::new(table.rows().to_vec())),
            Err(mistake) => Err(mistake.to_string()),
        };
        let is_free = self.is_free();
        self.disk = Some(DiskChange { text, rows });
        match is_free && self.disk.as_ref().is_some_and(|it| it.error().is_none()) {
            true => self.take_disk().map(|()| true),
            false => Ok(false),
        }
    }

    /// Takes the rows that are on disk. What was here comes back with undo.
    pub fn take_disk(&mut self) -> Result<(), String> {
        let Some(disk) = self.disk.take() else {
            return Ok(());
        };
        match &disk.rows {
            Ok(rows) => {
                let rows = rows.clone();
                // What can be a value comes back with undo.
                self.close_cell();
                self.open = None;
                self.saved = rows.iter().cloned().collect();
                self.replace(rows, "Load from disk");
                self.on_disk = Some(disk.text);
                self.stack.mark_saved();
                self.is_behind = false;
                Ok(())
            }
            Err(error) => {
                let error = error.clone();
                self.disk = Some(disk);
                Err(error)
            }
        }
    }

    /// The next save writes over what is on disk.
    pub fn keep_mine(&mut self) {
        if let Some(disk) = self.disk.take() {
            if let Ok(rows) = disk.rows {
                self.saved = rows.iter().cloned().collect();
            }
            self.on_disk = Some(disk.text);
            self.is_behind = true;
        }
    }
}

/// What a row is sorted by.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Order {
    Number(i128),
    Text(String, String),
}

impl Order {
    fn of((key, row): &(String, Value), by: &SortBy) -> Option<Self> {
        let text = |text: &str| Self::Text(text.to_lowercase(), text.into());
        let SortBy::Field(field) = by else {
            return Some(text(key));
        };
        Some(match row.field(field)? {
            Value::Bool(value) => Self::Number((*value).into()),
            Value::Int(int) => Self::Number(int.value),
            // As `f32::total_cmp` has it.
            Value::F32(number) => {
                let bits = number.to_bits() as i32;
                Self::Number((bits ^ (((bits >> 31) as u32) >> 1) as i32).into())
            }
            Value::Text(value) => text(value),
            Value::Choice(case, _) => text(case),
            _ => return None,
        })
    }
}
