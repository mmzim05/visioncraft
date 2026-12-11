//! The VisionCraft studio program.

use eframe::egui;

fn main() -> eframe::Result {
    studio::install_crash_hook(studio::default_studio_dir());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VisionCraft studio")
            .with_inner_size([1280.0, 800.0]),
        ..eframe::NativeOptions::default()
    };
    eframe::run_native(
        "VisionCraft studio",
        options,
        Box::new(|_creation| {
            Ok(Box::new(
                studio::Studio::new()
                    .with_runtimes_file(studio::default_runtimes_file())
                    .with_workspaces_dir(studio::default_workspaces_dir())
                    .with_theme_file(studio::default_theme_file())
                    .with_controls_file(studio::default_controls_file())
                    .with_studio_dir(studio::default_studio_dir())
                    .with_updates(
                        studio::default_studio_dir().join("update.json"),
                        studio::curl_latest,
                        // A development build never asks by itself.
                        !cfg!(debug_assertions),
                        updater::release::managed_by(),
                    ),
            ))
        }),
    )
}
