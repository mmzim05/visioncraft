//! Undo and redo of edits to the program. The studio keeps a job together with its sheet as one
//! step, so a typed cell can be undone like a node.
//!
//! The program is small next to a picture, so each undo step is a copy of the whole job: simple
//! and never wrong. A change is noticed by comparing the job with the last one seen, once a frame.
//! A change made while the pointer is down (a slider, a dragged handle) waits until the pointer is
//! released, so one drag is one step.

use visioncore::Job;

/// The most steps kept.
const DEPTH: usize = 200;

/// The edit history of a program.
pub struct History<T = Job> {
    undo: Vec<T>,
    redo: Vec<T>,
    /// The job as of the last frame without a change in progress.
    seen: T,
    /// The job as it was last saved, to tell whether there is anything to save.
    saved: Option<T>,
}

impl<T: Clone + PartialEq> History<T> {
    /// A history that starts at `job`, which counts as unsaved until [`History::mark_saved`].
    #[must_use]
    pub fn new(job: &T) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            seen: job.clone(),
            saved: None,
        }
    }

    /// Starts over at `job`, for a new or an opened project. `saved` says whether the job is what
    /// is on disk.
    pub fn reset(&mut self, job: &T, saved: bool) {
        self.undo.clear();
        self.redo.clear();
        self.seen = job.clone();
        self.saved = saved.then(|| job.clone());
    }

    /// Looks at the job once a frame. While `pointer_down` a change is left for later.
    pub fn observe(&mut self, job: &T, pointer_down: bool) {
        if *job == self.seen || pointer_down {
            return;
        }
        let before = std::mem::replace(&mut self.seen, job.clone());
        self.undo.push(before);
        if self.undo.len() > DEPTH {
            self.undo.remove(0);
        }
        // A new edit ends the redo line.
        self.redo.clear();
    }

    /// Whether there is a step to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is a step to redo.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Takes one step back. Returns the job to show, or `None` when there is nothing to undo.
    /// `current` is the job as it is now, so the step can be redone.
    pub fn undo(&mut self, current: &T) -> Option<T> {
        let previous = self.undo.pop()?;
        self.redo.push(current.clone());
        self.seen = previous.clone();
        Some(previous)
    }

    /// Takes one step forward again.
    pub fn redo(&mut self, current: &T) -> Option<T> {
        let next = self.redo.pop()?;
        self.undo.push(current.clone());
        self.seen = next.clone();
        Some(next)
    }

    /// Notes that `job` is what is on disk now.
    pub fn mark_saved(&mut self, job: &T) {
        self.saved = Some(job.clone());
    }

    /// Whether the job differs from what was last saved (or was never saved).
    #[must_use]
    pub fn unsaved(&self, job: &T) -> bool {
        self.saved.as_ref() != Some(job)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Job {
        Job::new(name)
    }

    #[test]
    fn each_change_is_a_step_that_can_be_undone_and_redone() {
        let mut job = named("a");
        let mut history = History::new(&job);
        job.name = "b".to_owned();
        history.observe(&job, false);
        job.name = "c".to_owned();
        history.observe(&job, false);
        assert!(history.can_undo() && !history.can_redo());
        job = history.undo(&job).unwrap_or(job);
        assert_eq!(job.name, "b");
        job = history.undo(&job).unwrap_or(job);
        assert_eq!(job.name, "a");
        assert!(history.undo(&job).is_none());
        job = history.redo(&job).unwrap_or(job);
        assert_eq!(job.name, "b");
        // Seeing the job after an undo is not a new change.
        history.observe(&job, false);
        assert!(history.can_redo());
        // A real edit ends the redo line.
        job.name = "d".to_owned();
        history.observe(&job, false);
        assert!(!history.can_redo());
    }

    #[test]
    fn a_drag_is_one_step_and_nothing_is_noted_while_the_pointer_is_down() {
        let mut job = named("a");
        let mut history = History::new(&job);
        for step in 1..=20 {
            job.name = format!("a{step}");
            history.observe(&job, true);
        }
        assert!(!history.can_undo(), "still dragging");
        history.observe(&job, false);
        assert_eq!(history.undo.len(), 1);
        assert_eq!(history.undo(&job).map(|job| job.name), Some("a".to_owned()));
    }

    #[test]
    fn the_history_is_bounded_and_unsaved_follows_the_saved_copy() {
        let mut job = named("0");
        let mut history = History::new(&job);
        for step in 1..=DEPTH + 50 {
            job.name = step.to_string();
            history.observe(&job, false);
        }
        assert_eq!(history.undo.len(), DEPTH);
        assert!(history.unsaved(&job), "never saved");
        history.mark_saved(&job);
        assert!(!history.unsaved(&job));
        job.name = "changed".to_owned();
        assert!(history.unsaved(&job));
        history.reset(&job, true);
        assert!(!history.unsaved(&job) && !history.can_undo());
    }
}
