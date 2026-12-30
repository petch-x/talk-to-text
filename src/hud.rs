//! Small always-on-top listening HUD shown at the top centre of the screen during hotkey takes.
//!
//! It is a borderless, non-activating `NSPanel` at screen-saver window level, so it floats above
//! ordinary and full-screen windows, joins every Space, never becomes key and ignores mouse
//! events (clicks pass straight through to the app underneath). The pill and animated waveform
//! are made from native `NSBox` views, so no custom Objective-C subclass is needed.

use std::f32::consts::PI;
use std::time::Instant;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSBox, NSBoxType, NSColor, NSFont, NSFontWeightMedium, NSLineBreakMode,
    NSPanel, NSScreen, NSScreenSaverWindowLevel, NSTextAlignment, NSTextField, NSTitlePosition,
    NSView, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

pub const BAR_COUNT: usize = 9;
const HUD_WIDTH: f64 = 252.0;
const HUD_HEIGHT: f64 = 54.0;
const BARS_LEFT: f64 = 22.0;
const BAR_SPACING: f64 = 7.0;
const BAR_WIDTH: f64 = 4.0;
const LABEL_LEFT: f64 = 108.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudMode {
    /// Holding the shortcut and recording (single-shot mode).
    Listening,
    /// Holding the shortcut in realtime mode: listening and typing stable chunks.
    LiveTyping,
    /// Key released; the final suffix is being decoded and inserted.
    Transcribing,
}

impl HudMode {
    fn label(self) -> &'static str {
        match self {
            Self::Listening => "กำลังฟัง...",
            Self::LiveTyping => "กำลังพิมพ์ให้...",
            Self::Transcribing => "กำลังถอดเสียง...",
        }
    }

    fn colour(self) -> (f64, f64, f64) {
        match self {
            Self::Listening => (1.0, 0.42, 0.31),     // warm coral
            Self::LiveTyping => (0.45, 0.89, 0.79),   // mint
            Self::Transcribing => (0.62, 0.85, 0.91), // soft teal
        }
    }
}

