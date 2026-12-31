//! The game server of a visual scenario that has one: with the module, the world and the
//! abilities of this checkout, to publish something else to it from the editor.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::project::root;
use crate::spacetime::{Throwaway, check_cli};
use crate::world::{Division, Filler, publish};

const DATABASE: &str = "verify";

pub struct GameServer {
    run: Throwaway,
    module: Vec<Value>,
}

impl GameServer {
    /// It ends when it is dropped.
    pub fn start() -> Result<Self, String> {
        check_cli(root())?;
        let filler = Filler::build(false, Division::One, DATABASE)?;
        let run = Throwaway::as_hosted()?;
        run.server.start(true)?;
        publish(&run.server, &filler, false)?;
        let module = module(&run)?;
        Ok(Self { run, module })
    }

    /// Makes it the server of the editor's Play settings.
    pub fn client_args(&self) -> [String; 3] {
        ["--connect".into(), self.run.server.url(), DATABASE.into()]
    }

    /// Whether these questions have these answers, and it is still the same module.
    pub fn check(&self, answers: &BTreeMap<String, String>) -> Result<(), String> {
        if self.module.is_empty() || module(&self.run)? != self.module {
            return Err("the run changed the module of its server".into());
        }
        for (query, answer) in answers {
            let expected: Vec<Value> =
                serde_json::from_str(answer).map_err(|e| format!("'{answer}': {e}"))?;
            let rows = self.run.server.rows(DATABASE, query)?;
            if rows != expected {
                let rows = Value::Array(rows);
                return Err(format!("'{query}' answers {rows}, not {answer}"));
            }
        }
        println!("  server    match");
        Ok(())
    }
}

fn module(run: &Throwaway) -> Result<Vec<Value>, String> {
    let query = "SELECT program_hash FROM st_module";
    run.server.rows(DATABASE, query)
}
