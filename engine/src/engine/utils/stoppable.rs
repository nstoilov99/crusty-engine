//! Work in another program that a user can stop, such as a build of the game. A program like
//! cargo starts others, and all of them have to end.

use std::io;
use std::process::{Child, Command, ExitStatus};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Handed to the work, and kept by who may stop it. Once it is stopped it stays so: each work
/// gets a new one.
#[derive(Clone, Default)]
pub struct Stop {
    state: Arc<Mutex<State>>,
    is_never: bool,
}

#[derive(Default)]
struct State {
    is_stopped: bool,
    /// The program that runs for it.
    child: Option<u32>,
}

impl Stop {
    /// For a command in a terminal: what it starts belongs to that, and ends with its Ctrl+C.
    pub fn never() -> Self {
        Self {
            is_never: true,
            ..Self::default()
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_stopped(&self) -> bool {
        self.state().is_stopped
    }

    /// Ends the program that runs now with all that it started, and lets no other one start.
    pub fn stop(&self) {
        let mut state = self.state();
        state.is_stopped = true;
        if let Some(child) = state.child.filter(|_| !self.is_never) {
            end_with_children(child);
        }
    }

    /// Starts `command`. An error if the work is stopped already.
    pub fn spawn(&self, command: &mut Command) -> io::Result<Child> {
        // A group of its own, which can be ended as a whole.
        #[cfg(unix)]
        if !self.is_never {
            std::os::unix::process::CommandExt::process_group(command, 0);
        }
        let mut state = self.state();
        if state.is_stopped {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
        }
        let child = command.spawn()?;
        state.child = Some(child.id());
        Ok(child)
    }

    /// Waits for what [`spawn`](Self::spawn) started. A program that is gone gives its number
    /// free, so nobody may stop it from then on: the two go together.
    pub fn wait(&self, child: &mut Child) -> io::Result<ExitStatus> {
        loop {
            let mut state = self.state();
            let ended = child.try_wait();
            if !matches!(ended, Ok(None)) {
                state.child = None;
            }
            drop(state);
            if let Some(status) = ended? {
                return Ok(status);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Starts a program that goes on by itself. Somebody waits for its end: on Unix it stays in the
/// list of the processes until then. Returns its number.
pub fn spawn_apart(command: &mut Command) -> io::Result<u32> {
    let mut child = command.spawn()?;
    let id = child.id();
    // Without the thread it only stays in that list.
    let _ = std::thread::Builder::new()
        .name("wait for a program".into())
        .spawn(move || child.wait());
    Ok(id)
}

fn end_with_children(child: u32) {
    #[cfg(unix)]
    let mut command = {
        let mut command = Command::new("kill");
        command.args(["-TERM", "--", &format!("-{child}")]);
        command
    };
    #[cfg(windows)]
    let mut command = {
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new("taskkill");
        command.args(["/T", "/F", "/PID", &child.to_string()]);
        std::os::windows::process::CommandExt::creation_flags(&mut command, NO_WINDOW);
        command
    };
    // If it does not work, the program goes on to its end, and what it made is not used.
    let _ = command.output();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Read;
    use std::process::Stdio;

    #[test]
    fn a_stop_ends_what_the_program_has_started_too() {
        let stop = Stop::default();
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 60 & echo started; wait"]);
        let child = stop.spawn(command.stdout(Stdio::piped()));
        let mut child = child.expect("there is a shell");
        let mut output = child.stdout.take().expect("piped");
        let mut start = [0; 7];
        output.read_exact(&mut start).expect("it says so");

        stop.stop();
        // `sleep` has the pipe too: it only ends when both are gone.
        let mut rest = String::new();
        output.read_to_string(&mut rest).expect("closed");
        let status = stop.wait(&mut child).expect("it ended");
        assert!(!status.success() && stop.is_stopped());
        assert!(stop.spawn(&mut Command::new("true")).is_err(), "no other");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn nothing_is_left_of_a_program_that_has_ended() {
        let id = spawn_apart(&mut Command::new("true")).expect("there");
        let process = std::path::PathBuf::from(format!("/proc/{id}"));
        for _ in 0..1000 {
            if !process.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it is still in the list");
    }

    #[test]
    fn work_that_nobody_stops_ends_by_itself() {
        let stop = Stop::default();
        let mut child = stop.spawn(&mut Command::new("true")).expect("there");
        assert!(stop.wait(&mut child).expect("it ended").success());
        stop.stop();
        assert!(stop.is_stopped(), "nothing is left to end");
    }
}
