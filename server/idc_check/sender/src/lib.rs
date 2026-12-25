//! Calls `idc_receiver::receive` in another database and records each result.
//! `cargo xtask idc-check` generates `remote_bindings` and runs both.

mod remote_bindings;
use remote_bindings::receiver;
use spacetimedb::{reducer, table, Identity, ReducerContext, Table};

// The table `receive_outbox`: `msg_id`, `target` and a column for every
// parameter of `receive`. Inserting a row queues the call.
spacetimedb::outbox!(receiver::receive);

#[table(accessor = result_log, public)]
pub struct ResultLog {
    // Not `msg_id`: a result that comes twice must show as two rows.
    #[primary_key]
    #[auto_inc]
    id: u64,
    text: String,
    /// Empty for a call that was accepted.
    error: String,
}

#[reducer]
pub fn send(ctx: &ReducerContext, target: Identity, text: String) {
    ctx.db.receive_outbox().insert(ReceiveOutbox {
        msg_id: 0,
        target: receiver::Identity(target),
        text,
    });
}

#[reducer(on_result(receive_outbox))]
pub fn on_receive_result(ctx: &ReducerContext, row: ReceiveOutbox, result: Result<(), String>) {
    ctx.db.result_log().insert(ResultLog {
        id: 0,
        text: row.text,
        error: result.err().unwrap_or_default(),
    });
}
