//! Placing the editor on the graph a page of typed cells belongs to, so what is done for the
//! graph on show can be done for any graph of the program.

use visioncore::{BlockId, Graph, NodeId, NodeKind, PageKey};

use super::Project;

/// The folders to open, outermost first, to reach `folder` from `graph`.
fn path_to(graph: &Graph, folder: NodeId) -> Option<Vec<NodeId>> {
    for (id, node) in &graph.nodes {
        let NodeKind::Folder(inside) = &node.kind else {
            continue;
        };
        if *id == folder {
            return Some(vec![*id]);
        }
        if let Some(mut rest) = path_to(&inside.body.graph, folder) {
            rest.insert(0, *id);
            return Some(rest);
        }
    }
    None
}

impl Project {
    /// The pages that may hold typed cells: the top level and each page the sheet has.
    pub(crate) fn page_keys(&self) -> Vec<Option<PageKey>> {
        std::iter::once(None)
            .chain(self.sheet.pages.keys().copied().map(Some))
            .collect()
    }

    /// The function block and the folders to open to be on the graph of a page, or `None` when
    /// the folder or function block is no longer in the program.
    fn location_of(&self, key: Option<PageKey>) -> Option<(Option<BlockId>, Vec<NodeId>)> {
        match key {
            None => Some((None, Vec::new())),
            Some(PageKey::Block(block)) => self
                .job
                .blocks
                .contains_key(&block)
                .then(|| (Some(block), Vec::new())),
            Some(PageKey::Folder(folder)) => path_to(&self.job.graph, folder)
                .map(|path| (None, path))
                .or_else(|| {
                    self.job.blocks.iter().find_map(|(id, block)| {
                        path_to(&block.body.graph, folder).map(|path| (Some(*id), path))
                    })
                }),
        }
    }

    /// Runs `change` with the editor on the graph of a page, then puts it back where it was. Does
    /// nothing when the page's folder or function block is gone.
    pub(crate) fn at_page(&mut self, key: Option<PageKey>, change: impl FnOnce(&mut Self)) {
        let Some((block, scope)) = self.location_of(key) else {
            return;
        };
        let before = (self.block, std::mem::replace(&mut self.scope, scope));
        self.block = block;
        change(self);
        (self.block, self.scope) = before;
    }
}
