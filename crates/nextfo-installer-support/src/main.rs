fn main() {
    let code = nextfo_installer_support::run_cli(std::env::args_os().skip(1));
    std::process::exit(i32::from(code));
}
