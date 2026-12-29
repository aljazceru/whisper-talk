use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum RecordingMode {
    #[default]
    Toggle,
    PushToTalk,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum PasteMode {
    #[default]
    CtrlShift,
    Ctrl,
    Super,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum TranscriptionBackend {
    #[default]
    Whisper,
    ParakeetV3,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct ShortcutConfig {
    #[serde(default = "default_primary_shortcut")]
    pub primary_shortcut: String,

    #[serde(default)]
    pub recording_mode: RecordingMode,

    #[serde(default)]
    pub grab_keys: bool,

    #[serde(default = "default_auto_mode_threshold_ms")]
    pub auto_mode_threshold_ms: u64,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            primary_shortcut: default_primary_shortcut(),
            recording_mode: RecordingMode::default(),
            grab_keys: false,
            auto_mode_threshold_ms: default_auto_mode_threshold_ms(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct AudioConfig {
    #[serde(default)]
    pub device_id: Option<u32>,

    #[serde(default)]
    pub device_name: Option<String>,

    #[serde(default)]
    pub device_vendor_id: Option<String>,

    #[serde(default)]
    pub device_model_id: Option<String>,

    #[serde(default = "default_mute_detection")]
    pub mute_detection: bool,

    #[serde(default = "default_zero_volume_threshold")]
    pub zero_volume_threshold: f32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            device_id: None,
            device_name: None,
            device_vendor_id: None,
            device_model_id: None,
            mute_detection: default_mute_detection(),
            zero_volume_threshold: default_zero_volume_threshold(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct TranscriptionConfig {
    #[serde(default)]
    pub backend: TranscriptionBackend,

    #[serde(default = "default_model")]
    pub model: String,

    #[serde(default = "default_threads")]
    pub threads: usize,

    #[serde(default)]
    pub language: Option<String>,

    #[serde(default)]
    pub word_overrides: HashMap<String, String>,

    #[serde(default = "default_whisper_prompt")]
    pub whisper_prompt: String,

    #[serde(default = "default_hallucination_markers")]
    pub hallucination_markers: Vec<String>,
}

impl Default for TranscriptionConfig {
    fn default() -> Self {
        Self {
            backend: TranscriptionBackend::default(),
            model: default_model(),
            threads: default_threads(),
            language: None,
            word_overrides: HashMap::new(),
            whisper_prompt: default_whisper_prompt(),
            hallucination_markers: default_hallucination_markers(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct InjectionConfig {
    #[serde(default)]
    pub paste_mode: PasteMode,

    #[serde(default)]
    pub auto_submit: bool,

    #[serde(default)]
    pub clipboard_behavior: bool,

    #[serde(default = "default_clipboard_clear_delay")]
    pub clipboard_clear_delay: f64,
}

impl Default for InjectionConfig {
    fn default() -> Self {
        Self {
            paste_mode: PasteMode::default(),
            auto_submit: false,
            clipboard_behavior: false,
            clipboard_clear_delay: default_clipboard_clear_delay(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct FeedbackConfig {
    #[serde(default = "default_mic_osd_enabled")]
    pub mic_osd_enabled: bool,

    #[serde(default = "default_audio_feedback")]
    pub audio_feedback: bool,

    #[serde(default = "default_master_volume")]
    pub master_volume: f64,

    #[serde(default = "default_start_sound_volume")]
    pub start_sound_volume: f64,

    #[serde(default = "default_stop_sound_volume")]
    pub stop_sound_volume: f64,

    #[serde(default = "default_error_sound_volume")]
    pub error_sound_volume: f64,

    #[serde(default)]
    pub start_sound_path: Option<PathBuf>,
    #[serde(default)]
    pub stop_sound_path: Option<PathBuf>,
    #[serde(default)]
    pub error_sound_path: Option<PathBuf>,
}

impl Default for FeedbackConfig {
    fn default() -> Self {
        Self {
            mic_osd_enabled: default_mic_osd_enabled(),
            audio_feedback: default_audio_feedback(),
            master_volume: default_master_volume(),
            start_sound_volume: default_start_sound_volume(),
            stop_sound_volume: default_stop_sound_volume(),
            error_sound_volume: default_error_sound_volume(),
            start_sound_path: None,
            stop_sound_path: None,
            error_sound_path: None,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Default)]
pub struct Config {
    #[serde(default)]
    pub api_bind: Option<std::net::SocketAddr>,

    #[serde(default)]
    pub shortcuts: ShortcutConfig,

    #[serde(default)]
    pub audio: AudioConfig,

    #[serde(default)]
    pub transcription: TranscriptionConfig,

    #[serde(default)]
    pub injection: InjectionConfig,

    #[serde(default)]
    pub feedback: FeedbackConfig,
}

fn default_primary_shortcut() -> String {
    "SUPER+ALT+d".to_string()
}

fn default_auto_mode_threshold_ms() -> u64 {
    400
}

fn default_mute_detection() -> bool {
    true
}

fn default_zero_volume_threshold() -> f32 {
    5e-7
}

fn default_model() -> String {
    "medium".to_string()
}

fn default_threads() -> usize {
    4
}

fn default_whisper_prompt() -> String {
    "Transcribe with proper capitalization, including sentence beginnings, proper nouns, titles, and standard English capitalization rules.".to_string()
}

fn default_hallucination_markers() -> Vec<String> {
    vec![
        "(blank audio)".to_string(),
        "[BLANK_AUDIO]".to_string(),
        "[ Silence ]".to_string(),
        "♪".to_string(),
    ]
}

fn default_clipboard_clear_delay() -> f64 {
    5.0
}

fn default_mic_osd_enabled() -> bool {
    true
}

fn default_audio_feedback() -> bool {
    true
}

fn default_master_volume() -> f64 {
    1.0
}

fn default_start_sound_volume() -> f64 {
    1.0
}

fn default_stop_sound_volume() -> f64 {
    1.0
}

fn default_error_sound_volume() -> f64 {
    1.0
}
