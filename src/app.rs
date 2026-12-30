//! The native push-to-talk window. All inference happens on a background worker so the
//! animation keeps running smoothly while the model loads or decodes speech.

use std::io::Cursor;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Id, Key, Label, Layout, Margin, Painter, Pos2, Rect, RichText, Role, ScrollArea, Sense, Shadow,
    Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder, ViewportCommand, WidgetInfo,
    pos2, vec2,
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use talk_to_text::audio::{self, Recorder};
use talk_to_text::shortcut::{
    self, ChordKey, CustomShortcut, Listener, ListenerEvent, MAX_CHORD_KEYS, MOD_COMMAND,
    MOD_CONTROL, MOD_FN, MOD_OPTION, MOD_SHIFT, Preferences, ShortcutBinding, ShortcutKey,
};
use talk_to_text::streaming::LocalAgreement;
use talk_to_text::transcribe::{self, TranscribeError, Transcriber};

use crate::hud::{self, HudController, HudMode};
use crate::tray::{TrayAction, TrayUi};

// ── Palette ────────────────────────────────────────────────────────────────────
const BG: Color32 = Color32::from_rgb(0xF6, 0xF2, 0xEB);
const CARD: Color32 = Color32::from_rgb(0xFF, 0xFE, 0xFB);
const CARD_BORDER: Color32 = Color32::from_rgb(0xE9, 0xE1, 0xD6);
const INK: Color32 = Color32::from_rgb(0x17, 0x2C, 0x2A);
const MUTED: Color32 = Color32::from_rgb(0x69, 0x7B, 0x76);
const FAINT: Color32 = Color32::from_rgb(0x98, 0xA5, 0xA0);
const TEAL: Color32 = Color32::from_rgb(0x10, 0x60, 0x59);
const TEAL_HOVER: Color32 = Color32::from_rgb(0x0D, 0x74, 0x6A);
const TEAL_DARK: Color32 = Color32::from_rgb(0x0C, 0x4D, 0x48);
const CORAL: Color32 = Color32::from_rgb(0xE6, 0x5D, 0x43);
const CORAL_HOVER: Color32 = Color32::from_rgb(0xD8, 0x50, 0x38);
const CORAL_DARK: Color32 = Color32::from_rgb(0xA9, 0x3D, 0x2B);
const SUCCESS: Color32 = Color32::from_rgb(0x18, 0x8C, 0x6B);
const BUSY_BUTTON: Color32 = Color32::from_rgb(0x64, 0x99, 0x92);
const WHITE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
const ERROR_BG: Color32 = Color32::from_rgb(0xFC, 0xEB, 0xE3);
const ERROR_BORDER: Color32 = Color32::from_rgb(0xF4, 0xC8, 0xBA);
const ERROR_INK: Color32 = Color32::from_rgb(0xA1, 0x3B, 0x29);
const WARN_BG: Color32 = Color32::from_rgb(0xFA, 0xEC, 0xD9);
const WARN_HOVER: Color32 = Color32::from_rgb(0xF5, 0xE1, 0xC5);
const WARN_BORDER: Color32 = Color32::from_rgb(0xEA, 0xC9, 0xA1);
const WARN_INK: Color32 = Color32::from_rgb(0x8B, 0x57, 0x1D);
const READY_BG: Color32 = Color32::from_rgb(0xE3, 0xF3, 0xEC);

const CONTENT_MAX_WIDTH: f32 = 552.0;
const CARD_HEIGHT: f32 = 376.0;
const RESULT_HEIGHT: f32 = 178.0;
/// How much speech must be buffered before the first partial decode in realtime mode.
const REALTIME_START_SECONDS: f32 = 0.55;
/// Don't re-decode until this much new audio has arrived (the decode itself takes ~0.6 s).
const REALTIME_MIN_NEW_AUDIO_SECONDS: f32 = 0.20;
/// Floor between partial requests so a much faster machine still cannot spin.
const REALTIME_MIN_INTERVAL: Duration = Duration::from_millis(180);
/// Realtime typing stays inside one 30-second Whisper window; the offline flow keeps 60 s.
const REALTIME_MAX_RECORD_SECONDS: f32 = 30.0;

// ── Fonts ──────────────────────────────────────────────────────────────────────
#[derive(Clone, Copy)]
enum Weight {
    Regular,
    Medium,
    SemiBold,
    Bold,
}

