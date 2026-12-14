//! Deterministic, offline input bundle producer for service-image package members.
//!
//! This module hashes caller-supplied staged files and records the planned
//! attempt-bound destination strategy. It does not observe an installed file,
//! choose an attempt, create a journal, or authorize installation.
//!
//! C-25 requires static, operator-controlled local paths, including the
//! working directory and its ancestors. The producer rejects ambiguous path
//! syntax, checks each directory for links or Windows reparse points and
//! reads only regular files. These checks cannot detect mapped drives,
//! remote mounts, or changes between checking and opening a path.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use crate::{
    journal::{self, AttemptId, JournalScope},
    validate, ByteClaim, ByteIdentity, Manifest, Record, RelationKind, RelationTarget, Role,
    RootClaim, Verdict,
};

mod tree;
pub use tree::verify_tree;

const SPEC_VERSION: u32 = 1;
const BUNDLE_VERSION: u32 = 1;
const BUNDLE_KIND: &str = "nextfo-package-manifest-inputs";
const DESTINATION_STRATEGY: &str = "attempt-bound-service-image-v1";
const DESTINATION_ROOT: &str = "ProgramFilesNextfo";
const MAX_SPEC_BYTES: usize = 64 * 1024;
const MAX_BUNDLE_BYTES: usize = 128 * 1024;
const MAX_STAGED_FILE_BYTES: u64 = 1024 * 1024 * 1024;
const HASH_BUFFER_BYTES: usize = 64 * 1024;
const SPEC_KEYS: &[&str] = &[
    "schema_version",
    "old_package_member_id",
    "old_installed_file_id",
    "new_package_member_id",
    "new_installed_file_id",
    "destination_root_symbol",
    "old_staged_member_path",
    "new_staged_member_path",
];
const BUNDLE_KEYS: &[&str] = &[
    "bundle_kind",
    "schema_version",
    "old_package_member_id",
    "old_package_member_sha256",
    "old_package_member_length",
    "new_package_member_id",
    "new_package_member_sha256",
    "new_package_member_length",
    "destination_root_symbol",
    "new_destination_strategy",
    "old_installed_record_id",
    "new_installed_record_id",
    "old_installed_observation",
    "post_install_observation",
];
static NEXT_TEMP_OUTPUT: AtomicU64 = AtomicU64::new(1);

/// Fixed error categories only; diagnostics never retain or display local paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageInputError {
    InvalidSpec,
    InvalidBundle,
    InvalidFileList,
    TreeMismatch,
    InvalidIdentifier,
    InputUnavailable,
    InputChanged,
    InputTooLarge,
    EmptyInput,
    OutputExists,
    OutputFailure,
    ManifestMismatch,
    JournalBindingMismatch,
}

impl std::fmt::Display for PackageInputError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidSpec => "invalid input specification",
            Self::InvalidFileList => "invalid trusted file list",
            Self::TreeMismatch => "expanded tree mismatch",
            Self::InvalidBundle => "invalid package-input bundle",
            Self::InvalidIdentifier => "invalid record identifier",
            Self::InputUnavailable => "staged input unavailable",
            Self::InputChanged => "staged input changed while reading",
            Self::InputTooLarge => "staged input exceeds size limit",
            Self::EmptyInput => "staged input is empty",
            Self::OutputExists => "output already exists",
            Self::OutputFailure => "output operation failed",
            Self::ManifestMismatch => "manifest does not match package inputs",
            Self::JournalBindingMismatch => "journal scope does not match package inputs",
        })
    }
}

impl std::error::Error for PackageInputError {}

/// Private-path input specification. Paths are consumed locally and never
/// copied into the generated bundle or error messages. The wire format is a
/// bounded, fixed-order UTF-8 key/value document rather than JSON.
#[derive(Debug)]
struct InputSpec {
    schema_version: u32,
    old_package_member_id: String,
    old_installed_file_id: String,
    new_package_member_id: String,
    new_installed_file_id: String,
    destination_root_symbol: String,
    old_staged_member_path: String,
    new_staged_member_path: String,
}

/// Byte identity captured from an explicitly supplied expanded package member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageMemberInput {
    pub record_id: String,
    pub sha256: String,
    pub length: u64,
}

/// Explicit planned destination semantics. No concrete generation path or
/// post-install observation is included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedInstallInput {
    pub destination_root_symbol: String,
    pub new_destination_strategy: String,
    pub old_installed_record_id: String,
    pub new_installed_record_id: String,
    pub old_installed_observation: Option<String>,
    pub post_install_observation: Option<String>,
}

/// Reproducible package-input bundle. This is not a complete release or
/// installation manifest; the trusted host supplies independently observed
/// installed-file records when assembling the full `Manifest`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageInputBundle {
    bundle_kind: String,
    schema_version: u32,
    old_package_member: PackageMemberInput,
    new_package_member: PackageMemberInput,
    planned_install: PlannedInstallInput,
}

impl PackageInputBundle {
    pub fn old_package_member(&self) -> &PackageMemberInput {
        &self.old_package_member
    }

    pub fn new_package_member(&self) -> &PackageMemberInput {
        &self.new_package_member
    }

    pub fn planned_install(&self) -> &PlannedInstallInput {
        &self.planned_install
    }

    /// Compute the concrete relative path for this verified candidate and
    /// caller's transaction attempt using the journal's shared derivation.
    pub fn planned_new_destination_path(
        &self,
        attempt: AttemptId,
    ) -> Result<String, PackageInputError> {
        self.validate_shape()?;
        let generation = journal::service_image_generation(
            attempt,
            decode_digest(&self.new_package_member.sha256)?,
            self.new_package_member.length,
        );
        Ok(format!("images/{generation}/nextfo-cli.exe"))
    }

