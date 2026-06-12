//! `framer` — the command-line front end for the FRAMER media engine.
//!
//! Currently implements `framer probe`, an ffprobe-style inspector built on the
//! pure-Rust MP4 demuxer. More subcommands (transcode, remux) land as the codec
//! and filter crates come online.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{CommandFactory, Parser, Subcommand, ValueEnum};

mod banner;
mod probe;
mod remux;
mod transcode;

/// FRAMER — a safe, fast, pure-Rust media engine.
#[derive(Parser)]
#[command(name = "framer", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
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

    /// Full pipeline: demux -> decode -> filter -> encode -> mux.
    Transcode {
        /// Input media file.
        #[arg(short = 'i', long = "input")]
        input: PathBuf,
        /// Output media file.
        output: PathBuf,
        /// Video filter, e.g. `scale=1280:720` (ffmpeg-style `-vf`).
        #[arg(long = "vf")]
        vf: Option<String>,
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

    // Bare `framer` with no subcommand: show the banner (a human is looking at
    // the tool), then the usage help. Subcommands stay banner-free so piped
    // output is never polluted.
    let Some(command) = cli.command else {
        banner::print_banner();
        let _ = Cli::command().print_help();
        eprintln!();
        return ExitCode::SUCCESS;
    };

    let result = match command {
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
        Command::Transcode { input, output, vf } => transcode::run(transcode::Options {
            input: &input,
            output: &output,
            vf: vf.as_deref(),
        }),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("framer: error: {e}");
            ExitCode::FAILURE
        }
    }
}
