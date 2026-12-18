//! How each node did in the last scans: status, time, and a rolling average and maximum. The scan
//! as a whole also has a time study: smallest, average, largest, 95th and 99th percentile, jitter
//! and how many scans passed a cycle budget.

use std::collections::{BTreeMap, VecDeque};

use eframe::egui::{self, Color32, Ui};
use runtime::{NodeTiming, ScanReport};
use visioncore::{NodeId, NodePath, NodeStatus};

use crate::theme::Palette;

/// How many scans the averages cover.
const WINDOW: usize = 100;

fn milliseconds(duration: std::time::Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// What the recent scan times add up to, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Study {
    /// How many scans it covers.
    pub scans: usize,
    /// The shortest scan.
    pub min: f64,
    /// The mean.
    pub mean: f64,
    /// The longest scan.
    pub max: f64,
    /// 95 % of the scans took this long or less (nearest rank).
    pub p95: f64,
    /// 99 % of the scans took this long or less (nearest rank).
    pub p99: f64,
    /// The standard deviation of the scan time: how much it wanders.
    pub jitter: f64,
    /// How many scans took longer than the budget, when there is one.
    pub over_budget: Option<usize>,
}

/// The value that `fraction` of the sorted values are at or below (nearest rank).
fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    let rank = (fraction * sorted.len() as f64).ceil().max(1.0) as usize;
    sorted[rank.min(sorted.len()) - 1]
}

/// The study of some scan times, or `None` without any. A `budget` of 0 or less means none.
#[must_use]
pub fn study(times: &[f64], budget: f64) -> Option<Study> {
    if times.is_empty() {
        return None;
    }
    let mut sorted = times.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
    let variance =
        sorted.iter().map(|time| (time - mean).powi(2)).sum::<f64>() / sorted.len() as f64;
    Some(Study {
        scans: sorted.len(),
        min: sorted[0],
        mean,
        max: sorted[sorted.len() - 1],
        p95: percentile(&sorted, 0.95),
        p99: percentile(&sorted, 0.99),
        jitter: variance.sqrt(),
        over_budget: (budget > 0.0).then(|| sorted.iter().filter(|time| **time > budget).count()),
    })
}

/// The times of recent scans, per node and for the scan as a whole.
#[derive(Default)]
pub struct Timings {
    /// The cycle budget in milliseconds that scans are counted against, 0 for none.
    pub budget_ms: f64,
    last: BTreeMap<NodePath, NodeTiming>,
    node_ms: BTreeMap<NodePath, VecDeque<f64>>,
    scan_ms: VecDeque<f64>,
}

fn push(window: &mut VecDeque<f64>, value: f64) {
    window.push_back(value);
    if window.len() > WINDOW {
        window.pop_front();
    }
}

fn average(window: &VecDeque<f64>) -> f64 {
    if window.is_empty() {
        0.0
    } else {
        window.iter().sum::<f64>() / window.len() as f64
    }
}

fn maximum(window: &VecDeque<f64>) -> f64 {
    window.iter().copied().fold(0.0, f64::max)
}

impl Timings {
    /// Takes the report of a scan. A node is known by its path: the folders and function block
    /// instances it is inside, then the node, so each instance of a function block has its own
    /// times.
    pub fn record(&mut self, report: &ScanReport) {
        push(&mut self.scan_ms, milliseconds(report.duration));
        for node in &report.nodes {
            // A cached node did not run: its time is not a time of the tool.
            if !node.cached {
                push(
                    self.node_ms.entry(node.path.clone()).or_default(),
                    milliseconds(node.duration),
                );
            }
            self.last.insert(node.path.clone(), node.clone());
        }
    }

    /// Takes the report a remote runtime sent. Nodes are matched by their ids; one the answer
    /// names badly is left out.
    pub fn record_remote(&mut self, answer: &runtime_client::ScanAnswer) {
        let nodes = answer
            .nodes
            .iter()
            .filter_map(|node| {
                let path: Option<Vec<NodeId>> =
                    node.path.iter().map(|id| id.parse().ok()).collect();
                let status = match node.status.as_str() {
                    "ok" => NodeStatus::Ok,
                    "failed" => NodeStatus::Failed(node.message.clone().unwrap_or_default()),
                    "skipped" => NodeStatus::Skipped,
                    "disabled" => NodeStatus::Disabled,
                    _ => return None,
                };
                Some(NodeTiming {
                    path: path?,
                    name: node.name.clone(),
                    status,
                    duration: std::time::Duration::from_secs_f64(node.duration_ms / 1000.0),
                    cached: node.cached,
                    shown: node.shown.clone(),
                })
            })
            .collect();
        self.record(&ScanReport {
            number: answer.number,
            duration: std::time::Duration::from_secs_f64(answer.duration_ms / 1000.0),
            failed_nodes: answer.failed_nodes,
            first_failure: answer.first_failure.clone(),
            nodes,
        });
    }

    /// Forgets everything, for a new or an opened project.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// How a node of the top level ended in the last scan.
    #[must_use]
    pub fn of(&self, node: &NodeId) -> Option<&NodeTiming> {
        self.last.get(&vec![*node])
    }

