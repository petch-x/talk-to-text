//! Reading and writing the shortcut preferences file.

use std::path::{Path, PathBuf};

use super::binding::{CustomShortcut, ShortcutBinding, ShortcutKey};

// ── Saved preferences ──────────────────────────────────────────────────────────
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Preferences {
    pub shortcut: ShortcutBinding,
    /// Last captured custom key, kept even while a preset is active so it can be reused or edited.
    pub custom_shortcut: Option<CustomShortcut>,
    /// When true, hotkey dictation types stable partial text while the key is held.
    pub realtime_typing: bool,
}

fn settings_path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join("Library/Application Support/talk-to-text")
            .join("settings.txt")
    })
}

pub(super) fn parse_settings(text: &str) -> Preferences {
    let mut shortcut_raw: Option<String> = None;
    let mut custom_shortcut: Option<CustomShortcut> = None;
    let mut realtime_typing = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("shortcut=") {
            shortcut_raw = Some(value.trim().to_owned());
        } else if let Some(value) = line.strip_prefix("custom=") {
            custom_shortcut = CustomShortcut::from_config_value(value);
        } else if let Some(value) = line.strip_prefix("realtime_typing=") {
            match value.trim() {
                "on" | "true" | "1" => realtime_typing = true,
                "off" | "false" | "0" => realtime_typing = false,
                _ => {}
            }
        }
    }
    let shortcut = match shortcut_raw.as_deref() {
        Some("custom") => custom_shortcut
            .map(ShortcutBinding::Custom)
            .unwrap_or_default(),
        Some(id) => ShortcutKey::from_config_id(id)
            .map(ShortcutBinding::Preset)
            .unwrap_or_default(),
        None => ShortcutBinding::default(),
    };
    Preferences {
        shortcut,
        custom_shortcut,
        realtime_typing,
    }
}

pub(super) fn serialise_settings(preferences: Preferences) -> String {
    let mut text = format!("shortcut={}\n", preferences.shortcut.binding_id());
    if let Some(custom) = preferences.custom_shortcut {
        text.push_str(&format!("custom={}\n", custom.config_value()));
    }
    text.push_str(&format!(
        "realtime_typing={}\n",
        if preferences.realtime_typing {
            "on"
        } else {
            "off"
        }
    ));
    text
}

pub fn load_saved_preferences() -> Preferences {
    settings_path()
        .and_then(|path| load_from_path(&path))
        .unwrap_or_default()
}

pub fn save_preferences(preferences: Preferences) -> Result<(), String> {
    let path = settings_path().ok_or_else(|| "ไม่พบโฟลเดอร์ผู้ใช้สำหรับบันทึกการตั้งค่า".to_owned())?;
    save_to_path(&path, preferences)
}

pub(super) fn save_to_path(path: &Path, preferences: Preferences) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("บันทึกการตั้งค่าปุ่มลัดไม่สำเร็จ: {error}"))?;
    }
    std::fs::write(path, serialise_settings(preferences))
        .map_err(|error| format!("บันทึกการตั้งค่าปุ่มลัดไม่สำเร็จ: {error}"))
}

pub(super) fn load_from_path(path: &Path) -> Option<Preferences> {
    std::fs::read_to_string(path)
        .ok()
        .map(|text| parse_settings(&text))
}
