//! Where the cells of the spreadsheet view are: placing nodes and their readouts, moving them and
//! finding the cells a node reads from. The places live in the project's sheet (a file next to the
//! job), never in the job.

use tool_api::PortType;
use visioncore::{CellPos, NodeId, NodeKind, Readout};

use crate::project::{EditError, Project};

impl Project {
    /// The readouts a tool's descriptor asks for: output, label and place relative to the function
    /// cell.
    fn default_readouts(&self, node: &visioncore::Node) -> Vec<(String, String, i32, i32)> {
        if let NodeKind::Script(script) = &node.kind {
            return script
                .output_pins
                .iter()
                .filter(|pin| pin.port_type != PortType::Image)
                .enumerate()
                .map(|(row, pin)| {
                    (
                        pin.name.clone(),
                        pin.name.clone(),
                        1,
                        i32::try_from(row).unwrap_or(0),
                    )
                })
                .collect();
        }
        let NodeKind::Tool(_) = &node.kind else {
            return Vec::new();
        };
        self.descriptor_of(node)
            .map(|descriptor| {
                descriptor
                    .sheet
                    .iter()
                    .map(|cell| (cell.output.clone(), cell.label.clone(), cell.dx, cell.dy))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether the cell is on the sheet and nothing is in it.
    fn cell_is_free(&self, at: Option<CellPos>) -> bool {
        at.is_some_and(|at| !self.sheet.occupied(at))
    }

    /// Puts a node's function cell at `at` with the result cells its tool asks for. A result
    /// cell whose place is taken or off the sheet is left out.
    fn place_node(&mut self, id: NodeId, at: CellPos) {
        let Some(node) = self.job.graph.nodes.get(&id).cloned() else {
            return;
        };
        self.sheet.cells.insert(id, at);
        for (output, label, dx, dy) in self.default_readouts(&node) {
            let place = at.offset(dx, dy);
            if self.cell_is_free(place)
                && let Some(place) = place
            {
                self.sheet.readouts.push(Readout {
                    at: place,
                    node: id,
                    output,
                    label,
                });
            }
        }
    }

    /// Whether a node's function cell and its default result cells fit with `row` as its row.
    fn fits_at(&self, node: &visioncore::Node, at: CellPos) -> bool {
        if self.sheet.occupied(at) {
            return false;
        }
        self.default_readouts(node).iter().all(|(_, _, dx, dy)| {
            at.offset(*dx, *dy)
                .is_none_or(|place| !self.sheet.occupied(place))
        })
    }

    /// Gives every node of the top level that has no function cell one: in column A, from the top,
    /// in the order the wires need (a node after the nodes it reads), the first rows where it and
    /// its result cells fit. Does nothing when every node has a cell.
    pub fn sheet_place_missing(&mut self) {
        let missing: Vec<NodeId> = self
            .job
            .graph
            .nodes
            .keys()
            .filter(|id| !self.sheet.cells.contains_key(id))
            .copied()
            .collect();
        if missing.is_empty() {
            return;
        }
        // The depth of a node is the longest chain of wires leading to it.
        let depth = |start: NodeId| {
            let mut level = 0_usize;
            let mut frontier = vec![start];
            let mut seen = std::collections::BTreeSet::new();
            while !frontier.is_empty() && level < self.job.graph.nodes.len() {
                let mut next = Vec::new();
                for id in frontier {
                    if !seen.insert((level, id)) {
                        continue;
                    }
                    if let Some(node) = self.job.graph.nodes.get(&id) {
                        next.extend(node.wire_sources());
                    }
                }
                if next.is_empty() {
                    break;
                }
                level += 1;
                frontier = next;
            }
            level
        };
        let mut ordered: Vec<(usize, String, NodeId)> = missing
            .iter()
            .filter_map(|id| {
                self.job
                    .graph
                    .nodes
                    .get(id)
                    .map(|node| (depth(*id), node.name.clone(), *id))
            })
            .collect();
        ordered.sort();
        for (_, _, id) in ordered {
            let Some(node) = self.job.graph.nodes.get(&id).cloned() else {
                continue;
            };
            let mut row = 0;
            while !self.fits_at(&node, CellPos::new(0, row)) {
                row += 1;
            }
            self.place_node(id, CellPos::new(0, row));
        }
    }

    /// Adds a node for a tool with its function cell at `at`.
    ///
    /// # Errors
    ///
    /// The cell is taken, or there is no such tool.
    pub fn sheet_add_tool(&mut self, tool_id: &str, at: CellPos) -> Result<NodeId, EditError> {
        if self.sheet.occupied(at) {
            return Err(EditError::Invalid(format!(
                "the cell {} is taken",
                at.name()
            )));
        }
        self.sheet_place_missing();
        let id = self.add_top_tool(tool_id)?;
        self.place_node(id, at);
        Ok(id)
    }

    /// Adds a result cell showing an output of a node.
    ///
    /// # Errors
    ///
    /// The cell is taken, or the node has no such output.
    pub fn sheet_add_readout(
        &mut self,
        node: NodeId,
        output: &str,
        at: CellPos,
    ) -> Result<(), EditError> {
        if self.sheet.occupied(at) {
            return Err(EditError::Invalid(format!(
                "the cell {} is taken",
                at.name()
            )));
        }
        let found = self
            .job
            .graph
            .nodes
            .get(&node)
            .ok_or_else(|| EditError::Unknown("the node".to_owned()))?;
        let ports = self
            .ports_of(found)
            .ok_or_else(|| EditError::Unknown("the node's ports".to_owned()))?;
        if !ports.outputs.iter().any(|(name, _)| name == output) {
            return Err(EditError::Unknown(format!("the output '{output}'")));
        }
        self.sheet.readouts.push(Readout {
            at,
            node,
            output: output.to_owned(),
            label: output.to_owned(),
        });
        Ok(())
    }

    /// Takes a result cell away.
    pub fn sheet_remove_readout(&mut self, index: usize) {
        if index < self.sheet.readouts.len() {
            self.sheet.readouts.remove(index);
        }
    }

    /// Moves a function cell, with its result cells, so the function cell is at `to`.
    ///
    /// # Errors
    ///
    /// The target is taken, or a result cell would leave the sheet.
    pub fn sheet_move(&mut self, node: NodeId, to: CellPos) -> Result<(), EditError> {
        let from = *self
            .sheet
            .cells
            .get(&node)
            .ok_or_else(|| EditError::Unknown("the cell".to_owned()))?;
        let (dx, dy) = (
            i32::try_from(i64::from(to.col) - i64::from(from.col)).unwrap_or(0),
            i32::try_from(i64::from(to.row) - i64::from(from.row)).unwrap_or(0),
        );
        let mine: Vec<usize> = self
            .sheet
            .readouts
            .iter()
            .enumerate()
            .filter(|(_, readout)| readout.node == node)
            .map(|(index, _)| index)
            .collect();
        let mut targets = vec![(None, to)];
        for index in &mine {
            let place = self.sheet.readouts[*index]
                .at
                .offset(dx, dy)
                .ok_or_else(|| {
                    EditError::Invalid("a result cell would leave the sheet".to_owned())
                })?;
            targets.push((Some(*index), place));
        }
        // Each target must be free, or be one of the cells that are moving.
        let moving =
            |at: CellPos| at == from || mine.iter().any(|i| self.sheet.readouts[*i].at == at);
        for (_, place) in &targets {
            if self.sheet.occupied(*place) && !moving(*place) {
                return Err(EditError::Invalid(format!(
                    "the cell {} is taken",
                    place.name()
                )));
            }
        }
        for (index, place) in targets {
            match index {
                None => {
                    self.sheet.cells.insert(node, place);
                }
                Some(index) => self.sheet.readouts[index].at = place,
            }
        }
        Ok(())
    }

    /// The outputs a node's input could be wired from: every output of another top-level node
    /// with the input's type, as the node, its name and the output.
    #[must_use]
    pub fn sheet_sources(&self, node: NodeId, input: &str) -> Vec<(NodeId, String, String)> {
        let Some(wanted) = self
            .job
            .graph
            .nodes
            .get(&node)
            .and_then(|found| self.ports_of(found))
            .and_then(|ports| {
                ports
                    .inputs
                    .into_iter()
                    .find(|(name, _)| name == input)
                    .map(|(_, port_type)| port_type)
            })
        else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (id, other) in &self.job.graph.nodes {
            if *id == node {
                continue;
            }
            if let Some(ports) = self.ports_of(other) {
                for (output, port_type) in ports.outputs {
                    if port_type == wanted {
                        found.push((*id, other.name.clone(), output));
                    }
                }
            }
        }
        found
    }
}