fn font(size: f32, weight: Weight) -> FontId {
    let family = match weight {
        Weight::Regular => FontFamily::Proportional,
        Weight::Medium => FontFamily::Name("ThaiMedium".into()),
        Weight::SemiBold => FontFamily::Name("ThaiSemiBold".into()),
        Weight::Bold => FontFamily::Name("ThaiBold".into()),
    };
    FontId::new(size, family)
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let faces: [(&str, &[u8]); 4] = [
        (
            "thai-regular",
            &include_bytes!("../assets/fonts/NotoSansThai-Regular.ttf")[..],
        ),
        (
            "thai-medium",
            &include_bytes!("../assets/fonts/NotoSansThai-Medium.ttf")[..],
        ),
        (
            "thai-semibold",
            &include_bytes!("../assets/fonts/NotoSansThai-SemiBold.ttf")[..],
        ),
        (
            "thai-bold",
            &include_bytes!("../assets/fonts/NotoSansThai-Bold.ttf")[..],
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

fn configure_style(ctx: &egui::Context) {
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

fn load_logo_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../assets/logo-bubbles.png");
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

fn activate_app() {
    if let Some(marker) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(marker);
        let _ = app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        app.activate();
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
}

fn rgba(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()))
}

// ── Engine worker ──────────────────────────────────────────────────────────────
enum EngineRequest {
    Transcribe(Vec<f32>),
    TranscribePartial { generation: u64, pcm: Vec<f32> },
}

#[derive(Debug)]
enum EngineEvent {
    Ready,
    LoadFailed(String),
    Transcript(String),
    Partial { generation: u64, text: String },
    PartialFailed { generation: u64 },
    Failed(String),
}

fn spawn_engine(ctx: &egui::Context) -> (Sender<EngineRequest>, Receiver<EngineEvent>) {
    let (request_tx, request_rx) = mpsc::channel::<EngineRequest>();
    let (event_tx, event_rx) = mpsc::channel::<EngineEvent>();
    let repaint = ctx.clone();
    let worker_tx = event_tx.clone();
    let spawned = std::thread::Builder::new()
        .name("lomasub-engine".to_owned())
        .spawn(move || {
            let Some(model_path) = transcribe::find_model() else {
                let error = TranscribeError::ModelNotFound {
                    searched: transcribe::model_candidates(),
                };
                let _ = worker_tx.send(EngineEvent::LoadFailed(error.to_string()));
                repaint.request_repaint();
                return;
            };
            let engine = match Transcriber::load(&model_path) {
                Ok(engine) => engine,
                Err(error) => {
                    let _ = worker_tx.send(EngineEvent::LoadFailed(error.to_string()));
                    repaint.request_repaint();
                    return;
                }
            };
            if worker_tx.send(EngineEvent::Ready).is_err() {
                return;
            }
            repaint.request_repaint();
            while let Ok(request) = request_rx.recv() {
                let event = match request {
                    EngineRequest::Transcribe(pcm) => match engine.transcribe(&pcm) {
                        Ok(text) => EngineEvent::Transcript(text),
                        Err(error) => EngineEvent::Failed(error.to_string()),
                    },
                    EngineRequest::TranscribePartial { generation, pcm } => {
                        match engine.transcribe(&pcm) {
                            Ok(text) => EngineEvent::Partial { generation, text },
                            Err(_) => EngineEvent::PartialFailed { generation },
                        }
                    }
                };
                if worker_tx.send(event).is_err() {
                    break;
                }
                repaint.request_repaint();
            }
        });
    if let Err(error) = spawned {
        let _ = event_tx.send(EngineEvent::LoadFailed(format!(
            "เริ่มตัวถอดเสียงไม่สำเร็จ: {error}"
        )));
    }
    (request_tx, event_rx)
}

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

struct ShortcutCapture {
    candidate: Option<CustomShortcut>,
    /// Keys accumulated for the chord being pressed, in press order (for live previews).
    chord: Vec<ChordKey>,
    /// Keys from the current chord that are still physically held (used to lock/finalise it).
    held: Vec<ChordKey>,
    locked: bool,
    overflow: bool,
    notice: Option<String>,
    started_at: Instant,
}

impl ShortcutCapture {
    fn preview(&self) -> Option<String> {
        if let Some(candidate) = self.candidate {
            Some(candidate.label())
        } else if !self.chord.is_empty() {
            Some(shortcut::chord_label(&self.chord))
        } else {
            None
        }
    }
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

    fn receive_engine_events(&mut self) {
        while let Ok(event) = self.engine_rx.try_recv() {
            match event {
                EngineEvent::Ready => {
                    self.loading_model = false;
                    self.engine_ready = true;
                }
                EngineEvent::LoadFailed(message) => {
                    self.loading_model = false;
                    self.engine_ready = false;
                    self.engine_error = Some(message);
                }
                EngineEvent::Partial { generation, text } => {
                    self.handle_partial(generation, text);
                }
                EngineEvent::PartialFailed { generation } => {
                    if let Some(session) = self.streaming.as_mut()
                        && session.generation == generation
                        && !session.finalizing
                    {
                        session.in_flight = false;
                        session.paused = true;
                    }
                }
                EngineEvent::Transcript(text) => {
                    self.transcribing = false;
                    if let Some(session) = self.streaming.take() {
                        self.pending_auto_insert = false;
                        self.finish_realtime_transcript(session, text);
                        continue;
                    }
                    let insert = std::mem::take(&mut self.pending_auto_insert);
                    if text.is_empty() {
                        self.result = None;
                        self.error = Some("ไม่ได้ยินเสียงพูด ลองกดปุ่มแล้วพูดใกล้อีกครั้ง".to_owned());
                    } else {
                        self.error = None;
                        self.result = Some(text.clone());
                        if insert {
                            match shortcut::paste_into_frontmost_app(&text) {
                                Ok(()) => self.copied_at = Some(Instant::now()),
                                Err(message) => {
                                    self.error =
                                        Some(format!("ถอดเสียงแล้ว แต่พิมพ์อัตโนมัติไม่สำเร็จ: {message}"));
                                }
                            }
                        }
                    }
                }
                EngineEvent::Failed(message) => {
                    self.transcribing = false;
                    if let Some(session) = self.streaming.take() {
                        self.pending_auto_insert = false;
                        if !session.typed.is_empty() {
                            self.result = Some(session.typed);
                        }
                        self.error = Some(message);
                        continue;
                    }
                    std::mem::take(&mut self.pending_auto_insert);
                    self.error = Some(message);
                }
            }
        }
    }

    fn handle_partial(&mut self, generation: u64, text: String) {
        let mut newly_committed = String::new();
        {
            let Some(session) = self.streaming.as_mut() else {
                return;
            };
            if session.generation != generation || session.finalizing {
                return;
            }
            session.in_flight = false;
            if session.paused {
                return;
            }
            if !text.is_empty() {
                newly_committed = session.agreement.observe(&text);
            }
        }
        if !text.is_empty() {
            self.result = Some(text);
        }
        if newly_committed.is_empty() {
            return;
        }
        match shortcut::insert_text(&newly_committed, &newly_committed) {
            Ok(()) => {
                if let Some(session) = self.streaming.as_mut() {
                    session.typed.push_str(&newly_committed);
                }
            }
            Err(_) => {
                // Stop typing this take but keep recording. At release the remaining suffix
                // (including the chunk that failed to paste) is attempted once with the final text.
                if let Some(session) = self.streaming.as_mut() {
                    session.paused = true;
                }
            }
        }
    }

    fn finish_realtime_transcript(&mut self, session: RealtimeSession, final_text: String) {
        let typed = session.typed;
        if final_text.is_empty() {
            if typed.is_empty() {
                self.result = None;
                self.error = Some("ไม่ได้ยินเสียงพูด ลองกดปุ่มแล้วพูดใกล้อีกครั้ง".to_owned());
            } else {
                let _ = shortcut::set_clipboard_text(&typed);
                self.result = Some(typed);
            }
            return;
        }
        if final_text.starts_with(&typed) {
            let tail = &final_text[typed.len()..];
            match shortcut::insert_text(tail, &final_text) {
                Ok(()) => {
                    self.result = Some(final_text);
                    self.error = None;
                    self.copied_at = Some(Instant::now());
                }
                Err(message) => {
                    self.result = Some(if typed.is_empty() { final_text } else { typed });
                    self.error = Some(format!("ถอดเสียงแล้ว แต่พิมพ์อัตโนมัติไม่สำเร็จ: {message}"));
                }
            }
        } else {
            // Already-typed text can never be retracted safely in an arbitrary target app.
            let _ = shortcut::set_clipboard_text(&final_text);
            self.result = Some(final_text);
            self.error = Some(
                "ข้อความเรียลไทม์บางส่วนต่างจากข้อความสุดท้าย ข้อความเต็มอยู่ในคลิปบอร์ดแล้ว กรุณาตรวจสอบ"
                    .to_owned(),
            );
        }
    }

    fn tick_recording(&mut self) {
        let limit = self.max_record_seconds();
        let Some(active) = &self.recording else {
            return;
        };
        if let Some(error) = active.recorder.stream_error() {
            self.recording = None;
            self.streaming = None;
            self.hotkey_owns_recording = false;
            self.pending_auto_insert = false;
            self.error = Some(error);
            return;
        }
        if active.started_at.elapsed().as_secs_f32() >= limit {
            self.stop_and_transcribe();
        }
    }

    fn max_record_seconds(&self) -> f32 {
        // Only hotkey dictation in realtime mode streams inside one 30 s Whisper window.
        // The window button remains the original single-shot flow with a 60 s limit.
        if self.streaming.is_some() {
            REALTIME_MAX_RECORD_SECONDS
        } else {
            audio::MAX_RECORD_SECONDS
        }
    }

    /// Sends the next partial decode while a realtime hotkey take is in progress. Only one
    /// partial is allowed in flight at a time so the model worker never builds a backlog.
    fn pump_realtime(&mut self) {
        let (generation, duration, snapshot) = {
            let Some(active) = &self.recording else {
                return;
            };
            let Some(session) = &self.streaming else {
                return;
            };
            if session.finalizing || session.in_flight || session.paused {
                return;
            }
            if let Some(last_request) = session.last_request_at
                && last_request.elapsed() < REALTIME_MIN_INTERVAL
            {
                return;
            }
            let duration = active.recorder.duration_secs();
            if duration < REALTIME_START_SECONDS
                || duration - session.last_decoded_duration < REALTIME_MIN_NEW_AUDIO_SECONDS
            {
                return;
            }
            (session.generation, duration, active.recorder.snapshot())
        };
        let captured = match snapshot {
            Ok(captured) => captured,
            Err(_) => {
                if let Some(session) = self.streaming.as_mut() {
                    session.paused = true;
                }
                return;
            }
        };
        let pcm = match audio::prepare_audio(&captured) {
            Ok(pcm) => pcm,
            Err(_) => {
                if let Some(session) = self.streaming.as_mut() {
                    session.paused = true;
                }
                return;
            }
        };
        if !audio::has_speech(&pcm) {
            if let Some(session) = self.streaming.as_mut() {
                session.last_decoded_duration = duration;
            }
            return;
        }
        let Some(session) = self.streaming.as_mut() else {
            return;
        };
        if session.finalizing || session.in_flight || session.paused {
            return;
        }
        session.in_flight = true;
        session.last_request_at = Some(Instant::now());
        session.last_decoded_duration = duration;
        if self
            .engine_tx
            .send(EngineRequest::TranscribePartial { generation, pcm })
            .is_err()
        {
            session.in_flight = false;
            session.paused = true;
        }
    }

    fn visual_state(&self) -> VisualState {
        if self.loading_model {
            VisualState::Loading
        } else if self.engine_error.is_some() {
            VisualState::EngineError
        } else if self.recording.is_some() {
            VisualState::Recording
        } else if self.transcribing {
            VisualState::Transcribing
        } else {
            VisualState::Idle
        }
    }

    fn toggle_recording(&mut self, ctx: &egui::Context) {
        if !self.engine_ready || self.transcribing || self.capturing_shortcut.is_some() {
            return;
        }
        if self.recording.is_some() {
            self.stop_and_transcribe();
        } else {
            self.hotkey_owns_recording = false;
            self.start_recording(false);
        }
        ctx.request_repaint();
    }

    fn start_recording(&mut self, auto_insert: bool) -> bool {
        match Recorder::start() {
            Ok(recorder) => {
                let streaming = if auto_insert && self.realtime_typing {
                    let generation = self.next_stream_generation;
                    self.next_stream_generation =
                        self.next_stream_generation.wrapping_add(1).max(1);
                    Some(RealtimeSession::new(generation))
                } else {
                    None
                };
                self.streaming = streaming;
                self.recording = Some(ActiveRecording {
                    recorder,
                    started_at: Instant::now(),
                });
                self.result = None;
                self.error = None;
                self.copied_at = None;
                self.pending_auto_insert = auto_insert;
                true
            }
            Err(message) => {
                self.error = Some(message);
                self.pending_auto_insert = false;
                self.streaming = None;
                false
            }
        }
    }

    fn fail_capture(&mut self, message: String) {
        self.error = Some(message);
        self.streaming = None;
        if std::mem::take(&mut self.pending_auto_insert) {
            self.hotkey_owns_recording = false;
        }
    }

    fn stop_and_transcribe(&mut self) {
        let Some(active) = self.recording.take() else {
            return;
        };
        let captured = match active.recorder.stop() {
            Ok(captured) => captured,
            Err(message) => {
                self.fail_capture(message);
                return;
            }
        };
        if captured.duration_secs() < 0.3 {
            self.fail_capture("เสียงสั้นเกินไป กรุณากดปุ่มแล้วพูดอีกครั้ง".to_owned());
            return;
        }
        let pcm = match audio::prepare_audio(&captured) {
            Ok(pcm) => pcm,
            Err(message) => {
                self.fail_capture(message);
                return;
            }
        };
        if !audio::has_speech(&pcm) {
            self.fail_capture("ไม่ได้ยินเสียงพูด ลองกดปุ่มแล้วพูดใกล้อีกครั้ง".to_owned());
            return;
        }
        if let Some(session) = self.streaming.as_mut() {
            session.finalizing = true;
        }
        self.transcribing = true;
        self.error = None;
        if self.engine_tx.send(EngineRequest::Transcribe(pcm)).is_err() {
            self.transcribing = false;
            self.fail_capture("ตัวถอดเสียงหยุดทำงาน กรุณาเปิดแอปอีกครั้ง".to_owned());
        }
    }

    fn current_preferences(&self) -> Preferences {
        Preferences {
            shortcut: self.shortcut,
            custom_shortcut: self.custom_shortcut,
            realtime_typing: self.realtime_typing,
        }
    }

    fn persist_preferences(&mut self) {
        match shortcut::save_preferences(self.current_preferences()) {
            Ok(()) => {
                if self
                    .error
                    .as_deref()
                    .is_some_and(|message| message.starts_with("บันทึกการตั้งค่าปุ่มลัด"))
                {
                    self.error = None;
                }
            }
            Err(message) => self.error = Some(message),
        }
    }

    fn start_hotkey_listener(&mut self, ctx: &egui::Context) {
        if let Some(listener) = &self.hotkey_listener {
            // If this was called while capturing a custom key, keep the global trigger paused.
            listener.set_binding(if self.capturing_shortcut.is_some() {
                None
            } else {
                Some(self.shortcut)
            });
            listener.set_capture_mode(self.capturing_shortcut.is_some());
            return;
        }
        if !self.accessibility_trusted {
            self.hotkey_status = HotkeyStatus::NeedsPermission;
            return;
        }
        let wake_ctx = ctx.clone();
        self.hotkey_listener = Some(Listener::spawn(self.shortcut, move || {
            wake_ctx.request_repaint();
        }));
        if self.capturing_shortcut.is_some()
            && let Some(listener) = &self.hotkey_listener
        {
            listener.set_binding(None);
            listener.set_capture_mode(true);
        }
        self.hotkey_status = HotkeyStatus::Starting;
    }

    fn retry_hotkey_listener(&mut self, ctx: &egui::Context) {
        self.hotkey_listener = None;
        self.accessibility_trusted = shortcut::is_accessibility_trusted();
        self.hotkey_checked_at = Instant::now();
        self.hotkey_status = HotkeyStatus::NeedsPermission;
        if self.accessibility_trusted {
            self.start_hotkey_listener(ctx);
        }
        ctx.request_repaint();
    }

    fn on_hotkey_lost(&mut self) {
        if self.capturing_shortcut.is_some() {
            self.capturing_shortcut = None;
        }
        if !std::mem::take(&mut self.hotkey_owns_recording) {
            return;
        }
        self.pending_auto_insert = false;
        self.streaming = None;
        if self.recording.take().is_some() {
            self.error = Some("ปุ่มลัดหยุดทำงานเพราะสิทธิ์ Accessibility ถูกยกเลิก".to_owned());
        }
    }

    fn poll_shortcut(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if now.duration_since(self.hotkey_checked_at) >= Duration::from_millis(700) {
            self.hotkey_checked_at = now;
            let trusted = shortcut::is_accessibility_trusted();
            let was_trusted = self.accessibility_trusted;
            self.accessibility_trusted = trusted;
            if trusted {
                if !was_trusted {
                    // The user may have just returned from System Settings; start once.
                    self.hotkey_status = HotkeyStatus::NeedsPermission;
                }
                if self.hotkey_listener.is_none()
                    && matches!(self.hotkey_status, HotkeyStatus::NeedsPermission)
                {
                    self.start_hotkey_listener(ctx);
                }
            } else if self.hotkey_listener.take().is_some()
                || !matches!(self.hotkey_status, HotkeyStatus::NeedsPermission)
            {
                self.hotkey_listener = None;
                self.hotkey_status = HotkeyStatus::NeedsPermission;
                self.on_hotkey_lost();
            }
        }

        let mut events = Vec::new();
        if let Some(listener) = &self.hotkey_listener {
            while let Ok(event) = listener.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            match event {
                ListenerEvent::Ready => {
                    if self.hotkey_listener.is_some() {
                        self.hotkey_status = HotkeyStatus::Active;
                    }
                }
                ListenerEvent::Failed(message) => {
                    self.hotkey_status = HotkeyStatus::Failed(message);
                    self.hotkey_listener = None;
                }
                ListenerEvent::Pressed => self.on_hotkey_pressed(),
                ListenerEvent::Released => self.on_hotkey_released(),
                ListenerEvent::Fn { pressed } => {
                    if let Some(capture) = self.capturing_shortcut.as_mut() {
                        let _ = capture_shortcut_event(
                            capture,
                            Key::Fn,
                            pressed,
                            &egui::Modifiers::NONE,
                        );
                    }
                }
            }
        }
    }

    fn on_hotkey_pressed(&mut self) {
        // Ignore another press during the tail of a take or while decoding: stealing focus
        // during transcription would make auto-paste land in the wrong app.
        if self.transcribing || self.recording.is_some() || self.capturing_shortcut.is_some() {
            return;
        }
        if !self.engine_ready || self.engine_error.is_some() {
            return;
        }
        self.hotkey_owns_recording = self.start_recording(true);
    }

    fn on_hotkey_released(&mut self) {
        let owned = std::mem::take(&mut self.hotkey_owns_recording);
        if owned && self.recording.is_some() {
            self.stop_and_transcribe();
        }
    }

    fn change_shortcut(&mut self, binding: ShortcutBinding, ctx: &egui::Context) {
        if self.recording.is_some() || self.transcribing || self.capturing_shortcut.is_some() {
            return;
        }
        if self.shortcut == binding {
            if matches!(self.hotkey_status, HotkeyStatus::Failed(_)) {
                self.retry_hotkey_listener(ctx);
            }
            return;
        }
        self.shortcut = binding;
        if let Some(listener) = &self.hotkey_listener {
            listener.set_binding(Some(binding));
        }
        self.persist_preferences();
        if matches!(self.hotkey_status, HotkeyStatus::Failed(_)) {
            self.retry_hotkey_listener(ctx);
        }
        self.refresh_tray();
        ctx.request_repaint();
    }

    fn set_realtime_typing(&mut self, enabled: bool, ctx: &egui::Context) {
        if self.recording.is_some()
            || self.transcribing
            || self.capturing_shortcut.is_some()
            || self.realtime_typing == enabled
        {
            return;
        }
        self.realtime_typing = enabled;
        self.persist_preferences();
        self.refresh_tray();
        ctx.request_repaint();
    }

    fn begin_custom_capture(&mut self, ctx: &egui::Context) {
        if self.recording.is_some() || self.transcribing {
            return;
        }
        if self.capturing_shortcut.is_some() {
            self.show_window(ctx);
            return;
        }
        // Pre-fill the last captured key so Enter alone can reuse it; pressing a new key replaces it.
        self.capturing_shortcut = Some(ShortcutCapture {
            candidate: self.custom_shortcut,
            chord: Vec::new(),
            held: Vec::new(),
            locked: false,
            overflow: false,
            notice: None,
            started_at: Instant::now(),
        });
        // Pause the global trigger so keys typed into the capture UI don't start/finish a take.
        if let Some(listener) = &self.hotkey_listener {
            listener.set_binding(None);
            listener.set_capture_mode(true);
        }
        self.show_window(ctx);
        self.refresh_tray();
        ctx.request_repaint_after(Duration::from_millis(40));
    }

    fn cancel_custom_capture(&mut self, ctx: &egui::Context) {
        if self.capturing_shortcut.take().is_none() {
            return;
        }
        if let Some(listener) = &self.hotkey_listener {
            listener.set_capture_mode(false);
            listener.set_binding(Some(self.shortcut));
        }
        self.refresh_tray();
        ctx.request_repaint();
    }

    fn confirm_custom_capture(&mut self, ctx: &egui::Context) {
        let Some(capture) = &mut self.capturing_shortcut else {
            return;
        };
        let Some(candidate) = capture.candidate else {
            if capture.notice.is_none() {
                capture.notice = Some("ยังไม่ได้กดปุ่มลัด กรุณากดปุ่มที่ต้องการก่อน แล้วกด Enter".to_owned());
            }
            return;
        };
        if candidate.is_reserved_paste() {
            capture.notice =
                Some("ปุ่ม Command + V สงวนไว้สำหรับการวางข้อความอัตโนมัติ กรุณาเลือกปุ่มอื่น".to_owned());
            return;
        }
        if candidate.is_bare_modifier() || candidate.is_printable_without_modifier() {
            capture.notice =
                Some("กดปุ่มตัวอักษร ตัวเลข หรือ modifier เดี่ยวไม่ได้ กรุณากดพร้อมกัน 2–3 ปุ่ม".to_owned());
            return;
        }
        self.custom_shortcut = Some(candidate);
        self.capturing_shortcut = None;
        self.shortcut = ShortcutBinding::Custom(candidate);
        if let Some(listener) = &self.hotkey_listener {
            listener.set_capture_mode(false);
            listener.set_binding(Some(self.shortcut));
        }
        self.persist_preferences();
        if matches!(self.hotkey_status, HotkeyStatus::Failed(_)) {
            self.retry_hotkey_listener(ctx);
        }
        self.refresh_tray();
        ctx.request_repaint();
    }

    fn handle_shortcut_capture_events(&mut self, ctx: &egui::Context) {
        if self.capturing_shortcut.is_none() {
            return;
        }
        let events = ctx.input(|input| input.events.clone());
        for event in events {
            let egui::Event::Key {
                key,
                physical_key,
                pressed,
                repeat,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            if repeat {
                continue;
            }
            let pressed_key = physical_key.unwrap_or(key);
            let outcome = match self.capturing_shortcut.as_mut() {
                Some(capture) => capture_shortcut_event(capture, pressed_key, pressed, &modifiers),
                None => break,
            };
            match outcome {
                CaptureKeyOutcome::Cancel => {
                    self.cancel_custom_capture(ctx);
                    break;
                }
                CaptureKeyOutcome::Confirm => self.confirm_custom_capture(ctx),
                CaptureKeyOutcome::Updated => {}
            }
        }
        // Capture owns every key this frame; UI widgets must not react to Space/Enter/etc.
        ctx.input_mut(|input| {
            input
                .events
                .retain(|event| !matches!(event, egui::Event::Key { .. }));
        });
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.window_visible = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        activate_app();
        ctx.request_repaint();
    }

    fn hide_window(&mut self, ctx: &egui::Context) {
        self.window_visible = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    fn poll_tray(&mut self, ctx: &egui::Context) {
        let mut actions = Vec::new();
        if let Some(tray) = &self.tray {
            while let Ok(action) = tray.try_recv() {
                actions.push(action);
            }
        }
        if !actions.is_empty()
            && let Some(tray) = &mut self.tray
        {
            tray.invalidate_checks();
        }
        for action in actions {
            match action {
                TrayAction::ShowWindow => self.show_window(ctx),
                TrayAction::SelectShortcut(key) => {
                    self.change_shortcut(ShortcutBinding::Preset(key), ctx);
                }
                TrayAction::SelectCustom => {
                    if self.recording.is_some() || self.transcribing {
                        continue;
                    }
                    if let Some(custom) = self.custom_shortcut {
                        self.change_shortcut(ShortcutBinding::Custom(custom), ctx);
                    } else {
                        self.begin_custom_capture(ctx);
                    }
                }
                TrayAction::ToggleRealtime => {
                    let enabled = !self.realtime_typing;
                    self.set_realtime_typing(enabled, ctx);
                }
                TrayAction::PermissionSettings => {
                    if let Err(message) = shortcut::open_accessibility_settings() {
                        self.error = Some(message);
                        self.show_window(ctx);
                    }
                }
                TrayAction::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }

    fn tray_status(&self) -> String {
        if self.loading_model {
            "กำลังโหลดโมเดล...".to_owned()
        } else if self.engine_error.is_some() {
            "ยังเริ่มใช้งานไม่ได้".to_owned()
        } else if self.capturing_shortcut.is_some() {
            "กำลังตั้งค่าปุ่มลัด...".to_owned()
        } else if self.recording.is_some() {
            if self.hotkey_owns_recording {
                if self.realtime_typing {
                    "กำลังฟัง... พิมพ์ข้อความระหว่างพูด".to_owned()
                } else {
                    "กำลังฟัง... ปล่อยปุ่มเพื่อถอดเสียง".to_owned()
                }
            } else {
                "กำลังบันทึกเสียง...".to_owned()
            }
        } else if self.transcribing {
            "กำลังถอดเสียงในเครื่อง...".to_owned()
        } else if !self.window_visible
            && let Some(error) = &self.error
        {
            // Shortcut errors never pop the main window; surface a short hint in the tray menu
            // and tooltip instead, with full details waiting when the user opens the window.
            let mut short: String = error.chars().take(80).collect();
            if error.chars().count() > 80 {
                short.push('…');
            }
            format!("แจ้งเตือนล่าสุด: {short}")
        } else {
            match &self.hotkey_status {
                HotkeyStatus::Active => {
                    format!("พร้อมใช้งาน • กดค้าง {} แล้วพูด", self.shortcut.label())
                }
                HotkeyStatus::Starting => "กำลังเริ่มปุ่มลัด...".to_owned(),
                HotkeyStatus::NeedsPermission => "ต้องอนุญาตสิทธิ์ Accessibility".to_owned(),
                HotkeyStatus::Failed(_) => "ปุ่มลัดไม่พร้อมใช้งาน".to_owned(),
            }
        }
    }

    fn refresh_tray(&mut self) {
        let status = self.tray_status();
        let preferences = self.current_preferences();
        if let Some(tray) = &mut self.tray {
            tray.refresh(&status, preferences, self.accessibility_trusted);
        }
    }

    /// Drives the floating top-centre HUD. It only appears for shortcut dictation: while the
    /// shortcut is held and while the final suffix is being decoded/inserted after release.
    fn update_hud(&mut self) {
        let mode = hud_mode(
            self.recording.is_some(),
            self.transcribing,
            self.pending_auto_insert,
            self.realtime_typing,
        );
        let levels = if matches!(mode, Some(HudMode::Listening | HudMode::LiveTyping)) {
            self.recording
                .as_ref()
                .map(|active| active.recorder.levels(hud::BAR_COUNT))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if let Some(hud) = &mut self.hud {
            hud.render(mode, &levels);
        }
    }

    fn draw_recorder_card(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, CARD_HEIGHT), Sense::hover());
        let painter = ui.painter_at(rect);
        paint_card(&painter, rect, 28.0);

        let state = self.visual_state();
        let enabled = matches!(state, VisualState::Idle | VisualState::Recording)
            && self.capturing_shortcut.is_none();
        let center = pos2(rect.center().x, rect.top() + 152.0);
        let hit_rect = Rect::from_center_size(center, vec2(132.0, 132.0));
        let response = ui.interact(hit_rect, Id::unique("talk_button"), Sense::click());
        let clicked = enabled && response.clicked();
        let hovered = enabled && response.hovered();
        let pressed = enabled && response.is_pointer_button_down_on();
        let response = if enabled {
            response.on_hover_cursor(CursorIcon::PointingHand)
        } else {
            response
        };
        let aria_label = match state {
            VisualState::Loading => "กำลังโหลดโมเดล",
            VisualState::Idle => "เริ่มบันทึกเสียง",
            VisualState::Recording => "หยุดบันทึกและถอดเสียง",
            VisualState::Transcribing => "กำลังถอดเสียง",
            VisualState::EngineError => "ยังไม่พร้อมใช้งาน",
        };
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, aria_label));

        let time = ctx.input(|input| input.time) as f32;

        // Status row.
        let left = rect.left() + 26.0;
        let right = rect.right() - 26.0;
        let row_y = rect.top() + 36.0;
        let (status_text, status_color) = match state {
            VisualState::Loading => ("กำลังโหลดโมเดล", Color32::from_rgb(0xA2, 0x70, 0x1F)),
            VisualState::Idle => ("พร้อมฟัง", TEAL),
            VisualState::Recording => ("กำลังบันทึกเสียง", CORAL),
            VisualState::Transcribing => ("กำลังถอดเสียง", TEAL),
            VisualState::EngineError => ("ยังไม่พร้อมใช้งาน", CORAL_DARK),
        };
        let dot = pos2(left + 5.0, row_y);
        painter.circle_filled(dot, 4.0, status_color);
        if state == VisualState::Recording {
            let phase = (time * 1.35).fract();
            painter.circle_stroke(
                dot,
                4.5 + phase * 5.5,
                Stroke::new(1.4, rgba(status_color, ((1.0 - phase) * 150.0) as u8)),
            );
        }
        painter.text(
            pos2(left + 18.0, row_y),
            Align2::LEFT_CENTER,
            status_text,
            font(13.0, Weight::Medium),
            status_color,
        );
        let max_seconds = self.max_record_seconds();
        let (right_text, right_color, right_weight) = match state {
            VisualState::Recording => {
                let elapsed = self
                    .recording
                    .as_ref()
                    .map(|active| active.started_at.elapsed().as_secs_f32().min(max_seconds))
                    .unwrap_or(0.0);
                (format_duration(elapsed), CORAL_DARK, Weight::SemiBold)
            }
            VisualState::Loading | VisualState::Transcribing => {
                ("โปรดรอสักครู่".to_owned(), MUTED, Weight::Regular)
            }
            _ => (
                format!("สูงสุด {:.0} วินาที", max_seconds),
                FAINT,
                Weight::Regular,
            ),
        };
        painter.text(
            pos2(right, row_y),
            Align2::RIGHT_CENTER,
            right_text,
            font(13.0, right_weight),
            right_color,
        );

        // Button and its soft pulse.
        let hover_t = if enabled {
            ctx.animate_value_with_time(
                Id::unique("talk_hover"),
                if hovered { 1.0 } else { 0.0 },
                0.14,
            )
        } else {
            0.0
        };
        let radius = 62.0 * (1.0 + 0.026 * hover_t - if pressed { 0.035 } else { 0.0 });
        let (base, hover_color) = match state {
            VisualState::Recording => (CORAL, CORAL_HOVER),
            VisualState::Idle => (TEAL, TEAL_HOVER),
            VisualState::Loading | VisualState::Transcribing => (BUSY_BUTTON, BUSY_BUTTON),
            VisualState::EngineError => (
                Color32::from_rgb(0xB6, 0xBD, 0xB8),
                Color32::from_rgb(0xB6, 0xBD, 0xB8),
            ),
        };
        let fill = mix(base, hover_color, hover_t);
        let shadow_color = if state == VisualState::Recording {
            Color32::from_rgb(0xB8, 0x44, 0x2F)
        } else {
            Color32::from_rgb(0x16, 0x51, 0x4C)
        };

        if state == VisualState::Recording {
            for ring in 0..3 {
                let phase = (time * 0.72 + ring as f32 / 3.0).fract();
                let ring_radius = radius + 6.0 + phase * 25.0;
                let alpha = ((1.0 - phase).powi(2) * 82.0) as u8;
                painter.circle_stroke(center, ring_radius, Stroke::new(2.0, rgba(CORAL, alpha)));
            }
        } else if matches!(state, VisualState::Loading | VisualState::Transcribing) {
            let breath = 0.5 + 0.5 * (time * 2.6).sin();
            painter.circle_stroke(
                center,
                radius + 7.0 + breath * 3.0,
                Stroke::new(1.6, rgba(TEAL, (28.0 + breath * 38.0) as u8)),
            );
        }
        if enabled {
            let shadow_alpha = (18.0 + 8.0 * hover_t) as u8;
            painter.circle_filled(
                center + vec2(0.0, 9.0),
                radius + 4.0,
                rgba(shadow_color, shadow_alpha),
            );
            painter.circle_filled(center + vec2(0.0, 7.0), radius, rgba(shadow_color, 48));
        }
        painter.circle_filled(center, radius, fill);
        // A barely-there sheen makes the flat circle feel tactile.
        painter.circle_filled(
            center - vec2(0.0, radius * 0.24),
            radius * 0.65,
            rgba(WHITE, if enabled { 12 } else { 7 }),
        );
        if enabled && hover_t > 0.01 {
            painter.circle_stroke(
                center,
                radius + 5.0,
                Stroke::new(1.2, rgba(fill, (36.0 * hover_t) as u8)),
            );
        }
        match state {
            VisualState::Recording => paint_stop_icon(&painter, center, WHITE),
            VisualState::Loading | VisualState::Transcribing => {
                paint_spinner(&painter, center, rgba(WHITE, 240), time)
            }
            VisualState::Idle => paint_mic_icon(&painter, center, WHITE),
            VisualState::EngineError => paint_mic_icon(&painter, center, rgba(WHITE, 160)),
        }

        // Waveform band.
        let bars = 44usize;
        let spacing = 6.3_f32;
        let bar_width = 3.2_f32;
        let max_height = 32.0_f32;
        let waveform_center_y = rect.top() + 267.0;
        let baseline = waveform_center_y + (max_height + 4.0) / 2.0;
        let start_x = center.x - spacing * (bars as f32 - 1.0) / 2.0;
        let (levels, idle_color, busy_color) = match state {
            VisualState::Recording => {
                let levels = self
                    .recording
                    .as_ref()
                    .map(|active| active.recorder.levels(bars))
                    .unwrap_or_else(|| vec![0.0; bars]);
                (levels, CORAL, CORAL)
            }
            VisualState::Idle => (
                (0..bars).map(|i| idle_wave(i, bars)).collect::<Vec<f32>>(),
                Color32::from_rgb(0xBD, 0xD8, 0xCF),
                TEAL,
            ),
            VisualState::Transcribing | VisualState::Loading => (
                (0..bars)
                    .map(|i| busy_wave(i, bars, time))
                    .collect::<Vec<f32>>(),
                Color32::from_rgb(0x72, 0xB8, 0xAB),
                TEAL,
            ),
            VisualState::EngineError => {
                (vec![0.0; bars], Color32::from_rgb(0xD2, 0xCD, 0xC5), MUTED)
            }
        };
        for (index, level) in levels.into_iter().enumerate() {
            let height = 4.0 + level.clamp(0.0, 1.0) * max_height;
            let x = start_x + index as f32 * spacing;
            let color = match state {
                VisualState::Recording => {
                    let t = index as f32 / (bars - 1) as f32;
                    mix(idle_color, Color32::from_rgb(0xF4, 0x95, 0x7D), t * 0.55)
                }
                VisualState::Idle => idle_color,
                VisualState::Transcribing | VisualState::Loading => {
                    let t = index as f32 / (bars - 1) as f32;
                    mix(idle_color, busy_color, 0.18 + 0.28 * t)
                }
                VisualState::EngineError => idle_color,
            };
            painter.rect_filled(
                Rect::from_center_size(pos2(x, baseline - height / 2.0), vec2(bar_width, height)),
                bar_width / 2.0,
                color,
            );
        }

        // Headline and instruction.
        let recording_hint = if self.hotkey_owns_recording {
            if self.realtime_typing {
                "กำลังพิมพ์ข้อความระหว่างพูด ปล่อยปุ่มเมื่อพูดเสร็จ"
            } else {
                "พูดภาษาไทยตามธรรมชาติ แล้วปล่อยปุ่มลัดเมื่อพูดเสร็จ"
            }
        } else {
            "พูดภาษาไทยตามธรรมชาติ แล้วกดปุ่มอีกครั้งเมื่อพูดเสร็จ"
        };
        let (headline, subline, headline_color) = match state {
            VisualState::Idle => ("กดปุ่มเพื่อเริ่มพูด", "กดอีกครั้งเพื่อหยุดและถอดเสียงเป็นข้อความ", INK),
            VisualState::Recording => ("กำลังฟังอยู่...", recording_hint, CORAL_DARK),
            VisualState::Transcribing => {
                ("กำลังถอดเสียงในเครื่อง...", "ใช้เวลาสั้น ๆ โปรดรอสักครู่", TEAL_DARK)
            }
            VisualState::Loading => (
                "กำลังเตรียมโมเดลในเครื่อง...",
                "Lomasub-open ขนาด 4-bit ทำงานบน CPU",
                INK,
            ),
            VisualState::EngineError => (
                "ยังเริ่มใช้งานไม่ได้",
                "ดูรายละเอียดด้านล่างแล้วลองเปิดแอปอีกครั้ง",
                CORAL_DARK,
            ),
        };
        painter.text(
            pos2(center.x, rect.top() + 311.0),
            Align2::CENTER_CENTER,
            headline,
            font(16.0, Weight::SemiBold),
            headline_color,
        );
        painter.text(
            pos2(center.x, rect.top() + 337.0),
            Align2::CENTER_CENTER,
            subline,
            font(12.5, Weight::Regular),
            MUTED,
        );

        if matches!(
            state,
            VisualState::Loading | VisualState::Recording | VisualState::Transcribing
        ) || (!enabled && hover_t > 0.0 && hover_t < 0.99)
        {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        if clicked {
            self.toggle_recording(ctx);
        }
    }

    fn draw_error_banner(&self, ui: &mut Ui) {
        let Some(message) = self.error.as_deref() else {
            return;
        };
        let frame = Frame::new()
            .fill(ERROR_BG)
            .stroke(Stroke::new(1.0, ERROR_BORDER))
            .corner_radius(16.0)
            .inner_margin(Margin::symmetric(14, 11));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                let painter = ui.painter();
                painter.circle_filled(icon_rect.center(), 10.0, ERROR_INK);
                painter.text(
                    icon_rect.center(),
                    Align2::CENTER_CENTER,
                    "!",
                    font(13.0, Weight::Bold),
                    WHITE,
                );
                ui.add_space(4.0);
                ui.add(
                    Label::new(
                        RichText::new(message)
                            .font(font(13.0, Weight::Medium))
                            .color(ERROR_INK),
                    )
                    .wrap(),
                );
            });
        });
    }

    fn draw_shortcut_card(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let mut chosen_preset: Option<ShortcutKey> = None;
        let mut choose_custom = false;
        let mut toggle_realtime: Option<bool> = None;
        let mut request_permission = false;
        let mut retry = false;
        let status = self.hotkey_status.clone();
        let shortcut = self.shortcut;
        let custom_shortcut = self.custom_shortcut;
        let realtime = self.realtime_typing;
        let capturing = self
            .capturing_shortcut
            .as_ref()
            .map(|capture| (capture.preview(), capture.notice.clone()));
        let can_change = self.recording.is_none() && !self.transcribing && capturing.is_none();
        let custom_label = match custom_shortcut {
            Some(custom) => format!("กำหนดเอง: {}", custom.label()),
            None => "กำหนดเอง".to_owned(),
        };

        Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0, CARD_BORDER))
            .corner_radius(22.0)
            .inner_margin(Margin::symmetric(20, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("ปุ่มลัดพูดเร็ว")
                            .font(font(14.5, Weight::SemiBold))
                            .color(INK),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if capturing.is_some() {
                            ui.label(
                                RichText::new("กำลังตั้งค่า...")
                                    .font(font(12.0, Weight::Medium))
                                    .color(TEAL_DARK),
                            );
                        } else {
                            match &status {
                                HotkeyStatus::Active => draw_ready_badge(ui, "พร้อมใช้"),
                                HotkeyStatus::Starting => {
                                    ui.label(
                                        RichText::new("กำลังเริ่ม...")
                                            .font(font(12.0, Weight::Regular))
                                            .color(MUTED),
                                    );
                                }
                                HotkeyStatus::NeedsPermission => {
                                    if pill_button(
                                        ui,
                                        "อนุญาตสิทธิ์",
                                        106.0,
                                        PillKind::Warning,
                                    )
                                    .on_hover_text(
                                        "เปิด System Settings → Privacy & Security → Accessibility",
                                    )
                                    .clicked()
                                    {
                                        request_permission = true;
                                    }
                                }
                                HotkeyStatus::Failed(_) => {
                                    if pill_button(ui, "ลองใหม่", 76.0, PillKind::Warning)
                                        .clicked()
                                    {
                                        retry = true;
                                    }
                                }
                            }
                        }
                    });
                });
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for key in ShortcutKey::ALL {
                        let selected =
                            capturing.is_none() && shortcut == ShortcutBinding::Preset(key);
                        let response = shortcut_chip(ui, key.label(), selected, can_change);
                        if response.clicked() && can_change {
                            chosen_preset = Some(key);
                        }
                    }
                    let custom_selected =
                        capturing.is_some() || matches!(shortcut, ShortcutBinding::Custom(_));
                    let response =
                        shortcut_chip(ui, &custom_label, custom_selected, can_change);
                    if response.clicked() && can_change {
                        choose_custom = true;
                    }
                });

                if let Some((candidate, notice)) = &capturing {
                    ui.add_space(9.0);
                    Frame::new()
                        .fill(Color32::from_rgb(0xEF, 0xF7, 0xF3))
                        .stroke(Stroke::new(1.0, rgba(TEAL, 46)))
                        .corner_radius(14.0)
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                RichText::new("กำลังตั้งปุ่มลัดกำหนดเอง")
                                    .font(font(12.0, Weight::Medium))
                                    .color(TEAL_DARK),
                            );
                            let value = candidate
                                .clone()
                                .unwrap_or_else(|| "กดปุ่มลัดที่ต้องการ...".to_owned());
                            ui.label(
                                RichText::new(value)
                                    .font(font(16.0, Weight::SemiBold))
                                    .color(INK),
                            );
                            let (line, color) = if let Some(notice) = notice {
                                (notice.clone(), CORAL_DARK)
                            } else {
                                (
                                    "กดพร้อมกันสูงสุด 3 ปุ่ม เช่น Command + Shift + T หรือ Fn + Space · Enter ตกลง · Esc ยกเลิก"
                                        .to_owned(),
                                    MUTED,
                                )
                            };
                            ui.add(
                                Label::new(
                                    RichText::new(line)
                                        .font(font(11.5, Weight::Regular))
                                        .color(color),
                                )
                                .wrap(),
                            );
                        });
                } else {
                    ui.add_space(9.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            let label_color = if can_change { INK } else { rgba(INK, 150) };
                            let sub_color = if can_change { MUTED } else { rgba(MUTED, 140) };
                            ui.label(
                                RichText::new("พิมพ์ระหว่างพูด (เรียลไทม์)")
                                    .font(font(13.0, Weight::Medium))
                                    .color(label_color),
                            );
                            ui.label(
                                RichText::new("เปิด: พิมพ์ระหว่างพูด / ปิด: พิมพ์ครั้งเดียวเมื่อปล่อยปุ่ม")
                                    .font(font(11.5, Weight::Regular))
                                    .color(sub_color),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if toggle_switch(ui, realtime, can_change).clicked() && can_change {
                                toggle_realtime = Some(!realtime);
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let (hint, hint_color) = match &status {
                        HotkeyStatus::Active => {
                            let mode_hint = if realtime {
                                "กดปุ่มค้างไว้แล้วพูด ข้อความจะขึ้นระหว่างพูดและเติมส่วนที่เหลือเมื่อปล่อยปุ่ม (สูงสุด 30 วินาที)"
                            } else {
                                "สลับไปยังแอปที่ต้องการพิมพ์ กดปุ่มค้างไว้แล้วพูด ปล่อยเพื่อถอดและพิมพ์ข้อความอัตโนมัติ"
                            };
                            let text = match shortcut {
                                ShortcutBinding::Custom(custom) => {
                                    format!("ปุ่มกำหนดเอง: {}  {mode_hint}", custom.label())
                                }
                                ShortcutBinding::Preset(_) => mode_hint.to_owned(),
                            };
                            (text, MUTED)
                        }
                        HotkeyStatus::Starting => {
                            ("กำลังเปิดใช้งานปุ่มลัดในเครื่อง...".to_owned(), MUTED)
                        }
                        HotkeyStatus::NeedsPermission => (
                            "ต้องอนุญาต Accessibility ก่อนใช้ปุ่มลัดและการพิมพ์อัตโนมัติ เมื่ออนุญาตแล้วให้สลับไปยังแอปปลายทางก่อนพูด".to_owned(),
                            WARN_INK,
                        ),
                        HotkeyStatus::Failed(message) => (
                            format!("{message} ตรวจสอบสิทธิ์แล้วกดลองใหม่"),
                            CORAL_DARK,
                        ),
                    };
                    ui.add(
                        Label::new(
                            RichText::new(hint)
                                .font(font(12.0, Weight::Regular))
                                .color(hint_color),
                        )
                        .wrap(),
                    );
                }
            });

        if request_permission && let Err(message) = shortcut::open_accessibility_settings() {
            self.error = Some(message);
            self.show_window(ctx);
        }
        if retry {
            self.retry_hotkey_listener(ctx);
        }
        if let Some(key) = chosen_preset {
            self.change_shortcut(ShortcutBinding::Preset(key), ctx);
        }
        if choose_custom {
            self.begin_custom_capture(ctx);
        }
        if let Some(enabled) = toggle_realtime {
            self.set_realtime_typing(enabled, ctx);
        }
    }

    fn draw_result_card(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, RESULT_HEIGHT), Sense::hover());
        paint_soft_card(ui.painter(), rect, 24.0);

        let inner = Rect::from_min_max(
            pos2(rect.left() + 24.0, rect.top() + 18.0),
            pos2(rect.right() - 24.0, rect.bottom() - 16.0),
        );
        let result = self.result.clone();
        let copied = self
            .copied_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(2));
        let mut copy_requested: Option<String> = None;
        let mut clear_requested = false;

        ui.scope_builder(
            UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.set_width(inner.width());
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                ui.horizontal(|ui| {
                    let (mark_rect, _) = ui.allocate_exact_size(vec2(4.0, 18.0), Sense::hover());
                    ui.painter().rect_filled(mark_rect, 2.0, CORAL);
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("ข้อความที่ถอดได้")
                            .font(font(14.5, Weight::SemiBold))
                            .color(INK),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(text) = &result {
                            let copy_label = if copied {
                                "คัดลอกแล้ว"
                            } else {
                                "คัดลอก"
                            };
                            let kind = if copied {
                                PillKind::Success
                            } else {
                                PillKind::Primary
                            };
                            if pill_button(ui, copy_label, 98.0, kind).clicked() {
                                copy_requested = Some(text.clone());
                            }
                            if pill_button(ui, "ล้าง", 58.0, PillKind::Ghost).clicked() {
                                clear_requested = true;
                            }
                        }
                    });
                });
                ui.add_space(8.0);

                if let Some(text) = &result {
                    let remaining_height = (inner.bottom() - ui.cursor().top()).max(40.0);
                    ScrollArea::vertical()
                        .id_salt("transcript_scroll")
                        .max_height(remaining_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                Label::new(
                                    RichText::new(text)
                                        .font(font(18.0, Weight::Regular))
                                        .color(INK),
                                )
                                .wrap()
                                .selectable(true),
                            );
                        });
                } else {
                    ui.add(
                        Label::new(
                            RichText::new("ข้อความของคุณจะปรากฏที่นี่")
                                .font(font(16.0, Weight::Medium))
                                .color(Color32::from_rgb(0x85, 0x95, 0x90)),
                        )
                        .wrap(),
                    );
                    ui.add(
                        Label::new(
                            RichText::new("ลองกดปุ่มแล้วพูดประโยคสั้น ๆ เช่น สวัสดีครับ วันนี้ประชุมกี่โมง")
                                .font(font(12.5, Weight::Regular))
                                .color(FAINT),
                        )
                        .wrap(),
                    );
                }
            },
        );
        // scope_builder shrinks the parent cursor back to the child's used rect; restore
        // the full card bounds so following widgets sit below it, not on top of it.
        ui.advance_cursor_after_rect(rect);

        if let Some(text) = copy_requested {
            ctx.copy_text(text);
            self.copied_at = Some(Instant::now());
        }
        if clear_requested {
            self.result = None;
            self.copied_at = None;
        }
        if let Some(at) = self.copied_at {
            if at.elapsed() >= Duration::from_secs(2) {
                self.copied_at = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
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

// ── Painted widgets and decoration ─────────────────────────────────────────────
enum PillKind {
    Primary,
    Success,
    Ghost,
    Warning,
}

fn pill_button(ui: &mut Ui, label: &str, width: f32, kind: PillKind) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let (fill, stroke, text_color, text_weight) = match kind {
        PillKind::Primary => (
            if hovered { TEAL_HOVER } else { TEAL },
            Stroke::NONE,
            WHITE,
            Weight::SemiBold,
        ),
        PillKind::Success => (SUCCESS, Stroke::NONE, WHITE, Weight::SemiBold),
        PillKind::Ghost => (
            if hovered {
                Color32::from_rgb(0xF3, 0xEF, 0xE8)
            } else {
                Color32::TRANSPARENT
            },
            Stroke::new(1.0, CARD_BORDER),
            MUTED,
            Weight::Medium,
        ),
        PillKind::Warning => (
            if hovered { WARN_HOVER } else { WARN_BG },
            Stroke::new(1.0, WARN_BORDER),
            WARN_INK,
            Weight::SemiBold,
        ),
    };
    let fill = if pressed {
        mix(fill, Color32::BLACK, 0.08)
    } else {
        fill
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 10.0, fill);
    if stroke.width > 0.0 {
        painter.rect_stroke(rect, 10.0, stroke, StrokeKind::Inside);
    }
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font(12.5, text_weight),
        text_color,
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    response
}

fn draw_ready_badge(ui: &mut Ui, label: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(82.0, 26.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 13.0, READY_BG);
    painter.circle_filled(pos2(rect.left() + 14.0, rect.center().y), 3.5, SUCCESS);
    painter.text(
        pos2(rect.left() + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font(12.0, Weight::Medium),
        TEAL_DARK,
    );
}

fn shortcut_chip(ui: &mut Ui, label: &str, selected: bool, enabled: bool) -> egui::Response {
    let text_color = if selected {
        WHITE
    } else if enabled {
        MUTED
    } else {
        rgba(MUTED, 120)
    };
    let text_weight = if selected {
        Weight::SemiBold
    } else {
        Weight::Medium
    };
    let text_font = font(12.0, text_weight);
    let text_width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), text_font.clone(), text_color)
        .size()
        .x;
    let width = (text_width + 26.0).max(48.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let hovered = enabled && response.hovered();
    let fill = if selected {
        TEAL
    } else if hovered {
        Color32::from_rgb(0xEB, 0xF4, 0xF0)
    } else {
        Color32::from_rgb(0xF8, 0xF5, 0xEF)
    };
    let stroke = if selected {
        Stroke::NONE
    } else if hovered {
        Stroke::new(1.0, rgba(TEAL, 60))
    } else {
        Stroke::new(1.0, CARD_BORDER)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 10.0, fill);
    if stroke.width > 0.0 {
        painter.rect_stroke(rect, 10.0, stroke, StrokeKind::Inside);
    }
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        text_font,
        text_color,
    );
    let response = if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    };
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, label));
    response
}

