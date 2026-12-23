//! Named workspaces: the layout of the panes, saved per user on this PC, outside the project.

use std::collections::BTreeMap;
use std::path::PathBuf;

use egui_tiles::Tree;
use serde::{Deserialize, Serialize};
use visioncore::NodeId;

use crate::{OverlayDetail, Pane};

/// The name the layout of the last session is saved under.
pub const LAST: &str = "last";

/// What a workspace keeps: where the panes are and how they are shown.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layout {
    /// The panes in their tiles.
    pub tree: Tree<Pane>,
    /// The pane that fills the whole window, if one does.
    #[serde(default)]
    pub maximized: Option<Pane>,
    /// The panes in a window of their own.
    #[serde(default)]
    pub popped: Vec<Pane>,
    /// The overlay level of the nodes that have one of their own.
    #[serde(default)]
    pub node_overlay: BTreeMap<NodeId, OverlayDetail>,
}

impl From<Tree<Pane>> for Layout {
    /// The panes in their tiles, none maximized or popped out.
    fn from(tree: Tree<Pane>) -> Self {
        Self {
            tree,
            maximized: None,
            popped: Vec::new(),
            node_overlay: BTreeMap::new(),
        }
    }
}

/// A folder of saved layouts, one JSON file each.
pub struct Workspaces {
    dir: PathBuf,
}

impl Workspaces {
    /// The workspaces in `dir`, which is made when the first one is saved.
    #[must_use]
    pub const fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Whether `name` can be a workspace name: letters, digits, spaces, `-` and `_`, and not empty.
    /// A name is a file name, so nothing that could leave the folder is allowed.
    #[must_use]
    pub fn valid_name(name: &str) -> bool {
        let name = name.trim();
        !name.is_empty()
            && name.len() <= 60
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{}.json", name.trim()))
    }

    /// The saved workspaces by name, sorted, without the layout of the last session.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                (path.extension()? == "json")
                    .then(|| path.file_stem()?.to_str().map(str::to_owned))
                    .flatten()
            })
            .filter(|name| name != LAST)
            .collect();
        names.sort();
        names
    }

    /// Saves a layout.
    ///
    /// # Errors
    ///
    /// The name is not valid or the file cannot be written.
    pub fn save(&self, name: &str, layout: &Layout) -> std::io::Result<()> {
        if !Self::valid_name(name) {
            return Err(std::io::Error::other(
                "a workspace name has letters, digits, spaces, - and _ only",
            ));
        }
        std::fs::create_dir_all(&self.dir)?;
        let text = serde_json::to_string_pretty(layout).map_err(std::io::Error::other)?;
        let path = self.path(name);
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, text)?;
        std::fs::rename(&temporary, path)
    }

    /// A saved layout, or `None` when there is none by that name or it cannot be read (a file
    /// from a version with other panes, for example). A file from before layouts kept more than
    /// the tiles is the tiles alone.
    #[must_use]
    pub fn load(&self, name: &str) -> Option<Layout> {
        if !Self::valid_name(name) {
            return None;
        }
        let text = std::fs::read_to_string(self.path(name)).ok()?;
        serde_json::from_str(&text)
            .or_else(|_| serde_json::from_str::<Tree<Pane>>(&text).map(Layout::from))
            .ok()
    }

    /// Deletes a saved layout.
    ///
    /// # Errors
    ///
    /// The file cannot be removed.
    pub fn delete(&self, name: &str) -> std::io::Result<()> {
        if !Self::valid_name(name) {
            return Ok(());
        }
        std::fs::remove_file(self.path(name))
    }
}
