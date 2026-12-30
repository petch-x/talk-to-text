//! macOS menu-bar (tray) item, its menu and the artwork derived from the supplied PNG.

use std::io::Cursor;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui;
use talk_to_text::shortcut::{CustomShortcut, Preferences, ShortcutBinding, ShortcutKey};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

const TRAY_ICON_PNG: &[u8] = include_bytes!("../assets/tray-icon.png");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    SelectShortcut(ShortcutKey),
    SelectCustom,
    ToggleRealtime,
    PermissionSettings,
    Quit,
}

fn parse_action(id: &str) -> Option<TrayAction> {
    match id {
        "tray-show" => Some(TrayAction::ShowWindow),
        "tray-realtime" => Some(TrayAction::ToggleRealtime),
        "tray-permission" => Some(TrayAction::PermissionSettings),
        "tray-quit" => Some(TrayAction::Quit),
        _ => match id.strip_prefix("tray-shortcut:")? {
            "custom" => Some(TrayAction::SelectCustom),
            preset => ShortcutKey::from_config_id(preset).map(TrayAction::SelectShortcut),
        },
    }
}

fn custom_menu_label(custom: Option<CustomShortcut>) -> String {
    match custom {
        Some(custom) => format!("กำหนดเอง: {}", custom.label()),
        None => "กำหนดเอง...".to_owned(),
    }
}

fn decode_icon(bytes: &[u8]) -> Result<Icon, String> {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let mut reader = decoder
        .read_info()
        .map_err(|error| format!("อ่านไอคอน tray ไม่สำเร็จ: {error}"))?;
    let buffer_size = reader
        .output_buffer_size()
        .ok_or_else(|| "ขนาดไอคอน tray ไม่ถูกต้อง".to_owned())?;
    let mut buffer = vec![0_u8; buffer_size];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| format!("ถอดรหัสไอคอน tray ไม่สำเร็จ: {error}"))?;
    if info.color_type != png::ColorType::Rgba {
        return Err("ไอคอน tray ต้องเป็น PNG แบบ RGBA".to_owned());
    }
    buffer.truncate(info.buffer_size());
    Icon::from_rgba(buffer, info.width, info.height)
        .map_err(|error| format!("เตรียมไอคอน tray ไม่สำเร็จ: {error}"))
}

/// Owns the status-bar item and forwards menu choices to `App::logic` even while the window is
/// hidden. The icon is the coloured speech-bubble artwork derived directly from the supplied PNG.
pub struct TrayUi {
    tray: TrayIcon,
    status_item: MenuItem,
    permission_item: MenuItem,
    realtime_item: CheckMenuItem,
    custom_item: CheckMenuItem,
    shortcut_items: Vec<(ShortcutKey, CheckMenuItem)>,
    actions: Receiver<TrayAction>,
    last_status: String,
    last_permission_text: String,
    last_shortcut: Option<ShortcutBinding>,
    last_custom_label: Option<String>,
    last_realtime: Option<bool>,
}

