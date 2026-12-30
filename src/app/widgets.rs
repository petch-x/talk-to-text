//! Painted controls and decorations shared by the cards.

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, Id, Layout, Painter, Pos2, Rect, RichText, Role,
    Sense, Shadow, Stroke, StrokeKind, TextureHandle, Ui, WidgetInfo, pos2, vec2,
};

use crate::hud::HudMode;

use super::theme::*;

// ── Painted widgets and decoration ─────────────────────────────────────────────
pub(super) enum PillKind {
    Primary,
    Success,
    Ghost,
    Warning,
}

pub(super) fn pill_button(ui: &mut Ui, label: &str, width: f32, kind: PillKind) -> egui::Response {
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

pub(super) fn draw_ready_badge(ui: &mut Ui, label: &str) {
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

pub(super) fn shortcut_chip(
    ui: &mut Ui,
    label: &str,
    selected: bool,
    enabled: bool,
) -> egui::Response {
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

pub(super) fn toggle_switch(ui: &mut Ui, on: bool, enabled: bool) -> egui::Response {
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

pub(super) fn paint_background(painter: &Painter, rect: Rect) {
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

pub(super) fn paint_card(painter: &Painter, rect: Rect, radius: f32) {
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

pub(super) fn paint_soft_card(painter: &Painter, rect: Rect, radius: f32) {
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

pub(super) fn paint_privacy_pill(painter: &Painter, rect: Rect) {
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

pub(super) fn paint_mic_icon(painter: &Painter, center: Pos2, color: Color32) {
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

pub(super) fn paint_stop_icon(painter: &Painter, center: Pos2, color: Color32) {
    painter.rect_filled(Rect::from_center_size(center, vec2(21.0, 21.0)), 5.5, color);
}

pub(super) fn paint_spinner(painter: &Painter, center: Pos2, color: Color32, time: f32) {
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

pub(super) fn draw_header(ui: &mut Ui, logo: Option<&TextureHandle>) {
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

pub(super) fn draw_footer(ui: &mut Ui) {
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

pub(super) fn format_duration(seconds: f32) -> String {
    let whole = seconds.max(0.0).floor() as u32;
    format!("{:02}:{:02}", whole / 60, whole % 60)
}

/// Chooses the floating HUD state. Manual window recordings never show the HUD because their
/// `pending_auto_insert` is false; only shortcut takes use it.
pub(super) fn hud_mode(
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

pub(super) fn idle_wave(index: usize, bars: usize) -> f32 {
    let x = index as f32 / (bars - 1) as f32;
    let bell = (-((x - 0.5) / 0.25).powi(2)).exp();
    let texture = 0.55 + 0.45 * (index as f32 * 0.91).sin().abs();
    0.12 + 0.52 * bell * texture
}

pub(super) fn busy_wave(index: usize, bars: usize, time: f32) -> f32 {
    let x = index as f32 / (bars - 1) as f32;
    let bell = (-((x - 0.5) / 0.34).powi(2)).exp();
    let travelling = ((x * 9.0 - time * 5.2).sin() * 0.5 + 0.5).powf(1.5);
    0.08 + 0.78 * bell * travelling
}