fn toggle_switch(ui: &mut Ui, on: bool, enabled: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(46.0, 26.0), Sense::click());
    let response = if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    };
    let t = ui
        .ctx()
        .animate_bool_with_time(Id::unique("realtime_toggle"), on, 0.14);
    let track_off = if enabled {
        Color32::from_rgb(0xD8, 0xD3, 0xC9)
    } else {
        Color32::from_rgb(0xE4, 0xDF, 0xD7)
    };
    let track_on = if enabled {
        TEAL
    } else {
        Color32::from_rgb(0x8E, 0xB4, 0xAF)
    };
    let mut track = mix(track_off, track_on, t);
    if enabled && response.hovered() {
        let hover_target = if on {
            Color32::from_rgb(0x1A, 0x7A, 0x70)
        } else {
            Color32::from_rgb(0xC5, 0xBE, 0xB2)
        };
        track = mix(track, hover_target, 0.35);
    }
    let painter = ui.painter();
    painter.rect_filled(rect, rect.height() / 2.0, track);
    let knob_x = rect.left() + 13.0 + (rect.width() - 26.0) * t;
    let knob_center = pos2(knob_x, rect.center().y);
    painter.circle_filled(
        knob_center + vec2(0.0, 1.0),
        10.0,
        rgba(
            Color32::from_rgb(0x2C, 0x48, 0x42),
            if enabled { 30 } else { 14 },
        ),
    );
    painter.circle_filled(
        knob_center,
        10.0,
        if enabled {
            WHITE
        } else {
            Color32::from_rgb(0xF2, 0xF0, 0xEC)
        },
    );
    response
        .widget_info(|| WidgetInfo::selected(Role::Switch, enabled, on, "พิมพ์ระหว่างพูด (เรียลไทม์)"));
    response
}

