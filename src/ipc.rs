//! Local control-socket protocol and file-backed daemon IPC.
//!
//! The daemon publishes recording state through files under the state
//! directory and accepts newline-delimited JSON commands on a Unix socket.

use crate::error::{Result, WhisperTalkError};
use crate::instance_lock;
use crate::paths::Paths;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const RECORDING_IDLE: &str = "idle";
pub const RECORDING_ACTIVE: &str = "recording";
pub const RECORDING_PROCESSING: &str = "processing";
pub const VALID_RECORDING_STATES: [&str; 3] =
    [RECORDING_IDLE, RECORDING_ACTIVE, RECORDING_PROCESSING];

const SOCKET_NAME: &str = "whisper-talk.sock";
const CLIENT_TIMEOUT: Duration = Duration::from_secs(2);

/// Commands accepted on the control socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ControlRequest {
    Ping,
    Status,
}

/// Reply written as a single JSON line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlResponse {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pong: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<DaemonStatus>,
}

/// Snapshot returned by the `status` command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub running: bool,
    pub recording: String,
    pub audio_level: f32,
    pub pid: u32,
}

impl ControlResponse {
    pub fn ok_pong() -> Self {
        Self {
            ok: true,
            error: None,
            pong: Some(true),
            status: None,
        }
    }

    pub fn ok_status(status: DaemonStatus) -> Self {
        Self {
            ok: true,
            error: None,
            pong: None,
            status: Some(status),
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            pong: None,
            status: None,
        }
    }
}

/// Preferred socket path: `$XDG_RUNTIME_DIR/whisper-talk.sock`, otherwise the
/// daemon state directory.
pub fn socket_path(paths: &Paths) -> PathBuf {
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
        let runtime = PathBuf::from(runtime);
        if runtime.is_dir() {
            return runtime.join(SOCKET_NAME);
        }
    }
    paths.state_dir.join(SOCKET_NAME)
}

pub fn encode_request(request: &ControlRequest) -> Result<String> {
    serde_json::to_string(request)
        .map(|mut line| {
            line.push('\n');
            line
        })
        .map_err(|e| WhisperTalkError::System(format!("Failed to encode control request: {e}")))
}

pub fn decode_request(line: &str) -> std::result::Result<ControlRequest, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err("empty control request".to_string());
    }
    serde_json::from_str(trimmed).map_err(|e| format!("invalid control request: {e}"))
}

pub fn encode_response(response: &ControlResponse) -> Result<String> {
    serde_json::to_string(response)
        .map(|mut line| {
            line.push('\n');
            line
        })
        .map_err(|e| WhisperTalkError::System(format!("Failed to encode control response: {e}")))
}

pub fn decode_response(line: &str) -> std::result::Result<ControlResponse, String> {
    serde_json::from_str(line.trim()).map_err(|e| format!("invalid control response: {e}"))
}

pub fn parse_recording_status(raw: &str) -> std::result::Result<&'static str, String> {
    match raw.trim() {
        RECORDING_IDLE => Ok(RECORDING_IDLE),
        RECORDING_ACTIVE => Ok(RECORDING_ACTIVE),
        RECORDING_PROCESSING => Ok(RECORDING_PROCESSING),
        other => Err(format!(
            "invalid recording status: '{other}' (expected: idle, recording, processing)"
        )),
    }
}

pub fn parse_audio_level(raw: &str) -> std::result::Result<f32, String> {
    raw.trim()
        .parse::<f32>()
        .map_err(|_| format!("invalid audio level: '{}' (expected: float)", raw.trim()))
}

pub fn read_recording_status(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn read_audio_level(path: &Path) -> Option<f32> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| parse_audio_level(&s).ok())
}

pub fn snapshot_status(paths: &Paths) -> DaemonStatus {
    let recording = read_recording_status(&paths.recording_status_file)
        .and_then(|raw| parse_recording_status(&raw).ok().map(str::to_string))
        .unwrap_or_else(|| RECORDING_IDLE.to_string());
    let audio_level = read_audio_level(&paths.audio_level_file).unwrap_or(0.0);
    DaemonStatus {
        running: instance_lock::is_held(&paths.lock_file),
        recording,
        audio_level,
        pid: std::process::id(),
    }
}

