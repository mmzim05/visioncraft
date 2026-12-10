//! Colors and the theme file the studio follows.

use super::*;

impl Studio {
    /// Follows the colors in an Omarchy `colors.toml`: they are applied now and again whenever the
    /// file changes (Omarchy rewrites it when the user picks another theme). A file that cannot be
    /// read leaves the colors as they are.
    #[must_use]
    pub fn following_theme(mut self, path: std::path::PathBuf) -> Self {
        self.look.follow_theme = Some((path, None));
        self.refresh_theme();
        self
    }

    /// Where the choice of theme is remembered. The saved choice is applied now: `dark`, `light` or
    /// `omarchy`. With no saved choice the studio follows the Omarchy theme when the system has
    /// one,
    /// and is dark otherwise. A choice made in the View menu is saved again.
    #[must_use]
    pub fn with_theme_file(mut self, file: std::path::PathBuf) -> Self {
        let saved = std::fs::read_to_string(&file).unwrap_or_default();
        let choice = match saved.trim() {
            "dark" => "dark",
            "light" => "light",
            "omarchy" => "omarchy",
            _ if omarchy_colors_path().is_file() => "omarchy",
            _ => "dark",
        };
        self.look.theme_file = Some(file);
        match choice {
            "light" => self.set_mode(Mode::Light),
            "omarchy" => {
                self.look.follow_theme = Some((omarchy_colors_path(), None));
                self.refresh_theme();
            }
            _ => self.set_mode(Mode::Dark),
        }
        self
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

    /// Stops following the Omarchy theme.
    pub fn stop_following_theme(&mut self) {
        self.look.follow_theme = None;
    }

    /// Whether the colors follow an Omarchy theme.
    #[must_use]
    pub const fn follows_theme(&self) -> bool {
        self.look.follow_theme.is_some()
    }

    /// Reads the followed colors file when it changed.
    pub(crate) fn refresh_theme(&mut self) {
        let Some((path, seen)) = &mut self.look.follow_theme else {
            return;
        };
        let modified = std::fs::metadata(&*path)
            .and_then(|meta| meta.modified())
            .ok();
        if modified == *seen {
            return;
        }
        *seen = modified;
        let loaded = std::fs::read_to_string(&*path)
            .map_err(|error| error.to_string())
            .and_then(|text| Palette::from_omarchy(&text));
        match loaded {
            Ok(palette) => self.look.palette = palette,
            Err(error) => self.behavior.log.push(format!(
                "Cannot follow the theme in {}: {error}",
                path.display()
            )),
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
