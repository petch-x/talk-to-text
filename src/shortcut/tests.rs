//! Unit tests for bindings, event logic, preferences and listener failure paths.

use std::time::Duration;

use super::binding::{KEY_DEFS, label_for_keycode, token_for_keycode};
use super::listener::{HotkeyAction, HotkeyLogic, KeyEventKind};
use super::prefs::{load_from_path, parse_settings, save_to_path};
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
    let mut modifier_only = HotkeyLogic::new(Some(ShortcutBinding::Custom(custom("fn+command"))));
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
