use whisper_talk::audio::capture::levels_dbfs;
use whisper_talk::audio::resample::resample_to_16khz;
use whisper_talk::audio::{CapturePhase, CaptureSession};
use whisper_talk::types::AudioConfig;

#[test]
fn warmup_and_recording_state_machine() {
    let mut session = CaptureSession::new();
    assert_eq!(session.phase(), CapturePhase::Idle);

    assert!(session.start_warmup());
    assert!(session.is_warming_up());
    session.push_samples(&[0.1, 0.2]);
    assert!(session.finish_warmup());
    assert_eq!(session.phase(), CapturePhase::Idle);
    assert!(session.samples().is_empty());

    session.start_recording();
    session.push_samples(&[0.3, -0.3]);
    assert!(session.is_recording());
    assert!(!session.start_warmup());
    assert_eq!(session.samples(), &[0.3, -0.3]);

    let captured = session.stop();
    assert_eq!(captured, vec![0.3, -0.3]);
    assert_eq!(session.phase(), CapturePhase::Idle);
}

#[test]
fn idle_session_ignores_samples_and_empty_warmup_fails() {
    let mut session = CaptureSession::new();
    session.push_samples(&[1.0, 1.0]);
    assert!(session.samples().is_empty());

    assert!(session.start_warmup());
    assert!(!session.finish_warmup());
}

#[test]
fn start_recording_clears_a_previous_warmup_buffer() {
    let mut session = CaptureSession::new();
    session.start_warmup();
    session.push_samples(&[0.9; 8]);
    session.start_recording();
    assert!(session.is_recording());
    assert!(session.samples().is_empty());
}

#[test]
fn detect_zero_volume_uses_configured_threshold() {
    let capture = whisper_talk::audio::AudioCapture::new(&AudioConfig {
        zero_volume_threshold: 0.01,
        ..AudioConfig::default()
    })
    .unwrap();
    assert!(capture.detect_zero_volume(&[0.0, 0.001, -0.002]));
    assert!(!capture.detect_zero_volume(&[0.0, 0.2]));
}

#[test]
fn resample_and_levels_are_deterministic() {
    let mono = resample_to_16khz(&[0.25; 16000], 16000, 1).unwrap();
    assert_eq!(mono.len(), 16000);

    let (peak, rms) = levels_dbfs(&[1.0, -1.0]);
    assert!((peak - 0.0).abs() < 0.01);
    assert!((rms - 0.0).abs() < 0.01);
}