fn modifiers_mask(modifiers: &egui::Modifiers) -> u8 {
    let mut mask = 0;
    if modifiers.shift {
        mask |= MOD_SHIFT;
    }
    if modifiers.ctrl {
        mask |= MOD_CONTROL;
    }
    if modifiers.alt {
        mask |= MOD_OPTION;
    }
    if modifiers.mac_cmd || modifiers.command {
        mask |= MOD_COMMAND;
    }
    mask
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureKeyOutcome {
    Updated,
    Confirm,
    Cancel,
}

/// Maps an egui physical `Key` event to a chord key. Modifier keys are first-class chord keys,
/// including Globe/Fn; `Fn` has no egui `Modifiers` flag, so it is taken from its Key event.
fn chord_key_from_egui(key: Key) -> Option<ChordKey> {
    Some(match key {
        Key::ShiftLeft | Key::ShiftRight => ChordKey::Modifier(MOD_SHIFT),
        Key::ControlLeft | Key::ControlRight => ChordKey::Modifier(MOD_CONTROL),
        Key::AltLeft | Key::AltRight => ChordKey::Modifier(MOD_OPTION),
        Key::SuperLeft | Key::SuperRight => ChordKey::Modifier(MOD_COMMAND),
        Key::Fn => ChordKey::Modifier(MOD_FN),
        other => {
            let token = egui_key_token(other)?;
            ChordKey::Key(shortcut::keycode_for_token(token)?)
        }
    })
}

const MAX_CHORD_NOTICE: &str = "กดปุ่มพร้อมกันได้สูงสุด 3 ปุ่ม กรุณาปล่อยแล้วลองใหม่";

/// Called once all keys of the just-released chord are up. Validates the complete chord and
/// either locks it as the candidate or shows a precise explanation.
fn finalize_capture_chord(capture: &mut ShortcutCapture) {
    if capture.overflow {
        capture.candidate = None;
        capture.chord.clear();
        capture.held.clear();
        capture.locked = false;
        capture.overflow = false;
        return;
    }
    if capture.chord.is_empty() {
        capture.locked = false;
        return;
    }
    let lone_plain_modifier = capture.chord.len() == 1
        && capture.chord[0].is_modifier()
        && capture.chord[0] != ChordKey::Modifier(MOD_FN);
    if lone_plain_modifier {
        capture.candidate = None;
        capture.notice = Some(
            "ปุ่ม modifier เดี่ยวใช้เป็นปุ่มกำหนดเองไม่ได้ (ยกเว้น Fn) กรุณากดพร้อมกับปุ่มอื่น 2–3 ปุ่ม หรือใช้ปุ่มขวาสำเร็จรูป".to_owned(),
        );
    } else if let Some(custom) = CustomShortcut::from_keys(&capture.chord) {
        if custom.is_reserved_paste() {
            capture.candidate = None;
            capture.notice =
                Some("ปุ่ม Command + V สงวนไว้สำหรับการวางข้อความอัตโนมัติ กรุณาเลือกชุดปุ่มอื่น".to_owned());
        } else if custom.is_printable_without_modifier() {
            capture.candidate = None;
            capture.notice = Some(
                "ปุ่มตัวอักษร ตัวเลข หรือ Space เพียงปุ่มเดียวต้องกดร่วมกับปุ่มอื่นอย่างน้อยหนึ่งปุ่ม (สูงสุด 3 ปุ่ม)"
                    .to_owned(),
            );
        } else if custom.is_bare_modifier() {
            capture.candidate = None;
            capture.notice = Some("ปุ่ม modifier เดี่ยวต้องกดพร้อมกับปุ่มอื่น หรือใช้ปุ่มขวาสำเร็จรูป".to_owned());
        } else {
            capture.candidate = Some(custom);
            capture.notice = None;
        }
    } else {
        capture.candidate = None;
        capture.notice = Some("ชุดปุ่มนี้ใช้ไม่ได้ กรุณากดปุ่มใหม่พร้อมกันไม่เกิน 3 ปุ่ม".to_owned());
    }
    capture.chord.clear();
    capture.locked = false;
}

/// Applies one physical key press or release (auto-repeats are filtered by the caller) to the
/// shortcut capture box. Enter alone confirms a finished chord and Escape alone cancels; when
/// other keys are held they become part of the chord, so combinations such as Command + Enter,
/// Command + Shift + Escape, Fn + Space and Command + Shift + T can all be captured. Modifier
/// keys, Fn/Globe, letters/digits/punctuation, F1–F20, navigation/editing keys are supported;
/// the chord may contain at most three keys in total.
fn capture_shortcut_event(
    capture: &mut ShortcutCapture,
    physical_key: Key,
    pressed: bool,
    modifiers: &egui::Modifiers,
) -> CaptureKeyOutcome {
    if pressed
        && capture.held.is_empty()
        && capture.chord.is_empty()
        && modifiers_mask(modifiers) == 0
    {
        if physical_key == Key::Enter {
            return CaptureKeyOutcome::Confirm;
        }
        if physical_key == Key::Escape {
            return CaptureKeyOutcome::Cancel;
        }
    }

    let Some(chord_key) = chord_key_from_egui(physical_key) else {
        if pressed && !capture.locked && !capture.overflow {
            if capture.held.is_empty() && capture.chord.is_empty() {
                capture.candidate = None;
            }
            capture.notice =
                Some("ปุ่มนี้ระบบไม่ส่งเหตุการณ์คีย์ให้แอป จึงใช้เป็นปุ่มลัดไม่ได้ กรุณาเลือกปุ่มอื่น".to_owned());
        }
        return CaptureKeyOutcome::Updated;
    };

    if pressed {
        // While a chord is being released, ignore new presses until every key is up; this keeps
        // the candidate stable while the user lifts modifier keys one by one.
        if capture.locked || capture.overflow {
            return CaptureKeyOutcome::Updated;
        }
        if capture.held.is_empty() && capture.chord.is_empty() {
            // Starting a fresh chord replaces a prefilled last-used shortcut or an older one.
            capture.candidate = None;
            capture.notice = None;
        }
        if !chord_key.is_modifier() {
            // If egui's modifier snapshot shows a modifier whose own key-down we did not see
            // (e.g. window focus arrived while it was already held), include it in the chord.
            let mask = modifiers_mask(modifiers);
            for bit in [MOD_COMMAND, MOD_CONTROL, MOD_OPTION, MOD_SHIFT] {
                let modifier = ChordKey::Modifier(bit);
                if mask & bit != 0 && !capture.chord.contains(&modifier) {
                    if capture.chord.len() >= MAX_CHORD_KEYS {
                        capture.overflow = true;
                        capture.candidate = None;
                        capture.notice = Some(MAX_CHORD_NOTICE.to_owned());
                        return CaptureKeyOutcome::Updated;
                    }
                    capture.chord.push(modifier);
                }
            }
        }
        if !capture.chord.contains(&chord_key) {
            if capture.chord.len() >= MAX_CHORD_KEYS {
                capture.overflow = true;
                capture.candidate = None;
                capture.notice = Some(MAX_CHORD_NOTICE.to_owned());
                return CaptureKeyOutcome::Updated;
            }
            capture.chord.push(chord_key);
            capture.held.push(chord_key);
            capture.candidate = CustomShortcut::from_keys(&capture.chord);
        }
    } else {
        if let Some(position) = capture.held.iter().position(|key| *key == chord_key) {
            capture.held.remove(position);
        }
        if !capture.held.is_empty() {
            if !capture.chord.is_empty() {
                capture.locked = true;
            }
        } else if !capture.chord.is_empty() {
            finalize_capture_chord(capture);
        }
    }
    CaptureKeyOutcome::Updated
}

/// Maps egui's physical-layout key (US/QWERTY positions, independent of the Thai keymap) to the
/// token used by `shortcut::keycode_for_token`, which in turn holds the macOS virtual keycodes.
fn egui_key_token(key: Key) -> Option<&'static str> {
    Some(match key {
        Key::A => "a",
        Key::B => "b",
        Key::C => "c",
        Key::D => "d",
        Key::E => "e",
        Key::F => "f",
        Key::G => "g",
        Key::H => "h",
        Key::I => "i",
        Key::J => "j",
        Key::K => "k",
        Key::L => "l",
        Key::M => "m",
        Key::N => "n",
        Key::O => "o",
        Key::P => "p",
        Key::Q => "q",
        Key::R => "r",
        Key::S => "s",
        Key::T => "t",
        Key::U => "u",
        Key::V => "v",
        Key::W => "w",
        Key::X => "x",
        Key::Y => "y",
        Key::Z => "z",
        Key::Num0 => "0",
        Key::Num1 | Key::Exclamationmark => "1",
        Key::Num2 => "2",
        Key::Num3 => "3",
        Key::Num4 => "4",
        Key::Num5 => "5",
        Key::Num6 => "6",
        Key::Num7 => "7",
        Key::Num8 => "8",
        Key::Num9 => "9",
        Key::Minus => "minus",
        Key::Equals | Key::Plus => "equals",
        Key::OpenBracket | Key::OpenCurlyBracket => "left_bracket",
        Key::CloseBracket | Key::CloseCurlyBracket => "right_bracket",
        Key::Backslash | Key::Pipe => "backslash",
        Key::Semicolon | Key::Colon => "semicolon",
        Key::Quote => "quote",
        Key::Comma => "comma",
        Key::Slash | Key::Questionmark => "slash",
        Key::Period => "period",
        Key::Backtick => "backtick",
        Key::Space => "space",
        Key::Tab => "tab",
        Key::Backspace => "backspace",
        Key::Enter => "enter",
        Key::Escape => "escape",
        Key::Delete => "forward_delete",
        Key::Insert | Key::Help => "insert",
        Key::Clear => "clear",
        Key::IntlBackslash => "intl_backslash",
        Key::Home => "home",
        Key::End => "end",
        Key::PageUp => "page_up",
        Key::PageDown => "page_down",
        Key::ArrowLeft => "left",
        Key::ArrowRight => "right",
        Key::ArrowUp => "up",
        Key::ArrowDown => "down",
        Key::F1 => "f1",
        Key::F2 => "f2",
        Key::F3 => "f3",
        Key::F4 => "f4",
        Key::F5 => "f5",
        Key::F6 => "f6",
        Key::F7 => "f7",
        Key::F8 => "f8",
        Key::F9 => "f9",
        Key::F10 => "f10",
        Key::F11 => "f11",
        Key::F12 => "f12",
        Key::F13 => "f13",
        Key::F14 => "f14",
        Key::F15 => "f15",
        Key::F16 => "f16",
        Key::F17 => "f17",
        Key::F18 => "f18",
        Key::F19 => "f19",
        Key::F20 => "f20",
        _ => return None,
    })
}

