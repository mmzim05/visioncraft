//! Where the cells of the spreadsheet view are: placing nodes and their readouts, moving them and
//! finding the cells a node reads from. The places live in the project's sheet (a file next to the
//! job), never in the job.

use std::collections::BTreeMap;
use tool_api::PortType;

use visioncore::{Binding, CellPos, Node, NodeId, NodeKind, Page, PageKey, Readout, Sheet};

use crate::project::{EditError, Project};

/// The page of a sheet, made when it is not there yet. An empty page that is left behind is
/// dropped when the sheet is saved.
pub(crate) fn page_in(sheet: &mut Sheet, key: Option<PageKey>) -> &mut Page {
    match key {
        None => &mut sheet.page,
        Some(key) => sheet.pages.entry(key).or_default(),
    }
}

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

    /// Which page of typed cells the graph on show has: `None` for the top level of the program,
    /// the folder on show, or the function block on show.
    #[must_use]
    pub fn page_key(&self) -> Option<PageKey> {
        match self.scope().last() {
            Some(folder) => Some(PageKey::Folder(*folder)),
            None => self.open_block().map(PageKey::Block),
        }
    }

    /// The typed cells, formats and sizes of the graph on show.
    #[must_use]
    pub fn page(&self) -> &Page {
        static EMPTY: Page = Page {
            contents: BTreeMap::new(),
            styles: BTreeMap::new(),
            formula_nodes: BTreeMap::new(),
            col_widths: BTreeMap::new(),
            row_heights: BTreeMap::new(),
        };
        match self.page_key() {
            None => &self.sheet.page,
            Some(key) => self.sheet.pages.get(&key).unwrap_or(&EMPTY),
        }
    }

    /// The typed cells, formats and sizes of the graph on show, to change.
    pub fn page_mut(&mut self) -> &mut Page {
        let key = self.page_key();
        page_in(&mut self.sheet, key)
    }

    /// The nodes of the graph the sheet shows: the top level, or the open folder or function block.
    pub(crate) fn sheet_scope(&self) -> std::collections::BTreeSet<NodeId> {
        self.graph().nodes.keys().copied().collect()
    }

    /// Whether something of the graph on show is in the cell.
    #[must_use]
    pub fn sheet_occupied(&self, at: CellPos) -> bool {
        self.sheet_function_at(at).is_some() || self.sheet_readout_at(at).is_some()
    }

    /// The node of the graph on show whose function cell is `at`.
    #[must_use]
    pub fn sheet_function_at(&self, at: CellPos) -> Option<NodeId> {
        let scope = self.sheet_scope();
        self.sheet
            .cells
            .iter()
            .find(|(id, cell)| **cell == at && scope.contains(id))
            .map(|(id, _)| *id)
    }

    /// The result cell of the graph on show that is `at`, as its index in the sheet.
    #[must_use]
    pub fn sheet_readout_at(&self, at: CellPos) -> Option<usize> {
        let scope = self.sheet_scope();
        self.sheet
            .readouts
            .iter()
            .position(|readout| readout.at == at && scope.contains(&readout.node))
    }

    /// The last column and row that hold something of the graph on show.
    #[must_use]
    pub fn sheet_extent(&self) -> Option<CellPos> {
        let scope = self.sheet_scope();
        let positions = self
            .sheet
            .cells
            .iter()
            .filter(|(id, _)| scope.contains(id))
            .map(|(_, at)| *at)
            .chain(
                self.sheet
                    .readouts
                    .iter()
                    .filter(|readout| scope.contains(&readout.node))
                    .map(|readout| readout.at),
            )
            .chain(self.page().contents.keys().copied())
            .chain(self.page().styles.keys().copied());
        positions.fold(None, |found: Option<CellPos>, at| {
            Some(found.map_or(at, |known| {
                CellPos::new(known.col.max(at.col), known.row.max(at.row))
            }))
        })
    }

    /// Whether the cell is on the sheet and nothing is in it.
    fn cell_is_free(&self, at: Option<CellPos>) -> bool {
        at.is_some_and(|at| !self.sheet_occupied(at))
    }

    /// Puts a node's function cell at `at` with the result cells its tool asks for. A result
    /// cell whose place is taken or off the sheet is left out.
    fn place_node(&mut self, id: NodeId, at: CellPos) {
        let Some(node) = self.graph().nodes.get(&id).cloned() else {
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
        if self.sheet_occupied(at) {
            return false;
        }
        self.default_readouts(node).iter().all(|(_, _, dx, dy)| {
            at.offset(*dx, *dy)
                .is_none_or(|place| !self.sheet_occupied(place))
        })
    }

    /// Gives every node of the graph on show that has no function cell one: in column A, from the top,
    /// in the order the wires need (a node after the nodes it reads), the first rows where it and
    /// its result cells fit. Does nothing when every node has a cell.
    pub fn sheet_place_missing(&mut self) {
        let missing: Vec<NodeId> = self
            .graph()
            .nodes
            .keys()
            .filter(|id| !self.sheet.cells.contains_key(id) && !self.is_formula_node(**id))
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
            while !frontier.is_empty() && level < self.graph().nodes.len() {
                let mut next = Vec::new();
                for id in frontier {
                    if !seen.insert((level, id)) {
                        continue;
                    }
                    if let Some(node) = self.graph().nodes.get(&id) {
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
            let Some(node) = self.graph().nodes.get(&id).cloned() else {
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
        if self.sheet_occupied(at) {
            return Err(EditError::Invalid(format!(
                "the cell {} is taken",
                at.name()
            )));
        }
        self.sheet_place_missing();
        let id = self.add_tool(tool_id)?;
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
        if self.sheet_occupied(at) {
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

    /// Moves a result cell to another cell.
    ///
    /// # Errors
    ///
    /// The target is taken, or there is no such result cell.
    pub fn sheet_move_readout(&mut self, index: usize, to: CellPos) -> Result<(), EditError> {
        if index >= self.sheet.readouts.len() {
            return Err(EditError::Unknown("the result cell".to_owned()));
        }
        if self.sheet.readouts[index].at == to {
            return Ok(());
        }
        if self.sheet_occupied(to) {
            return Err(EditError::Invalid(format!(
                "the cell {} is taken",
                to.name()
            )));
        }
        self.sheet.readouts[index].at = to;
        Ok(())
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
            if self.sheet_occupied(*place) && !moving(*place) {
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
        for (id, other) in &self.graph().nodes {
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

/// Whether a parameter of this kind can read a value of this type from a wire. It is the list the
/// executor converts: a number takes any number, the others take their own type.
fn param_takes(kind: &tool_api::ParamKind, port: &PortType) -> bool {
    use tool_api::ParamKind;
    matches!(
        (kind, port),
        (
            ParamKind::Number { .. },
            PortType::LReal | PortType::Real | PortType::Integer(_)
        ) | (ParamKind::Integer { .. }, PortType::Integer(_))
            | (ParamKind::Bool, PortType::Bool)
            | (ParamKind::Text | ParamKind::Choice { .. }, PortType::Text)
            | (ParamKind::Point, PortType::Point)
            | (ParamKind::Line, PortType::Line)
            | (ParamKind::Circle, PortType::Circle)
            | (ParamKind::Region, PortType::Region)
    )
}

impl Project {
    /// The output a cell reference such as `=B3` points at. A result cell shows one output of a
    /// node. A function cell stands for its output when the tool has only one.
    ///
    /// # Errors
    ///
    /// The text is not a reference, or the cell is empty or has no single result.
    pub fn sheet_reference(&self, text: &str) -> Result<(NodeId, String), EditError> {
        let name = text
            .trim()
            .strip_prefix('=')
            .ok_or_else(|| EditError::Invalid("a cell reference starts with =".to_owned()))?;
        let at = CellPos::parse(name)
            .ok_or_else(|| EditError::Invalid(format!("'{}' is not a cell", name.trim())))?;
        if let Some(index) = self.sheet_readout_at(at) {
            let readout = &self.sheet.readouts[index];
            return Ok((readout.node, readout.output.clone()));
        }
        if let Some(formula) = self.page().formula_nodes.get(&at) {
            return Ok((*formula, visioncore::formula::RESULT.to_owned()));
        }
        let Some(node) = self.sheet_function_at(at) else {
            return Err(EditError::Invalid(format!(
                "the cell {} is empty",
                at.name()
            )));
        };
        let outputs = self
            .graph()
            .nodes
            .get(&node)
            .and_then(|found| self.ports_of(found))
            .map(|ports| ports.outputs)
            .unwrap_or_default();
        match outputs.as_slice() {
            [(output, _)] => Ok((node, output.clone())),
            _ => Err(EditError::Invalid(format!(
                "the cell {} does not have one result: refer to one of its result cells",
                at.name()
            ))),
        }
    }

    /// Makes a parameter read the output a cell reference such as `=B3` points at.
    ///
    /// # Errors
    ///
    /// The reference is not valid, the parameter does not exist, the tool would read its own
    /// result, or the result's type does not fit the parameter.
    pub fn sheet_bind_param(
        &mut self,
        node: NodeId,
        param: &str,
        text: &str,
    ) -> Result<(), EditError> {
        let (from, mut output) = self.sheet_reference(text)?;
        if from == node {
            return Err(EditError::Invalid(
                "a tool cannot read its own result".to_owned(),
            ));
        }
        let found = self
            .graph()
            .nodes
            .get(&node)
            .ok_or_else(|| EditError::Unknown("the node".to_owned()))?;
        let spec = self
            .descriptor_of(found)
            .and_then(|descriptor| descriptor.params.iter().find(|spec| spec.name == param))
            .ok_or_else(|| EditError::Unknown(format!("the parameter '{param}'")))?;
        // A formula also gives its result as a whole number, for the parameters that take those.
        if self.is_formula_node(from) && matches!(spec.kind, tool_api::ParamKind::Integer { .. }) {
            visioncore::formula::WHOLE.clone_into(&mut output);
        }
        let port = self.output_type(from, &output)?;
        if !param_takes(&spec.kind, &port) {
            return Err(EditError::Invalid(format!(
                "{} cannot be used as {}",
                port, spec.label
            )));
        }
        let Some(Node {
            kind: NodeKind::Tool(tool),
            ..
        }) = self.graph_mut().nodes.get_mut(&node)
        else {
            return Err(EditError::Unknown("the tool".to_owned()));
        };
        tool.params
            .insert(param.to_owned(), Binding::Wire { node: from, output });
        Ok(())
    }

    /// Makes a parameter a plain value again, with its default.
    pub fn sheet_unbind_param(&mut self, node: NodeId, param: &str) {
        let default = self
            .graph()
            .nodes
            .get(&node)
            .and_then(|found| self.descriptor_of(found))
            .and_then(|descriptor| descriptor.params.iter().find(|spec| spec.name == param))
            .map(|spec| spec.default.clone());
        if let (
            Some(default),
            Some(Node {
                kind: NodeKind::Tool(tool),
                ..
            }),
        ) = (default, self.graph_mut().nodes.get_mut(&node))
        {
            tool.params
                .insert(param.to_owned(), Binding::Literal(default));
        }
    }

    /// The output a parameter is wired to, and the cell reference that stands for it when a
    /// result cell shows it.
    #[must_use]
    pub fn sheet_param_wire(
        &self,
        node: NodeId,
        param: &str,
    ) -> Option<(NodeId, String, Option<String>)> {
        let Some(Node {
            kind: NodeKind::Tool(tool),
            ..
        }) = self.graph().nodes.get(&node)
        else {
            return None;
        };
        let Some(Binding::Wire { node: from, output }) = tool.params.get(param) else {
            return None;
        };
        let cell = self
            .sheet
            .readouts
            .iter()
            .find(|readout| readout.node == *from && readout.output == *output)
            .map(|readout| format!("={}", readout.at.name()))
            .or_else(|| {
                self.page()
                    .formula_nodes
                    .iter()
                    .find(|(_, formula)| *formula == from)
                    .map(|(at, _)| format!("={}", at.name()))
            });
        Some((*from, output.clone(), cell))
    }

    /// Copies a tool: a new tool with the same values and the same input wires, its function cell
    /// at `at` and its result cells at the same distance from it as the original's.
    ///
    /// # Errors
    ///
    /// The cell is taken, the node is a folder (its inside would have the same node ids twice), or
    /// the node is not there.
    pub fn sheet_paste(&mut self, source: NodeId, at: CellPos) -> Result<NodeId, EditError> {
        if self.sheet_occupied(at) {
            return Err(EditError::Invalid(format!(
                "the cell {} is taken",
                at.name()
            )));
        }
        let original = self
            .graph()
            .nodes
            .get(&source)
            .ok_or_else(|| EditError::Unknown("the node to copy".to_owned()))?
            .clone();
        if matches!(original.kind, NodeKind::Folder(_)) {
            return Err(EditError::Invalid(
                "a folder cannot be copied yet".to_owned(),
            ));
        }
        let from = *self
            .sheet
            .cells
            .get(&source)
            .ok_or_else(|| EditError::Unknown("the cell of the node".to_owned()))?;
        let mut copy = original;
        copy.id = NodeId::new();
        copy.name = format!("{} copy", copy.name);
        let id = self.graph_mut().add(copy);
        self.sheet.cells.insert(id, at);
        let (dx, dy) = (
            i32::try_from(i64::from(at.col) - i64::from(from.col)).unwrap_or(0),
            i32::try_from(i64::from(at.row) - i64::from(from.row)).unwrap_or(0),
        );
        let shown: Vec<Readout> = self
            .sheet
            .readouts
            .iter()
            .filter(|readout| readout.node == source)
            .cloned()
            .collect();
        for readout in shown {
            let place = readout.at.offset(dx, dy);
            if let Some(place) = place.filter(|place| !self.sheet_occupied(*place)) {
                self.sheet.readouts.push(Readout {
                    at: place,
                    node: id,
                    ..readout
                });
            }
        }
        Ok(id)
    }
}
