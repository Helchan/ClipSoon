//! Global hotkey service: a listen-only `CGEventTap` plus the macOS double tap
//! state machine from spec §2.2.
//!
//! The tap must be created and serviced on the same thread as the run loop that
//! owns it, so the whole service lives on a dedicated thread. `start` reports
//! the creation result back through a channel to keep the API synchronous.

use super::{
    capture_target, carbon, lock, monotonic_seconds, with_autorelease_pool, DEFAULT_DOUBLE_TAP_MS,
};
use crate::platform::{HotkeyConfig, HotkeySink};
use objc2_core_foundation::{kCFRunLoopCommonModes, CFMachPort, CFRetained, CFRunLoop};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// How long `start_hotkey_service` waits for the tap thread to report readiness.
const TAP_START_TIMEOUT: Duration = Duration::from_secs(5);

/// Binding used to neutralise the double-tap state machine while a Carbon
/// combination owns the hotkey.
const DISABLED_BINDING: &str = "double:__disabled__";

/// Virtual key code of `V`, used by the paste synthesizer (`paste.rs`).
pub(crate) const KEYCODE_V: u16 = 0x09;

static SHARED: OnceLock<Arc<HotkeyShared>> = OnceLock::new();
/// True once the tap thread owns a live run loop (or is in the middle of
/// creating one); guards against two services.
static WORKER_ACTIVE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The tap is created on this thread and must be re-enabled from the tap
    /// callback when the system disables it (timeout / secure input).
    static TAP: RefCell<Option<CFRetained<CFMachPort>>> = const { RefCell::new(None) };
}

struct HotkeyShared {
    machine: Mutex<HotkeyMachine>,
    sink: Mutex<Option<HotkeySink>>,
    /// Modifier state of the previous FlagsChanged event. macOS reports
    /// synthetic and some hardware modifier changes with keycode 0, so the
    /// transition must be derived from the flag bitmask, not the keycode.
    last_flags: Mutex<CGEventFlags>,
}

/// Start (or reconfigure) the global hotkey service.
///
/// Returns the spec §11.3 message when accessibility permission is missing and
/// a precise error when the event tap cannot be installed.
pub fn start_hotkey_service(config: HotkeyConfig, sink: HotkeySink) -> Result<(), String> {
    // The shared state is created for both binding kinds. A combo-only session
    // has no event tap, but it still needs the sink so a later settings change
    // can rebind the Carbon hotkey (previously the combo branch left `SHARED`
    // unset and `update_hotkey` returned early, leaving the old shortcut live).
    let shared = SHARED.get_or_init(|| {
        Arc::new(HotkeyShared {
            machine: Mutex::new(HotkeyMachine::new(
                DISABLED_BINDING,
                config.double_tap_interval_ms,
            )),
            sink: Mutex::new(None),
            last_flags: Mutex::new(CGEventFlags::empty()),
        })
    });

    // Combo bindings are registered with Carbon (`RegisterEventHotKey`), which
    // works without Accessibility permission; only double-tap detection needs
    // the event tap.
    if let Binding::Combo(keys) = parse_binding(&config.value) {
        *lock(&shared.sink) = Some(sink.clone());
        carbon::install(sink, &keys)?;
        lock(&shared.machine).configure(DISABLED_BINDING, config.double_tap_interval_ms);
        crate::logging::info(format_args!(
            "carbon hotkey registered without accessibility: {}",
            config.value
        ));
        return Ok(());
    }

    {
        // Settings can change between two calls: rebuild the state machine but
        // keep the listener untouched (§2.2 "设置热更新").
        let mut machine = lock(&shared.machine);
        machine.configure(&config.value, config.double_tap_interval_ms);
    }
    *lock(&shared.sink) = Some(sink);
    let _ = carbon::uninstall();
    install_tap_service()
}

