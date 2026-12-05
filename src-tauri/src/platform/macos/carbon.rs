//! Carbon global hotkeys for `combo:` bindings.
//!
//! `RegisterEventHotKey` is the only macOS hotkey API that works **without**
//! Accessibility permission: the system matches the key combination itself and
//! posts `kEventHotKeyPressed` to the application event target, so ClipSoon can
//! be summoned by a shortcut even when the user never grants the TCC permission
//! that the event tap (double-tap detection) and synthetic `Cmd+V` require.
//!
//! Carbon expects to be called on the main thread, so registration and removal
//! are dispatched to the main queue and awaited through a channel.

use crate::platform::{HotkeySink, TargetSnapshot};
use std::ffi::c_void;
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

type OSStatus = i32;
type EventTargetRef = *mut c_void;
type EventRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHotKeyRef = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

/// Four-character code helper (`'keyb'` → 0x6B657962).
const fn fourcc(text: &[u8; 4]) -> u32 {
    ((text[0] as u32) << 24) | ((text[1] as u32) << 16) | ((text[2] as u32) << 8) | text[3] as u32
}

const K_EVENT_CLASS_KEYBOARD: u32 = fourcc(b"keyb");
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = fourcc(b"----");
const TYPE_EVENT_HOT_KEY_ID: u32 = fourcc(b"hkid");
const HOTKEY_SIGNATURE: u32 = fourcc(b"CLPS");

// Carbon modifier masks.
const CMD_KEY: u32 = 0x0100;
const SHIFT_KEY: u32 = 0x0200;
const OPTION_KEY: u32 = 0x0800;
const CONTROL_KEY: u32 = 0x1000;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: Option<unsafe extern "C" fn(*mut c_void, EventRef, *mut c_void) -> OSStatus>,
        num_types: usize,
        types: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> OSStatus;
    fn RegisterEventHotKey(
        hotkey_code: u32,
        modifiers: u32,
        id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> OSStatus;
    fn UnregisterEventHotKey(hotkey: EventHotKeyRef) -> OSStatus;
    fn GetEventParameter(
        event: EventRef,
        name: u32,
        desired_type: u32,
        out_type: *mut u32,
        buffer_size: usize,
        out_size: *mut usize,
        data: *mut c_void,
    ) -> OSStatus;
}

/// Carbon handles are only ever used on the main thread; wrapping them keeps the
/// statics `Sync` without encouraging cross-thread use.
#[derive(Clone, Copy)]
struct MainThreadHandle(*mut c_void);
// SAFETY: the value is only dereferenced inside main-queue closures.
unsafe impl Send for MainThreadHandle {}

static SINK: Mutex<Option<HotkeySink>> = Mutex::new(None);
static HANDLER: Mutex<Option<MainThreadHandle>> = Mutex::new(None);
static HOTKEY: Mutex<Option<MainThreadHandle>> = Mutex::new(None);

/// Carbon key code + modifier mask for a parsed `combo:` binding.
struct CarbonSpec {
    key_code: u32,
    modifiers: u32,
}