fn paint_background(painter: &Painter, rect: Rect) {
    painter.circle_filled(
        pos2(rect.right() + 10.0, rect.top() + 36.0),
        212.0,
        Color32::from_rgb(0xEE, 0xE5, 0xD8),
    );
    painter.circle_filled(
        pos2(rect.left() - 36.0, rect.bottom() + 24.0),
        220.0,
        Color32::from_rgb(0xE5, 0xED, 0xE6),
    );
}

fn paint_card(painter: &Painter, rect: Rect, radius: f32) {
    let shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(29, 48, 43, 26),
    };
    painter.add(shadow.as_shape(rect, radius));
    painter.rect_filled(rect, radius, CARD);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, CARD_BORDER),
        StrokeKind::Inside,
    );
}

fn paint_soft_card(painter: &Painter, rect: Rect, radius: f32) {
    let shadow = Shadow {
        offset: [0, 6],
        blur: 20,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(29, 48, 43, 18),
    };
    painter.add(shadow.as_shape(rect, radius));
    painter.rect_filled(rect, radius, CARD);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, CARD_BORDER),
        StrokeKind::Inside,
    );
}

fn paint_privacy_pill(painter: &Painter, rect: Rect) {
    painter.rect_filled(
        rect,
        rect.height() / 2.0,
        Color32::from_rgb(0xE2, 0xEF, 0xE9),
    );
    painter.rect_stroke(
        rect,
        rect.height() / 2.0,
        Stroke::new(1.0, rgba(TEAL, 24)),
        StrokeKind::Inside,
    );
    let dot = pos2(rect.left() + 15.0, rect.center().y);
    painter.circle_filled(dot, 3.6, Color32::from_rgb(0x1E, 0x9A, 0x76));
    painter.text(
        pos2(rect.left() + 26.0, rect.center().y),
        Align2::LEFT_CENTER,
        "ในเครื่อง",
        font(12.0, Weight::Medium),
        TEAL_DARK,
    );
}

