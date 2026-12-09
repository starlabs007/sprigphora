//! [`CancelHandle`]: stops a remote command and the processes that it
//! started (TDD §10.3, issue #147).

use std::{
    io,
    process::{Child, Command},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use rustix::process::{Pid, Signal, kill_process_group};

use crate::cli::lock;

/// How long a cancelled command has to stop after `SIGTERM` before it gets
/// `SIGKILL`. `SIGTERM` lets git remove its lock files (`index.lock`, ref
/// locks), so the next command does not fail with `Refusal::Locked`; a
/// helper that does not stop on it is killed after this time.
pub const CANCEL_GRACE: Duration = Duration::from_secs(2);

/// Stops a remote command (`fetch`, `pull`, `push`) from another thread.
/// Cheap to clone: all clones stop the same command.
///
/// The command runs in a process group of its own, so a cancel stops git
/// and the processes that it started (`ssh`, credential helpers, hooks):
/// first `SIGTERM`, then `SIGKILL` after [`CANCEL_GRACE`]. A cancel before
/// the command starts keeps it from starting. The method then gives
/// `GitError::Cancelled`, unless git ended without an error first.
#[derive(Clone, Debug, Default)]
pub struct CancelHandle(Arc<Mutex<State>>);

#[derive(Debug, Default)]
struct State {
    cancelled: bool,
    /// The process group of the running command. Set from the start of
    /// the command until its main process ended but is not yet reaped:
    /// until then no other process can get its id.
    group: Option<Pid>,
}

/// Why [`CancelHandle::spawn`] did not start the command.
pub(crate) enum SpawnError {
    Cancelled,
    Io(io::Error),
}

impl CancelHandle {
    /// A handle for a command that has not started.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stop the command, or keep it from starting. Does not wait for it to
    /// stop.
    pub fn cancel(&self) {
        let mut state = lock(&self.0);
        state.cancelled = true;
        let Some(group) = state.group else {
            return;
        };
        signal(group, Signal::TERM);
        drop(state);
        let handle = self.clone();
        thread::spawn(move || {
            thread::sleep(CANCEL_GRACE);
            // The lock is held until the signal is sent: the command cannot
            // end and be reaped (which frees its id) between the check and
            // the signal (#155 review).
            let state = lock(&handle.0);
            if state.group == Some(group) {
                signal(group, Signal::KILL);
            }
            drop(state);
        });
    }

    /// Whether [`cancel`](Self::cancel) was called.
    pub fn is_cancelled(&self) -> bool {
        lock(&self.0).cancelled
    }

    /// Start `command` in a process group of its own, unless the handle is
    /// cancelled. Under the lock, so a cancel at the same time either keeps
    /// it from starting or stops it.
    pub(crate) fn spawn(&self, command: &mut Command) -> Result<Child, SpawnError> {
        use std::os::unix::process::CommandExt as _;

        let mut state = lock(&self.0);
        if state.cancelled {
            return Err(SpawnError::Cancelled);
        }
        // 0: a new group with the id of the child.
        let child = command.process_group(0).spawn().map_err(SpawnError::Io)?;
        state.group = Some(Pid::from_child(&child));
        Ok(child)
    }

    /// Kill the running command at once (`SIGKILL` to its group), for
    /// example when the progress callback panicked: nothing reads its
    /// output any more. Not a cancel: [`is_cancelled`](Self::is_cancelled)
    /// does not change.
    pub(crate) fn kill(&self) {
        let state = lock(&self.0);
        if let Some(group) = state.group {
            signal(group, Signal::KILL);
        }
        drop(state);
    }

    /// The main process ended (it is not reaped yet): a cancel from now on
    /// sends no signal.
    pub(crate) fn ended(&self) {
        lock(&self.0).group = None;
    }
}

/// Send `signal` to the process group `group`. An error (the group is gone)
/// changes nothing.
fn signal(group: Pid, signal: Signal) {
    if let Err(err) = kill_process_group(group, signal) {
        tracing::debug!(%err, "signal to a git process group");
    }
}
