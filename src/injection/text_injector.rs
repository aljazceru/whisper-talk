use crate::error::{Result, WhisperTalkError};
use crate::types::PasteMode;
use serde::Deserialize;
use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// wl-copy normally takes the selection in 60-120 ms.
const CLIPBOARD_TIMEOUT: Duration = Duration::from_secs(2);
const MODIFIER_RELEASE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Deserialize)]
struct HyprWindowInfo {
    class: Option<String>,
}

pub struct TextInjector {
    paste_mode: PasteMode,
    auto_submit: bool,
    clipboard_behavior: bool,
    clipboard_clear_delay: f64,
    word_overrides: HashMap<String, String>,
}

impl TextInjector {
    pub fn new(config: &crate::types::InjectionConfig) -> Self {
        Self {
            paste_mode: config.paste_mode,
            auto_submit: config.auto_submit,
            clipboard_behavior: config.clipboard_behavior,
            clipboard_clear_delay: config.clipboard_clear_delay,
            word_overrides: HashMap::new(),
        }
    }

    pub fn set_word_overrides(&mut self, overrides: HashMap<String, String>) {
        self.word_overrides = overrides;
    }

    /// `modifiers_held` reports whether a modifier is physically down.
    pub fn inject_text(&self, text: &str, modifiers_held: &dyn Fn() -> bool) -> Result<()> {
        let processed = self.apply_word_overrides(text);
        let is_kitty = self.is_kitty_terminal()?;

        // A paste without the new selection would insert the old clipboard.
        Self::set_clipboard_with(Command::new("wl-copy"), &processed)?;
        // Margin for the compositor to hand focus back from wl-copy's popup.
        thread::sleep(Duration::from_millis(50));

        // ydotool exits nonzero when the daemon socket is gone; a blind paste
        // would silently drop the transcription. Probe until it answers.
        self.wait_for_ydotoold()?;

        // ydotool cannot release keys held on the real keyboard: a Super or
        // Alt still down from the hotkey would turn the paste into another
        // shortcut.
        if !wait_released(modifiers_held, MODIFIER_RELEASE_TIMEOUT) {
            return Err(WhisperTalkError::Injection(
                "modifier keys still held; text left in the clipboard, paste it manually"
                    .to_string(),
            ));
        }

        if is_kitty {
            self.send_paste_keys_slow()?;
        } else {
            self.send_paste_keys_normal()?;
        }

        if self.auto_submit {
            thread::sleep(Duration::from_millis(50));
            self.send_enter_key()?;
        }

        if self.clipboard_behavior {
            thread::spawn({
                let delay_secs = self.clipboard_clear_delay;
                move || {
                    thread::sleep(Duration::from_secs_f64(delay_secs));
                    let _ = Self::clear_clipboard();
                }
            });
        }

        Ok(())
    }

    fn is_kitty_terminal(&self) -> Result<bool> {
        match Command::new("hyprctl")
            .args(["activewindow", "-j"])
            .output()
        {
            Ok(output) => {
                if output.status.success() {
                    if let Ok(window_info) =
                        serde_json::from_slice::<HyprWindowInfo>(&output.stdout)
                    {
                        if let Some(class) = window_info.class {
                            return Ok(is_slow_paste_terminal(&class));
                        }
                    }
                }
                Ok(false)
            }
            Err(_) => Ok(false),
        }
    }

    fn wait_for_ydotoold(&self) -> Result<()> {
        let mut last_err = String::new();
        for _ in 0..30 {
            match Command::new("ydotool").args(["key", "29:0"]).output() {
                Ok(out) if out.status.success() => return Ok(()),
                Ok(out) => {
                    // ydotool prints connect errors on stdout, not stderr.
                    last_err = format!(
                        "{} {}",
                        String::from_utf8_lossy(&out.stdout).trim(),
                        String::from_utf8_lossy(&out.stderr).trim()
                    )
                    .trim()
                    .to_string();
                }
                Err(e) => last_err = e.to_string(),
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err(WhisperTalkError::Injection(format!(
            "ydotoold not reachable after 3s: {}",
            last_err
        )))
    }

    fn ydotool_key(&self, keys: &[&str], what: &str) -> Result<()> {
        let out = Command::new("ydotool")
            .arg("key")
            .args(keys)
            .output()
            .map_err(|e| WhisperTalkError::Injection(format!("Failed to send {}: {}", what, e)))?;
        if !out.status.success() {
            // ydotool prints connect errors on stdout, not stderr.
            let err = format!(
                "{} {}",
                String::from_utf8_lossy(&out.stdout).trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            )
            .trim()
            .to_string();
            return Err(WhisperTalkError::Injection(format!(
                "Failed to send {}: {}",
                what,
                if err.is_empty() {
                    "ydotool failed".into()
                } else {
                    err
                }
            )));
        }
        Ok(())
    }

    fn send_paste_keys_slow(&self) -> Result<()> {
        match self.paste_mode {
            PasteMode::CtrlShift => {
                self.ydotool_key(&["29:1", "42:1"], "Ctrl+Shift")?;
                thread::sleep(Duration::from_millis(15));
                self.ydotool_key(&["47:1", "47:0"], "V")?;
                thread::sleep(Duration::from_millis(10));
                self.ydotool_key(&["42:0", "29:0"], "release Ctrl+Shift")?;
            }
            PasteMode::Ctrl => {
                self.ydotool_key(&["29:1"], "Ctrl")?;
                thread::sleep(Duration::from_millis(15));
                self.ydotool_key(&["47:1", "47:0"], "V")?;
                thread::sleep(Duration::from_millis(10));
                self.ydotool_key(&["29:0"], "release Ctrl")?;
            }
            PasteMode::Super => {
                self.ydotool_key(&["125:1"], "Super")?;
                thread::sleep(Duration::from_millis(15));
                self.ydotool_key(&["47:1", "47:0"], "V")?;
                thread::sleep(Duration::from_millis(10));
                self.ydotool_key(&["125:0"], "release Super")?;
            }
        }

        Ok(())
    }

    fn send_paste_keys_normal(&self) -> Result<()> {
        self.ydotool_key(paste_keys(self.paste_mode), "paste keys")?;

        Ok(())
    }

    fn send_enter_key(&self) -> Result<()> {
        self.ydotool_key(&["28:1", "28:0"], "Enter")?;
        Ok(())
    }

    fn clear_clipboard() -> Result<()> {
        let _ = Command::new("wl-copy")
            .stdin(Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(b"");
                }
                child.wait()
            });

        Ok(())
    }

