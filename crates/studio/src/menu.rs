//! The menus as data. A menu is a list of [`Item`]s, one function draws any list, and one `match`
//! says what each [`Command`] does. A new menu entry is a new item and a new arm; no drawing code.
//! The keyboard shortcuts are one table that both the menu labels and the key handler read.

use eframe::egui;
use visioncore::BlockId;

use crate::chrome::{Dialog, DialogKind};
use crate::{Binding, Chord, Control, Mode, Pane, Studio, Workspaces, default_workspace};

/// One line of a menu. `C` is what choosing it asks for.
pub(crate) enum Item<C> {
    /// A button.
    Action {
        label: String,
        command: C,
        enabled: bool,
        /// Whether choosing it closes the menu.
        closes: bool,
        shortcut: Option<egui::KeyboardShortcut>,
    },
    /// A check box: it shows whether something is on, and choosing it asks to flip it.
    Toggle { label: String, on: bool, command: C },
    /// A line between groups.
    Separator,
    /// A menu inside the menu.
    Submenu { label: String, items: Vec<Item<C>> },
}

impl<C> Item<C> {
    /// An enabled button that closes the menu.
    pub(crate) fn action(label: impl Into<String>, command: C) -> Self {
        Self::Action {
            label: label.into(),
            command,
            enabled: true,
            closes: true,
            shortcut: None,
        }
    }

    /// A check box that is `on` now.
    pub(crate) fn toggle(label: impl Into<String>, on: bool, command: C) -> Self {
        Self::Toggle {
            label: label.into(),
            on,
            command,
        }
    }

    /// A submenu.
    pub(crate) fn submenu(label: impl Into<String>, items: Vec<Self>) -> Self {
        Self::Submenu {
            label: label.into(),
            items,
        }
    }

    /// Greys the button out unless `on`.
    pub(crate) fn enabled(mut self, on: bool) -> Self {
        if let Self::Action { enabled, .. } = &mut self {
            *enabled = on;
        }
        self
    }

    /// Keeps the menu open after the button is chosen, so the effect can be seen.
    pub(crate) fn keep_open(mut self) -> Self {
        if let Self::Action { closes, .. } = &mut self {
            *closes = false;
        }
        self
    }
}

/// Draws the items and returns the command the user chose, if any.
pub(crate) fn show_items<C: Clone>(ui: &mut egui::Ui, items: &[Item<C>]) -> Option<C> {
    let mut chosen = None;
    for item in items {
        match item {
            Item::Separator => {
                ui.separator();
            }
            Item::Toggle { label, on, command } => {
                let mut now = *on;
                if ui.checkbox(&mut now, label).clicked() {
                    chosen = Some(command.clone());
                }
            }
            Item::Action {
                label,
                command,
                enabled,
                closes,
                shortcut,
            } => {
                let mut button = egui::Button::new(label);
                if let Some(shortcut) = shortcut {
                    button = button.shortcut_text(ui.ctx().format_shortcut(shortcut));
                }
                if ui.add_enabled(*enabled, button).clicked() {
                    if *closes {
                        ui.close();
                    }
                    chosen = Some(command.clone());
                }
            }
            Item::Submenu { label, items } => {
                ui.menu_button(label, |ui| {
                    if let Some(command) = show_items(ui, items) {
                        chosen = Some(command);
                    }
                });
            }
        }
    }
    chosen
}

/// A submenu for each tool category, listing the tools. Choosing one gives its id.
pub(crate) fn tool_items(tools: &tool_api::Registry) -> Vec<Item<String>> {
    let mut by_category: std::collections::BTreeMap<String, Vec<(String, String)>> =
        std::collections::BTreeMap::new();
    for descriptor in tools.descriptors() {
        by_category
            .entry(descriptor.category.clone())
            .or_default()
            .push((descriptor.name.clone(), descriptor.id.clone()));
    }
    by_category
        .into_iter()
        .map(|(category, mut found)| {
            found.sort();
            let items = found
                .into_iter()
                .map(|(name, id)| Item::action(name, id))
                .collect();
            Item::submenu(category, items)
        })
        .collect()
}

