//! Formulas as part of the program. Each formula typed into a cell of a sheet (the top level's, a
//! folder's or a function block's) is kept
//! as a formula node in the job (a script node whose language is a formula), wired to the cells
//! and names it reads, so a run computes the formulas and a node's parameter can read one. The
//! cell is the formula's source and the node is made from it: [`Project::sync_formulas`] keeps
//! the two the same.

use std::collections::{BTreeMap, BTreeSet};

use sheet_formula::{Addr, Expr};
use tool_api::{PortType, Value};
use visioncore::{
    Binding, CellPos, Content, Node, NodeId, NodeKind, Pin, ScriptLanguage, ScriptNode, formula,
    script_pin_type_ok,
};

use crate::project::Project;

/// The most cells one formula may read through its ranges.
const MOST_CELLS: u32 = 4096;

/// What a pin of a formula node is wired to, with its type.
type Source = (PortType, Binding<Value>);

fn literal(content: &Content) -> Option<Source> {
    match content {
        Content::Number(number) => Some((PortType::LReal, Binding::Literal(Value::LReal(*number)))),
        Content::Text(text) => Some((PortType::Text, Binding::Literal(Value::Text(text.clone())))),
        Content::Bool(flag) => Some((PortType::Bool, Binding::Literal(Value::Bool(*flag)))),
        Content::Formula(_) => None,
    }
}

fn cell_of(at: Addr) -> CellPos {
    CellPos::new(at.col, at.row)
}

impl Project {
    /// What a node output carries, when a formula can read it.
    fn output_source(&self, node: NodeId, output: &str) -> Option<Source> {
        let ports = self.ports_of(self.graph().nodes.get(&node)?)?;
        let (_, port_type) = ports.outputs.into_iter().find(|(name, _)| name == output)?;
        script_pin_type_ok(&port_type).then(|| {
            (
                port_type,
                Binding::Wire {
                    node,
                    output: output.to_owned(),
                },
            )
        })
    }

    /// What the cell `at` holds for a formula: a function cell with one output, a result cell, a
    /// formula that is a node, or a typed value. An empty cell has nothing.
    fn cell_source(&self, at: CellPos, formulas: &BTreeMap<CellPos, NodeId>) -> Option<Source> {
        if let Some(node) = self.sheet_function_at(at) {
            let ports = self.ports_of(self.graph().nodes.get(&node)?)?;
            return match ports.outputs.as_slice() {
                [(name, _)] => self.output_source(node, name),
                _ => None,
            };
        }
        if let Some(index) = self.sheet_readout_at(at) {
            let readout = &self.sheet.readouts[index];
            return self.output_source(readout.node, &readout.output);
        }
        if let Some(node) = formulas.get(&at) {
            return Some((
                PortType::LReal,
                Binding::Wire {
                    node: *node,
                    output: formula::RESULT.to_owned(),
                },
            ));
        }
        self.page().contents.get(&at).and_then(literal)
    }

    /// What a name such as `Blob.count` carries.
    fn name_source(&self, name: &str) -> Option<Source> {
        let (node_name, output_name) = name.split_once('.')?;
        let node = self
            .graph()
            .nodes
            .values()
            .find(|node| node.name.eq_ignore_ascii_case(node_name))?;
        let ports = self.ports_of(node)?;
        let (output, _) = ports
            .outputs
            .into_iter()
            .find(|(port, _)| port.eq_ignore_ascii_case(output_name))?;
        self.output_source(node.id, &output)
    }

    /// The formula cells that do not read themselves, even through other formulas.
    fn acyclic_formulas(&self) -> BTreeMap<CellPos, Expr> {
        let parsed: BTreeMap<CellPos, Expr> = self
            .page()
            .contents
            .iter()
            .filter_map(|(at, content)| match content {
                Content::Formula(text) => sheet_formula::parse(text).ok().map(|tree| (*at, tree)),
                _ => None,
            })
            .collect();
        // The cells each formula reads that are formulas too.
        let reads: BTreeMap<CellPos, BTreeSet<CellPos>> = parsed
            .iter()
            .map(|(at, tree)| {
                let cells = tree
                    .references()
                    .into_iter()
                    .flat_map(|(from, to)| block(from, to))
                    .filter(|cell| parsed.contains_key(cell))
                    .collect();
                (*at, cells)
            })
            .collect();
        let in_a_loop = |start: CellPos| {
            let mut seen = BTreeSet::new();
            let mut todo: Vec<CellPos> = reads[&start].iter().copied().collect();
            while let Some(cell) = todo.pop() {
                if cell == start {
                    return true;
                }
                if seen.insert(cell) {
                    todo.extend(reads[&cell].iter().copied());
                }
            }
            false
        };
        parsed
            .into_iter()
            .filter(|(at, _)| !in_a_loop(*at))
            .collect()
    }

