//! Unit tests for the window state machine and shortcut capture.

use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, Key};
use talk_to_text::shortcut::{
    self, ChordKey, CustomShortcut, MOD_COMMAND, MOD_CONTROL, MOD_FN, MOD_OPTION, MOD_SHIFT,
    Preferences, ShortcutBinding,
};

use crate::hud::HudMode;

use super::capture::*;
use super::widgets::*;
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
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/thai-greeting.wav"),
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