/// What a menu item or a shortcut asks the studio to do.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Command {
    NewProject,
    /// Start from the example program with this number.
    NewFromExample(usize),
    OpenProject,
    Save,
    SaveAs,
    ExportBlock(BlockId),
    ImportBlock,
    Quit,
    Undo,
    Redo,
    DarkTheme,
    LightTheme,
    OpenSettings,
    OpenPreferences,
    UseTheme(String),
    ImportOmarchyTheme(String),
    ResetLayout,
    TogglePane(Pane),
    SaveWorkspace,
    LoadWorkspace(String),
    DeleteWorkspace(String),
    ReportProblem,
    /// Open the help window.
    OpenHelp,
    /// Opens or closes the agent connection.
    ToggleAgent,
    CheckForUpdates,
    About,
    OpenKeybinds,
    RunOnce,
    ToggleContinuous,
    StepOnce,
    ToggleFullscreen,
}

impl Command {
    /// The command a control runs, when it runs one.
    const fn of_control(control: Control) -> Option<Self> {
        match control {
            Control::NewProject => Some(Self::NewProject),
            Control::OpenProject => Some(Self::OpenProject),
            Control::Save => Some(Self::Save),
            Control::SaveAs => Some(Self::SaveAs),
            Control::Quit => Some(Self::Quit),
            Control::Undo => Some(Self::Undo),
            Control::Redo | Control::RedoAlternative => Some(Self::Redo),
            Control::OpenPreferences => Some(Self::OpenPreferences),
            Control::OpenKeybinds => Some(Self::OpenKeybinds),
            Control::RunOnce => Some(Self::RunOnce),
            Control::RunContinuously => Some(Self::ToggleContinuous),
            Control::StepOnce => Some(Self::StepOnce),
            Control::ToggleFullscreen => Some(Self::ToggleFullscreen),
            Control::About => Some(Self::About),
            _ => None,
        }
    }
}

