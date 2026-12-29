//! skywatch-cli: the AURORA ground tool on the command line.
//!
//! Each command lives in its own module with its arguments (`Args`) and a
//! `run` function. Options that every command takes are in [`Global`].

mod card;
mod connect;
mod format;
mod ping;
mod ports;
mod raw;
mod sensors;
mod status;
mod thresholds;

use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about = "Ground tool for AURORA, over SMP")]
struct Cli {
    #[command(flatten)]
    global: Global,

    #[command(subcommand)]
    command: Command,
}

/// Options for every command
#[derive(clap::Args)]
pub struct Global {
    /// Serial port of the flight computer. Default: the only ESP32-S3
    /// USB-Serial-JTAG port, if there is exactly one
    #[arg(short, long, global = true, env = "SKYWATCH_PORT")]
    pub port: Option<String>,

    /// Response timeout per request, ms
    #[arg(long, global = true, default_value_t = 1000)]
    pub timeout: u64,

    /// Resends after a timeout or a corrupt response
    #[arg(long, global = true, default_value_t = 2)]
    pub retries: u8,

    /// Pause between the lines of one SMP request, ms
    #[arg(long, global = true, default_value_t = 5, hide = true)]
    pub line_gap: u64,

    /// Print JSON (one object per line) instead of text
    #[arg(long, global = true)]
    pub json: bool,

    /// Show SMP traffic (-v) or every frame (-vv)
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,
}

#[derive(Subcommand)]
enum Command {
    /// List serial ports (USB ones; --all for every port)
    Ports(ports::Args),
    /// Check that the flight computer answers (os echo)
    Ping(ping::Args),
    /// Flight state, firmware image and uptime
    Status,
    /// Latest sensor samples
    Sensors(sensors::Args),
    /// Flight thresholds of the state machine: show, set, defaults
    Thresholds(thresholds::Args),
    /// Flight logs on the SD card: list and download
    Flight(card::Args),
    /// Files of the firmware's logger on the SD card: list and download
    Logs(card::Args),
    /// Send any SMP command and print the response as JSON (debugging)
    #[command(hide = true)]
    Raw(raw::Args),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(cli.global.verbose);

    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<()> {
    let global = &cli.global;
    match &cli.command {
        Command::Ports(args) => ports::run(global, args),
        Command::Ping(args) => ping::run(global, args),
        Command::Status => status::run(global),
        Command::Sensors(args) => sensors::run(global, args),
        Command::Thresholds(args) => thresholds::run(global, args),
        Command::Flight(args) => card::run(global, args, &card::FLIGHT_LOGS),
        Command::Logs(args) => card::run(global, args, &card::LOG_FILES),
        Command::Raw(args) => raw::run(global, args),
    }
}

fn init_logging(verbose: u8) {
    let filter = match verbose {
        0 => "warn",
        1 => "warn,aurora_link=debug,mcumgr_toolkit=info",
        _ => "warn,aurora_link=trace,mcumgr_toolkit=debug",
    };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| filter.into()),
        )
        .with_writer(std::io::stderr)
        .init();
}