fn canonical_key(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

/// Reverse of the `key_name` table used by the event tap.
fn key_code_for(name: &str) -> Option<u32> {
    Some(match name {
        "a" => 0x00,
        "b" => 0x0B,
        "c" => 0x08,
        "d" => 0x02,
        "e" => 0x0E,
        "f" => 0x03,
        "g" => 0x05,
        "h" => 0x04,
        "i" => 0x22,
        "j" => 0x26,
        "k" => 0x28,
        "l" => 0x25,
        "m" => 0x2E,
        "n" => 0x2D,
        "o" => 0x1F,
        "p" => 0x23,
        "q" => 0x0C,
        "r" => 0x0F,
        "s" => 0x01,
        "t" => 0x11,
        "u" => 0x20,
        "v" => 0x09,
        "w" => 0x0D,
        "x" => 0x07,
        "y" => 0x10,
        "z" => 0x06,
        "1" => 0x12,
        "2" => 0x13,
        "3" => 0x14,
        "4" => 0x15,
        "5" => 0x17,
        "6" => 0x16,
        "7" => 0x1A,
        "8" => 0x1C,
        "9" => 0x19,
        "0" => 0x1D,
        "space" => 0x31,
        "enter" | "return" => 0x24,
        "tab" => 0x30,
        "escape" => 0x35,
        "backspace" => 0x33,
        "delete" => 0x75,
        "home" => 0x73,
        "end" => 0x77,
        "pageup" => 0x74,
        "pagedown" => 0x79,
        "left" => 0x7B,
        "right" => 0x7C,
        "down" => 0x7D,
        "up" => 0x7E,
        "f1" => 0x7A,
        "f2" => 0x78,
        "f3" => 0x63,
        "f4" => 0x76,
        "f5" => 0x60,
        "f6" => 0x61,
        "f7" => 0x62,
        "f8" => 0x64,
        "f9" => 0x65,
        "f10" => 0x6D,
        "f11" => 0x67,
        "f12" => 0x6F,
        "=" | "plus" => 0x18,
        "-" => 0x1B,
        "]" => 0x1E,
        "[" => 0x21,
        "'" => 0x27,
        ";" => 0x29,
        "\\" => 0x2A,
        "," => 0x2B,
        "/" => 0x2C,
        "." => 0x2F,
        "`" => 0x32,
        _ => return None,
    })
}

fn spec_for(binding: &[String]) -> Result<CarbonSpec, String> {
    let mut modifiers = 0u32;
    let mut key_code: Option<u32> = None;
    for key in binding {
        match key.as_str() {
            "ctrl" => modifiers |= CONTROL_KEY,
            "shift" => modifiers |= SHIFT_KEY,
            "alt" => modifiers |= OPTION_KEY,
            "meta" => modifiers |= CMD_KEY,
            other => {
                if key_code.is_some() {
                    return Err(format!("组合键只能包含一个普通键：{other}"));
                }
                key_code = Some(
                    key_code_for(&canonical_key(other))
                        .ok_or_else(|| format!("macOS 不支持该组合键：{other}"))?,
                );
            }
        }
    }
    let key_code = key_code.ok_or_else(|| "组合键缺少普通键".to_string())?;
    if modifiers == 0 {
        return Err("组合键必须包含 Ctrl/Shift/Alt/Command".into());
    }
    Ok(CarbonSpec {
        key_code,
        modifiers,
    })
}

/// `kEventHotKeyPressed` handler: capture the target and invoke the app callback.
unsafe extern "C" fn hotkey_handler(
    _call: *mut c_void,
    event: EventRef,
    _user_data: *mut c_void,
) -> OSStatus {
    let mut hotkey_id = EventHotKeyID {
        signature: 0,
        id: 0,
    };
    let status = GetEventParameter(
        event,
        K_EVENT_PARAM_DIRECT_OBJECT,
        TYPE_EVENT_HOT_KEY_ID,
        std::ptr::null_mut(),
        std::mem::size_of::<EventHotKeyID>(),
        std::ptr::null_mut(),
        (&raw mut hotkey_id).cast(),
    );
    if status != 0 || hotkey_id.signature != HOTKEY_SIGNATURE {
        return 0;
    }
    let sink = SINK.lock().map(|sink| sink.clone()).unwrap_or(None);
    let Some(sink) = sink else {
        return 0;
    };
    let target: TargetSnapshot = std::panic::catch_unwind(super::capture_target)
        .ok()
        .flatten()
        .unwrap_or_default();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        super::with_autorelease_pool(|| sink(target));
    }));
    0
}

/// Bookkeeping handed to the main-queue closure.
struct RegisterJob {
    spec: Option<CarbonSpec>,
    sink: Option<HotkeySink>,
    reply: mpsc::Sender<Result<(), String>>,
}

