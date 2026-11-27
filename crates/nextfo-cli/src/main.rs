//! Nextfo command-line entry point.
//!
//! M2 PR-b adds `smoke`, which starts a local SOCKS5 session through a
//! landing file using the clash-rs sidecar. This command does not drive the
//! protection state machine or the IPC service.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;

use clap::{Parser, Subcommand};
use nextfo_core::LandingParams;
use nextfo_dataplane::{ChainConfig, ClashRsSidecar, Dataplane, Inbound};
use nextfo_exitfile::ExitFile;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().collect();
    if raw.len() == 1 {
        print!("{}", help_text());
        return ExitCode::SUCCESS;
    }
    match raw.get(1).map(String::as_str) {
        Some("-h") | Some("--help") => {
            print!("{}", help_text());
            ExitCode::SUCCESS
        }
        Some("-V") | Some("--version") => {
            println!("{}", version_text());
            ExitCode::SUCCESS
        }
        _ => match Cli::try_parse() {
            Ok(cli) => dispatch(cli),
            Err(err) => {
                // clap already uses exit code 2 for usage errors (missing
                // required flags, unknown arguments, etc.).
                err.exit()
            }
        },
    }
}

fn dispatch(cli: Cli) -> ExitCode {
    match cli.command {
        None => {
            print!("{}", help_text());
            ExitCode::SUCCESS
        }
        Some(Command::Smoke {
            exit_file,
            listen,
            clash_bin,
        }) => run_smoke(exit_file, listen, clash_bin),
    }
}

fn run_smoke(exit_file: PathBuf, listen: String, clash_bin: Option<PathBuf>) -> ExitCode {
    let file = match nextfo_exitfile::parse_path(&exit_file) {
        Ok(file) => file,
        Err(e) => {
            eprintln!("nextfo-cli: failed to parse landing file: {e}");
            return ExitCode::from(1);
        }
    };

    if !file.landing.enabled_for_connect() {
        eprintln!(
            "nextfo-cli: landing '{}' is parsed only and is not enabled for connect ({}). 仅解析，不作为连接验收。",
            file.landing.name,
            protocol_variant(&file.landing.params)
        );
        return ExitCode::from(1);
    }

    let bin = match resolve_clash_bin(clash_bin) {
        Ok(path) => path,
        Err(msg) => {
            eprintln!("nextfo-cli: {msg}");
            return ExitCode::from(1);
        }
    };

    let chain = ChainConfig {
        landing: file.landing.clone(),
        front: None,
        inbound: Inbound::Socks {
            listen: listen.clone(),
        },
    };

    let mut dataplane = ClashRsSidecar::new(bin);
    if let Err(e) = dataplane.start(&chain) {
        eprintln!("nextfo-cli: {e}");
        return ExitCode::from(1);
    }

    print_smoke_banner(&listen, &file);
    let code = match wait_for_ctrl_c() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("nextfo-cli: {msg}");
            ExitCode::from(1)
        }
    };
    if let Err(e) = dataplane.stop() {
        eprintln!("nextfo-cli: {e}");
        return ExitCode::from(1);
    }
    println!("stopped; temporary clash-rs profile deleted.");
    code
}

fn print_smoke_banner(listen: &str, file: &ExitFile) {
    let check = match &file.check_url {
        Some(_) => "present",
        None => "absent",
    };
    println!("listen: {listen}");
    println!("landing name: {}", file.landing.name);
    println!("landing server: {}", file.landing.server);
    println!("protocol: {}", protocol_variant(&file.landing.params));
    println!("check_url: {check}");
    println!(
        "dataplane: clash-rs {} sidecar (process name clash-rs)",
        nextfo_dataplane::clashrs_config::CLASH_RS_TAG
    );
    println!("Press Ctrl+C to stop.");
}