    /// Bind this deterministic input bundle to a complete, already validated
    /// manifest and caller-supplied attempt. The returned scope is still
    /// checked by `Journal::create`; this helper does not create a journal.
    pub fn bind_journal_scope<'a>(
        &self,
        manifest: &'a Manifest,
        attempt: AttemptId,
    ) -> Result<JournalScope<'a>, PackageInputError> {
        self.validate_shape()?;
        if validate(manifest).verdict != Verdict::ContractConsistent {
            return Err(PackageInputError::ManifestMismatch);
        }

        let old_package = find_record(
            manifest,
            &self.old_package_member.record_id,
            Role::PackageMember,
        )?;
        let new_package = find_record(
            manifest,
            &self.new_package_member.record_id,
            Role::PackageMember,
        )?;
        let old_installed = find_record(
            manifest,
            &self.planned_install.old_installed_record_id,
            Role::InstalledFile,
        )?;
        let new_installed = find_record(
            manifest,
            &self.planned_install.new_installed_record_id,
            Role::InstalledFile,
        )?;

        let old_identity = identity(old_package)?;
        let new_identity = identity(new_package)?;
        if old_identity.sha256 != self.old_package_member.sha256
            || old_identity.length != self.old_package_member.length
            || new_identity.sha256 != self.new_package_member.sha256
            || new_identity.length != self.new_package_member.length
            || !same_content(old_identity, identity(old_installed)?)
            || !same_content(new_identity, identity(new_installed)?)
            || !has_install_relation(manifest, &old_package.id, &old_installed.id)
            || !has_install_relation(manifest, &new_package.id, &new_installed.id)
        {
            return Err(PackageInputError::ManifestMismatch);
        }

        let expected_destination = self.planned_new_destination_path(attempt)?;
        let old_destination = old_installed
            .destination
            .as_ref()
            .ok_or(PackageInputError::ManifestMismatch)?;
        let new_destination = new_installed
            .destination
            .as_ref()
            .ok_or(PackageInputError::ManifestMismatch)?;
        if old_destination.root != RootClaim::ApprovedSymbol(DESTINATION_ROOT.to_owned())
            || !canonical_service_image_path(&old_destination.path)
            || new_destination.root != RootClaim::ApprovedSymbol(DESTINATION_ROOT.to_owned())
            || new_destination.path != expected_destination
        {
            return Err(PackageInputError::ManifestMismatch);
        }

        let scope = JournalScope {
            old_package: &old_package.id,
            new_package: &new_package.id,
            old_installed: &old_installed.id,
            new_installed: &new_installed.id,
            attempt,
        };
        journal::validate_scope(manifest, &scope)
            .map_err(|_| PackageInputError::JournalBindingMismatch)?;
        Ok(scope)
    }

    fn validate_shape(&self) -> Result<(), PackageInputError> {
        if self.bundle_kind != BUNDLE_KIND
            || self.schema_version != BUNDLE_VERSION
            || self.planned_install.destination_root_symbol != DESTINATION_ROOT
            || self.planned_install.new_destination_strategy != DESTINATION_STRATEGY
            || self.planned_install.old_installed_observation.is_some()
            || self.planned_install.post_install_observation.is_some()
            || !valid_identifier(&self.old_package_member.record_id)
            || !valid_identifier(&self.new_package_member.record_id)
            || !valid_identifier(&self.planned_install.old_installed_record_id)
            || !valid_identifier(&self.planned_install.new_installed_record_id)
            || !valid_digest(&self.old_package_member.sha256)
            || !valid_digest(&self.new_package_member.sha256)
            || self.old_package_member.length == 0
            || self.new_package_member.length == 0
            || (self.old_package_member.sha256 == self.new_package_member.sha256
                && self.old_package_member.length == self.new_package_member.length)
        {
            return Err(PackageInputError::InvalidBundle);
        }
        let ids = [
            &self.old_package_member.record_id,
            &self.new_package_member.record_id,
            &self.planned_install.old_installed_record_id,
            &self.planned_install.new_installed_record_id,
        ];
        for id in ids {
            if !valid_identifier(id) {
                return Err(PackageInputError::InvalidIdentifier);
            }
        }
        for index in 0..ids.len() {
            if ids[..index].contains(&ids[index]) {
                return Err(PackageInputError::InvalidIdentifier);
            }
        }
        Ok(())
    }
}

/// Build a bundle from a strict fixed-order UTF-8 spec. No output file is
/// touched here.
pub fn build_from_spec(
    spec_path: impl AsRef<Path>,
) -> Result<PackageInputBundle, PackageInputError> {
    let spec_path = spec_path.as_ref();
    reject_non_local_path(spec_path).map_err(|_| PackageInputError::InvalidSpec)?;
    let spec = read_spec(spec_path)?;
    validate_spec(&spec)?;
    // C-25: staged paths come from the spec document, so their text
    // form is validated before any of them is opened.
    reject_non_local_path_text(&spec.old_staged_member_path)
        .map_err(|_| PackageInputError::InvalidSpec)?;
    reject_non_local_path_text(&spec.new_staged_member_path)
        .map_err(|_| PackageInputError::InvalidSpec)?;
    let base = spec_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let old_path = resolve_input_path(base, &spec.old_staged_member_path);
    let new_path = resolve_input_path(base, &spec.new_staged_member_path);
    let old = hash_staged_file(&old_path)?;
    let new = hash_staged_file(&new_path)?;
    // C-26: old and new are hashed sequentially, not as one snapshot;
    // re-hash old after new so a change to old during the new read is
    // detected instead of binding a pair that never coexisted.
    let old_again = hash_staged_file(&old_path)?;
    if old_again.sha256 != old.sha256 || old_again.length != old.length {
        return Err(PackageInputError::InputChanged);
    }
    let bundle = PackageInputBundle {
        bundle_kind: BUNDLE_KIND.to_owned(),
        schema_version: BUNDLE_VERSION,
        old_package_member: PackageMemberInput {
            record_id: spec.old_package_member_id,
            sha256: old.sha256,
            length: old.length,
        },
        new_package_member: PackageMemberInput {
            record_id: spec.new_package_member_id,
            sha256: new.sha256,
            length: new.length,
        },
        planned_install: PlannedInstallInput {
            destination_root_symbol: DESTINATION_ROOT.to_owned(),
            new_destination_strategy: DESTINATION_STRATEGY.to_owned(),
            old_installed_record_id: spec.old_installed_file_id,
            new_installed_record_id: spec.new_installed_file_id,
            old_installed_observation: None,
            post_install_observation: None,
        },
    };
    bundle.validate_shape()?;
    Ok(bundle)
}

