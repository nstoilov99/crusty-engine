//! Two tables that no game has, for tests and pictures of the table editor: one with ten
//! thousand rows, and a data asset. A headless run knows them with `--sample-tables`.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use game_shared::table::{Table, TableRow, TableType};
use schema::Schema;

use crate::engine::utils::atomic_file::atomic_write;

#[derive(Debug, Clone, Copy, PartialEq, Default, Schema)]
pub enum Mood {
    #[default]
    Calm,
    Angry,
}

/// Has a field of each kind that a table can have.
#[derive(Debug, Clone, PartialEq, Default, Schema)]
pub struct Beast {
    pub name: String,
    pub mood: Mood,
    pub can_swim: bool,
    pub legs: i64,
    pub weight: f32,
    #[schema(degrees)]
    pub turn: f32,
    pub title: Option<String>,
    pub loot: Option<f32>,
    pub other: Option<Mood>,
}

impl TableRow for Beast {
    const PATH: &'static str = "data/beasts.table";
}

/// A data asset: one row.
#[derive(Debug, Clone, PartialEq, Default, Schema)]
pub struct Climate {
    #[schema(unit = "\u{b0}C", range(-60.0..=60.0))]
    pub heat: f32,
    pub is_wet: bool,
    #[schema(range(0.0..=1.0))]
    pub clouds: f32,
}

impl TableRow for Climate {
    const PATH: &'static str = "data/climate.table";
    const IS_ASSET: bool = true;
}

static ARE_THERE: AtomicBool = AtomicBool::new(false);

/// The tables that the editor can open.
pub fn types() -> Vec<TableType> {
    let mut types = game_shared::table::types().to_vec();
    if ARE_THERE.load(Ordering::Relaxed) {
        types.extend([TableType::of::<Beast>(), TableType::of::<Climate>()]);
    }
    types
}

pub fn beasts(count: usize) -> Table {
    let row = |at: usize| Beast {
        name: format!("Beast {at}"),
        mood: [Mood::Calm, Mood::Angry][at / 3 % 2],
        can_swim: at.is_multiple_of(4),
        legs: (at % 5 * 2) as i64,
        weight: (at * 7 % 1000) as f32 / 2.0,
        turn: (at % 36 * 10) as f32,
        title: at.is_multiple_of(10).then(|| "the Old".into()),
        loot: at.is_multiple_of(3).then_some(at as f32 / 4.0),
        other: None,
    };
    let rows = (0..count).map(|at| (format!("beast_{at:04}"), row(at)));
    Table::of(&rows.collect())
}

/// Writes both files into the content folder, and lets the editor know them.
pub fn add_to(content: &Path) -> Result<(), String> {
    let climate = Climate {
        heat: 18.0,
        clouds: 0.4,
        ..Default::default()
    };
    let climate = Table::of(&[("climate".to_string(), climate)].into());
    for table in [beasts(10_000), climate] {
        let file = content.join(table.ty().path);
        atomic_write(&file, table.write()).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    ARE_THERE.store(true, Ordering::Relaxed);
    Ok(())
}
