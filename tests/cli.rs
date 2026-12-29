use clap::{CommandFactory, Parser};
use std::process::Command;
use whisper_talk::cli::{Cli, Commands};

fn parse(args: &[&str]) -> Cli {
    Cli::try_parse_from(args).unwrap_or_else(|e| panic!("failed to parse {args:?}: {e}"))
}

#[test]
fn clap_command_debug_assert_is_valid() {
    Cli::command().debug_assert();
}

#[test]
fn daemon_flags_parse() {
    let cli = parse(&[
        "whisper-talk",
        "daemon",
        "--api-bind",
        "127.0.0.1:11434",
        "--no-gui",
        "--show-settings",
    ]);
    match cli.command {
        Commands::Daemon(args) => {
            assert_eq!(args.api_bind.unwrap().to_string(), "127.0.0.1:11434");
            assert!(args.no_gui);
            assert!(args.show_settings);
        }
        other => panic!("expected daemon, got {other:?}"),
    }
}

#[test]
fn global_logging_flags_parse() {
    let cli = parse(&[
        "whisper-talk",
        "--verbose",
        "--debug",
        "--no-progress",
        "--log-file",
        "/tmp/whisper-talk.log",
        "status",
    ]);
    assert!(cli.verbose);
    assert!(cli.debug);
    assert!(cli.no_progress);
    assert_eq!(
        cli.log_file.as_deref(),
        Some(std::path::Path::new("/tmp/whisper-talk.log"))
    );
    assert!(matches!(cli.command, Commands::Status(_)));
}

#[test]
fn config_set_and_model_download_parse() {
    let cli = parse(&[
        "whisper-talk",
        "config",
        "set",
        "transcription.model",
        "base",
    ]);
    match cli.command {
        Commands::Config(args) => match args.command {
            whisper_talk::cli::config::ConfigCommands::Set { key, value } => {
                assert_eq!(key, "transcription.model");
                assert_eq!(value, "base");
            }
            other => panic!("expected config set, got {other:?}"),
        },
        other => panic!("expected config, got {other:?}"),
    }

    let cli = parse(&["whisper-talk", "model", "download", "tiny", "--force"]);
    match cli.command {
        Commands::Model(args) => match args.command {
            whisper_talk::cli::model::ModelCommands::Download { name, force } => {
                assert_eq!(name, "tiny");
                assert!(force);
            }
            other => panic!("expected model download, got {other:?}"),
        },
        other => panic!("expected model, got {other:?}"),
    }
}

#[test]
fn invalid_api_bind_is_rejected() {
    let err = Cli::try_parse_from(["whisper-talk", "daemon", "--api-bind", "not-an-address"])
        .unwrap_err();
    let rendered = err.to_string();
    assert!(
        rendered.contains("invalid value") || rendered.contains("not-an-address"),
        "{rendered}"
    );
}

#[test]
fn unknown_subcommand_is_rejected() {
    assert!(Cli::try_parse_from(["whisper-talk", "explode"]).is_err());
}

#[test]
fn help_and_version_succeed_headless() {
    let bin = env!("CARGO_BIN_EXE_whisper-talk");
    let help = Command::new(bin).arg("--help").output().unwrap();
    assert!(help.status.success());
    let stdout = String::from_utf8_lossy(&help.stdout);
    assert!(stdout.contains("whisper-talk"));
    assert!(stdout.contains("daemon"));

    let version = Command::new(bin).arg("--version").output().unwrap();
    assert!(version.status.success());
    let stdout = String::from_utf8_lossy(&version.stdout);
    assert!(stdout.contains("whisper-talk"));
}

#[test]
fn systemd_unit_rewrites_exec_start() {
    let unit = whisper_talk::cli::systemd::render_service_unit("/home/me/.cargo/bin/whisper-talk");
    assert!(unit.contains("ExecStart=/home/me/.cargo/bin/whisper-talk daemon --no-gui"));
    assert!(!unit.contains("/usr/local/bin/whisper-talk"));
    assert!(unit.contains("Restart=on-failure"));
}
