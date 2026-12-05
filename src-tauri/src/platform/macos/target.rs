//! Foreground application capture and restore (spec §4.1 / §4.2).

use super::with_autorelease_pool;
use crate::platform::TargetSnapshot;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};

/// `-[NSRunningApplication processIdentifier]` is only exposed by `objc2-app-kit`
/// when its `libc` feature is enabled, which this crate's manifest does not do.
/// Messaging the documented selector directly returns the same `pid_t` (i32).
fn process_identifier(application: &NSRunningApplication) -> i32 {
    // SAFETY: the receiver is a live `NSRunningApplication` and the selector
    // `processIdentifier` is declared as `@property(readonly) pid_t`.
    unsafe { objc2::msg_send![application, processIdentifier] }
}

/// Same workaround for `+runningApplicationWithProcessIdentifier:`.
fn running_application(pid: i32) -> Option<Retained<NSRunningApplication>> {
    // SAFETY: `NSRunningApplication` is linked through AppKit and the selector
    // takes/returns the documented `pid_t` / autoreleased instance.
    unsafe {
        objc2::msg_send![objc2::class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid]
    }
}

/// Snapshot the frontmost application. Returns `None` when ClipSoon itself is
/// frontmost: the panel is about to take focus and must not become the target.
pub fn capture_target() -> Option<TargetSnapshot> {
    with_autorelease_pool(|| {
        let workspace = NSWorkspace::sharedWorkspace();
        let application = workspace.frontmostApplication()?;
        let pid = process_identifier(&application);
        if pid <= 0 {
            return None;
        }
        let pid = pid as u32;
        if pid == std::process::id() {
            return None;
        }
        let app_name = application
            .localizedName()
            .map(|name| name.to_string())
            .unwrap_or_default();
        Some(TargetSnapshot {
            pid,
            app_name,
            ..Default::default()
        })
    })
}

/// Bring the captured application back to the front.
pub fn activate_target(target: &TargetSnapshot) -> bool {
    if target.pid == 0 {
        return false;
    }
    with_autorelease_pool(|| {
        let Some(application) = running_application(target.pid as i32) else {
            return false;
        };
        // `IgnoringOtherApps` is deprecated on macOS 14+ but still what the
        // reference implementation passes; `ActivateAllWindows` matches the
        // documented `NSApplicationActivateAllWindows` flag.
        #[allow(deprecated)]
        let options = NSApplicationActivationOptions::ActivateAllWindows
            | NSApplicationActivationOptions::ActivateIgnoringOtherApps;
        application.activateWithOptions(options)
    })
}

/// True while the captured application is still frontmost. ClipSoon itself
/// counts as valid: after the panel hides, ClipSoon is normally frontmost.
pub fn target_is_valid(target: &TargetSnapshot) -> bool {
    if target.pid == 0 {
        return false;
    }
    with_autorelease_pool(|| {
        let workspace = NSWorkspace::sharedWorkspace();
        let Some(application) = workspace.frontmostApplication() else {
            return false;
        };
        let pid = process_identifier(&application);
        if pid <= 0 {
            return false;
        }
        let pid = pid as u32;
        pid == target.pid || pid == std::process::id()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_targets_are_never_valid() {
        let empty = TargetSnapshot::default();
        assert!(!target_is_valid(&empty));
        assert!(!activate_target(&empty));
        assert!(empty.is_empty());
    }
}
