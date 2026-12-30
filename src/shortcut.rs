//! Global hold-to-talk shortcuts, Accessibility checks and automatic text insertion on macOS.
//!
//! The listener is an active `CGEventTap` on the HID stream. It supports three fixed right-side
//! modifier presets and a user-captured custom shortcut (one non-modifier key plus optional
//! modifiers). Only matching trigger events are swallowed; all other keyboard input passes
//! through. Text insertion goes through the pasteboard and a synthetic ⌘V to the frontmost app.

use core_foundation::base::TCFType;
use core_foundation::mach_port::{CFMachPort, CFMachPortRef};
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation, EventField};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::sys::CGEventRef;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

// ── Built-in modifier presets ───────────────────────────────────────────────────
/// Fixed right-side modifier keys that can be used directly as push-to-talk triggers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShortcutKey {
    #[default]
    RightOption,
    RightCommand,
    RightControl,
}

impl ShortcutKey {
    pub const ALL: [Self; 3] = [Self::RightOption, Self::RightCommand, Self::RightControl];

    pub const fn keycode(self) -> u16 {
        match self {
            Self::RightOption => 0x3D,
            Self::RightCommand => 0x36,
            Self::RightControl => 0x3E,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::RightOption => "Option ขวา",
            Self::RightCommand => "Command ขวา",
            Self::RightControl => "Control ขวา",
        }
    }

    pub const fn config_id(self) -> &'static str {
        match self {
            Self::RightOption => "right_option",
            Self::RightCommand => "right_command",
            Self::RightControl => "right_control",
        }
    }

    pub fn from_config_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|key| key.config_id() == id)
    }

    fn from_keycode(code: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|key| key.keycode() == code)
    }
}

// ── Custom shortcut ─────────────────────────────────────────────────────────────
pub const MOD_SHIFT: u8 = 1 << 0;
pub const MOD_CONTROL: u8 = 1 << 1;
pub const MOD_OPTION: u8 = 1 << 2;
pub const MOD_COMMAND: u8 = 1 << 3;
/// Globe / Fn (keycode 63, `kCGEventFlagMaskSecondaryFn`).
pub const MOD_FN: u8 = 1 << 4;
/// Modifiers surfaced by egui's `Modifiers` snapshot (egui has no Fn flag).
pub const ALL_MODIFIERS: u8 = MOD_SHIFT | MOD_CONTROL | MOD_OPTION | MOD_COMMAND;
/// Every key that may take part in a custom chord, including Globe/Fn.
pub const CHORD_MODIFIERS: u8 = ALL_MODIFIERS | MOD_FN;
pub const MAX_CHORD_KEYS: usize = 3;

/// Keys that may be captured in a custom shortcut. The table maps macOS virtual keycodes to
/// stable config tokens and display labels. It covers the ANSI letters/digits/punctuation,
/// function keys F1–F20, navigation/editing keys, Enter/Esc, ISO section, Insert/Help, Clear and
/// the numeric keypad (the keypad is also accepted when editing settings.txt directly).
const KEY_DEFS: &[(u16, &str, &str)] = &[
    (0, "a", "A"),
    (1, "s", "S"),
    (2, "d", "D"),
    (3, "f", "F"),
    (4, "h", "H"),
    (5, "g", "G"),
    (6, "z", "Z"),
    (7, "x", "X"),
    (8, "c", "C"),
    (9, "v", "V"),
    (11, "b", "B"),
    (12, "q", "Q"),
    (13, "w", "W"),
    (14, "e", "E"),
    (15, "r", "R"),
    (16, "y", "Y"),
    (17, "t", "T"),
    (31, "o", "O"),
    (32, "u", "U"),
    (34, "i", "I"),
    (35, "p", "P"),
    (37, "l", "L"),
    (38, "j", "J"),
    (40, "k", "K"),
    (45, "n", "N"),
    (46, "m", "M"),
    (18, "1", "1"),
    (19, "2", "2"),
    (20, "3", "3"),
    (21, "4", "4"),
    (23, "5", "5"),
    (22, "6", "6"),
    (26, "7", "7"),
    (28, "8", "8"),
    (25, "9", "9"),
    (29, "0", "0"),
    (27, "minus", "-"),
    (24, "equals", "="),
    (30, "right_bracket", "]"),
    (33, "left_bracket", "["),
    (42, "backslash", "\\"),
    (41, "semicolon", ";"),
    (39, "quote", "'"),
    (43, "comma", ","),
    (44, "slash", "/"),
    (47, "period", "."),
    (50, "backtick", "`"),
    (49, "space", "Space"),
    (48, "tab", "Tab"),
    (51, "backspace", "Backspace"),
    (36, "enter", "Enter"),
    (53, "escape", "Esc"),
    (117, "forward_delete", "Forward Delete"),
    (115, "home", "Home"),
    (119, "end", "End"),
    (116, "page_up", "Page Up"),
    (121, "page_down", "Page Down"),
    (123, "left", "Left"),
    (124, "right", "Right"),
    (125, "down", "Down"),
    (126, "up", "Up"),
    (122, "f1", "F1"),
    (120, "f2", "F2"),
    (99, "f3", "F3"),
    (118, "f4", "F4"),
    (96, "f5", "F5"),
    (97, "f6", "F6"),
    (98, "f7", "F7"),
    (100, "f8", "F8"),
    (101, "f9", "F9"),
    (109, "f10", "F10"),
    (103, "f11", "F11"),
    (111, "f12", "F12"),
    (105, "f13", "F13"),
    (107, "f14", "F14"),
    (113, "f15", "F15"),
    (106, "f16", "F16"),
    (64, "f17", "F17"),
    (79, "f18", "F18"),
    (80, "f19", "F19"),
    (90, "f20", "F20"),
    (114, "insert", "Insert"),
    (71, "clear", "Clear"),
    (10, "intl_backslash", "ISO \\"),
    (65, "numpad_decimal", "Numpad ."),
    (67, "numpad_multiply", "Numpad *"),
    (69, "numpad_plus", "Numpad +"),
    (75, "numpad_divide", "Numpad /"),
    (76, "numpad_enter", "Numpad Enter"),
    (78, "numpad_minus", "Numpad -"),
    (81, "numpad_equals", "Numpad ="),
    (82, "keypad0", "Keypad 0"),
    (83, "keypad1", "Keypad 1"),
    (84, "keypad2", "Keypad 2"),
    (85, "keypad3", "Keypad 3"),
    (86, "keypad4", "Keypad 4"),
    (87, "keypad5", "Keypad 5"),
    (88, "keypad6", "Keypad 6"),
    (89, "keypad7", "Keypad 7"),
    (91, "keypad8", "Keypad 8"),
    (92, "keypad9", "Keypad 9"),
];

