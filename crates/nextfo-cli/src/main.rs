//! Minimal Nextfo command-line entry point (M1 placeholder).

use std::process::ExitCode;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("-h") | Some("--help") | None => {
            print!("{}", help_text());
            ExitCode::SUCCESS
        }
        Some("-V") | Some("--version") => {
            println!("{}", version_text());
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("nextfo-cli: unknown argument '{other}'. See --help.");
            ExitCode::from(2)
        }
    }
}

fn help_text() -> &'static str {
    "\
Nextfo command-line interface (M1 仅占位)

Usage:
  nextfo-cli --help
  nextfo-cli --version

Options:
  -h, --help       Show this help
  -V, --version    Show version

No import / up / down commands are implemented in this milestone.
"
}

fn version_text() -> String {
    format!("nextfo-cli {VERSION} (Nextfo)")
}

#[cfg(test)]
mod tests {
    use super::{help_text, version_text};

    #[test]
    fn help_and_version_mention_nextfo() {
        assert!(help_text().contains("Nextfo"));
        assert!(version_text().contains("Nextfo"));
        assert!(version_text().contains("0.1.0"));
    }
}