/// Apply a new hotkey configuration to the running service.
pub fn update_hotkey(config: HotkeyConfig) -> Result<(), String> {
    let Some(shared) = SHARED.get() else {
        // Nothing is running yet; the next `start_hotkey_service` picks up the
        // configuration that the app passes in.
        return Ok(());
    };

    if let Binding::Combo(keys) = parse_binding(&config.value) {
        // A missing sink means the service never finished starting; fail loud
        // instead of leaving the previous shortcut silently active.
        let sink = lock(&shared.sink)
            .clone()
            .ok_or_else(|| "热键服务尚未就绪".to_string())?;
        carbon::install(sink, &keys)?;
        lock(&shared.machine).configure(DISABLED_BINDING, config.double_tap_interval_ms);
        crate::logging::info(format_args!("carbon hotkey rebound: {}", config.value));
        // A previous double-tap tap keeps running but its binding is disabled.
        return Ok(());
    }

    carbon::uninstall()?;
    lock(&shared.machine).configure(&config.value, config.double_tap_interval_ms);
    if !WORKER_ACTIVE.load(Ordering::SeqCst) {
        // Retry silently: the user may have granted accessibility permission
        // since the last attempt, and settings changes must not fail because of it.
        if let Err(error) = install_tap_service() {
            crate::logging::warn(format_args!("hotkey tap still unavailable: {error}"));
        }
    }
    Ok(())
}

/// Whether the registered combination or double-tap listener is running.
pub fn hotkey_service_running() -> bool {
    carbon::is_active() || WORKER_ACTIVE.load(Ordering::SeqCst)
}

/// Create the event tap on its own thread and wait for the outcome.
fn install_tap_service() -> Result<(), String> {
    if WORKER_ACTIVE.load(Ordering::SeqCst) {
        return Ok(());
    }
    if !super::accessibility_trusted() {
        return Err("需要在系统设置中授予 ClipSoon 辅助功能权限".into());
    }
    if WORKER_ACTIVE.swap(true, Ordering::SeqCst) {
        return Ok(());
    }

    let (sender, receiver) = std::sync::mpsc::channel::<Result<(), String>>();
    let spawned = std::thread::Builder::new()
        .name("clipsoon-hotkey".into())
        .spawn(move || run_tap_thread(sender));
    if let Err(error) = spawned {
        WORKER_ACTIVE.store(false, Ordering::SeqCst);
        return Err(format!("全局快捷键不可用：无法启动监听线程：{error}"));
    }

    let outcome = match receiver.recv_timeout(TAP_START_TIMEOUT) {
        Ok(outcome) => outcome,
        Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => {
            Err("全局快捷键不可用：键盘事件监听启动失败".to_string())
        }
    };
    if outcome.is_err() {
        WORKER_ACTIVE.store(false, Ordering::SeqCst);
    }
    outcome
}

/// Thread body: install the tap, attach it to this thread's run loop, run.
fn run_tap_thread(sender: std::sync::mpsc::Sender<Result<(), String>>) {
    // SAFETY: the callback below is `tap_callback`, which never unwinds and
    // treats `user_info` as opaque (we pass null).
    let tap = unsafe {
        let mask = cg_event_mask_bit(CGEventType::FlagsChanged.0)
            | cg_event_mask_bit(CGEventType::KeyDown.0)
            | cg_event_mask_bit(CGEventType::KeyUp.0);
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            mask,
            Some(tap_callback),
            std::ptr::null_mut(),
        )
    };
    let Some(tap) = tap else {
        let _ = sender.send(Err("全局快捷键不可用：无法创建键盘事件监听".into()));
        return;
    };
    TAP.with(|slot| {
        *slot.borrow_mut() = Some(tap);
    });

    let source = TAP.with(|slot| {
        let borrow = slot.borrow();
        let tap = borrow.as_ref()?;
        CFMachPort::new_run_loop_source(None, Some(tap), 0)
    });
    let Some(source) = source else {
        let _ = sender.send(Err("全局快捷键不可用：无法创建运行循环源".into()));
        return;
    };
    let Some(run_loop) = CFRunLoop::current() else {
        let _ = sender.send(Err("全局快捷键不可用：无法获取运行循环".into()));
        return;
    };
    run_loop.add_source(Some(&source), unsafe {
        // SAFETY: read-only CFRunLoopMode global owned by CoreFoundation.
        kCFRunLoopCommonModes
    });
    TAP.with(|slot| {
        if let Some(tap) = slot.borrow().as_ref() {
            CGEvent::tap_enable(tap, true);
        }
    });

    let _ = sender.send(Ok(()));
    // Serves the tap until the process exits.
    CFRunLoop::run();
}

