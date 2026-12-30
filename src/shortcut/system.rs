//! Accessibility permission checks and clipboard/⌘V text insertion.

use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use std::thread;
use std::time::Duration;

// ── Accessibility permission ────────────────────────────────────────────────────
/// Whether this process currently has Accessibility permission (needed for the active event tap
/// and for sending ⌘V).
pub fn is_accessibility_trusted() -> bool {
    macos_accessibility_client::accessibility::application_is_trusted()
}

/// Shows the standard macOS accessibility consent alert if the app is not trusted yet.
/// This registers the current app binary in the Accessibility list so the user only has to flip
/// its switch in System Settings.
pub fn prompt_for_accessibility() {
    let _ = macos_accessibility_client::accessibility::application_is_trusted_with_prompt();
}

/// Opens the macOS Accessibility privacy pane. Also asks the OS to register this app in the list.
pub fn open_accessibility_settings() -> Result<(), String> {
    prompt_for_accessibility();
    std::process::Command::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("เปิดการตั้งค่าสิทธิ์ไม่สำเร็จ: {error}"))
}

// ── Text insertion / clipboard ───────────────────────────────────────────────────
fn write_clipboard(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }
    let mut clipboard =
        arboard::Clipboard::new().map_err(|error| format!("เข้าถึงคลิปบอร์ดไม่สำเร็จ: {error}"))?;
    clipboard
        .set_text(text.to_owned())
        .map_err(|error| format!("คัดลอกข้อความลงคลิปบอร์ดไม่สำเร็จ: {error}"))
}

/// Replaces the clipboard with `text` without sending any keystrokes.
pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    write_clipboard(text)
}

/// Places `text` on the clipboard and pastes it into the frontmost app with a synthetic ⌘V.
/// The macOS pasteboard is asynchronous for other processes, hence the short settle delay.
pub fn paste_into_frontmost_app(text: &str) -> Result<(), String> {
    insert_text(text, text)
}

/// Inserts `paste_text` with ⌘V while leaving `clipboard_text` on the pasteboard. Passing an empty
/// `paste_text` only updates the clipboard. Incremental dictation uses this to type stable chunks
/// during speech and finish with the complete transcript on the clipboard.
pub fn insert_text(paste_text: &str, clipboard_text: &str) -> Result<(), String> {
    if paste_text.is_empty() {
        return write_clipboard(clipboard_text);
    }
    if !is_accessibility_trusted() {
        return Err("ยังไม่ได้อนุญาตสิทธิ์ Accessibility จึงพิมพ์ข้อความอัตโนมัติไม่ได้".to_owned());
    }
    write_clipboard(clipboard_text)?;
    thread::sleep(Duration::from_millis(60));

    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|_| "เตรียมส่งปุ่มวางข้อความไม่สำเร็จ".to_owned())?;
    const KEY_V: u16 = 0x09;
    let down = CGEvent::new_keyboard_event(source.clone(), KEY_V, true)
        .map_err(|_| "สร้างเหตุการณ์กดปุ่มวางไม่สำเร็จ".to_owned())?;
    down.set_flags(CGEventFlags::CGEventFlagCommand);
    down.post(CGEventTapLocation::HID);
    thread::sleep(Duration::from_millis(18));
    let up = CGEvent::new_keyboard_event(source, KEY_V, false)
        .map_err(|_| "สร้างเหตุการณ์ปล่อยปุ่มวางไม่สำเร็จ".to_owned())?;
    up.set_flags(CGEventFlags::CGEventFlagCommand);
    up.post(CGEventTapLocation::HID);
    Ok(())
}
