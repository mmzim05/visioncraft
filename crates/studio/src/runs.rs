//! Running the program: one run, continuous runs, breakpoints and steps.

use super::*;

impl Studio {
    /// The zoom of the image pane, 1 being the picture fitted to the pane.
    #[must_use]
    pub const fn image_zoom(&self) -> f32 {
        self.behavior.viewer.zoom()
    }

    /// How each node did in the recent scans.
    #[must_use]
    pub const fn timings(&self) -> &Timings {
        &self.behavior.timings
    }

    /// How many nodes of the folder on show have a small picture under them.
    #[must_use]
    pub fn node_picture_count(&self) -> usize {
        self.behavior.previews.count()
    }

    /// The overlay items on show in the image pane.
    #[must_use]
    pub fn overlay(&self) -> &[tool_api::OverlayItem] {
        self.behavior.viewer.overlay()
    }

    /// Deploys the program to the local runtime and runs one scan, then shows the result.
    pub fn run_once(&mut self, ctx: &egui::Context) {
        self.run(ctx, false);
        self.run.downstream_due = false;
    }

    /// The result of the last run as one line, for the toolbar.
    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Whether the studio keeps running the program on its own.
    #[must_use]
    pub const fn continuous(&self) -> bool {
        self.run.continuous
    }

    /// Starts or stops running the program over and over.
    pub fn set_continuous(&mut self, on: bool) {
        self.run.continuous = on;
    }

    /// Runs the program once and steps through it: the scan stops before the first node.
    pub fn step_once(&mut self, ctx: &egui::Context) {
        self.run_with(ctx, false, true, runtime::ScanScope::Everything);
    }

    /// Whether a scan is under way on its own thread (it may be stopped at a breakpoint).
    #[must_use]
    pub const fn running(&self) -> bool {
        self.run.pending.is_some()
    }

    /// The node a running scan is stopped before.
    #[must_use]
    pub fn paused_at(&self) -> Option<visioncore::NodeId> {
        self.run.local.as_ref().and_then(|local| local.paused_at())
    }

    /// Puts a breakpoint before a node at any depth, or takes it away.
    pub fn set_breakpoint(&mut self, node: visioncore::NodeId, on: bool) {
        if on {
            self.behavior.graph.breakpoints.insert(node);
        } else {
            self.behavior.graph.breakpoints.remove(&node);
        }
    }

    /// The path to the node a running scan is stopped before: the folders and function block
    /// instances it is inside, then the node.
    #[must_use]
    pub fn paused_path(&self) -> Option<Vec<visioncore::NodeId>> {
        self.run
            .local
            .as_ref()
            .and_then(|local| local.paused_path())
    }

    /// Lets a stopped scan go on; with `step` it stops again before the next node.
    pub fn resume(&mut self, step: bool) {
        if let Some(local) = &self.run.local {
            local.resume(step);
        }
    }

    /// One run. A continuous run does not write a log line for every scan, only for failures.
    pub(crate) fn run(&mut self, ctx: &egui::Context, quiet: bool) {
        self.run_with(ctx, quiet, false, runtime::ScanScope::Everything);
    }

    pub(crate) fn run_with(
        &mut self,
        ctx: &egui::Context,
        quiet: bool,
        step: bool,
        scope: runtime::ScanScope,
    ) {
        if self.run.pending.is_some() {
            return;
        }
        self.run.last_run = Some(std::time::Instant::now());
        let wanted = self.behavior.test_cameras();
        // A new camera folder needs a new local runtime: the camera is opened when it starts.
        if self.run.local.is_some() && self.run.started_with != wanted {
            self.run.local = None;
        }
        if self.run.local.is_none() {
            match local_run::LocalRun::start(self.run.data_dir.clone(), &wanted, self.run.gpu) {
                Ok(local) => {
                    self.run.local = Some(Arc::new(local));
                    self.run.started_with = wanted;
                }
                Err(error) => {
                    self.behavior
                        .log
                        .push(format!("Cannot start the local runtime: {error}"));
                    self.run.continuous = false;
                    return;
                }
            }
        }
        let Some(local) = self.run.local.clone() else {
            return;
        };
        local.set_breakpoints(self.behavior.graph.breakpoints.clone());
        if step {
            local.step_next();
        }
        if step || !self.behavior.graph.breakpoints.is_empty() {
            // The scan may wait for the user, so it runs on its own thread.
            let (send, done) = std::sync::mpsc::channel();
            let (job, ctx) = (self.behavior.project.job.clone(), ctx.clone());
            std::thread::spawn(move || {
                // The window may be closed by the time the scan ends, and nobody then waits for
                // the answer.
                let _ = send.send(local.run(&job, scope));
                ctx.request_repaint();
            });
            self.run.pending = Some(PendingRun { done, quiet });
            return;
        }
        let result = local.run(&self.behavior.project.job, scope);
        self.finish_run(ctx, result, quiet);
    }

