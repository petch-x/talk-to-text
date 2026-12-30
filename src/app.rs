//! The native push-to-talk window. All inference happens on a background worker so the
//! animation keeps running smoothly while the model loads or decodes speech.
//!
//! Submodules split the window by responsibility:
//! - [`theme`]: palette, fonts and egui style
//! - [`engine`]: background transcription worker
//! - [`session`]: recording and transcription state transitions
//! - [`hotkeys`]: global shortcut listener, capture and preference syncing
//! - [`background`]: tray, HUD and window visibility
//! - [`capture`]: key events -> custom shortcut chords
//! - [`ui`] / [`widgets`]: painted cards and reusable decorations

mod background;
mod capture;
mod engine;
mod hotkeys;
mod session;
#[cfg(test)]
mod tests;
mod theme;
mod ui;
mod widgets;

use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, Frame, Margin, ScrollArea, TextureHandle, ViewportCommand};
use talk_to_text::audio::Recorder;
use talk_to_text::shortcut::{self, CustomShortcut, Listener, ShortcutBinding};
use talk_to_text::streaming::LocalAgreement;

use crate::hud::HudController;
use crate::tray::TrayUi;
use capture::ShortcutCapture;
use engine::{EngineEvent, EngineRequest, spawn_engine};
use theme::{
    BG, CONTENT_MAX_WIDTH, activate_app, configure_style, install_fonts, load_logo_texture,
};
use widgets::{draw_footer, draw_header, paint_background};

struct ActiveRecording {
    recorder: Recorder,
    started_at: Instant,
}

struct RealtimeSession {
    generation: u64,
    agreement: LocalAgreement,
    /// Exactly the text already inserted into the frontmost app, chunk by chunk.
    typed: String,
    in_flight: bool,
    last_request_at: Option<Instant>,
    last_decoded_duration: f32,
    finalizing: bool,
    paused: bool,
}