/// Generate deterministic key/value output. Invalid inputs are fully rejected
/// before any output file is created.
pub fn generate(
    spec_path: impl AsRef<Path>,
    output_path: impl AsRef<Path>,
) -> Result<(), PackageInputError> {
    let output_path = output_path.as_ref();
    reject_non_local_path(output_path).map_err(|_| PackageInputError::OutputFailure)?;
    let bundle = build_from_spec(spec_path)?;
    let bytes = encode_bundle(&bundle)?;
    check_parent_directories(output_path).map_err(|_| PackageInputError::OutputFailure)?;
    // Reject every existing leaf (including dangling links) before
    // creating a temporary. The hard link still enforces no replacement.
    match fs::symlink_metadata(output_path) {
        Ok(_) => return Err(PackageInputError::OutputExists),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(PackageInputError::OutputFailure),
    }
    let (temporary_path, mut output) = create_temp_output(output_path)?;
    // C-27: temporary cleanup failures are reported, never swallowed;
    // a leftover temporary must not look like a clean generate.
    let remove_temp = |path: &Path| -> Result<(), PackageInputError> {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(PackageInputError::OutputFailure),
        }
    };
    if output
        .write_all(&bytes)
        .and_then(|()| output.sync_all())
        .is_err()
    {
        drop(output);
        remove_temp(&temporary_path)?;
        return Err(PackageInputError::OutputFailure);
    }
    drop(output);
    match fs::hard_link(&temporary_path, output_path) {
        Ok(()) => {
            remove_temp(&temporary_path)?;
            // Durability of the new directory entry (unix; Windows
            // has no directory fsync equivalent here).
            #[cfg(unix)]
            {
                let parent = output_path
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                File::open(parent)
                    .and_then(|dir| dir.sync_all())
                    .map_err(|_| PackageInputError::OutputFailure)?;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            remove_temp(&temporary_path)?;
            return Err(PackageInputError::OutputExists);
        }
        Err(_) => {
            remove_temp(&temporary_path)?;
            return Err(PackageInputError::OutputFailure);
        }
    }
    Ok(())
}

fn create_temp_output(output_path: &Path) -> Result<(std::path::PathBuf, File), PackageInputError> {
    let parent = output_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    for _ in 0..64 {
        let counter = NEXT_TEMP_OUTPUT.fetch_add(1, Ordering::Relaxed);
        // C-27: unpredictable name (time/pid/counter xorshift) so the
        // 64 create_new attempts cannot be pre-planted by guessing;
        // create_new remains the safety property. Unix mode 0600.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut state = (nanos as u64)
            ^ ((nanos >> 64) as u64)
            ^ u64::from(std::process::id()).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ counter.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let token = state.wrapping_mul(0x2545_f491_4f6c_dd1d);
        let path = parent.join(format!(".nextfo-package-inputs-{token:016x}.tmp"));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(PackageInputError::OutputFailure),
        }
    }
    Err(PackageInputError::OutputFailure)
}

/// Recompute all input identities and require the stored artifact to be the
/// exact canonical output for the same spec.
pub fn verify(
    spec_path: impl AsRef<Path>,
    artifact_path: impl AsRef<Path>,
) -> Result<(), PackageInputError> {
    read_verified(spec_path, artifact_path).map(|_| ())
}

/// Return the package-input bundle only after exact read-back against the
/// supplied staged bytes succeeds.
pub fn read_verified(
    spec_path: impl AsRef<Path>,
    artifact_path: impl AsRef<Path>,
) -> Result<PackageInputBundle, PackageInputError> {
    reject_non_local_path(artifact_path.as_ref()).map_err(|_| PackageInputError::InvalidBundle)?;
    let expected = encode_bundle(&build_from_spec(spec_path)?)?;
    let actual = read_bounded(artifact_path.as_ref(), MAX_BUNDLE_BYTES)
        .map_err(|_| PackageInputError::InvalidBundle)?;
    let parsed = parse_bundle(&actual)?;
    parsed.validate_shape()?;
    if actual != expected {
        return Err(PackageInputError::InvalidBundle);
    }
    Ok(parsed)
}

fn encode_bundle(bundle: &PackageInputBundle) -> Result<Vec<u8>, PackageInputError> {
    bundle.validate_shape()?;
    let mut bytes = Vec::with_capacity(1024);
    for line in [
        format!("bundle_kind={}", bundle.bundle_kind),
        format!("schema_version={}", bundle.schema_version),
        format!(
            "old_package_member_id={}",
            bundle.old_package_member.record_id
        ),
        format!(
            "old_package_member_sha256={}",
            bundle.old_package_member.sha256
        ),
        format!(
            "old_package_member_length={}",
            bundle.old_package_member.length
        ),
        format!(
            "new_package_member_id={}",
            bundle.new_package_member.record_id
        ),
        format!(
            "new_package_member_sha256={}",
            bundle.new_package_member.sha256
        ),
        format!(
            "new_package_member_length={}",
            bundle.new_package_member.length
        ),
        format!(
            "destination_root_symbol={}",
            bundle.planned_install.destination_root_symbol
        ),
        format!(
            "new_destination_strategy={}",
            bundle.planned_install.new_destination_strategy
        ),
        format!(
            "old_installed_record_id={}",
            bundle.planned_install.old_installed_record_id
        ),
        format!(
            "new_installed_record_id={}",
            bundle.planned_install.new_installed_record_id
        ),
        format!(
            "old_installed_observation={}",
            observation_text(bundle.planned_install.old_installed_observation.as_deref())
        ),
        format!(
            "post_install_observation={}",
            observation_text(bundle.planned_install.post_install_observation.as_deref())
        ),
    ] {
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
    }
    if bytes.len() > MAX_BUNDLE_BYTES {
        return Err(PackageInputError::InvalidBundle);
    }
    Ok(bytes)
}

fn read_spec(path: &Path) -> Result<InputSpec, PackageInputError> {
    let bytes = read_bounded(path, MAX_SPEC_BYTES).map_err(|_| PackageInputError::InvalidSpec)?;
    let normalized = normalize_spec_line_endings(&bytes)?;
    let values = parse_key_value_document(&normalized, SPEC_KEYS)
        .map_err(|_| PackageInputError::InvalidSpec)?;
    Ok(InputSpec {
        schema_version: parse_u32(values[0]).map_err(|_| PackageInputError::InvalidSpec)?,
        old_package_member_id: values[1].to_owned(),
        old_installed_file_id: values[2].to_owned(),
        new_package_member_id: values[3].to_owned(),
        new_installed_file_id: values[4].to_owned(),
        destination_root_symbol: values[5].to_owned(),
        old_staged_member_path: values[6].to_owned(),
        new_staged_member_path: values[7].to_owned(),
    })
}

