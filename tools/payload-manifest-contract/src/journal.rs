//! Optional bounded append-only file journal for payload transaction claims.
//!
//! This module performs real file I/O when `fs-journal` is enabled. It records
//! caller-supplied structured claims and verifies the bytes it writes; it does
//! not establish owner truth or authorize an installer/service operation.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use crate::{
    validate, Applicability, ByteClaim, CoverageScope, Manifest, ObligationKind, RelationKind,
    RelationTarget, Role, RootClaim, Verdict,
};

const MAGIC_V1: &[u8; 8] = b"NFXJNL01";
const MAGIC_V2: &[u8; 8] = b"NFXJNL02";
const FORMAT_VERSION_V1: u16 = 1;
const FORMAT_VERSION_V2: u16 = 2;
const MAX_FILE_BYTES: usize = 1024 * 1024;
const RECORD_BYTES: usize = 137;
const RECORD_PREFIX_BYTES: usize = RECORD_BYTES - 32;
const ZERO_DIGEST: [u8; 32] = [0; 32];
const RECORD_DOMAIN_V1: &[u8] = b"nextfo-payload-journal-record-v1\0";
const RECORD_DOMAIN_V2: &[u8] = b"nextfo-payload-journal-record-v2\0";
const MANIFEST_DOMAIN: &[u8] = b"nextfo-payload-journal-manifest-v1\0";
const SCOPE_DOMAIN: &[u8] = b"nextfo-payload-journal-scope-v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JournalFormat {
    V1,
    V2,
}

impl JournalFormat {
    fn magic(self) -> &'static [u8; 8] {
        match self {
            Self::V1 => MAGIC_V1,
            Self::V2 => MAGIC_V2,
        }
    }

    fn version(self) -> u16 {
        match self {
            Self::V1 => FORMAT_VERSION_V1,
            Self::V2 => FORMAT_VERSION_V2,
        }
    }

    fn record_domain(self) -> &'static [u8] {
        match self {
            Self::V1 => RECORD_DOMAIN_V1,
            Self::V2 => RECORD_DOMAIN_V2,
        }
    }
}

/// Fixed error categories only; no path, manifest field, or OS error text is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalError {
    InvalidManifest,
    InvalidScope,
    InvalidAttempt,
    ExistingFile,
    Busy,
    MissingJournal,
    EmptyJournal,
    IoFailure,
    Oversized,
    Corrupt,
    Unsupported,
    PendingIntent,
    UnknownOutcome,
    Cancelled,
    WrongReceipt,
    InvalidTransition,
    SequenceExhausted,
}

/// Per-attempt identifier supplied by the caller. It is opaque in diagnostics
/// and provides no authentication or global uniqueness guarantee.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AttemptId([u8; 16]);

impl AttemptId {
    pub fn new(bytes: [u8; 16]) -> Result<Self, JournalError> {
        if bytes == [0; 16] {
            return Err(JournalError::InvalidAttempt);
        }
        Ok(Self(bytes))
    }
}

