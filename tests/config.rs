use whisper_talk::config::ConfigManager;
use whisper_talk::paths::Paths;
use whisper_talk::types::{Config, PasteMode, RecordingMode, TranscriptionBackend};

fn manager(dir: &std::path::Path) -> ConfigManager {
    ConfigManager::new(Paths::isolated(dir)).expect("config manager")
}

#[test]
fn default_config_round_trips_through_json() {
    let config = Config::default();
    let json = serde_json::to_string_pretty(&config).unwrap();
    let parsed: Config = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, config);
    assert_eq!(parsed.shortcuts.primary_shortcut, "SUPER+ALT+d");
    assert_eq!(parsed.shortcuts.recording_mode, RecordingMode::Toggle);
    assert_eq!(parsed.transcription.backend, TranscriptionBackend::Whisper);
    assert_eq!(parsed.transcription.model, "medium");
    assert_eq!(parsed.injection.paste_mode, PasteMode::CtrlShift);
}

#[test]
fn partial_json_fills_documented_defaults() {
    let parsed: Config = serde_json::from_str(
        r#"{
            "shortcuts": { "primary_shortcut": "CTRL+SHIFT+d" },
            "transcription": { "backend": "parakeet_v3", "model": "parakeet-v3" }
        }"#,
    )
    .unwrap();

    assert_eq!(parsed.shortcuts.primary_shortcut, "CTRL+SHIFT+d");
    assert_eq!(parsed.shortcuts.auto_mode_threshold_ms, 400);
    assert!(parsed.audio.mute_detection);
    assert_eq!(
        parsed.transcription.backend,
        TranscriptionBackend::ParakeetV3
    );
    assert_eq!(parsed.transcription.threads, 4);
    assert_eq!(parsed.injection.clipboard_clear_delay, 5.0);
    assert!(parsed.feedback.audio_feedback);
}

#[test]
fn invalid_json_is_rejected() {
    let err = serde_json::from_str::<Config>("{not json").unwrap_err();
    assert!(!err.to_string().is_empty());
}

#[test]
fn unknown_backend_is_rejected() {
    let err = serde_json::from_str::<Config>(r#"{ "transcription": { "backend": "cloud" } }"#)
        .unwrap_err();
    assert!(err.to_string().contains("unknown variant") || err.to_string().contains("cloud"));
}

#[test]
fn manager_creates_defaults_and_validates() {
    let dir = tempfile::tempdir().unwrap();
    let manager = manager(dir.path());
    manager.validate().unwrap();
    assert!(manager.get_config_path().exists());
    assert_eq!(manager.get_config().transcription.threads, 4);
}

#[test]
fn empty_shortcut_fails_validation() {
    let dir = tempfile::tempdir().unwrap();
    let mut manager = manager(dir.path());
    manager.get_config_mut().shortcuts.primary_shortcut.clear();
    let err = manager.validate().unwrap_err();
    assert!(err.to_string().contains("Shortcut cannot be empty"));
}

#[test]
fn unparsable_shortcut_fails_validation() {
    let dir = tempfile::tempdir().unwrap();
    let mut manager = manager(dir.path());
    manager.get_config_mut().shortcuts.primary_shortcut = "CTRL+ALT".into();
    let err = manager.validate().unwrap_err();
    assert!(err.to_string().contains("Invalid shortcut"));
}

#[test]
fn empty_model_and_zero_threads_fail_validation() {
    let dir = tempfile::tempdir().unwrap();
    let mut manager = manager(dir.path());
    manager.get_config_mut().transcription.model.clear();
    assert!(manager
        .validate()
        .unwrap_err()
        .to_string()
        .contains("Model cannot be empty"));

    manager.get_config_mut().transcription.model = "base".into();
    manager.get_config_mut().transcription.threads = 0;
    assert!(manager
        .validate()
        .unwrap_err()
        .to_string()
        .contains("Threads must be > 0"));
}

#[test]
fn load_rejects_invalid_shortcut_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::isolated(dir.path());
    std::fs::write(
        &paths.config_file,
        r#"{ "shortcuts": { "primary_shortcut": "" }, "transcription": { "model": "base" } }"#,
    )
    .unwrap();

    match ConfigManager::new(paths) {
        Ok(_) => panic!("expected invalid shortcut to fail"),
        Err(err) => assert!(err.to_string().contains("Shortcut cannot be empty")),
    }
}

#[test]
fn load_rejects_corrupt_config_file() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::isolated(dir.path());
    std::fs::write(&paths.config_file, "{").unwrap();
    match ConfigManager::new(paths) {
        Ok(_) => panic!("expected corrupt config to fail"),
        Err(err) => assert!(err.to_string().contains("Failed to parse config")),
    }
}
