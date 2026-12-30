//! Global shortcut listener, custom-key capture and preference syncing.

use std::time::{Duration, Instant};

use eframe::egui::{self, Key};
use talk_to_text::shortcut::{self, Listener, ListenerEvent, Preferences, ShortcutBinding};

use super::capture::*;
use super::*;

impl TalkToTextApp {
    pub(super) fn current_preferences(&self) -> Preferences {
        Preferences {
            shortcut: self.shortcut,
            custom_shortcut: self.custom_shortcut,
            realtime_typing: self.realtime_typing,
        }
    }

    pub(super) fn persist_preferences(&mut self) {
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

    pub(super) fn start_hotkey_listener(&mut self, ctx: &egui::Context) {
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

    pub(super) fn retry_hotkey_listener(&mut self, ctx: &egui::Context) {
        self.hotkey_listener = None;
        self.accessibility_trusted = shortcut::is_accessibility_trusted();
        self.hotkey_checked_at = Instant::now();
        self.hotkey_status = HotkeyStatus::NeedsPermission;
        if self.accessibility_trusted {
            self.start_hotkey_listener(ctx);
        }
        ctx.request_repaint();
    }

    pub(super) fn on_hotkey_lost(&mut self) {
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

    pub(super) fn poll_shortcut(&mut self, ctx: &egui::Context) {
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

    pub(super) fn on_hotkey_pressed(&mut self) {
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

    pub(super) fn on_hotkey_released(&mut self) {
        let owned = std::mem::take(&mut self.hotkey_owns_recording);
        if owned && self.recording.is_some() {
            self.stop_and_transcribe();
        }
    }

    pub(super) fn change_shortcut(&mut self, binding: ShortcutBinding, ctx: &egui::Context) {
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

    pub(super) fn set_realtime_typing(&mut self, enabled: bool, ctx: &egui::Context) {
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

    pub(super) fn begin_custom_capture(&mut self, ctx: &egui::Context) {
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

    pub(super) fn cancel_custom_capture(&mut self, ctx: &egui::Context) {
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

    pub(super) fn confirm_custom_capture(&mut self, ctx: &egui::Context) {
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

    pub(super) fn handle_shortcut_capture_events(&mut self, ctx: &egui::Context) {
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
}