fn normalize_spec_line_endings(bytes: &[u8]) -> Result<Vec<u8>, PackageInputError> {
    let text = std::str::from_utf8(bytes).map_err(|_| PackageInputError::InvalidSpec)?;
    let without_crlf = text.replace("\r\n", "");
    if without_crlf.contains('\r') || (text.contains("\r\n") && without_crlf.contains('\n')) {
        return Err(PackageInputError::InvalidSpec);
    }
    Ok(text.replace("\r\n", "\n").into_bytes())
}

fn resolve_input_path(spec_parent: &Path, input_path: &str) -> std::path::PathBuf {
    let path = Path::new(input_path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        spec_parent.join(path)
    }
}

// A DOS device name is reserved even with a file extension.
fn reserved_device(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "AUX" | "NUL" | "CON" | "PRN" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) {
        return true;
    }
    stem.strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn reject_non_local_path_text(raw: &str) -> Result<(), ()> {
    // Reject UNC and device prefixes including mixed separators. A
    // leading single slash is absolute only on POSIX.
    if raw.is_empty()
        || raw.contains('\0')
        || raw.starts_with('\\')
        || raw.starts_with("//")
        || raw.starts_with("/\\")
        || (cfg!(windows) && raw.starts_with('/'))
    {
        return Err(());
    }
    let bytes = raw.as_bytes();
    let drive_prefix = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    let rest = if drive_prefix { &raw[3..] } else { raw };
    if matches!(rest.rsplit(['/', '\\']).next(), Some("" | "." | "..")) {
        return Err(());
    }
    for part in rest.split(['/', '\\']) {
        if reserved_device(part)
            || (cfg!(windows) && !matches!(part, "." | "..") && part.ends_with([' ', '.']))
        {
            return Err(());
        }
    }
    if rest.contains(':') {
        // Drive-relative (`C:member`), bare drive (`C:`), alternate
        // data stream (`member:stream`), or a colon in a later
        // component: none is a plain local staged path.
        return Err(());
    }
    Ok(())
}

/// [`reject_non_local_path_text`] for an operator-supplied `Path`.
/// Non-UTF-8 paths cannot be checked textually and are rejected: the
/// spec format is UTF-8, and silently skipping the check would reopen
/// the UNC/device hole on Windows.
fn reject_non_local_path(path: &Path) -> Result<(), ()> {
    let text = path.to_str().ok_or(())?;
    reject_non_local_path_text(text)
}

#[cfg(any(windows, test))]
fn reparse_point(attributes: u32) -> bool {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if reparse_point(metadata.file_attributes()) {
            return true;
        }
    }
    metadata.file_type().is_symlink()
}

// Inspect the spelling supplied, in order. In particular do not use
// canonicalize or collapse a directory followed by ".." before checking it.
fn check_parent_directories(path: &Path) -> std::io::Result<()> {
    use std::io::ErrorKind::InvalidInput;
    use std::path::{Component, PathBuf};
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        let cwd = std::env::current_dir()?;
        let absolute = cwd.join(path);
        reject_non_local_path(&absolute).map_err(|_| InvalidInput)?;
        absolute
    };
    let mut prefix = PathBuf::new();
    for component in absolute.parent().ok_or(InvalidInput)?.components() {
        prefix.push(component);
        if matches!(component, Component::Prefix(_)) {
            continue;
        }
        let metadata = fs::symlink_metadata(&prefix)?;
        if linked(&metadata) || !metadata.is_dir() {
            return Err(InvalidInput.into());
        }
    }
    Ok(())
}

fn open_regular_file_no_follow(path: &Path) -> Result<File, std::io::Error> {
    check_parent_directories(path)?;
    let metadata = fs::symlink_metadata(path)?;
    if linked(&metadata) || !metadata.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not a regular file",
        ));
    }
    File::open(path)
}

fn parse_bundle(bytes: &[u8]) -> Result<PackageInputBundle, PackageInputError> {
    let values = parse_key_value_document(bytes, BUNDLE_KEYS)
        .map_err(|_| PackageInputError::InvalidBundle)?;
    let old_length = parse_u64(values[4]).map_err(|_| PackageInputError::InvalidBundle)?;
    let new_length = parse_u64(values[7]).map_err(|_| PackageInputError::InvalidBundle)?;
    let old_installed_observation = parse_observation(values[12])?;
    let post_install_observation = parse_observation(values[13])?;
    Ok(PackageInputBundle {
        bundle_kind: values[0].to_owned(),
        schema_version: parse_u32(values[1]).map_err(|_| PackageInputError::InvalidBundle)?,
        old_package_member: PackageMemberInput {
            record_id: values[2].to_owned(),
            sha256: values[3].to_owned(),
            length: old_length,
        },
        new_package_member: PackageMemberInput {
            record_id: values[5].to_owned(),
            sha256: values[6].to_owned(),
            length: new_length,
        },
        planned_install: PlannedInstallInput {
            destination_root_symbol: values[8].to_owned(),
            new_destination_strategy: values[9].to_owned(),
            old_installed_record_id: values[10].to_owned(),
            new_installed_record_id: values[11].to_owned(),
            old_installed_observation,
            post_install_observation,
        },
    })
}

fn parse_key_value_document<'a>(
    bytes: &'a [u8],
    expected_keys: &[&str],
) -> Result<Vec<&'a str>, ()> {
    let text = std::str::from_utf8(bytes).map_err(|_| ())?;
    if !text.ends_with('\n') || text.contains('\r') || text.contains('\0') {
        return Err(());
    }
    let lines: Vec<_> = text.split_terminator('\n').collect();
    if lines.len() != expected_keys.len() {
        return Err(());
    }
    lines
        .iter()
        .zip(expected_keys)
        .map(|(line, expected)| {
            let (key, value) = line.split_once('=').ok_or(())?;
            if key != *expected || value.is_empty() {
                return Err(());
            }
            Ok(value)
        })
        .collect()
}

