//! Colors and the themes the user can pick.
//!
//! A theme is an Omarchy `colors.toml` palette. The Omarchy themes ship inside the studio. A theme
//! the user adds (a file in the themes folder, or an installed Omarchy theme the studio does not
//! have) is copied into a folder next to the remembered choice, so the studio never reads Omarchy's
//! files again and does not follow what Omarchy shows.

use super::*;

/// A theme found in a folder: its name and its `colors.toml`.
pub(crate) type FoundTheme = (String, std::path::PathBuf);

impl Studio {
    /// Where the choice of theme is remembered. The saved choice is applied now: `dark`, `light`,
    /// or the name of a theme in the studio's themes folder (next to this file). A name that is
    /// not there any more gives the dark theme. A choice made in the View menu is saved again.
    #[must_use]
    pub fn with_theme_file(mut self, file: std::path::PathBuf) -> Self {
        let saved = std::fs::read_to_string(&file).unwrap_or_default();
        self.look.theme_file = Some(file);
        let name = saved.trim();
        match name {
            "light" => self.set_mode(Mode::Light),
            "dark" | "" => self.set_mode(Mode::Dark),
            other => {
                if self.use_saved_theme(other).is_err() {
                    self.set_mode(Mode::Dark);
                }
            }
        }
        self
    }

    /// The folder of the themes the user picked or added by hand.
    fn themes_dir(&self) -> Option<std::path::PathBuf> {
        self.look
            .theme_file
            .as_ref()?
            .parent()
            .map(|dir| dir.join("themes"))
    }

    /// The themes in the studio's folder, by name. Every `*.toml` file there is one, so a custom
    /// theme is a file the user drops in.
    #[must_use]
    pub fn saved_themes(&self) -> Vec<String> {
        let Some(dir) = self.themes_dir() else {
            return Vec::new();
        };
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                (path.extension()? == "toml")
                    .then(|| path.file_stem()?.to_str().map(str::to_owned))
                    .flatten()
            })
            .collect();
        names.sort();
        names
    }

    /// Every theme the user can pick besides the two of VisionCraft: the built-in ones and the
    /// ones in the studio's folder, by name.
    #[must_use]
    pub fn themes(&self) -> Vec<String> {
        let mut names: Vec<String> = builtin_themes::names().map(str::to_owned).collect();
        names.extend(self.saved_themes());
        names.sort();
        names.dedup();
        names
    }

    /// The Omarchy themes installed on this PC that the studio does not have yet, by name.
    #[must_use]
    pub fn omarchy_themes(&self) -> Vec<String> {
        let known = self.themes();
        let mut found: Vec<String> = find_omarchy_themes(&omarchy_theme_dirs())
            .into_iter()
            .map(|(name, _)| name)
            .filter(|name| !known.contains(name))
            .collect();
        found.sort();
        found.dedup();
        found
    }

    /// Applies a theme from the studio's folder and remembers it.
    ///
    /// # Errors
    ///
    /// The theme is not in the folder, or its file is not a palette.
    pub fn use_saved_theme(&mut self, name: &str) -> Result<(), String> {
        if !Workspaces::valid_name(name) {
            return Err(format!("'{name}' is not a theme name"));
        }
        // A file in the studio's folder wins, so the user can change a built-in theme.
        let own = self
            .themes_dir()
            .and_then(|dir| std::fs::read_to_string(dir.join(format!("{name}.toml"))).ok());
        let text = own
            .or_else(|| builtin_themes::find(name).map(str::to_owned))
            .ok_or_else(|| format!("theme {name}: there is no such theme"))?;
        self.look.palette =
            Palette::from_omarchy(&text).map_err(|error| format!("theme {name}: {error}"))?;
        self.remember_theme(name);
        Ok(())
    }

    /// Copies an installed Omarchy theme into the studio's folder, once, and applies it. Omarchy
    /// is not read again, so changing Omarchy's theme later changes nothing here.
    ///
    /// # Errors
    ///
    /// The theme is not installed, is not a palette, or cannot be copied.
    pub fn import_omarchy_theme(&mut self, name: &str) -> Result<(), String> {
        self.import_theme_from(&omarchy_theme_dirs(), name)
    }

    /// Like [`Studio::import_omarchy_theme`], looking for the theme in `dirs`.
    ///
    /// # Errors
    ///
    /// The theme is not in `dirs`, is not a palette, or cannot be copied.
    pub fn import_theme_from(
        &mut self,
        dirs: &[std::path::PathBuf],
        name: &str,
    ) -> Result<(), String> {
        let dir = self.themes_dir().ok_or("the studio has no themes folder")?;
        let (_, source) = find_omarchy_themes(dirs)
            .into_iter()
            .find(|(found, _)| found == name)
            .ok_or_else(|| format!("no Omarchy theme '{name}'"))?;
        let text = std::fs::read_to_string(&source)
            .map_err(|error| format!("{}: {error}", source.display()))?;
        Palette::from_omarchy(&text).map_err(|error| format!("theme {name}: {error}"))?;
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        std::fs::write(dir.join(format!("{name}.toml")), text)
            .map_err(|error| error.to_string())?;
        self.use_saved_theme(name)
    }

    /// Saves the theme the user chose, when a file for it is set. A failure goes to the log: the
    /// choice then holds for this session only.
    pub(crate) fn remember_theme(&mut self, choice: &str) {
        let Some(file) = self.look.theme_file.clone() else {
            return;
        };
        let saved = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&file, choice));
        if let Err(error) = saved {
            self.behavior.log.push(format!(
                "Cannot remember the theme in {}: {error}",
                file.display()
            ));
        }
    }

    /// The colors in use.
    #[must_use]
    pub const fn palette(&self) -> &Palette {
        &self.look.palette
    }

    /// Switches between the blue dark and the blue light theme.
    pub fn set_mode(&mut self, mode: Mode) {
        self.look.palette = Palette::visioncraft(mode);
    }
}

/// The folders in `dirs` that hold a `colors.toml`, by the folder's name.
fn find_omarchy_themes(dirs: &[std::path::PathBuf]) -> Vec<FoundTheme> {
    dirs.iter()
        .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten())
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let colors = entry.path().join("colors.toml");
            let name = entry.file_name().to_str()?.to_owned();
            (colors.is_file() && Workspaces::valid_name(&name)).then_some((name, colors))
        })
        .collect()
}
