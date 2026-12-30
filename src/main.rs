mod app;
mod hud;
mod tray;

use app::TalkToTextApp;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("เสียงเป็นข้อความ")
            .with_app_id("local.talk-to-text.app")
            .with_inner_size([600.0, 960.0])
            .with_min_inner_size([540.0, 680.0])
            .with_resizable(true),
        ..Default::default()
    };
    eframe::run_native(
        "talk-to-text",
        options,
        Box::new(|cc| Ok(Box::new(TalkToTextApp::new(cc)))),
    )
}