    fn apply_word_overrides(&self, text: &str) -> String {
        apply_word_overrides(text, &self.word_overrides)
    }

    fn set_clipboard_with(mut tool: Command, text: &str) -> Result<()> {
        let mut child = tool
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| WhisperTalkError::Injection(format!("Failed to spawn wl-copy: {}", e)))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes()).map_err(|e| {
                WhisperTalkError::Injection(format!("Failed to write to wl-copy stdin: {}", e))
            })?;
            // stdin is dropped here, signaling EOF to wl-copy
        }

        // wl-copy forks to keep serving the selection and its parent exits
        // once the selection is set: that exit is the cue that a paste will
        // deliver this text.
        let deadline = Instant::now() + CLIPBOARD_TIMEOUT;
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => {
                    return Err(WhisperTalkError::Injection(format!(
                        "wl-copy failed: {}",
                        status
                    )))
                }
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(WhisperTalkError::Injection(format!(
                        "wl-copy did not take the clipboard within {:?}",
                        CLIPBOARD_TIMEOUT
                    )));
                }
                Err(e) => {
                    return Err(WhisperTalkError::Injection(format!(
                        "Failed to wait for wl-copy: {}",
                        e
                    )))
                }
            }
        }
    }
}

/// Apply whole-word overrides. Originals are regex-escaped so punctuation in
/// a dictionary key cannot widen the match; replacements are inserted
/// literally, including `$`.
pub fn apply_word_overrides(text: &str, overrides: &HashMap<String, String>) -> String {
    let mut processed = text.to_string();

    for (original, replacement) in overrides {
        if !original.is_empty() && !replacement.is_empty() {
            let pattern = format!(r"\b{}\b", regex::escape(original));
            if let Ok(re) = regex::Regex::new(&pattern) {
                processed = re
                    .replace_all(&processed, regex::NoExpand(replacement.as_str()))
                    .to_string();
            }
        }
    }

    processed
}

/// ydotool key names for a single paste chord.
pub fn paste_keys(mode: PasteMode) -> &'static [&'static str] {
    match mode {
        PasteMode::CtrlShift => &["29:1", "42:1", "47:1", "47:0", "42:0", "29:0"],
        PasteMode::Ctrl => &["29:1", "47:1", "47:0", "29:0"],
        PasteMode::Super => &["125:1", "47:1", "47:0", "125:0"],
    }
}

/// Terminals that need a slower paste sequence.
pub fn is_slow_paste_terminal(class: &str) -> bool {
    let class_lower = class.to_lowercase();
    class_lower.contains("kitty")
        || class_lower.contains("wezterm")
        || class_lower.contains("ghostty")
        || class_lower.contains("org.wezfurlong.wezterm")
}

/// Waits for `held` to turn false; false if it is still true at the timeout.
pub fn wait_released(held: &dyn Fn() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while held() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn sh(script: &str) -> Command {
        let mut tool = Command::new("sh");
        tool.args(["-c", script]);
        tool
    }

    #[test]
    fn paste_waits_until_the_clipboard_tool_owns_the_selection() {
        let started = Instant::now();
        TextInjector::set_clipboard_with(sh("cat >/dev/null; sleep 0.2"), "text").unwrap();
        assert!(started.elapsed() >= Duration::from_millis(200));
    }

    #[test]
    fn failed_clipboard_tool_stops_the_paste() {
        assert!(TextInjector::set_clipboard_with(sh("cat >/dev/null; exit 1"), "text").is_err());
    }

    #[test]
    fn hung_clipboard_tool_times_out() {
        let hung = sh("cat >/dev/null; exec sleep 30");
        assert!(TextInjector::set_clipboard_with(hung, "text").is_err());
    }

    #[test]
    fn paste_waits_for_modifiers_to_be_released() {
        let polls = Cell::new(0);
        let held = || {
            polls.set(polls.get() + 1);
            polls.get() < 3
        };
        assert!(wait_released(&held, Duration::from_secs(5)));
        assert_eq!(polls.get(), 3);
    }

    #[test]
    fn paste_is_abandoned_while_modifiers_stay_held() {
        assert!(!wait_released(&|| true, Duration::from_millis(30)));
    }
}
