//! Card layout for the recorder, shortcut settings, results and error banners.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, Frame, Id, Label, Layout, Margin, Rect, RichText,
    Role, ScrollArea, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use talk_to_text::shortcut::{self, ShortcutBinding, ShortcutKey};

use super::theme::*;
use super::widgets::*;
use super::*;

impl TalkToTextApp {
    pub(super) fn draw_recorder_card(&mut self, ui: &mut Ui, ctx: &egui::Context) {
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

    pub(super) fn draw_error_banner(&self, ui: &mut Ui) {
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

    pub(super) fn draw_shortcut_card(&mut self, ui: &mut Ui, ctx: &egui::Context) {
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

    pub(super) fn draw_result_card(&mut self, ui: &mut Ui, ctx: &egui::Context) {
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
impl TalkToTextApp {
    pub(super) fn draw_engine_error_banner(&self, ui: &mut Ui, message: &str) {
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