/// `CGEventMaskBit(CGEventType)`: one bit per event type.
fn cg_event_mask_bit(event_type: u32) -> u64 {
    1u64 << event_type
}

/// Event tap callback. Runs synchronously on the tap thread, which is exactly
/// where the target snapshot must be captured (§4.1 requires it before the
/// panel opens).
unsafe extern "C-unwind" fn tap_callback(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event: NonNull<CGEvent>,
    _user_info: *mut c_void,
) -> *mut CGEvent {
    let raw = event.as_ptr();

    if hotkey_debug() {
        let raw_keycode = CGEvent::integer_value_field(
            unsafe { raw.as_ref() },
            CGEventField::KeyboardEventKeycode,
        );
        let raw_flags = CGEvent::flags(unsafe { raw.as_ref() });
        crate::logging::info(format_args!(
            "hotkey tap event type={event_type:?} keycode={raw_keycode} flags={raw_flags:?}"
        ));
    }
    if event_type == CGEventType::TapDisabledByTimeout
        || event_type == CGEventType::TapDisabledByUserInput
    {
        // The system disabled the tap (slow callback or secure input): re-arm it.
        TAP.with(|slot| {
            if let Ok(borrow) = slot.try_borrow() {
                if let Some(tap) = borrow.as_ref() {
                    CGEvent::tap_enable(tap, true);
                }
            }
        });
        return raw;
    }

    // A panic must never unwind into the CoreGraphics callback.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        handle_event(event_type, raw)
    }));
    raw
}

fn handle_event(event_type: CGEventType, event: *mut CGEvent) {
    // SAFETY: the tap owns `event` for the duration of the callback.
    let Some(event) = (unsafe { event.as_ref() }) else {
        return;
    };
    let keycode =
        CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode) as u16;
    let at = monotonic_seconds();

    match event_type {
        CGEventType::FlagsChanged => {
            let flags = CGEvent::flags(Some(event));
            if !dispatch_flag_transitions(flags, at) {
                // Some keyboard layouts report a single modifier toggle without
                // changing a tracked bit; fall back to the keycode table.
                if let Some((name, pressed)) = modifier_state(keycode, flags) {
                    dispatch(name, pressed, at);
                }
            }
        }
        CGEventType::KeyDown => {
            // Ignore OS auto-repeat, mirroring the state machine's own guard.
            if CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventAutorepeat) != 0
            {
                return;
            }
            if let Some(name) = key_name(keycode) {
                dispatch(name, true, at);
            }
        }
        CGEventType::KeyUp => {
            if let Some(name) = key_name(keycode) {
                dispatch(name, false, at);
            }
        }
        _ => {}
    }
}

/// Dispatch every modifier whose flag bit changed since the previous
/// `FlagsChanged` event. Returns true when at least one transition was sent.
fn dispatch_flag_transitions(flags: CGEventFlags, at: f64) -> bool {
    let Some(shared) = SHARED.get() else {
        return false;
    };
    let previous = {
        let mut last = lock(&shared.last_flags);
        let previous = *last;
        *last = flags;
        previous
    };
    let tracked = [
        ("meta", CGEventFlags::MaskCommand),
        ("shift", CGEventFlags::MaskShift),
        ("ctrl", CGEventFlags::MaskControl),
        ("alt", CGEventFlags::MaskAlternate),
    ];
    let mut dispatched = false;
    for (name, mask) in tracked {
        let now = flags.contains(mask);
        let before = previous.contains(mask);
        if now != before {
            dispatch(name, now, at);
            dispatched = true;
        }
    }
    dispatched
}

/// Feed one canonical key transition into the state machine and fire the sink
/// when the binding completes.
/// `CLIPSOON_HOTKEY_DEBUG=1` traces every key transition the tap observes.
fn hotkey_debug() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("CLIPSOON_HOTKEY_DEBUG").is_some())
}

