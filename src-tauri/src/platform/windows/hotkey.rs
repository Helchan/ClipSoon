//! Windows global hotkey host built on `RegisterHotKey`.
//!
//! A dedicated thread owns a message-only window, registers
//! `id = 1` with `MOD_NOREPEAT`, and translates `WM_HOTKEY` into a foreground
//! target snapshot. Hotkey updates are applied on the same thread with
//! `UnregisterHotKey` → `RegisterHotKey` and rolled back on failure.

use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, PostMessageW, WM_APP, WM_HOTKEY,
};

use super::pure::{parse_hotkey, HotkeySpec};
use super::target::capture_target;
use super::win32::{
    error_text, hwnd_from_u64, hwnd_to_u64, last_error, next_message, own_pid, MessageWindow,
};
use crate::platform::{HotkeyConfig, HotkeySink};

/// `REGISTERED_HOTKEY_ID` from backend-spec §12.
const HOTKEY_ID: i32 = 1;
/// Window message used to ask the hotkey thread to swap registrations.
const WM_UPDATE_HOTKEY: u32 = WM_APP + 1;

struct ServiceState {
    started: bool,
    ready: bool,
    hwnd: u64,
}

static SERVICE: Mutex<ServiceState> = Mutex::new(ServiceState {
    started: false,
    ready: false,
    hwnd: 0,
});

type PendingUpdate = (HotkeyConfig, mpsc::Sender<Result<(), String>>);

static PENDING: Mutex<Option<PendingUpdate>> = Mutex::new(None);

/// Start the hotkey host once. Returns the registration error to the caller so
/// the settings layer can roll the configuration back.
/// Windows registers the hotkey through `RegisterHotKey`; a failure is reported
/// when the configuration is saved, so there is no deferred "not installed" state.
pub fn hotkey_service_running() -> bool {
    true
}

pub fn start_hotkey_service(config: HotkeyConfig, sink: HotkeySink) -> Result<(), String> {
    let spec = parse_hotkey(&config.value)?;
    {
        let state = lock_state();
        if state.ready {
            return Ok(());
        }
        if state.started {
            return Err("全局快捷键正在启动".into());
        }
    }
    {
        let mut state = lock_state();
        state.started = true;
    }

    let (sender, receiver) = mpsc::channel::<Result<(), String>>();
    let spawned = std::thread::Builder::new()
        .name("clipsoon-hotkey-host".into())
        .spawn(move || hotkey_thread(spec, sink, sender));

    let result = match spawned {
        Err(error) => Err(format!("无法启动全局快捷键线程：{error}")),
        Ok(_handle) => match receiver.recv_timeout(Duration::from_secs(5)) {
            Ok(result) => result,
            Err(_) => Err("全局快捷键启动超时".into()),
        },
    };

    let mut state = lock_state();
    if result.is_ok() {
        state.ready = true;
    } else {
        state.started = false;
    }
    result
}

/// Re-register the hotkey on the running host. Parsing errors are reported
/// before the current registration is touched.
pub fn update_hotkey(config: HotkeyConfig) -> Result<(), String> {
    parse_hotkey(&config.value)?;

    let hwnd = {
        let state = lock_state();
        if !state.ready {
            return Err("全局快捷键服务未启动".into());
        }
        hwnd_from_u64(state.hwnd)
    };

    let (sender, receiver) = mpsc::channel::<Result<(), String>>();
    {
        let mut pending = lock_pending();
        *pending = Some((config, sender));
    }

    // SAFETY: `hwnd` belongs to our hotkey thread, PostMessageW only queues data.
    let posted = unsafe { PostMessageW(hwnd, WM_UPDATE_HOTKEY, 0, 0) };
    if posted == 0 {
        let error = format!("无法更新全局快捷键：{}", error_text(last_error()));
        let _ = lock_pending().take();
        return Err(error);
    }

    match receiver.recv_timeout(Duration::from_secs(2)) {
        Ok(result) => result,
        Err(_) => {
            let _ = lock_pending().take();
            Err("全局快捷键更新超时".into())
        }
    }
}

fn lock_state() -> std::sync::MutexGuard<'static, ServiceState> {
    SERVICE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lock_pending() -> std::sync::MutexGuard<'static, Option<PendingUpdate>> {
    PENDING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn hotkey_thread(spec: HotkeySpec, sink: HotkeySink, startup: mpsc::Sender<Result<(), String>>) {
    let class_name = format!("ClipSoonHotkeyHost-{}", own_pid());
    let window = match MessageWindow::create(&class_name, "ClipSoon Hotkey Host") {
        Ok(window) => window,
        Err(error) => {
            let _ = startup.send(Err(error));
            return;
        }
    };
    let hwnd = window.hwnd();

    if let Err(error) = register(hwnd, spec) {
        let _ = startup.send(Err(error));
        return;
    }

    {
        let mut state = lock_state();
        state.hwnd = hwnd_to_u64(hwnd);
    }
    let _ = startup.send(Ok(()));

    let mut current = spec;
    while let Some(message) = next_message() {
        match message.message {
            WM_HOTKEY if message.wParam as i32 == HOTKEY_ID => activate(&sink),
            WM_UPDATE_HOTKEY => {
                let pending = lock_pending().take();
                if let Some((config, reply)) = pending {
                    let result = apply_update(hwnd, &mut current, &config);
                    let _ = reply.send(result);
                }
            }
            _ => {}
        }
    }

    // SAFETY: unregistering our own hotkey before the window is destroyed.
    unsafe {
        UnregisterHotKey(hwnd, HOTKEY_ID);
    }
}

fn register(hwnd: HWND, spec: HotkeySpec) -> Result<(), String> {
    // SAFETY: `hwnd` is our message-only window; the id is process-unique.
    let ok = unsafe { RegisterHotKey(hwnd, HOTKEY_ID, spec.register_modifiers(), spec.vk as u32) };
    if ok == 0 {
        Err(format!("无法注册全局快捷键：{}", error_text(last_error())))
    } else {
        Ok(())
    }
}

fn apply_update(hwnd: HWND, current: &mut HotkeySpec, config: &HotkeyConfig) -> Result<(), String> {
    let spec = parse_hotkey(&config.value)?;
    // SAFETY: dropping the old registration is required before registering a new
    // one on the same id.
    unsafe {
        UnregisterHotKey(hwnd, HOTKEY_ID);
    }
    match register(hwnd, spec) {
        Ok(()) => {
            *current = spec;
            Ok(())
        }
        Err(error) => {
            // Restore the confirmed registration so the user keeps a working hotkey.
            let _ = register(hwnd, *current);
            Err(error)
        }
    }
}

fn activate(sink: &HotkeySink) {
    // Capture the foreground window *before* our panel takes focus.
    let target = capture_target();
    // SAFETY: hand the foreground right granted by the hotkey input to this
    // process so the panel (or the restored target window) can be activated.
    unsafe {
        AllowSetForegroundWindow(own_pid());
    }
    // Always notify the UI, even without a usable target: the empty snapshot
    // means "no send target", and the hotkey still has to toggle the panel.
    let target = target.unwrap_or_default();
    // A panicking sink must not take the hotkey host down.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sink(target);
    }));
}
