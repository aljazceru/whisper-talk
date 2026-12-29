use whisper_talk::instance_lock::{self, InstanceLock};
use whisper_talk::ipc::{
    self, parse_audio_level, parse_recording_status, ControlRequest, ControlResponse, ControlServer,
};
use whisper_talk::paths::Paths;

#[test]
fn request_and_response_round_trip() {
    let encoded = ipc::encode_request(&ControlRequest::Status).unwrap();
    assert!(encoded.ends_with('\n'));
    assert_eq!(
        ipc::decode_request(&encoded).unwrap(),
        ControlRequest::Status
    );

    let response = ControlResponse::ok_pong();
    let encoded = ipc::encode_response(&response).unwrap();
    assert_eq!(ipc::decode_response(&encoded).unwrap(), response);
}

#[test]
fn malformed_requests_become_error_responses() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::isolated(dir.path());

    let empty = ipc::handle_line("   ", &paths);
    assert!(!empty.ok);
    assert!(empty.error.unwrap().contains("empty"));

    let bad = ipc::handle_line("{nope", &paths);
    assert!(!bad.ok);
    assert!(bad.error.unwrap().contains("invalid control request"));

    let unknown = ipc::handle_line(r#"{"cmd":"explode"}"#, &paths);
    assert!(!unknown.ok);
}

#[test]
fn recording_status_and_audio_level_parsers() {
    assert_eq!(parse_recording_status(" idle\n").unwrap(), "idle");
    assert_eq!(parse_recording_status("recording").unwrap(), "recording");
    assert_eq!(parse_recording_status("processing").unwrap(), "processing");
    assert!(parse_recording_status("paused").is_err());

    assert_eq!(parse_audio_level("0.25").unwrap(), 0.25);
    assert!(parse_audio_level("loud").is_err());
}

#[test]
fn instance_lock_is_exclusive_and_detectable() {
    let dir = tempfile::tempdir().unwrap();
    let lock_path = dir.path().join("lock");

    assert!(!instance_lock::is_held(&lock_path));
    let held = InstanceLock::acquire(&lock_path).unwrap();
    assert!(instance_lock::is_held(&lock_path));
    assert!(InstanceLock::acquire(&lock_path).is_err());
    drop(held);
    assert!(!instance_lock::is_held(&lock_path));
}

#[test]
fn control_socket_serves_ping_and_status() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::isolated(dir.path());
    std::fs::write(&paths.recording_status_file, "recording").unwrap();
    std::fs::write(&paths.audio_level_file, "0.5").unwrap();
    let _lock = InstanceLock::acquire(&paths.lock_file).unwrap();

    let socket = dir.path().join("control.sock");
    let server = ControlServer::bind(socket.clone(), paths.clone()).unwrap();

    let pong = ipc::send_request(server.path(), &ControlRequest::Ping).unwrap();
    assert!(pong.ok);
    assert_eq!(pong.pong, Some(true));

    let status = ipc::send_request(server.path(), &ControlRequest::Status).unwrap();
    assert!(status.ok);
    let snapshot = status.status.expect("status payload");
    assert!(snapshot.running);
    assert_eq!(snapshot.recording, "recording");
    assert_eq!(snapshot.audio_level, 0.5);

    drop(server);
    assert!(!socket.exists());
}

#[test]
fn snapshot_falls_back_when_state_files_are_missing() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::isolated(dir.path());
    let snapshot = ipc::snapshot_status(&paths);
    assert!(!snapshot.running);
    assert_eq!(snapshot.recording, "idle");
    assert_eq!(snapshot.audio_level, 0.0);
}