fn dispatch(name: &str, pressed: bool, at: f64) {
    if hotkey_debug() {
        crate::logging::info(format_args!("hotkey event {name} pressed={pressed}"));
    }
    let Some(shared) = SHARED.get() else {
        return;
    };
    let triggered = {
        let mut machine = lock(&shared.machine);
        if pressed {
            machine.press(name, at)
        } else {
            machine.release(name, at)
        }
    };
    if triggered {
        fire(shared);
    }
}

/// Invoke the app callback with a freshly captured target. Both the snapshot and
/// the callback run on the tap thread, before the panel takes focus.
fn fire(shared: &Arc<HotkeyShared>) {
    let sink = lock(&shared.sink).clone();
    let Some(sink) = sink else {
        return;
    };
    let target = std::panic::catch_unwind(capture_target)
        .ok()
        .flatten()
        .unwrap_or_default();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        with_autorelease_pool(|| sink(target));
    }));
}

/// Modifier key code → (canonical name, flag that reports it as pressed).
fn modifier_state(keycode: u16, flags: CGEventFlags) -> Option<(&'static str, bool)> {
    let (name, mask) = match keycode {
        // Command (left / right)
        0x37 | 0x36 => ("meta", CGEventFlags::MaskCommand),
        // Shift (left / right)
        0x38 | 0x3C => ("shift", CGEventFlags::MaskShift),
        // Control (left / right)
        0x3B | 0x3E => ("ctrl", CGEventFlags::MaskControl),
        // Option (left / right)
        0x3A | 0x3D => ("alt", CGEventFlags::MaskAlternate),
        _ => return None,
    };
    Some((name, flags.contains(mask)))
}

