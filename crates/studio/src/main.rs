//! The VisionCraft studio program.

use eframe::egui;

fn main() -> eframe::Result {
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
                studio::Studio::new().with_runtimes_file(studio::default_runtimes_file()),
            ))
        }),
    )
}
