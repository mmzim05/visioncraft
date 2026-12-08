//! Breakpoints and stepping for scans the user starts by hand.
//!
//! A scan stops before a node that has a breakpoint, or before the next node after a step, and
//! waits until it is told to go on. Only a deactivated runtime stops: an activated one is running
//! a process and must never wait for a person (DESIGN.md allows debugging while deactivated only).

use std::collections::BTreeSet;
use std::sync::{Condvar, Mutex};

use visioncore::NodeId;

#[derive(Default)]
struct State {
    breakpoints: BTreeSet<NodeId>,
    /// Stop before the next node, whichever it is.
    step: bool,
    paused_at: Option<NodeId>,
    go: bool,
}

/// The breakpoints and the pause of the scan thread.
#[derive(Default)]
pub struct Debugger {
    state: Mutex<State>,
    changed: Condvar,
}

fn locked(state: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Debugger {
    /// Replaces the nodes a scan stops before.
    pub fn set_breakpoints(&self, nodes: BTreeSet<NodeId>) {
        locked(&self.state).breakpoints = nodes;
    }

    /// The node the scan waits before, if it waits.
    #[must_use]
    pub fn paused_at(&self) -> Option<NodeId> {
        locked(&self.state).paused_at
    }

    /// Lets a waiting scan go on. With `step` it stops again before the next node.
    pub fn resume(&self, step: bool) {
        let mut state = locked(&self.state);
        state.step = step;
        state.go = true;
        self.changed.notify_all();
    }

    /// Asks the scan thread to stop before the next node, as a step does.
    pub fn step_next(&self) {
        locked(&self.state).step = true;
    }

    /// Called when a scan ends: a step that found no node left to stop before ends with the scan,
    /// so the next scan does not stop on its own.
    pub fn scan_ended(&self) {
        locked(&self.state).step = false;
    }

    /// Called by the scan thread before a top-level node runs. Waits while a breakpoint or a step
    /// says so, unless `enabled` is false.
    pub fn before_node(&self, node: NodeId, enabled: bool) {
        if !enabled {
            return;
        }
        let mut state = locked(&self.state);
        if !(state.step || state.breakpoints.contains(&node)) {
            return;
        }
        state.step = false;
        state.paused_at = Some(node);
        state.go = false;
        self.changed.notify_all();
        while !state.go {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        state.paused_at = None;
    }
}
