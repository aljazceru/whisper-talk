use anyhow::Result;
use clap::{Parser, Subcommand};
use std::net::SocketAddr;
use std::path::PathBuf;

pub use backend::{run_backend, BackendArgs};
pub use config::{run_config, ConfigArgs};
pub use mic_osd::{run_mic_osd, MicOsdArgs};
pub use model::{run_model, ModelArgs};
pub use setup::{run_setup, SetupArgs};
pub use state::{run_state, StateArgs};
pub use status::{run_status, StatusArgs};
pub use systemd::{run_systemd, SystemdArgs};
pub use uninstall::{run_uninstall, UninstallArgs};
pub use validate::{run_validate, ValidateArgs};
pub use waybar::{run_waybar, WaybarArgs};

pub mod backend;
pub mod config;
pub mod mic_osd;
pub mod model;
pub mod setup;
pub mod state;
pub mod status;
pub mod systemd;
pub mod uninstall;
pub mod validate;
pub mod waybar;

#[derive(Parser, Debug)]
#[command(name = "whisper-talk", version, about = "System-wide voice dictation for Linux", long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,

    #[arg(short, long, global = true)]
    pub quiet: bool,

    #[arg(short, long, global = true)]
    pub verbose: bool,

    #[arg(long, global = true)]
    pub debug: bool,

    #[arg(long, global = true)]
    pub no_progress: bool,

    #[arg(long, global = true)]
    pub log_file: Option<PathBuf>,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    Daemon(DaemonArgs),
    Setup(SetupArgs),
    Config(ConfigArgs),
    Waybar(WaybarArgs),
    MicOsd(MicOsdArgs),
    Systemd(SystemdArgs),
    Model(ModelArgs),
    Backend(BackendArgs),
    State(StateArgs),
    Status(StatusArgs),
    Validate(ValidateArgs),
    Uninstall(UninstallArgs),
}

#[derive(clap::Args, Debug, Clone)]
pub struct DaemonArgs {
    #[arg(
        long,
        value_name = "ADDRESS",
        value_parser = clap::value_parser!(SocketAddr),
        help = "Address to bind the OpenAI-compatible transcription API (or set `api_bind` in config)"
    )]
    pub api_bind: Option<SocketAddr>,

    #[arg(
        long,
        help = "Run headless without the tray/settings GUI (default when no display is available)"
    )]
    pub no_gui: bool,

    #[arg(
        long,
        help = "Show the settings panel at startup instead of only the tray icon"
    )]
    pub show_settings: bool,
}

pub fn run_cli(cli: Cli) -> Result<()> {
    match cli.command {
        Commands::Daemon(_) => unreachable!("daemon command is handled in main"),
        Commands::Setup(args) => run_setup(args),
        Commands::Config(args) => run_config(args),
        Commands::Waybar(args) => run_waybar(args),
        Commands::MicOsd(args) => run_mic_osd(args),
        Commands::Systemd(args) => run_systemd(args),
        Commands::Model(args) => run_model(args),
        Commands::Backend(args) => run_backend(args),
        Commands::State(args) => run_state(args),
        Commands::Status(args) => run_status(args),
        Commands::Validate(args) => run_validate(args),
        Commands::Uninstall(args) => run_uninstall(args),
    }
}