impl TrayUi {
    pub fn new(ctx: &egui::Context, preferences: Preferences) -> Result<Self, String> {
        let status_item = MenuItem::with_id(
            "tray-status",
            "กำลังเริ่มต้น...",
            false,
            None::<tray_icon::menu::accelerator::Accelerator>,
        );
        let show_item = MenuItem::with_id(
            "tray-show",
            "เปิดหน้าต่าง",
            true,
            None::<tray_icon::menu::accelerator::Accelerator>,
        );
        let shortcuts_menu = Submenu::with_id("tray-shortcuts", "ปุ่มลัดพูดเร็ว", true);
        let mut shortcut_items = Vec::new();
        for key in ShortcutKey::ALL {
            let item = CheckMenuItem::with_id(
                format!("tray-shortcut:{}", key.config_id()),
                key.label(),
                true,
                preferences.shortcut == ShortcutBinding::Preset(key),
                None::<tray_icon::menu::accelerator::Accelerator>,
            );
            shortcuts_menu
                .append(&item)
                .map_err(|error| format!("สร้างเมนูปุ่มลัดไม่สำเร็จ: {error}"))?;
            shortcut_items.push((key, item));
        }
        let custom_item = CheckMenuItem::with_id(
            "tray-shortcut:custom",
            custom_menu_label(preferences.custom_shortcut),
            true,
            matches!(preferences.shortcut, ShortcutBinding::Custom(_)),
            None::<tray_icon::menu::accelerator::Accelerator>,
        );
        shortcuts_menu
            .append(&custom_item)
            .map_err(|error| format!("สร้างเมนูปุ่มกำหนดเองไม่สำเร็จ: {error}"))?;

        let realtime_item = CheckMenuItem::with_id(
            "tray-realtime",
            "พิมพ์ระหว่างพูด (เรียลไทม์)",
            true,
            preferences.realtime_typing,
            None::<tray_icon::menu::accelerator::Accelerator>,
        );
        let permission_item = MenuItem::with_id(
            "tray-permission",
            "อนุญาตสิทธิ์ Accessibility...",
            true,
            None::<tray_icon::menu::accelerator::Accelerator>,
        );
        let quit_item = MenuItem::with_id(
            "tray-quit",
            "ออกจากแอป",
            true,
            None::<tray_icon::menu::accelerator::Accelerator>,
        );
        let separator_one = PredefinedMenuItem::separator();
        let separator_two = PredefinedMenuItem::separator();

        let menu = Menu::new();
        menu.append_items(&[
            &status_item,
            &separator_one,
            &show_item,
            &shortcuts_menu,
            &realtime_item,
            &permission_item,
            &separator_two,
            &quit_item,
        ])
        .map_err(|error| format!("สร้างเมนู tray ไม่สำเร็จ: {error}"))?;

        let (action_tx, actions) = mpsc::channel::<TrayAction>();
        let wake = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some(action) = parse_action(&event.id.0) {
                let _ = action_tx.send(action);
                wake.request_repaint();
            }
        }));

        let icon = decode_icon(TRAY_ICON_PNG)?;
        let tray = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("เสียงเป็นข้อความ")
            .with_menu(Box::new(menu))
            .build()
            .map_err(|error| format!("สร้างไอคอนเมนูบาร์ไม่สำเร็จ: {error}"))?;

        Ok(Self {
            tray,
            status_item,
            permission_item,
            realtime_item,
            custom_item,
            shortcut_items,
            actions,
            last_status: String::new(),
            last_permission_text: String::new(),
            last_shortcut: None,
            last_custom_label: None,
            last_realtime: None,
        })
    }

    pub fn try_recv(&self) -> Result<TrayAction, TryRecvError> {
        self.actions.try_recv()
    }

    /// A click on a native check item changes its visual state before the app decides whether
    /// the change is allowed (e.g. editing is disabled while recording). Call this so the next
    /// `refresh` re-applies the authoritative state.
    pub fn invalidate_checks(&mut self) {
        self.last_shortcut = None;
        self.last_realtime = None;
    }

    /// Keeps the status line, tooltip, permission label and all checkmarks in sync.
    pub fn refresh(&mut self, status: &str, preferences: Preferences, trusted: bool) {
        if self.last_status != status {
            self.status_item.set_text(status);
            let _ = self
                .tray
                .set_tooltip(Some(format!("เสียงเป็นข้อความ — {status}")));
            self.last_status = status.to_owned();
        }
        if self.last_shortcut != Some(preferences.shortcut) {
            for (key, item) in &self.shortcut_items {
                item.set_checked(preferences.shortcut == ShortcutBinding::Preset(*key));
            }
            self.custom_item
                .set_checked(matches!(preferences.shortcut, ShortcutBinding::Custom(_)));
            self.last_shortcut = Some(preferences.shortcut);
        }
        let custom_label = custom_menu_label(preferences.custom_shortcut);
        if self.last_custom_label.as_deref() != Some(custom_label.as_str()) {
            self.custom_item.set_text(&custom_label);
            self.last_custom_label = Some(custom_label);
        }
        if self.last_realtime != Some(preferences.realtime_typing) {
            self.realtime_item.set_checked(preferences.realtime_typing);
            self.last_realtime = Some(preferences.realtime_typing);
        }
        let permission_text = if trusted {
            "ตั้งค่าสิทธิ์ Accessibility..."
        } else {
            "อนุญาตสิทธิ์ Accessibility..."
        };
        if self.last_permission_text != permission_text {
            self.permission_item.set_text(permission_text);
            self.last_permission_text = permission_text.to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_menu_ids_map_to_actions() {
        assert_eq!(parse_action("tray-show"), Some(TrayAction::ShowWindow));
        assert_eq!(parse_action("tray-quit"), Some(TrayAction::Quit));
        assert_eq!(
            parse_action("tray-permission"),
            Some(TrayAction::PermissionSettings)
        );
        assert_eq!(
            parse_action("tray-realtime"),
            Some(TrayAction::ToggleRealtime)
        );
        assert_eq!(
            parse_action("tray-shortcut:right_command"),
            Some(TrayAction::SelectShortcut(ShortcutKey::RightCommand))
        );
        assert_eq!(
            parse_action("tray-shortcut:custom"),
            Some(TrayAction::SelectCustom)
        );
        // Removed built-in function-key presets are no longer tray actions.
        assert_eq!(parse_action("tray-shortcut:f13"), None);
        assert_eq!(parse_action("tray-shortcut:unknown"), None);
        assert_eq!(parse_action("tray-status"), None);
    }

    #[test]
    fn custom_menu_label_shows_the_saved_combination() {
        let custom = CustomShortcut::from_config_value("option+space").unwrap();
        assert_eq!(custom_menu_label(Some(custom)), "กำหนดเอง: Option + Space");
        assert_eq!(custom_menu_label(None), "กำหนดเอง...");
    }

    #[test]
    fn bundled_tray_png_decodes_to_a_coloured_icon() {
        let icon = decode_icon(TRAY_ICON_PNG).expect("valid tray icon");
        drop(icon);
    }
}
