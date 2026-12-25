//! Which server to connect to: `--connect` and `net_config.ron`. Compiled in
//! every build, so that one without the `net` feature can say what it ignores.

use game_shared::net::protocol::ModuleAddr;

const DEFAULT_HOST: &str = "http://127.0.0.1:3000";
const DEFAULT_MODULE: &str = "rust-engine-dev";

/// Optional `net_config.ron` beside the exe (M9 D1): lets a shipped client
/// be repointed at another server with a text editor, no recompile.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(default)]
struct NetConfig {
    host: String,
    module: String,
    #[cfg_attr(feature = "editor", allow(dead_code))]
    auto_connect: bool,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            host: DEFAULT_HOST.to_string(),
            module: DEFAULT_MODULE.to_string(),
            auto_connect: false,
        }
    }
}

impl NetConfig {
    fn parse(s: &str) -> Result<Self, ron::error::SpannedError> {
        // Hand-edited configs (Notepad) often carry a UTF-8 BOM, which RON
        // rejects at 1:1.
        ron::from_str(s.trim_start_matches('\u{feff}'))
    }

    /// `<exe dir>/net_config.ron` (same discovery rule as `game.pak`).
    /// Absent file = defaults; malformed file = warn + defaults, never
    /// crash a shipped client.
    fn load() -> Self {
        let path = match std::env::current_exe() {
            Ok(exe) => match exe.parent() {
                Some(dir) => dir.join("net_config.ron"),
                None => return Self::default(),
            },
            Err(_) => return Self::default(),
        };
        match std::fs::read_to_string(&path) {
            Ok(s) => Self::parse(&s).unwrap_or_else(|e| {
                println!("net: malformed {} ({e}); using defaults", path.display());
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }
}

/// Field-wise precedence (M9 D1): CLI positional > config value. Compiled
/// defaults are already folded into the config's `Default`.
fn resolve_addr(positionals: &[String], cfg: &NetConfig) -> ModuleAddr {
    ModuleAddr {
        host: positionals
            .first()
            .cloned()
            .unwrap_or_else(|| cfg.host.clone()),
        module: positionals
            .get(1)
            .cloned()
            .unwrap_or_else(|| cfg.module.clone()),
    }
}

/// The address of `--connect [host [module]]`; what is missing there comes
/// from `net_config.ron` beside the exe, then from the compiled defaults
/// (M9 D1). The editor pre-fills its Play As Client settings with it (M9.6).
pub fn connect_addr(args: &[String]) -> Option<ModuleAddr> {
    let idx = args.iter().position(|a| a == "--connect")?;
    // Positionals stop at the first `--flag` so e.g. `--connect --net-id b`
    // doesn't read `b` as the module name.
    let positionals: Vec<String> = args[idx + 1..]
        .iter()
        .take_while(|a| !a.starts_with("--"))
        .cloned()
        .collect();
    Some(resolve_addr(&positionals, &NetConfig::load()))
}

/// Where a standalone client connects at startup (M9 D1): `--connect` wins;
/// without it, a config with `auto_connect: true` uses its own host and
/// module (double-click-the-exe multiplayer).
#[cfg(not(feature = "editor"))]
pub fn startup_addr(args: &[String]) -> Option<ModuleAddr> {
    connect_addr(args).or_else(|| {
        let cfg = NetConfig::load();
        cfg.auto_connect.then(|| resolve_addr(&[], &cfg))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn parse_full_config() {
        let c = NetConfig::parse(
            r#"NetConfig(host: "http://example.com", module: "my-game", auto_connect: true)"#,
        )
        .unwrap();
        assert_eq!(c.host, "http://example.com");
        assert_eq!(c.module, "my-game");
        assert!(c.auto_connect);
    }

    #[test]
    fn parse_partial_config_keeps_defaults() {
        let c = NetConfig::parse(r#"NetConfig(module: "my-game")"#).unwrap();
        assert_eq!(c.host, DEFAULT_HOST);
        assert_eq!(c.module, "my-game");
        assert!(!c.auto_connect);
    }

    #[test]
    fn parse_tolerates_utf8_bom() {
        let c = NetConfig::parse("\u{feff}NetConfig(module: \"my-game\")").unwrap();
        assert_eq!(c.module, "my-game");
    }

    #[test]
    fn parse_malformed_is_err() {
        assert!(NetConfig::parse("NetConfig(host: )").is_err());
        assert!(NetConfig::parse("").is_err());
    }

    #[test]
    fn resolve_field_wise_precedence() {
        let cfg = NetConfig {
            host: "http://cfg:3000".into(),
            module: "cfg-module".into(),
            auto_connect: false,
        };
        // Both positionals: CLI wins outright.
        let a = resolve_addr(&args(&["http://cli:3000", "cli-module"]), &cfg);
        assert_eq!(
            (a.host.as_str(), a.module.as_str()),
            ("http://cli:3000", "cli-module")
        );
        // Host only: module still comes from the config.
        let a = resolve_addr(&args(&["http://cli:3000"]), &cfg);
        assert_eq!(
            (a.host.as_str(), a.module.as_str()),
            ("http://cli:3000", "cfg-module")
        );
        // Bare --connect: both from the config.
        let a = resolve_addr(&[], &cfg);
        assert_eq!(
            (a.host.as_str(), a.module.as_str()),
            ("http://cfg:3000", "cfg-module")
        );
    }

    #[test]
    fn resolve_defaults_without_config() {
        let a = resolve_addr(&[], &NetConfig::default());
        assert_eq!(
            (a.host.as_str(), a.module.as_str()),
            (DEFAULT_HOST, DEFAULT_MODULE)
        );
    }
}
