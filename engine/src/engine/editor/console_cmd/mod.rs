//! Console Command System
//!
//! A modular, extensible console command system for the engine.
//! Commands can be registered from any subsystem and executed via the console UI.
//!
//! # Architecture
//!
//! - `ConsoleCommand` trait: Interface all commands implement
//! - `CommandRegistry`: Stores and looks up commands by name/alias
//! - `CommandContext`: Execution context with access to engine state
//! - `ConsoleCommandSystem`: Main system orchestrating execution
//!
//! # Example
//!
//! ```ignore
//! // Create system (registers built-in commands)
//! let mut system = ConsoleCommandSystem::new();
//!
//! // Execute a command
//! let mut ctx = CommandContext::minimal();
//! let output = system.execute("echo hello", &mut ctx);
//! ```

mod builtin;
mod command;
mod context;
mod history;
mod parser;
mod registry;

pub use command::{ArgSpec, CommandMeta, CommandResult, ConsoleCommand};
pub use context::CommandContext;
pub use history::InputHistory;
pub use parser::{args, parse_input, ParsedInput};
pub use registry::CommandRegistry;

use crate::engine::editor::console::LogMessage;

/// Main console command system
///
/// Owns the registry and history. Created once in App::new().
pub struct ConsoleCommandSystem {
    /// Command registry
    pub registry: CommandRegistry,
    /// Input history for recall
    pub history: InputHistory,
}

impl ConsoleCommandSystem {
    /// Create a new console command system with built-in commands
    pub fn new() -> Self {
        let mut system = Self {
            registry: CommandRegistry::new(),
            history: InputHistory::default(),
        };

        // Register built-in commands
        builtin::register_builtins(&mut system.registry);

        system
    }

    /// Execute a command from raw input string
    ///
    /// Returns output messages to append to console log.
    pub fn execute(&mut self, input: &str, ctx: &mut CommandContext) -> Vec<LogMessage> {
        // Add to history
        self.history.push(input.to_string());

        // Parse input
        let Some(parsed) = parse_input(input) else {
            return vec![];
        };

        // Look up command
        let Some(command) = self.registry.get(&parsed.command) else {
            return vec![LogMessage::error(format!(
                "Unknown command “{}”. Type “help” for the commands.",
                parsed.command
            ))];
        };

        // Convert args for execution
        let arg_refs: Vec<&str> = parsed.args.iter().map(|s| s.as_str()).collect();

        // Execute
        let result = command.execute(ctx, &arg_refs);

        // Collect output
        let mut output = std::mem::take(&mut ctx.output);

        match result {
            CommandResult::Success(Some(msg)) => {
                // Handle special commands
                if msg == "__CLEAR__" {
                    // Return empty - caller checks for this
                    return vec![LogMessage::info("__CLEAR__")];
                } else if msg == "__HELP__" {
                    output.push(LogMessage::info(self.registry.list()));
                } else if let Some(cmd_name) = msg.strip_prefix("__HELP__:") {
                    // Detailed help for a specific command
                    if let Some(cmd) = self.registry.get(cmd_name) {
                        let meta = cmd.meta();
                        output.push(LogMessage::info(meta.help));
                        if !meta.aliases.is_empty() {
                            let short = meta.aliases.join(", ");
                            output.push(LogMessage::info(format!("Short: {short}")));
                        }
                    } else {
                        output.push(LogMessage::error(format!("Unknown command “{}”", cmd_name)));
                    }
                } else if !msg.is_empty() {
                    output.push(LogMessage::info(msg));
                }
            }
            CommandResult::Success(None) => {}
            CommandResult::Error(msg) => {
                output.push(LogMessage::error(msg));
            }
            CommandResult::Output(lines) => {
                for line in lines {
                    output.push(LogMessage::info(line));
                }
            }
        }

        as_one(output)
    }

    /// Get all command names for autocomplete
    pub fn command_names(&self) -> Vec<&str> {
        self.registry.all_names()
    }
}

/// What a command says is one message of several lines, and not one for each. Empty lines go.
fn as_one(output: Vec<LogMessage>) -> Vec<LogMessage> {
    let mut all: Vec<LogMessage> = Vec::new();
    for mut message in output {
        let lines: Vec<&str> = message.text.lines().filter(|it| !it.is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        message.text = lines.join("\n");
        match all.last_mut() {
            Some(last) if last.level == message.level && last.source == message.source => {
                last.text.push('\n');
                last.text.push_str(&message.text);
            }
            _ => all.push(message),
        }
    }
    all
}

impl Default for ConsoleCommandSystem {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(command: &str) -> Vec<LogMessage> {
        let mut ctx = CommandContext::minimal();
        ConsoleCommandSystem::new().execute(command, &mut ctx)
    }

    #[test]
    fn the_answer_of_a_command_is_one_message_without_empty_lines() {
        for command in ["help", "help help", "help stat", "echo one"] {
            let said = answer(command);
            assert_eq!(said.len(), 1, "{command}");
            assert!(said[0].text.lines().all(|it| !it.is_empty()), "{command}");
        }
        let mixed = ["a", "b"].map(LogMessage::info).into_iter();
        let mixed = mixed.chain([LogMessage::error("c")]).collect();
        let texts: Vec<_> = as_one(mixed).into_iter().map(|it| it.text).collect();
        assert_eq!(texts, ["a\nb", "c"]);
    }

    #[test]
    fn help_has_each_command_with_its_words_in_one_column() {
        let said = answer("help").remove(0).text;
        let rows: Vec<&str> = said.lines().collect();
        let rows = &rows[1..rows.len() - 1];
        let system = ConsoleCommandSystem::new();
        assert_eq!(rows.len(), system.registry.all_commands().count());
        let clear = rows.iter().find(|it| it.starts_with("clear")).unwrap();
        let column = clear.find("Clear").unwrap();
        for row in rows {
            assert_eq!(&row[column - 1..column], " ", "{row}");
            assert_ne!(&row[column..column + 1], " ", "{row}");
        }
    }
}
