//! Startup banner for the `framer` CLI.
//!
//! Printed to **stderr** so it never contaminates machine-readable output on
//! stdout (e.g. `framer probe --format json`). Suppressed when `NO_BANNER` is
//! set, mirroring how professional CLIs behave.
//!
//! The logo is **pure ASCII** (figlet "Standard" font) on purpose: Unicode
//! box-drawing characters render as garbage in the default Windows console, so
//! we avoid them entirely for identical output on every platform.

/// The FRAMER logo in pure-ASCII figlet "Standard" style.
const LOGO: &str = r"
  _____ ____      _    __  __ _____ ____
 |  ___|  _ \    / \  |  \/  | ____|  _ \
 | |_  | |_) |  / _ \ | |\/| |  _| | |_) |
 |  _| |  _ <  / ___ \| |  | | |___|  _ <
 |_|   |_| \_\/_/   \_\_|  |_|_____|_| \_\";

/// Return the full banner string (logo + tagline + version).
pub fn banner() -> String {
    format!(
        "{LOGO}\n        the pure-Rust media engine - v{}\n",
        env!("CARGO_PKG_VERSION")
    )
}

/// True if the banner should be suppressed (env opt-out).
fn suppressed() -> bool {
    std::env::var_os("NO_BANNER").is_some()
}

/// Print the banner to stderr unless suppressed.
///
/// stderr is used deliberately: stdout stays reserved for data (JSON, media),
/// so `framer probe x.mp4 --format json > out.json` is never polluted.
pub fn print_banner() {
    if suppressed() {
        return;
    }
    eprintln!("{}", banner());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_contains_name_and_version() {
        let b = banner();
        assert!(b.contains("the pure-Rust media engine"));
        assert!(b.contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn banner_is_pure_ascii() {
        // Guarantees correct rendering in the Windows console.
        assert!(banner().is_ascii(), "banner must be ASCII-only");
    }
}