fn parse_u32(value: &str) -> Result<u32, ()> {
    value.parse().map_err(|_| ())
}

fn parse_u64(value: &str) -> Result<u64, ()> {
    value.parse().map_err(|_| ())
}

fn observation_text(value: Option<&str>) -> &str {
    value.unwrap_or("not-observed")
}

fn parse_observation(value: &str) -> Result<Option<String>, PackageInputError> {
    if value == "not-observed" {
        Ok(None)
    } else {
        Err(PackageInputError::InvalidBundle)
    }
}

fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, std::io::Error> {
    let file = open_regular_file_no_follow(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "bounded input",
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take((limit as u64) + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit || bytes.len() as u64 != metadata.len() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "bounded input",
        ));
    }
    Ok(bytes)
}

fn validate_spec(spec: &InputSpec) -> Result<(), PackageInputError> {
    if spec.schema_version != SPEC_VERSION || spec.destination_root_symbol != DESTINATION_ROOT {
        return Err(PackageInputError::InvalidSpec);
    }
    let ids = [
        &spec.old_package_member_id,
        &spec.old_installed_file_id,
        &spec.new_package_member_id,
        &spec.new_installed_file_id,
    ];
    for id in ids {
        if !valid_identifier(id) {
            return Err(PackageInputError::InvalidIdentifier);
        }
    }
    for index in 0..ids.len() {
        if ids[..index].contains(&ids[index]) {
            return Err(PackageInputError::InvalidIdentifier);
        }
    }
    Ok(())
}

fn hash_staged_file(path: &Path) -> Result<HashedInput, PackageInputError> {
    let mut file =
        open_regular_file_no_follow(path).map_err(|_| PackageInputError::InputUnavailable)?;
    let before = file
        .metadata()
        .map_err(|_| PackageInputError::InputUnavailable)?;
    if !before.is_file() {
        return Err(PackageInputError::InputUnavailable);
    }
    if before.len() == 0 {
        return Err(PackageInputError::EmptyInput);
    }
    if before.len() > MAX_STAGED_FILE_BYTES {
        return Err(PackageInputError::InputTooLarge);
    }

    // C-26: hash twice from the same handle and require identical
    // digest, length and mtime. A same-length in-place rewrite during
    // the first pass previously produced a digest of bytes that never
    // existed as one version; the second pass and the mtime check
    // detect it unless the file is restored byte- and time-identical,
    // and verify() re-hashes fail-closed regardless.
    let first = hash_open_file(&mut file)?;
    let middle = file
        .metadata()
        .map_err(|_| PackageInputError::InputUnavailable)?;
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(0))
        .map_err(|_| PackageInputError::InputUnavailable)?;
    let second = hash_open_file(&mut file)?;
    let after = file
        .metadata()
        .map_err(|_| PackageInputError::InputUnavailable)?;
    if first != second
        || before.len() != first.length
        || middle.len() != first.length
        || after.len() != first.length
        || before.modified().ok() != after.modified().ok()
    {
        return Err(PackageInputError::InputChanged);
    }
    Ok(first)
}

fn hash_open_file(file: &mut File) -> Result<HashedInput, PackageInputError> {
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; HASH_BUFFER_BYTES];
    let mut length = 0u64;
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|_| PackageInputError::InputUnavailable)?;
        if count == 0 {
            break;
        }
        length = length
            .checked_add(count as u64)
            .ok_or(PackageInputError::InputTooLarge)?;
        if length > MAX_STAGED_FILE_BYTES {
            return Err(PackageInputError::InputTooLarge);
        }
        hasher.update(&buffer[..count]);
    }
    let digest = hasher.finalize();
    let mut sha256 = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        write!(&mut sha256, "{byte:02x}").expect("writing to String cannot fail");
    }
    Ok(HashedInput { sha256, length })
}

#[derive(PartialEq, Eq)]
struct HashedInput {
    sha256: String,
    length: u64,
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn decode_digest(value: &str) -> Result<[u8; 32], PackageInputError> {
    if !valid_digest(value) {
        return Err(PackageInputError::InvalidBundle);
    }
    let mut bytes = [0u8; 32];
    let (pairs, remainder) = value.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() || pairs.len() != bytes.len() {
        return Err(PackageInputError::InvalidBundle);
    }
    for (index, pair) in pairs.iter().enumerate() {
        let high = nibble(pair[0]).ok_or(PackageInputError::InvalidBundle)?;
        let low = nibble(pair[1]).ok_or(PackageInputError::InvalidBundle)?;
        bytes[index] = (high << 4) | low;
    }
    Ok(bytes)
}

fn nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

fn find_record<'a>(
    manifest: &'a Manifest,
    id: &str,
    role: Role,
) -> Result<&'a Record, PackageInputError> {
    manifest
        .records
        .iter()
        .find(|record| record.id == id && record.role == role)
        .ok_or(PackageInputError::ManifestMismatch)
}

fn identity(record: &Record) -> Result<&ByteIdentity, PackageInputError> {
    match &record.bytes {
        ByteClaim::Observed(identity) => Ok(identity),
        ByteClaim::Unknown | ByteClaim::NotApplicable { .. } => {
            Err(PackageInputError::ManifestMismatch)
        }
    }
}

fn same_content(left: &ByteIdentity, right: &ByteIdentity) -> bool {
    left.sha256 == right.sha256 && left.length == right.length
}

fn has_install_relation(manifest: &Manifest, package: &str, installed: &str) -> bool {
    manifest.relations.iter().any(|relation| {
        relation.kind == RelationKind::Installs
            && relation.from == package
            && matches!(&relation.to, RelationTarget::Record(id) if id == installed)
    })
}

