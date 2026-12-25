//! The database that `idc_sender` calls. See `cargo xtask idc-check`.

use spacetimedb::{reducer, table, ReducerContext, Table};

#[table(accessor = received, public)]
pub struct Received {
    #[primary_key]
    #[auto_inc]
    id: u64,
    text: String,
}

#[reducer]
pub fn receive(ctx: &ReducerContext, text: String) -> Result<(), String> {
    if text == "fail" {
        return Err("refused".into());
    }
    ctx.db.received().insert(Received { id: 0, text });
    Ok(())
}