/// Virtual key code → canonical key name used by `combo:` specs.
fn key_name(keycode: u16) -> Option<&'static str> {
    Some(match keycode {
        0x00 => "a",
        0x0B => "b",
        0x08 => "c",
        0x02 => "d",
        0x0E => "e",
        0x03 => "f",
        0x05 => "g",
        0x04 => "h",
        0x22 => "i",
        0x26 => "j",
        0x28 => "k",
        0x25 => "l",
        0x2E => "m",
        0x2D => "n",
        0x1F => "o",
        0x23 => "p",
        0x0C => "q",
        0x0F => "r",
        0x01 => "s",
        0x11 => "t",
        0x20 => "u",
        0x09 => "v",
        0x0D => "w",
        0x07 => "x",
        0x10 => "y",
        0x06 => "z",
        0x12 => "1",
        0x13 => "2",
        0x14 => "3",
        0x15 => "4",
        0x17 => "5",
        0x16 => "6",
        0x1A => "7",
        0x1C => "8",
        0x19 => "9",
        0x1D => "0",
        0x31 => "space",
        0x24 => "return",
        0x30 => "tab",
        0x35 => "escape",
        0x33 => "backspace",
        0x75 => "delete",
        0x73 => "home",
        0x77 => "end",
        0x74 => "pageup",
        0x79 => "pagedown",
        0x7B => "left",
        0x7C => "right",
        0x7D => "down",
        0x7E => "up",
        0x7A => "f1",
        0x78 => "f2",
        0x63 => "f3",
        0x76 => "f4",
        0x60 => "f5",
        0x61 => "f6",
        0x62 => "f7",
        0x64 => "f8",
        0x65 => "f9",
        0x6D => "f10",
        0x67 => "f11",
        0x6F => "f12",
        0x18 => "=",
        0x1B => "-",
        0x1E => "]",
        0x21 => "[",
        0x27 => "'",
        0x29 => ";",
        0x2A => "\\",
        0x2B => ",",
        0x2C => "/",
        0x2F => ".",
        0x32 => "`",
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Pure state machine (spec §2.2), no AppKit involved: unit-testable.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum Binding {
    /// `double:<modifier>` — trigger on two quick taps of one modifier.
    Double(String),
    /// `combo:<modifier>+<key>` — trigger as soon as all keys are held.
    Combo(Vec<String>),
}

/// Port of `clipsoon.system.HotkeyStateMachine`.
pub(crate) struct HotkeyMachine {
    binding: Binding,
    interval: f64,
    pressed: HashMap<String, f64>,
    press_started: Option<f64>,
    last_tap: Option<f64>,
    chorded: bool,
    combo_latched: bool,
}

impl HotkeyMachine {
    pub(crate) fn new(spec: &str, interval_ms: i64) -> Self {
        let mut machine = Self {
            binding: Binding::Double("ctrl".into()),
            interval: 0.42,
            pressed: HashMap::new(),
            press_started: None,
            last_tap: None,
            chorded: false,
            combo_latched: false,
        };
        machine.configure(spec, interval_ms);
        machine
    }

    /// Rebuild the machine for a new spec; the listener itself is untouched.
    pub(crate) fn configure(&mut self, spec: &str, interval_ms: i64) {
        let interval_ms = if interval_ms <= 0 {
            DEFAULT_DOUBLE_TAP_MS
        } else {
            interval_ms
        };
        self.interval = (interval_ms as f64 / 1000.0).clamp(0.18, 0.9);
        self.pressed.clear();
        self.press_started = None;
        self.last_tap = None;
        self.chorded = false;
        self.combo_latched = false;
        self.binding = parse_binding(spec);
    }

    /// Returns true when this press completes the binding.
    pub(crate) fn press(&mut self, raw_key: &str, at: f64) -> bool {
        let key = canonical_key(raw_key);
        if key.is_empty() {
            return false;
        }
        self.prune_stale(at);
        // Auto-repeat of an already held key is ignored.
        if self.pressed.contains_key(&key) {
            return false;
        }

        if let Binding::Double(target) = &self.binding {
            if &key == target {
                self.press_started = Some(at);
                self.chorded = !self.pressed.is_empty();
            } else {
                if self.pressed.contains_key(target) {
                    self.chorded = true;
                }
                // Any other key interrupts the double tap.
                self.last_tap = None;
            }
        }

        self.pressed.insert(key, at);

        if let Binding::Combo(keys) = &self.binding {
            if !self.combo_latched && keys.iter().all(|key| self.pressed.contains_key(key)) {
                self.combo_latched = true;
                return true;
            }
        }
        false
    }

    /// Returns true when this release completes the binding.
    pub(crate) fn release(&mut self, raw_key: &str, at: f64) -> bool {
        let key = canonical_key(raw_key);
        if !self.pressed.contains_key(&key) {
            return false;
        }

        let mut triggered = false;
        if let Binding::Double(target) = &self.binding {
            if &key == target {
                let duration = match self.press_started {
                    Some(started) => at - started,
                    // No recorded press start: always an invalid tap.
                    None => self.interval + 1.0,
                };
                let valid_tap = !self.chorded && duration >= 0.0 && duration <= self.interval;
                if valid_tap {
                    match self.last_tap {
                        Some(previous) if at - previous <= self.interval => {
                            self.last_tap = None;
                            triggered = true;
                        }
                        _ => self.last_tap = Some(at),
                    }
                } else {
                    self.last_tap = None;
                }
                self.press_started = None;
                self.chorded = false;
            }
        }

        self.pressed.remove(&key);

        if self.combo_latched {
            if let Binding::Combo(keys) = &self.binding {
                if !keys.iter().all(|key| self.pressed.contains_key(key)) {
                    self.combo_latched = false;
                }
            }
        }
        triggered
    }

    /// Drop keys whose key-up was lost (`stale_after = max(1.0, 2 * interval)`).
    fn prune_stale(&mut self, at: f64) {
        let stale_after = (self.interval * 2.0).max(1.0);
        let stale: Vec<String> = self
            .pressed
            .iter()
            .filter(|(_, pressed_at)| at - **pressed_at > stale_after)
            .map(|(key, _)| key.clone())
            .collect();
        if stale.is_empty() {
            return;
        }

        for key in stale {
            self.pressed.remove(&key);
            if let Binding::Double(target) = &self.binding {
                if &key == target {
                    self.press_started = None;
                    self.chorded = false;
                    self.last_tap = None;
                }
            }
        }
        if self.combo_latched {
            if let Binding::Combo(keys) = &self.binding {
                if !keys.iter().all(|key| self.pressed.contains_key(key)) {
                    self.combo_latched = false;
                }
            }
        }
    }
}

/// `casefold()`, strip a `key.` prefix and fold pynput spellings (§2.2).
fn canonical_key(raw: &str) -> String {
    let lowered = raw.trim().to_lowercase();
    let key = lowered.strip_prefix("key.").unwrap_or(&lowered);
    match key {
        "control" | "ctrl_l" | "ctrl_r" => "ctrl".into(),
        "shift_l" | "shift_r" => "shift".into(),
        "alt_l" | "alt_r" | "option" => "alt".into(),
        "alt_gr" => "altgr".into(),
        "cmd" | "cmd_l" | "cmd_r" | "command" | "meta_l" | "meta_r" | "super" | "win" => {
            "meta".into()
        }
        "enter" => "return".into(),
        "esc" => "escape".into(),
        "del" => "delete".into(),
        "pgup" => "pageup".into(),
        "pgdn" => "pagedown".into(),
        other => other.to_string(),
    }
}

fn is_modifier(key: &str) -> bool {
    matches!(key, "ctrl" | "shift" | "alt" | "meta")
}

/// Parse `double:<modifier>` / `combo:<modifier>[+<key>]`; anything invalid falls
/// back to `double:ctrl`, mirroring `AppSettings::validated`.
fn parse_binding(spec: &str) -> Binding {
    let value = spec.trim();

    if let Some(rest) = value.strip_prefix("double:") {
        let name = canonical_key(rest);
        if is_modifier(&name) {
            return Binding::Double(name);
        }
        return Binding::Double("ctrl".into());
    }

    if let Some(rest) = value.strip_prefix("combo:") {
        let mut keys: Vec<String> = rest
            .split('+')
            .map(canonical_key)
            .filter(|key| !key.is_empty())
            .collect();
        let modifiers = keys.iter().filter(|key| is_modifier(key)).count();
        if modifiers > 0 && keys.len() > modifiers {
            keys.sort();
            keys.dedup();
            return Binding::Combo(keys);
        }
    }

    Binding::Double("ctrl".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_key_folds_aliases() {
        assert_eq!(canonical_key("Control"), "ctrl");
        assert_eq!(canonical_key("ctrl_r"), "ctrl");
        assert_eq!(canonical_key("key.shift_l"), "shift");
        assert_eq!(canonical_key("cmd"), "meta");
        assert_eq!(canonical_key("Option"), "alt");
        assert_eq!(canonical_key("Space"), "space");
    }

    #[test]
    fn parsing_double_and_combo() {
        assert_eq!(parse_binding("double:ctrl"), Binding::Double("ctrl".into()));
        assert_eq!(parse_binding("double:meta"), Binding::Double("meta".into()));
        assert_eq!(
            parse_binding("combo:ctrl+shift+space"),
            Binding::Combo(vec!["ctrl".into(), "shift".into(), "space".into()])
        );
        // Invalid values fall back to the macOS default.
        assert_eq!(parse_binding("combo:ctrl"), Binding::Double("ctrl".into()));
        assert_eq!(parse_binding("nonsense"), Binding::Double("ctrl".into()));
        assert_eq!(
            parse_binding("double:hyper"),
            Binding::Double("ctrl".into())
        );
    }

    #[test]
    fn double_tap_triggers_within_interval() {
        let mut machine = HotkeyMachine::new("double:ctrl", 420);
        assert!(!machine.press("ctrl", 1.000));
        assert!(!machine.release("ctrl", 1.050));
        assert!(!machine.press("ctrl", 1.200));
        assert!(machine.release("ctrl", 1.250));
        // The pair is consumed: a third tap starts over.
        assert!(!machine.press("ctrl", 1.300));
        assert!(!machine.release("ctrl", 1.350));
    }

    #[test]
    fn double_tap_respects_interval_and_slow_taps() {
        let mut machine = HotkeyMachine::new("double:ctrl", 420);
        assert!(!machine.press("ctrl", 0.0));
        assert!(!machine.release("ctrl", 0.05));
        // Second tap arrives after the interval since the first release.
        assert!(!machine.press("ctrl", 1.0));
        assert!(!machine.release("ctrl", 1.05));
    }

    #[test]
    fn long_press_is_not_a_tap() {
        let mut machine = HotkeyMachine::new("double:ctrl", 420);
        assert!(!machine.press("ctrl", 0.0));
        // Holding the modifier longer than the interval invalidates the tap.
        assert!(!machine.release("ctrl", 0.9));
        assert!(!machine.press("ctrl", 1.0));
        assert!(!machine.release("ctrl", 1.05));
    }

    #[test]
    fn chorded_modifier_does_not_count_as_tap() {
        let mut machine = HotkeyMachine::new("double:ctrl", 420);
        assert!(!machine.press("shift", 0.0));
        assert!(!machine.press("ctrl", 0.05));
        assert!(!machine.release("ctrl", 0.10));
        assert!(!machine.release("shift", 0.12));
        // A clean tap afterwards must not pair with the chorded one.
        assert!(!machine.press("ctrl", 0.20));
        assert!(!machine.release("ctrl", 0.25));
    }

    #[test]
    fn other_keys_interrupt_double_tap() {
        let mut machine = HotkeyMachine::new("double:ctrl", 420);
        assert!(!machine.press("ctrl", 0.0));
        assert!(!machine.release("ctrl", 0.05));
        assert!(!machine.press("a", 0.10));
        assert!(!machine.release("a", 0.12));
        assert!(!machine.press("ctrl", 0.20));
        assert!(!machine.release("ctrl", 0.25));
    }

    #[test]
    fn combo_triggers_on_key_down_and_relatches_after_release() {
        let mut machine = HotkeyMachine::new("combo:ctrl+shift+space", 420);
        assert!(!machine.press("ctrl", 0.0));
        assert!(!machine.press("shift", 0.01));
        assert!(machine.press("space", 0.02));
        // Holding the keys must not retrigger.
        assert!(!machine.press("space", 0.03));
        assert!(!machine.release("space", 0.10));
        assert!(machine.press("space", 0.20));
    }

    #[test]
    fn stale_keys_are_pruned() {
        let mut machine = HotkeyMachine::new("double:ctrl", 420);
        assert!(!machine.press("ctrl", 0.0));
        // No key-up was delivered; after max(1.0, 2 * interval) the key is dropped.
        assert!(!machine.press("ctrl", 1.5));
        assert!(!machine.release("ctrl", 1.55));
        assert!(!machine.press("ctrl", 1.6));
        assert!(machine.release("ctrl", 1.65));
    }

    #[test]
    fn interval_is_clamped_to_spec_bounds() {
        let machine = HotkeyMachine::new("double:ctrl", 5_000);
        assert!((machine.interval - 0.9).abs() < f64::EPSILON);
        let machine = HotkeyMachine::new("double:ctrl", 1);
        assert!((machine.interval - 0.18).abs() < f64::EPSILON);
        let machine = HotkeyMachine::new("double:ctrl", 420);
        assert!((machine.interval - 0.42).abs() < f64::EPSILON);
    }

    #[test]
    fn keycodes_cover_the_required_keys() {
        for (code, name) in [
            (0x00u16, "a"),
            (0x09, "v"),
            (0x06, "z"),
            (0x1D, "0"),
            (0x12, "1"),
            (0x19, "9"),
            (0x31, "space"),
            (0x24, "return"),
            (0x30, "tab"),
            (0x35, "escape"),
            (0x7B, "left"),
            (0x7C, "right"),
            (0x7D, "down"),
            (0x7E, "up"),
            (0x7A, "f1"),
            (0x6F, "f12"),
        ] {
            assert_eq!(key_name(code), Some(name), "keycode {code:#x}");
        }
        assert_eq!(key_name(0xFFFF), None);
    }

    #[test]
    fn modifier_states_follow_flags() {
        assert_eq!(
            modifier_state(0x3B, CGEventFlags::MaskControl),
            Some(("ctrl", true))
        );
        assert_eq!(
            modifier_state(0x3B, CGEventFlags::empty()),
            Some(("ctrl", false))
        );
        assert_eq!(
            modifier_state(0x37, CGEventFlags::MaskCommand),
            Some(("meta", true))
        );
        assert_eq!(modifier_state(0x7A, CGEventFlags::empty()), None);
    }

    #[test]
    fn paste_keycode_is_ansi_v() {
        // kVK_ANSI_V
        assert_eq!(KEYCODE_V, 0x09);
        assert_eq!(key_name(KEYCODE_V), Some("v"));
    }
}