fn paint_mic_icon(painter: &Painter, center: Pos2, color: Color32) {
    // Capsule.
    painter.rect_filled(
        Rect::from_center_size(pos2(center.x, center.y - 7.5), vec2(21.0, 34.0)),
        10.5,
        color,
    );
    // U-shaped cradle drawn as overlapping dots so its ends stay rounded.
    let arc_center = pos2(center.x, center.y - 1.0);
    let radius = 19.5;
    let steps = 30;
    for step in 0..=steps {
        let angle = std::f32::consts::PI * step as f32 / steps as f32;
        let point = pos2(
            arc_center.x + radius * angle.cos(),
            arc_center.y + radius * angle.sin(),
        );
        painter.circle_filled(point, 2.15, color);
    }
    // Stem and foot.
    painter.rect_filled(
        Rect::from_min_max(
            pos2(center.x - 2.1, arc_center.y + radius - 1.0),
            pos2(center.x + 2.1, center.y + 28.0),
        ),
        2.1,
        color,
    );
    painter.rect_filled(
        Rect::from_center_size(pos2(center.x, center.y + 26.0), vec2(19.0, 4.2)),
        2.1,
        color,
    );
}

fn paint_stop_icon(painter: &Painter, center: Pos2, color: Color32) {
    painter.rect_filled(Rect::from_center_size(center, vec2(21.0, 21.0)), 5.5, color);
}

fn paint_spinner(painter: &Painter, center: Pos2, color: Color32, time: f32) {
    let radius = 22.0_f32;
    let steps = 72;
    let sweep = std::f32::consts::TAU * 0.78;
    let start = time * 3.4;
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let angle = start + t * sweep;
        let point = pos2(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        );
        let alpha = ((0.08 + 0.92 * t.powf(1.35)) * 255.0) as u8;
        painter.circle_filled(point, 2.15, rgba(color, alpha));
    }
}

fn draw_header(ui: &mut Ui, logo: Option<&TextureHandle>) {
    ui.horizontal(|ui| {
        let (logo_rect, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
        if let Some(texture) = logo {
            ui.painter().image(
                texture.id(),
                logo_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        ui.add_space(9.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(
                RichText::new("เสียงเป็นข้อความ")
                    .font(font(20.0, Weight::SemiBold))
                    .color(INK),
            );
            ui.label(
                RichText::new("ถอดเสียงภาษาไทยในเครื่อง")
                    .font(font(12.5, Weight::Regular))
                    .color(MUTED),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (pill_rect, _) = ui.allocate_exact_size(vec2(90.0, 30.0), Sense::hover());
            paint_privacy_pill(ui.painter(), pill_rect);
        });
    });
}

fn draw_footer(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("ขับเคลื่อนโดย Lomasub-open 4-bit")
                .font(font(11.5, Weight::Regular))
                .color(FAINT),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new("เสียงอยู่ในเครื่องคุณเท่านั้น")
                    .font(font(11.5, Weight::Regular))
                    .color(FAINT),
            );
        });
    });
}

fn format_duration(seconds: f32) -> String {
    let whole = seconds.max(0.0).floor() as u32;
    format!("{:02}:{:02}", whole / 60, whole % 60)
}

/// Chooses the floating HUD state. Manual window recordings never show the HUD because their
/// `pending_auto_insert` is false; only shortcut takes use it.
fn hud_mode(
    recording: bool,
    transcribing: bool,
    pending_auto_insert: bool,
    realtime_typing: bool,
) -> Option<HudMode> {
    if !pending_auto_insert {
        return None;
    }
    if recording {
        Some(if realtime_typing {
            HudMode::LiveTyping
        } else {
            HudMode::Listening
        })
    } else if transcribing {
        Some(HudMode::Transcribing)
    } else {
        None
    }
}

fn idle_wave(index: usize, bars: usize) -> f32 {
    let x = index as f32 / (bars - 1) as f32;
    let bell = (-((x - 0.5) / 0.25).powi(2)).exp();
    let texture = 0.55 + 0.45 * (index as f32 * 0.91).sin().abs();
    0.12 + 0.52 * bell * texture
}

fn busy_wave(index: usize, bars: usize, time: f32) -> f32 {
    let x = index as f32 / (bars - 1) as f32;
    let bell = (-((x - 0.5) / 0.34).powi(2)).exp();
    let travelling = ((x * 9.0 - time * 5.2).sin() * 0.5 + 0.5).powf(1.5);
    0.08 + 0.78 * bell * travelling
}