pub fn handle_request(request: ControlRequest, paths: &Paths) -> ControlResponse {
    match request {
        ControlRequest::Ping => ControlResponse::ok_pong(),
        ControlRequest::Status => ControlResponse::ok_status(snapshot_status(paths)),
    }
}

pub fn handle_line(line: &str, paths: &Paths) -> ControlResponse {
    match decode_request(line) {
        Ok(request) => handle_request(request, paths),
        Err(error) => ControlResponse::error(error),
    }
}

/// Send one request and read one response.
pub fn send_request(socket: &Path, request: &ControlRequest) -> Result<ControlResponse> {
    let mut stream = UnixStream::connect(socket).map_err(|e| {
        WhisperTalkError::System(format!(
            "Failed to connect to control socket {}: {e}",
            socket.display()
        ))
    })?;
    stream
        .set_read_timeout(Some(CLIENT_TIMEOUT))
        .map_err(|e| WhisperTalkError::System(format!("Failed to set socket timeout: {e}")))?;
    stream
        .set_write_timeout(Some(CLIENT_TIMEOUT))
        .map_err(|e| WhisperTalkError::System(format!("Failed to set socket timeout: {e}")))?;

    let payload = encode_request(request)?;
    stream
        .write_all(payload.as_bytes())
        .map_err(|e| WhisperTalkError::System(format!("Failed to write control request: {e}")))?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| WhisperTalkError::System(format!("Failed to read control response: {e}")))?;
    decode_response(&line).map_err(WhisperTalkError::System)
}

pub fn query_status(paths: &Paths) -> Option<DaemonStatus> {
    send_request(&socket_path(paths), &ControlRequest::Status)
        .ok()
        .and_then(|response| response.status)
}

/// Background Unix-socket server. Dropping the handle requests shutdown.
pub struct ControlServer {
    stop: Arc<AtomicBool>,
    path: PathBuf,
    thread: Option<JoinHandle<()>>,
}

impl ControlServer {
    pub fn start(paths: Paths) -> Result<Self> {
        let path = socket_path(&paths);
        Self::bind(path, paths)
    }

    /// Bind the control server at an explicit path. Used by tests so they do
    /// not share `$XDG_RUNTIME_DIR` with a live daemon.
    pub fn bind(path: PathBuf, paths: Paths) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                WhisperTalkError::System(format!(
                    "Failed to create control socket directory {}: {e}",
                    parent.display()
                ))
            })?;
        }
        if path.exists() {
            let _ = fs::remove_file(&path);
        }

        let listener = UnixListener::bind(&path).map_err(|e| {
            WhisperTalkError::System(format!(
                "Failed to bind control socket {}: {e}",
                path.display()
            ))
        })?;
        listener.set_nonblocking(true).map_err(|e| {
            WhisperTalkError::System(format!("Failed to set control socket nonblocking: {e}"))
        })?;

        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_path = path.clone();
        let thread = thread::Builder::new()
            .name("whisper-talk-ipc".to_string())
            .spawn(move || serve_loop(listener, paths, thread_stop, thread_path))
            .map_err(|e| {
                WhisperTalkError::System(format!("Failed to spawn control socket thread: {e}"))
            })?;

        Ok(Self {
            stop,
            path,
            thread: Some(thread),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Unblock accept() by connecting once.
        let _ = UnixStream::connect(&self.path);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}

fn serve_loop(listener: UnixListener, paths: Paths, stop: Arc<AtomicBool>, path: PathBuf) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                if let Err(e) = serve_client(stream, &paths) {
                    tracing::debug!("control socket client error: {e}");
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                tracing::debug!("control socket accept error on {}: {e}", path.display());
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn serve_client(stream: UnixStream, paths: &Paths) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    let _ = stream.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_TIMEOUT));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let response = handle_line(&line, paths);
    let payload = encode_response(&response).unwrap_or_else(|_| {
        "{\"ok\":false,\"error\":\"failed to encode control response\"}\n".to_string()
    });
    writer.write_all(payload.as_bytes())?;
    writer.flush()?;
    Ok(())
}