/// Manifest record identifiers selecting the old/new package and installed
/// file claims. The journal retains only their manifest binding digest.
pub struct JournalScope<'a> {
    pub old_package: &'a str,
    pub new_package: &'a str,
    pub old_installed: &'a str,
    pub new_installed: &'a str,
    pub attempt: AttemptId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Operation {
    StopOldOwner = 1,
    SwitchImage = 2,
    CommitImage = 3,
    RestoreOldImagePreservingData = 4,
    StageImage = 5,
    AcquireStartBarrier = 6,
    RestoreStartMode = 7,
    RequestServiceStart = 8,
    CheckServiceHealth = 9,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum OperationResult {
    Confirmed = 1,
    Failed = 2,
    Unknown = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryStatus {
    RecordedConfirmations,
    PendingIntent,
    Held,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteStage {
    BeforeAppend,
    AfterAppend,
    BeforeSync,
    AfterSync,
}

/// Redacted summary of parsed journal bytes. It does not restore a live writer
/// or receipt and is not authorization to perform the represented operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalSnapshot {
    pub record_count: u64,
    pub manifest_binding: [u8; 32],
    pub recovery: RecoveryStatus,
}

struct InstanceToken;

/// A receipt is process-local evidence for exactly one persisted intent.
/// Fields are private; receipts cannot be reconstructed from journal bytes.
#[derive(Clone)]
pub struct IntentReceipt {
    instance: Arc<InstanceToken>,
    attempt: AttemptId,
    sequence: u64,
    digest: [u8; 32],
    operation: Operation,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Pending {
    sequence: u64,
    digest: [u8; 32],
    operation: Operation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Intent(Operation),
    Result(Operation, OperationResult),
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum FaultPoint {
    AfterWrite,
    AfterSync,
    BeforeReadBack,
    ChangeReadBack,
}

/// A live single-writer handle holding a cooperative per-file lock.
/// Reopening is inspection-only; it never creates a new writer or resumes a
/// prior attempt.
pub struct Journal {
    file: File,
    attempt: AttemptId,
    manifest_binding: [u8; 32],
    instance: Arc<InstanceToken>,
    next_sequence: u64,
    previous_digest: [u8; 32],
    pending: Option<Pending>,
    held: bool,
    first_failure: Option<JournalError>,
    protected_mode: bool,
    #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
    image_stage_confirmed: bool,
    #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
    only_image_stage_history: bool,
    #[cfg(test)]
    fault: Option<FaultPoint>,
}

/// A fixed service-image binding derived from the live journal scope. It is
/// not signature or source authorization.
#[cfg(all(feature = "protected-image-staging", any(windows, test)))]
pub(crate) struct ServiceImageBinding {
    pub sha256: [u8; 32],
    pub length: u64,
    pub generation: String,
}

/// A fixed old service image binding derived from the live journal scope.
/// It identifies the expanded package member and installed bytes, but does
/// not establish that SCM currently points to that file or that a process
/// mapped those bytes.
#[cfg(all(feature = "protected-image-staging", any(windows, test)))]
pub(crate) struct OldServiceImageBinding {
    pub sha256: [u8; 32],
    pub length: u64,
    pub destination_path: String,
}

impl Journal {
    /// Create a new journal file and retain its locked read/write handle.
    /// Existing files are never truncated.
    pub fn create(
        path: impl AsRef<Path>,
        manifest: &Manifest,
        scope: JournalScope<'_>,
    ) -> Result<Self, JournalError> {
        if manifest.records.is_empty() || validate(manifest).verdict != Verdict::ContractConsistent
        {
            return Err(JournalError::InvalidManifest);
        }
        let manifest_binding = validate_scope(manifest, &scope)?;
        let file = match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path.as_ref())
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(JournalError::ExistingFile);
            }
            Err(_) => return Err(JournalError::IoFailure),
        };
        Self::from_empty_file(file, scope.attempt, manifest_binding, false)
    }

    /// Initialize writer state from a create-only file already opened by the
    /// protected-storage owner. This is crate-private and does not authorize
    /// the handle; the caller must hold the private fresh-leaf receipt and
    /// validated lease.
    #[cfg(all(windows, feature = "protected-transaction-storage"))]
    pub(crate) fn from_created_file(
        file: File,
        manifest: &Manifest,
        scope: JournalScope<'_>,
    ) -> Result<Self, JournalError> {
        if manifest.records.is_empty() || validate(manifest).verdict != Verdict::ContractConsistent
        {
            return Err(JournalError::InvalidManifest);
        }
        let manifest_binding = validate_scope(manifest, &scope)?;
        Self::from_empty_file(file, scope.attempt, manifest_binding, true)
    }

    #[cfg(all(windows, feature = "protected-transaction-storage"))]
    pub(crate) fn validate_protected_scope(
        manifest: &Manifest,
        scope: &JournalScope<'_>,
    ) -> Result<(), JournalError> {
        if manifest.records.is_empty() || validate(manifest).verdict != Verdict::ContractConsistent
        {
            return Err(JournalError::InvalidManifest);
        }
        validate_scope(manifest, scope).map(|_| ())
    }

    #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
    pub(crate) fn service_image_binding(
        &self,
        manifest: &Manifest,
        scope: &JournalScope<'_>,
    ) -> Result<ServiceImageBinding, JournalError> {
        if manifest.records.is_empty()
            || validate(manifest).verdict != Verdict::ContractConsistent
            || scope.attempt != self.attempt
            || validate_scope(manifest, scope)? != self.manifest_binding
        {
            return Err(JournalError::InvalidScope);
        }

        let package = observed_record(manifest, scope.new_package, Role::PackageMember)?;
        let installed = observed_record(manifest, scope.new_installed, Role::InstalledFile)?;
        let (package_sha, package_len) = observed_identity(package)?;
        let (installed_sha, installed_len) = observed_identity(installed)?;
        if package_sha != installed_sha || package_len != installed_len {
            return Err(JournalError::InvalidScope);
        }
        let mut hasher = Sha256::new();
        hasher.update(b"nextfo-service-image-generation-v1\0");
        hasher.update(self.attempt.0);
        hasher.update(installed_sha);
        hasher.update(installed_len.to_le_bytes());
        let generation_digest: [u8; 32] = hasher.finalize().into();
        let mut generation = String::with_capacity(64);
        for byte in generation_digest {
            use std::fmt::Write as _;
            write!(&mut generation, "{byte:02x}").expect("writing to String cannot fail");
        }
        let destination_path = format!("images/{generation}/nextfo-cli.exe");
        let destination = installed
            .destination
            .as_ref()
            .ok_or(JournalError::InvalidScope)?;
        if destination.root != RootClaim::ApprovedSymbol("ProgramFilesNextfo".to_owned())
            || destination.path != destination_path
        {
            return Err(JournalError::InvalidScope);
        }

        Ok(ServiceImageBinding {
            sha256: installed_sha,
            length: installed_len,
            generation,
        })
    }

    #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
    pub(crate) fn old_service_image_binding(
        &self,
        manifest: &Manifest,
        scope: &JournalScope<'_>,
    ) -> Result<OldServiceImageBinding, JournalError> {
        if manifest.records.is_empty()
            || validate(manifest).verdict != Verdict::ContractConsistent
            || scope.attempt != self.attempt
            || validate_scope(manifest, scope)? != self.manifest_binding
        {
            return Err(JournalError::InvalidScope);
        }

        // The selected old package member is the already-expanded service
        // executable for this copy-as-is binding. The general journal model
        // remains broader; this dedicated operation requires matching bytes.
        let package = observed_record(manifest, scope.old_package, Role::PackageMember)?;
        let installed = observed_record(manifest, scope.old_installed, Role::InstalledFile)?;
        let (package_sha, package_len) = observed_identity(package)?;
        let (installed_sha, installed_len) = observed_identity(installed)?;
        if package_sha != installed_sha || package_len != installed_len {
            return Err(JournalError::InvalidScope);
        }

        let destination = installed
            .destination
            .as_ref()
            .ok_or(JournalError::InvalidScope)?;
        if destination.root != RootClaim::ApprovedSymbol("ProgramFilesNextfo".to_owned())
            || !is_canonical_service_image_path(&destination.path)
        {
            return Err(JournalError::InvalidScope);
        }

        Ok(OldServiceImageBinding {
            sha256: installed_sha,
            length: installed_len,
            destination_path: destination.path.clone(),
        })
    }

    fn from_empty_file(
        file: File,
        attempt: AttemptId,
        manifest_binding: [u8; 32],
        protected_mode: bool,
    ) -> Result<Self, JournalError> {
        if file.metadata().map_err(|_| JournalError::IoFailure)?.len() != 0 {
            return Err(JournalError::ExistingFile);
        }
        acquire_lease(&file)?;
        Ok(Self {
            file,
            attempt,
            manifest_binding,
            instance: Arc::new(InstanceToken),
            next_sequence: 1,
            previous_digest: ZERO_DIGEST,
            pending: None,
            held: false,
            first_failure: None,
            protected_mode,
            #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
            image_stage_confirmed: false,
            #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
            only_image_stage_history: true,
            #[cfg(test)]
            fault: None,
        })
    }

    /// Persist an intent before returning its process-local receipt. The caller
    /// remains responsible for deciding whether any external action is valid.
    pub fn record_intent(&mut self, operation: Operation) -> Result<IntentReceipt, JournalError> {
        self.record_intent_checked(operation, |_| Ok(()))
    }

    pub(crate) fn record_intent_checked(
        &mut self,
        operation: Operation,
        mut checkpoint: impl FnMut(WriteStage) -> Result<(), JournalError>,
    ) -> Result<IntentReceipt, JournalError> {
        self.ensure_usable()?;
        if self.pending.is_some() || self.held {
            return Err(self.fail(JournalError::InvalidTransition));
        }
        #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
        if operation != Operation::StageImage {
            self.only_image_stage_history = false;
        }
        let sequence = self.next_sequence;
        let frame = encode_record(
            sequence,
            self.attempt,
            self.manifest_binding,
            Event::Intent(operation),
            self.previous_digest,
        )?;
        let pending = Pending {
            sequence,
            digest: frame_digest(&frame),
            operation,
        };
        self.persist(frame, Some(pending), false, &mut checkpoint)?;
        Ok(IntentReceipt {
            instance: Arc::clone(&self.instance),
            attempt: self.attempt,
            sequence,
            digest: pending.digest,
            operation,
        })
    }

    /// Persist the caller's observation for an intent. Failed or unknown
    /// outcomes are recorded, then sticky-held; they never authorize retries.
    pub fn record_result(
        &mut self,
        receipt: IntentReceipt,
        result: OperationResult,
    ) -> Result<(), JournalError> {
        self.record_result_checked(receipt, result, |_| Ok(()))
    }

    pub(crate) fn record_result_checked(
        &mut self,
        receipt: IntentReceipt,
        result: OperationResult,
        mut checkpoint: impl FnMut(WriteStage) -> Result<(), JournalError>,
    ) -> Result<(), JournalError> {
        self.ensure_usable()?;
        let Some(pending) = self.pending else {
            return Err(self.fail(JournalError::WrongReceipt));
        };
        if !Arc::ptr_eq(&self.instance, &receipt.instance)
            || receipt.attempt != self.attempt
            || receipt.sequence != pending.sequence
            || receipt.digest != pending.digest
            || receipt.operation != pending.operation
        {
            return Err(self.fail(JournalError::WrongReceipt));
        }

        let sequence = self.next_sequence;
        let frame = encode_record(
            sequence,
            self.attempt,
            self.manifest_binding,
            Event::Result(pending.operation, result),
            self.previous_digest,
        )?;
        self.persist(
            frame,
            None,
            result != OperationResult::Confirmed,
            &mut checkpoint,
        )?;
        #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
        if result == OperationResult::Confirmed && pending.operation == Operation::StageImage {
            self.image_stage_confirmed = true;
        }
        if result != OperationResult::Confirmed {
            return Err(self.fail(JournalError::UnknownOutcome));
        }
        Ok(())
    }

    /// Whether a live writer contains only confirmed StageImage operations
    /// and is idle, which is the minimum history accepted by the one-shot
    /// image disable/stop capability.
    #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
    pub(crate) fn eligible_for_image_transition(&self) -> bool {
        self.image_stage_confirmed
            && self.only_image_stage_history
            && self.pending.is_none()
            && !self.held
            && self.first_failure.is_none()
    }

    /// Parse an existing journal without resuming it or restoring any receipt.
    /// Returns `Busy` without parsing when a live writer holds the file lock.
    pub fn inspect(path: impl AsRef<Path>) -> Result<JournalSnapshot, JournalError> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path.as_ref())
            .map_err(map_inspect_open_error)?;
        acquire_lease(&file)?;
        snapshot_from_file(&mut file)
    }

    /// Inspect an already-open file while the protected-storage owner holds
    /// the separate root lease. It cannot create a writer or restore receipts.
    #[cfg(all(windows, feature = "protected-transaction-storage"))]
    pub(crate) fn inspect_readonly_file(mut file: File) -> Result<JournalSnapshot, JournalError> {
        snapshot_from_file(&mut file)
    }

    fn ensure_usable(&mut self) -> Result<(), JournalError> {
        match self.first_failure {
            Some(error) => Err(error),
            None if self.held => Err(self.fail(JournalError::UnknownOutcome)),
            None => Ok(()),
        }
    }

    fn fail(&mut self, error: JournalError) -> JournalError {
        *self.first_failure.get_or_insert(error)
    }

    fn persist(
        &mut self,
        frame: Vec<u8>,
        expected_pending: Option<Pending>,
        expected_held: bool,
        checkpoint: &mut impl FnMut(WriteStage) -> Result<(), JournalError>,
    ) -> Result<(), JournalError> {
        let next_sequence = match self.next_sequence.checked_add(1) {
            Some(sequence) => sequence,
            None => return Err(self.fail(JournalError::SequenceExhausted)),
        };
        if let Err(error) = self.persist_inner(&frame, expected_pending, expected_held, checkpoint)
        {
            return Err(self.fail(error));
        }
        self.next_sequence = next_sequence;
        self.previous_digest = frame_digest(&frame);
        self.pending = expected_pending;
        self.held = expected_held;
        Ok(())
    }

    fn persist_inner(
        &mut self,
        frame: &[u8],
        expected_pending: Option<Pending>,
        expected_held: bool,
        checkpoint: &mut impl FnMut(WriteStage) -> Result<(), JournalError>,
    ) -> Result<(), JournalError> {
        let before = read_bounded(&mut self.file)?;
        let parsed_before = parse_log_allow_empty(&before)?;
        let proposed_len = before
            .len()
            .checked_add(frame.len())
            .ok_or(JournalError::Oversized)?;
        if proposed_len > MAX_FILE_BYTES {
            return Err(JournalError::Oversized);
        }
        if parsed_before.record_count != self.next_sequence - 1
            || parsed_before.last_digest != self.previous_digest
            || parsed_before.pending != self.pending
            || parsed_before.blocked != self.held
            || parsed_before
                .manifest_binding
                .is_some_and(|value| value != self.manifest_binding)
            || parsed_before
                .attempt
                .is_some_and(|value| value != self.attempt)
        {
            return Err(JournalError::Corrupt);
        }

        self.file
            .seek(SeekFrom::End(0))
            .map_err(|_| JournalError::IoFailure)?;
        checkpoint(WriteStage::BeforeAppend)?;
        if self.file.write_all(frame).is_err() {
            return Err(self.uncertain_error(JournalError::IoFailure));
        }
        checkpoint(WriteStage::AfterAppend).map_err(|error| self.uncertain_error(error))?;
        #[cfg(test)]
        self.inject(FaultPoint::AfterWrite)
            .map_err(|error| self.uncertain_error(error))?;
        checkpoint(WriteStage::BeforeSync).map_err(|error| self.uncertain_error(error))?;
        if self.file.sync_all().is_err() {
            return Err(self.uncertain_error(JournalError::IoFailure));
        }
        checkpoint(WriteStage::AfterSync).map_err(|error| self.uncertain_error(error))?;
        #[cfg(test)]
        self.inject(FaultPoint::AfterSync)
            .map_err(|error| self.uncertain_error(error))?;
        #[cfg(test)]
        self.inject(FaultPoint::BeforeReadBack)
            .map_err(|error| self.uncertain_error(error))?;
        #[cfg(test)]
        self.change_readback()
            .map_err(|error| self.uncertain_error(error))?;

        let after = read_bounded(&mut self.file).map_err(|error| self.uncertain_error(error))?;
        let parsed_after = parse_log(&after).map_err(|error| self.uncertain_error(error))?;
        let expected_digest = frame_digest(frame);
        if parsed_after.record_count != self.next_sequence
            || parsed_after.last_digest != expected_digest
            || parsed_after.pending != expected_pending
            || parsed_after.blocked != expected_held
            || parsed_after.manifest_binding != Some(self.manifest_binding)
            || parsed_after.attempt != Some(self.attempt)
        {
            return Err(self.uncertain_error(JournalError::Corrupt));
        }
        Ok(())
    }

    fn uncertain_error(&self, original: JournalError) -> JournalError {
        if self.protected_mode {
            JournalError::UnknownOutcome
        } else {
            original
        }
    }

    #[cfg(test)]
    fn inject(&mut self, point: FaultPoint) -> Result<(), JournalError> {
        if self.fault == Some(point) {
            self.fault = None;
            return Err(JournalError::IoFailure);
        }
        Ok(())
    }

    #[cfg(test)]
    fn change_readback(&mut self) -> Result<(), JournalError> {
        if self.fault != Some(FaultPoint::ChangeReadBack) {
            return Ok(());
        }
        self.fault = None;
        let mut bytes = read_bounded(&mut self.file)?;
        if bytes.len() < RECORD_BYTES {
            return Err(JournalError::Corrupt);
        }
        let start = bytes.len() - RECORD_BYTES;
        let operation_index = start + 71;
        bytes[operation_index] = if bytes[operation_index] == Operation::StopOldOwner as u8 {
            Operation::SwitchImage as u8
        } else {
            Operation::StopOldOwner as u8
        };
        let digest = hash_record_prefix_for(
            JournalFormat::V2,
            &bytes[start..start + RECORD_PREFIX_BYTES],
        );
        bytes[start + RECORD_PREFIX_BYTES..].copy_from_slice(&digest);
        self.file.set_len(0).map_err(|_| JournalError::IoFailure)?;
        self.file
            .seek(SeekFrom::Start(0))
            .map_err(|_| JournalError::IoFailure)?;
        self.file
            .write_all(&bytes)
            .map_err(|_| JournalError::IoFailure)?;
        self.file.sync_all().map_err(|_| JournalError::IoFailure)
    }
}

