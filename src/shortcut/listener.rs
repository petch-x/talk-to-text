//! Active `CGEventTap` listener thread and the hold-to-talk state machine.

use core_foundation::base::TCFType;
use core_foundation::mach_port::{CFMachPort, CFMachPortRef};
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::EventField;
use core_graphics::sys::CGEventRef;
use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use super::binding::{
    CHORD_MODIFIERS, ChordKey, CustomShortcut, MAX_CHORD_KEYS, MOD_COMMAND, MOD_CONTROL, MOD_FN,
    MOD_OPTION, MOD_SHIFT, ShortcutBinding, ShortcutKey,
};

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
    pub(super) events: Receiver<ListenerEvent>,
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
pub(super) enum KeyEventKind {
    KeyDown,
    KeyUp,
    FlagsChanged,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HotkeyAction {
    None,
    Pressed,
    Released,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ActiveHotkey {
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
pub(super) struct HotkeyLogic {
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
    pub(super) fn new(binding: Option<ShortcutBinding>) -> Self {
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
    pub(super) fn sync_binding(&mut self, binding: Option<ShortcutBinding>) -> HotkeyAction {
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
    pub(super) fn handle(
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

    pub(super) fn reset(&mut self) -> HotkeyAction {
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

pub(super) struct CallbackState {
    binding: Arc<AtomicU64>,
    capturing: Arc<AtomicBool>,
    fn_down: bool,
    pub(super) events: Sender<ListenerEvent>,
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

pub(super) fn emit(state: &CallbackState, action: HotkeyAction) {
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