impl RealtimeSession {
    fn new(generation: u64) -> Self {
        Self {
            generation,
            agreement: LocalAgreement::new(),
            typed: String::new(),
            in_flight: false,
            last_request_at: None,
            last_decoded_duration: 0.0,
            finalizing: false,
            paused: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum HotkeyStatus {
    NeedsPermission,
    Starting,
    Active,
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisualState {
    Loading,
    Idle,
    Recording,
    Transcribing,
    EngineError,
}

pub struct TalkToTextApp {
    engine_tx: Sender<EngineRequest>,
    engine_rx: Receiver<EngineEvent>,
    loading_model: bool,
    engine_ready: bool,
    engine_error: Option<String>,
    recording: Option<ActiveRecording>,
    transcribing: bool,
    result: Option<String>,
    error: Option<String>,
    copied_at: Option<Instant>,
    shortcut: ShortcutBinding,
    custom_shortcut: Option<CustomShortcut>,
    capturing_shortcut: Option<ShortcutCapture>,
    hotkey_listener: Option<Listener>,
    hotkey_status: HotkeyStatus,
    accessibility_trusted: bool,
    hotkey_checked_at: Instant,
    hotkey_owns_recording: bool,
    pending_auto_insert: bool,
    tray: Option<TrayUi>,
    window_visible: bool,
    quitting: bool,
    logo_texture: Option<TextureHandle>,
    realtime_typing: bool,
    streaming: Option<RealtimeSession>,
    next_stream_generation: u64,
    hud: Option<HudController>,
}

impl TalkToTextApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        configure_style(&cc.egui_ctx);
        let (engine_tx, engine_rx) = spawn_engine(&cc.egui_ctx);
        let preferences = shortcut::load_saved_preferences();
        let shortcut = preferences.shortcut;
        let custom_shortcut = preferences.custom_shortcut;
        let realtime_typing = preferences.realtime_typing;
        let trusted = shortcut::is_accessibility_trusted();
        let logo_texture = load_logo_texture(&cc.egui_ctx);
        let hud = HudController::new();
        let mut app = Self {
            engine_tx,
            engine_rx,
            loading_model: true,
            engine_ready: false,
            engine_error: None,
            recording: None,
            transcribing: false,
            result: None,
            error: None,
            copied_at: None,
            shortcut,
            custom_shortcut,
            capturing_shortcut: None,
            hotkey_listener: None,
            hotkey_status: if trusted {
                HotkeyStatus::Starting
            } else {
                HotkeyStatus::NeedsPermission
            },
            accessibility_trusted: trusted,
            hotkey_checked_at: Instant::now(),
            hotkey_owns_recording: false,
            pending_auto_insert: false,
            tray: None,
            window_visible: true,
            quitting: false,
            logo_texture,
            realtime_typing,
            streaming: None,
            next_stream_generation: 1,
            hud,
        };
        match TrayUi::new(&cc.egui_ctx, preferences) {
            Ok(tray) => {
                app.tray = Some(tray);
                // Menu-bar app: no Dock icon, no app menu; closing the window only hides it.
                activate_app();
            }
            Err(message) => app.error = Some(message),
        }
        if trusted {
            app.start_hotkey_listener(&cc.egui_ctx);
        } else {
            // Make the missing permission obvious on launch instead of silently ignoring the
            // global shortcut. The standard alert's button opens the right Settings pane.
            shortcut::prompt_for_accessibility();
        }
        app.refresh_tray();
        app
    }
}

impl eframe::App for TalkToTextApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive_engine_events();
        self.tick_recording();
        self.pump_realtime();
        self.poll_tray(ctx);
        self.poll_shortcut(ctx);
        self.handle_shortcut_capture_events(ctx);
        if let Some(capture) = &self.capturing_shortcut {
            let unfocused = ctx.input(|input| input.viewport().focused == Some(false));
            if (unfocused && capture.started_at.elapsed() >= Duration::from_millis(300))
                || self.recording.is_some()
            {
                self.cancel_custom_capture(ctx);
            }
        }
        if ctx.input(|input| input.viewport().close_requested())
            && self.tray.is_some()
            && !self.quitting
        {
            // Closing the window keeps the app alive in the menu bar.
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if self.capturing_shortcut.is_some() {
                self.cancel_custom_capture(ctx);
            }
            self.hide_window(ctx);
        }
        self.refresh_tray();
        self.update_hud();
        if !self.quitting {
            // Fast cadence while recording/decoding/capturing (also when hidden), otherwise a
            // low-frequency wake keeps Accessibility grants/revocations and tray status in sync.
            let quick = self.recording.is_some()
                || self.streaming.is_some()
                || self.transcribing
                || self.pending_auto_insert
                || self.capturing_shortcut.is_some();
            ctx.request_repaint_after(Duration::from_millis(if quick { 33 } else { 800 }));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(24, 0)))
            .show(ui, |ui| {
                let full = ui.available_rect_before_wrap();
                paint_background(ui.painter(), full);
                ScrollArea::vertical()
                    .id_salt("main_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let available = ui.available_width();
                        let content_width = available.min(CONTENT_MAX_WIDTH);
                        let side = ((available - content_width) / 2.0).max(0.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.add_space(side);
                            ui.vertical(|ui| {
                                ui.set_width(content_width);
                                ui.add_space(20.0);
                                draw_header(ui, self.logo_texture.as_ref());
                                ui.add_space(18.0);
                                self.draw_recorder_card(ui, &ctx);
                                if self.error.is_some() {
                                    ui.add_space(12.0);
                                    self.draw_error_banner(ui);
                                }
                                if let Some(message) = &self.engine_error {
                                    ui.add_space(12.0);
                                    self.draw_engine_error_banner(ui, message);
                                }
                                ui.add_space(14.0);
                                self.draw_result_card(ui, &ctx);
                                ui.add_space(14.0);
                                self.draw_shortcut_card(ui, &ctx);
                                ui.add_space(14.0);
                                draw_footer(ui);
                                ui.add_space(16.0);
                            });
                        });
                    });
            });
    }
}