/// Function and navigation keys that are safe to reserve as a single-key shortcut without a
/// modifier. Printable keys (letters, digits, punctuation, Space, Tab, Backspace, Enter, Esc)
/// need at least one other key in the chord so a custom shortcut cannot silently steal typing.
const NO_MODIFIER_NEEDED: &[u16] = &[
    122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90,
    117, 115, 119, 116, 121, 123, 124, 125, 126, 114,
];

pub fn keycode_for_token(token: &str) -> Option<u16> {
    KEY_DEFS
        .iter()
        .find(|(_, name, _)| name.eq_ignore_ascii_case(token))
        .map(|(code, _, _)| *code)
}

fn token_for_keycode(keycode: u16) -> Option<&'static str> {
    KEY_DEFS
        .iter()
        .find(|(code, _, _)| *code == keycode)
        .map(|(_, token, _)| *token)
}

fn label_for_keycode(keycode: u16) -> Option<&'static str> {
    KEY_DEFS
        .iter()
        .find(|(code, _, _)| *code == keycode)
        .map(|(_, _, label)| *label)
}

/// One physical key taking part in a custom chord: a modifier class (Command/Control/Option/
/// Shift/Globe-Fn) or a non-modifier virtual keycode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChordKey {
    Modifier(u8),
    Key(u16),
}

impl ChordKey {
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Modifier(MOD_COMMAND) => Some("Command"),
            Self::Modifier(MOD_CONTROL) => Some("Control"),
            Self::Modifier(MOD_OPTION) => Some("Option"),
            Self::Modifier(MOD_SHIFT) => Some("Shift"),
            Self::Modifier(MOD_FN) => Some("Fn"),
            Self::Modifier(_) => None,
            Self::Key(code) => label_for_keycode(code),
        }
    }

    fn config_token(self) -> Option<&'static str> {
        match self {
            Self::Modifier(MOD_COMMAND) => Some("command"),
            Self::Modifier(MOD_CONTROL) => Some("control"),
            Self::Modifier(MOD_OPTION) => Some("option"),
            Self::Modifier(MOD_SHIFT) => Some("shift"),
            Self::Modifier(MOD_FN) => Some("fn"),
            Self::Modifier(_) => None,
            Self::Key(code) => token_for_keycode(code),
        }
    }

    pub fn is_modifier(self) -> bool {
        matches!(self, Self::Modifier(_))
    }

    fn is_valid(self) -> bool {
        match self {
            Self::Modifier(bit) => bit.count_ones() == 1 && bit & CHORD_MODIFIERS != 0,
            Self::Key(code) => label_for_keycode(code).is_some(),
        }
    }

    /// Canonical ordering used for labels/config so equivalent chords compare equal regardless
    /// of the order in which their keys were pressed. Command first matches how people write
    /// shortcuts such as Command + Shift + T.
    fn rank(self) -> u16 {
        match self {
            Self::Modifier(bit) => match bit {
                MOD_COMMAND => 0,
                MOD_CONTROL => 1,
                MOD_OPTION => 2,
                MOD_SHIFT => 3,
                MOD_FN => 4,
                _ => 5,
            },
            Self::Key(code) => 100 + code,
        }
    }
}

/// Formats a chord in press order (used for live capture previews).
pub fn chord_label(keys: &[ChordKey]) -> String {
    keys.iter()
        .filter_map(|key| key.label())
        .collect::<Vec<_>>()
        .join(" + ")
}

/// A custom chord of 1–3 keys, e.g. `F8`, `Option + Space`, `Command + Shift + T` or
/// `Fn + Space`. Modifier keys are first-class chord keys and count toward the three-key limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomShortcut {
    keys: [ChordKey; MAX_CHORD_KEYS],
    len: u8,
}

impl CustomShortcut {
    /// Builds a chord from the pressed keys. Press order is irrelevant; keys are normalised to
    /// canonical order and duplicates are rejected. A lone Command/Control/Option/Shift is not a
    /// valid custom chord (the right-side presets cover those). Fn/Globe may be used alone or as
    /// part of any chord up to three keys.
    pub fn from_keys(keys: &[ChordKey]) -> Option<Self> {
        if keys.is_empty() || keys.len() > MAX_CHORD_KEYS {
            return None;
        }
        let mut unique: Vec<ChordKey> = Vec::with_capacity(keys.len());
        for &key in keys {
            if !key.is_valid() || unique.contains(&key) {
                return None;
            }
            unique.push(key);
        }
        if unique.len() == 1 && matches!(unique[0], ChordKey::Modifier(bit) if bit != MOD_FN) {
            return None;
        }
        unique.sort_by_key(|key| key.rank());
        let mut slots = [ChordKey::Key(0); MAX_CHORD_KEYS];
        for (slot, key) in slots.iter_mut().zip(unique.iter()) {
            *slot = *key;
        }
        Some(Self {
            keys: slots,
            len: unique.len() as u8,
        })
    }

    pub fn keys(&self) -> &[ChordKey] {
        &self.keys[..usize::from(self.len)]
    }

    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn label(self) -> String {
        chord_label(self.keys())
    }

    /// Stable config representation, e.g. `option+space`, `f8` or `command+shift+t`.
    pub fn config_value(self) -> String {
        self.keys()
            .iter()
            .filter_map(|key| key.config_token())
            .collect::<Vec<_>>()
            .join("+")
    }

    pub fn from_config_value(value: &str) -> Option<Self> {
        let mut keys = Vec::new();
        for part in value.trim().to_ascii_lowercase().split('+') {
            let key = match part {
                "shift" => ChordKey::Modifier(MOD_SHIFT),
                "control" | "ctrl" => ChordKey::Modifier(MOD_CONTROL),
                "option" | "opt" | "alt" => ChordKey::Modifier(MOD_OPTION),
                "command" | "cmd" => ChordKey::Modifier(MOD_COMMAND),
                "fn" | "globe" => ChordKey::Modifier(MOD_FN),
                other => ChordKey::Key(keycode_for_token(other)?),
            };
            if keys.len() >= MAX_CHORD_KEYS || keys.contains(&key) {
                return None;
            }
            keys.push(key);
        }
        Self::from_keys(&keys)
    }

    /// ⌘V is generated internally to insert text, so it must never be the global trigger.
    /// Any other chord containing V (e.g. Command + Shift + V) is fine.
    pub fn is_reserved_paste(self) -> bool {
        self.len() == 2
            && self.keys().contains(&ChordKey::Modifier(MOD_COMMAND))
            && self.keys().contains(&ChordKey::Key(0x09))
    }

    /// A lone Command/Control/Option/Shift would hijack a whole modifier key; presets exist for
    /// right-side modifiers. Fn/Globe alone is allowed because it is rarely used for typing.
    pub fn is_bare_modifier(self) -> bool {
        self.len() == 1 && matches!(self.keys()[0], ChordKey::Modifier(bit) if bit != MOD_FN)
    }

