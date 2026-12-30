//! Which server to connect to: `--connect` and `net_config.ron`. Compiled in
//! every build, so that one without the `net` feature can say what it ignores.

use game_shared::net::protocol::{ModuleAddr, NetConfig};

fn parse(s: &str) -> Result<NetConfig, ron::error::SpannedError> {
    // Hand-edited configs (Notepad) often carry a UTF-8 BOM, which RON
    // rejects at 1:1.
    ron::from_str(s.trim_start_matches('\u{feff}'))
}

/// Optional `<exe dir>/net_config.ron` (same discovery rule as `game.pak`; M9
/// D1): lets a shipped client be repointed at another server with a text editor,
/// no recompile. Absent file = defaults; malformed file = warn + defaults, never
/// crash a shipped client.
fn load() -> NetConfig {
    let program = std::env::current_exe().ok();
    let Some(path) = program.and_then(|exe| Some(exe.parent()?.join("net_config.ron"))) else {
        return NetConfig::default();
    };
    match std::fs::read_to_string(&path) {
        Ok(s) => parse(&s).unwrap_or_else(|e| {
            println!("net: malformed {} ({e}); using defaults", path.display());
            NetConfig::default()
        }),
        Err(_) => NetConfig::default(),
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

/// The value of `flag`, if it is there and has one.
#[cfg(feature = "net")]
pub fn option<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let at = args.iter().position(|a| a == flag)?;
    let value = args.get(at + 1)?;
    (!value.is_empty() && !value.starts_with("--")).then_some(value)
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
    Some(resolve_addr(&positionals, &load()))
}

/// Where a standalone client connects at startup (M9 D1): `--connect` wins;
/// without it, a config with `auto_connect: true` uses its own host and
/// module (double-click-the-exe multiplayer).
#[cfg(not(feature = "editor"))]
pub fn startup_addr(args: &[String]) -> Option<ModuleAddr> {
    connect_addr(args).or_else(|| {
        let cfg = load();
        cfg.auto_connect.then(|| resolve_addr(&[], &cfg))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::net::local::{LOCAL_HOST, LOCAL_MODULE};

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn parse_full_config() {
        let c = parse(
            r#"NetConfig(host: "http://example.com", module: "my-game", auto_connect: true)"#,
        )
        .unwrap();
        assert_eq!(c.host, "http://example.com");
        assert_eq!(c.module, "my-game");
        assert!(c.auto_connect);
    }

    #[test]
    fn parse_partial_config_keeps_defaults() {
        let c = parse(r#"NetConfig(module: "my-game")"#).unwrap();
        assert_eq!(c.host, LOCAL_HOST);
        assert_eq!(c.module, "my-game");
        assert!(!c.auto_connect);
    }

    #[test]
    fn parse_tolerates_utf8_bom() {
        let c = parse("\u{feff}NetConfig(module: \"my-game\")").unwrap();
        assert_eq!(c.module, "my-game");
    }

    #[test]
    fn parse_malformed_is_err() {
        assert!(parse("NetConfig(host: )").is_err());
        assert!(parse("").is_err());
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

    #[cfg(feature = "net")]
    #[test]
    fn an_option_has_the_value_after_it() {
        let args = args(&[
            "--connect",
            "h",
            "w-1",
            "--world",
            "w",
            "--net-id",
            "--smoke",
        ]);
        assert_eq!(option(&args, "--world"), Some("w"));
        assert_eq!(option(&args, "--net-id"), None);
        assert_eq!(option(&args, "--scene"), None);
        assert_eq!(option(&["--world".into(), String::new()], "--world"), None);
    }

    #[test]
    fn resolve_defaults_without_config() {
        let a = resolve_addr(&[], &NetConfig::default());
        assert_eq!(
            (a.host.as_str(), a.module.as_str()),
            (LOCAL_HOST, LOCAL_MODULE)
        );
    }
}
