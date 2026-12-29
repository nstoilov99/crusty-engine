//! Backend-neutral networking seam (M5 Net-A, ADR-014).
//!
//! Pure data and pure logic only — no socket, no SpacetimeDB types. The
//! client backend (`game_client_net`) and the server module both depend on
//! this; a renet/QUIC fallback backend would implement the same trait.
//!
//! Identity semantics are defined by `docs/roadmap/M5-WORLD-IDENTITY-CONTRACT.md`.

pub mod local;
pub mod packed_pose;
pub mod protocol;
pub mod schema;
pub mod traits;

pub use local::*;
pub use protocol::*;
pub use schema::*;
pub use traits::*;

/// Whether a client can be sent to this server: its address, and the name of the
/// module as SpacetimeDB allows it.
pub fn check_server(server_uri: &str, module: &str) -> Result<(), String> {
    let valid_module = !module.is_empty()
        && !module.starts_with('-')
        && !module.ends_with('-')
        && !module.contains("--")
        && module
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !valid_module {
        return Err(format!(
            "invalid module name '{module}' (lowercase alphanumeric, single '-' separators)"
        ));
    }
    let host = server_uri
        .strip_prefix("http://")
        .or_else(|| server_uri.strip_prefix("https://"));
    if host.is_none_or(|host| host.is_empty() || host.starts_with([':', '/']) || host.contains(' '))
    {
        return Err(format!(
            "invalid server URI '{server_uri}' (must be http(s)://<host>)"
        ));
    }
    Ok(())
}