fn protocol_variant(params: &LandingParams) -> String {
    match params {
        LandingParams::VlessReality { flow, .. } => format!("vless-reality ({flow})"),
        LandingParams::SsAead { method, .. } => format!("ss-aead ({})", method.as_str()),
        LandingParams::Hysteria2 { .. } => "hysteria2".into(),
    }
}

fn resolve_clash_bin(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "clash-rs binary not found: {} (pass --clash-bin)",
            path.display()
        ));
    }
    which_clash_rs()
        .ok_or_else(|| "clash-rs binary not found on PATH; pass --clash-bin <path>".into())
}

fn which_clash_rs() -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        "clash-rs.exe"
    } else {
        "clash-rs"
    };
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn wait_for_ctrl_c() -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    ctrlc::set_handler(move || {
        let _ = tx.send(());
    })
    .map_err(|e| format!("failed to install Ctrl+C handler: {e}"))?;
    rx.recv()
        .map_err(|e| format!("failed to wait for Ctrl+C: {e}"))
}

fn help_text() -> &'static str {
    "\
Nextfo command-line interface

Usage:
  nextfo-cli --help
  nextfo-cli --version
  nextfo-cli smoke --exit-file <path> --listen 127.0.0.1:17890 [--clash-bin <path>]

Options:
  -h, --help       Show this help
  -V, --version    Show version

Commands:
  smoke            Start a local SOCKS5 session through a landing file
                   (clash-rs sidecar). Stays in the foreground until Ctrl+C,
                   then stops the sidecar and deletes the temporary profile.
                   Output never includes UUIDs, passwords, or Reality keys.

This command does not implement import / up / down or the protection
state machine.
"
}

fn version_text() -> String {
    format!("nextfo-cli {VERSION} (Nextfo)")
}

#[derive(Parser, Debug)]
#[command(
    name = "nextfo-cli",
    version = concat!("nextfo-cli ", env!("CARGO_PKG_VERSION"), " (Nextfo)"),
    about = "Nextfo command-line interface",
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Start a local SOCKS5 smoke session through a landing file.
    Smoke {
        /// Path to a landing file (keep this file outside the repository).
        #[arg(long)]
        exit_file: PathBuf,
        /// SOCKS5 listen address. Must be 127.0.0.1 with a non-zero port.
        #[arg(long, default_value = "127.0.0.1:17890")]
        listen: String,
        /// Path to a clash-rs binary built outside the repository. If omitted,
        /// `clash-rs` is looked up on PATH.
        #[arg(long)]
        clash_bin: Option<PathBuf>,
    },
}

#[cfg(test)]
mod tests {
    use super::{help_text, protocol_variant, version_text};
    use nextfo_core::{LandingParams, Secret, SsMethod};

    #[test]
    fn help_and_version_mention_nextfo() {
        assert!(help_text().contains("Nextfo"));
        assert!(help_text().contains("smoke"));
        assert!(version_text().contains("Nextfo"));
        assert!(version_text().contains("0.1.0"));
    }

    #[test]
    fn protocol_variant_has_no_secrets() {
        let vless = LandingParams::VlessReality {
            uuid: Secret::new("00000000-0000-4000-8000-000000000003"),
            flow: "xtls-rprx-vision".into(),
            reality: nextfo_core::RealityParams {
                public_key: Secret::new("BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"),
                short_id: "01".into(),
                server_name: "example.com".into(),
            },
        };
        let text = protocol_variant(&vless);
        assert_eq!(text, "vless-reality (xtls-rprx-vision)");
        assert!(!text.contains("00000000"));
        assert!(!text.contains("BBBB"));
        assert!(!text.contains("01"));

        let ss = LandingParams::SsAead {
            method: SsMethod::Aes256Gcm,
            password: Secret::new("example-password-not-real"),
        };
        let text = protocol_variant(&ss);
        assert_eq!(text, "ss-aead (aes-256-gcm)");
        assert!(!text.contains("example-password-not-real"));
    }
}
