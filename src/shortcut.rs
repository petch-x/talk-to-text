//! Global hold-to-talk shortcuts, Accessibility checks and automatic text insertion on macOS.
//!
//! The listener is an active `CGEventTap` on the HID stream. It supports three fixed right-side
//! modifier presets and a user-captured custom shortcut (one non-modifier key plus optional
//! modifiers). Only matching trigger events are swallowed; all other keyboard input passes
//! through. Text insertion goes through the pasteboard and a synthetic ⌘V to the frontmost app.

mod binding;
mod listener;
mod prefs;
mod system;

pub use binding::{
    ALL_MODIFIERS, CHORD_MODIFIERS, ChordKey, CustomShortcut, MAX_CHORD_KEYS, MOD_COMMAND,
    MOD_CONTROL, MOD_FN, MOD_OPTION, MOD_SHIFT, ShortcutBinding, ShortcutKey, chord_label,
    keycode_for_token,
};
pub use listener::{Listener, ListenerEvent};
pub use prefs::{Preferences, load_saved_preferences, save_preferences};
pub use system::{
    insert_text, is_accessibility_trusted, open_accessibility_settings, paste_into_frontmost_app,
    prompt_for_accessibility, set_clipboard_text,
};

#[cfg(test)]
mod tests;
