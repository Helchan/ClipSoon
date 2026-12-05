//! Windows-only "plain text compatibility" for selected target applications.
//!
//! A single out-of-context `SetWinEventHook(EVENT_SYSTEM_FOREGROUND, ...)` watch
//! is installed for the process lifetime of the setting being enabled. When one
//! of the configured executables takes the foreground, the clipboard text is
//! rewritten as a single `CF_UNICODETEXT` + `ClipSoon.InternalWrite` transaction
//! after an 80 ms re-check. No keys are sent, no history rows are touched.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::Duration;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::DataExchange::{EmptyClipboard, SetClipboardData};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetForegroundWindow, PeekMessageW, PostThreadMessageW, TranslateMessage,
    EVENT_SYSTEM_FOREGROUND, MSG, PM_NOREMOVE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    WM_QUIT,
};

use super::clipboard::{
    files_present, internal_marker_present, private_content_present, read_text_formats_locked,
};
use super::pure::{encode_ascii_nul, encode_utf16le_nul, normalize_newlines_to_crlf};
use super::target::window_executable_path;
use super::win32::{
    alloc_global, error_text, formats, free_global, hwnd_to_u64, last_error, next_message,
    sleep_ms, ClipboardLock,
};

// `SetWinEventHook` / `UnhookWinEvent` live in windows-sys' `Win32_UI_Accessibility`
// feature, which this crate does not enable. Declaring the two entry points here
// keeps the feature set unchanged; the signatures match windows-sys 0.61.
/// Mirrors `HWINEVENTHOOK`.
type WinEventHook = *mut core::ffi::c_void;
/// Mirrors `WINEVENTPROC`.
type WinEventProc = Option<unsafe extern "system" fn(WinEventHook, u32, HWND, i32, i32, u32, u32)>;

#[link(name = "user32")]
extern "system" {
    fn SetWinEventHook(
        event_min: u32,
        event_max: u32,
        module: *mut core::ffi::c_void,
        callback: WinEventProc,
        process_id: u32,
        thread_id: u32,
        flags: u32,
    ) -> WinEventHook;
    fn UnhookWinEvent(hook: WinEventHook) -> i32;
}

const CF_UNICODETEXT: u32 = 13;
const SETTLE_AFTER_FOREGROUND_MS: u64 = 80;
const WRITE_OPEN_DELAYS_MS: [u64; 4] = [0, 5, 15, 30];
const READ_OPEN_DELAYS_MS: [u64; 3] = [0, 5, 15];

#[derive(Default)]
struct CompatConfig {
    enabled: bool,
    /// Normalised, lower-case full executable paths.
    targets: Vec<String>,
}

static CONFIG: Mutex<CompatConfig> = Mutex::new(CompatConfig {
    enabled: false,
    targets: Vec::new(),
});
/// Bumped whenever the active target changes, so a late 80 ms timer is dropped.
static GENERATION: AtomicU64 = AtomicU64::new(0);
struct ActiveTarget {
    /// Normalised, lower-case full executable path.
    identity: String,
    /// HWND captured when the target took the foreground.
    window: u64,
}

static ACTIVE_TARGET: Mutex<Option<ActiveTarget>> = Mutex::new(None);
static JOBS: OnceLock<mpsc::Sender<u64>> = OnceLock::new();

struct HookState {
    thread_id: u32,
    hook: isize,
    handle: std::thread::JoinHandle<()>,
}

static HOOK: Mutex<Option<HookState>> = Mutex::new(None);

/// Update the setting (idempotent). At most one WinEvent hook exists per process.
pub fn set_plain_text_compat(enabled: bool, targets: Vec<String>) {
    let normalized = normalize_targets(&targets);
    let should_watch = enabled && !normalized.is_empty();
    {
        let mut config = lock_config();
        config.enabled = enabled;
        config.targets = normalized;
    }
    bump_generation();
    *lock_active() = None;

    if should_watch {
        ensure_hook();
        // Run one check immediately for the current foreground (backend-spec §7).
        // SAFETY: read-only foreground query.
        let hwnd = unsafe { GetForegroundWindow() };
        if !hwnd.is_null() {
            schedule(hwnd);
        }
    } else {
        remove_hook();
    }
}

fn lock_config() -> std::sync::MutexGuard<'static, CompatConfig> {
    CONFIG
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lock_active() -> std::sync::MutexGuard<'static, Option<ActiveTarget>> {
    ACTIVE_TARGET
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn bump_generation() -> u64 {
    // Relaxed is not enough: the generation is the cross-thread cancellation flag.
    GENERATION.fetch_add(1, Ordering::SeqCst) + 1
}

