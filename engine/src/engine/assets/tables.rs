//! The [tables](game_shared::table) of the content folder and of a package.

use super::asset_source::AssetFiles;
use super::packed_tree;
use game_shared::table::{CheckedTable, Mistake, TableType};
use schema::Node;

const TABLE: &str = "table";

/// Reads a table from its place. An error has all its mistakes, one in a line.
pub fn read(files: &AssetFiles, ty: &TableType) -> Result<CheckedTable, String> {
    let path = ty.path;
    let file = files.read_bytes(path).map_err(|e| e.to_string())?;
    parse(&file, std::slice::from_ref(ty)).map_err(|mistakes| {
        let lines = mistakes.lines().map(|line| format!("'{path}': {line}"));
        lines.collect::<Vec<_>>().join("\n")
    })
}

/// What the game and `check-tables` say of a table, so that two can be compared.
pub fn summary(table: &CheckedTable) -> String {
    let rows = table.table().rows().len();
    format!("{rows} rows, hash {:016x}", table.hash())
}

/// Reads either form.
pub fn parse(file: &[u8], types: &[TableType]) -> Result<CheckedTable, String> {
    let table = match content_format::is_binary(file) {
        true => CheckedTable::from_node(&packed_tree::read(TABLE, file)?, types),
        false => {
            let text = std::str::from_utf8(file).map_err(|e| e.to_string())?;
            CheckedTable::parse(text, types)
        }
    };
    table.map_err(|mistakes| {
        let lines = mistakes.iter().map(Mistake::to_string);
        lines.collect::<Vec<_>>().join("\n")
    })
}

/// The binary form of a file of either, without the fields that this program does not know:
/// the game does nothing with them.
pub fn to_binary(file: &[u8], types: &[TableType]) -> Result<Vec<u8>, String> {
    let text = parse(file, types)?.write_known();
    let tree = Node::parse(&text).map_err(|e| e.to_string())?;
    packed_tree::to_binary(TABLE, tree)
}