/// A menu: its title and its items.
pub(crate) type Menu = (&'static str, Vec<Item<Command>>);

impl Studio {
    /// The menus, as they are now: what is greyed out and which lists are there depends on the
    /// state of the project and the saved workspaces.
    pub(crate) fn menus(&self) -> Vec<Menu> {
        vec![
            ("File", self.file_menu()),
            ("Edit", self.edit_menu()),
            ("View", self.view_menu()),
            ("Help", help_menu()),
        ]
    }

    /// A button for a command, with the shortcut it has now (the first, when it has several).
    fn command_item(&self, label: &str, command: Command) -> Item<Command> {
        let shortcut = self
            .behavior
            .controls
            .shortcuts()
            .into_iter()
            .filter(|(control, _)| Command::of_control(*control).as_ref() == Some(&command))
            .map(|(_, shortcut)| shortcut)
            .next();
        let mut item = Item::action(label, command);
        if let Item::Action { shortcut: slot, .. } = &mut item {
            *slot = shortcut;
        }
        item
    }

    fn file_menu(&self) -> Vec<Item<Command>> {
        let mut items = vec![
            self.command_item("New project", Command::NewProject),
            self.command_item("Open project...", Command::OpenProject),
            self.command_item("Save", Command::Save),
            self.command_item("Save as...", Command::SaveAs),
            Item::submenu(
                "New from example",
                studio_core::Project::example_names()
                    .into_iter()
                    .enumerate()
                    .map(|(number, name)| self.command_item(name, Command::NewFromExample(number)))
                    .collect(),
            ),
            Item::Separator,
        ];
        let blocks: Vec<_> = self
            .behavior
            .project
            .job
            .blocks
            .values()
            .map(|block| self.command_item(&block.name, Command::ExportBlock(block.id)))
            .collect();
        if !blocks.is_empty() {
            items.push(Item::submenu("Export function block", blocks));
        }
        items.extend([
            self.command_item("Import function block...", Command::ImportBlock),
            Item::Separator,
            self.command_item("Quit", Command::Quit),
        ]);
        items
    }

    fn edit_menu(&self) -> Vec<Item<Command>> {
        vec![
            self.command_item("Undo", Command::Undo)
                .enabled(self.history.can_undo()),
            self.command_item("Redo", Command::Redo)
                .enabled(self.history.can_redo()),
            Item::Separator,
            self.command_item("Settings...", Command::OpenSettings),
            self.command_item("Preferences...", Command::OpenPreferences),
            self.command_item("Keybinds...", Command::OpenKeybinds),
        ]
    }

    fn view_menu(&self) -> Vec<Item<Command>> {
        let mut items = vec![
            Item::submenu(
                "Panes",
                Pane::ALL
                    .into_iter()
                    .map(|pane| {
                        Item::toggle(
                            pane.title(),
                            self.pane_shown(pane),
                            Command::TogglePane(pane),
                        )
                    })
                    .collect(),
            ),
            self.command_item("Full screen", Command::ToggleFullscreen),
            self.command_item("Reset layout", Command::ResetLayout)
                .keep_open(),
            self.command_item("Save layout as workspace...", Command::SaveWorkspace),
        ];
        let names = self
            .workspaces
            .as_ref()
            .map(Workspaces::names)
            .unwrap_or_default();
        if !names.is_empty() {
            let each = |make: fn(String) -> Command| -> Vec<Item<Command>> {
                names
                    .iter()
                    .map(|name| self.command_item(name, make(name.clone())))
                    .collect()
            };
            items.push(Item::submenu("Workspaces", each(Command::LoadWorkspace)));
            items.push(Item::submenu(
                "Delete workspace",
                each(Command::DeleteWorkspace),
            ));
        }
        items
    }

    /// Draws the menu bar and does what the user chose.
    pub(crate) fn show_menu_bar(&mut self, ui: &mut egui::Ui) {
        let menus = self.menus();
        let mut chosen = None;
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                for (title, items) in &menus {
                    ui.menu_button(*title, |ui| {
                        if let Some(command) = show_items(ui, items) {
                            chosen = Some(command);
                        }
                    });
                }
            });
        });
        if let Some(command) = chosen {
            self.run_command(command, ui.ctx());
        }
    }

    /// The keys of the Keybinds page. Not while a text field has the keyboard, where the keys
    /// belong to the field. The keys of the node editor only count while the pointer is over it.
    pub(crate) fn shortcuts(&mut self, ui: &egui::Ui) {
        if ui.ctx().text_edit_focused() || self.chrome.capturing.is_some() {
            return;
        }
        let over_editor = self.behavior.graph.hovered();
        let over_sheet = self.behavior.sheet.hovered();
        let shortcuts = self.behavior.controls.shortcuts();
        let pressed: Vec<Control> = ui.input_mut(|input| {
            shortcuts
                .into_iter()
                .filter(|(control, _)| over_editor || !control.is_editor_key())
                .filter(|(control, _)| over_sheet || !control.is_sheet_key())
                .filter(|(_, shortcut)| input.consume_shortcut(shortcut))
                .map(|(control, _)| control)
                .collect()
        });
        let mut pressed = pressed;
        if over_editor {
            pressed.extend(self.clipboard_presses(
                ui,
                [Control::CopyNodes, Control::CutNodes, Control::PasteNodes],
            ));
        }
        if over_sheet {
            pressed.extend(self.clipboard_presses(
                ui,
                [Control::SheetCopy, Control::SheetCut, Control::SheetPaste],
            ));
        }
        for control in pressed {
            if let Some(command) = Command::of_control(control) {
                self.run_command(command, ui.ctx());
            } else if let Some(action) = crate::SheetAction::of_control(control) {
                self.behavior.sheet.request(action);
            } else if let Some(action) = crate::EditorAction::of_control(control) {
                self.behavior.graph.request(action);
            }
        }
    }

    /// The window turns Ctrl+C, Ctrl+X and Ctrl+V into copy, cut and paste events and sends no key
    /// press for them. They count as the shortcut of the control that has that key now.
    fn clipboard_presses(
        &self,
        ui: &egui::Ui,
        [copy_to, cut_to, paste_to]: [Control; 3],
    ) -> Vec<Control> {
        let (copy, cut, paste) = ui.input(|input| {
            let has = |wanted: fn(&egui::Event) -> bool| input.events.iter().any(wanted);
            (
                has(|event| matches!(event, egui::Event::Copy)),
                has(|event| matches!(event, egui::Event::Cut)),
                has(|event| matches!(event, egui::Event::Paste(_))),
            )
        });
        [
            (copy_to, egui::Key::C, copy),
            (cut_to, egui::Key::X, cut),
            (paste_to, egui::Key::V, paste),
        ]
        .into_iter()
        .filter(|(control, key, happened)| {
            *happened
                && self.behavior.controls.binding(*control)
                    == Binding::Key(Chord::from_press(*key, egui::Modifiers::COMMAND))
        })
        .map(|(control, ..)| control)
        .collect()
    }

    /// Does what a menu item or a shortcut asks.
    pub(crate) fn run_command(&mut self, command: Command, ctx: &egui::Context) {
        match command {
            Command::NewProject => self.new_project(),
            Command::NewFromExample(number) => self.new_project_from_example(number),
            Command::OpenProject => self.open_dialog(DialogKind::Open),
            Command::Save => match self.behavior.folder {
                Some(_) => {
                    let saved = self.save_project();
                    self.report(saved);
                }
                None => self.open_dialog(DialogKind::SaveAs),
            },
            Command::SaveAs => self.open_dialog(DialogKind::SaveAs),
            Command::ExportBlock(id) => self.open_dialog(DialogKind::ExportBlock(id)),
            Command::ImportBlock => self.open_dialog(DialogKind::ImportBlock),
            Command::Quit => self.chrome.quit = true,
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
            Command::DarkTheme => self.choose_theme(Mode::Dark, "dark"),
            Command::LightTheme => self.choose_theme(Mode::Light, "light"),
            Command::OpenSettings => self.chrome.settings_open = true,
            Command::OpenPreferences => self.chrome.preferences_open = true,
            Command::UseTheme(name) => {
                let used = self.use_saved_theme(&name);
                self.report_theme(used);
            }
            Command::ImportOmarchyTheme(name) => {
                let imported = self.import_omarchy_theme(&name);
                self.report_theme(imported);
            }
            Command::ResetLayout => self.set_layout(default_workspace()),
            Command::TogglePane(pane) => self.toggle_pane(pane),
            Command::SaveWorkspace => {
                self.chrome.dialog = Some(Dialog {
                    kind: DialogKind::SaveWorkspace,
                    path: String::new(),
                });
            }
            Command::LoadWorkspace(name) => {
                if let Some(layout) = self.workspaces.as_ref().and_then(|w| w.load(&name)) {
                    self.set_layout(layout);
                }
            }
            Command::DeleteWorkspace(name) => {
                let deleted = self.workspaces.as_ref().map(|w| w.delete(&name));
                if let Some(Err(error)) = deleted {
                    self.behavior
                        .log
                        .push(format!("Cannot delete workspace {name}: {error}"));
                }
            }
            Command::ReportProblem => self.write_problem_report(),
            Command::CheckForUpdates => {
                if let Some(updater) = &mut self.updater {
                    updater.check_now(ctx);
                }
            }
            Command::About => self.chrome.about_open = true,
            Command::OpenHelp => self.chrome.help.open = true,
            Command::ToggleAgent => self.toggle_agent(),
            Command::OpenKeybinds => self.chrome.keybinds_open = true,
            Command::RunOnce => {
                if self.run.pending.is_none() {
                    self.run_once(ctx);
                }
            }
            Command::ToggleContinuous => self.set_continuous(!self.continuous()),
            Command::StepOnce => {
                if self.run.pending.is_none() {
                    self.step_once(ctx);
                }
            }
            Command::ToggleFullscreen => {
                let on = ctx.input(|input| input.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
            }
        }
    }

    /// Whether a pane of this kind is in the layout and not switched off.
    pub(crate) fn pane_shown(&self, pane: Pane) -> bool {
        self.tree
            .tiles
            .find_pane(&pane)
            .is_some_and(|tile| self.tree.tiles.is_visible(tile))
    }

    /// Switches a pane on or off. A layout saved without the pane gets it back beside the rest.
    fn toggle_pane(&mut self, pane: Pane) {
        if let Some(tile) = self.tree.tiles.find_pane(&pane) {
            self.tree.tiles.toggle_visibility(tile);
            if self.tree.tiles.is_visible(tile) {
                // A pane that comes back inside a tab group is the tab shown.
                self.tree.make_active(|id, _| id == tile);
            }
            return;
        }
        let added = self.tree.tiles.insert_pane(pane);
        let root = match self.tree.root() {
            Some(old) => self.tree.tiles.insert_horizontal_tile(vec![old, added]),
            None => added,
        };
        self.tree.root = Some(root);
    }

    /// Opens the agent connection, or closes it when it is open.
    fn toggle_agent(&mut self) {
        if self.chrome.agent.take().is_some() {
            self.behavior
                .log
                .push("Agent connection closed.".to_owned());
            return;
        }
        let folder = self.behavior.studio_dir.clone();
        // A copy of the open project is what the agent starts from; it never touches the
        // project in the window.
        let copy = folder.join("agent-project");
        let copied = self
            .behavior
            .project
            .save(&copy, &self.behavior.graph.positions())
            .map(|()| copy.clone())
            .map_err(|error| {
                self.behavior
                    .log
                    .push(format!("The agent starts empty: {error}"))
            })
            .ok();
        let opened = std::fs::create_dir_all(&folder).and_then(|()| {
            crate::agent::Agent::open(
                &folder.join("mcp.sock"),
                self.behavior.project.tools.clone(),
                folder.join("mcp-audit.jsonl"),
                copied,
            )
        });
        match opened {
            Ok(agent) => {
                self.behavior.log.push(format!(
                    "Agent connection open at {}. The agent works on a copy of this project in {}; every change it asks for waits for your answer.",
                    agent.socket().display(),
                    copy.display()
                ));
                self.chrome.agent = Some(agent);
            }
            Err(error) => self
                .behavior
                .log
                .push(format!("Cannot open the agent connection: {error}")),
        }
    }

    fn open_dialog(&mut self, kind: DialogKind) {
        self.chrome.dialog = Some(self.dialog_for(kind));
    }

    fn report_theme(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            self.behavior.log.push(error);
        }
    }

    fn choose_theme(&mut self, mode: Mode, name: &str) {
        self.set_mode(mode);
        self.remember_theme(name);
    }
}