    /// True for a lone printable/typing key, which must not be reserved globally. Multi-key
    /// chords (including two printable keys such as K + C) are allowed by the chord matcher.
    pub fn is_printable_without_modifier(self) -> bool {
        self.len() == 1
            && matches!(self.keys()[0], ChordKey::Key(code) if !NO_MODIFIER_NEEDED.contains(&code))
    }

    fn encoded_key(self, index: usize) -> u16 {
        match self.keys()[index] {
            ChordKey::Modifier(bit) => 0x8000 | (bit.trailing_zeros() as u16),
            ChordKey::Key(code) => code,
        }
    }
}

/// The active push-to-talk trigger: a right-side modifier preset or a captured custom key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutBinding {
    Preset(ShortcutKey),
    Custom(CustomShortcut),
}

impl Default for ShortcutBinding {
    fn default() -> Self {
        Self::Preset(ShortcutKey::RightOption)
    }
}

impl ShortcutBinding {
    pub fn label(self) -> String {
        match self {
            Self::Preset(key) => key.label().to_owned(),
            Self::Custom(custom) => custom.label(),
        }
    }

    pub fn binding_id(self) -> &'static str {
        match self {
            Self::Preset(key) => key.config_id(),
            Self::Custom(_) => "custom",
        }
    }

    /// Compact encoding shared with the event-tap thread via an atomic. Zero means "disabled"
    /// (used while the custom-key capture UI is waiting for input).
    pub fn encode(self) -> u64 {
        match self {
            Self::Preset(key) => 1 | ((key.keycode() as u64) << 8),
            Self::Custom(custom) => {
                let mut raw = 2_u64 | ((custom.len() as u64) << 56);
                for index in 0..custom.len() {
                    raw |= (custom.encoded_key(index) as u64) << (8 + 16 * index);
                }
                raw
            }
        }
    }

    pub fn decode(raw: u64) -> Option<Self> {
        match raw & 0xFF {
            1 => ShortcutKey::from_keycode(((raw >> 8) & 0xFFFF) as u16).map(Self::Preset),
            2 => {
                let len = ((raw >> 56) & 0xFF) as usize;
                if !(1..=MAX_CHORD_KEYS).contains(&len) {
                    return None;
                }
                let mut keys = [ChordKey::Key(0); MAX_CHORD_KEYS];
                for (index, slot) in keys.iter_mut().enumerate().take(len) {
                    let encoded = ((raw >> (8 + 16 * index)) & 0xFFFF) as u16;
                    *slot = if encoded & 0x8000 != 0 {
                        let bit = 1_u8.checked_shl(u32::from(encoded & 0x7FFF))?;
                        ChordKey::Modifier(bit)
                    } else {
                        ChordKey::Key(encoded)
                    };
                }
                CustomShortcut::from_keys(&keys[..len]).map(Self::Custom)
            }
            _ => None,
        }
    }
}

// ── Listener thread and event-tap state machine ────────────────────────────────
/// Messages produced by the global listener thread.
#[derive(Debug)]
pub enum ListenerEvent {
    Ready,
    Failed(String),
    Pressed,
    Released,
    /// Raw Globe/Fn transition observed by the event tap while the capture UI is open. winit's
    /// macOS backend drops Fn flags changes, so this is how Fn/Globe becomes capturable.
    Fn {
        pressed: bool,
    },
}

/// Owns a running event-tap thread and lets the UI change or temporarily disable the trigger.
pub struct Listener {
    events: Receiver<ListenerEvent>,
    binding: Arc<AtomicU64>,
    capturing: Arc<AtomicBool>,
    pub(crate) _wake: Arc<dyn Fn() + Send + Sync>,
}