fn register_job(job: RegisterJob) {
    if let Some(sink) = job.sink {
        if let Ok(mut slot) = SINK.lock() {
            *slot = Some(sink);
        }
    }

    // Always drop the previous hotkey first so rebinding is idempotent.
    if let Ok(mut slot) = HOTKEY.lock() {
        if let Some(previous) = slot.take() {
            unsafe { UnregisterEventHotKey(previous.0) };
        }
    }

    let Some(spec) = job.spec else {
        let _ = job.reply.send(Ok(()));
        return;
    };

    let result = unsafe {
        let install_handler = HANDLER
            .lock()
            .map(|handler| handler.is_none())
            .unwrap_or(true);
        if install_handler {
            let types = [EventTypeSpec {
                event_class: K_EVENT_CLASS_KEYBOARD,
                event_kind: K_EVENT_HOT_KEY_PRESSED,
            }];
            let mut handler: EventHandlerRef = std::ptr::null_mut();
            let status = InstallEventHandler(
                GetApplicationEventTarget(),
                Some(hotkey_handler),
                1,
                types.as_ptr(),
                std::ptr::null_mut(),
                &mut handler,
            );
            if status != 0 {
                let _ = job
                    .reply
                    .send(Err(format!("无法安装全局快捷键处理器（错误码 {status}）")));
                return;
            }
            if let Ok(mut slot) = HANDLER.lock() {
                *slot = Some(MainThreadHandle(handler));
            }
        }

        let id = EventHotKeyID {
            signature: HOTKEY_SIGNATURE,
            id: 1,
        };
        let mut reference: EventHotKeyRef = std::ptr::null_mut();
        let status = RegisterEventHotKey(
            spec.key_code,
            spec.modifiers,
            id,
            GetApplicationEventTarget(),
            0,
            &mut reference,
        );
        if status != 0 {
            Err(format!(
                "无法注册全局快捷键（错误码 {status}），可能已被其他应用占用"
            ))
        } else {
            if let Ok(mut slot) = HOTKEY.lock() {
                *slot = Some(MainThreadHandle(reference));
            }
            Ok(())
        }
    };

    let _ = job.reply.send(result);
}

/// Run a registration job on the main thread and wait for its outcome.
///
/// Carbon's event manager is main-thread only, while Tauri commands run on a
/// worker thread, hence the hop through `run_on_main_thread`.
fn run_on_main(spec: Option<CarbonSpec>, sink: Option<HotkeySink>) -> Result<(), String> {
    let (reply, answer) = mpsc::channel();
    let job = RegisterJob { spec, sink, reply };
    match crate::platform::app_handle() {
        Some(app) => {
            app.run_on_main_thread(move || register_job(job))
                .map_err(|error| format!("无法在主线程注册全局快捷键：{error}"))?;
        }
        // Setup runs on the main thread already.
        None => register_job(job),
    }
    answer
        .recv_timeout(Duration::from_secs(3))
        .unwrap_or_else(|_| Err("注册全局快捷键超时".into()))
}

/// Registers (or replaces) the Carbon hotkey for a `combo:` binding.
pub fn install(sink: HotkeySink, binding: &[String]) -> Result<(), String> {
    let spec = spec_for(binding)?;
    run_on_main(Some(spec), Some(sink))
}

/// Removes the Carbon hotkey; safe to call when nothing is registered.
pub fn uninstall() -> Result<(), String> {
    run_on_main(None, None)
}

/// Whether a Carbon hotkey is currently registered.
pub fn is_active() -> bool {
    HOTKEY.lock().map(|slot| slot.is_some()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_combinations() {
        let spec = spec_for(&["ctrl".into(), "shift".into(), "space".into()]).unwrap();
        assert_eq!(spec.key_code, 0x31);
        assert_eq!(spec.modifiers, CONTROL_KEY | SHIFT_KEY);

        let spec = spec_for(&["meta".into(), "j".into()]).unwrap();
        assert_eq!(spec.key_code, 0x26);
        assert_eq!(spec.modifiers, CMD_KEY);

        // Shift + Command + C must map to the physical C key, not "space".
        let spec = spec_for(&["shift".into(), "meta".into(), "c".into()]).unwrap();
        assert_eq!(spec.key_code, 0x08);
        assert_eq!(spec.modifiers, SHIFT_KEY | CMD_KEY);
    }

    #[test]
    fn rejects_lone_modifiers_and_unknown_keys() {
        assert!(spec_for(&["ctrl".into()]).is_err());
        assert!(spec_for(&["ctrl".into(), "nope".into()]).is_err());
        assert!(spec_for(&["shift".into(), "a".into()]).is_ok());
    }
}
