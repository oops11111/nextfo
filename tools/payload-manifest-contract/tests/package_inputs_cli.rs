#![cfg(feature = "manifest-inputs")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nextfo-package-inputs-cli-{}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("unique owned integration-test directory");
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Ok(entries) = fs::read_dir(&self.0) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let _ = fs::remove_file(path);
                }
            }
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn spec_text(old_path: &Path, new_path: &Path) -> String {
    format!(
        "schema_version=1\nold_package_member_id=old-package\nold_installed_file_id=old-installed\nnew_package_member_id=new-package\nnew_installed_file_id=new-installed\ndestination_root_symbol=ProgramFilesNextfo\nold_staged_member_path={}\nnew_staged_member_path={}\n",
        old_path.display(),
        new_path.display()
    )
}

fn invoke(command: &str, spec: &Path, output: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nextfo-package-inputs"))
        .arg(command)
        .arg(spec)
        .arg(output)
        .output()
        .expect("run the local offline input tool")
}

// Keep external process creation out of the journal unit-test process.
// A fork can transiently retain another thread's file lock until exec,
// even with close-on-exec descriptors.
#[cfg(unix)]
#[test]
fn fifo_staged_member_is_rejected_without_blocking() {
    use nextfo_payload_manifest_contract::package_inputs::{build_from_spec, PackageInputError};
    let dir = TempDir::new();
    let fifo = dir.path("old-member.bin");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo available on unix test hosts");
    assert!(status.success());
    let new_path = dir.path("new-member.bin");
    fs::write(&new_path, b"new expanded member bytes").unwrap();
    let spec_path = dir.path("spec.txt");
    fs::write(&spec_path, spec_text(&fifo, &new_path)).unwrap();
    assert_eq!(
        build_from_spec(&spec_path),
        Err(PackageInputError::InputUnavailable)
    );
    fs::remove_file(&fifo).unwrap();
}

#[test]
fn cli_generate_is_reproducible_and_readback_is_verified() {
    let dir = TempDir::new();
    let old_path = dir.path("old-member.bin");
    let new_path = dir.path("new-member.bin");
    let spec_path = dir.path("spec.txt");
    let first_output = dir.path("inputs-a.txt");
    let second_output = dir.path("inputs-b.txt");
    fs::write(&old_path, b"old staged service image").unwrap();
    fs::write(&new_path, b"new staged service image").unwrap();
    let relative_spec =
        spec_text(Path::new("old-member.bin"), Path::new("new-member.bin")).replace('\n', "\r\n");
    fs::write(&spec_path, relative_spec).unwrap();

    assert!(invoke("generate", &spec_path, &first_output)
        .status
        .success());
    assert!(invoke("generate", &spec_path, &second_output)
        .status
        .success());
    assert!(invoke("verify", &spec_path, &first_output).status.success());
    let verified =
        nextfo_payload_manifest_contract::package_inputs::read_verified(&spec_path, &first_output)
            .unwrap();
    assert_eq!(verified.old_package_member().record_id, "old-package");
    assert_eq!(verified.new_package_member().record_id, "new-package");
    assert_eq!(
        verified.planned_install().new_destination_strategy,
        "attempt-bound-service-image-v1"
    );
    let first = fs::read(&first_output).unwrap();
    let second = fs::read(&second_output).unwrap();
    assert_eq!(first, second);
    let rendered = String::from_utf8(first).unwrap();
    assert!(!rendered.contains(&dir.0.to_string_lossy().to_string()));
    assert!(!rendered.contains("attempt_id"));
    assert!(rendered.contains("new_destination_strategy=attempt-bound-service-image-v1\n"));
    assert!(rendered.contains("old_installed_observation=not-observed\n"));
    assert!(rendered.contains("post_install_observation=not-observed\n"));
}

#[test]
fn cli_rejects_same_length_substitution_on_readback() {
    let dir = TempDir::new();
    let old_path = dir.path("old-member.bin");
    let new_path = dir.path("new-member.bin");
    let spec_path = dir.path("spec.txt");
    let artifact = dir.path("bundle.txt");
    fs::write(&old_path, b"old staged service image").unwrap();
    fs::write(&new_path, b"new staged service image").unwrap();
    fs::write(&spec_path, spec_text(&old_path, &new_path)).unwrap();
    assert!(invoke("generate", &spec_path, &artifact).status.success());

    fs::write(&new_path, b"BAD staged service image").unwrap();
    let result = invoke("verify", &spec_path, &artifact);
    assert_eq!(result.status.code(), Some(1));
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert_eq!(stderr.trim(), "invalid package-input bundle");
    assert!(!stderr.contains(&dir.0.to_string_lossy().to_string()));
    assert!(artifact.is_file());
}

