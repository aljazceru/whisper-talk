use crate::error::{Result, WhisperTalkError};
use crate::types::RecordingMode;
use evdev::{AttributeSet, Device, EventType, KeyCode};
use parking_lot::Mutex;
use std::cmp::Reverse;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Keeps the listener responsive to stop() and rescan requests.
const POLL_TIMEOUT: Duration = Duration::from_millis(250);
/// A re-enumerating receiver emits a burst of udev events; rescan once it is quiet.
const RESCAN_SETTLE: Duration = Duration::from_secs(1);
const RETRY_INTERVAL: Duration = Duration::from_secs(1);
/// How long to hold out for a keyboard before settling for a device with mouse axes.
const MOUSE_AXES_GRACE: Duration = Duration::from_secs(5);

/// (left, right) variants of the modifiers a shortcut can use.
const MODIFIER_PAIRS: [(KeyCode, KeyCode); 4] = [
    (KeyCode::KEY_LEFTMETA, KeyCode::KEY_RIGHTMETA),
    (KeyCode::KEY_LEFTALT, KeyCode::KEY_RIGHTALT),
    (KeyCode::KEY_LEFTCTRL, KeyCode::KEY_RIGHTCTRL),
    (KeyCode::KEY_LEFTSHIFT, KeyCode::KEY_RIGHTSHIFT),
];

pub struct GlobalShortcuts {
    /// Second handle on the bound keyboard, used only to query which keys are
    /// down. EVIOCGKEY discards the key events queued on the handle it runs
    /// on, so it must never run on the one the listener reads.
    key_state: Arc<Mutex<Option<Device>>>,
    rescan_at: Arc<Mutex<Option<Instant>>>,
    shortcut: Shortcut,
    on_press: Arc<dyn Fn() + Send + Sync>,
    on_release: Arc<dyn Fn() + Send + Sync>,
    is_running: Arc<Mutex<bool>>,
    grab_mode: bool,
}

