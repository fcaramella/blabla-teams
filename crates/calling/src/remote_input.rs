use crate::remote_control::RemoteInputEvent;
use crate::screen::ShareSource;

#[cfg(target_os = "macos")]
#[path = "remote_input_macos.rs"]
mod platform;

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::*;

    pub fn accessibility_trusted() -> bool {
        false
    }

    pub fn prompt_accessibility_permission() -> bool {
        false
    }

    #[derive(Default)]
    pub struct PlatformInjector;

    impl PlatformInjector {
        pub fn new() -> Self {
            Self
        }

        pub fn set_share_source(&mut self, _source: Option<ShareSource>) {}

        pub fn inject(&mut self, _event: &RemoteInputEvent) {}

        pub fn release_all_modifiers(&mut self) {}

        pub fn stop(&mut self) {}
    }
}

/// Returns whether this process is allowed to inject remote mouse and keyboard events.
pub fn accessibility_trusted() -> bool {
    platform::accessibility_trusted()
}

/// Prompts the user for OS accessibility permission when supported.
pub fn prompt_accessibility_permission() -> bool {
    platform::prompt_accessibility_permission()
}

/// Maps normalized `(0..=65535)` coordinates strictly inside `(x, y, width, height)`.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn clamp_to_bounds(
    norm_x: u16,
    norm_y: u16,
    bounds: (f64, f64, f64, f64),
) -> Option<(f64, f64)> {
    let (bx, by, bw, bh) = bounds;
    if !bx.is_finite() || !by.is_finite() || !bw.is_finite() || !bh.is_finite() {
        return None;
    }
    if bw <= 0.0 || bh <= 0.0 {
        return None;
    }
    let max_x = bx + (bw - 1.0).max(0.0);
    let max_y = by + (bh - 1.0).max(0.0);
    let px = (bx + (f64::from(norm_x) / 65535.0) * bw).clamp(bx, max_x);
    let py = (by + (f64::from(norm_y) / 65535.0) * bh).clamp(by, max_y);
    Some((px, py))
}

#[derive(Default)]
pub struct RemoteInputInjector {
    inner: platform::PlatformInjector,
}

impl RemoteInputInjector {
    pub fn new() -> Self {
        Self {
            inner: platform::PlatformInjector::new(),
        }
    }

    pub fn set_share_source(&mut self, source: Option<ShareSource>) {
        self.inner.set_share_source(source);
    }

    pub fn inject(&mut self, event: &RemoteInputEvent) {
        self.inner.inject(event);
    }

    pub fn release_all_modifiers(&mut self) {
        self.inner.release_all_modifiers();
    }

    pub fn stop(&mut self) {
        self.inner.stop();
    }
}

impl Drop for RemoteInputInjector {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::clamp_to_bounds;

    #[test]
    fn clamps_normalized_coordinates_inside_shared_bounds() {
        let bounds = (100.0, 200.0, 1920.0, 1080.0);
        assert_eq!(clamp_to_bounds(0, 0, bounds), Some((100.0, 200.0)));
        assert_eq!(
            clamp_to_bounds(u16::MAX, u16::MAX, bounds),
            Some((2019.0, 1279.0))
        );
        let (mx, my) = clamp_to_bounds(32768, 32768, bounds).unwrap();
        assert!((mx - 1060.0).abs() < 1.0);
        assert!((my - 740.0).abs() < 1.0);
    }

    #[test]
    fn rejects_empty_or_non_finite_bounds() {
        assert!(clamp_to_bounds(100, 100, (0.0, 0.0, 0.0, 1080.0)).is_none());
        assert!(clamp_to_bounds(100, 100, (0.0, 0.0, 1920.0, -1.0)).is_none());
        assert!(clamp_to_bounds(100, 100, (f64::NAN, 0.0, 1920.0, 1080.0)).is_none());
    }
}