    /// How a node ended in the last scan, as the editor shows it: `scope` are the folders open
    /// above it. In the definition of a function block (`in_block`) the node has a path per
    /// instance, and the last one that ran is shown.
    #[must_use]
    pub fn at(&self, scope: &[NodeId], in_block: bool, node: &NodeId) -> Option<&NodeTiming> {
        if in_block {
            return self
                .last
                .iter()
                .filter(|(path, _)| path.last() == Some(node))
                .map(|(_, timing)| timing)
                .next_back();
        }
        let mut path: NodePath = scope.to_vec();
        path.push(*node);
        self.last.get(&path)
    }

    /// The time study of the recent scans.
    #[must_use]
    pub fn study(&self) -> Option<Study> {
        let times: Vec<f64> = self.scan_ms.iter().copied().collect();
        study(&times, self.budget_ms)
    }

    /// The average scan time in milliseconds over the recent scans.
    #[must_use]
    pub fn scan_average_ms(&self) -> f64 {
        average(&self.scan_ms)
    }

    /// Draws the table: one row per node, and the scan totals above it.
    pub fn show(&mut self, ui: &mut Ui, names: &BTreeMap<NodeId, String>, palette: &Palette) {
        if self.scan_ms.is_empty() {
            ui.colored_label(palette.muted, "Nothing has run yet.");
            return;
        }
        let mean = average(&self.scan_ms);
        let rate = if mean > 0.0 { 1000.0 / mean } else { 0.0 };
        ui.label(format!(
            "Scan: {mean:.1} ms on average, {:.1} ms at most over the last {} scan(s), \
             {rate:.0} scans a second",
            maximum(&self.scan_ms),
            self.scan_ms.len()
        ));
        if let Some(study) = self.study() {
            ui.label(format!(
                "Time study: {:.1} to {:.1} ms, 95 % within {:.1} ms, 99 % within {:.1} ms, \
                 jitter {:.2} ms",
                study.min, study.max, study.p95, study.p99, study.jitter
            ));
        }
        ui.horizontal(|ui| {
            let label = ui.label("Cycle budget (ms, 0 for none)");
            ui.add(
                egui::DragValue::new(&mut self.budget_ms)
                    .range(0.0..=100_000.0)
                    .speed(0.5),
            )
            .labelled_by(label.id);
            if let Some(over) = self.study().and_then(|study| study.over_budget) {
                let color = if over == 0 {
                    palette.muted
                } else {
                    Color32::LIGHT_RED
                };
                ui.colored_label(
                    color,
                    format!("{over} of the last {} scans were over", self.scan_ms.len()),
                );
            }
        });
        ui.separator();
        egui::ScrollArea::both().show(ui, |ui| {
            egui::Grid::new("timings")
                .num_columns(5)
                .striped(true)
                .show(ui, |ui| {
                    for heading in ["Node", "Last run", "Last ms", "Average ms", "Largest ms"] {
                        ui.strong(heading);
                    }
                    ui.end_row();
                    for (path, timing) in &self.last {
                        let id = path.last();
                        let name = id
                            .and_then(|id| names.get(id))
                            .map_or(timing.name.as_str(), String::as_str);
                        // A node inside a folder or function block is indented under it.
                        ui.label(format!(
                            "{}{name}",
                            "    ".repeat(path.len().saturating_sub(1))
                        ));
                        let (text, color) = status_text(&timing.status, timing.cached, palette);
                        ui.colored_label(color, text);
                        ui.monospace(format!("{:.2}", milliseconds(timing.duration)));
                        let window = self.node_ms.get(path);
                        ui.monospace(format!("{:.2}", window.map_or(0.0, average)));
                        ui.monospace(format!("{:.2}", window.map_or(0.0, maximum)));
                        ui.end_row();
                    }
                });
        });
    }
}

/// The color of a node's status dot: one color per way a node can end.
#[must_use]
pub fn status_color(status: &NodeStatus) -> Color32 {
    match status {
        NodeStatus::Ok => Color32::from_rgb(0x4c, 0xd9, 0x64),
        NodeStatus::Failed(_) => Color32::from_rgb(0xff, 0x5a, 0x5a),
        NodeStatus::Skipped => Color32::from_rgb(0xe0, 0xc0, 0x60),
        NodeStatus::Disabled => Color32::from_rgb(0x80, 0x88, 0x99),
    }
}

/// A status in words, and its color.
fn status_text(status: &NodeStatus, cached: bool, palette: &Palette) -> (String, Color32) {
    let text = match status {
        NodeStatus::Ok if cached => "ok (same inputs)".to_owned(),
        NodeStatus::Ok => "ok".to_owned(),
        NodeStatus::Failed(message) => format!("failed: {message}"),
        NodeStatus::Skipped => "skipped (an input has no value)".to_owned(),
        NodeStatus::Disabled => "disabled".to_owned(),
    };
    let color = match status {
        NodeStatus::Ok => palette.foreground,
        other => status_color(other),
    };
    (text, color)
}