impl Listener {
    /// Starts listening for `binding`. `wake` is called from the event-tap thread whenever an
    /// event is queued, so a hidden GUI can request a repaint and process it in `App::logic`.
    pub fn spawn(binding: ShortcutBinding, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, events) = mpsc::channel();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let shared_binding = Arc::new(AtomicU64::new(binding.encode()));
        let worker_binding = Arc::clone(&shared_binding);
        let capturing = Arc::new(AtomicBool::new(false));
        let worker_capturing = Arc::clone(&capturing);
        let worker_wake = Arc::clone(&wake);
        let worker_tx = tx.clone();
        let spawned = thread::Builder::new()
            .name("talk-to-text-hotkey".to_owned())
            .spawn(move || {
                let error_tx = worker_tx.clone();
                let error_wake = Arc::clone(&worker_wake);
                if let Err(message) =
                    run_event_tap(worker_binding, worker_capturing, worker_tx, worker_wake)
                {
                    let _ = error_tx.send(ListenerEvent::Failed(message));
                    error_wake();
                }
            });
        if let Err(error) = spawned {
            let _ = tx.send(ListenerEvent::Failed(format!(
                "เริ่มตัวดักปุ่มลัดไม่สำเร็จ: {error}"
            )));
            wake();
        }
        Self {
            events,
            binding: shared_binding,
            capturing,
            _wake: wake,
        }
    }

    pub fn set_binding(&self, binding: Option<ShortcutBinding>) {
        self.binding.store(
            binding.map(ShortcutBinding::encode).unwrap_or(0),
            Ordering::Relaxed,
        );
    }

    /// While true, the event tap only reports raw Globe/Fn transitions and lets every key pass
    /// through so the capture box can observe Fn even though winit drops its flagsChanged events.
    pub fn set_capture_mode(&self, active: bool) {
        self.capturing.store(active, Ordering::Relaxed);
    }

    pub fn try_recv(&self) -> Result<ListenerEvent, mpsc::TryRecvError> {
        self.events.try_recv()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyEventKind {
    KeyDown,
    KeyUp,
    FlagsChanged,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HotkeyAction {
    None,
    Pressed,
    Released,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveHotkey {
    Disabled,
    Preset(ShortcutKey),
    Custom(CustomShortcut),
}

impl From<Option<ShortcutBinding>> for ActiveHotkey {
    fn from(binding: Option<ShortcutBinding>) -> Self {
        match binding {
            None => Self::Disabled,
            Some(ShortcutBinding::Preset(key)) => Self::Preset(key),
            Some(ShortcutBinding::Custom(custom)) => Self::Custom(custom),
        }
    }
}

/// Pure state machine behind the event-tap callback, kept separate so it can be unit tested.
struct HotkeyLogic {
    active: ActiveHotkey,
    pressed: bool,
    /// Non-modifier chord keys whose keyDown we swallowed and whose keyUp/repeats must still be
    /// swallowed even if the chord was already released by letting go of a modifier first.
    swallowed_keys: [u16; MAX_CHORD_KEYS],
    swallowed_len: usize,
    /// Bitmask of currently held required non-modifier keys for the active/armed custom chord.
    chord_keys_down: u128,
    /// After a modifier-only chord is released by an extra modifier, require its required
    /// modifiers to be fully released before it can fire again.
    latched_modifier_chord: bool,
}

impl HotkeyLogic {
    fn new(binding: Option<ShortcutBinding>) -> Self {
        Self {
            active: binding.into(),
            pressed: false,
            swallowed_keys: [0; MAX_CHORD_KEYS],
            swallowed_len: 0,
            chord_keys_down: 0,
            latched_modifier_chord: false,
        }
    }

    /// Applies a changed selection/disable; emits a release if a trigger was held.
    fn sync_binding(&mut self, binding: Option<ShortcutBinding>) -> HotkeyAction {
        let next: ActiveHotkey = binding.into();
        if next == self.active {
            return HotkeyAction::None;
        }
        let was_pressed = std::mem::take(&mut self.pressed);
        self.clear_chord_state();
        self.active = next;
        if was_pressed {
            HotkeyAction::Released
        } else {
            HotkeyAction::None
        }
    }

    fn clear_chord_state(&mut self) {
        self.swallowed_len = 0;
        self.chord_keys_down = 0;
        self.latched_modifier_chord = false;
    }

    fn swallowed_position(&self, keycode: u16) -> Option<usize> {
        self.swallowed_keys[..self.swallowed_len]
            .iter()
            .position(|&key| key == keycode)
    }

    fn remember_swallowed(&mut self, keycode: u16) {
        if self.swallowed_position(keycode).is_none() && self.swallowed_len < MAX_CHORD_KEYS {
            self.swallowed_keys[self.swallowed_len] = keycode;
            self.swallowed_len += 1;
        }
    }

    fn forget_swallowed(&mut self, keycode: u16) -> bool {
        let Some(position) = self.swallowed_position(keycode) else {
            return false;
        };
        for index in position..self.swallowed_len - 1 {
            self.swallowed_keys[index] = self.swallowed_keys[index + 1];
        }
        self.swallowed_len -= 1;
        true
    }

    /// `modifiers` is the masked hardware modifier state (Shift/Control/Option/Command/Fn bits).
    /// Returns the action to emit and whether the event must be swallowed.
    fn handle(
        &mut self,
        kind: KeyEventKind,
        keycode: u16,
        repeat: bool,
        modifiers: u8,
    ) -> (HotkeyAction, bool) {
        match self.active {
            ActiveHotkey::Disabled => (HotkeyAction::None, false),
            ActiveHotkey::Preset(key) => {
                if kind == KeyEventKind::FlagsChanged && keycode == key.keycode() {
                    let action = if self.pressed {
                        self.pressed = false;
                        HotkeyAction::Released
                    } else {
                        self.pressed = true;
                        HotkeyAction::Pressed
                    };
                    (action, true)
                } else {
                    (HotkeyAction::None, false)
                }
            }
            ActiveHotkey::Custom(custom) => {
                self.handle_custom(custom, kind, keycode, repeat, modifiers)
            }
        }
    }

    fn handle_custom(
        &mut self,
        custom: CustomShortcut,
        kind: KeyEventKind,
        keycode: u16,
        repeat: bool,
        modifiers: u8,
    ) -> (HotkeyAction, bool) {
        let mut required_modifiers = 0_u8;
        let mut required_keys_mask = 0_u128;
        let mut required_key_count = 0_usize;
        for &key in custom.keys() {
            match key {
                ChordKey::Modifier(bit) => required_modifiers |= bit,
                ChordKey::Key(code) => {
                    required_keys_mask |= 1_u128 << u32::from(code);
                    required_key_count += 1;
                }
            }
        }
        let key_bit = if keycode < 128 {
            1_u128 << u32::from(keycode)
        } else {
            0
        };
        let is_required_key = required_keys_mask & key_bit != 0;
        // Exact modifier matching: Option+Space must not also fire for Shift+Option+Space or for
        // Command+Option+Space. Fn is tracked just like the four standard modifiers.
        let tracked = modifiers & CHORD_MODIFIERS;
        let modifiers_match = tracked == required_modifiers;

        // Every custom chord that uses Fn/Globe consumes the Fn key's own flags events, so the
        // system does not also open the Globe/emoji action while pressing the shortcut. Because
        // the system never sees this Fn press, there is no stuck-modifier risk.
        let uses_fn = required_modifiers & MOD_FN != 0;
        let mut swallow = uses_fn && keycode == 0x3F;
        match kind {
            KeyEventKind::KeyDown => {
                if repeat {
                    // Keep swallowing auto-repeats of a key whose initial press we consumed.
                    return (
                        HotkeyAction::None,
                        is_required_key && self.swallowed_position(keycode).is_some(),
                    );
                }
                if is_required_key && self.swallowed_position(keycode).is_some() {
                    return (HotkeyAction::None, true);
                }
                if is_required_key && modifiers_match {
                    self.remember_swallowed(keycode);
                    self.chord_keys_down |= key_bit;
                    swallow = true;
                }
            }
            KeyEventKind::KeyUp => {
                if self.forget_swallowed(keycode) {
                    swallow = true;
                }
                if is_required_key {
                    self.chord_keys_down &= !key_bit;
                }
            }
            KeyEventKind::FlagsChanged => {}
            KeyEventKind::Other => return (HotkeyAction::None, false),
        }

        let all_required_keys_down = required_key_count == 0
            || (self.chord_keys_down & required_keys_mask) == required_keys_mask;
        let chord_complete = modifiers_match && all_required_keys_down;

        if self.pressed {
            if !chord_complete {
                self.pressed = false;
                self.chord_keys_down = 0;
                if required_key_count == 0 {
                    // Modifier-only chord released because a modifier changed: don't re-fire
                    // until the required modifiers have all been let go. If a required modifier
                    // itself was released (normal completion), the chord is immediately re-armed.
                    self.latched_modifier_chord =
                        tracked & required_modifiers == required_modifiers;
                }
                return (HotkeyAction::Released, swallow);
            }
            return (HotkeyAction::None, swallow);
        }

        if required_key_count == 0 {
            // Modifier-only chord, e.g. Command + Shift or Fn + Command.
            if tracked & required_modifiers != required_modifiers {
                self.latched_modifier_chord = false;
            }
            if !self.latched_modifier_chord && modifiers_match {
                self.pressed = true;
                return (HotkeyAction::Pressed, swallow);
            }
            return (HotkeyAction::None, swallow);
        }

        if chord_complete && self.chord_keys_down != 0 {
            self.pressed = true;
            (HotkeyAction::Pressed, swallow)
        } else {
            (HotkeyAction::None, swallow)
        }
    }

    fn reset(&mut self) -> HotkeyAction {
        self.clear_chord_state();
        if std::mem::take(&mut self.pressed) {
            HotkeyAction::Released
        } else {
            HotkeyAction::None
        }
    }
}

fn modifiers_from_cg(flags: u64) -> u8 {
    let mut result = 0;
    if flags & 0x0002_0000 != 0 {
        result |= MOD_SHIFT;
    }
    if flags & 0x0004_0000 != 0 {
        result |= MOD_CONTROL;
    }
    if flags & 0x0008_0000 != 0 {
        result |= MOD_OPTION;
    }
    if flags & 0x0010_0000 != 0 {
        result |= MOD_COMMAND;
    }
    // kCGEventFlagMaskSecondaryFn: Globe/Fn (keycode 63) is a modifier class in custom chords.
    if flags & 0x0080_0000 != 0 {
        result |= MOD_FN;
    }
    result
}

// Raw symbols used by the event tap. `core-graphics` 0.23 exposes CGEvent but not a way for a
// callback to return NULL (suppress an event), which a push-to-talk hotkey must do for its key.
type EventTapCallback = unsafe extern "C" fn(
    proxy: *mut c_void,
    event_type: u32,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: EventTapCallback,
        user_info: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    fn CGEventGetFlags(event: CGEventRef) -> u64;
}

const EVENT_KEY_DOWN: u32 = 10;
const EVENT_KEY_UP: u32 = 11;

struct CallbackState {
    binding: Arc<AtomicU64>,
    capturing: Arc<AtomicBool>,
    fn_down: bool,
    events: Sender<ListenerEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
    logic: HotkeyLogic,
    tap: CFMachPortRef,
}

fn run_event_tap(
    binding: Arc<AtomicU64>,
    capturing: Arc<AtomicBool>,
    events: Sender<ListenerEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> Result<(), String> {
    let initial = ShortcutBinding::decode(binding.load(Ordering::Relaxed));
    let state = Box::new(CallbackState {
        binding,
        capturing,
        fn_down: false,
        events: events.clone(),
        wake: wake.clone(),
        logic: HotkeyLogic::new(initial),
        tap: ptr::null_mut(),
    });
    let state_ptr = Box::into_raw(state);
    // keyDown | keyUp | flagsChanged, all delivered at the HID level.
    let mask = (1_u64 << EVENT_KEY_DOWN) | (1_u64 << EVENT_KEY_UP) | (1_u64 << 12);
    let tap_ref = unsafe {
        CGEventTapCreate(
            0, // kCGHIDEventTap
            0, // kCGHeadInsertEventTap
            0, // kCGEventTapOptionDefault (active: may swallow events)
            mask,
            event_tap_callback,
            state_ptr.cast(),
        )
    };
    if tap_ref.is_null() {
        unsafe {
            drop(Box::from_raw(state_ptr));
        }
        return Err("สร้างตัวดักปุ่มลัดไม่สำเร็จ กรุณาอนุญาตสิทธิ์ Accessibility ให้แอปนี้".to_owned());
    }
    unsafe {
        (*state_ptr).tap = tap_ref;
    }

    let port = unsafe { CFMachPort::wrap_under_create_rule(tap_ref) };
    let Ok(source) = port.create_runloop_source(0) else {
        return Err("สร้าง event source ของปุ่มลัดไม่สำเร็จ".to_owned());
    };
    let run_loop = CFRunLoop::get_current();
    let common_modes = unsafe { kCFRunLoopCommonModes };
    run_loop.add_source(&source, common_modes);
    unsafe {
        CGEventTapEnable(tap_ref, true);
    }

    let _ = events.send(ListenerEvent::Ready);
    wake();
    CFRunLoop::run_current();
    Ok(())
}

fn emit(state: &CallbackState, action: HotkeyAction) {
    let event = match action {
        HotkeyAction::Pressed => ListenerEvent::Pressed,
        HotkeyAction::Released => ListenerEvent::Released,
        HotkeyAction::None => return,
    };
    let _ = state.events.send(event);
    (state.wake)();
}

unsafe extern "C" fn event_tap_callback(
    _proxy: *mut c_void,
    event_type: u32,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef {
    if event.is_null() || user_info.is_null() {
        return event;
    }
    let state = unsafe { &mut *user_info.cast::<CallbackState>() };

    if state.capturing.load(Ordering::Relaxed) {
        // Forward only Globe/Fn (keycode 0x3F) transitions to the capture UI. winit ignores Fn
        // in flagsChanged, so without this the Fn key could never be captured. All events pass
        // through untouched while the capture box is open.
        if event_type == EVENT_KEY_DOWN || event_type == EVENT_KEY_UP || event_type == 12 {
            let keycode =
                unsafe { CGEventGetIntegerValueField(event, EventField::KEYBOARD_EVENT_KEYCODE) }
                    as u16;
            if keycode == 0x3F {
                let pressed = match event_type {
                    EVENT_KEY_DOWN => true,
                    EVENT_KEY_UP => false,
                    _ => (unsafe { CGEventGetFlags(event) } & 0x0080_0000) != 0,
                };
                if pressed != state.fn_down {
                    state.fn_down = pressed;
                    let _ = state.events.send(ListenerEvent::Fn { pressed });
                    (state.wake)();
                }
            }
        }
        return event;
    }

    // Pick up shortcut changes and temporary disabling while the capture UI is open.
    let configured = ShortcutBinding::decode(state.binding.load(Ordering::Relaxed));
    let changed = state.logic.sync_binding(configured);
    emit(state, changed);

    if event_type == 0xFFFF_FFFE || event_type == 0xFFFF_FFFF {
        // kCGEventTapDisabledByTimeout / kCGEventTapDisabledByUserInput: re-arm and make sure a
        // missing key-up cannot leave the app recording forever.
        unsafe {
            CGEventTapEnable(state.tap, true);
        }
        let released = state.logic.reset();
        emit(state, released);
        return event;
    }

    let kind = match event_type {
        EVENT_KEY_DOWN => KeyEventKind::KeyDown,
        EVENT_KEY_UP => KeyEventKind::KeyUp,
        12 => KeyEventKind::FlagsChanged,
        _ => KeyEventKind::Other,
    };
    let keycode =
        unsafe { CGEventGetIntegerValueField(event, EventField::KEYBOARD_EVENT_KEYCODE) } as u16;
    let repeat = if kind == KeyEventKind::KeyDown {
        let autorepeat =
            unsafe { CGEventGetIntegerValueField(event, EventField::KEYBOARD_EVENT_AUTOREPEAT) };
        autorepeat != 0
    } else {
        false
    };
    let mut modifiers = modifiers_from_cg(unsafe { CGEventGetFlags(event) });
    // Globe/Fn (virtual keycode 63) can arrive as flagsChanged on Apple keyboards or as an
    // ordinary keyDown/keyUp on some external keyboards. Normalise all three to MOD_FN so solo
    // Fn and chords such as Fn + Space work on either kind of hardware.
    if keycode == 0x3F {
        match kind {
            KeyEventKind::KeyDown => modifiers |= MOD_FN,
            KeyEventKind::KeyUp => modifiers &= !MOD_FN,
            _ => {}
        }
    }
    let (action, swallow) = state.logic.handle(kind, keycode, repeat, modifiers);
    emit(state, action);
    if swallow { ptr::null_mut() } else { event }
}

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

fn parse_settings(text: &str) -> Preferences {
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

fn serialise_settings(preferences: Preferences) -> String {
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

fn save_to_path(path: &Path, preferences: Preferences) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("บันทึกการตั้งค่าปุ่มลัดไม่สำเร็จ: {error}"))?;
    }
    std::fs::write(path, serialise_settings(preferences))
        .map_err(|error| format!("บันทึกการตั้งค่าปุ่มลัดไม่สำเร็จ: {error}"))
}

fn load_from_path(path: &Path) -> Option<Preferences> {
    std::fs::read_to_string(path)
        .ok()
        .map(|text| parse_settings(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(value: &str) -> CustomShortcut {
        CustomShortcut::from_config_value(value).expect("valid custom shortcut")
    }

    #[test]
    fn modifier_preset_toggles_on_flags_changed_and_swallows_only_its_key() {
        let mut logic = HotkeyLogic::new(Some(ShortcutBinding::Preset(ShortcutKey::RightOption)));
        let code = ShortcutKey::RightOption.keycode();
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, code, false, MOD_OPTION),
            (HotkeyAction::Pressed, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, code, false, 0),
            (HotkeyAction::Released, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, 0x3B, false, MOD_CONTROL),
            (HotkeyAction::None, false)
        );
    }

    #[test]
    fn custom_combo_triggers_with_exact_modifiers_and_swallows_its_key() {
        let binding = ShortcutBinding::Custom(custom("option+space"));
        let mut logic = HotkeyLogic::new(Some(binding));
        let space = 49;
        // Space without Option is ordinary typing.
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, space, false, 0),
            (HotkeyAction::None, false)
        );
        // Shift+Option+Space is a different shortcut.
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, space, false, MOD_OPTION | MOD_SHIFT),
            (HotkeyAction::None, false)
        );
        // Exact Option+Space starts recording and swallows press, repeat and release.
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, space, false, MOD_OPTION),
            (HotkeyAction::Pressed, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, space, true, MOD_OPTION),
            (HotkeyAction::None, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyUp, space, false, MOD_OPTION),
            (HotkeyAction::Released, true)
        );
        // A stray extra key-up after release is no longer swallowed.
        assert_eq!(
            logic.handle(KeyEventKind::KeyUp, space, false, MOD_OPTION),
            (HotkeyAction::None, false)
        );
    }

    #[test]
    fn releasing_a_required_modifier_stops_a_held_custom_combo() {
        let binding = ShortcutBinding::Custom(custom("control+shift+d"));
        let mut logic = HotkeyLogic::new(Some(binding));
        let d = 2;
        let required = MOD_CONTROL | MOD_SHIFT;
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, d, false, required),
            (HotkeyAction::Pressed, true)
        );
        // Shift released first: emit Released and let the modifier flags event through.
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, 0x38, false, MOD_CONTROL),
            (HotkeyAction::Released, false)
        );
        // Subsequent repeats and the final key-up of D stay swallowed.
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, d, true, MOD_CONTROL),
            (HotkeyAction::None, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyUp, d, false, MOD_CONTROL),
            (HotkeyAction::None, true)
        );
        // Now the custom shortcut can be triggered again.
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, d, false, required),
            (HotkeyAction::Pressed, true)
        );
    }

    #[test]
    fn function_key_custom_shortcut_works_without_modifiers_and_other_keys_pass() {
        let mut logic = HotkeyLogic::new(Some(ShortcutBinding::Custom(custom("f8"))));
        let f8 = 100;
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, f8, false, 0),
            (HotkeyAction::Pressed, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, f8, true, 0),
            (HotkeyAction::None, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyUp, f8, false, 0),
            (HotkeyAction::Released, true)
        );
        // Command+V (the paste we synthesize) never triggers a bare-key custom shortcut.
    }

    #[test]
    fn command_v_is_never_offered_as_a_trigger_and_printable_bare_keys_are_rejected() {
        let paste = custom("command+v");
        assert!(paste.is_reserved_paste());
        assert!(!custom("option+v").is_reserved_paste());
        assert!(!custom("command+shift+v").is_reserved_paste());

        assert!(custom("space").is_printable_without_modifier());
        assert!(custom("d").is_printable_without_modifier());
        assert_eq!(custom("option+space").len(), 2);
        assert!(!custom("option+space").is_printable_without_modifier());
        assert!(!custom("f8").is_printable_without_modifier());
        assert!(!custom("command+backspace").is_printable_without_modifier());
        assert!(!custom("command+shift+t").is_reserved_paste());
        assert!(custom("command+shift+v").len() == 3);
        assert!(custom("option+v").len() == 2);
        assert!(!custom("fn").is_bare_modifier());
        assert!(CustomShortcut::from_config_value("option").is_none());
        assert!(CustomShortcut::from_config_value("command").is_none());
        assert!(CustomShortcut::from_config_value("option+space+d").is_some());
        assert!(CustomShortcut::from_config_value("option+space+d+f").is_none());
        assert!(CustomShortcut::from_config_value("option+space+space").is_none());
        assert!(CustomShortcut::from_config_value("hyper+space").is_none());
        assert!(CustomShortcut::from_keys(&[ChordKey::Key(0xFFFF)]).is_none());
        assert!(CustomShortcut::from_keys(&[]).is_none());
        // Four keys are rejected even when all of them are valid.
        assert!(CustomShortcut::from_config_value("command+shift+option+t").is_none());
    }

    #[test]
    fn three_key_chord_triggers_only_when_complete_and_allows_staggered_release() {
        let mut logic = HotkeyLogic::new(Some(ShortcutBinding::Custom(custom("command+shift+t"))));
        let (command, shift, t) = (MOD_COMMAND, MOD_SHIFT, 17);
        // Command and Shift alone are only a prefix: the chord is not complete yet.
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, 0x37, false, command),
            (HotkeyAction::None, false)
        );
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, 0x38, false, command | shift),
            (HotkeyAction::None, false)
        );
        // T without the complete modifier set is ordinary typing / a different shortcut.
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, t, false, command),
            (HotkeyAction::None, false)
        );
        assert_eq!(
            logic.handle(
                KeyEventKind::KeyDown,
                t,
                false,
                command | shift | MOD_OPTION
            ),
            (HotkeyAction::None, false)
        );
        // Exact Command + Shift + T starts recording and consumes the T key.
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, t, false, command | shift),
            (HotkeyAction::Pressed, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, t, true, command | shift),
            (HotkeyAction::None, true)
        );
        // Releasing T first stops; Command and Shift still pass through.
        assert_eq!(
            logic.handle(KeyEventKind::KeyUp, t, false, command | shift),
            (HotkeyAction::Released, true)
        );
        // A fresh press works again.
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, t, false, command | shift),
            (HotkeyAction::Pressed, true)
        );
        // Releasing Command first also stops, while the swallowed T stays swallowed until key-up.
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, 0x37, false, shift),
            (HotkeyAction::Released, false)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, t, true, shift),
            (HotkeyAction::None, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyUp, t, false, shift),
            (HotkeyAction::None, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, t, false, command | shift),
            (HotkeyAction::Pressed, true)
        );
    }

    #[test]
    fn fn_key_works_alone_and_in_chords_without_sticking() {
        // Fn/Globe alone is a valid push-to-talk trigger and consumes its own flags events.
        let mut solo = HotkeyLogic::new(Some(ShortcutBinding::Custom(custom("fn"))));
        assert_eq!(
            solo.handle(KeyEventKind::FlagsChanged, 0x3F, false, MOD_FN),
            (HotkeyAction::Pressed, true)
        );
        assert_eq!(
            solo.handle(KeyEventKind::FlagsChanged, 0x3F, false, 0),
            (HotkeyAction::Released, true)
        );
        // Some external keyboards send Fn as keyDown/keyUp instead of flagsChanged.
        assert_eq!(
            solo.handle(KeyEventKind::KeyDown, 0x3F, false, MOD_FN),
            (HotkeyAction::Pressed, true)
        );
        assert_eq!(
            solo.handle(KeyEventKind::KeyUp, 0x3F, false, 0),
            (HotkeyAction::Released, true)
        );

        // Fn + Space: Fn flags pass through; Space press/up are swallowed.
        let mut logic = HotkeyLogic::new(Some(ShortcutBinding::Custom(custom("fn+space"))));
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, 0x3F, false, MOD_FN),
            (HotkeyAction::None, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, 49, false, MOD_FN),
            (HotkeyAction::Pressed, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, 49, true, MOD_FN),
            (HotkeyAction::None, true)
        );
        // Releasing Fn first stops and lets the Fn flag release through; Space stays swallowed.
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, 0x3F, false, 0),
            (HotkeyAction::Released, true)
        );
        assert_eq!(
            logic.handle(KeyEventKind::KeyUp, 49, false, 0),
            (HotkeyAction::None, true)
        );
        // Fn + Command (modifier-only chord including Fn) triggers via hardware flags.
        let mut modifier_only =
            HotkeyLogic::new(Some(ShortcutBinding::Custom(custom("fn+command"))));
        assert_eq!(
            modifier_only.handle(KeyEventKind::FlagsChanged, 0x37, false, MOD_COMMAND),
            (HotkeyAction::None, false)
        );
        assert_eq!(
            modifier_only.handle(
                KeyEventKind::FlagsChanged,
                0x3F,
                false,
                MOD_COMMAND | MOD_FN
            ),
            (HotkeyAction::Pressed, true)
        );
        assert_eq!(
            modifier_only.handle(KeyEventKind::FlagsChanged, 0x37, false, MOD_FN),
            (HotkeyAction::Released, false)
        );
    }

    #[test]
    fn modifier_only_and_multi_primary_chords_match_exactly_and_allow_rearming() {
        // Command + Shift as a two-key push-to-talk chord.
        let mut logic = HotkeyLogic::new(Some(ShortcutBinding::Custom(custom("command+shift"))));
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, 0x38, false, MOD_SHIFT),
            (HotkeyAction::None, false)
        );
        assert_eq!(
            logic.handle(
                KeyEventKind::FlagsChanged,
                0x37,
                false,
                MOD_COMMAND | MOD_SHIFT
            ),
            (HotkeyAction::Pressed, false)
        );
        // Pressing an extra modifier releases; releasing it again must not auto-restart.
        assert_eq!(
            logic.handle(
                KeyEventKind::FlagsChanged,
                0x3A,
                false,
                MOD_COMMAND | MOD_SHIFT | MOD_OPTION
            ),
            (HotkeyAction::Released, false)
        );
        assert_eq!(
            logic.handle(
                KeyEventKind::FlagsChanged,
                0x3A,
                false,
                MOD_COMMAND | MOD_SHIFT
            ),
            (HotkeyAction::None, false)
        );
        // Letting go of the chord, then pressing it again re-arms the trigger.
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, 0x37, false, MOD_SHIFT),
            (HotkeyAction::None, false)
        );
        assert_eq!(
            logic.handle(
                KeyEventKind::FlagsChanged,
                0x37,
                false,
                MOD_COMMAND | MOD_SHIFT
            ),
            (HotkeyAction::Pressed, false)
        );
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, 0x38, false, MOD_COMMAND),
            (HotkeyAction::Released, false)
        );

        // Two non-modifier keys as a chord: partial presses are consumed and releasing either ends it.
        let mut multi = HotkeyLogic::new(Some(ShortcutBinding::Custom(custom("k+c"))));
        assert_eq!(
            multi.handle(KeyEventKind::KeyDown, 40, false, 0),
            (HotkeyAction::None, true)
        );
        assert_eq!(
            multi.handle(KeyEventKind::KeyDown, 8, false, 0),
            (HotkeyAction::Pressed, true)
        );
        assert_eq!(
            multi.handle(KeyEventKind::KeyUp, 40, false, 0),
            (HotkeyAction::Released, true)
        );
        assert_eq!(
            multi.handle(KeyEventKind::KeyUp, 8, false, 0),
            (HotkeyAction::None, true)
        );
    }

    #[test]
    fn changing_or_disabling_the_binding_releases_a_held_trigger() {
        let mut logic = HotkeyLogic::new(Some(ShortcutBinding::Custom(custom("option+space"))));
        assert_eq!(
            logic.handle(KeyEventKind::KeyDown, 49, false, MOD_OPTION).0,
            HotkeyAction::Pressed
        );
        assert_eq!(logic.sync_binding(None), HotkeyAction::Released);
        assert!(!logic.handle(KeyEventKind::KeyDown, 49, false, MOD_OPTION).1);
        assert_eq!(logic.sync_binding(None), HotkeyAction::None);

        assert_eq!(
            logic.sync_binding(Some(ShortcutBinding::Preset(ShortcutKey::RightCommand))),
            HotkeyAction::None
        );
        assert_eq!(
            logic.handle(KeyEventKind::FlagsChanged, 0x36, false, MOD_COMMAND),
            (HotkeyAction::Pressed, true)
        );
        assert_eq!(logic.reset(), HotkeyAction::Released);
        assert_eq!(logic.reset(), HotkeyAction::None);
    }

    #[test]
    fn custom_shortcut_labels_and_config_values_round_trip() {
        assert_eq!(custom("option+space").label(), "Option + Space");
        assert_eq!(custom("control+shift+d").label(), "Control + Shift + D");
        assert_eq!(custom("command+backspace").label(), "Command + Backspace");
        assert_eq!(custom("f8").label(), "F8");
        assert_eq!(custom("opt+cmd+v").label(), "Command + Option + V");
        assert_eq!(custom("cmd+shift+t").label(), "Command + Shift + T");
        assert_eq!(custom("cmd+shift+t").config_value(), "command+shift+t");
        assert_eq!(custom("fn+space").label(), "Fn + Space");
        assert_eq!(custom("fn").label(), "Fn");
        assert_eq!(custom("command+enter").label(), "Command + Enter");
        assert_eq!(
            custom("command+shift+escape").label(),
            "Command + Shift + Esc"
        );
        assert_eq!(custom("option+space").config_value(), "option+space");
        assert_eq!(custom("f8").config_value(), "f8");
        // The same chord captured in a different order canonicalises to the same value.
        assert_eq!(custom("t+shift+command"), custom("command+shift+t"));
        assert_eq!(custom("space+fn"), custom("fn+space"));
        // Three-key chords including two non-modifier keys are accepted.
        assert_eq!(custom("option+space+d").len(), 3);
        assert_eq!(custom("k+c").label(), "C + K");
        // Fn is accepted alone and in any two- or three-key chord.
        assert_eq!(custom("fn").len(), 1);
        assert_eq!(custom("fn+command").label(), "Command + Fn");

        for value in [
            "option+space",
            "control+shift+d",
            "command+v",
            "command+shift+t",
            "command+shift+v",
            "option+space+d",
            "fn",
            "fn+space",
            "command+enter",
            "command+shift+escape",
            "f13",
            "option+left",
        ] {
            let parsed = custom(value);
            assert_eq!(
                CustomShortcut::from_config_value(&parsed.config_value()),
                Some(parsed)
            );
        }
        assert!(keycode_for_token("SPACE") == Some(49));
        // The complete ANSI letter/digit set is present (the key table is hand-maintained).
        for letter in 'a'..='z' {
            assert!(
                keycode_for_token(&letter.to_string()).is_some(),
                "missing letter {letter}"
            );
        }
        for digit in '0'..='9' {
            assert!(
                keycode_for_token(&digit.to_string()).is_some(),
                "missing digit {digit}"
            );
        }
        // Every token maps to exactly one keycode and label.
        for (code, token, _) in KEY_DEFS {
            assert_eq!(keycode_for_token(token), Some(*code));
            assert!(token_for_keycode(*code).is_some());
            assert!(label_for_keycode(*code).is_some());
        }
        assert!(!custom("option+space").is_bare_modifier());
        assert_eq!(custom("f8").len(), 1);
    }

    #[test]
    fn bindings_encode_and_decode_through_the_atomic_value() {
        for key in ShortcutKey::ALL {
            let binding = ShortcutBinding::Preset(key);
            assert_eq!(ShortcutBinding::decode(binding.encode()), Some(binding));
        }
        for value in [
            "option+space",
            "control+shift+d",
            "f8",
            "command+v",
            "command+shift+t",
            "option+space+d",
            "fn",
            "fn+space",
            "command+shift+enter",
        ] {
            let binding = ShortcutBinding::Custom(custom(value));
            assert_eq!(ShortcutBinding::decode(binding.encode()), Some(binding));
        }
        assert_eq!(ShortcutBinding::decode(0), None);
        assert_eq!(ShortcutBinding::decode(99), None);
    }

    #[test]
    fn shortcut_ids_round_trip_and_unknown_values_are_ignored() {
        for key in ShortcutKey::ALL {
            assert_eq!(ShortcutKey::from_config_id(key.config_id()), Some(key));
            assert_eq!(ShortcutKey::from_keycode(key.keycode()), Some(key));
            assert_eq!(
                ShortcutKey::ALL
                    .iter()
                    .filter(|other| other.keycode() == key.keycode())
                    .count(),
                1
            );
        }
        let parsed = parse_settings("theme=light\nshortcut=right_command\n");
        assert_eq!(
            parsed,
            Preferences {
                shortcut: ShortcutBinding::Preset(ShortcutKey::RightCommand),
                custom_shortcut: None,
                realtime_typing: false,
            }
        );
        // Settings files written by the previous version (modifier presets only) still load.
        let legacy = parse_settings("shortcut=right_option\nrealtime_typing=off\n");
        assert_eq!(legacy, Preferences::default());
        assert_eq!(parse_settings(""), Preferences::default());
        assert_eq!(
            parse_settings("shortcut=does_not_exist\n").shortcut,
            ShortcutBinding::default()
        );
        let enabled = parse_settings("shortcut=custom\ncustom=option+space\nrealtime_typing=on\n");
        assert_eq!(
            enabled.shortcut,
            ShortcutBinding::Custom(custom("option+space"))
        );
        assert_eq!(enabled.custom_shortcut, Some(custom("option+space")));
        assert!(enabled.realtime_typing);
        // An old F-key value is no longer a built-in preset and falls back safely.
        assert_eq!(
            parse_settings("shortcut=f14\n").shortcut,
            ShortcutBinding::default()
        );
        assert!(!parse_settings("realtime_typing=maybe\n").realtime_typing);
    }

    #[test]
    fn saved_preferences_round_trip_through_a_settings_file() {
        let directory =
            std::env::temp_dir().join(format!("talk-to-text-shortcut-test-{}", std::process::id()));
        let path = directory.join("settings.txt");
        let preferences = Preferences {
            shortcut: ShortcutBinding::Custom(custom("control+shift+d")),
            custom_shortcut: Some(custom("control+shift+d")),
            realtime_typing: true,
        };
        save_to_path(&path, preferences).expect("write settings");
        assert_eq!(load_from_path(&path), Some(preferences));
        let preset_with_saved_custom = Preferences {
            shortcut: ShortcutBinding::Preset(ShortcutKey::RightControl),
            custom_shortcut: Some(custom("option+space")),
            realtime_typing: false,
        };
        save_to_path(&path, preset_with_saved_custom).expect("rewrite settings");
        assert_eq!(load_from_path(&path), Some(preset_with_saved_custom));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    #[ignore = "diagnostic for the native event-tap failure path without Accessibility permission"]
    fn event_tap_reports_failure_cleanly_without_accessibility_permission() {
        if is_accessibility_trusted() {
            return;
        }
        let listener = Listener::spawn(ShortcutBinding::default(), || {});
        let event = listener
            .events
            .recv_timeout(Duration::from_secs(2))
            .expect("listener should report its status");
        assert!(
            matches!(event, ListenerEvent::Failed(_)),
            "unexpected {event:?}"
        );
    }
}
