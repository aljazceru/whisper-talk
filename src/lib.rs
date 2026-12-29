//! whisper-talk library: configuration, audio capture, transcription, injection,
//! and the local control-socket protocol used by the CLI and daemon.

pub mod api;
pub mod app;
pub mod audio;
pub mod cli;
pub mod config;
pub mod control;
pub mod daemon;
pub mod device;
pub mod error;
#[cfg(feature = "gui")]
pub mod gui;
pub mod injection;
pub mod input;
pub mod instance_lock;
pub mod integration;
pub mod ipc;
pub mod logger;
pub mod paths;
pub mod transcription;
pub mod types;
pub mod visualizer;

pub use cli::Cli;
pub use daemon::run_daemon;