/// The Help menu does not depend on the state.
fn help_menu() -> Vec<Item<Command>> {
    vec![
        Item::action("Help", Command::OpenHelp),
        Item::action("Report a problem...", Command::ReportProblem),
        Item::action("Check for updates...", Command::CheckForUpdates),
        Item::action("Agent connection (MCP)", Command::ToggleAgent),
        Item::action("About VisionCraft", Command::About),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(items: &[Item<Command>]) -> Vec<&str> {
        items
            .iter()
            .filter_map(|item| match item {
                Item::Action { label, .. }
                | Item::Toggle { label, .. }
                | Item::Submenu { label, .. } => Some(label.as_str()),
                Item::Separator => None,
            })
            .collect()
    }

    fn menu<'a>(menus: &'a [Menu], title: &str) -> &'a [Item<Command>] {
        menus
            .iter()
            .find(|(found, _)| *found == title)
            .map_or(&[], |(_, items)| items.as_slice())
    }

    #[test]
    fn the_menu_bar_has_four_menus() {
        let titles: Vec<_> = Studio::new()
            .with_example()
            .menus()
            .iter()
            .map(|(title, _)| *title)
            .collect();
        assert_eq!(titles, ["File", "Edit", "View", "Help"]);
    }

    #[test]
    fn a_new_project_lists_no_function_blocks_to_export() {
        let menus = Studio::new().with_example().menus();
        assert_eq!(
            labels(menu(&menus, "File")),
            [
                "New project",
                "Open project...",
                "Save",
                "Save as...",
                "New from example",
                "Import function block...",
                "Quit"
            ]
        );
    }

    #[test]
    fn undo_and_redo_are_greyed_out_without_history() {
        let menus = Studio::new().with_example().menus();
        let history = [Command::Undo, Command::Redo];
        for item in menu(&menus, "Edit") {
            if let Item::Action {
                command, enabled, ..
            } = item
                && history.contains(command)
            {
                assert!(!enabled);
            }
        }
    }

    #[test]
    fn save_shows_ctrl_s_and_redo_shows_the_shifted_combination() {
        let menus = Studio::new().with_example().menus();
        let shortcut_of = |title: &str, wanted: &Command| {
            menu(&menus, title).iter().find_map(|item| match item {
                Item::Action {
                    command, shortcut, ..
                } if command == wanted => *shortcut,
                _ => None,
            })
        };
        assert_eq!(
            shortcut_of("File", &Command::Save),
            Some(egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::S
            ))
        );
        assert_eq!(
            shortcut_of("Edit", &Command::Redo),
            Some(egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::Z
            ))
        );
    }

    #[test]
    fn tools_are_grouped_by_category_and_sorted_by_name() {
        let items = tool_items(&crate::builtin_tools());
        assert!(!items.is_empty());
        for category in &items {
            let Item::Submenu { items: tools, .. } = category else {
                continue;
            };
            let names: Vec<_> = tools
                .iter()
                .filter_map(|item| match item {
                    Item::Action { label, .. } => Some(label.clone()),
                    _ => None,
                })
                .collect();
            let mut sorted = names.clone();
            sorted.sort();
            assert!(!names.is_empty());
            assert_eq!(names, sorted);
        }
    }
}
