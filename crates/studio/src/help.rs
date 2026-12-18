//! The built-in help: the getting-started guide, a reference of every tool made from the tools
//! themselves (so it is never out of date) and a reference of the sheet's formulas.

use eframe::egui;
use tool_api::{Descriptor, Registry};

/// The getting-started guide, the same file as in the repository.
const GETTING_STARTED: &str = include_str!("../../../docs/GETTING-STARTED.md");

/// What the help window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Page {
    #[default]
    GettingStarted,
    Tools,
    Sheet,
    Drivers,
}

impl Page {
    const ALL: [Self; 4] = [
        Self::GettingStarted,
        Self::Tools,
        Self::Sheet,
        Self::Drivers,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::GettingStarted => "Getting started",
            Self::Tools => "Tools",
            Self::Sheet => "Sheet and formulas",
            Self::Drivers => "Drivers",
        }
    }
}

/// The help window: which page it shows and what is typed in its search box.
#[derive(Default)]
pub(crate) struct Help {
    pub(crate) open: bool,
    page: Page,
    filter: String,
}

/// What one tool takes and gives, in the help's small Markdown.
fn tool_text(descriptor: &Descriptor) -> String {
    let ports = |ports: &[tool_api::PortSpec]| -> String {
        if ports.is_empty() {
            return "none".to_owned();
        }
        ports
            .iter()
            .map(|port| {
                let optional = if port.optional { ", optional" } else { "" };
                format!("{} ({}{optional})", port.name, port.port_type)
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let params = if descriptor.params.is_empty() {
        "none".to_owned()
    } else {
        descriptor
            .params
            .iter()
            .map(|param| format!("{} (`{}`)", param.label, param.name))
            .collect::<Vec<_>>()
            .join("; ")
    };
    format!(
        "### {} (`{}`)\n\n- Version: {}\n- Inputs: {}\n- Outputs: {}\n- Settings: {}\n- Search words: {}\n- What changed: {}\n",
        descriptor.name,
        descriptor.id,
        descriptor.version,
        ports(&descriptor.inputs),
        ports(&descriptor.outputs),
        params,
        descriptor.keywords.join(", "),
        descriptor.changelog
    )
}

/// The reference of every tool, grouped by category: name, id, inputs, outputs and parameters.
pub(crate) fn tools_page(tools: &Registry) -> String {
    let mut all: Vec<&tool_api::Descriptor> = tools.descriptors().collect();
    all.sort_by(|a, b| (&a.category, &a.name).cmp(&(&b.category, &b.name)));
    let mut text =
        String::from("# Tools\n\nEvery tool of this studio, as the tool itself describes it.\n\n");
    let mut category = "";
    for descriptor in all {
        if descriptor.category != category {
            category = &descriptor.category;
            text.push_str(&format!("## {category}\n\n"));
        }
        text.push_str(&tool_text(descriptor));
        text.push('\n');
    }
    text
}

/// The installed drivers: id, version, the settings and address fields, and what changed.
pub(crate) fn drivers_page() -> String {
    let mut registry = driver_api::DriverRegistry::new();
    let _ = visiondrivers::register_all(&mut registry);
    let fields = |specs: &[tool_api::ParamSpec]| -> String {
        if specs.is_empty() {
            return "none".to_owned();
        }
        specs
            .iter()
            .map(|spec| format!("{} (`{}`)", spec.label, spec.name))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let mut all: Vec<&driver_api::DriverDescriptor> = registry.descriptors().collect();
    all.sort_by(|a, b| (&a.name, a.version).cmp(&(&b.name, b.version)));
    let mut text = String::from(
        "# Drivers\n\nEvery driver built into this studio. A device pins the exact version.\n\n",
    );
    for driver in all {
        text.push_str(&format!(
            "### {} (`{}`)\n\n- Version: {}\n- Opening settings: {}\n- Settings a program may change: {}\n- Address fields: {}\n- What changed: {}\n\n",
            driver.name,
            driver.id,
            driver.version,
            fields(&driver.config),
            fields(&driver.settings),
            fields(&driver.addresses),
            driver.changelog
        ));
    }
    text
}

/// The reference of the sheet: how to type, the operators, the functions, and the getters that
/// read the results of tools.
pub(crate) fn sheet_page() -> String {
    let getters: Vec<String> = sheet_formula::GETTERS
        .iter()
        .map(|(function, role)| format!("- `{function}(Tool)` reads `Tool.{role}`"))
        .collect();
    format!(
        "# Sheet and formulas\n\n\
         The Sheet tab is a spreadsheet that programs the vision system. Function cells are tools, \
         result cells show an output of a tool, and the other cells are yours: type a number, text, \
         or a formula that starts with `=`. Every formula is a node of the program, so a run \
         computes it, and a tool's parameter can read it (type `=D1` in the small field before the \
         parameter).\n\n\
         ## Reading the program\n\n\
         - `B3` is a cell, `A1:C4` a block of cells.\n\
         - `Blob.count` is the `count` output of the tool named Blob.\n\
         - `GET(Tool, \"role\")` reads the output `role` of any tool.\n\
         - `Ring.circle.radius` takes a number out of a shape: point `x` `y`; line `ax` `ay` `bx` \
           `by` `length` `angle`; circle `x` `y` `radius` `diameter`; ellipse `x` `y` `radius_x` \
           `radius_y` `angle`.\n\n\
         ## Getters\n\n\
         One getter for each of the most common results; every tool names such a result the \
         same way.\n\n{}\n\n\
         ## Functions\n\n\
         SUM PRODUCT AVERAGE MIN MAX MEDIAN VAR STDEV COUNT COUNTA COUNTBLANK COUNTIF SUMIF ABS SIGN \
         INT TRUNC ROUND ROUNDUP ROUNDDOWN MOD POWER SQRT EXP LN LOG10 LOG PI SIN COS TAN ASIN ACOS \
         ATAN ATAN2 DEGREES RADIANS HYPOT IF IFERROR IFNA AND OR XOR NOT TRUE FALSE LEN UPPER LOWER \
         TRIM CONCAT LEFT RIGHT MID VALUE TEXT ISNUMBER ISTEXT ISBLANK ISERROR ISNA NA\n\n\
         Operators: `+ - * / ^ & = <> < <= > >=` and `%` after a number.\n\n\
         ## Keys\n\n\
         The keys of the sheet (copy, paste, fill, bold, insert and delete rows) are in Edit > \
         Keybinds, under Sheet.\n",
        getters.join("\n")
    )
}

/// Draws a page written in the small subset of Markdown the help pages use: headings, bullet
/// lists, indented code and paragraphs.
pub(crate) fn show_markdown(ui: &mut egui::Ui, text: &str, filter: &str) {
    let filter = filter.to_lowercase();
    let mut paragraph = String::new();
    let flush = |ui: &mut egui::Ui, paragraph: &mut String| {
        if !paragraph.is_empty() {
            ui.label(paragraph.trim());
            paragraph.clear();
        }
    };
    for line in text.lines() {
        if !filter.is_empty() && !line.to_lowercase().contains(&filter) && !line.starts_with('#') {
            continue;
        }
        if let Some(heading) = line.strip_prefix("### ") {
            flush(ui, &mut paragraph);
            ui.label(egui::RichText::new(heading).strong());
        } else if let Some(heading) = line.strip_prefix("## ") {
            flush(ui, &mut paragraph);
            ui.add_space(6.0);
            ui.heading(heading);
        } else if let Some(heading) = line.strip_prefix("# ") {
            flush(ui, &mut paragraph);
            ui.heading(heading);
        } else if let Some(item) = line.trim_start().strip_prefix("- ") {
            flush(ui, &mut paragraph);
            ui.label(format!("\u{2022} {item}"));
        } else if line.starts_with("    ") {
            flush(ui, &mut paragraph);
            ui.label(egui::RichText::new(line.trim_start()).monospace());
        } else if line.trim().is_empty() {
            flush(ui, &mut paragraph);
        } else {
            paragraph.push_str(line.trim());
            paragraph.push(' ');
        }
    }
    flush(ui, &mut paragraph);
}

impl Help {
    /// Draws the window when it is open.
    pub(crate) fn show(&mut self, ctx: &egui::Context, tools: &Registry) {
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Help")
            .open(&mut open)
            .default_size([640.0, 520.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for page in Page::ALL {
                        ui.selectable_value(&mut self.page, page, page.title());
                    }
                    ui.separator();
                    let label = ui.label("Search");
                    ui.text_edit_singleline(&mut self.filter)
                        .labelled_by(label.id);
                });
                ui.separator();
                let text = match self.page {
                    Page::GettingStarted => GETTING_STARTED.to_owned(),
                    Page::Tools => tools_page(tools),
                    Page::Sheet => sheet_page(),
                    Page::Drivers => drivers_page(),
                };
                egui::ScrollArea::vertical().show(ui, |ui| {
                    show_markdown(ui, &text, &self.filter);
                });
            });
        self.open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Registry {
        let mut tools = Registry::new();
        let _ = visiontools::register_all(&mut tools);
        tools
    }

    #[test]
    fn the_tool_reference_lists_every_tool_with_its_ports() {
        let tools = tools();
        let page = tools_page(&tools);
        for descriptor in tools.descriptors() {
            assert!(
                page.contains(&descriptor.name),
                "{} is missing",
                descriptor.name
            );
            assert!(page.contains(&format!("`{}`", descriptor.id)));
        }
        assert!(page.contains("- Outputs: difference (image)"), "{page}");
        assert!(page.contains("match (BOOL)"));
    }

    #[test]
    fn the_tool_and_driver_pages_give_versions_and_what_changed() {
        let tools = tools();
        let page = tools_page(&tools);
        assert!(page.contains("- Version: 1"));
        for descriptor in tools.descriptors() {
            assert!(page.contains(&descriptor.changelog), "{}", descriptor.name);
        }
        let drivers = drivers_page();
        let mut registry = driver_api::DriverRegistry::new();
        assert!(visiondrivers::register_all(&mut registry).is_ok());
        for driver in registry.descriptors() {
            assert!(
                drivers.contains(&format!("`{}`", driver.id)),
                "{}",
                driver.id
            );
            assert!(drivers.contains(&driver.changelog), "{}", driver.id);
        }
    }

    #[test]
    fn the_sheet_reference_names_every_getter_and_function() {
        let page = sheet_page();
        for (getter, role) in sheet_formula::GETTERS {
            assert!(page.contains(&format!("`{getter}(Tool)` reads `Tool.{role}`")));
        }
        for function in ["SUM", "IFERROR", "ATAN2", "CONCAT", "COUNTIF"] {
            assert!(page.contains(function), "{function}");
        }
    }

    #[test]
    fn the_getting_started_guide_is_the_one_in_the_repository() {
        assert!(GETTING_STARTED.starts_with("# Getting started with VisionCraft"));
    }
}