fn normalize_targets(targets: &[String]) -> Vec<String> {
    crate::settings::normalize_windows_app_paths(targets)
        .into_iter()
        .map(|path| normalize_identity(&path))
        .collect()
}

fn normalize_identity(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

// ── Hook lifecycle ────────────────────────────────────────────────────────────

fn ensure_hook() {
    let mut hook = HOOK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if hook.is_some() {
        return;
    }
    let (sender, receiver) = mpsc::channel::<Result<(isize, u32), String>>();
    let spawned = std::thread::Builder::new()
        .name("clipsoon-plaintext-hook".into())
        .spawn(move || hook_thread(sender));
    let handle = match spawned {
        Ok(handle) => handle,
        Err(_) => return,
    };
    match receiver.recv_timeout(Duration::from_secs(3)) {
        Ok(Ok((hook_value, thread_id))) => {
            *hook = Some(HookState {
                thread_id,
                hook: hook_value,
                handle,
            });
        }
        _ => {
            // The thread failed to install the hook; let it exit cleanly.
            drop(receiver);
            let _ = handle.join();
        }
    }
}

fn remove_hook() {
    let state = {
        let mut guard = HOOK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.take()
    };
    if let Some(state) = state {
        // SAFETY: teardown of the hook installed on that thread. Posting WM_QUIT
        // ends its message loop; UnhookWinEvent may be called from any thread.
        unsafe {
            for _ in 0..20 {
                if PostThreadMessageW(state.thread_id, WM_QUIT, 0, 0) != 0 {
                    break;
                }
                sleep_ms(5);
            }
            UnhookWinEvent(state.hook as WinEventHook);
        }
        let _ = state.handle.join();
    }
}

fn hook_thread(startup: mpsc::Sender<Result<(isize, u32), String>>) {
    // SAFETY: out-of-context hook, installed from the thread that runs the
    // message loop below. Ids 0/0 mean "all processes / all threads".
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            std::ptr::null_mut(),
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if hook.is_null() {
        let _ = startup.send(Err("无法启动目标应用纯文本兼容监测".into()));
        return;
    }
    // Force the thread message queue into existence before reporting success so
    // `PostThreadMessageW(WM_QUIT)` is guaranteed to reach this thread.
    let mut message = MSG::default();
    // SAFETY: PM_NOREMOVE only creates the queue; `message` is writable.
    unsafe {
        PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
    }
    // SAFETY: returns the id of the calling thread.
    let thread_id = unsafe { GetCurrentThreadId() };
    let _ = startup.send(Ok((hook as isize, thread_id)));

    while let Some(message) = next_message() {
        // SAFETY: standard message dispatch; out-of-context callbacks are
        // delivered while dispatching.
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    // SAFETY: the hook was installed by this thread.
    unsafe {
        UnhookWinEvent(hook);
    }
}

/// `SetWinEventHook` callback; must never block on the clipboard.
///
/// # Safety
/// Called by the OS from the hook thread with valid primitive arguments.
unsafe extern "system" fn win_event_proc(
    _hook: WinEventHook,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if event != EVENT_SYSTEM_FOREGROUND || hwnd.is_null() || id_object != 0 || id_child != 0 {
        return;
    }
    schedule(hwnd);
}

// ── Generation / debounce ─────────────────────────────────────────────────────

fn schedule(hwnd: HWND) {
    let targets = {
        let config = lock_config();
        if !config.enabled || config.targets.is_empty() {
            drop(config);
            clear_active();
            return;
        }
        config.targets.clone()
    };

    let Some(path) = window_executable_path(hwnd) else {
        clear_active();
        return;
    };
    let identity = normalize_identity(&path);
    if !targets.contains(&identity) {
        clear_active();
        return;
    }

    {
        let mut active = lock_active();
        if active
            .as_ref()
            .map(|active| active.identity == identity)
            .unwrap_or(false)
        {
            // Same target as the current foreground: convert only once per entry.
            return;
        }
        *active = Some(ActiveTarget {
            identity,
            window: hwnd_to_u64(hwnd),
        });
    }

    let generation = bump_generation();
    let sender = JOBS.get_or_init(spawn_worker);
    let _ = sender.send(generation);
}

fn clear_active() {
    let mut active = lock_active();
    if active.take().is_some() {
        bump_generation();
    }
}

fn spawn_worker() -> mpsc::Sender<u64> {
    let (sender, receiver) = mpsc::channel::<u64>();
    let _ = std::thread::Builder::new()
        .name("clipsoon-plaintext-worker".into())
        .spawn(move || {
            for generation in receiver {
                sleep_ms(SETTLE_AFTER_FOREGROUND_MS);
                if GENERATION.load(Ordering::SeqCst) != generation {
                    continue;
                }
                // Re-check the foreground window and its executable after 80 ms.
                // SAFETY: read-only foreground query.
                let hwnd = unsafe { GetForegroundWindow() };
                if hwnd.is_null() {
                    continue;
                }
                let Some(path) = window_executable_path(hwnd) else {
                    continue;
                };
                let identity = normalize_identity(&path);
                let matches_captured_window = {
                    let active = lock_active();
                    active
                        .as_ref()
                        .map(|active| {
                            active.identity == identity && active.window == hwnd_to_u64(hwnd)
                        })
                        .unwrap_or(false)
                };
                if !matches_captured_window {
                    continue;
                }
                if GENERATION.load(Ordering::SeqCst) != generation {
                    continue;
                }
                if let Err(error) = normalize_clipboard_text() {
                    // Silent by design; only useful while debugging.
                    let _ = error;
                }
            }
        });
    sender
}

// ── Clipboard transaction ─────────────────────────────────────────────────────

fn normalize_clipboard_text() -> Result<(), String> {
    // Read phase: only text formats, no images / files / private content.
    let lock = ClipboardLock::open_with(std::ptr::null_mut(), &READ_OPEN_DELAYS_MS)?;
    let sequence = lock.sequence();
    if sequence == 0 {
        let _ = lock.close();
        return Ok(());
    }
    if internal_marker_present() || private_content_present() || files_present() {
        let _ = lock.close();
        return Ok(());
    }
    let Some(text) = read_text_formats_locked() else {
        let _ = lock.close();
        return Ok(());
    };
    let closed = lock.close();
    if closed.is_err() {
        return Ok(());
    }

    let normalized = normalize_newlines_to_crlf(&text);
    if normalized.is_empty() || normalized.contains('\0') {
        return Ok(());
    }
    write_normalized_text(&normalized, sequence)
}

fn write_normalized_text(text: &str, expected_sequence: u32) -> Result<(), String> {
    let formats = formats();
    if formats.internal_write == 0 {
        return Ok(());
    }
    let marker = uuid::Uuid::new_v4().simple().to_string();
    let entries: [(u32, Vec<u8>); 2] = [
        (CF_UNICODETEXT, encode_utf16le_nul(text)),
        (formats.internal_write, encode_ascii_nul(&marker)),
    ];

    let lock = ClipboardLock::open_with(std::ptr::null_mut(), &WRITE_OPEN_DELAYS_MS)?;
    if lock.sequence() != expected_sequence {
        let _ = lock.close();
        return Err("剪贴板内容在转换前已变化".into());
    }

    // Preallocate both blocks before emptying the clipboard, as in write_payload.
    let mut handles = Vec::with_capacity(entries.len());
    for (format, data) in &entries {
        match alloc_global(data) {
            Ok(handle) => handles.push((*format, handle)),
            Err(error) => {
                for (_, pending) in handles.drain(..) {
                    free_global(pending);
                }
                let _ = lock.close();
                return Err(error);
            }
        }
    }

    // SAFETY: the clipboard is locked by this thread.
    if unsafe { EmptyClipboard() } == 0 {
        for (_, handle) in handles.drain(..) {
            free_global(handle);
        }
        let error = format!("无法清空系统剪贴板：{}", error_text(last_error()));
        let _ = lock.close();
        return Err(error);
    }

    let mut failure: Option<String> = None;
    for (index, (format, handle)) in handles.iter().enumerate() {
        // SAFETY: on success the system owns the memory; on failure it stays ours.
        if unsafe { SetClipboardData(*format, *handle) }.is_null() {
            failure = Some(format!("无法写入系统剪贴板：{}", error_text(last_error())));
            for (_, pending) in handles.iter().skip(index) {
                free_global(*pending);
            }
            break;
        }
    }

    if let Some(error) = failure {
        // SAFETY: roll the single transaction back.
        unsafe {
            EmptyClipboard();
        }
        let _ = lock.close();
        return Err(error);
    }

    lock.close()?;
    Ok(())
}
