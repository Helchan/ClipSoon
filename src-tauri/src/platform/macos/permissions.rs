//! Accessibility permission helpers (spec §4.2 / §11.3).
//!
//! `AXIsProcessTrusted` lives in the ApplicationServices umbrella framework and
//! has no ABI subtleties, so it is declared directly instead of pulling in a
//! new crate.

use block2::RcBlock;
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_core_foundation::{
    kCFBooleanTrue, kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks, CFDictionary,
};
use objc2_foundation::{NSError, NSString, NSURL};
use std::ffi::c_void;

// `Boolean` is `unsigned char`; read it as `u8` and normalise, never as `bool`.
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
    static kAXTrustedCheckOptionPrompt: *const c_void;
}

/// Whether ClipSoon may install a keyboard event tap / synthesize key events.
pub fn accessibility_trusted() -> bool {
    // SAFETY: `AXIsProcessTrusted` takes no arguments, has no preconditions and
    // is safe to call from any thread.
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Ask macOS to add ClipSoon to Accessibility and show the system prompt.
///
/// The prompt is asynchronous, so the return value is the current trust status.
pub fn request_accessibility_prompt() -> bool {
    // SAFETY: the dictionary only contains CF objects owned by the framework and
    // is released before returning; `AXIsProcessTrustedWithOptions` merely reads it.
    unsafe {
        let Some(flag) = kCFBooleanTrue else {
            return accessibility_trusted();
        };
        let keys: [*const c_void; 1] = [kAXTrustedCheckOptionPrompt];
        let values: [*const c_void; 1] =
            [flag as *const objc2_core_foundation::CFBoolean as *const c_void];
        let dictionary = CFDictionary::new(
            None,
            keys.as_ptr() as *mut *const c_void,
            values.as_ptr() as *mut *const c_void,
            1,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        let Some(dictionary) = dictionary else {
            return accessibility_trusted();
        };
        AXIsProcessTrustedWithOptions(&*dictionary as *const CFDictionary as *const c_void) != 0
    }
}

/// Clear the stale Accessibility entry for the current bundle after a rebuild.
pub fn reset_accessibility_authorization(bundle_id: &str) -> Result<(), String> {
    if accessibility_trusted() {
        return Ok(());
    }
    let output = std::process::Command::new("/usr/bin/tccutil")
        .args(["reset", "Accessibility", bundle_id])
        .output()
        .map_err(|error| format!("无法重置辅助功能授权：{error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!("无法重置辅助功能授权：{}", detail.trim()));
    }
    Ok(())
}

/// Open and activate System Settings at Privacy & Security → Accessibility.
pub fn open_accessibility_settings(complete: impl Fn(Result<(), String>) + Send + Sync + 'static) {
    let url = NSString::from_str(
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
    );
    let Some(url) = NSURL::URLWithString(&url) else {
        complete(Err("无法打开辅助功能设置".into()));
        return;
    };
    let configuration = NSWorkspaceOpenConfiguration::new();
    configuration.setActivates(true);
    let completion = RcBlock::new(move |_: *mut NSRunningApplication, error: *mut NSError| {
        // SAFETY: AppKit keeps the optional NSError alive for this callback.
        let result = match unsafe { error.as_ref() } {
            Some(error) => Err(format!(
                "无法打开辅助功能设置：{}",
                error.localizedDescription()
            )),
            None => Ok(()),
        };
        complete(result);
    });
    NSWorkspace::sharedWorkspace().openURL_configuration_completionHandler(
        &url,
        &configuration,
        Some(&completion),
    );
}
