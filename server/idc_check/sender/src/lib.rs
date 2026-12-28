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

/// When a burst was queued.
#[table(accessor = burst, public)]
pub struct Burst {
    at_micros: i64,
}

/// Queues `count` calls in one transaction. Their texts are 0, 1, 2, …
#[reducer]
pub fn send_burst(ctx: &ReducerContext, target: Identity, count: u32) {
    ctx.db.burst().insert(Burst {
        at_micros: ctx.timestamp.to_micros_since_unix_epoch(),
    });
    for n in 0..count {
        send(ctx, target, n.to_string());
    }
}

#[reducer(on_result(receive_outbox))]
pub fn on_receive_result(ctx: &ReducerContext, row: ReceiveOutbox, result: Result<(), String>) {
    ctx.db.result_log().insert(ResultLog {
        id: 0,
        text: row.text,
        error: result.err().unwrap_or_default(),
    });
}
