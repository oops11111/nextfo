use nextfo_p01_owner_launcher::{launch, parse_args, Status};
use std::io::Write;
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    let status = match parse_args(&args) {
        Ok(path) => launch(&path),
        Err(_) => Status::Refused,
    };
    let _ = writeln!(std::io::stdout(), "status={}", status.fixed());
    std::process::ExitCode::from(status.code())
}