/// Computes the animated bar heights (in points, 6..=30) for one HUD frame.
/// Live microphone levels (0..=1) shape the listening bars; a gentle travelling wave keeps the
/// indicator visibly alive even in a silent room and during final transcription.
pub fn bar_heights(mode: HudMode, levels: &[f32], time: f32) -> [f32; BAR_COUNT] {
    let mut heights = [0.0_f32; BAR_COUNT];
    for (index, height) in heights.iter_mut().enumerate() {
        let position = (index as f32 + 0.5) / BAR_COUNT as f32;
        let bell = (PI * position).sin().powf(0.65).max(0.0);
        let normalized = match mode {
            HudMode::Listening | HudMode::LiveTyping => {
                let raw = levels.get(index).copied().unwrap_or(0.0);
                let live = if raw.is_finite() {
                    raw.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let wave = (time * 7.0 - index as f32 * 0.62).sin() * 0.5 + 0.5;
                // A quiet input still gets a small breathing motion; speech pushes bars taller.
                let animated = (live * 0.82 + 0.18 * wave).clamp(0.0, 1.0);
                (0.25 + 0.75 * (0.20 + 0.80 * animated) + 0.14 * wave) * bell
            }
            HudMode::Transcribing => {
                let wave = (time * 4.2 - index as f32 * 0.7).sin() * 0.5 + 0.5;
                (0.22 + 0.72 * wave.powf(1.3)) * (0.55 + 0.45 * bell)
            }
        };
        *height = 6.0 + 24.0 * normalized.clamp(0.0, 1.0);
    }
    heights
}

/// Owns the native HUD panel and updates its waveform/label each frame.
pub struct HudController {
    panel: Retained<NSPanel>,
    _root: Retained<NSView>,
    _pill: Retained<NSBox>,
    label: Retained<NSTextField>,
    bars: Vec<Retained<NSBox>>,
    mode: Option<HudMode>,
    visible: bool,
    started: Instant,
    mtm: MainThreadMarker,
}

impl HudController {
    /// Creates the hidden panel. Must be called on the main thread; returns `None` otherwise.
    pub fn new() -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(HUD_WIDTH, HUD_HEIGHT));
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: the panel is owned by this controller for its lifetime; we do not let AppKit
        // release it behind our back when it is ordered out.
        unsafe { panel.setReleasedWhenClosed(false) };
        // `setFloatingPanel(true)` resets the window level to NSFloatingWindowLevel, so raise the
        // level afterwards to stay above other apps' windows and full-screen windows.
        panel.setFloatingPanel(true);
        panel.setLevel(NSScreenSaverWindowLevel);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        panel.setIgnoresMouseEvents(true);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setHidesOnDeactivate(false);
        panel.setCanHide(false);
        panel.setMovable(false);
        panel.setBecomesKeyOnlyIfNeeded(true);

        let root = NSView::initWithFrame(NSView::alloc(mtm), frame);
        let pill = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
        pill.setBoxType(NSBoxType::Custom);
        pill.setTitlePosition(NSTitlePosition::NoTitle);
        pill.setTitle(&NSString::from_str(""));
        pill.setContentViewMargins(NSSize::new(0.0, 0.0));
        pill.setCornerRadius(HUD_HEIGHT / 2.0);
        pill.setBorderWidth(1.0);
        pill.setBorderColor(&NSColor::colorWithSRGBRed_green_blue_alpha(
            1.0, 1.0, 1.0, 0.14,
        ));
        pill.setFillColor(&NSColor::colorWithSRGBRed_green_blue_alpha(
            0.055, 0.135, 0.125, 0.95,
        ));
        root.addSubview(&pill);

        let label =
            NSTextField::labelWithString(&NSString::from_str(HudMode::Listening.label()), mtm);
        label.setFrame(NSRect::new(
            NSPoint::new(LABEL_LEFT, (HUD_HEIGHT - 20.0) / 2.0 - 1.0),
            NSSize::new(HUD_WIDTH - LABEL_LEFT - 14.0, 20.0),
        ));
        let medium_weight = unsafe { NSFontWeightMedium };
        label.setFont(Some(&NSFont::systemFontOfSize_weight(13.5, medium_weight)));
        label.setTextColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
            1.0, 0.98, 0.95, 0.98,
        )));
        label.setAlignment(NSTextAlignment::Left);
        label.setDrawsBackground(false);
        label.setEditable(false);
        label.setSelectable(false);
        label.setBordered(false);
        label.setLineBreakMode(NSLineBreakMode::ByClipping);
        root.addSubview(&label);

        let (red, green, blue) = HudMode::Listening.colour();
        let bar_colour = NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 0.97);
        let mut bars = Vec::with_capacity(BAR_COUNT);
        for index in 0..BAR_COUNT {
            let bar = NSBox::initWithFrame(
                NSBox::alloc(mtm),
                NSRect::new(
                    NSPoint::new(BARS_LEFT + index as f64 * BAR_SPACING, 22.0),
                    NSSize::new(BAR_WIDTH, 10.0),
                ),
            );
            bar.setBoxType(NSBoxType::Custom);
            bar.setTitlePosition(NSTitlePosition::NoTitle);
            bar.setTitle(&NSString::from_str(""));
            bar.setContentViewMargins(NSSize::new(0.0, 0.0));
            bar.setBorderWidth(0.0);
            bar.setCornerRadius(BAR_WIDTH / 2.0);
            bar.setFillColor(&bar_colour);
            root.addSubview(&bar);
            bars.push(bar);
        }

        panel.setContentView(Some(&root));
        panel.orderOut(None);

        Some(Self {
            panel,
            _root: root,
            _pill: pill,
            label,
            bars,
            mode: None,
            visible: false,
            started: Instant::now(),
            mtm,
        })
    }

    /// Shows/animates the HUD for `mode`, or hides it immediately when `mode` is `None`.
    /// `levels` are recent microphone levels (0..=1), used while listening; pass an empty slice
    /// when not recording.
    pub fn render(&mut self, mode: Option<HudMode>, levels: &[f32]) {
        let Some(mode) = mode else {
            if self.visible {
                self.panel.orderOut(None);
                self.visible = false;
            }
            self.mode = None;
            return;
        };

        if self.mode != Some(mode) {
            let (red, green, blue) = mode.colour();
            let colour = NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 0.97);
            self.label.setStringValue(&NSString::from_str(mode.label()));
            for bar in &self.bars {
                bar.setFillColor(&colour);
            }
            self.mode = Some(mode);
        }

        if !self.visible {
            self.position_at_top_centre();
            self.panel.orderFrontRegardless();
            self.visible = true;
        }

        let time = self.started.elapsed().as_secs_f32();
        let heights = bar_heights(mode, levels, time);
        for (index, (bar, height)) in self.bars.iter().zip(heights).enumerate() {
            let height = f64::from(height).clamp(4.0, 32.0);
            bar.setFrame(NSRect::new(
                NSPoint::new(
                    BARS_LEFT + index as f64 * BAR_SPACING,
                    (HUD_HEIGHT - height) / 2.0,
                ),
                NSSize::new(BAR_WIDTH, height),
            ));
        }
    }

    fn position_at_top_centre(&self) {
        let Some(screen) = NSScreen::mainScreen(self.mtm) else {
            return;
        };
        let visible = screen.visibleFrame();
        let x = visible.origin.x + (visible.size.width - HUD_WIDTH) / 2.0;
        // visibleFrame starts below the menu bar, so this sits 10 pt under it at the top centre.
        let y = visible.origin.y + visible.size.height - HUD_HEIGHT - 10.0;
        self.panel.setFrame_display(
            NSRect::new(NSPoint::new(x, y), NSSize::new(HUD_WIDTH, HUD_HEIGHT)),
            true,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_heights_stay_inside_the_pill_and_animate_in_silence() {
        for mode in [
            HudMode::Listening,
            HudMode::LiveTyping,
            HudMode::Transcribing,
        ] {
            let first = bar_heights(mode, &[], 0.0);
            let later = bar_heights(mode, &[], 0.4);
            for height in first.into_iter().chain(later) {
                assert!((6.0..=30.0).contains(&height), "{mode:?}: {height}");
            }
            assert_ne!(
                first, later,
                "silent HUD animation should still move for {mode:?}"
            );
        }
    }

    #[test]
    fn live_levels_make_the_waveform_bigger_than_silence() {
        let silent = bar_heights(HudMode::Listening, &[0.0; BAR_COUNT], 0.2);
        let loud = bar_heights(HudMode::Listening, &[0.95; BAR_COUNT], 0.2);
        let average = |values: [f32; BAR_COUNT]| values.iter().sum::<f32>() / BAR_COUNT as f32;
        assert!(average(loud) > average(silent) + 3.0);
        // Out-of-range live values are clamped safely.
        for value in [-2.0, 5.0, f32::NAN] {
            let levels = vec![value; BAR_COUNT];
            let heights = bar_heights(HudMode::LiveTyping, &levels, 0.3);
            assert!(heights.iter().all(|height| height.is_finite()));
        }
    }
}
