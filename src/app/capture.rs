//! Key events to custom shortcut chords: live preview, validation and Enter/Esc confirmation.

use std::time::Instant;

use eframe::egui::{self, Key};
use talk_to_text::shortcut::{
    self, ChordKey, CustomShortcut, MAX_CHORD_KEYS, MOD_COMMAND, MOD_CONTROL, MOD_FN, MOD_OPTION,
    MOD_SHIFT,
};

pub(super) struct ShortcutCapture {
    pub(super) candidate: Option<CustomShortcut>,
    /// Keys accumulated for the chord being pressed, in press order (for live previews).
    pub(super) chord: Vec<ChordKey>,
    /// Keys from the current chord that are still physically held (used to lock/finalise it).
    pub(super) held: Vec<ChordKey>,
    pub(super) locked: bool,
    pub(super) overflow: bool,
    pub(super) notice: Option<String>,
    pub(super) started_at: Instant,
}

impl ShortcutCapture {
    pub(super) fn preview(&self) -> Option<String> {
        if let Some(candidate) = self.candidate {
            Some(candidate.label())
        } else if !self.chord.is_empty() {
            Some(shortcut::chord_label(&self.chord))
        } else {
            None
        }
    }
}

pub(super) fn modifiers_mask(modifiers: &egui::Modifiers) -> u8 {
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
pub(super) enum CaptureKeyOutcome {
    Updated,
    Confirm,
    Cancel,
}

/// Maps an egui physical `Key` event to a chord key. Modifier keys are first-class chord keys,
/// including Globe/Fn; `Fn` has no egui `Modifiers` flag, so it is taken from its Key event.
pub(super) fn chord_key_from_egui(key: Key) -> Option<ChordKey> {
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

pub(super) const MAX_CHORD_NOTICE: &str = "กดปุ่มพร้อมกันได้สูงสุด 3 ปุ่ม กรุณาปล่อยแล้วลองใหม่";

/// Called once all keys of the just-released chord are up. Validates the complete chord and
/// either locks it as the candidate or shows a precise explanation.
pub(super) fn finalize_capture_chord(capture: &mut ShortcutCapture) {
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
pub(super) fn capture_shortcut_event(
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
pub(super) fn egui_key_token(key: Key) -> Option<&'static str> {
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