#[test]
fn cli_missing_or_invalid_input_creates_no_artifact_and_existing_output_is_preserved() {
    let dir = TempDir::new();
    let old_path = dir.path("old-member.bin");
    let new_path = dir.path("missing-member.bin");
    let spec_path = dir.path("spec.txt");
    let output = dir.path("bundle.txt");
    fs::write(&old_path, b"old staged service image").unwrap();
    fs::write(&spec_path, spec_text(&old_path, &new_path)).unwrap();
    let missing = invoke("generate", &spec_path, &output);
    assert_eq!(missing.status.code(), Some(1));
    assert!(!output.exists());

    fs::write(&new_path, b"new staged service image").unwrap();
    fs::write(
        &spec_path,
        format!("{}unknown=value\n", spec_text(&old_path, &new_path)),
    )
    .unwrap();
    let invalid = invoke("generate", &spec_path, &output);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(!output.exists());

    let invalid_id = spec_text(&old_path, &new_path).replace(
        "old_package_member_id=old-package",
        "old_package_member_id=bad id",
    );
    fs::write(&spec_path, invalid_id).unwrap();
    let invalid = invoke("generate", &spec_path, &output);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(!output.exists());

    fs::write(&spec_path, spec_text(&old_path, &new_path)).unwrap();
    fs::write(&new_path, b"").unwrap();
    let empty = invoke("generate", &spec_path, &output);
    assert_eq!(empty.status.code(), Some(1));
    assert!(!output.exists());

    fs::write(&new_path, b"new staged service image").unwrap();
    fs::write(&spec_path, spec_text(&old_path, &new_path)).unwrap();
    fs::write(&output, b"sentinel").unwrap();
    let existing = invoke("generate", &spec_path, &output);
    assert_eq!(existing.status.code(), Some(1));
    assert_eq!(fs::read(&output).unwrap(), b"sentinel");
}

#[test]
fn cli_verifies_exact_expanded_tree_without_reporting_paths_or_contents() {
    let temp = TempDir::new();
    let list = temp.path("trusted.tsv");
    let root = temp.path("expanded");
    let notice = root.join("NOTICE.md");
    let nested = root.join("licenses");
    let license = nested.join("LICENSE");
    let product = root.join("product.exe");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&nested).unwrap();
    fs::write(&notice, b"abc").unwrap();
    fs::write(&license, b"abc").unwrap();
    fs::write(&product, b"abc").unwrap();
    let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let expected =
        format!("{sha}\t3\tNOTICE.md\r\n{sha}\t3\tlicenses/LICENSE\r\n{sha}\t3\tproduct.exe\r\n");
    fs::write(&list, &expected).unwrap();
    let check = || invoke("verify-tree", &list, &root);
    let reject = || {
        let result = check();
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        assert_eq!(
            String::from_utf8(result.stderr).unwrap().trim(),
            "expanded tree mismatch"
        );
    };
    let result = check();
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim(),
        "expanded tree verified"
    );

    fs::write(&license, b"abd").unwrap();
    reject();
    fs::write(&license, b"abcd").unwrap();
    reject();
    fs::write(&license, b"abc").unwrap();
    fs::remove_file(&notice).unwrap();
    reject();
    fs::write(&notice, b"abc").unwrap();
    let extra = root.join("private-detail");
    fs::write(&extra, b"abc").unwrap();
    reject();
    fs::remove_file(&extra).unwrap();
    fs::create_dir(&extra).unwrap();
    reject();
    fs::remove_dir(&extra).unwrap();
    fs::write(&list, expected.replace("\t3\tNOTICE.md", "\t4\tNOTICE.md")).unwrap();
    reject();
    fs::write(&list, expected.replace("NOTICE.md", "notice.md")).unwrap();
    reject();
    fs::write(&list, "private-detail").unwrap();
    let invalid = check();
    assert_eq!(invalid.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(invalid.stderr).unwrap().trim(),
        "invalid trusted file list"
    );
    fs::remove_dir_all(&root).unwrap();
}