fn snapshot_from_file(file: &mut File) -> Result<JournalSnapshot, JournalError> {
    let bytes = read_bounded(file)?;
    if bytes.is_empty() {
        return Err(JournalError::EmptyJournal);
    }
    let parsed = parse_log(&bytes)?;
    let recovery = if parsed.blocked {
        RecoveryStatus::Held
    } else if parsed.pending.is_some() {
        RecoveryStatus::PendingIntent
    } else {
        RecoveryStatus::RecordedConfirmations
    };
    Ok(JournalSnapshot {
        record_count: parsed.record_count,
        manifest_binding: parsed.manifest_binding.ok_or(JournalError::EmptyJournal)?,
        recovery,
    })
}

#[derive(Clone, Copy)]
struct ParsedLog {
    format: Option<JournalFormat>,
    record_count: u64,
    last_digest: [u8; 32],
    manifest_binding: Option<[u8; 32]>,
    attempt: Option<AttemptId>,
    pending: Option<Pending>,
    blocked: bool,
}

fn parse_log(bytes: &[u8]) -> Result<ParsedLog, JournalError> {
    if bytes.is_empty() {
        return Err(JournalError::EmptyJournal);
    }
    parse_log_allow_empty(bytes)
}

fn parse_log_allow_empty(bytes: &[u8]) -> Result<ParsedLog, JournalError> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(JournalError::Oversized);
    }
    let (chunks, remainder) = bytes.as_chunks::<RECORD_BYTES>();
    if !remainder.is_empty() {
        return Err(JournalError::Corrupt);
    }
    let mut parsed = ParsedLog {
        format: None,
        record_count: 0,
        last_digest: ZERO_DIGEST,
        manifest_binding: None,
        attempt: None,
        pending: None,
        blocked: false,
    };
    for chunk in chunks {
        let record = decode_record(chunk)?;
        if parsed.format.is_some_and(|format| format != record.format) {
            return Err(JournalError::Corrupt);
        }
        let expected_sequence = parsed
            .record_count
            .checked_add(1)
            .ok_or(JournalError::SequenceExhausted)?;
        if record.sequence != expected_sequence
            || record.previous_digest != parsed.last_digest
            || parsed
                .manifest_binding
                .is_some_and(|value| value != record.manifest_binding)
            || parsed.attempt.is_some_and(|value| value != record.attempt)
        {
            return Err(JournalError::Corrupt);
        }
        match record.event {
            Event::Intent(operation) => {
                if parsed.pending.is_some() || parsed.blocked {
                    return Err(JournalError::Corrupt);
                }
                parsed.pending = Some(Pending {
                    sequence: record.sequence,
                    digest: record.digest,
                    operation,
                });
            }
            Event::Result(operation, result) => {
                let Some(pending) = parsed.pending else {
                    return Err(JournalError::Corrupt);
                };
                if pending.operation != operation {
                    return Err(JournalError::Corrupt);
                }
                parsed.pending = None;
                if result != OperationResult::Confirmed {
                    parsed.blocked = true;
                }
            }
        }
        parsed.record_count = record.sequence;
        parsed.format = Some(record.format);
        parsed.last_digest = record.digest;
        parsed.manifest_binding = Some(record.manifest_binding);
        parsed.attempt = Some(record.attempt);
    }
    Ok(parsed)
}

struct DecodedRecord {
    format: JournalFormat,
    sequence: u64,
    attempt: AttemptId,
    manifest_binding: [u8; 32],
    event: Event,
    previous_digest: [u8; 32],
    digest: [u8; 32],
}

fn encode_record(
    sequence: u64,
    attempt: AttemptId,
    manifest_binding: [u8; 32],
    event: Event,
    previous_digest: [u8; 32],
) -> Result<Vec<u8>, JournalError> {
    let mut bytes = Vec::with_capacity(RECORD_BYTES);
    bytes.extend_from_slice(JournalFormat::V2.magic());
    bytes.extend_from_slice(&(RECORD_BYTES as u32).to_le_bytes());
    bytes.extend_from_slice(&JournalFormat::V2.version().to_le_bytes());
    bytes.extend_from_slice(&sequence.to_le_bytes());
    bytes.extend_from_slice(&attempt.0);
    bytes.extend_from_slice(&manifest_binding);
    match event {
        Event::Intent(operation) => {
            bytes.push(1);
            bytes.push(operation as u8);
            bytes.push(0);
        }
        Event::Result(operation, result) => {
            bytes.push(2);
            bytes.push(operation as u8);
            bytes.push(result as u8);
        }
    }
    bytes.extend_from_slice(&previous_digest);
    if bytes.len() != RECORD_PREFIX_BYTES {
        return Err(JournalError::Corrupt);
    }
    let digest = hash_record_prefix_for(JournalFormat::V2, &bytes);
    bytes.extend_from_slice(&digest);
    Ok(bytes)
}

fn decode_record(bytes: &[u8]) -> Result<DecodedRecord, JournalError> {
    if bytes.len() != RECORD_BYTES {
        return Err(JournalError::Corrupt);
    }
    let declared_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let version = u16::from_le_bytes(bytes[12..14].try_into().unwrap());
    if declared_len != RECORD_BYTES {
        return Err(JournalError::Corrupt);
    }
    let format = match (&bytes[..8], version) {
        (magic, FORMAT_VERSION_V1) if magic == MAGIC_V1 => JournalFormat::V1,
        (magic, FORMAT_VERSION_V2) if magic == MAGIC_V2 => JournalFormat::V2,
        (magic, 1 | 2) if magic == MAGIC_V1 || magic == MAGIC_V2 => {
            return Err(JournalError::Corrupt);
        }
        (magic, _) if magic == MAGIC_V1 || magic == MAGIC_V2 => {
            return Err(JournalError::Unsupported);
        }
        _ => return Err(JournalError::Corrupt),
    };
    let sequence = u64::from_le_bytes(bytes[14..22].try_into().unwrap());
    let attempt = AttemptId(bytes[22..38].try_into().unwrap());
    if attempt.0 == [0; 16] {
        return Err(JournalError::Corrupt);
    }
    let manifest_binding = bytes[38..70].try_into().unwrap();
    let event_tag = bytes[70];
    let operation = decode_operation(format, bytes[71]).ok_or(JournalError::Unsupported)?;
    let result_tag = bytes[72];
    let previous_digest = bytes[73..105].try_into().unwrap();
    let digest: [u8; 32] = bytes[105..137].try_into().unwrap();
    if hash_record_prefix_for(format, &bytes[..RECORD_PREFIX_BYTES]) != digest {
        return Err(JournalError::Corrupt);
    }
    let event = match event_tag {
        1 if result_tag == 0 => Event::Intent(operation),
        2 => Event::Result(
            operation,
            decode_result(result_tag).ok_or(JournalError::Unsupported)?,
        ),
        _ => return Err(JournalError::Unsupported),
    };
    Ok(DecodedRecord {
        format,
        sequence,
        attempt,
        manifest_binding,
        event,
        previous_digest,
        digest,
    })
}

fn decode_operation(format: JournalFormat, value: u8) -> Option<Operation> {
    match (format, value) {
        (_, 1) => Some(Operation::StopOldOwner),
        (_, 2) => Some(Operation::SwitchImage),
        (_, 3) => Some(Operation::CommitImage),
        (_, 4) => Some(Operation::RestoreOldImagePreservingData),
        (JournalFormat::V2, 5) => Some(Operation::StageImage),
        (JournalFormat::V2, 6) => Some(Operation::AcquireStartBarrier),
        (JournalFormat::V2, 7) => Some(Operation::RestoreStartMode),
        (JournalFormat::V2, 8) => Some(Operation::RequestServiceStart),
        (JournalFormat::V2, 9) => Some(Operation::CheckServiceHealth),
        _ => None,
    }
}

fn decode_result(value: u8) -> Option<OperationResult> {
    match value {
        1 => Some(OperationResult::Confirmed),
        2 => Some(OperationResult::Failed),
        3 => Some(OperationResult::Unknown),
        _ => None,
    }
}

fn frame_digest(frame: &[u8]) -> [u8; 32] {
    frame[RECORD_PREFIX_BYTES..RECORD_BYTES]
        .try_into()
        .expect("fixed record digest range")
}

fn hash_record_prefix_for(format: JournalFormat, prefix: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(format.record_domain());
    hasher.update(prefix);
    hasher.finalize().into()
}

