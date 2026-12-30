//! Built-in modifier presets, physical-key tables, custom chords and [`ShortcutBinding`].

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

    pub(super) fn from_keycode(code: u16) -> Option<Self> {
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
pub(super) const KEY_DEFS: &[(u16, &str, &str)] = &[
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

pub(super) fn token_for_keycode(keycode: u16) -> Option<&'static str> {
    KEY_DEFS
        .iter()
        .find(|(code, _, _)| *code == keycode)
        .map(|(_, token, _)| *token)
}

pub(super) fn label_for_keycode(keycode: u16) -> Option<&'static str> {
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