    /// Takes the result of a scan that ran on its own thread, when it is there.
    pub(crate) fn poll_pending(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.run.pending else {
            return;
        };
        let quiet = pending.quiet;
        match pending.done.try_recv() {
            Ok(result) => {
                self.run.pending = None;
                self.finish_run(ctx, result, quiet);
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50))
            }
            Err(TryRecvError::Disconnected) => {
                self.run.pending = None;
                self.behavior
                    .log
                    .push("The run ended without an answer.".to_owned());
            }
        }
    }

    /// Shows what a scan left in the window.
    pub(crate) fn finish_run(
        &mut self,
        ctx: &egui::Context,
        result: Result<local_run::RunResult, local_run::LocalRunError>,
        quiet: bool,
    ) {
        match result {
            Ok(result) => {
                self.run.following = true;
                self.run.failed_on = None;
                if let Some(local) = &self.run.local {
                    self.behavior.tag_values = local.tags();
                }
                let report = &result.report;
                self.behavior.timings.record(report);
                let mut line = format!(
                    "Scan {}: {:.1} ms, {} node(s) failed",
                    report.number,
                    report.duration.as_secs_f64() * 1000.0,
                    report.failed_nodes
                );
                if let Some((name, message)) = &report.first_failure {
                    line.push_str(&format!(" ({name}: {message})"));
                }
                self.status.clone_from(&line);
                if !quiet || report.failed_nodes > 0 {
                    self.behavior.log.push(line);
                }
                self.sync_viewer(ctx, true);
            }
            Err(error) => {
                self.behavior.log.push(format!("Run failed: {error}"));
                self.run.failed_on = Some(self.behavior.project.job.clone());
                self.run.continuous = false;
            }
        }
    }

    /// Runs the program again after the user changed it, once it has run. The tools that did not
    /// change keep their results (a camera keeps its picture), so only the edited tool and the
    /// tools after it run. While the user still drags or types, and chose to see it, the scan
    /// stops at the selected node; the tools after it run when the edit ends.
    pub(crate) fn follow_edits(&mut self, ctx: &egui::Context, editing: bool) {
        if !self.run.following || self.run.continuous || self.run.pending.is_some() {
            return;
        }
        let Some(local) = self.run.local.clone() else {
            return;
        };
        if self.run.failed_on.as_ref() == Some(&self.behavior.project.job) {
            return;
        }
        let changed = !local.is_deployed(&self.behavior.project.job);
        if editing {
            if !changed || self.behavior.editor.live_edit != crate::LiveEdit::WhileEditing {
                return;
            }
            let Some(node) = self.behavior.graph.selected else {
                return;
            };
            let mut path = self.behavior.project.scope().to_vec();
            path.push(node);
            self.run_with(ctx, true, false, runtime::ScanScope::UpTo(path));
            self.run.downstream_due = true;
        } else if changed || self.run.downstream_due {
            self.run.downstream_due = false;
            self.run_with(ctx, true, false, runtime::ScanScope::Edited);
        }
    }

    /// Shows in the image pane the image of the selected node, with that node's overlay. With no
    /// node selected, or when the node made no image, it shows the image of the last node that
    /// made one. Done when a scan ends and when the selection changes.
    pub(crate) fn sync_viewer(&mut self, ctx: &egui::Context, scan_ended: bool) {
        let Some(local) = self.run.local.clone() else {
            return;
        };
        let selected = self.behavior.viewer_pin.or(self.behavior.graph.selected);
        let last = local.last_frame();
        let scan = last.as_ref().map_or(0, |frame| frame.scan);
        self.refresh_previews(ctx, &local, scan, scan_ended);
        if !scan_ended && self.run.shown == (selected, scan) {
            return;
        }
        let of_node = selected
            .filter(|_| self.behavior.project.open_block().is_none())
            .and_then(|id| {
                let mut path = self.behavior.project.scope().to_vec();
                path.push(id);
                local.node_frame(&path)
            });
        self.run.shown = (selected, scan);
        let Some(frame) = of_node.or(last) else {
            return;
        };
        let shown = frame.image().and_then(|image| {
            self.behavior
                .viewer
                .set(ctx, image, frame.overlay.clone(), frame.scan)
        });
        if let Err(error) = shown {
            self.behavior
                .log
                .push(format!("Cannot show the image: {error}"));
        }
    }

    /// Makes the pictures under the nodes of the folder on show, or drops them when the user hid
    /// them or a function block is open.
    fn refresh_previews(
        &mut self,
        ctx: &egui::Context,
        local: &local_run::LocalRun,
        scan: u64,
        force: bool,
    ) {
        let behavior = &mut self.behavior;
        if !behavior.editor.previews || behavior.project.open_block().is_some() {
            behavior.previews.clear();
            return;
        }
        behavior.previews.refresh(
            ctx,
            local,
            behavior.project.scope(),
            behavior.project.graph().nodes.keys().copied(),
            crate::previews::Refresh {
                scan,
                force,
                continuous: self.run.continuous,
            },
        );
    }
}
