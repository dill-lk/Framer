//! `framer` — the command-line front end for the FRAMER media engine.
//!
//! Currently implements `framer probe`, an ffprobe-style inspector built on the
//! pure-Rust MP4 demuxer. More subcommands (transcode, remux) land as the codec
//! and filter crates come online.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};

mod probe;
mod remux;

/// FRAMER — a safe, fast, pure-Rust media engine.
#[derive(Parser)]
#[command(name = "framer", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect a media file and print its streams (like ffprobe).
    Probe {
        /// Path to the input media file (MP4 / ISO-BMFF).
        input: PathBuf,

        /// Output format.
        #[arg(long, value_enum, default_value_t = OutFormat::Text)]
        format: OutFormat,

        /// Walk the whole file and count packets per stream.
        #[arg(long)]
        count_packets: bool,
    },

    /// Copy streams into a new MP4 without re-encoding (like `ffmpeg -c copy`).
    Remux {
        /// Input media file (MP4 / ISO-BMFF).
        input: PathBuf,
        /// Output MP4 path.
        output: PathBuf,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum OutFormat {
    /// Human-readable text.
    Text,
    /// Machine-readable JSON.
    Json,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Probe {
            input,
            format,
            count_packets,
        } => {
            let fmt = match format {
                OutFormat::Text => probe::Format::Text,
                OutFormat::Json => probe::Format::Json,
            };
            probe::run(&input, fmt, count_packets)
        }
        Command::Remux { input, output } => remux::run(&input, &output),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("framer: error: {e}");
            ExitCode::FAILURE
        }
    }
}