fn acquire_lease(file: &File) -> Result<(), JournalError> {
    match file.try_lock() {
        Ok(()) => Ok(()),
        Err(std::fs::TryLockError::WouldBlock) => Err(JournalError::Busy),
        Err(std::fs::TryLockError::Error(_)) => Err(JournalError::IoFailure),
    }
}

fn map_inspect_open_error(error: std::io::Error) -> JournalError {
    if error.kind() == std::io::ErrorKind::NotFound {
        JournalError::MissingJournal
    } else if error.kind() == std::io::ErrorKind::WouldBlock {
        JournalError::Busy
    } else {
        JournalError::IoFailure
    }
}

fn read_bounded(file: &mut File) -> Result<Vec<u8>, JournalError> {
    let metadata_len = file.metadata().map_err(|_| JournalError::IoFailure)?.len();
    if metadata_len > MAX_FILE_BYTES as u64 {
        return Err(JournalError::Oversized);
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|_| JournalError::IoFailure)?;
    let mut bytes = Vec::with_capacity(metadata_len as usize);
    (&mut *file)
        .take((MAX_FILE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| JournalError::IoFailure)?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(JournalError::Oversized);
    }
    Ok(bytes)
}

fn validate_scope(manifest: &Manifest, scope: &JournalScope<'_>) -> Result<[u8; 32], JournalError> {
    let old_package = observed_record(manifest, scope.old_package, Role::PackageMember)?;
    let new_package = observed_record(manifest, scope.new_package, Role::PackageMember)?;
    let old_installed = observed_record(manifest, scope.old_installed, Role::InstalledFile)?;
    let new_installed = observed_record(manifest, scope.new_installed, Role::InstalledFile)?;
    if scope.old_package == scope.new_package
        || scope.old_installed == scope.new_installed
        || scope.attempt.0 == [0; 16]
        || !distinct_content(old_package, new_package)
        || !distinct_content(old_installed, new_installed)
        || !has_install_relation(manifest, scope.old_package, scope.old_installed)
        || !has_install_relation(manifest, scope.new_package, scope.new_installed)
    {
        return Err(JournalError::InvalidScope);
    }
    let mut hasher = Sha256::new();
    hasher.update(SCOPE_DOMAIN);
    hasher.update(manifest_digest(manifest));
    for id in [
        scope.old_package,
        scope.new_package,
        scope.old_installed,
        scope.new_installed,
    ] {
        hash_bytes(&mut hasher, id.as_bytes());
    }
    Ok(hasher.finalize().into())
}

fn observed_record<'a>(
    manifest: &'a Manifest,
    id: &str,
    role: Role,
) -> Result<&'a crate::Record, JournalError> {
    manifest
        .records
        .iter()
        .find(|record| record.id == id && record.role == role)
        .filter(|record| matches!(record.bytes, ByteClaim::Observed(_)))
        .ok_or(JournalError::InvalidScope)
}

#[cfg(all(feature = "protected-image-staging", any(windows, test)))]
fn observed_identity(record: &crate::Record) -> Result<([u8; 32], u64), JournalError> {
    let crate::ByteClaim::Observed(identity) = &record.bytes else {
        return Err(JournalError::InvalidScope);
    };
    if !crate::valid_digest(&identity.sha256) || identity.length == 0 {
        return Err(JournalError::InvalidScope);
    }
    let mut decoded = [0u8; 32];
    let (pairs, _) = identity.sha256.as_bytes().as_chunks::<2>();
    for (index, pair) in pairs.iter().enumerate() {
        let nibble = |value: u8| match value {
            b'0'..=b'9' => Some(value - b'0'),
            b'a'..=b'f' => Some(value - b'a' + 10),
            _ => None,
        };
        let high = nibble(pair[0]).ok_or(JournalError::InvalidScope)?;
        let low = nibble(pair[1]).ok_or(JournalError::InvalidScope)?;
        decoded[index] = high << 4 | low;
    }
    Ok((decoded, identity.length))
}

#[cfg(all(feature = "protected-image-staging", any(windows, test)))]
fn is_canonical_service_image_path(path: &str) -> bool {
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

fn distinct_content(left: &crate::Record, right: &crate::Record) -> bool {
    match (&left.bytes, &right.bytes) {
        (ByteClaim::Observed(left), ByteClaim::Observed(right)) => {
            left.length != 0
                && right.length != 0
                && (left.length != right.length || left.sha256 != right.sha256)
        }
        _ => false,
    }
}

fn has_install_relation(manifest: &Manifest, package: &str, installed: &str) -> bool {
    manifest.relations.iter().any(|relation| {
        relation.kind == RelationKind::Installs
            && relation.from == package
            && matches!(&relation.to, RelationTarget::Record(target) if target == installed)
    })
}

fn manifest_digest(manifest: &Manifest) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(MANIFEST_DOMAIN);
    hasher.update(manifest.schema_version.to_le_bytes());
    hasher.update((manifest.records.len() as u64).to_le_bytes());
    for record in &manifest.records {
        hash_bytes(&mut hasher, record.id.as_bytes());
        hasher.update([role_tag(record.role)]);
        match &record.bytes {
            ByteClaim::Observed(identity) => {
                hasher.update([1]);
                hash_bytes(&mut hasher, identity.object_id.as_bytes());
                hash_bytes(&mut hasher, identity.sha256.as_bytes());
                hasher.update(identity.length.to_le_bytes());
            }
            ByteClaim::Unknown => hasher.update([2]),
            ByteClaim::NotApplicable {
                scope,
                evidence_ref,
            } => {
                hasher.update([3, role_tag(*scope)]);
                hash_bytes(&mut hasher, evidence_ref.as_bytes());
            }
        }
        match &record.destination {
            Some(destination) => {
                hasher.update([1]);
                match &destination.root {
                    RootClaim::ApprovedSymbol(symbol) => {
                        hasher.update([1]);
                        hash_bytes(&mut hasher, symbol.as_bytes());
                    }
                    RootClaim::Unknown => hasher.update([2]),
                    RootClaim::Unsupported => hasher.update([3]),
                }
                hash_bytes(&mut hasher, destination.path.as_bytes());
                hash_bytes(&mut hasher, destination.evidence_ref.as_bytes());
            }
            None => hasher.update([0]),
        }
        hash_optional_string(&mut hasher, record.byte_evidence_ref.as_deref());
    }
    hasher.update((manifest.relations.len() as u64).to_le_bytes());
    for relation in &manifest.relations {
        hasher.update([relation_tag(relation.kind)]);
        hash_bytes(&mut hasher, relation.from.as_bytes());
        match &relation.to {
            RelationTarget::Record(id) => {
                hasher.update([1]);
                hash_bytes(&mut hasher, id.as_bytes());
            }
            RelationTarget::Unknown => hasher.update([2]),
            RelationTarget::NotApplicable {
                scope,
                evidence_ref,
            } => {
                hasher.update([3, role_tag(*scope)]);
                hash_bytes(&mut hasher, evidence_ref.as_bytes());
            }
        }
        hash_optional_string(&mut hasher, relation.evidence_ref.as_deref());
        hasher.update([match relation.coverage_scope {
            None => 0,
            Some(CoverageScope::SpecificComponent) => 1,
            Some(CoverageScope::BroadProduct) => 2,
        }]);
    }
    hasher.update((manifest.obligations.len() as u64).to_le_bytes());
    for obligation in &manifest.obligations {
        hash_bytes(&mut hasher, obligation.subject.as_bytes());
        hasher.update([obligation_tag(obligation.kind)]);
        match &obligation.applicability {
            Applicability::Required => hasher.update([1]),
            Applicability::Unknown => hasher.update([2]),
            Applicability::NotApplicable {
                scope,
                evidence_ref,
            } => {
                hasher.update([3, role_tag(*scope)]);
                hash_bytes(&mut hasher, evidence_ref.as_bytes());
            }
        }
    }
    hasher.finalize().into()
}

fn hash_optional_string(hasher: &mut Sha256, value: Option<&str>) {
    match value {
        Some(value) => {
            hasher.update([1]);
            hash_bytes(hasher, value.as_bytes());
        }
        None => hasher.update([0]),
    }
}

