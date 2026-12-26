//! The game server on this machine, which clients and the editor join unless
//! told otherwise.

/// The server that `cargo xtask host` runs, and the database it publishes. An
/// xtask test compares both.
pub const LOCAL_HOST: &str = "http://127.0.0.1:3100";
pub const LOCAL_MODULE: &str = "rust-engine-dev";

/// The port of a server on this machine; `None` for any other host.
pub fn local_port(host: &str) -> Option<u16> {
    let address = host.strip_prefix("http://")?.trim_end_matches('/');
    let (name, port) = address.split_once(':').unwrap_or((address, "80"));
    let local = name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost");
    port.parse().ok().filter(|_| local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_machine_has_a_local_port() {
        assert_eq!(local_port(LOCAL_HOST), Some(3100));
        assert_eq!(local_port("http://Localhost:3000/"), Some(3000));
        assert_eq!(local_port("http://127.0.0.1"), Some(80));
        for other in [
            "https://maincloud.spacetimedb.com",
            "http://192.168.0.2:3100",
            "http://localhost.example.com:3100",
            "http://127.0.0.1:x",
            "maincloud",
            "",
        ] {
            assert_eq!(local_port(other), None, "{other}");
        }
    }
}
