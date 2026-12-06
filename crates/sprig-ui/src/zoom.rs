//! Zoom of the editor and the preview (E-12, #53).
//!
//! The zoom is a multiplier on the font sizes of the editor and the preview
//! (`editor.font_size`, `preview.font_size`). The UI font does not change.
//! Each window has its own zoom; the app never writes it to `settings.json`
//! (F-11, TDD §12.2).

use gpui::Pixels;

/// One ⌘+ or ⌘- step, in percent (#53 Q1: as in browsers).
pub const ZOOM_STEP_PERCENT: u16 = 10;

/// The smallest zoom, in percent.
pub const MIN_ZOOM_PERCENT: u16 = 50;

/// The largest zoom, in percent.
pub const MAX_ZOOM_PERCENT: u16 = 300;

/// The zoom of a new window and after ⌘0, in percent.
pub const DEFAULT_ZOOM_PERCENT: u16 = 100;

/// A zoom in whole percent, from [`MIN_ZOOM_PERCENT`] to
/// [`MAX_ZOOM_PERCENT`]. Whole percent, so that ten steps in and ten out
/// come back to the same value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Zoom(u16);

impl Default for Zoom {
    fn default() -> Self {
        Self(DEFAULT_ZOOM_PERCENT)
    }
}

impl Zoom {
    /// The zoom `percent`, held to the limits.
    pub fn from_percent(percent: u16) -> Self {
        Self(percent.clamp(MIN_ZOOM_PERCENT, MAX_ZOOM_PERCENT))
    }

    /// The zoom in percent.
    pub fn percent(self) -> u16 {
        self.0
    }

    /// One step larger, at most [`MAX_ZOOM_PERCENT`].
    pub fn zoomed_in(self) -> Self {
        Self::from_percent(self.0.saturating_add(ZOOM_STEP_PERCENT))
    }

    /// One step smaller, at least [`MIN_ZOOM_PERCENT`].
    pub fn zoomed_out(self) -> Self {
        Self::from_percent(self.0.saturating_sub(ZOOM_STEP_PERCENT))
    }

    /// Whether a step in changes the zoom.
    pub fn can_zoom_in(self) -> bool {
        self.0 < MAX_ZOOM_PERCENT
    }

    /// Whether a step out changes the zoom.
    pub fn can_zoom_out(self) -> bool {
        self.0 > MIN_ZOOM_PERCENT
    }

    /// Whether this is the default zoom (⌘0 changes nothing).
    pub fn is_default(self) -> bool {
        self.0 == DEFAULT_ZOOM_PERCENT
    }

    /// `size` at this zoom.
    pub fn apply(self, size: Pixels) -> Pixels {
        size * (f32::from(self.0) / f32::from(DEFAULT_ZOOM_PERCENT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn steps_stop_at_the_limits() {
        let mut zoom = Zoom::default();
        while zoom.can_zoom_in() {
            zoom = zoom.zoomed_in();
        }
        assert_eq!(zoom.percent(), MAX_ZOOM_PERCENT);
        assert_eq!(zoom.zoomed_in(), zoom);
        while zoom.can_zoom_out() {
            zoom = zoom.zoomed_out();
        }
        assert_eq!(zoom.percent(), MIN_ZOOM_PERCENT);
        assert_eq!(zoom.zoomed_out(), zoom);
    }

    #[test]
    fn steps_in_and_out_come_back() {
        let zoom = Zoom::default()
            .zoomed_in()
            .zoomed_in()
            .zoomed_out()
            .zoomed_out();
        assert!(zoom.is_default());
    }

    #[test]
    fn apply_multiplies_the_size() {
        let zoom = Zoom::default().zoomed_in().zoomed_in();
        assert_eq!(zoom.apply(px(15.)), px(18.));
        assert_eq!(Zoom::from_percent(0).percent(), MIN_ZOOM_PERCENT);
    }
}