    /// The node a formula becomes: its code, and a pin for each cell and name it reads.
    fn formula_script(
        &self,
        text: &str,
        tree: &Expr,
        formulas: &BTreeMap<CellPos, NodeId>,
    ) -> ScriptNode {
        let mut script = ScriptNode {
            code: text.to_owned(),
            language: ScriptLanguage::Formula,
            output_pins: formula::output_pins(),
            ..ScriptNode::default()
        };
        let mut add = |name: String, source: Option<Source>| {
            let Some((port_type, binding)) = source else {
                return;
            };
            if script.input_pins.iter().any(|pin| pin.name == name) {
                return;
            }
            script.input_pins.push(Pin {
                name: name.clone(),
                port_type,
            });
            script.inputs.insert(name, binding);
        };
        let mut cells = 0;
        for (from, to) in tree.references() {
            for cell in block(from, to) {
                cells += 1;
                if cells > MOST_CELLS {
                    break;
                }
                add(
                    formula::cell_pin(cell.col, cell.row),
                    self.cell_source(cell, formulas),
                );
            }
        }
        for name in tree.names() {
            if let Some(source) = self.name_source(&name) {
                add(formula::name_pin(&name), Some(source));
            } else if let Some((shape, _)) = formula::split_part(&name) {
                // `Find circle.circle.radius` reads the shape and takes the part in the formula.
                add(formula::name_pin(shape), self.name_source(shape));
            }
        }
        script
    }

    /// Makes the formula nodes of the job the ones the formulas of the sheets ask for: a node for
    /// each formula (kept for as long as the formula has a cell, so a parameter that reads it
    /// stays wired), none for what is gone, and the wires of each to the cells it reads. Each
    /// folder and function block has its own sheet and its formula nodes are in its own graph.
    /// Cheap when nothing changed.
    pub fn sync_formulas(&mut self) {
        for key in self.page_keys() {
            self.at_page(key, Self::sync_page);
        }
        // A page left empty is not kept.
        self.sheet.pages.retain(|_, page| !page.is_empty());
    }

    /// [`Self::sync_formulas`] for the graph on show.
    fn sync_page(&mut self) {
        let wanted = self.acyclic_formulas();
        // A node for each formula first, so formulas can be wired to one another.
        for at in wanted.keys() {
            let known = self
                .page()
                .formula_nodes
                .get(at)
                .is_some_and(|id| self.graph().nodes.contains_key(id));
            if !known {
                let id = self.graph_mut().add(Node::new(
                    &format!("={}", at.name()),
                    NodeKind::Script(ScriptNode {
                        language: ScriptLanguage::Formula,
                        output_pins: formula::output_pins(),
                        ..ScriptNode::default()
                    }),
                ));
                self.page_mut().formula_nodes.insert(*at, id);
            }
        }
        let stale: Vec<NodeId> = self
            .page()
            .formula_nodes
            .iter()
            .filter(|(at, _)| !wanted.contains_key(at))
            .map(|(_, id)| *id)
            .collect();
        self.page_mut()
            .formula_nodes
            .retain(|at, _| wanted.contains_key(at));
        for id in stale {
            self.remove_node(id);
        }
        let ids = self.page().formula_nodes.clone();
        for (at, tree) in &wanted {
            let Some(Content::Formula(text)) = self.page().contents.get(at) else {
                continue;
            };
            let script = self.formula_script(text, tree, &ids);
            let name = format!("={}", at.name());
            if let Some(node) = ids
                .get(at)
                .and_then(|id| self.graph_mut().nodes.get_mut(id))
            {
                if node.kind != NodeKind::Script(script.clone()) {
                    node.kind = NodeKind::Script(script);
                }
                if node.name != name {
                    node.name = name;
                }
            }
        }
    }

    /// Whether a node is the formula of a cell: the node editor and the sheet do not list it.
    #[must_use]
    pub fn is_formula_node(&self, id: NodeId) -> bool {
        self.sheet
            .page
            .formula_nodes
            .values()
            .chain(
                self.sheet
                    .pages
                    .values()
                    .flat_map(|page| page.formula_nodes.values()),
            )
            .any(|node| *node == id)
    }
}

/// The cells of a block, row by row.
fn block(from: Addr, to: Addr) -> impl Iterator<Item = CellPos> {
    let (first_col, last_col) = (from.col.min(to.col), from.col.max(to.col));
    let (first_row, last_row) = (from.row.min(to.row), from.row.max(to.row));
    (first_row..=last_row)
        .flat_map(move |row| (first_col..=last_col).map(move |col| cell_of(Addr::new(col, row))))
}