fn hash_bytes(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn role_tag(role: Role) -> u8 {
    match role {
        Role::Evidence => 1,
        Role::SourceInput => 2,
        Role::BuildTool => 3,
        Role::GeneratedOutput => 4,
        Role::UnsignedOutput => 5,
        Role::SignedOutput => 6,
        Role::PackageMember => 7,
        Role::InstalledFile => 8,
        Role::EmbeddedContent => 9,
        Role::SourceMaterial => 10,
        Role::RecipientMaterial => 11,
    }
}

fn relation_tag(kind: RelationKind) -> u8 {
    match kind {
        RelationKind::BuildsFrom => 1,
        RelationKind::Produces => 2,
        RelationKind::Signs => 3,
        RelationKind::Packages => 4,
        RelationKind::Installs => 5,
        RelationKind::Contains => 6,
        RelationKind::Covers => 7,
        RelationKind::DeliversMaterial => 8,
    }
}

fn obligation_tag(kind: ObligationKind) -> u8 {
    match kind {
        ObligationKind::SourceIdentity => 1,
        ObligationKind::SignatureBinding => 2,
        ObligationKind::MaterialCoverage => 3,
        ObligationKind::PackageObservation => 4,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::{tests::valid_fixture, Record};

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            for _ in 0..128 {
                let suffix = NEXT.fetch_add(1, Ordering::Relaxed);
                let temp_root = std::env::temp_dir();
                assert!(temp_root.is_absolute(), "system temp root must be absolute");
                let path = temp_root.join(format!(
                    "nextfo-payload-journal-{}-{suffix}",
                    std::process::id()
                ));
                assert!(path.is_absolute(), "test-owned directory must be absolute");
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("test temp directory creation failed: {error}"),
                }
            }
            panic!("test temp directory collision limit reached")
        }

        fn file(&self) -> PathBuf {
            self.0.join("journal.bin")
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let file = self.file();
            if file.exists() {
                fs::remove_file(file).expect("remove test-owned journal file");
            }
            fs::remove_dir(&self.0).expect("remove test-owned directory");
        }
    }

    fn attempt(last: u8) -> AttemptId {
        let mut bytes = [0; 16];
        bytes[15] = last;
        AttemptId::new(bytes).unwrap()
    }

    pub(crate) fn scoped_manifest() -> Manifest {
        let mut manifest = valid_fixture();
        rename_record(&mut manifest, "package", "old-package");
        rename_record(&mut manifest, "installed", "old-installed");
        for relation in &mut manifest.relations {
            if relation.from == "package" {
                relation.from = "old-package".into();
            }
            if let RelationTarget::Record(target) = &mut relation.to {
                if target == "package" {
                    *target = "old-package".into();
                } else if target == "installed" {
                    *target = "old-installed".into();
                }
            }
        }
        for obligation in &mut manifest.obligations {
            if obligation.subject == "package" {
                obligation.subject = "old-package".into();
            } else if obligation.subject == "installed" {
                obligation.subject = "old-installed".into();
            }
        }
        let old_package = manifest
            .records
            .iter()
            .find(|record| record.id == "old-package")
            .unwrap()
            .clone();
        let mut new_package = old_package;
        new_package.id = "new-package".into();
        set_identity(&mut new_package, "new-package-bytes", 'a', 26);
        manifest.records.push(new_package);
        let old_installed = manifest
            .records
            .iter()
            .find(|record| record.id == "old-installed")
            .unwrap()
            .clone();
        let mut new_installed = old_installed;
        new_installed.id = "new-installed".into();
        set_identity(&mut new_installed, "new-installed-bytes", 'b', 27);
        if let Some(destination) = &mut new_installed.destination {
            destination.path = "bin/new-nextfo.dll".into();
        }
        manifest.records.push(new_installed);
        let mut new_package_relation = manifest
            .relations
            .iter()
            .find(|relation| {
                relation.kind == RelationKind::Packages
                    && relation.to == RelationTarget::Record("old-package".into())
            })
            .unwrap()
            .clone();
        new_package_relation.to = RelationTarget::Record("new-package".into());
        manifest.relations.push(new_package_relation);
        let mut new_install = manifest
            .relations
            .iter()
            .find(|relation| {
                relation.kind == RelationKind::Installs && relation.from == "old-package"
            })
            .unwrap()
            .clone();
        new_install.from = "new-package".into();
        new_install.to = RelationTarget::Record("new-installed".into());
        manifest.relations.push(new_install);
        let mut new_cover = manifest
            .relations
            .iter()
            .find(|relation| {
                relation.kind == RelationKind::Covers
                    && relation.to == RelationTarget::Record("old-installed".into())
            })
            .unwrap()
            .clone();
        new_cover.to = RelationTarget::Record("new-installed".into());
        manifest.relations.push(new_cover);
        manifest.obligations.push(crate::Obligation {
            subject: "new-package".into(),
            kind: ObligationKind::PackageObservation,
            applicability: Applicability::Required,
        });
        manifest.obligations.push(crate::Obligation {
            subject: "new-installed".into(),
            kind: ObligationKind::MaterialCoverage,
            applicability: Applicability::Required,
        });
        assert_eq!(validate(&manifest).verdict, Verdict::ContractConsistent);
        manifest
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn transition_eligibility_requires_only_completed_stage_operations() {
        let dir = TestDir::new();
        let mut journal = create(&dir, attempt(64));
        assert!(!journal.eligible_for_image_transition());
        let stage = journal.record_intent(Operation::StageImage).unwrap();
        assert!(!journal.eligible_for_image_transition());
        journal
            .record_result(stage, OperationResult::Confirmed)
            .unwrap();
        assert!(journal.eligible_for_image_transition());
        let barrier = journal
            .record_intent(Operation::AcquireStartBarrier)
            .unwrap();
        journal
            .record_result(barrier, OperationResult::Confirmed)
            .unwrap();
        assert!(!journal.eligible_for_image_transition());
    }
    fn rename_record(manifest: &mut Manifest, from: &str, to: &str) {
        manifest
            .records
            .iter_mut()
            .find(|record| record.id == from)
            .unwrap()
            .id = to.into();
    }

    fn set_identity(record: &mut Record, object_id: &str, digit: char, length: u64) {
        if let ByteClaim::Observed(identity) = &mut record.bytes {
            identity.object_id = object_id.into();
            identity.sha256 = digit.to_string().repeat(64);
            identity.length = length;
        }
    }

    pub(crate) fn scope(attempt: AttemptId) -> JournalScope<'static> {
        JournalScope {
            old_package: "old-package",
            new_package: "new-package",
            old_installed: "old-installed",
            new_installed: "new-installed",
            attempt,
        }
    }

    fn create(dir: &TestDir, attempt: AttemptId) -> Journal {
        Journal::create(dir.file(), &scoped_manifest(), scope(attempt)).unwrap()
    }

    fn bytes_from_handle(journal: &mut Journal) -> Vec<u8> {
        read_bounded(&mut journal.file).unwrap()
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn service_member_destination_names_the_generation_that_will_be_written() {
        // Independent SHA-256 vectors for attempts 91 and 92, 32 bytes of
        // 0xbb as the member digest, and length 27 encoded little-endian.
        let generation = "15337f906e00ced945ec8ff7981e94886820ae086e55e6ceae84bbec682837c2";
        let other = "612a1c311700636c2f0fa1f52b979de668bab7eea9fb4e814fcfc07779ac0977";
        for (path, accepted) in [
            (format!("images/{generation}/nextfo-cli.exe"), true),
            (format!("images/{other}/nextfo-cli.exe"), false),
            (String::from("nextfo-cli.exe"), false),
        ] {
            let dir = TestDir::new();
            let mut manifest = scoped_manifest();
            for record in &mut manifest.records {
                if record.id == "new-package" {
                    set_identity(record, "expanded-member", 'b', 27);
                }
                if record.id == "new-installed" {
                    let destination = record.destination.as_mut().unwrap();
                    destination.root = RootClaim::ApprovedSymbol("ProgramFilesNextfo".into());
                    destination.path = path.clone();
                }
            }
            let id = attempt(91);
            let mut journal = Journal::create(dir.file(), &manifest, scope(id)).unwrap();
            let binding = journal.service_image_binding(&manifest, &scope(id));
            if accepted {
                let binding = binding.unwrap();
                assert_eq!(binding.generation, generation);
                assert_eq!(binding.sha256, [0xbb; 32]);
                assert_eq!(binding.length, 27);
            } else {
                assert!(matches!(binding, Err(JournalError::InvalidScope)));
            }
            assert!(bytes_from_handle(&mut journal).is_empty());
        }
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn service_image_binding_rejects_attempt_manifest_and_member_identity_substitution() {
        let id = attempt(93);
        let manifest = scoped_manifest();

        // A live writer is bound to the attempt used at creation, even when
        // the caller supplies an otherwise valid scope and manifest.
        let attempt_dir = TestDir::new();
        let mut attempt_journal =
            Journal::create(attempt_dir.file(), &manifest, scope(id)).unwrap();
        assert!(matches!(
            attempt_journal.service_image_binding(&manifest, &scope(attempt(94))),
            Err(JournalError::InvalidScope)
        ));
        assert!(bytes_from_handle(&mut attempt_journal).is_empty());

        // A different, still-valid manifest cannot be substituted into the
        // writer's manifest binding.
        let manifest_dir = TestDir::new();
        let mut manifest_journal =
            Journal::create(manifest_dir.file(), &manifest, scope(id)).unwrap();
        let mut other_manifest = scoped_manifest();
        other_manifest.obligations.reverse();
        assert_eq!(
            validate(&other_manifest).verdict,
            Verdict::ContractConsistent
        );
        assert!(matches!(
            manifest_journal.service_image_binding(&other_manifest, &scope(id)),
            Err(JournalError::InvalidScope)
        ));
        assert!(bytes_from_handle(&mut manifest_journal).is_empty());

        // Package-member and installed-file identities are independently
        // checked even when each changed manifest remains contract-consistent
        // and is the exact manifest bound to its writer.
        for (package_digit, package_length) in [('c', 27), ('b', 28)] {
            let identity_dir = TestDir::new();
            let mut mismatched = scoped_manifest();
            let package = mismatched
                .records
                .iter_mut()
                .find(|record| record.id == "new-package")
                .unwrap();
            set_identity(
                package,
                "expanded-member-mismatch",
                package_digit,
                package_length,
            );
            assert_eq!(validate(&mismatched).verdict, Verdict::ContractConsistent);
            let mut identity_journal =
                Journal::create(identity_dir.file(), &mismatched, scope(id)).unwrap();
            assert!(matches!(
                identity_journal.service_image_binding(&mismatched, &scope(id)),
                Err(JournalError::InvalidScope)
            ));
            assert!(bytes_from_handle(&mut identity_journal).is_empty());
        }
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn old_service_image_binding_requires_expanded_member_to_match_installed_bytes() {
        let id = attempt(95);
        let canonical_generation = format!("images/{}/nextfo-cli.exe", "c".repeat(64));
        let accepted_paths = ["nextfo-cli.exe".to_owned(), canonical_generation];

        for destination_path in accepted_paths {
            let dir = TestDir::new();
            let mut manifest = scoped_manifest();
            let installed = manifest
                .records
                .iter()
                .find(|record| record.id == "old-installed")
                .unwrap()
                .clone();
            let package = manifest
                .records
                .iter_mut()
                .find(|record| record.id == "old-package")
                .unwrap();
            package.bytes = installed.bytes.clone();
            let destination = manifest
                .records
                .iter_mut()
                .find(|record| record.id == "old-installed")
                .unwrap()
                .destination
                .as_mut()
                .unwrap();
            destination.root = RootClaim::ApprovedSymbol("ProgramFilesNextfo".into());
            destination.path = destination_path.clone();
            assert_eq!(validate(&manifest).verdict, Verdict::ContractConsistent);

            let mut journal = Journal::create(dir.file(), &manifest, scope(id)).unwrap();
            let binding = journal
                .old_service_image_binding(&manifest, &scope(id))
                .unwrap();
            let crate::ByteClaim::Observed(identity) = &installed.bytes else {
                unreachable!();
            };
            assert_eq!(binding.sha256, observed_identity(&installed).unwrap().0);
            assert_eq!(binding.length, identity.length);
            assert_eq!(binding.destination_path, destination_path);
            assert!(bytes_from_handle(&mut journal).is_empty());
        }

        // The general manifest and Journal::create intentionally remain
        // compatible with valid package/install relationships whose expanded
        // member differs from installed bytes. The dedicated old-image
        // operation rejects both SHA-only and length-only discrepancies.
        for (package_digit, package_length) in [('d', 17), ('7', 18)] {
            let dir = TestDir::new();
            let mut manifest = scoped_manifest();
            let destination = manifest
                .records
                .iter_mut()
                .find(|record| record.id == "old-installed")
                .unwrap()
                .destination
                .as_mut()
                .unwrap();
            destination.root = RootClaim::ApprovedSymbol("ProgramFilesNextfo".into());
            destination.path = "nextfo-cli.exe".into();
            let package = manifest
                .records
                .iter_mut()
                .find(|record| record.id == "old-package")
                .unwrap();
            set_identity(
                package,
                "old-expanded-service-member",
                package_digit,
                package_length,
            );
            assert_eq!(validate(&manifest).verdict, Verdict::ContractConsistent);
            let mut journal = Journal::create(dir.file(), &manifest, scope(id)).unwrap();
            assert!(matches!(
                journal.old_service_image_binding(&manifest, &scope(id)),
                Err(JournalError::InvalidScope)
            ));
            assert!(bytes_from_handle(&mut journal).is_empty());
        }
    }

    fn replace_bytes_on_handle(journal: &mut Journal, bytes: &[u8]) {
        journal.file.set_len(0).unwrap();
        journal.file.seek(SeekFrom::Start(0)).unwrap();
        journal.file.write_all(bytes).unwrap();
        journal.file.sync_all().unwrap();
    }

    #[test]
    fn j1_persists_intent_and_verifies_readback_before_receipt() {
        let dir = TestDir::new();
        let mut journal = create(&dir, attempt(1));
        let receipt = journal.record_intent(Operation::StopOldOwner).unwrap();
        assert_eq!(receipt.sequence, 1);
        assert_eq!(Journal::inspect(dir.file()), Err(JournalError::Busy));
        assert_eq!(bytes_from_handle(&mut journal).len(), RECORD_BYTES);
        drop(journal);
        let snapshot = Journal::inspect(dir.file()).unwrap();
        assert_eq!(snapshot.record_count, 1);
        assert_eq!(snapshot.recovery, RecoveryStatus::PendingIntent);
    }

    #[test]
    fn jh_live_writer_blocks_path_inspection_until_drop() {
        let dir = TestDir::new();
        let mut journal = create(&dir, attempt(23));
        journal.record_intent(Operation::StopOldOwner).unwrap();

        assert_eq!(Journal::inspect(dir.file()), Err(JournalError::Busy));

        drop(journal);
        let snapshot = Journal::inspect(dir.file()).unwrap();
        assert_eq!(snapshot.record_count, 1);
        assert_eq!(snapshot.recovery, RecoveryStatus::PendingIntent);
    }

    #[test]
    fn jh_writer_uses_retained_handle_after_path_rename() {
        let dir = TestDir::new();
        let original = dir.file();
        let renamed = dir.0.join("journal-moved.bin");
        let mut journal = create(&dir, attempt(24));
        fs::rename(&original, &renamed).unwrap();

        let record_result = journal
            .record_intent(Operation::StopOldOwner)
            .map(|receipt| receipt.sequence);
        drop(journal);
        let snapshot =
            Journal::inspect(&renamed).map(|snapshot| (snapshot.record_count, snapshot.recovery));
        fs::remove_file(&renamed).unwrap();
        assert_eq!(record_result, Ok(1));
        assert_eq!(snapshot, Ok((1, RecoveryStatus::PendingIntent)));
    }

    #[test]
    fn j2_confirmed_record_reopens_for_inspection_without_live_receipt() {
        let dir = TestDir::new();
        let mut journal = create(&dir, attempt(2));
        let receipt = journal.record_intent(Operation::SwitchImage).unwrap();
        journal
            .record_result(receipt, OperationResult::Confirmed)
            .unwrap();
        assert_eq!(Journal::inspect(dir.file()), Err(JournalError::Busy));
        drop(journal);
        let snapshot = Journal::inspect(dir.file()).unwrap();
        assert_eq!(snapshot.record_count, 2);
        assert_eq!(snapshot.recovery, RecoveryStatus::RecordedConfirmations);
    }

    #[test]
    fn j3_truncation_bad_digest_version_and_size_fail_closed() {
        let dir = TestDir::new();
        let mut journal = create(&dir, attempt(3));
        journal.record_intent(Operation::StopOldOwner).unwrap();
        drop(journal);
        let original = fs::read(dir.file()).unwrap();
        for (bytes, expected) in [
            (original[..RECORD_BYTES - 1].to_vec(), JournalError::Corrupt),
            (
                {
                    let mut bytes = original.clone();
                    bytes[RECORD_BYTES - 1] ^= 1;
                    bytes
                },
                JournalError::Corrupt,
            ),
            (
                {
                    let mut bytes = original.clone();
                    bytes[12] = 99;
                    bytes
                },
                JournalError::Unsupported,
            ),
            (vec![0; MAX_FILE_BYTES + 1], JournalError::Oversized),
        ] {
            fs::write(dir.file(), bytes).unwrap();
            assert_eq!(Journal::inspect(dir.file()).unwrap_err(), expected);
        }
    }

    #[test]
    fn j4_injected_io_failures_are_sticky_and_leave_bytes_for_review() {
        for point in [
            FaultPoint::AfterWrite,
            FaultPoint::AfterSync,
            FaultPoint::BeforeReadBack,
            FaultPoint::ChangeReadBack,
        ] {
            let dir = TestDir::new();
            let mut journal = create(&dir, attempt(4));
            journal.fault = Some(point);
            let expected = if point == FaultPoint::ChangeReadBack {
                JournalError::Corrupt
            } else {
                JournalError::IoFailure
            };
            assert_eq!(
                journal.record_intent(Operation::StopOldOwner).err(),
                Some(expected)
            );
            let preserved = bytes_from_handle(&mut journal);
            assert!(!preserved.is_empty());
            assert_eq!(
                journal.record_intent(Operation::SwitchImage).err(),
                Some(expected)
            );
            assert_eq!(bytes_from_handle(&mut journal), preserved);
        }
    }

    #[cfg(feature = "protected-transaction-storage")]
    #[test]
    fn protected_post_append_checkpoint_is_unknown_but_legacy_error_is_preserved() {
        for (protected_mode, expected) in [
            (false, JournalError::Corrupt),
            (true, JournalError::UnknownOutcome),
        ] {
            let dir = TestDir::new();
            let mut journal = create(&dir, attempt(40));
            journal.protected_mode = protected_mode;
            let result =
                journal.record_intent_checked(Operation::StopOldOwner, |stage| match stage {
                    WriteStage::BeforeAppend => Ok(()),
                    WriteStage::AfterAppend => Err(JournalError::Corrupt),
                    WriteStage::BeforeSync => Ok(()),
                    WriteStage::AfterSync => Ok(()),
                });
            assert_eq!(result.err(), Some(expected));
            let bytes_after_failure = bytes_from_handle(&mut journal);
            assert!(!bytes_after_failure.is_empty());
            assert_eq!(
                journal.record_intent(Operation::SwitchImage).err(),
                Some(expected)
            );
            assert_eq!(bytes_from_handle(&mut journal), bytes_after_failure);
        }
    }

    #[cfg(feature = "protected-transaction-storage")]
    #[test]
    fn expired_after_stop_result_sync_refuses_writer_even_if_reader_sees_confirmation() {
        let dir = TestDir::new();
        let mut journal = create(&dir, attempt(43));
        journal.protected_mode = true;
        let receipt = journal.record_intent(Operation::StopOldOwner).unwrap();
        let result = journal.record_result_checked(receipt, OperationResult::Confirmed, |stage| {
            if stage == WriteStage::AfterSync {
                Err(JournalError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert_eq!(result, Err(JournalError::UnknownOutcome));
        assert_eq!(
            journal.record_intent(Operation::SwitchImage).err(),
            Some(JournalError::UnknownOutcome)
        );
        drop(journal);
        let snapshot = Journal::inspect(dir.file()).unwrap();
        assert_eq!(snapshot.record_count, 2);
        assert_eq!(snapshot.recovery, RecoveryStatus::RecordedConfirmations);
    }

    #[cfg(feature = "protected-transaction-storage")]
    #[test]
    fn protected_cancellation_before_sync_preserves_append_as_unknown() {
        let dir = TestDir::new();
        let mut journal = create(&dir, attempt(42));
        journal.protected_mode = true;
        let mut observed = Vec::new();
        let result = journal.record_intent_checked(Operation::StopOldOwner, |stage| {
            observed.push(stage);
            if stage == WriteStage::BeforeSync {
                Err(JournalError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert_eq!(result.err(), Some(JournalError::UnknownOutcome));
        assert_eq!(
            observed,
            vec![
                WriteStage::BeforeAppend,
                WriteStage::AfterAppend,
                WriteStage::BeforeSync,
            ]
        );
        let bytes_after_failure = bytes_from_handle(&mut journal);
        assert!(!bytes_after_failure.is_empty());
        assert_eq!(
            journal.record_intent(Operation::StopOldOwner).err(),
            Some(JournalError::UnknownOutcome)
        );
        assert_eq!(bytes_from_handle(&mut journal), bytes_after_failure);
    }

    #[cfg(feature = "protected-transaction-storage")]
    #[test]
    fn protected_cancellation_before_append_keeps_file_empty() {
        let dir = TestDir::new();
        let mut journal = create(&dir, attempt(43));
        journal.protected_mode = true;
        let result = journal.record_intent_checked(Operation::StopOldOwner, |stage| {
            if stage == WriteStage::BeforeAppend {
                Err(JournalError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert_eq!(result.err(), Some(JournalError::Cancelled));
        assert!(bytes_from_handle(&mut journal).is_empty());
    }

    #[test]
    fn j5_pending_failed_unknown_and_missing_recovery_never_replay() {
        let dir = TestDir::new();
        let mut pending = create(&dir, attempt(5));
        pending.record_intent(Operation::StopOldOwner).unwrap();
        assert_eq!(
            Journal::inspect(dir.file()).unwrap_err(),
            JournalError::Busy
        );
        drop(pending);
        assert_eq!(
            Journal::inspect(dir.file()).unwrap().recovery,
            RecoveryStatus::PendingIntent
        );
        assert_eq!(
            Journal::inspect(dir.0.join("missing.bin")),
            Err(JournalError::MissingJournal)
        );

        let failed_dir = TestDir::new();
        let mut failed = create(&failed_dir, attempt(6));
        let receipt = failed.record_intent(Operation::SwitchImage).unwrap();
        assert_eq!(
            failed.record_result(receipt, OperationResult::Failed),
            Err(JournalError::UnknownOutcome)
        );
        assert_eq!(
            Journal::inspect(failed_dir.file()).unwrap_err(),
            JournalError::Busy
        );
        drop(failed);
        assert_eq!(
            Journal::inspect(failed_dir.file()).unwrap().recovery,
            RecoveryStatus::Held
        );

        let unknown_dir = TestDir::new();
        let mut unknown = create(&unknown_dir, attempt(7));
        let receipt = unknown.record_intent(Operation::CommitImage).unwrap();
        assert_eq!(
            unknown.record_result(receipt, OperationResult::Unknown),
            Err(JournalError::UnknownOutcome)
        );
        assert_eq!(
            Journal::inspect(unknown_dir.file()).unwrap_err(),
            JournalError::Busy
        );
        drop(unknown);
        assert_eq!(
            Journal::inspect(unknown_dir.file()).unwrap().recovery,
            RecoveryStatus::Held
        );
    }

    #[test]
    fn j6_receipts_are_bound_to_instance_attempt_and_single_transition() {
        let first_dir = TestDir::new();
        let second_dir = TestDir::new();
        let mut first = create(&first_dir, attempt(8));
        let mut second = create(&second_dir, attempt(8));
        let first_receipt = first.record_intent(Operation::StopOldOwner).unwrap();
        let second_receipt = second.record_intent(Operation::StopOldOwner).unwrap();
        assert_eq!(
            second.record_result(first_receipt, OperationResult::Confirmed),
            Err(JournalError::WrongReceipt)
        );
        assert_eq!(
            second.record_result(second_receipt, OperationResult::Confirmed),
            Err(JournalError::WrongReceipt)
        );

        let duplicate_dir = TestDir::new();
        let mut duplicate = create(&duplicate_dir, attempt(9));
        let receipt = duplicate.record_intent(Operation::SwitchImage).unwrap();
        let stale = receipt.clone();
        duplicate
            .record_result(receipt, OperationResult::Confirmed)
            .unwrap();
        let confirmed_bytes = bytes_from_handle(&mut duplicate);
        assert_eq!(
            Journal::inspect(duplicate_dir.file()).unwrap_err(),
            JournalError::Busy
        );
        assert_eq!(
            duplicate.record_result(stale, OperationResult::Confirmed),
            Err(JournalError::WrongReceipt)
        );
        assert_eq!(bytes_from_handle(&mut duplicate), confirmed_bytes);
        assert_eq!(
            Journal::inspect(duplicate_dir.file()).unwrap_err(),
            JournalError::Busy
        );
        assert_eq!(
            duplicate.record_intent(Operation::CommitImage).err(),
            Some(JournalError::WrongReceipt)
        );
        assert_eq!(bytes_from_handle(&mut duplicate), confirmed_bytes);
        drop(duplicate);
        let confirmed_snapshot = Journal::inspect(duplicate_dir.file()).unwrap();
        assert_eq!(
            confirmed_snapshot.recovery,
            RecoveryStatus::RecordedConfirmations
        );

        let wrong_attempt_dir = TestDir::new();
        let mut wrong_attempt = create(&wrong_attempt_dir, attempt(10));
        let mut receipt = wrong_attempt.record_intent(Operation::CommitImage).unwrap();
        receipt.attempt = attempt(11);
        assert_eq!(
            wrong_attempt.record_result(receipt, OperationResult::Confirmed),
            Err(JournalError::WrongReceipt)
        );
    }

    #[test]
    fn j7_external_change_and_chain_corruption_never_become_clean() {
        let dir = TestDir::new();
        let mut journal = create(&dir, attempt(12));
        let receipt = journal.record_intent(Operation::StopOldOwner).unwrap();
        let mut bytes = bytes_from_handle(&mut journal);
        bytes[38] ^= 1;
        replace_bytes_on_handle(&mut journal, &bytes);
        assert_eq!(
            journal.record_result(receipt, OperationResult::Confirmed),
            Err(JournalError::Corrupt)
        );
        assert_eq!(
            journal.record_intent(Operation::SwitchImage).err(),
            Some(JournalError::Corrupt)
        );

        let corrupt_dir = TestDir::new();
        let mut writer = create(&corrupt_dir, attempt(13));
        let receipt = writer.record_intent(Operation::StopOldOwner).unwrap();
        writer
            .record_result(receipt, OperationResult::Confirmed)
            .unwrap();
        drop(writer);
        let mut bytes = fs::read(corrupt_dir.file()).unwrap();
        bytes[RECORD_BYTES + 14] = 1;
        fs::write(corrupt_dir.file(), bytes).unwrap();
        assert_eq!(
            Journal::inspect(corrupt_dir.file()).unwrap_err(),
            JournalError::Corrupt
        );
    }

    #[test]
    fn j7_checksum_valid_sequence_chain_and_tag_errors_are_rejected() {
        let attempt = attempt(20);
        let manifest = scoped_manifest();
        let binding = validate_scope(&manifest, &scope(attempt)).unwrap();
        let first = encode_record(
            1,
            attempt,
            binding,
            Event::Intent(Operation::StopOldOwner),
            ZERO_DIGEST,
        )
        .unwrap();
        let second = encode_record(
            2,
            attempt,
            binding,
            Event::Result(Operation::StopOldOwner, OperationResult::Confirmed),
            frame_digest(&first),
        )
        .unwrap();
        let valid = [first, second].concat();
        assert_eq!(parse_log(&valid).unwrap().record_count, 2);

        for (offset, value, expected) in [
            (14usize, 3u8, JournalError::Corrupt),      // gap
            (14usize, 1u8, JournalError::Corrupt),      // repeated sequence
            (70usize, 99u8, JournalError::Unsupported), // unknown event tag
        ] {
            let mut bytes = valid.clone();
            let second_start = RECORD_BYTES;
            bytes[second_start + offset] = value;
            rehash_record(&mut bytes, second_start, JournalFormat::V2);
            assert_eq!(parse_log(&bytes).err(), Some(expected));
        }

        let mut broken_link = valid;
        let second_start = RECORD_BYTES;
        broken_link[second_start + 73] ^= 1;
        rehash_record(&mut broken_link, second_start, JournalFormat::V2);
        assert_eq!(parse_log(&broken_link).err(), Some(JournalError::Corrupt));
    }

    fn rehash_record(bytes: &mut [u8], start: usize, format: JournalFormat) {
        let digest = hash_record_prefix_for(format, &bytes[start..start + RECORD_PREFIX_BYTES]);
        bytes[start + RECORD_PREFIX_BYTES..start + RECORD_BYTES].copy_from_slice(&digest);
    }

    fn bytes_from_hex(hex: &str) -> Vec<u8> {
        assert_eq!(hex.len() % 2, 0);
        let (pairs, remainder) = hex.as_bytes().as_chunks::<2>();
        assert!(remainder.is_empty());
        pairs
            .iter()
            .map(|pair| {
                let digit = |byte: u8| match byte {
                    b'0'..=b'9' => byte - b'0',
                    b'a'..=b'f' => byte - b'a' + 10,
                    _ => panic!("invalid fixed hex fixture"),
                };
                digit(pair[0]) * 16 + digit(pair[1])
            })
            .collect()
    }

    const V1_INTENT_HEX: &str = concat!(
        "4e46584a4e4c30318900000001000100000000000000",
        "11111111111111111111111111111111",
        "2222222222222222222222222222222222222222222222222222222222222222",
        "0101000000000000000000000000000000000000000000000000000000000000000000",
        "dcaf29d6a6ad58aa92c5c8f71a3121ef98d5450bceb309d0b8cdf2895ff35258",
    );

    const V1_CONFIRMED_RESULT_HEX: &str = concat!(
        "4e46584a4e4c30318900000001000200000000000000",
        "11111111111111111111111111111111",
        "2222222222222222222222222222222222222222222222222222222222222222",
        "020101dcaf29d6a6ad58aa92c5c8f71a3121ef98d5450bceb309d0b8cdf2895ff35258",
        "3ec94fb5a8f0d7b7cf5206e5d25939e713c04d1a0c69bdd8d533d706802aff3c",
    );

    #[test]
    fn j8_v1_golden_records_inspect_read_only_and_are_not_rewritten() {
        // Independently fixed v1 bytes: two frames (intent + confirmed result),
        // using the v1 record digest domain and historical tags 1/1.
        let dir = TestDir::new();
        let mut golden = bytes_from_hex(V1_INTENT_HEX);
        golden.extend_from_slice(&bytes_from_hex(V1_CONFIRMED_RESULT_HEX));
        assert_eq!(golden.len(), RECORD_BYTES * 2);
        fs::write(dir.file(), &golden).unwrap();

        let snapshot = Journal::inspect(dir.file()).unwrap();
        assert_eq!(snapshot.record_count, 2);
        assert_eq!(snapshot.recovery, RecoveryStatus::RecordedConfirmations);
        assert_eq!(fs::read(dir.file()).unwrap(), golden);

        let create_result = Journal::create(dir.file(), &scoped_manifest(), scope(attempt(8)));
        assert!(matches!(create_result, Err(JournalError::ExistingFile)));
        assert_eq!(fs::read(dir.file()).unwrap(), golden);
    }

    #[test]
    fn j9_v2_writes_all_operation_tags_and_v1_reads_only_old_tags() {
        let dir = TestDir::new();
        let mut journal = create(&dir, attempt(9));
        let operations = [
            Operation::StopOldOwner,
            Operation::SwitchImage,
            Operation::CommitImage,
            Operation::RestoreOldImagePreservingData,
            Operation::StageImage,
            Operation::AcquireStartBarrier,
            Operation::RestoreStartMode,
            Operation::RequestServiceStart,
            Operation::CheckServiceHealth,
        ];
        for operation in operations {
            let receipt = journal.record_intent(operation).unwrap();
            journal
                .record_result(receipt, OperationResult::Confirmed)
                .unwrap();
        }
        let bytes = bytes_from_handle(&mut journal);
        assert_eq!(bytes.len(), operations.len() * 2 * RECORD_BYTES);
        let (frames, remainder) = bytes.as_chunks::<RECORD_BYTES>();
        assert!(remainder.is_empty());
        for (index, frame) in frames.iter().enumerate() {
            assert_eq!(&frame[..8], MAGIC_V2);
            assert_eq!(
                u16::from_le_bytes(frame[12..14].try_into().unwrap()),
                FORMAT_VERSION_V2
            );
            let record = decode_record(frame).unwrap();
            assert_eq!(record.format, JournalFormat::V2);
            assert_eq!(record.sequence, index as u64 + 1);
            let expected_operation = operations[index / 2];
            let expected_event = if index % 2 == 0 {
                Event::Intent(expected_operation)
            } else {
                Event::Result(expected_operation, OperationResult::Confirmed)
            };
            assert_eq!(record.event, expected_event);
        }
        drop(journal);
        assert_eq!(
            Journal::inspect(dir.file()).unwrap().record_count,
            operations.len() as u64 * 2
        );

        assert_eq!(
            decode_operation(JournalFormat::V1, 4),
            Some(Operation::RestoreOldImagePreservingData)
        );
        for tag in 5..=9 {
            assert_eq!(decode_operation(JournalFormat::V1, tag), None);
            assert!(decode_operation(JournalFormat::V2, tag).is_some());
        }
    }

    #[test]
    fn j10_v1_v2_mixing_and_wrong_digest_domains_reject() {
        let v1 = bytes_from_hex(V1_INTENT_HEX);
        let v1_record = decode_record(&v1).unwrap();
        let v2 = encode_record(
            2,
            v1_record.attempt,
            v1_record.manifest_binding,
            Event::Result(Operation::StopOldOwner, OperationResult::Confirmed),
            v1_record.digest,
        )
        .unwrap();
        let mut mixed = v1;
        mixed.extend_from_slice(&v2);
        assert_eq!(parse_log(&mixed).err(), Some(JournalError::Corrupt));

        let mut mismatched_magic_version = bytes_from_hex(V1_INTENT_HEX);
        mismatched_magic_version[12..14].copy_from_slice(&FORMAT_VERSION_V2.to_le_bytes());
        rehash_record(&mut mismatched_magic_version, 0, JournalFormat::V2);
        assert_eq!(
            decode_record(&mismatched_magic_version).err(),
            Some(JournalError::Corrupt)
        );

        let mut wrong_domain = v2;
        rehash_record(&mut wrong_domain, 0, JournalFormat::V1);
        assert_eq!(
            decode_record(&wrong_domain).err(),
            Some(JournalError::Corrupt)
        );

        let mut v1_new_tag = bytes_from_hex(V1_INTENT_HEX);
        v1_new_tag[71] = Operation::StageImage as u8;
        rehash_record(&mut v1_new_tag, 0, JournalFormat::V1);
        assert_eq!(
            frame_digest(&v1_new_tag),
            hash_record_prefix_for(JournalFormat::V1, &v1_new_tag[..RECORD_PREFIX_BYTES])
        );
        assert_eq!(
            decode_record(&v1_new_tag).err(),
            Some(JournalError::Unsupported)
        );

        let mut unknown_tag = encode_record(
            1,
            v1_record.attempt,
            v1_record.manifest_binding,
            Event::Intent(Operation::StopOldOwner),
            ZERO_DIGEST,
        )
        .unwrap();
        unknown_tag[71] = 99;
        rehash_record(&mut unknown_tag, 0, JournalFormat::V2);
        assert_eq!(
            frame_digest(&unknown_tag),
            hash_record_prefix_for(JournalFormat::V2, &unknown_tag[..RECORD_PREFIX_BYTES])
        );
        assert_eq!(
            decode_record(&unknown_tag).err(),
            Some(JournalError::Unsupported)
        );
    }

    #[test]
    fn capacity_and_sequence_overflow_are_rejected_before_append() {
        let capacity_dir = TestDir::new();
        let mut journal = create(&capacity_dir, attempt(21));
        let mut bytes = Vec::with_capacity(MAX_FILE_BYTES);
        let mut previous = ZERO_DIGEST;
        let complete_pairs = (MAX_FILE_BYTES / RECORD_BYTES - 1) / 2;
        for pair in 0..complete_pairs {
            let intent_sequence = pair as u64 * 2 + 1;
            let intent = encode_record(
                intent_sequence,
                journal.attempt,
                journal.manifest_binding,
                Event::Intent(Operation::StopOldOwner),
                previous,
            )
            .unwrap();
            previous = frame_digest(&intent);
            bytes.extend_from_slice(&intent);
            let result = encode_record(
                intent_sequence + 1,
                journal.attempt,
                journal.manifest_binding,
                Event::Result(Operation::StopOldOwner, OperationResult::Confirmed),
                previous,
            )
            .unwrap();
            previous = frame_digest(&result);
            bytes.extend_from_slice(&result);
        }
        let final_sequence = bytes.len() as u64 / RECORD_BYTES as u64 + 1;
        let final_intent = encode_record(
            final_sequence,
            journal.attempt,
            journal.manifest_binding,
            Event::Intent(Operation::StopOldOwner),
            previous,
        )
        .unwrap();
        let final_digest = frame_digest(&final_intent);
        bytes.extend_from_slice(&final_intent);
        assert!(bytes.len() <= MAX_FILE_BYTES);
        replace_bytes_on_handle(&mut journal, &bytes);
        journal.next_sequence = final_sequence + 1;
        journal.previous_digest = final_digest;
        journal.pending = Some(Pending {
            sequence: final_sequence,
            digest: final_digest,
            operation: Operation::StopOldOwner,
        });
        let receipt = IntentReceipt {
            instance: Arc::clone(&journal.instance),
            attempt: journal.attempt,
            sequence: final_sequence,
            digest: final_digest,
            operation: Operation::StopOldOwner,
        };
        let before = bytes_from_handle(&mut journal);
        assert_eq!(
            journal.record_result(receipt, OperationResult::Confirmed),
            Err(JournalError::Oversized)
        );
        assert_eq!(bytes_from_handle(&mut journal), before);

        let sequence_dir = TestDir::new();
        let mut overflow = create(&sequence_dir, attempt(22));
        overflow.next_sequence = u64::MAX;
        let before = bytes_from_handle(&mut overflow);
        assert_eq!(
            overflow.record_intent(Operation::StopOldOwner).err(),
            Some(JournalError::SequenceExhausted)
        );
        assert_eq!(bytes_from_handle(&mut overflow), before);
    }

    #[test]
    fn invalid_or_empty_manifest_scope_never_creates_a_file() {
        let dir = TestDir::new();
        assert_eq!(
            Journal::create(
                dir.file(),
                &Manifest {
                    schema_version: 1,
                    records: vec![],
                    relations: vec![],
                    obligations: vec![]
                },
                scope(attempt(14))
            )
            .err(),
            Some(JournalError::InvalidManifest)
        );
        assert!(!dir.file().exists());

        let mut same_bytes = scoped_manifest();
        let old = same_bytes
            .records
            .iter()
            .find(|record| record.id == "old-package")
            .unwrap()
            .clone();
        let new = same_bytes
            .records
            .iter_mut()
            .find(|record| record.id == "new-package")
            .unwrap();
        new.bytes = old.bytes;
        assert_eq!(
            Journal::create(dir.file(), &same_bytes, scope(attempt(15))).err(),
            Some(JournalError::InvalidScope)
        );
        assert!(!dir.file().exists());
    }

    #[test]
    fn existing_file_is_never_truncated_and_digest_binds_manifest_scope() {
        let dir = TestDir::new();
        let path = dir.file();
        fs::write(&path, b"sentinel").unwrap();
        let before = fs::read(&path).unwrap();
        assert_eq!(
            Journal::create(&path, &scoped_manifest(), scope(attempt(16))).err(),
            Some(JournalError::ExistingFile)
        );
        assert_eq!(fs::read(path).unwrap(), before);

        let first_dir = TestDir::new();
        let mut first = create(&first_dir, attempt(17));
        first.record_intent(Operation::StopOldOwner).unwrap();
        drop(first);
        let first_digest = Journal::inspect(first_dir.file()).unwrap().manifest_binding;
        let second_dir = TestDir::new();
        let mut changed_manifest = scoped_manifest();
        changed_manifest.obligations.reverse();
        let mut second =
            Journal::create(second_dir.file(), &changed_manifest, scope(attempt(18))).unwrap();
        second.record_intent(Operation::StopOldOwner).unwrap();
        drop(second);
        let second_digest = Journal::inspect(second_dir.file())
            .unwrap()
            .manifest_binding;
        assert_ne!(first_digest, ZERO_DIGEST);
        assert_ne!(first_digest, second_digest);
    }
}