impl TalkToTextApp {
    fn draw_engine_error_banner(&self, ui: &mut Ui, message: &str) {
        let frame = Frame::new()
            .fill(ERROR_BG)
            .stroke(Stroke::new(1.0, ERROR_BORDER))
            .corner_radius(16.0)
            .inner_margin(Margin::symmetric(14, 11));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                let painter = ui.painter();
                painter.circle_filled(icon_rect.center(), 10.0, ERROR_INK);
                painter.text(
                    icon_rect.center(),
                    Align2::CENTER_CENTER,
                    "!",
                    font(13.0, Weight::Bold),
                    WHITE,
                );
                ui.add_space(4.0);
                ui.add(
                    Label::new(
                        RichText::new(message)
                            .font(font(13.0, Weight::Medium))
                            .color(ERROR_INK),
                    )
                    .wrap(),
                );
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> (TalkToTextApp, Sender<EngineEvent>) {
        let (request_tx, _request_rx) = mpsc::channel::<EngineRequest>();
        let (event_tx, event_rx) = mpsc::channel::<EngineEvent>();
        (
            TalkToTextApp {
                engine_tx: request_tx,
                engine_rx: event_rx,
                loading_model: true,
                engine_ready: false,
                engine_error: None,
                recording: None,
                transcribing: false,
                result: None,
                error: None,
                copied_at: None,
                shortcut: ShortcutBinding::default(),
                custom_shortcut: None,
                capturing_shortcut: None,
                hotkey_listener: None,
                hotkey_status: HotkeyStatus::NeedsPermission,
                accessibility_trusted: false,
                hotkey_checked_at: Instant::now(),
                hotkey_owns_recording: false,
                pending_auto_insert: false,
                tray: None,
                window_visible: true,
                quitting: false,
                logo_texture: None,
                realtime_typing: false,
                streaming: None,
                next_stream_generation: 1,
                hud: None,
            },
            event_tx,
        )
    }

    #[test]
    fn engine_events_drive_loading_result_and_error_states() {
        let (mut app, events) = test_app();
        assert!(matches!(app.visual_state(), VisualState::Loading));

        events.send(EngineEvent::Ready).unwrap();
        app.receive_engine_events();
        assert!(matches!(app.visual_state(), VisualState::Idle));

        app.transcribing = true;
        events
            .send(EngineEvent::Transcript("สวัสดีครับ".to_owned()))
            .unwrap();
        app.receive_engine_events();
        assert!(!app.transcribing);
        assert_eq!(app.result.as_deref(), Some("สวัสดีครับ"));
        assert!(app.error.is_none());

        app.transcribing = true;
        events.send(EngineEvent::Transcript(String::new())).unwrap();
        app.receive_engine_events();
        assert!(app.result.is_none());
        assert!(app.error.is_some());

        app.transcribing = true;
        events
            .send(EngineEvent::Failed("ทดสอบข้อผิดพลาด".to_owned()))
            .unwrap();
        app.receive_engine_events();
        assert!(!app.transcribing);
        assert_eq!(app.error.as_deref(), Some("ทดสอบข้อผิดพลาด"));
    }

    #[test]
    fn model_load_failure_disables_the_controls() {
        let (mut app, events) = test_app();
        events
            .send(EngineEvent::LoadFailed("ไม่พบโมเดล".to_owned()))
            .unwrap();
        app.receive_engine_events();
        assert!(!app.engine_ready);
        assert!(!app.loading_model);
        assert!(matches!(app.visual_state(), VisualState::EngineError));
    }

    #[test]
    fn timer_is_zero_padded_and_stops_at_a_minute() {
        assert_eq!(format_duration(0.0), "00:00");
        assert_eq!(format_duration(9.99), "00:09");
        assert_eq!(format_duration(60.0), "01:00");
        assert_eq!(format_duration(61.0), "01:01");
    }

    #[test]
    fn hud_only_appears_for_shortcut_takes_and_reflects_typing_mode() {
        assert_eq!(hud_mode(false, false, false, false), None);
        // Manual window recording or manual transcription never shows the HUD.
        assert_eq!(hud_mode(true, false, false, false), None);
        assert_eq!(hud_mode(false, true, false, true), None);
        // Shortcut held: Listening, or LiveTyping when realtime mode is enabled.
        assert_eq!(hud_mode(true, false, true, false), Some(HudMode::Listening));
        assert_eq!(hud_mode(true, false, true, true), Some(HudMode::LiveTyping));
        // Shortcut released: stays visible while the final suffix is decoded and inserted.
        assert_eq!(
            hud_mode(false, true, true, false),
            Some(HudMode::Transcribing)
        );
        assert_eq!(
            hud_mode(false, true, true, true),
            Some(HudMode::Transcribing)
        );
        // Once the final event arrives, pending_auto_insert is cleared and the HUD hides.
        assert_eq!(hud_mode(false, false, true, true), None);
    }

    #[test]
    fn waveform_generators_stay_in_unit_range() {
        for i in 0..44 {
            let idle = idle_wave(i, 44);
            assert!((0.0..=1.0).contains(&idle), "idle[{i}]={idle}");
            for step in 0..20 {
                let busy = busy_wave(i, 44, step as f32 * 0.13);
                assert!((0.0..=1.0).contains(&busy), "busy[{i}]={busy}");
            }
        }
    }

    fn modifiers(alt: bool, ctrl: bool, shift: bool, command: bool) -> egui::Modifiers {
        egui::Modifiers {
            alt,
            ctrl,
            shift,
            mac_cmd: command,
            command,
        }
    }

    fn empty_capture() -> ShortcutCapture {
        ShortcutCapture {
            candidate: None,
            chord: Vec::new(),
            held: Vec::new(),
            locked: false,
            overflow: false,
            notice: None,
            started_at: Instant::now(),
        }
    }

    fn press(
        capture: &mut ShortcutCapture,
        key: Key,
        modifiers: &egui::Modifiers,
    ) -> CaptureKeyOutcome {
        capture_shortcut_event(capture, key, true, modifiers)
    }

    fn release(
        capture: &mut ShortcutCapture,
        key: Key,
        modifiers: &egui::Modifiers,
    ) -> CaptureKeyOutcome {
        capture_shortcut_event(capture, key, false, modifiers)
    }

    #[test]
    fn custom_capture_builds_command_shift_t_from_modifier_and_letter_events() {
        let mut capture = empty_capture();
        let shift = modifiers(false, false, true, false);
        let command_shift = modifiers(false, false, true, true);

        // Press Command, Shift and T as separate physical key events, like egui-winit emits.
        assert_eq!(
            press(&mut capture, Key::ShiftLeft, &shift),
            CaptureKeyOutcome::Updated
        );
        assert!(capture.candidate.is_none());
        assert_eq!(capture.preview().as_deref(), Some("Shift"));
        assert_eq!(
            press(&mut capture, Key::SuperLeft, &command_shift),
            CaptureKeyOutcome::Updated
        );
        assert_eq!(capture.preview().as_deref(), Some("Command + Shift"));
        assert_eq!(
            press(&mut capture, Key::T, &command_shift),
            CaptureKeyOutcome::Updated
        );
        assert_eq!(
            capture.candidate.expect("candidate").label(),
            "Command + Shift + T"
        );
        assert!(capture.notice.is_none());

        // Release order must not truncate or corrupt the chord preview.
        assert_eq!(
            release(&mut capture, Key::T, &command_shift),
            CaptureKeyOutcome::Updated
        );
        assert_eq!(
            capture.candidate.expect("candidate").label(),
            "Command + Shift + T"
        );
        assert_eq!(
            release(&mut capture, Key::SuperLeft, &shift),
            CaptureKeyOutcome::Updated
        );
        assert_eq!(
            release(&mut capture, Key::ShiftLeft, &egui::Modifiers::NONE),
            CaptureKeyOutcome::Updated
        );
        assert_eq!(
            capture.candidate.expect("candidate").label(),
            "Command + Shift + T"
        );
        assert!(capture.notice.is_none());

        // Bare Enter confirms and bare Escape cancels once the chord is finished.
        assert_eq!(
            press(&mut capture, Key::Enter, &egui::Modifiers::NONE),
            CaptureKeyOutcome::Confirm
        );
        assert_eq!(
            press(&mut capture, Key::Escape, &egui::Modifiers::NONE),
            CaptureKeyOutcome::Cancel
        );

        // A single function key is still allowed.
        let mut capture = empty_capture();
        press(&mut capture, Key::F8, &egui::Modifiers::NONE);
        assert_eq!(capture.candidate.expect("candidate").label(), "F8");
        release(&mut capture, Key::F8, &egui::Modifiers::NONE);
        assert_eq!(capture.candidate.expect("candidate").label(), "F8");
        assert!(capture.notice.is_none());

        // Option + Space via real modifier events.
        let option = modifiers(true, false, false, false);
        let mut capture = empty_capture();
        press(&mut capture, Key::AltLeft, &option);
        assert_eq!(capture.preview().as_deref(), Some("Option"));
        press(&mut capture, Key::Space, &option);
        assert_eq!(
            capture.candidate.expect("candidate").label(),
            "Option + Space"
        );
        release(&mut capture, Key::Space, &option);
        release(&mut capture, Key::AltLeft, &egui::Modifiers::NONE);
        assert_eq!(
            capture.candidate.expect("candidate").label(),
            "Option + Space"
        );
    }

    #[test]
    fn custom_capture_supports_fn_alone_and_fn_as_part_of_a_chord() {
        // Fn/Globe alone is a valid custom shortcut.
        let mut capture = empty_capture();
        press(&mut capture, Key::Fn, &egui::Modifiers::NONE);
        assert_eq!(capture.candidate.expect("candidate").label(), "Fn");
        release(&mut capture, Key::Fn, &egui::Modifiers::NONE);
        assert_eq!(capture.candidate.expect("candidate").label(), "Fn");
        assert!(capture.notice.is_none());

        // Fn + Space: egui has no Fn flag in Modifiers, so the chord must come from Key::Fn events.
        let mut capture = empty_capture();
        press(&mut capture, Key::Fn, &egui::Modifiers::NONE);
        press(&mut capture, Key::Space, &egui::Modifiers::NONE);
        assert_eq!(capture.candidate.expect("candidate").label(), "Fn + Space");
        release(&mut capture, Key::Space, &egui::Modifiers::NONE);
        release(&mut capture, Key::Fn, &egui::Modifiers::NONE);
        assert_eq!(capture.candidate.expect("candidate").label(), "Fn + Space");
        assert!(capture.notice.is_none());

        // Fn + Command + T is three keys in total and is accepted.
        let mut capture = empty_capture();
        press(&mut capture, Key::Fn, &egui::Modifiers::NONE);
        press(
            &mut capture,
            Key::SuperLeft,
            &modifiers(false, false, false, true),
        );
        press(&mut capture, Key::T, &modifiers(false, false, false, true));
        assert_eq!(
            capture.candidate.expect("candidate").label(),
            "Command + Fn + T"
        );
        release(&mut capture, Key::T, &modifiers(false, false, false, true));
        release(&mut capture, Key::SuperLeft, &egui::Modifiers::NONE);
        release(&mut capture, Key::Fn, &egui::Modifiers::NONE);
        assert_eq!(
            capture.candidate.expect("candidate").label(),
            "Command + Fn + T"
        );
        assert!(capture.notice.is_none());
    }

    #[test]
    fn custom_capture_rejects_lone_printables_reserved_paste_and_a_fourth_key() {
        // A bare printable key shows a helpful message only after release; it never becomes valid.
        let mut capture = empty_capture();
        press(&mut capture, Key::G, &egui::Modifiers::NONE);
        assert_eq!(capture.preview().as_deref(), Some("G"));
        release(&mut capture, Key::G, &egui::Modifiers::NONE);
        assert!(capture.candidate.is_none());
        assert!(
            capture
                .notice
                .as_deref()
                .is_some_and(|notice| notice.contains("อย่างน้อยหนึ่งปุ่ม"))
        );

        // Command + V is reserved because it is the paste chord generated internally.
        let command = modifiers(false, false, false, true);
        let mut capture = empty_capture();
        press(&mut capture, Key::SuperLeft, &command);
        press(&mut capture, Key::V, &command);
        release(&mut capture, Key::V, &command);
        release(&mut capture, Key::SuperLeft, &egui::Modifiers::NONE);
        assert!(capture.candidate.is_none());
        assert!(
            capture
                .notice
                .as_deref()
                .is_some_and(|notice| notice.contains("Command + V"))
        );

        // Command + Shift + V is a different chord and is allowed.
        let command_shift = modifiers(false, false, true, true);
        let mut capture = empty_capture();
        press(&mut capture, Key::SuperLeft, &command_shift);
        press(&mut capture, Key::ShiftLeft, &command_shift);
        press(&mut capture, Key::V, &command_shift);
        release(&mut capture, Key::V, &command_shift);
        release(&mut capture, Key::ShiftLeft, &command);
        release(&mut capture, Key::SuperLeft, &egui::Modifiers::NONE);
        assert_eq!(
            capture.candidate.expect("candidate").label(),
            "Command + Shift + V"
        );

        // A physical shifted digit should use the physical key "1", not the logical "!".
        let shift = modifiers(false, false, true, false);
        let mut capture = empty_capture();
        press(&mut capture, Key::ShiftLeft, &shift);
        press(&mut capture, Key::Num1, &shift);
        assert_eq!(capture.candidate.expect("candidate").label(), "Shift + 1");

        // A fourth simultaneous key is rejected with a clear "max 3" message.
        let all = modifiers(true, false, true, true);
        let mut capture = empty_capture();
        press(&mut capture, Key::SuperLeft, &all);
        press(&mut capture, Key::ShiftLeft, &all);
        press(&mut capture, Key::AltLeft, &all);
        assert!(capture.candidate.is_some());
        press(&mut capture, Key::T, &all);
        assert!(capture.candidate.is_none());
        assert!(
            capture
                .notice
                .as_deref()
                .is_some_and(|notice| notice.contains("สูงสุด 3 ปุ่ม"))
        );
        release(&mut capture, Key::AltLeft, &all);
        release(&mut capture, Key::ShiftLeft, &all);
        release(&mut capture, Key::SuperLeft, &all);
        assert!(capture.candidate.is_none());
        // The next valid chord clears the overflow notice and becomes selectable again.
        press(&mut capture, Key::F8, &egui::Modifiers::NONE);
        assert_eq!(capture.candidate.expect("candidate").label(), "F8");
        assert!(capture.notice.is_none());

        // Modifier-held Enter/Escape are chord keys, not confirm/cancel controls.
        let mut capture = empty_capture();
        press(&mut capture, Key::SuperLeft, &command);
        assert_eq!(
            press(&mut capture, Key::Enter, &command),
            CaptureKeyOutcome::Updated
        );
        assert_eq!(
            capture.candidate.expect("candidate").label(),
            "Command + Enter"
        );
        release(&mut capture, Key::Enter, &command);
        release(&mut capture, Key::SuperLeft, &egui::Modifiers::NONE);
        assert_eq!(
            capture.candidate.expect("candidate").label(),
            "Command + Enter"
        );

        // Keys that macOS/egui never deliver to the app produce an explanation and no candidate.
        let mut capture = empty_capture();
        press(&mut capture, Key::BrowserBack, &egui::Modifiers::NONE);
        assert!(capture.candidate.is_none());
        assert!(
            capture
                .notice
                .as_deref()
                .is_some_and(|notice| notice.contains("ไม่ส่งเหตุการณ์คีย์"))
        );
    }

    #[test]
    fn egui_modifiers_map_to_all_custom_modifier_bits() {
        assert_eq!(modifiers_mask(&egui::Modifiers::NONE), 0);
        assert_eq!(
            modifiers_mask(&modifiers(true, false, false, false)),
            MOD_OPTION
        );
        assert_eq!(
            modifiers_mask(&modifiers(false, true, false, false)),
            MOD_CONTROL
        );
        assert_eq!(
            modifiers_mask(&modifiers(false, false, true, false)),
            MOD_SHIFT
        );
        assert_eq!(
            modifiers_mask(&modifiers(false, false, false, true)),
            MOD_COMMAND
        );
        assert_eq!(
            modifiers_mask(&modifiers(true, true, true, true)),
            shortcut::ALL_MODIFIERS
        );
        // Every capturable egui key token used by the capture UI exists in the virtual-key table.
        for key in [
            Key::A,
            Key::Z,
            Key::Num0,
            Key::Num9,
            Key::Space,
            Key::Tab,
            Key::Backspace,
            Key::Minus,
            Key::Equals,
            Key::ArrowLeft,
            Key::F1,
            Key::F8,
            Key::F13,
            Key::F20,
            Key::Enter,
            Key::Escape,
            Key::Insert,
            Key::Help,
            Key::Clear,
            Key::IntlBackslash,
        ] {
            let token = egui_key_token(key).expect("mapped egui key");
            assert!(shortcut::keycode_for_token(token).is_some(), "{token}");
        }
        assert_eq!(
            chord_key_from_egui(Key::Fn),
            Some(ChordKey::Modifier(MOD_FN))
        );
        assert_eq!(
            chord_key_from_egui(Key::SuperRight),
            Some(ChordKey::Modifier(MOD_COMMAND))
        );
        assert_eq!(
            chord_key_from_egui(Key::AltLeft),
            Some(ChordKey::Modifier(MOD_OPTION))
        );
        assert_eq!(chord_key_from_egui(Key::F21), None);
    }

    #[test]
    fn realtime_preferences_change_limit_status_and_custom_label() {
        let (mut app, events) = test_app();
        events.send(EngineEvent::Ready).unwrap();
        app.receive_engine_events();
        app.hotkey_status = HotkeyStatus::Active;
        assert_eq!(app.max_record_seconds(), 60.0);
        assert!(app.tray_status().contains("Option ขวา"));
        assert_eq!(app.current_preferences(), Preferences::default());

        app.realtime_typing = true;
        // Idle and manual window recordings keep the 60 s limit; only a streaming hotkey take
        // is bounded to one 30 s Whisper window.
        assert_eq!(app.max_record_seconds(), 60.0);
        app.streaming = Some(RealtimeSession::new(1));
        assert_eq!(app.max_record_seconds(), 30.0);
        app.streaming = None;
        let custom = CustomShortcut::from_config_value("option+space").unwrap();
        app.custom_shortcut = Some(custom);
        app.shortcut = ShortcutBinding::Custom(custom);
        assert_eq!(app.shortcut.label(), "Option + Space");
        assert!(app.tray_status().contains("Option + Space"));
        assert!(app.current_preferences().realtime_typing);
        app.capturing_shortcut = Some(empty_capture());
        assert_eq!(app.tray_status(), "กำลังตั้งค่าปุ่มลัด...");
    }

    #[test]
    fn realtime_partials_pause_on_paste_failure_and_final_tail_falls_back_safely() {
        // This exercise relies on the test process not having Accessibility permission; if it
        // does, real synthetic paste events would be sent, so skip the destructive scenario.
        if shortcut::is_accessibility_trusted() {
            return;
        }
        let (mut app, events) = test_app();
        events.send(EngineEvent::Ready).unwrap();
        app.receive_engine_events();
        app.hotkey_owns_recording = true;
        app.window_visible = false;
        app.pending_auto_insert = true;
        app.realtime_typing = true;
        app.streaming = Some(RealtimeSession::new(7));

        // First hypothesis is only a candidate; second one confirms the first as stable.
        app.handle_partial(7, "สวัสดี".to_owned());
        assert_eq!(app.result.as_deref(), Some("สวัสดี"));
        let session = app.streaming.as_ref().unwrap();
        assert!(!session.paused);
        assert!(session.typed.is_empty());

        // Without Accessibility the paste fails. The preview still updates, typing pauses, and
        // the text is NOT falsely recorded as typed because only successful paste is committed.
        app.handle_partial(7, "สวัสดีค่ะ".to_owned());
        let session = app.streaming.as_ref().unwrap();
        assert!(session.paused);
        assert!(session.typed.is_empty());
        assert_eq!(app.result.as_deref(), Some("สวัสดีค่ะ"));

        // Later partials cannot type or overwrite anything while paused.
        app.handle_partial(7, "สวัสดีค่ะ วันนี้".to_owned());
        let session = app.streaming.as_ref().unwrap();
        assert!(session.typed.is_empty());
        assert_eq!(app.result.as_deref(), Some("สวัสดีค่ะ"));

        // Once the key is released, a stale in-flight partial is ignored during finalisation.
        app.recording = None;
        if let Some(session) = app.streaming.as_mut() {
            session.finalizing = true;
        }
        app.transcribing = true;
        let before = app.result.clone();
        app.handle_partial(7, "สวัสดีค่ะ วันนี้มาก".to_owned());
        assert_eq!(app.result, before);

        // Final decode: nothing was typed, so the whole final text is attempted once as a paste.
        // It fails without permission, keeping the final text visible for copy + showing the error.
        events
            .send(EngineEvent::Transcript("สวัสดีค่ะ วันนี้".to_owned()))
            .unwrap();
        app.receive_engine_events();
        assert!(app.streaming.is_none());
        assert!(!app.pending_auto_insert);
        assert!(!app.transcribing);
        assert_eq!(app.result.as_deref(), Some("สวัสดีค่ะ วันนี้"));
        assert!(
            app.error
                .as_deref()
                .is_some_and(|message| message.contains("พิมพ์อัตโนมัติไม่สำเร็จ"))
        );
        assert!(app.copied_at.is_none());
        assert!(
            !app.window_visible,
            "a hotkey paste error must stay in the background, not reveal the main window"
        );
    }

    #[test]
    fn hotkey_errors_never_reveal_the_hidden_window_only_tray_show_does() {
        let (mut app, events) = test_app();
        events.send(EngineEvent::Ready).unwrap();
        app.receive_engine_events();
        app.hotkey_status = HotkeyStatus::Active;
        app.window_visible = false;

        // Pressing the shortcut while the engine is unavailable is ignored silently on screen.
        app.engine_ready = false;
        app.loading_model = false;
        app.on_hotkey_pressed();
        assert!(app.recording.is_none());
        assert!(!app.window_visible);
        app.engine_ready = true;

        // Empty transcript from a shortcut take stores an error but stays hidden.
        app.pending_auto_insert = true;
        app.transcribing = true;
        events.send(EngineEvent::Transcript(String::new())).unwrap();
        app.receive_engine_events();
        assert!(
            app.error
                .as_deref()
                .is_some_and(|message| message.contains("ไม่ได้ยินเสียง"))
        );
        assert!(!app.window_visible);
        assert!(app.tray_status().starts_with("แจ้งเตือนล่าสุด:"));

        // Engine failure during a shortcut take also stays hidden.
        app.pending_auto_insert = true;
        app.transcribing = true;
        events
            .send(EngineEvent::Failed("ทดสอบข้อผิดพลาด".to_owned()))
            .unwrap();
        app.receive_engine_events();
        assert_eq!(app.error.as_deref(), Some("ทดสอบข้อผิดพลาด"));
        assert!(!app.window_visible);

        // Capture/preparation failure after releasing the shortcut must not reveal the window.
        app.pending_auto_insert = true;
        app.hotkey_owns_recording = true;
        app.fail_capture("เสียงสั้นเกินไป".to_owned());
        assert!(!app.pending_auto_insert);
        assert!(!app.hotkey_owns_recording);
        assert!(!app.window_visible);

        // Only the explicit "show window" action (tray menu / first launch) reveals it.
        app.show_window(&egui::Context::default());
        assert!(app.window_visible);
        assert!(app.tray_status().contains("Option ขวา"));
    }

    #[test]
    fn offline_auto_paste_failure_keeps_the_window_hidden() {
        if shortcut::is_accessibility_trusted() {
            return;
        }
        let (mut app, events) = test_app();
        events.send(EngineEvent::Ready).unwrap();
        app.receive_engine_events();
        app.hotkey_status = HotkeyStatus::Active;
        app.window_visible = false;
        app.pending_auto_insert = true;
        app.transcribing = true;
        events
            .send(EngineEvent::Transcript("สวัสดีครับ".to_owned()))
            .unwrap();
        app.receive_engine_events();
        assert_eq!(app.result.as_deref(), Some("สวัสดีครับ"));
        assert!(
            app.error
                .as_deref()
                .is_some_and(|message| message.contains("พิมพ์อัตโนมัติไม่สำเร็จ"))
        );
        assert!(!app.window_visible);
        assert!(app.tray_status().contains("แจ้งเตือนล่าสุด:"));
    }

    #[test]
    #[ignore = "loads the model and exercises the real partial/final engine worker protocol"]
    fn engine_worker_answers_partial_then_final_with_generation() {
        let ctx = egui::Context::default();
        let (requests, events) = spawn_engine(&ctx);
        let ready = events
            .recv_timeout(Duration::from_secs(20))
            .expect("engine should report ready");
        assert!(matches!(ready, EngineEvent::Ready), "unexpected: {ready:?}");

        let mut reader = hound::WavReader::open(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/thai-greeting.wav"),
        )
        .unwrap();
        let pcm: Vec<f32> = reader
            .samples::<i16>()
            .map(|sample| sample.unwrap() as f32 / 32768.0)
            .collect();

        requests
            .send(EngineRequest::TranscribePartial {
                generation: 42,
                pcm: pcm[..2 * 16_000].to_vec(),
            })
            .unwrap();
        let first = events
            .recv_timeout(Duration::from_secs(5))
            .expect("first partial");
        let EngineEvent::Partial { generation, text } = first else {
            panic!("expected partial, got {first:?}");
        };
        assert_eq!(generation, 42);
        assert!(!text.is_empty());

        requests
            .send(EngineRequest::TranscribePartial {
                generation: 42,
                pcm: pcm[..3 * 16_000].to_vec(),
            })
            .unwrap();
        let second = events
            .recv_timeout(Duration::from_secs(5))
            .expect("second partial");
        let EngineEvent::Partial {
            generation,
            text: second_text,
        } = second
        else {
            panic!("expected partial, got {second:?}");
        };
        assert_eq!(generation, 42);
        assert!(!second_text.is_empty());

        requests.send(EngineRequest::Transcribe(pcm)).unwrap();
        let final_event = events
            .recv_timeout(Duration::from_secs(5))
            .expect("final transcript");
        let EngineEvent::Transcript(final_text) = final_event else {
            panic!("expected final transcript, got {final_event:?}");
        };
        assert!(
            final_text.starts_with(&second_text),
            "partial {second_text:?} should be a prefix of final {final_text:?}"
        );
    }
}