impl Clone for GlobalShortcuts {
    fn clone(&self) -> Self {
        Self {
            key_state: self.key_state.clone(),
            rescan_at: self.rescan_at.clone(),
            shortcut: self.shortcut.clone(),
            on_press: self.on_press.clone(),
            on_release: self.on_release.clone(),
            is_running: self.is_running.clone(),
            grab_mode: self.grab_mode,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Shortcut {
    pub modifiers: Vec<KeyCode>,
    pub key: KeyCode,
}

struct Candidate {
    path: PathBuf,
    name: String,
    key_count: usize,
    is_keyboard: bool,
    has_mouse_axes: bool,
}

impl Candidate {
    fn rank(&self) -> (bool, bool, usize, Reverse<&Path>) {
        (
            self.is_keyboard,
            !self.has_mouse_axes,
            self.key_count,
            Reverse(self.path.as_path()),
        )
    }
}

/// The device to listen on: "keyboard"-named first, then no mouse axes, then
/// most keys. A winner with mouse axes may be a mouse that exposes keyboard
/// keys, so it is only returned when `allow_mouse_axes`.
fn pick(candidates: Vec<Candidate>, allow_mouse_axes: bool) -> Option<Candidate> {
    candidates
        .into_iter()
        .max_by(|a, b| a.rank().cmp(&b.rank()))
        .filter(|best| allow_mouse_axes || !best.has_mouse_axes)
}

/// Modifiers of the chord, either side, that are physically down. Shift is
/// left out so typing a capital of the shortcut key is never logged.
fn held_chord_modifiers(shortcut: &Shortcut, keys: &AttributeSet<KeyCode>) -> Vec<KeyCode> {
    MODIFIER_PAIRS
        .iter()
        .filter(|(left, _)| *left != KeyCode::KEY_LEFTSHIFT && shortcut.modifiers.contains(left))
        .flat_map(|(left, right)| [*left, *right])
        .filter(|key| keys.contains(*key))
        .collect()
}

/// Logs a press of the shortcut key that did not trigger although part of
/// the chord was physically held: a sloppy chord, a right-hand modifier, or
/// modifier tracking that drifted from the keyboard.
fn log_near_miss(shortcut: &Shortcut, tracked: &[KeyCode], key_state: &Mutex<Option<Device>>) {
    let keys = key_state
        .lock()
        .as_ref()
        .and_then(|device| device.get_key_state().ok());
    let Some(keys) = keys else {
        return;
    };
    let held = held_chord_modifiers(shortcut, &keys);
    if !held.is_empty() {
        eprintln!(
            "Hotkey near miss: {:?} pressed with {:?} held (tracked {:?}), chord needs {:?}",
            shortcut.key, held, tracked, shortcut.modifiers
        );
    }
}

impl GlobalShortcuts {
    pub fn new(
        shortcut_str: &str,
        on_press: impl Fn() + Send + Sync + 'static,
        on_release: impl Fn() + Send + Sync + 'static,
        grab_mode: bool,
    ) -> Result<Self> {
        let shortcut = Self::parse_shortcut(shortcut_str)?;

        println!("Global shortcuts initialized: {:?}", shortcut);

        Ok(Self {
            key_state: Arc::new(Mutex::new(None)),
            rescan_at: Arc::new(Mutex::new(None)),
            shortcut,
            on_press: Arc::new(on_press),
            on_release: Arc::new(on_release),
            is_running: Arc::new(Mutex::new(false)),
            grab_mode,
        })
    }

    /// Re-pick the keyboard once udev has been quiet for `RESCAN_SETTLE`.
    pub fn rescan_soon(&self) {
        *self.rescan_at.lock() = Some(Instant::now() + RESCAN_SETTLE);
    }

    /// True while a modifier is physically down on the bound keyboard.
    pub fn modifiers_held(&self) -> bool {
        self.key_state
            .lock()
            .as_ref()
            .and_then(|device| device.get_key_state().ok())
            .is_some_and(|keys| {
                MODIFIER_PAIRS
                    .iter()
                    .any(|(left, right)| keys.contains(*left) || keys.contains(*right))
            })
    }

    /// Physical devices with enough keys to be a keyboard. `verbose` lists
    /// every device; once-a-second retries stay quiet.
    fn scan_keyboards(verbose: bool) -> Vec<Candidate> {
        let mut candidates = Vec::new();

        let entries: Vec<_> = match std::fs::read_dir("/dev/input") {
            Ok(entries) => entries.filter_map(|e| e.ok()).collect(),
            Err(e) => {
                if verbose {
                    eprintln!("Failed to read /dev/input: {}", e);
                }
                return candidates;
            }
        };

        if verbose {
            eprintln!("Scanning {} input devices...", entries.len());
        }

        for entry in entries {
            let entry_path = entry.path();
            let path_str = entry_path.to_string_lossy();
            if path_str.contains("event") {
                match Device::open(&entry_path) {
                    Ok(dev) => {
                        let key_count = dev
                            .supported_keys()
                            .map_or(0, |keys| keys.into_iter().count());
                        let name = dev.name().unwrap_or("Unknown").to_string();
                        let name_lower = name.to_lowercase();
                        let is_virtual_path = Self::is_virtual_input_device(&entry_path);

                        // Skip virtual devices (ydotool, uinput, etc.)
                        let is_virtual = name_lower.contains("ydotool")
                            || name_lower.contains("solaar")
                            || name_lower.contains("virtual")
                            || name_lower.contains("uinput")
                            || is_virtual_path;

                        if verbose {
                            eprintln!(
                                "  {}: {} ({} keys){}",
                                entry_path.display(),
                                name,
                                key_count,
                                if is_virtual {
                                    " [virtual, skipped]"
                                } else {
                                    ""
                                }
                            );
                        }

                        if key_count > 50 && !is_virtual {
                            // Prefer devices with "keyboard" in the name
                            let is_keyboard = name_lower.contains("keyboard");
                            // Deprioritize devices with mouse capabilities (REL/ABS axes)
                            let has_mouse_axes =
                                dev.supported_events().contains(EventType::RELATIVE);
                            candidates.push(Candidate {
                                path: entry_path.clone(),
                                name,
                                key_count,
                                is_keyboard,
                                has_mouse_axes,
                            });
                        }
                    }
                    Err(e) => {
                        if verbose {
                            eprintln!("  {}: Error opening - {}", entry_path.display(), e);
                        }
                    }
                }
            }
        }

        candidates
    }

    fn parse_shortcut(shortcut_str: &str) -> Result<Shortcut> {
        let parts: Vec<&str> = shortcut_str.split('+').collect();
        if parts.is_empty() {
            return Err(WhisperTalkError::Input(
                "Invalid shortcut format".to_string(),
            ));
        }

        let mut modifiers = Vec::new();
        for part in &parts[..parts.len() - 1] {
            let modifier = match part.trim().to_uppercase().as_str() {
                "CTRL" | "CONTROL" | "LCTRL" => KeyCode::KEY_LEFTCTRL,
                "ALT" | "LALT" => KeyCode::KEY_LEFTALT,
                "SHIFT" | "LSHIFT" => KeyCode::KEY_LEFTSHIFT,
                "SUPER" | "META" | "LSUPER" => KeyCode::KEY_LEFTMETA,
                _ => {
                    return Err(WhisperTalkError::Input(format!(
                        "Unknown modifier: {}",
                        part
                    )))
                }
            };
            modifiers.push(modifier);
        }

        let key_part = parts.last().unwrap().trim().to_uppercase();
        let key = match key_part.as_str() {
            "D" => KeyCode::KEY_D,
            "SPACE" => KeyCode::KEY_SPACE,
            "ENTER" => KeyCode::KEY_ENTER,
            "ESC" | "ESCAPE" => KeyCode::KEY_ESC,
            _ => {
                if key_part.len() == 1 {
                    Self::char_to_key(key_part.chars().next().unwrap())?
                } else {
                    return Err(WhisperTalkError::Input(format!(
                        "Unknown key: {}",
                        key_part
                    )));
                }
            }
        };

        Ok(Shortcut { modifiers, key })
    }

    fn char_to_key(c: char) -> Result<KeyCode> {
        match c.to_ascii_uppercase() {
            'A' => Ok(KeyCode::KEY_A),
            'B' => Ok(KeyCode::KEY_B),
            'C' => Ok(KeyCode::KEY_C),
            'D' => Ok(KeyCode::KEY_D),
            'E' => Ok(KeyCode::KEY_E),
            'F' => Ok(KeyCode::KEY_F),
            'G' => Ok(KeyCode::KEY_G),
            'H' => Ok(KeyCode::KEY_H),
            'I' => Ok(KeyCode::KEY_I),
            'J' => Ok(KeyCode::KEY_J),
            'K' => Ok(KeyCode::KEY_K),
            'L' => Ok(KeyCode::KEY_L),
            'M' => Ok(KeyCode::KEY_M),
            'N' => Ok(KeyCode::KEY_N),
            'O' => Ok(KeyCode::KEY_O),
            'P' => Ok(KeyCode::KEY_P),
            'Q' => Ok(KeyCode::KEY_Q),
            'R' => Ok(KeyCode::KEY_R),
            'S' => Ok(KeyCode::KEY_S),
            'T' => Ok(KeyCode::KEY_T),
            'U' => Ok(KeyCode::KEY_U),
            'V' => Ok(KeyCode::KEY_V),
            'W' => Ok(KeyCode::KEY_W),
            'X' => Ok(KeyCode::KEY_X),
            'Y' => Ok(KeyCode::KEY_Y),
            'Z' => Ok(KeyCode::KEY_Z),
            '0' => Ok(KeyCode::KEY_0),
            '1' => Ok(KeyCode::KEY_1),
            '2' => Ok(KeyCode::KEY_2),
            '3' => Ok(KeyCode::KEY_3),
            '4' => Ok(KeyCode::KEY_4),
            '5' => Ok(KeyCode::KEY_5),
            '6' => Ok(KeyCode::KEY_6),
            '7' => Ok(KeyCode::KEY_7),
            '8' => Ok(KeyCode::KEY_8),
            '9' => Ok(KeyCode::KEY_9),
            _ => Err(WhisperTalkError::Input(format!(
                "Unsupported character: {}",
                c
            ))),
        }
    }

    fn is_virtual_input_device(event_path: &Path) -> bool {
        let Some(sysname) = event_path.file_name() else {
            return false;
        };

        let sysfs_path = Path::new("/sys/class/input").join(sysname).join("device");
        sysfs_path
            .canonicalize()
            .ok()
            .is_some_and(|path| path.to_string_lossy().contains("/devices/virtual/"))
    }

    pub fn start(&self, recording_mode: RecordingMode) -> Result<()> {
        let mut is_running = self.is_running.lock();
        if *is_running {
            return Ok(());
        }
        *is_running = true;
        drop(is_running);

        let key_state = self.key_state.clone();
        let rescan_at = self.rescan_at.clone();
        let grab_mode = self.grab_mode;
        let shortcut = self.shortcut.clone();
        let on_press = self.on_press.clone();
        let on_release = self.on_release.clone();
        let is_running_clone = self.is_running.clone();

        std::thread::spawn(move || {
            let mut modifier_states = Vec::new();
            let key_pressed = Arc::new(Mutex::new(false));
            let press_time = Arc::new(Mutex::new(None::<Instant>));
            let release_count = Arc::new(Mutex::new(0u64));

            // This thread owns the keyboard binding: it binds at startup,
            // rebinds when the device goes away and re-picks after a hotplug.
            let mut bound: Option<(PathBuf, Device)> = None;
            let mut unbound_since = Instant::now();
            let mut next_retry = unbound_since;
            let mut first_scan = true;

            while *is_running_clone.lock() {
                let settled = {
                    let mut at = rescan_at.lock();
                    let due = at.is_some_and(|at| Instant::now() >= at);
                    if due {
                        *at = None;
                    }
                    due
                };
                if settled || (bound.is_none() && Instant::now() >= next_retry) {
                    next_retry = Instant::now() + RETRY_INTERVAL;
                    let verbose = std::mem::take(&mut first_scan) || settled;
                    let allow_mouse_axes =
                        bound.is_some() || unbound_since.elapsed() >= MOUSE_AXES_GRACE;
                    match pick(Self::scan_keyboards(verbose), allow_mouse_axes) {
                        Some(best)
                            if bound.as_ref().is_some_and(|(path, _)| *path == best.path) => {}
                        Some(best) => match Device::open(&best.path) {
                            Ok(device) => {
                                println!(
                                    "Using keyboard device: {} ({}, {} keys)",
                                    best.path.display(),
                                    best.name,
                                    best.key_count
                                );
                                if grab_mode {
                                    unsafe {
                                        libc::ioctl(device.as_raw_fd(), 0x80044590, 1);
                                    }
                                }
                                *key_state.lock() = Device::open(&best.path).ok();
                                modifier_states.clear();
                                bound = Some((best.path, device));
                            }
                            Err(e) => {
                                eprintln!("Failed to open {}: {}", best.path.display(), e)
                            }
                        },
                        None if bound.is_none() && verbose => {
                            eprintln!("No suitable keyboard device found; retrying every second")
                        }
                        None => {}
                    }
                }

                let Some((_, device)) = bound.as_mut() else {
                    std::thread::sleep(POLL_TIMEOUT);
                    continue;
                };

                // A removed device reports POLLHUP, then fails the fetch below.
                let mut pollfd = libc::pollfd {
                    fd: device.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                let timeout = POLL_TIMEOUT.as_millis() as libc::c_int;
                if unsafe { libc::poll(&mut pollfd, 1, timeout) } <= 0 {
                    continue;
                }

                let mut lost = None;
                match device.fetch_events() {
                    Ok(events) => {
                        for event in events {
                            if let evdev::EventType::KEY = event.event_type() {
                                let key_code = KeyCode::new(event.code());
                                let value = event.value();

                                match value {
                                    1 => {
                                        // Debug: show key presses
                                        if std::env::var("GWHSPR_DEBUG").is_ok() {
                                            eprintln!(
                                                "Key down: {:?}, modifiers: {:?}",
                                                key_code, modifier_states
                                            );
                                        }
                                        if shortcut.modifiers.contains(&key_code) {
                                            modifier_states.push(key_code);
                                        } else if key_code == shortcut.key {
                                            let all_modifiers = shortcut
                                                .modifiers
                                                .iter()
                                                .all(|m| modifier_states.contains(m));

                                            if all_modifiers {
                                                *key_pressed.lock() = true;
                                                *press_time.lock() = Some(Instant::now());

                                                match recording_mode {
                                                    RecordingMode::Toggle => {
                                                        on_press();
                                                        on_release();
                                                        *key_pressed.lock() = false;
                                                        *release_count.lock() = 0;
                                                        modifier_states.clear();
                                                    }
                                                    RecordingMode::PushToTalk => {
                                                        on_press();
                                                        modifier_states.clear();
                                                        *release_count.lock() = 0;
                                                    }
                                                    RecordingMode::Auto => {
                                                        let elapsed = press_time
                                                            .lock()
                                                            .as_ref()
                                                            .map(|t| t.elapsed());
                                                        if elapsed.is_some_and(|e| {
                                                            e >= Duration::from_millis(400)
                                                        }) {
                                                            on_press();
                                                            modifier_states.clear();
                                                            *release_count.lock() = 0;
                                                            *press_time.lock() = None;
                                                        } else {
                                                            on_press();
                                                            on_release();
                                                            *key_pressed.lock() = false;
                                                            modifier_states.clear();
                                                            *release_count.lock() = 0;
                                                            *press_time.lock() = None;
                                                        }
                                                    }
                                                }
                                            } else {
                                                log_near_miss(
                                                    &shortcut,
                                                    &modifier_states,
                                                    &key_state,
                                                );
                                            }
                                        }
                                    }
                                    0 => {
                                        if shortcut.modifiers.contains(&key_code) {
                                            modifier_states.retain(|&k| k != key_code);
                                        } else if key_code == shortcut.key {
                                            on_release();
                                            *key_pressed.lock() = false;
                                            modifier_states.clear();
                                            *release_count.lock() = 0;
                                            *press_time.lock() = None;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    Err(e) => lost = Some(e),
                }
                if let Some(e) = lost {
                    // ENODEV: unplugged, or its receiver is re-enumerating.
                    eprintln!("Keyboard device lost ({}); looking for it every second", e);
                    bound = None;
                    *key_state.lock() = None;
                    modifier_states.clear();
                    unbound_since = Instant::now();
                    next_retry = unbound_since + RETRY_INTERVAL;
                }
            }

            *key_state.lock() = None;
        });

        Ok(())
    }

    /// The listener notices within `POLL_TIMEOUT` and closes the keyboard.
    pub fn stop(&mut self) -> Result<()> {
        *self.is_running.lock() = false;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(name: &str, key_count: usize, has_mouse_axes: bool) -> Candidate {
        Candidate {
            path: PathBuf::from("/dev/input").join(name),
            name: name.to_string(),
            key_count,
            is_keyboard: name.to_lowercase().contains("keyboard"),
            has_mouse_axes,
        }
    }

    #[test]
    fn mouse_is_not_taken_while_the_keyboard_re_enumerates() {
        let only_mouse = vec![candidate("MX Master 2S", 298, true)];
        assert!(pick(only_mouse, false).is_none());
    }

    #[test]
    fn keyboard_beats_a_mouse_with_more_keys() {
        let both = vec![
            candidate("MX Master 2S", 298, true),
            candidate("USB Receiver", 163, false),
        ];
        assert_eq!(pick(both, true).unwrap().name, "USB Receiver");
    }

    #[test]
    fn keyboard_with_built_in_pointer_is_used_when_allowed() {
        let combo = vec![candidate("K400 Plus", 200, true)];
        assert_eq!(pick(combo, true).unwrap().name, "K400 Plus");
    }

    fn held(shortcut: &str, keys: &[KeyCode]) -> Vec<KeyCode> {
        let shortcut = GlobalShortcuts::parse_shortcut(shortcut).unwrap();
        held_chord_modifiers(&shortcut, &keys.iter().collect())
    }

    #[test]
    fn near_miss_reports_partial_and_right_hand_chords() {
        assert_eq!(
            held("SUPER+ALT+d", &[KeyCode::KEY_LEFTALT, KeyCode::KEY_D]),
            [KeyCode::KEY_LEFTALT]
        );
        assert_eq!(
            held(
                "SUPER+ALT+d",
                &[KeyCode::KEY_RIGHTMETA, KeyCode::KEY_RIGHTALT]
            ),
            [KeyCode::KEY_RIGHTMETA, KeyCode::KEY_RIGHTALT]
        );
    }

    #[test]
    fn plain_typing_is_never_a_near_miss() {
        assert!(held("SUPER+ALT+d", &[KeyCode::KEY_D]).is_empty());
        assert!(held("SUPER+ALT+d", &[KeyCode::KEY_LEFTCTRL]).is_empty());
        assert!(held("SHIFT+d", &[KeyCode::KEY_LEFTSHIFT]).is_empty());
    }
}
