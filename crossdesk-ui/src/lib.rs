mod app;
mod bridge;
#[cfg(target_os = "macos")]
mod macos_privacy;
mod model;
mod scan;
mod theme;
mod tray;
mod updates;
#[cfg(windows)]
mod windows_system;

use eframe::egui;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum UiError {
    #[error("CrossDesk frontend failed: {0}")]
    Run(String),
}

pub fn run(
    local_commit: [u8; 8],
    owns_service: bool,
    version: &'static str,
) -> Result<(), UiError> {
    let viewport = egui::ViewportBuilder::default()
        .with_title("CrossDesk")
        .with_inner_size([960.0, 680.0])
        .with_min_inner_size([760.0, 560.0]);

    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_title_shown(false)
        .with_titlebar_shown(false)
        .with_titlebar_buttons_shown(true);

    #[cfg(windows)]
    let viewport = viewport
        .with_decorations(false)
        .with_icon(std::sync::Arc::new(egui::IconData {
            rgba: tray::windows_app_icon_pixels(),
            width: 64,
            height: 64,
        }));

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "CrossDesk",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::CrossDeskApp::new(
                cc,
                local_commit,
                owns_service,
                version,
            )))
        }),
    )
    .map_err(|error| UiError::Run(error.to_string()))
}