fn canonical_service_image_path(path: &str) -> bool {
    if path == "nextfo-cli.exe" {
        return true;
    }
    let Some(generation) = path
        .strip_prefix("images/")
        .and_then(|rest| rest.strip_suffix("/nextfo-cli.exe"))
    else {
        return false;
    };
    generation.len() == 64
        && generation
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DestinationClaim;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("nextfo-package-inputs-{}-{id}", std::process::id()));
            fs::create_dir(&path).expect("unique owned test directory");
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

    #[test]
    fn tree_rejects_invalid_list_bytes_before_opening_the_root() {
        let temp = TempDir::new();
        let list = temp.path("list");
        let root = temp.path("missing");
        let line = format!("{}\t1\ta\r\n{}\t1\tb\n", "a".repeat(64), "a".repeat(64));
        for bytes in [vec![0xff], line.into_bytes(), vec![b'a'; 1024 * 1024 + 1]] {
            fs::write(&list, bytes).unwrap();
            assert_eq!(
                verify_tree(&list, &root),
                Err(PackageInputError::InvalidFileList)
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn tree_rejects_links_at_the_root_ancestors_directories_files_and_list() {
        use std::os::unix::fs::symlink;
        let temp = TempDir::new();
        let root = temp.path("expanded");
        let list = temp.path("trusted");
        let nested = root.join("licenses");
        let member = nested.join("NOTICE");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&nested).unwrap();
        fs::write(&member, b"abc").unwrap();
        fs::write(
            &list,
            b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\t3\tlicenses/NOTICE",
        )
        .unwrap();
        verify_tree(&list, &root).unwrap();

        let alias = temp.path("alias");
        symlink(&root, &alias).unwrap();
        assert_eq!(
            verify_tree(&list, &alias),
            Err(PackageInputError::TreeMismatch)
        );
        assert_eq!(
            verify_tree(&list, &alias.join("../expanded")),
            Err(PackageInputError::TreeMismatch)
        );
        fs::remove_file(&alias).unwrap();
        symlink(&list, &alias).unwrap();
        assert_eq!(
            verify_tree(&alias, &root),
            Err(PackageInputError::InvalidFileList)
        );
        fs::remove_file(&alias).unwrap();

        fs::rename(&member, &alias).unwrap();
        symlink(&alias, &member).unwrap();
        assert_eq!(
            verify_tree(&list, &root),
            Err(PackageInputError::TreeMismatch)
        );
        fs::remove_file(&member).unwrap();
        fs::rename(&alias, &member).unwrap();
        fs::rename(&nested, &alias).unwrap();
        symlink(&alias, &nested).unwrap();
        assert_eq!(
            verify_tree(&list, &root),
            Err(PackageInputError::TreeMismatch)
        );
        fs::remove_file(&nested).unwrap();
        fs::remove_dir_all(&alias).unwrap();
        fs::remove_dir(&root).unwrap();
    }

    #[test]
    fn strict_spec_rejects_unknown_and_duplicate_fields() {
        let unknown = b"schema_version=1\nold_package_member_id=old-pkg\nold_installed_file_id=old-file\nnew_package_member_id=new-pkg\nnew_installed_file_id=new-file\ndestination_root_symbol=ProgramFilesNextfo\nold_staged_member_path=old\nnew_staged_member_path=new\nextra=ignored\n";
        let duplicate = b"schema_version=1\nold_package_member_id=old-pkg\nold_installed_file_id=old-file\nnew_package_member_id=new-pkg\nnew_installed_file_id=new-file\ndestination_root_symbol=ProgramFilesNextfo\nold_staged_member_path=old\nold_staged_member_path=new\n";
        assert!(parse_key_value_document(unknown, SPEC_KEYS).is_err());
        assert!(parse_key_value_document(duplicate, SPEC_KEYS).is_err());
        let repeated_record_id = InputSpec {
            schema_version: 1,
            old_package_member_id: "same".to_owned(),
            old_installed_file_id: "same".to_owned(),
            new_package_member_id: "new-package".to_owned(),
            new_installed_file_id: "new-installed".to_owned(),
            destination_root_symbol: DESTINATION_ROOT.to_owned(),
            old_staged_member_path: "old.bin".to_owned(),
            new_staged_member_path: "new.bin".to_owned(),
        };
        assert_eq!(
            validate_spec(&repeated_record_id),
            Err(PackageInputError::InvalidIdentifier)
        );
    }

    #[test]
    fn attempt_generation_is_shared_with_journal_binding() {
        let attempt = AttemptId::new([0x31; 16]).unwrap();
        let digest = [0x52; 32];
        let generation = journal::service_image_generation(attempt, digest, 1234);
        assert_eq!(generation.len(), 64);
        assert!(generation.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(
            generation,
            journal::service_image_generation(AttemptId::new([0x32; 16]).unwrap(), digest, 1234)
        );
    }

    #[test]
    fn bundle_binds_exact_manifest_records_and_caller_attempt_to_journal_scope() {
        let dir = TempDir::new();
        let old_bytes = b"old expanded member bytes";
        let new_bytes = b"new expanded member bytes";
        let old_path = dir.path("old-member.bin");
        let new_path = dir.path("new-member.bin");
        fs::write(&old_path, old_bytes).unwrap();
        fs::write(&new_path, new_bytes).unwrap();
        let spec_path = dir.path("spec.txt");
        fs::write(
            &spec_path,
            format!(
                "schema_version=1\nold_package_member_id=old-package\nold_installed_file_id=old-installed\nnew_package_member_id=new-package\nnew_installed_file_id=new-installed\ndestination_root_symbol=ProgramFilesNextfo\nold_staged_member_path={}\nnew_staged_member_path={}\n",
                old_path.display(),
                new_path.display()
            ),
        )
        .unwrap();
        let bundle = build_from_spec(&spec_path).unwrap();
        let attempt = AttemptId::new([0x31; 16]).unwrap();
        let manifest = journal_manifest(&bundle, attempt);

        assert_eq!(validate(&manifest).verdict, Verdict::ContractConsistent);
        let scope = bundle.bind_journal_scope(&manifest, attempt).unwrap();
        let journal_path = dir.path("transaction.journal");
        let mut journal = journal::Journal::create(&journal_path, &manifest, scope).unwrap();
        let receipt =
            journal::Journal::record_intent(&mut journal, journal::Operation::StageImage).unwrap();
        journal
            .record_result(receipt, journal::OperationResult::Confirmed)
            .unwrap();
        drop(journal);
        assert_eq!(
            journal::Journal::inspect(&journal_path)
                .unwrap()
                .record_count,
            2
        );

        let wrong_attempt = AttemptId::new([0x32; 16]).unwrap();
        assert!(matches!(
            bundle.bind_journal_scope(&manifest, wrong_attempt),
            Err(PackageInputError::ManifestMismatch)
        ));
    }

    #[test]
    fn non_local_path_text_is_rejected() {
        // C-25: UNC, device, drive-relative and ADS forms never reach
        // an open, on any platform.
        for bad in [
            r"\\server\share\member.bin",
            "//server/share/member.bin",
            r"\\?\C:\staged\member.bin",
            r"\\.\pipe\member",
            r"C:member.bin",
            "C:",
            "member.bin:stream",
            r"staged\member.bin:stream",
            "",
        ] {
            assert!(reject_non_local_path_text(bad).is_err(), "{bad}");
        }
        for good in [
            "member.bin",
            "staged/member.bin",
            "../staged/member.bin",
            #[cfg(unix)]
            "/tmp/staged/member.bin",
            r"C:\staged\member.bin",
            "C:/staged/member.bin",
        ] {
            assert!(reject_non_local_path_text(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn mixed_roots_and_device_names_are_rejected_without_io() {
        for bad in [
            r"/\host\share",
            r"\/host/share",
            r"\rooted",
            "NUL",
            "nul.bin",
            "stage/Con.txt",
            "AUX .txt",
            r"C:\PrN\file",
            "CONIN$",
            "conout$.txt",
            "com1",
            "LpT9.dat",
            "stage/COM¹",
            "lpt².bin",
            "com³.x.y",
            #[cfg(windows)]
            "/root-relative",
            #[cfg(windows)]
            "stage/dir./leaf",
            #[cfg(windows)]
            "stage/trailing ",
        ] {
            assert!(reject_non_local_path_text(bad).is_err(), "{bad}");
        }
        for good in [
            "stage/console.bin",
            "./com10",
            "../lpt42",
            "staged/nulldata",
        ] {
            assert!(reject_non_local_path_text(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn legitimate_parent_steps_work_and_existing_output_is_untouched() {
        let dir = TempDir::new();
        fs::create_dir(dir.path("child")).unwrap();
        fs::write(dir.path("old"), b"old bytes").unwrap();
        fs::write(dir.path("new"), b"new bytes").unwrap();
        let spec = write_spec(&dir, "child/../old", "new");
        let output = dir.path("child/../bundle");
        generate(&spec, &output).unwrap();
        verify(&spec, &output).unwrap();
        let before = fs::read(&output).unwrap();
        assert_eq!(
            generate(&spec, &output),
            Err(PackageInputError::OutputExists)
        );
        assert_eq!(fs::read(&output).unwrap(), before);
        fs::remove_dir(dir.path("child")).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rejects_links_in_every_parent_chain_even_before_dot_dot() {
        let dir = TempDir::new();
        fs::write(dir.path("old"), b"old bytes").unwrap();
        fs::write(dir.path("new"), b"new bytes").unwrap();
        let spec = write_spec(&dir, "old", "new");
        let output = dir.path("bundle");
        generate(&spec, &output).unwrap();
        let link = dir.path("alias");
        std::os::unix::fs::symlink(&dir.0, &link).unwrap();
        assert_eq!(
            build_from_spec(link.join("spec.txt")),
            Err(PackageInputError::InvalidSpec)
        );
        assert_eq!(
            verify(&spec, link.join("bundle")),
            Err(PackageInputError::InvalidBundle)
        );
        assert_eq!(
            generate(&spec, link.join("unexpected")),
            Err(PackageInputError::OutputFailure)
        );
        assert!(!dir.path("unexpected").exists());
        let linked_output = dir.path("output-link");
        std::os::unix::fs::symlink(&output, &linked_output).unwrap();
        assert_eq!(
            verify(&spec, &linked_output),
            Err(PackageInputError::InvalidBundle)
        );
        assert_eq!(
            generate(&spec, &linked_output),
            Err(PackageInputError::OutputExists)
        );
        verify(&spec, &output).unwrap();
        let member = write_spec(&dir, "alias/old", "new");
        assert_eq!(
            build_from_spec(member),
            Err(PackageInputError::InputUnavailable)
        );
        let member = write_spec(&dir, "old", "alias/new");
        assert_eq!(
            build_from_spec(member),
            Err(PackageInputError::InputUnavailable)
        );
        fs::create_dir(dir.path("child")).unwrap();
        let child = dir.path("child-link");
        std::os::unix::fs::symlink(dir.path("child"), &child).unwrap();
        let member = write_spec(&dir, "child-link/../old", "new");
        assert_eq!(
            build_from_spec(member),
            Err(PackageInputError::InputUnavailable)
        );
        fs::remove_file(child).unwrap();
        fs::remove_dir(dir.path("child")).unwrap();
        fs::remove_file(link).unwrap();
    }

    #[test]
    fn reparse_attribute_is_rejected_for_files_and_directories() {
        for kind in [0x10, 0x80] {
            assert!(!reparse_point(kind));
            assert!(reparse_point(kind | 0x400));
        }
    }

    fn write_spec(dir: &TempDir, old_staged: &str, new_staged: &str) -> PathBuf {
        let spec_path = dir.path("spec.txt");
        fs::write(
            &spec_path,
            format!(
                "schema_version=1\nold_package_member_id=old-package\nold_installed_file_id=old-installed\nnew_package_member_id=new-package\nnew_installed_file_id=new-installed\ndestination_root_symbol=ProgramFilesNextfo\nold_staged_member_path={old_staged}\nnew_staged_member_path={new_staged}\n"
            ),
        )
        .unwrap();
        spec_path
    }

    #[test]
    fn spec_with_unc_staged_path_is_rejected_before_open() {
        let dir = TempDir::new();
        let new_path = dir.path("new-member.bin");
        fs::write(&new_path, b"new expanded member bytes").unwrap();
        let spec_path = write_spec(
            &dir,
            r"\\server\share\old-member.bin",
            &new_path.display().to_string(),
        );
        assert_eq!(
            build_from_spec(&spec_path),
            Err(PackageInputError::InvalidSpec)
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_staged_member_and_spec_are_rejected() {
        let dir = TempDir::new();
        let real_old = dir.path("real-old.bin");
        let new_path = dir.path("new-member.bin");
        fs::write(&real_old, b"old expanded member bytes").unwrap();
        fs::write(&new_path, b"new expanded member bytes").unwrap();
        let link_old = dir.path("old-member.bin");
        std::os::unix::fs::symlink(&real_old, &link_old).unwrap();
        let spec_path = write_spec(
            &dir,
            &link_old.display().to_string(),
            &new_path.display().to_string(),
        );
        assert_eq!(
            build_from_spec(&spec_path),
            Err(PackageInputError::InputUnavailable)
        );
        // A symlinked spec file is rejected the same way.
        let good_spec = write_spec(
            &dir,
            &real_old.display().to_string(),
            &new_path.display().to_string(),
        );
        let link_spec = dir.path("spec-link.txt");
        std::os::unix::fs::symlink(&good_spec, &link_spec).unwrap();
        assert_eq!(
            build_from_spec(&link_spec),
            Err(PackageInputError::InvalidSpec)
        );
        let _ = fs::remove_file(&link_old);
        let _ = fs::remove_file(&link_spec);
    }

    #[cfg(unix)]
    #[test]
    fn fifo_staged_member_is_rejected_without_blocking() {
        let dir = TempDir::new();
        let fifo = dir.path("old-member.bin");
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("mkfifo available on unix test hosts");
        assert!(status.success());
        let new_path = dir.path("new-member.bin");
        fs::write(&new_path, b"new expanded member bytes").unwrap();
        let spec_path = write_spec(
            &dir,
            &fifo.display().to_string(),
            &new_path.display().to_string(),
        );
        assert_eq!(
            build_from_spec(&spec_path),
            Err(PackageInputError::InputUnavailable)
        );
        let _ = fs::remove_file(&fifo);
    }

    fn journal_manifest(bundle: &PackageInputBundle, attempt: AttemptId) -> Manifest {
        let mut manifest = crate::tests::valid_fixture();
        let old_digest = bundle.old_package_member.sha256.clone();
        let old_length = bundle.old_package_member.length;
        let new_digest = bundle.new_package_member.sha256.clone();
        let new_length = bundle.new_package_member.length;

        for record in &mut manifest.records {
            if record.id == "package" {
                record.id = bundle.old_package_member.record_id.clone();
                set_identity(record, "old-member", &old_digest, old_length);
            } else if record.id == "installed" {
                record.id = bundle.planned_install.old_installed_record_id.clone();
                set_identity(record, "old-member", &old_digest, old_length);
                record.destination = Some(DestinationClaim {
                    root: RootClaim::ApprovedSymbol(DESTINATION_ROOT.to_owned()),
                    path: "nextfo-cli.exe".to_owned(),
                    evidence_ref: "evidence-5".to_owned(),
                });
            }
        }
        for relation in &mut manifest.relations {
            if relation.from == "package" {
                relation.from = bundle.old_package_member.record_id.clone();
            }
            if let RelationTarget::Record(id) = &mut relation.to {
                if id == "package" {
                    *id = bundle.old_package_member.record_id.clone();
                } else if id == "installed" {
                    *id = bundle.planned_install.old_installed_record_id.clone();
                }
            }
        }
        for obligation in &mut manifest.obligations {
            if obligation.subject == "package" {
                obligation.subject = bundle.old_package_member.record_id.clone();
            } else if obligation.subject == "installed" {
                obligation.subject = bundle.planned_install.old_installed_record_id.clone();
            }
        }

        let new_sha_bytes = decode_digest(&new_digest).unwrap();
        let generation = journal::service_image_generation(attempt, new_sha_bytes, new_length);
        let new_evidence_id = "input-evidence-new";
        let new_identity = ByteIdentity {
            object_id: "new-member".to_owned(),
            sha256: new_digest,
            length: new_length,
        };
        manifest.records.push(Record {
            id: new_evidence_id.to_owned(),
            role: Role::Evidence,
            bytes: ByteClaim::Observed(new_identity.clone()),
            destination: None,
            byte_evidence_ref: None,
        });
        manifest.records.push(Record {
            id: bundle.new_package_member.record_id.clone(),
            role: Role::PackageMember,
            bytes: ByteClaim::Observed(new_identity.clone()),
            destination: None,
            byte_evidence_ref: Some(new_evidence_id.to_owned()),
        });
        manifest.records.push(Record {
            id: bundle.planned_install.new_installed_record_id.clone(),
            role: Role::InstalledFile,
            bytes: ByteClaim::Observed(new_identity),
            destination: Some(DestinationClaim {
                root: RootClaim::ApprovedSymbol(DESTINATION_ROOT.to_owned()),
                path: format!("images/{generation}/nextfo-cli.exe"),
                evidence_ref: new_evidence_id.to_owned(),
            }),
            byte_evidence_ref: Some(new_evidence_id.to_owned()),
        });
        manifest.relations.extend([
            crate::Relation {
                kind: RelationKind::Packages,
                from: "generated".to_owned(),
                to: RelationTarget::Record(bundle.new_package_member.record_id.clone()),
                evidence_ref: Some(new_evidence_id.to_owned()),
                coverage_scope: None,
            },
            crate::Relation {
                kind: RelationKind::Installs,
                from: bundle.new_package_member.record_id.clone(),
                to: RelationTarget::Record(bundle.planned_install.new_installed_record_id.clone()),
                evidence_ref: Some(new_evidence_id.to_owned()),
                coverage_scope: None,
            },
            crate::Relation {
                kind: RelationKind::Covers,
                from: "material-delivered".to_owned(),
                to: RelationTarget::Record(bundle.planned_install.new_installed_record_id.clone()),
                evidence_ref: Some(new_evidence_id.to_owned()),
                coverage_scope: Some(crate::CoverageScope::SpecificComponent),
            },
        ]);
        manifest.obligations.extend([
            crate::Obligation {
                subject: bundle.new_package_member.record_id.clone(),
                kind: crate::ObligationKind::PackageObservation,
                applicability: crate::Applicability::Required,
            },
            crate::Obligation {
                subject: bundle.planned_install.new_installed_record_id.clone(),
                kind: crate::ObligationKind::MaterialCoverage,
                applicability: crate::Applicability::Required,
            },
        ]);
        manifest
    }

    fn set_identity(record: &mut Record, object_id: &str, sha256: &str, length: u64) {
        if let ByteClaim::Observed(identity) = &mut record.bytes {
            identity.object_id = object_id.to_owned();
            identity.sha256 = sha256.to_owned();
            identity.length = length;
        }
    }
}
