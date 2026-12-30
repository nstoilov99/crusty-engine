//! `cargo xtask check-tables`: whether the game can take the tables of a content folder.

use crate::{at, Log};
use game_shared::table::{Table, TableType};
use rust_engine::engine::utils::atomic_file::atomic_write;
use std::path::Path;

/// Says what each table is, or all that is wrong with it. `write` brings one without a
/// mistake to the form that the editor saves. Returns whether all are right.
pub fn check(content: &Path, types: &[TableType], write: bool, log: Log) -> Result<bool, String> {
    let mut paths = Vec::new();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        let dir = content.join(&folder);
        for entry in std::fs::read_dir(&dir).map_err(at(&dir))? {
            let entry = entry.map_err(at(&dir))?;
            let path = format!("{folder}{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                folders.push(path + "/");
            } else if path.to_lowercase().ends_with(".table") {
                paths.push(path);
            }
        }
    }
    paths.sort();
    let mut are_right = true;
    for ty in types
        .iter()
        .filter(|ty| !paths.iter().any(|path| path == ty.path))
    {
        log(format!("{}: it is missing", ty.path));
        are_right = false;
    }
    for path in paths {
        let checked = check_file(content, &path, types, write, log);
        are_right &= checked.unwrap_or_else(|error| {
            log(format!("{path}: {error}"));
            false
        });
    }
    Ok(are_right)
}

/// An error is the only thing that there is to say about the file.
fn check_file(
    content: &Path,
    path: &str,
    types: &[TableType],
    write: bool,
    log: Log,
) -> Result<bool, String> {
    let file = content.join(path);
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let (table, mistakes) = Table::parse(&text, types).map_err(|e| e.to_string())?;
    for mistake in &mistakes {
        log(format!("{path}: {mistake}"));
    }
    for (row, field) in table.unknown_fields() {
        log(format!("{path}: {row}, {field}: nothing reads it"));
    }
    let (key, place) = (&table.ty().row.key, table.ty().path);
    if place != path {
        return Err(format!("the game reads the table {key} from {place}"));
    }
    let saved = table.write();
    let Ok(table) = table.checked() else {
        return Ok(false);
    };
    if saved != text && !write {
        return Err("the editor would save it in another form: --write does it now".into());
    }
    if saved != text {
        atomic_write(&file, saved).map_err(|e| e.to_string())?;
        log(format!("{path}: written as the editor saves it"));
    }
    let rows = table.table().rows().len();
    log(format!("{path}: {rows} rows, hash {:016x}", table.hash()));
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::table::types;
    use std::sync::Mutex;

    #[test]
    fn says_what_is_wrong_and_writes_only_what_is_right() {
        let dir = std::env::temp_dir().join(format!("crusty_tables_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("data")).expect("a folder of its own");
        let check = |write| {
            let lines = Mutex::new(Vec::new());
            let log = |line| lines.lock().unwrap().push(line);
            let are_right = check(&dir, types(), write, &log).expect("readable");
            (are_right, lines.into_inner().unwrap())
        };
        let file = dir.join(types()[0].path);
        let put = |text: &str| std::fs::write(&file, text).expect("written");
        let one = |line: &str| (false, vec![line.to_string()]);

        assert_eq!(check(true), one("data/abilities.table: it is missing"));
        put("(table: ");
        let (are_right, lines) = check(true);
        assert!(!are_right && lines[0].starts_with("data/abilities.table: line 1, column 9: "));

        // Another form, first with a mistake.
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let good = std::fs::read_to_string(content.join(types()[0].path)).expect("there");
        let other = good.replace("slot: 1", "slot: 0x1, note: 1");
        put(&other.replace("slot: 4", "slot: 9"));
        let (are_right, lines) = check(true);
        assert!(!are_right && lines.len() == 2, "{lines:?}");
        assert!(lines[0].ends_with("heal, slot: it has to be from 1 to 4"));
        assert!(lines[1].ends_with("strike, note: nothing reads it"));

        put(&other);
        let (are_right, lines) = check(false);
        assert!(
            !are_right && lines[1].ends_with("--write does it now"),
            "{lines:?}"
        );
        assert!(check(true).0);
        let written = std::fs::read_to_string(&file).expect("there");
        assert!(written.contains("slot: 1,") && written.contains("note: 1,"));
        assert!(check(false).0);

        std::fs::write(dir.join("other.table"), &other).expect("written");
        std::fs::write(dir.join("a.table"), b"\xff").expect("written");
        let (are_right, lines) = check(true);
        assert!(lines[0].starts_with("a.table: "), "{lines:?}");
        let there = std::fs::read_to_string(dir.join("other.table"));
        assert_eq!(there.expect("there"), other);
        let elsewhere = "other.table: the game reads the table Ability from data/abilities.table";
        assert!(
            !are_right && lines.iter().any(|line| line == elsewhere),
            "{lines:?}"
        );
        std::fs::remove_dir_all(&dir).expect("removed");
    }
}
