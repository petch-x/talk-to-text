//! Palette, fonts and egui style shared by the window cards.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextureHandle, TextureOptions,
    vec2,
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

// ── Palette ────────────────────────────────────────────────────────────────────
pub(super) const BG: Color32 = Color32::from_rgb(0xF6, 0xF2, 0xEB);
pub(super) const CARD: Color32 = Color32::from_rgb(0xFF, 0xFE, 0xFB);
pub(super) const CARD_BORDER: Color32 = Color32::from_rgb(0xE9, 0xE1, 0xD6);
pub(super) const INK: Color32 = Color32::from_rgb(0x17, 0x2C, 0x2A);
pub(super) const MUTED: Color32 = Color32::from_rgb(0x69, 0x7B, 0x76);
pub(super) const FAINT: Color32 = Color32::from_rgb(0x98, 0xA5, 0xA0);
pub(super) const TEAL: Color32 = Color32::from_rgb(0x10, 0x60, 0x59);
pub(super) const TEAL_HOVER: Color32 = Color32::from_rgb(0x0D, 0x74, 0x6A);
pub(super) const TEAL_DARK: Color32 = Color32::from_rgb(0x0C, 0x4D, 0x48);
pub(super) const CORAL: Color32 = Color32::from_rgb(0xE6, 0x5D, 0x43);
pub(super) const CORAL_HOVER: Color32 = Color32::from_rgb(0xD8, 0x50, 0x38);
pub(super) const CORAL_DARK: Color32 = Color32::from_rgb(0xA9, 0x3D, 0x2B);
pub(super) const SUCCESS: Color32 = Color32::from_rgb(0x18, 0x8C, 0x6B);
pub(super) const BUSY_BUTTON: Color32 = Color32::from_rgb(0x64, 0x99, 0x92);
pub(super) const WHITE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub(super) const ERROR_BG: Color32 = Color32::from_rgb(0xFC, 0xEB, 0xE3);
pub(super) const ERROR_BORDER: Color32 = Color32::from_rgb(0xF4, 0xC8, 0xBA);
pub(super) const ERROR_INK: Color32 = Color32::from_rgb(0xA1, 0x3B, 0x29);
pub(super) const WARN_BG: Color32 = Color32::from_rgb(0xFA, 0xEC, 0xD9);
pub(super) const WARN_HOVER: Color32 = Color32::from_rgb(0xF5, 0xE1, 0xC5);
pub(super) const WARN_BORDER: Color32 = Color32::from_rgb(0xEA, 0xC9, 0xA1);
pub(super) const WARN_INK: Color32 = Color32::from_rgb(0x8B, 0x57, 0x1D);
pub(super) const READY_BG: Color32 = Color32::from_rgb(0xE3, 0xF3, 0xEC);

pub(super) const CONTENT_MAX_WIDTH: f32 = 552.0;
pub(super) const CARD_HEIGHT: f32 = 376.0;
pub(super) const RESULT_HEIGHT: f32 = 178.0;
/// How much speech must be buffered before the first partial decode in realtime mode.
pub(super) const REALTIME_START_SECONDS: f32 = 0.55;
/// Don't re-decode until this much new audio has arrived (the decode itself takes ~0.6 s).
pub(super) const REALTIME_MIN_NEW_AUDIO_SECONDS: f32 = 0.20;
/// Floor between partial requests so a much faster machine still cannot spin.
pub(super) const REALTIME_MIN_INTERVAL: Duration = Duration::from_millis(180);
/// Realtime typing stays inside one 30-second Whisper window; the offline flow keeps 60 s.
pub(super) const REALTIME_MAX_RECORD_SECONDS: f32 = 30.0;

// ── Fonts ──────────────────────────────────────────────────────────────────────
#[derive(Clone, Copy)]
pub(super) enum Weight {
    Regular,
    Medium,
    SemiBold,
    Bold,
}

pub(super) fn font(size: f32, weight: Weight) -> FontId {
    let family = match weight {
        Weight::Regular => FontFamily::Proportional,
        Weight::Medium => FontFamily::Name("ThaiMedium".into()),
        Weight::SemiBold => FontFamily::Name("ThaiSemiBold".into()),
        Weight::Bold => FontFamily::Name("ThaiBold".into()),
    };
    FontId::new(size, family)
}

pub(super) fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let faces: [(&str, &[u8]); 4] = [
        (
            "thai-regular",
            &include_bytes!("../../assets/fonts/NotoSansThai-Regular.ttf")[..],
        ),
        (
            "thai-medium",
            &include_bytes!("../../assets/fonts/NotoSansThai-Medium.ttf")[..],
        ),
        (
            "thai-semibold",
            &include_bytes!("../../assets/fonts/NotoSansThai-SemiBold.ttf")[..],
        ),
        (
            "thai-bold",
            &include_bytes!("../../assets/fonts/NotoSansThai-Bold.ttf")[..],
        ),
    ];
    for (name, bytes) in faces {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "thai-regular".to_owned());
    }
    for (family, face) in [
        ("ThaiMedium", "thai-medium"),
        ("ThaiSemiBold", "thai-semibold"),
        ("ThaiBold", "thai-bold"),
    ] {
        fonts.families.insert(
            FontFamily::Name(family.into()),
            vec![face.to_owned(), "thai-regular".to_owned()],
        );
    }
    ctx.set_fonts(fonts);
}

pub(super) fn configure_style(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Light);
    ctx.global_style_mut(|style| {
        style.visuals = egui::Visuals::light();
        style.visuals.panel_fill = BG;
        style.visuals.window_fill = BG;
        style.visuals.override_text_color = Some(INK);
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
    });
}

pub(super) fn load_logo_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../../assets/logo-bubbles.png");
    let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().ok()?;
    let mut buffer = vec![0_u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    if info.color_type != png::ColorType::Rgba {
        return None;
    }
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [info.width as usize, info.height as usize],
        &buffer[..info.buffer_size()],
    );
    Some(ctx.load_texture("bubble-logo", image, TextureOptions::LINEAR))
}

pub(super) fn activate_app() {
    if let Some(marker) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(marker);
        let _ = app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        app.activate();
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
}

pub(super) fn rgba(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

pub(super) fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()))
}
