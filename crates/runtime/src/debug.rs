//! Breakpoints and stepping for scans the user starts by hand.
//!
//! A scan stops before a node that has a breakpoint, or before the next node after a step, and
//! waits until it is told to go on. Only a deactivated runtime stops: an activated one is running
//! a process and must never wait for a person (DESIGN.md allows debugging while deactivated only).

use parking_lot::{Condvar, Mutex};
use std::collections::BTreeSet;

use visioncore::NodeId;

#[derive(Default)]
struct State {
    breakpoints: BTreeSet<NodeId>,
    /// Stop before the next node, whichever it is.
    step: bool,
    /// The path of the node the scan waits before: the folders and function block instances it
    /// is inside, then the node.
    paused_at: Option<Vec<NodeId>>,
    go: bool,
}

/// The breakpoints and the pause of the scan thread.
#[derive(Default)]
pub struct Debugger {
    state: Mutex<State>,
    changed: Condvar,
}

impl Debugger {
    /// Replaces the nodes a scan stops before.
    pub fn set_breakpoints(&self, nodes: BTreeSet<NodeId>) {
        self.state.lock().breakpoints = nodes;
    }

    /// The node the scan waits before, if it waits.
    #[must_use]
    pub fn paused_at(&self) -> Option<NodeId> {
        self.state
            .lock()
            .paused_at
            .as_ref()
            .and_then(|path| path.last().copied())
    }

    /// The path to the node the scan waits before, if it waits: the folders and function block
    /// instances it is inside, then the node itself.
    #[must_use]
    pub fn paused_path(&self) -> Option<Vec<NodeId>> {
        self.state.lock().paused_at.clone()
    }

    /// Lets a waiting scan go on. With `step` it stops again before the next node.
    pub fn resume(&self, step: bool) {
        let mut state = self.state.lock();
        state.step = step;
        state.go = true;
        self.changed.notify_all();
    }

    /// Whether a scan might stop: a breakpoint is set or a step is asked for. Such a scan must run
    /// its nodes one at a time, or it would stop after a node instead of before it.
    #[must_use]
    pub fn armed(&self) -> bool {
        let state = self.state.lock();
        state.step || !state.breakpoints.is_empty()
    }

    /// Asks the scan thread to stop before the next node, as a step does.
    pub fn step_next(&self) {
        self.state.lock().step = true;
    }

    /// Called when a scan ends: a step that found no node left to stop before ends with the scan,
    /// so the next scan does not stop on its own.
    pub fn scan_ended(&self) {
        self.state.lock().step = false;
    }

    /// Called by the scan thread before a node runs, at any depth: `path` is the node's path. Waits
    /// while a breakpoint on the node (by its id) or a step says so, unless `enabled` is false.
    pub fn before_node(&self, path: &[NodeId], enabled: bool) {
        let Some(node) = path.last() else {
            return;
        };
        if !enabled {
            return;
        }
        let mut state = self.state.lock();
        if !(state.step || state.breakpoints.contains(node)) {
            return;
        }
        state.step = false;
        state.paused_at = Some(path.to_vec());
        state.go = false;
        self.changed.notify_all();
        while !state.go {
            self.changed.wait(&mut state);
        }
        state.paused_at = None;
    }
}
