use std::collections::HashMap;
use std::time::Duration;
use whisper_talk::injection::{
    apply_word_overrides, is_slow_paste_terminal, paste_keys, wait_released,
};
use whisper_talk::types::PasteMode;

#[test]
fn word_overrides_replace_whole_words_only() {
    let mut overrides = HashMap::new();
    overrides.insert("talk".into(), "speech".into());
    assert_eq!(
        apply_word_overrides("whisper talk and talking", &overrides),
        "whisper speech and talking"
    );
}

#[test]
fn word_overrides_escape_regex_metacharacters() {
    let mut overrides = HashMap::new();
    overrides.insert("foo.bar".into(), "baz".into());
    overrides.insert("a+b".into(), "sum".into());
    assert_eq!(apply_word_overrides("fooXbar", &overrides), "fooXbar");
    assert_eq!(apply_word_overrides("foo.bar", &overrides), "baz");
    assert_eq!(apply_word_overrides("a+b", &overrides), "sum");
    assert_eq!(apply_word_overrides("axb", &overrides), "axb");
}

#[test]
fn replacement_dollars_are_literal() {
    let mut overrides = HashMap::new();
    overrides.insert("price".into(), "$5".into());
    assert_eq!(apply_word_overrides("the price", &overrides), "the $5");
}

#[test]
fn empty_override_entries_are_ignored() {
    let mut overrides = HashMap::new();
    overrides.insert("".into(), "x".into());
    overrides.insert("keep".into(), "".into());
    assert_eq!(apply_word_overrides("keep this", &overrides), "keep this");
}

#[test]
fn paste_chords_match_ydotool_key_codes() {
    assert_eq!(
        paste_keys(PasteMode::CtrlShift),
        ["29:1", "42:1", "47:1", "47:0", "42:0", "29:0"]
    );
    assert_eq!(
        paste_keys(PasteMode::Ctrl),
        ["29:1", "47:1", "47:0", "29:0"]
    );
    assert_eq!(
        paste_keys(PasteMode::Super),
        ["125:1", "47:1", "47:0", "125:0"]
    );
}

#[test]
fn slow_paste_terminals_are_detected_case_insensitively() {
    assert!(is_slow_paste_terminal("kitty"));
    assert!(is_slow_paste_terminal("org.wezfurlong.wezterm"));
    assert!(is_slow_paste_terminal("Ghostty"));
    assert!(!is_slow_paste_terminal("Alacritty"));
    assert!(!is_slow_paste_terminal("firefox"));
}

#[test]
fn modifier_wait_returns_immediately_when_keys_are_up() {
    assert!(wait_released(&|| false, Duration::from_millis(20)));
    assert!(!wait_released(&|| true, Duration::from_millis(20)));
}
