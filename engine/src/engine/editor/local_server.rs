//! The commands that start a game server on this machine and publish to one,
//! for "Host a Game", the table editor and the build dialog.

use std::process::Command;

use game_shared::net::local::local_port;

/// `cargo xtask host`: starts the server on a port of this machine unless it
/// is running, and publishes the module to it.
pub fn host_command(port: u16, module: &str) -> Command {
    let mut command = Command::new("cargo");
    command.args(["--quiet", "xtask", "host", "--port", &port.to_string()]);
    command.args(["--module", module]);
    command
}

/// `cargo xtask publish-data`: gives a server that runs on this machine the saved tables that
/// it has too, and not the module. They are those of the project that is open, which is the
/// folder that the editor runs in. One line on its output for each database.
pub fn publish_data_command(port: u16, module: &str) -> Command {
    let mut command = Command::new("cargo");
    let port = port.to_string();
    command.args(["--quiet", "xtask", "publish-data", "--port", &port]);
    command.args(["--module", module, "--content", "content"]);
    command
}

/// Publishes the module: here with [`host_command`], to a server elsewhere
/// with `server/publish.ps1` and the user's login.
pub fn publish_command(server_uri: &str, module: &str) -> Command {
    if let Some(port) = local_port(server_uri) {
        return host_command(port, module);
    }
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-ExecutionPolicy", "Bypass"]);
    command.args(["-File", "server/publish.ps1"]);
    command.args(["-Server", server_uri, "-Module", module]);
    command
}
