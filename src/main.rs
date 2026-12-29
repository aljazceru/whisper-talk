use clap::Parser;
use whisper_talk::cli::{self, Cli};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    if let Err(e) = whisper_talk::logger::init_logging(
        cli.quiet,
        cli.verbose,
        cli.debug,
        cli.no_progress,
        cli.log_file.as_deref(),
    ) {
        eprintln!("Failed to initialize logging: {}", e);
    }

    if let cli::Commands::Daemon(args) = &cli.command {
        return whisper_talk::run_daemon(args.clone()).await;
    }

    cli::run_cli(cli)
}
