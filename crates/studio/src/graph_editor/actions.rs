//! What the shortcuts of the node editor do: select, copy, paste, duplicate, delete, group and
//! switch nodes on and off.

use super::*;
use visioncore::Node;

/// What a shortcut of the node editor asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorAction {
    /// Select every node.
    SelectAll,
    /// Select no node.
    DeselectAll,
    /// Remember the selected nodes.
    Copy,
    /// Remember the selected nodes and remove them.
    Cut,
    /// Add the remembered nodes.
    Paste,
    /// Add a copy of each selected node.
    Duplicate,
    /// Remove the selected nodes.
    Delete,
    /// Move the selected nodes into a folder.
    Group,
    /// Switch the selected nodes on or off.
    ToggleEnabled,
}

impl EditorAction {
    /// The action a control asks for, when it asks for one.
    #[must_use]
    pub const fn of_control(control: crate::Control) -> Option<Self> {
        use crate::Control;
        match control {
            Control::SelectAll => Some(Self::SelectAll),
            Control::DeselectAll => Some(Self::DeselectAll),
            Control::CopyNodes => Some(Self::Copy),
            Control::CutNodes => Some(Self::Cut),
            Control::PasteNodes => Some(Self::Paste),
            Control::DuplicateNodes => Some(Self::Duplicate),
            Control::DeleteNodes | Control::DeleteNodesAlternative => Some(Self::Delete),
            Control::GroupNodes => Some(Self::Group),
            Control::ToggleNodesEnabled => Some(Self::ToggleEnabled),
            _ => None,
        }
    }
}

/// How far a pasted node sits from where it was copied from.
const PASTE_OFFSET: f32 = 30.0;

/// The nodes on the clipboard, with where each was.
#[derive(Default)]
pub(super) struct Clipboard {
    nodes: Vec<(Node, Pos2)>,
    /// How many times the nodes were pasted, so each paste lands a step further.
    pastes: u32,
}

impl GraphEditor {
    /// Asks for an action, done the next time the editor is drawn. The shortcut only counts while
    /// the pointer is over the editor, so the keys keep their meaning in the other panes.
    pub fn request(&mut self, action: EditorAction) {
        self.requests.push(action);
    }

    /// Whether the pointer was over the editor when it was last drawn.
    #[must_use]
    pub const fn hovered(&self) -> bool {
        self.hovered
    }

    /// Does what the shortcuts asked for. `selection` is what the view shows as selected.
    pub(super) fn do_requests(
        &mut self,
        ui: &Ui,
        project: &mut Project,
        editor_id: egui::Id,
        selection: &[NodeId],
    ) {
        let targets: Vec<NodeId> = if selection.is_empty() {
            self.selected.into_iter().collect()
        } else {
            selection.to_vec()
        };
        for action in std::mem::take(&mut self.requests) {
            match action {
                EditorAction::SelectAll => {
                    let all: Vec<SnarlId> = self
                        .snarl
                        .nodes_ids_data()
                        .filter(|(_, node)| node.value != PINS_IN && node.value != PINS_OUT)
                        .map(|(id, _)| id)
                        .collect();
                    SnarlWidget::new().id(editor_id).set_selected_nodes(ui, all);
                }
                EditorAction::DeselectAll => {
                    SnarlWidget::new()
                        .id(editor_id)
                        .set_selected_nodes(ui, std::iter::empty());
                    self.selected = None;
                }
                EditorAction::Copy => self.copy(ui, project, &targets),
                EditorAction::Cut => {
                    self.copy(ui, project, &targets);
                    self.delete(project, &targets);
                }
                EditorAction::Paste => {
                    let nodes: Vec<(Node, Pos2)> = self.clipboard.nodes.clone();
                    self.clipboard.pastes += 1;
                    let step = PASTE_OFFSET * self.clipboard.pastes as f32;
                    self.paste(ui, project, editor_id, &nodes, step);
                }
                EditorAction::Duplicate => {
                    let nodes = self.with_positions(project, &targets);
                    self.paste(ui, project, editor_id, &nodes, PASTE_OFFSET);
                }
                EditorAction::Delete => self.delete(project, &targets),
                EditorAction::Group => {
                    if targets.len() > 1 {
                        self.group(project, &targets);
                    }
                }
                EditorAction::ToggleEnabled => project.toggle_enabled(&targets),
            }
        }
    }

    /// Copies of nodes with where they are in the view.
    fn with_positions(&self, project: &Project, ids: &[NodeId]) -> Vec<(Node, Pos2)> {
        let at = self.positions();
        project
            .copy_nodes(ids)
            .into_iter()
            .map(|node| {
                let place = at
                    .get(&node.id)
                    .map_or(Pos2::ZERO, |position| Pos2::new(position.x, position.y));
                (node, place)
            })
            .collect()
    }

    /// Remembers the nodes. Their names also go to the system clipboard: the window sends a paste
    /// event only when the clipboard holds something, and the nodes are pasted by that event.
    fn copy(&mut self, ui: &Ui, project: &Project, ids: &[NodeId]) {
        let nodes = self.with_positions(project, ids);
        if !nodes.is_empty() {
            let names: Vec<&str> = nodes.iter().map(|(node, _)| node.name.as_str()).collect();
            ui.ctx().copy_text(names.join("\n"));
            self.clipboard = Clipboard { nodes, pastes: 0 };
        }
    }

    fn delete(&mut self, project: &mut Project, ids: &[NodeId]) {
        let found: Vec<(SnarlId, NodeId)> = self
            .snarl
            .nodes_ids_data()
            .filter(|(_, node)| ids.contains(&node.value))
            .map(|(id, node)| (id, node.value))
            .collect();
        for (view, id) in found {
            project.remove_node(id);
            self.snarl.remove_node(view);
            self.breakpoints.remove(&id);
        }
        if self.selected.is_some_and(|id| ids.contains(&id)) {
            self.selected = None;
        }
    }

    /// Adds copies of nodes, `step` further down and right of the originals, and selects them.
    fn paste(
        &mut self,
        ui: &Ui,
        project: &mut Project,
        editor_id: egui::Id,
        nodes: &[(Node, Pos2)],
        step: f32,
    ) {
        let copies: Vec<Node> = nodes.iter().map(|(node, _)| node.clone()).collect();
        let pairs = project.paste_nodes(&copies);
        if pairs.is_empty() {
            return;
        }
        let mut at = self.positions();
        for ((_, place), (_, new)) in nodes.iter().zip(&pairs) {
            at.insert(
                *new,
                NodePosition {
                    x: place.x + step,
                    y: place.y + step,
                },
            );
        }
        self.rebuild(project, &at);
        let new: Vec<SnarlId> = self
            .snarl
            .nodes_ids_data()
            .filter(|(_, node)| pairs.iter().any(|(_, fresh)| *fresh == node.value))
            .map(|(id, _)| id)
            .collect();
        SnarlWidget::new().id(editor_id).set_selected_nodes(ui, new);
        self.selected = pairs.first().map(|(_, fresh)| *fresh);
    }
}
