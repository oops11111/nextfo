use std::process::Command;

fn action() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nextfo-install-action"))
}

#[test]
fn actual_binary_rejects_no_arguments_before_platform_probe() {
    let output = action().output().expect("run owned test binary");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        output.stderr,
        b"usage: nextfo-install-action preflight-upgrade\n"
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn actual_binary_rejects_extra_arguments_before_platform_probe() {
    let output = action()
        .arg("preflight-upgrade")
        .arg("extra")
        .output()
        .expect("run owned test binary");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        output.stderr,
        b"usage: nextfo-install-action preflight-upgrade\n"
    );
    assert!(output.stdout.is_empty());
}
