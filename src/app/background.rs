//! Tray menu, floating HUD and window show/hide behaviour.

use eframe::egui::{self, ViewportCommand};
use talk_to_text::shortcut::{self, ShortcutBinding};

use crate::hud::{self, HudMode};
use crate::tray::TrayAction;

use super::theme::*;
use super::widgets::*;
use super::*;

impl TalkToTextApp {
    pub(super) fn show_window(&mut self, ctx: &egui::Context) {
        self.window_visible = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        activate_app();
        ctx.request_repaint();
    }

    pub(super) fn hide_window(&mut self, ctx: &egui::Context) {
        self.window_visible = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    pub(super) fn poll_tray(&mut self, ctx: &egui::Context) {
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

    pub(super) fn tray_status(&self) -> String {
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

    pub(super) fn refresh_tray(&mut self) {
        let status = self.tray_status();
        let preferences = self.current_preferences();
        if let Some(tray) = &mut self.tray {
            tray.refresh(&status, preferences, self.accessibility_trusted);
        }
    }

    /// Drives the floating top-centre HUD. It only appears for shortcut dictation: while the
    /// shortcut is held and while the final suffix is being decoded/inserted after release.
    pub(super) fn update_hud(&mut self) {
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
}
