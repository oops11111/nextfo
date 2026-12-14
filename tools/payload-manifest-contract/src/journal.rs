//! Optional bounded append-only file journal for payload transaction claims.
//!
//! This module performs real file I/O when `fs-journal` is enabled. It records
//! caller-supplied structured claims and verifies the bytes it writes; it does
//! not establish owner truth or authorize an installer/service operation.
//!
//! The frame hash chain is unkeyed (I-13): it detects accidental alteration
//! and torn writes, but anyone with write access to the file can forge a
//! complete, self-consistent journal. It is not a MAC, signature, or
//! authentication. Production journals therefore live only in the protected
//! namespace (SY/BA/TrustedInstaller ACL, protected DACL) and are written
//! through `protected_storage`; the raw writer constructor is crate-private
//! so a host cannot accidentally create an unprotected journal at an
//! arbitrary path.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::Arc;

use sha2::{Digest, Sha256};

#[cfg(any(
    test,
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
use crate::{validate, Verdict};
#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
use crate::{
    Applicability, ByteClaim, CoverageScope, Manifest, ObligationKind, RelationKind,
    RelationTarget, Role, RootClaim,
};

const MAGIC_V1: &[u8; 8] = b"NFXJNL01";
const MAGIC_V2: &[u8; 8] = b"NFXJNL02";
const MAGIC_V3: &[u8; 8] = b"NFXJNL03";
const FORMAT_VERSION_V1: u16 = 1;
const FORMAT_VERSION_V2: u16 = 2;
const FORMAT_VERSION_V3: u16 = 3;
const MAX_FILE_BYTES: usize = 1024 * 1024;
const RECORD_BYTES: usize = 137;
const RECORD_PREFIX_BYTES: usize = RECORD_BYTES - 32;
const ZERO_DIGEST: [u8; 32] = [0; 32];
const RECORD_DOMAIN_V1: &[u8] = b"nextfo-payload-journal-record-v1\0";
const RECORD_DOMAIN_V2: &[u8] = b"nextfo-payload-journal-record-v2\0";
const RECORD_DOMAIN_V3: &[u8] = b"nextfo-payload-journal-record-v3\0";
#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
const MANIFEST_DOMAIN: &[u8] = b"nextfo-payload-journal-manifest-v2\0";
#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
const SCOPE_DOMAIN: &[u8] = b"nextfo-payload-journal-scope-v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JournalFormat {
    V1,
    V2,
    V3,
}

impl JournalFormat {
    fn magic(self) -> &'static [u8; 8] {
        match self {
            Self::V1 => MAGIC_V1,
            Self::V2 => MAGIC_V2,
            Self::V3 => MAGIC_V3,
        }
    }

    fn version(self) -> u16 {
        match self {
            Self::V1 => FORMAT_VERSION_V1,
            Self::V2 => FORMAT_VERSION_V2,
            Self::V3 => FORMAT_VERSION_V3,
        }
    }

    fn record_domain(self) -> &'static [u8] {
        match self {
            Self::V1 => RECORD_DOMAIN_V1,
            Self::V2 => RECORD_DOMAIN_V2,
            Self::V3 => RECORD_DOMAIN_V3,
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
    ManifestUnauthenticated,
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

/// Derive the per-attempt service-image generation name from the candidate
/// bytes. Package-input artifacts deliberately carry only the strategy; this
/// function keeps the eventual directory name tied to the actual attempt.
#[cfg(any(
    feature = "manifest-inputs",
    all(feature = "protected-image-staging", any(windows, test))
))]
pub(crate) fn service_image_generation(
    attempt: AttemptId,
    sha256: [u8; 32],
    length: u64,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"nextfo-service-image-generation-v1\0");
    hasher.update(attempt.0);
    hasher.update(sha256);
    hasher.update(length.to_le_bytes());
    let generation_digest: [u8; 32] = hasher.finalize().into();
    let mut generation = String::with_capacity(64);
    for byte in generation_digest {
        use std::fmt::Write as _;
        write!(&mut generation, "{byte:02x}").expect("writing to String cannot fail");
    }
    generation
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
    RecoveredNewImage,
    OldImageRestoredAwaitingStart,
    RecoveredOldImage,
}

/// A constrained recovery decision appended by the protected recovery API.
/// It is not an ordinary transaction operation and cannot be written through
/// `Journal::record_intent`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RecoveryAction {
    ConfirmNewImage = 1,
    RestoreOldImagePreservingData = 2,
    FinalizeRestoredOldImageStart = 3,
    /// Pre-switch abort recovery (I-2): the start barrier may have disabled
    /// the service and the old owner may have been stopped, but no image
    /// switch was journaled. Restores automatic start on the old image,
    /// starts it if stopped, and verifies health.
    RestorePreSwitchStartMode = 4,
}

/// One validated event from an existing journal. This is diagnostic input to
/// reconciliation, not a receipt or authorization to repeat an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalEntry {
    Intent {
        sequence: u64,
        operation: Operation,
    },
    Result {
        sequence: u64,
        operation: Operation,
        result: OperationResult,
    },
    RecoveryIntent {
        sequence: u64,
        action: RecoveryAction,
    },
    RecoveryResult {
        sequence: u64,
        action: RecoveryAction,
        result: OperationResult,
    },
}

/// Immutable, fully validated journal history. Entries are returned only
/// after frame size, sequence, binding, attempt, and hash-chain checks pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalHistory {
    pub snapshot: JournalSnapshot,
    pub entries: Vec<JournalEntry>,
}

/// The final normal operation in an exact, allowed upgrade prefix. This is a
/// validated history classification, not evidence that the external effect
/// happened; recovery must still inspect live files and service state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidatedRecoveryCheckpoint {
    operation: Operation,
    result: Option<OperationResult>,
}

impl ValidatedRecoveryCheckpoint {
    pub fn operation(self) -> Operation {
        self.operation
    }

    pub fn result(self) -> Option<OperationResult> {
        self.result
    }
}

/// Host attestation that the payload manifest (and therefore every image
/// digest it binds) is authenticated (I-6). The manifest itself carries no
/// signature and the signing identity is not yet decided, so this type is
/// the fail-closed wiring gate: transaction creation and image staging
/// refuse [`ManifestAuthentication::Unauthenticated`] before any namespace
/// or journal mutation. `HostVerifiedPackageSignature` is an attestation,
/// not proof: the installer host must have verified a package signature
/// (for example the MSI/Authenticode signature, once the signing identity
/// exists) covering the manifest and the staged image bytes, in the same
/// trust decision that authorized running the installer. Nothing in this
/// crate verifies that signature.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManifestAuthentication {
    Unauthenticated,
    HostVerifiedPackageSignature,
}

impl ManifestAuthentication {
    pub fn require(self) -> Result<(), JournalError> {
        match self {
            ManifestAuthentication::HostVerifiedPackageSignature => Ok(()),
            ManifestAuthentication::Unauthenticated => Err(JournalError::ManifestUnauthenticated),
        }
    }
}

/// Terminal transaction state in which the journal is no longer needed as
/// recovery evidence and the transactions leaf may be closed out (I-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactionCloseOut {
    /// `CommitImage` confirmed; the new image is the committed state.
    CommittedNewImage,
    /// Recovery confirmed the new image.
    RecoveredNewImage,
    /// Recovery restored and started the old image.
    RecoveredOldImage,
    /// No switch was journaled and either no barrier was taken or
    /// pre-switch recovery confirmed the old service restored.
    AbortedBeforeSwitch,
    /// No complete frame exists; no intent was ever durable.
    NoDurableIntent,
}

impl JournalHistory {
    /// Whether this history is terminal enough to delete the journal and
    /// transactions leaf. Anything pending, failed, unknown, awaiting
    /// finalize, or with a barrier taken but not recovered returns `None`:
    /// the journal remains recovery evidence and must be kept.
    pub fn close_out(&self) -> Option<TransactionCloseOut> {
        if self.entries.is_empty() {
            return Some(TransactionCloseOut::NoDurableIntent);
        }
        self.validated_recovery_checkpoint()?;
        let mut last_recovery: Option<(RecoveryAction, Option<OperationResult>)> = None;
        let mut barrier_seen = false;
        let mut switch_seen = false;
        let mut committed = false;
        for entry in &self.entries {
            match *entry {
                JournalEntry::Intent { operation, .. } => {
                    barrier_seen |= operation == Operation::AcquireStartBarrier;
                    switch_seen |= operation == Operation::SwitchImage;
                }
                JournalEntry::Result {
                    operation, result, ..
                } => {
                    committed |=
                        operation == Operation::CommitImage && result == OperationResult::Confirmed;
                }
                JournalEntry::RecoveryIntent { action, .. } => {
                    last_recovery = Some((action, None));
                }
                JournalEntry::RecoveryResult { action, result, .. } => {
                    if last_recovery.is_some_and(|(pending, _)| pending == action) {
                        last_recovery = Some((action, Some(result)));
                    }
                }
            }
        }
        match last_recovery {
            Some((RecoveryAction::ConfirmNewImage, Some(OperationResult::Confirmed))) => {
                Some(TransactionCloseOut::RecoveredNewImage)
            }
            Some((
                RecoveryAction::FinalizeRestoredOldImageStart,
                Some(OperationResult::Confirmed),
            )) => Some(TransactionCloseOut::RecoveredOldImage),
            Some((RecoveryAction::RestorePreSwitchStartMode, Some(OperationResult::Confirmed))) => {
                Some(TransactionCloseOut::AbortedBeforeSwitch)
            }
            Some(_) => None,
            None if committed => Some(TransactionCloseOut::CommittedNewImage),
            None if !barrier_seen && !switch_seen => Some(TransactionCloseOut::AbortedBeforeSwitch),
            None => None,
        }
    }

    /// Return the last ordinary operation only if the complete ordinary
    /// prefix matches the transition sequence accepted by the writer.
    pub fn validated_recovery_checkpoint(&self) -> Option<ValidatedRecoveryCheckpoint> {
        valid_recovery_prefix(&self.entries)?;
        let mut pending = None;
        let mut checkpoint = None;
        for entry in &self.entries {
            match *entry {
                JournalEntry::Intent { operation, .. } => {
                    pending = Some(operation);
                    checkpoint = Some(ValidatedRecoveryCheckpoint {
                        operation,
                        result: None,
                    });
                }
                JournalEntry::Result {
                    operation, result, ..
                } => {
                    if pending != Some(operation) {
                        return None;
                    }
                    pending = None;
                    checkpoint = Some(ValidatedRecoveryCheckpoint {
                        operation,
                        result: Some(result),
                    });
                }
                JournalEntry::RecoveryIntent { .. } | JournalEntry::RecoveryResult { .. } => break,
            }
        }
        checkpoint
    }

    /// Whether this validated journal prefix is eligible for the requested
    /// recovery record. It does not authorize performing that recovery.
    pub fn allows_recovery_action(&self, action: RecoveryAction) -> bool {
        recovery_action_allowed(&self.entries, action)
    }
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
    RecoveryIntent(RecoveryAction),
    RecoveryResult(RecoveryAction, OperationResult),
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

/// A separate, narrowly scoped writer for recovery records. It can only be
/// constructed from an existing fully validated V2/V3 journal, never from an
/// empty file or through the ordinary transaction writer API.
#[cfg(any(test, all(windows, feature = "protected-transaction-storage")))]
pub struct RecoveryJournal {
    file: File,
    attempt: AttemptId,
    manifest_binding: [u8; 32],
    next_sequence: u64,
    previous_digest: [u8; 32],
    pending: Option<Pending>,
    blocked: bool,
    recovery_pending: Option<RecoveryAction>,
    recovery_result: Option<(RecoveryAction, OperationResult)>,
    entries: Vec<JournalEntry>,
    first_failure: Option<JournalError>,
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
    ///
    /// Crate-private (I-13): this accepts an arbitrary path and enforces no
    /// ACL, so it must not be a host entry point. Production creation goes
    /// through the protected-storage fresh-leaf path
    /// (`Journal::from_created_file`); this constructor remains for tests
    /// and in-crate fixtures only.
    #[cfg(test)]
    pub(crate) fn create(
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
        service_image_binding_for(self.attempt, self.manifest_binding, manifest, scope)
    }

    #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
    pub(crate) fn old_service_image_binding(
        &self,
        manifest: &Manifest,
        scope: &JournalScope<'_>,
    ) -> Result<OldServiceImageBinding, JournalError> {
        old_service_image_binding_for(self.attempt, self.manifest_binding, manifest, scope)
    }

    #[cfg(any(test, all(windows, feature = "protected-transaction-storage")))]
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
    ///
    /// This is the low-level fs-journal writer: it does not enforce the
    /// canonical operation order. Production writes go through the protected
    /// writer, which refuses out-of-order intents before writing (I-12); a
    /// caller writing arbitrary sequences here can produce a history that
    /// recovery must hold.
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

    /// Inspect all validated events without producing a writer or restoring
    /// any process-local receipt. Recovery callers must still validate the
    /// manifest, file identities and current service state before acting.
    pub fn inspect_history(path: impl AsRef<Path>) -> Result<JournalHistory, JournalError> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path.as_ref())
            .map_err(map_inspect_open_error)?;
        acquire_lease(&file)?;
        history_from_file(&mut file)
    }

    /// Inspect an already-open file while the protected-storage owner holds
    /// the separate root lease. It cannot create a writer or restore receipts.
    #[cfg(all(windows, feature = "protected-transaction-storage"))]
    pub(crate) fn inspect_readonly_file(mut file: File) -> Result<JournalSnapshot, JournalError> {
        snapshot_from_file(&mut file)
    }

    /// Full validated history from an already-open file, for transaction
    /// close-out eligibility checks under the protected namespace lease.
    #[cfg(all(windows, feature = "protected-transaction-storage"))]
    pub(crate) fn history_readonly_file(mut file: File) -> Result<JournalHistory, JournalError> {
        history_from_file(&mut file)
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
        if parsed_before.valid_bytes != before.len()
            || parsed_before.record_count != self.next_sequence - 1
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
        if parsed_after.valid_bytes != after.len()
            || parsed_after.record_count != self.next_sequence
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

#[cfg(any(test, all(windows, feature = "protected-transaction-storage")))]
impl RecoveryJournal {
    /// Resume the dedicated recovery writer from a validated existing V2/V3
    /// journal. The caller must separately hold the protected namespace lease
    /// and verify current service and image state before recording a result.
    #[cfg(any(test, all(windows, feature = "protected-transaction-storage")))]
    pub(crate) fn from_existing_file(
        mut file: File,
        manifest: &Manifest,
        scope: JournalScope<'_>,
    ) -> Result<Self, JournalError> {
        if manifest.records.is_empty() || validate(manifest).verdict != Verdict::ContractConsistent
        {
            return Err(JournalError::InvalidManifest);
        }
        let manifest_binding = validate_scope(manifest, &scope)?;
        acquire_lease(&file)?;
        let bytes = read_bounded(&mut file)?;
        let parsed = parse_log(&bytes)?;
        if parsed.valid_bytes < bytes.len() {
            // Drop the torn partial tail before any recovery append so new
            // frames never follow garbage. Only the incomplete tail is
            // removed; every complete frame was hash-chain validated.
            file.set_len(parsed.valid_bytes as u64)
                .map_err(|_| JournalError::IoFailure)?;
            file.sync_all().map_err(|_| JournalError::IoFailure)?;
        }
        if parsed.normal_format == Some(JournalFormat::V1)
            || parsed.manifest_binding != Some(manifest_binding)
            || parsed.attempt != Some(scope.attempt)
        {
            return Err(JournalError::InvalidScope);
        }
        Ok(Self {
            file,
            attempt: scope.attempt,
            manifest_binding,
            next_sequence: parsed
                .record_count
                .checked_add(1)
                .ok_or(JournalError::SequenceExhausted)?,
            previous_digest: parsed.last_digest,
            pending: parsed.pending,
            blocked: parsed.blocked,
            recovery_pending: parsed.recovery_pending,
            recovery_result: parsed.recovery_result,
            entries: parsed.entries,
            first_failure: None,
        })
    }

    #[cfg(test)]
    fn from_existing_path(
        path: impl AsRef<Path>,
        manifest: &Manifest,
        scope: JournalScope<'_>,
    ) -> Result<Self, JournalError> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(map_inspect_open_error)?;
        Self::from_existing_file(file, manifest, scope)
    }

    #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
    pub(crate) fn service_image_binding(
        &self,
        manifest: &Manifest,
        scope: &JournalScope<'_>,
    ) -> Result<ServiceImageBinding, JournalError> {
        service_image_binding_for(self.attempt, self.manifest_binding, manifest, scope)
    }

    #[cfg(all(feature = "protected-image-staging", any(windows, test)))]
    pub(crate) fn old_service_image_binding(
        &self,
        manifest: &Manifest,
        scope: &JournalScope<'_>,
    ) -> Result<OldServiceImageBinding, JournalError> {
        old_service_image_binding_for(self.attempt, self.manifest_binding, manifest, scope)
    }

    /// Append a recovery intent after checking its exact allowed journal
    /// prefix. Service/path/byte state must already have been verified by the
    /// protected recovery coordinator.
    #[cfg(test)]
    pub(crate) fn begin_recovery(&mut self, action: RecoveryAction) -> Result<(), JournalError> {
        self.begin_recovery_with_check(action, || false)
    }

    pub(crate) fn begin_recovery_with_check(
        &mut self,
        action: RecoveryAction,
        mut should_abort: impl FnMut() -> bool,
    ) -> Result<(), JournalError> {
        self.ensure_usable()?;
        if should_abort() {
            return Err(JournalError::Cancelled);
        }
        if self.recovery_pending.is_some() {
            return Err(self.fail(JournalError::InvalidTransition));
        }
        if !recovery_action_allowed(&self.entries, action) {
            return Err(self.fail(JournalError::InvalidTransition));
        }
        self.append(Event::RecoveryIntent(action), &mut should_abort)?;
        Ok(())
    }

    /// Complete the single recovery action only after same-session readback.
    /// `Failed` is a determinate, durably recorded failure: the writer stays
    /// usable for an allowed retry or superseding action. `Unknown` means
    /// the effect may or may not have happened; it is returned as unknown
    /// and this writer is held — retry requires reopening and re-verifying
    /// live state first (manual adjudication entry, I-3).
    #[cfg(test)]
    pub(crate) fn finish_recovery(
        &mut self,
        action: RecoveryAction,
        result: OperationResult,
    ) -> Result<(), JournalError> {
        self.finish_recovery_with_check(action, result, || false)
    }

    pub(crate) fn finish_recovery_with_check(
        &mut self,
        action: RecoveryAction,
        result: OperationResult,
        mut should_abort: impl FnMut() -> bool,
    ) -> Result<(), JournalError> {
        self.ensure_usable()?;
        if should_abort() {
            return Err(JournalError::Cancelled);
        }
        if self.recovery_pending != Some(action) {
            return Err(self.fail(JournalError::WrongReceipt));
        }
        self.append(Event::RecoveryResult(action, result), &mut should_abort)?;
        if result == OperationResult::Unknown {
            Err(self.fail(JournalError::UnknownOutcome))
        } else {
            Ok(())
        }
    }

    pub(crate) fn history(&self) -> JournalHistory {
        let recovery = match self.recovery_result {
            Some((RecoveryAction::ConfirmNewImage, OperationResult::Confirmed)) => {
                RecoveryStatus::RecoveredNewImage
            }
            Some((RecoveryAction::RestoreOldImagePreservingData, OperationResult::Confirmed)) => {
                RecoveryStatus::OldImageRestoredAwaitingStart
            }
            Some((RecoveryAction::FinalizeRestoredOldImageStart, OperationResult::Confirmed)) => {
                RecoveryStatus::RecoveredOldImage
            }
            Some((RecoveryAction::RestorePreSwitchStartMode, OperationResult::Confirmed)) => {
                RecoveryStatus::RecoveredOldImage
            }
            Some((_, OperationResult::Failed | OperationResult::Unknown)) => RecoveryStatus::Held,
            None if self.recovery_pending.is_some() => RecoveryStatus::PendingIntent,
            None if self.blocked => RecoveryStatus::Held,
            None if self.pending.is_some() => RecoveryStatus::PendingIntent,
            None => RecoveryStatus::RecordedConfirmations,
        };
        JournalHistory {
            snapshot: JournalSnapshot {
                record_count: self.next_sequence - 1,
                manifest_binding: self.manifest_binding,
                recovery,
            },
            entries: self.entries.clone(),
        }
    }

    fn ensure_usable(&mut self) -> Result<(), JournalError> {
        match self.first_failure {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn fail(&mut self, error: JournalError) -> JournalError {
        *self.first_failure.get_or_insert(error)
    }

    fn append(
        &mut self,
        event: Event,
        should_abort: &mut impl FnMut() -> bool,
    ) -> Result<(), JournalError> {
        let sequence = self.next_sequence;
        let frame = encode_recovery_record(
            sequence,
            self.attempt,
            self.manifest_binding,
            event,
            self.previous_digest,
        )?;
        let before = read_bounded(&mut self.file)?;
        let parsed = parse_log(&before)?;
        if parsed.valid_bytes != before.len()
            || parsed.record_count + 1 != sequence
            || parsed.last_digest != self.previous_digest
            || parsed.pending != self.pending
            || parsed.blocked != self.blocked
            || parsed.recovery_pending != self.recovery_pending
            || parsed.recovery_result != self.recovery_result
            || parsed.manifest_binding != Some(self.manifest_binding)
            || parsed.attempt != Some(self.attempt)
        {
            return Err(self.fail(JournalError::Corrupt));
        }
        if before.len().saturating_add(frame.len()) > MAX_FILE_BYTES {
            return Err(self.fail(JournalError::Oversized));
        }
        self.file
            .seek(SeekFrom::End(0))
            .map_err(|_| self.fail(JournalError::IoFailure))?;
        if should_abort() {
            return Err(self.fail(JournalError::Cancelled));
        }
        if self.file.write_all(&frame).is_err() {
            return Err(self.fail(JournalError::UnknownOutcome));
        }
        if should_abort() || self.file.sync_all().is_err() || should_abort() {
            return Err(self.fail(JournalError::UnknownOutcome));
        }
        let after = read_bounded(&mut self.file)
            .map_err(|error| self.fail(uncertain_recovery_error(error)))?;
        let parsed_after =
            parse_log(&after).map_err(|error| self.fail(uncertain_recovery_error(error)))?;
        if parsed_after.valid_bytes != after.len()
            || parsed_after.record_count != sequence
            || parsed_after.last_digest != frame_digest(&frame)
            || parsed_after.manifest_binding != Some(self.manifest_binding)
            || parsed_after.attempt != Some(self.attempt)
        {
            return Err(self.fail(JournalError::UnknownOutcome));
        }
        self.next_sequence = sequence + 1;
        self.previous_digest = frame_digest(&frame);
        self.pending = parsed_after.pending;
        self.blocked = parsed_after.blocked;
        self.recovery_pending = parsed_after.recovery_pending;
        self.recovery_result = parsed_after.recovery_result;
        self.entries = parsed_after.entries;
        if should_abort() {
            return Err(self.fail(JournalError::UnknownOutcome));
        }
        Ok(())
    }
}

#[cfg(any(test, all(windows, feature = "protected-transaction-storage")))]
fn uncertain_recovery_error(error: JournalError) -> JournalError {
    let _ = error;
    JournalError::UnknownOutcome
}

fn snapshot_from_file(file: &mut File) -> Result<JournalSnapshot, JournalError> {
    history_from_file(file).map(|history| history.snapshot)
}

fn history_from_file(file: &mut File) -> Result<JournalHistory, JournalError> {
    let bytes = read_bounded(file)?;
    if bytes.is_empty() {
        return Err(JournalError::EmptyJournal);
    }
    let parsed = parse_log(&bytes)?;
    let recovery = if let Some((_, OperationResult::Failed | OperationResult::Unknown)) =
        parsed.recovery_result
    {
        RecoveryStatus::Held
    } else if parsed.recovery_pending.is_some() {
        RecoveryStatus::PendingIntent
    } else if let Some((action, OperationResult::Confirmed)) = parsed.recovery_result {
        match action {
            RecoveryAction::ConfirmNewImage => RecoveryStatus::RecoveredNewImage,
            RecoveryAction::RestoreOldImagePreservingData => {
                RecoveryStatus::OldImageRestoredAwaitingStart
            }
            RecoveryAction::FinalizeRestoredOldImageStart => RecoveryStatus::RecoveredOldImage,
            RecoveryAction::RestorePreSwitchStartMode => RecoveryStatus::RecoveredOldImage,
        }
    } else if parsed.blocked {
        RecoveryStatus::Held
    } else if parsed.pending.is_some() {
        RecoveryStatus::PendingIntent
    } else {
        RecoveryStatus::RecordedConfirmations
    };
    let snapshot = JournalSnapshot {
        record_count: parsed.record_count,
        manifest_binding: parsed.manifest_binding.ok_or(JournalError::EmptyJournal)?,
        recovery,
    };
    Ok(JournalHistory {
        snapshot,
        entries: parsed.entries,
    })
}

#[derive(Clone)]
struct ParsedLog {
    format: Option<JournalFormat>,
    normal_format: Option<JournalFormat>,
    recovery_format_started: bool,
    record_count: u64,
    last_digest: [u8; 32],
    manifest_binding: Option<[u8; 32]>,
    attempt: Option<AttemptId>,
    pending: Option<Pending>,
    blocked: bool,
    recovery_pending: Option<RecoveryAction>,
    recovery_result: Option<(RecoveryAction, OperationResult)>,
    entries: Vec<JournalEntry>,
    /// Bytes covered by complete, hash-chain-validated frames. A trailing
    /// partial frame (torn append) is excluded; see `parse_log_allow_empty`.
    valid_bytes: usize,
}

fn parse_log(bytes: &[u8]) -> Result<ParsedLog, JournalError> {
    if bytes.is_empty() {
        return Err(JournalError::EmptyJournal);
    }
    let parsed = parse_log_allow_empty(bytes)?;
    if parsed.record_count == 0 {
        // Only a torn first frame is present: no intent was ever durable,
        // so no journaled side effect was authorized by these bytes.
        return Err(JournalError::EmptyJournal);
    }
    Ok(parsed)
}

fn parse_log_allow_empty(bytes: &[u8]) -> Result<ParsedLog, JournalError> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(JournalError::Oversized);
    }
    // A trailing partial frame is a torn append: the writer issues a
    // receipt only after write+sync+readback of the complete frame, so a
    // partial tail never authorized a side effect (torn intent) or leaves
    // the preceding intent pending (torn result). Validate the hash chain
    // up to the last complete frame and ignore the partial tail. A complete
    // but invalid frame remains Corrupt.
    let (chunks, _remainder) = bytes.as_chunks::<RECORD_BYTES>();
    let mut parsed = ParsedLog {
        format: None,
        normal_format: None,
        recovery_format_started: false,
        record_count: 0,
        last_digest: ZERO_DIGEST,
        manifest_binding: None,
        attempt: None,
        pending: None,
        blocked: false,
        recovery_pending: None,
        recovery_result: None,
        entries: Vec::new(),
        valid_bytes: chunks.len() * RECORD_BYTES,
    };
    for chunk in chunks {
        let record = decode_record(chunk)?;
        if record.format == JournalFormat::V3 {
            parsed.recovery_format_started = true;
        } else if parsed.recovery_format_started
            || parsed
                .normal_format
                .is_some_and(|format| format != record.format)
        {
            return Err(JournalError::Corrupt);
        } else {
            parsed.normal_format = Some(record.format);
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
                if parsed.recovery_format_started || parsed.pending.is_some() || parsed.blocked {
                    return Err(JournalError::Corrupt);
                }
                parsed.pending = Some(Pending {
                    sequence: record.sequence,
                    digest: record.digest,
                    operation,
                });
                parsed.entries.push(JournalEntry::Intent {
                    sequence: record.sequence,
                    operation,
                });
            }
            Event::Result(operation, result) => {
                if parsed.recovery_format_started {
                    return Err(JournalError::Corrupt);
                }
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
                parsed.entries.push(JournalEntry::Result {
                    sequence: record.sequence,
                    operation,
                    result,
                });
            }
            Event::RecoveryIntent(action) => {
                if record.format != JournalFormat::V3
                    || parsed.record_count == 0
                    || parsed.recovery_pending.is_some()
                    || !recovery_action_allowed(&parsed.entries, action)
                {
                    return Err(JournalError::Corrupt);
                }
                // Constrained follow-ups only: finalize after a confirmed
                // old-image restoration, or a retry/superseding action after
                // a failed/unknown recovery result (I-3). Earlier results
                // remain in `entries`; this field tracks the current step.
                parsed.recovery_result = None;
                parsed.recovery_pending = Some(action);
                parsed.entries.push(JournalEntry::RecoveryIntent {
                    sequence: record.sequence,
                    action,
                });
            }
            Event::RecoveryResult(action, result) => {
                if record.format != JournalFormat::V3
                    || parsed.recovery_pending != Some(action)
                    || parsed.recovery_result.is_some()
                {
                    return Err(JournalError::Corrupt);
                }
                parsed.recovery_pending = None;
                parsed.recovery_result = Some((action, result));
                if result == OperationResult::Confirmed {
                    parsed.pending = None;
                    parsed.blocked = false;
                } else {
                    parsed.blocked = true;
                }
                parsed.entries.push(JournalEntry::RecoveryResult {
                    sequence: record.sequence,
                    action,
                    result,
                });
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

fn recovery_action_allowed(entries: &[JournalEntry], action: RecoveryAction) -> bool {
    let Some(prefix) = valid_recovery_prefix(entries) else {
        return false;
    };
    let mut recovery_steps = Vec::new();
    for entry in entries {
        match *entry {
            JournalEntry::RecoveryIntent { action, .. } => recovery_steps.push((action, None)),
            JournalEntry::RecoveryResult { action, result, .. } => {
                let Some(step) = recovery_steps.last_mut() else {
                    return false;
                };
                if step.0 != action || step.1.is_some() {
                    return false;
                }
                step.1 = Some(result);
            }
            _ => {}
        }
    }
    // Base eligibility from the ordinary-operation prefix alone.
    let base_allowed = |action: RecoveryAction| match action {
        RecoveryAction::ConfirmNewImage => prefix.health_confirmed && !prefix.committed,
        RecoveryAction::RestoreOldImagePreservingData => prefix.switch_seen && !prefix.committed,
        RecoveryAction::FinalizeRestoredOldImageStart => false,
        RecoveryAction::RestorePreSwitchStartMode => {
            prefix.barrier_seen && !prefix.switch_seen && !prefix.committed
        }
    };
    // Earlier steps were each validated when appended; only the last step
    // decides what may follow.
    let restore_old_confirmed = recovery_steps.iter().any(|step| {
        *step
            == (
                RecoveryAction::RestoreOldImagePreservingData,
                Some(OperationResult::Confirmed),
            )
    });
    match recovery_steps.last() {
        None => base_allowed(action),
        Some((_, None)) => false,
        Some((RecoveryAction::RestoreOldImagePreservingData, Some(OperationResult::Confirmed))) => {
            action == RecoveryAction::FinalizeRestoredOldImageStart
                && prefix.switch_seen
                && !prefix.committed
        }
        // Retry after a determinate failure or an unknown outcome, or
        // supersede a failed/unknown confirmation with old-image restore.
        // The caller must re-verify live state before acting.
        Some((last, Some(OperationResult::Failed | OperationResult::Unknown))) => {
            (action == *last
                && (base_allowed(action)
                    || (action == RecoveryAction::FinalizeRestoredOldImageStart
                        && restore_old_confirmed
                        && prefix.switch_seen
                        && !prefix.committed)))
                || (*last == RecoveryAction::ConfirmNewImage
                    && action == RecoveryAction::RestoreOldImagePreservingData
                    && base_allowed(action))
        }
        Some((_, Some(OperationResult::Confirmed))) => false,
    }
}

#[derive(Clone, Copy)]
struct RecoveryPrefix {
    barrier_seen: bool,
    switch_seen: bool,
    health_confirmed: bool,
    committed: bool,
}

/// Validate the ordinary-operation prefix. Accepted shapes follow the writer
/// sequence with two optional steps: `StageImage` may be absent only in
/// legacy barrier-only histories, and `RequestServiceStart` may be skipped
/// before the health check. A non-confirmed or pending final operation ends
/// the prefix; anything after it is invalid. Early prefixes (stage, barrier,
/// or stop) are valid so pre-switch recovery can be planned (I-2); the
/// recovery-action rules, not this shape check, decide what may run.
fn valid_recovery_prefix(entries: &[JournalEntry]) -> Option<RecoveryPrefix> {
    let mut operations = Vec::new();
    let mut pending = None;
    for entry in entries {
        match *entry {
            JournalEntry::Intent { operation, .. } => {
                if pending.is_some() {
                    return None;
                }
                pending = Some((operation, None));
            }
            JournalEntry::Result {
                operation, result, ..
            } => {
                let Some((pending_operation, None)) = pending else {
                    return None;
                };
                if pending_operation != operation {
                    return None;
                }
                pending = Some((operation, Some(result)));
                operations.push(pending.take().unwrap());
            }
            JournalEntry::RecoveryIntent { .. } | JournalEntry::RecoveryResult { .. } => {
                break;
            }
        }
    }
    if let Some(pending) = pending {
        operations.push(pending);
    }
    if operations.is_empty() || operations.len() > 8 {
        return None;
    }
    let mut prefix = RecoveryPrefix {
        barrier_seen: false,
        switch_seen: false,
        health_confirmed: false,
        committed: false,
    };
    let mut cursor = 0usize;
    // Optional stage step; a barrier-first history is the legacy
    // barrier-only shape and can only take pre-switch recovery.
    if operations[cursor].0 == Operation::StageImage {
        cursor += 1;
        if operations[cursor - 1].1 != Some(OperationResult::Confirmed) {
            return (cursor == operations.len()).then_some(prefix);
        }
        if cursor == operations.len() {
            return Some(prefix);
        }
    }
    for expected in [
        Operation::AcquireStartBarrier,
        Operation::StopOldOwner,
        Operation::SwitchImage,
        Operation::RestoreStartMode,
    ] {
        let (operation, result) = *operations.get(cursor)?;
        if operation != expected {
            return None;
        }
        prefix.barrier_seen |= operation == Operation::AcquireStartBarrier;
        prefix.switch_seen |= operation == Operation::SwitchImage;
        cursor += 1;
        if result != Some(OperationResult::Confirmed) {
            return (cursor == operations.len()).then_some(prefix);
        }
        if cursor == operations.len() {
            return Some(prefix);
        }
    }
    if operations[cursor].0 == Operation::RequestServiceStart {
        cursor += 1;
        if operations[cursor - 1].1 != Some(OperationResult::Confirmed) {
            return (cursor == operations.len()).then_some(prefix);
        }
        if cursor == operations.len() {
            return Some(prefix);
        }
    }
    let (operation, result) = operations[cursor];
    if operation != Operation::CheckServiceHealth {
        return None;
    }
    cursor += 1;
    prefix.health_confirmed = result == Some(OperationResult::Confirmed);
    if !prefix.health_confirmed {
        return (cursor == operations.len()).then_some(prefix);
    }
    if cursor < operations.len() {
        let (operation, result) = operations[cursor];
        if operation != Operation::CommitImage || cursor + 1 != operations.len() {
            return None;
        }
        prefix.committed = result == Some(OperationResult::Confirmed);
    }
    Some(prefix)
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
    encode_record_for(
        JournalFormat::V2,
        sequence,
        attempt,
        manifest_binding,
        event,
        previous_digest,
    )
}

#[cfg(any(test, all(windows, feature = "protected-transaction-storage")))]
fn encode_recovery_record(
    sequence: u64,
    attempt: AttemptId,
    manifest_binding: [u8; 32],
    event: Event,
    previous_digest: [u8; 32],
) -> Result<Vec<u8>, JournalError> {
    if !matches!(
        event,
        Event::RecoveryIntent(_) | Event::RecoveryResult(_, _)
    ) {
        return Err(JournalError::InvalidTransition);
    }
    encode_record_for(
        JournalFormat::V3,
        sequence,
        attempt,
        manifest_binding,
        event,
        previous_digest,
    )
}

fn encode_record_for(
    format: JournalFormat,
    sequence: u64,
    attempt: AttemptId,
    manifest_binding: [u8; 32],
    event: Event,
    previous_digest: [u8; 32],
) -> Result<Vec<u8>, JournalError> {
    let mut bytes = Vec::with_capacity(RECORD_BYTES);
    bytes.extend_from_slice(format.magic());
    bytes.extend_from_slice(&(RECORD_BYTES as u32).to_le_bytes());
    bytes.extend_from_slice(&format.version().to_le_bytes());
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
        Event::RecoveryIntent(action) => {
            if format != JournalFormat::V3 {
                return Err(JournalError::InvalidTransition);
            }
            bytes.push(3);
            bytes.push(action as u8);
            bytes.push(0);
        }
        Event::RecoveryResult(action, result) => {
            if format != JournalFormat::V3 {
                return Err(JournalError::InvalidTransition);
            }
            bytes.push(4);
            bytes.push(action as u8);
            bytes.push(result as u8);
        }
    }
    bytes.extend_from_slice(&previous_digest);
    if bytes.len() != RECORD_PREFIX_BYTES {
        return Err(JournalError::Corrupt);
    }
    let digest = hash_record_prefix_for(format, &bytes);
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
        (magic, FORMAT_VERSION_V3) if magic == MAGIC_V3 => JournalFormat::V3,
        (magic, 1 | 2) if magic == MAGIC_V1 || magic == MAGIC_V2 => {
            return Err(JournalError::Corrupt);
        }
        (magic, 3) if magic == MAGIC_V1 || magic == MAGIC_V2 || magic == MAGIC_V3 => {
            return Err(JournalError::Corrupt);
        }
        (magic, _) if magic == MAGIC_V1 || magic == MAGIC_V2 || magic == MAGIC_V3 => {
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
    let result_tag = bytes[72];
    let previous_digest = bytes[73..105].try_into().unwrap();
    let digest: [u8; 32] = bytes[105..137].try_into().unwrap();
    if hash_record_prefix_for(format, &bytes[..RECORD_PREFIX_BYTES]) != digest {
        return Err(JournalError::Corrupt);
    }
    let event = match (format, event_tag) {
        (JournalFormat::V1 | JournalFormat::V2, 1) if result_tag == 0 => {
            Event::Intent(decode_operation(format, bytes[71]).ok_or(JournalError::Unsupported)?)
        }
        (JournalFormat::V1 | JournalFormat::V2, 2) => Event::Result(
            decode_operation(format, bytes[71]).ok_or(JournalError::Unsupported)?,
            decode_result(result_tag).ok_or(JournalError::Unsupported)?,
        ),
        (JournalFormat::V3, 3) if result_tag == 0 => Event::RecoveryIntent(
            decode_recovery_action(bytes[71]).ok_or(JournalError::Unsupported)?,
        ),
        (JournalFormat::V3, 4) => Event::RecoveryResult(
            decode_recovery_action(bytes[71]).ok_or(JournalError::Unsupported)?,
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

fn decode_recovery_action(value: u8) -> Option<RecoveryAction> {
    match value {
        1 => Some(RecoveryAction::ConfirmNewImage),
        2 => Some(RecoveryAction::RestoreOldImagePreservingData),
        3 => Some(RecoveryAction::FinalizeRestoredOldImageStart),
        4 => Some(RecoveryAction::RestorePreSwitchStartMode),
        _ => None,
    }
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

#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
pub(crate) fn validate_scope(
    manifest: &Manifest,
    scope: &JournalScope<'_>,
) -> Result<[u8; 32], JournalError> {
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

#[cfg(all(feature = "protected-image-staging", any(windows, test)))]
fn service_image_binding_for(
    attempt: AttemptId,
    expected_binding: [u8; 32],
    manifest: &Manifest,
    scope: &JournalScope<'_>,
) -> Result<ServiceImageBinding, JournalError> {
    if manifest.records.is_empty()
        || validate(manifest).verdict != Verdict::ContractConsistent
        || scope.attempt != attempt
        || validate_scope(manifest, scope)? != expected_binding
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
    let generation = service_image_generation(attempt, installed_sha, installed_len);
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
fn old_service_image_binding_for(
    attempt: AttemptId,
    expected_binding: [u8; 32],
    manifest: &Manifest,
    scope: &JournalScope<'_>,
) -> Result<OldServiceImageBinding, JournalError> {
    if manifest.records.is_empty()
        || validate(manifest).verdict != Verdict::ContractConsistent
        || scope.attempt != attempt
        || validate_scope(manifest, scope)? != expected_binding
    {
        return Err(JournalError::InvalidScope);
    }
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

#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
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

#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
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

#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
fn has_install_relation(manifest: &Manifest, package: &str, installed: &str) -> bool {
    manifest.relations.iter().any(|relation| {
        relation.kind == RelationKind::Installs
            && relation.from == package
            && matches!(&relation.to, RelationTarget::Record(target) if target == installed)
    })
}

/// Canonical manifest digest (I-17): each record/relation/obligation is
/// hashed independently and the sub-digests are sorted before combining,
/// so field order in the host-supplied manifest cannot change the binding.
/// Duplicates are preserved as a multiset. Domain bumped to v2: journals
/// bound under the order-sensitive v1 digest refuse recovery binding
/// checks and hold, rather than silently matching a different manifest.
#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
fn manifest_digest(manifest: &Manifest) -> [u8; 32] {
    fn sorted_subdigests(items: impl Iterator<Item = [u8; 32]>) -> Vec<[u8; 32]> {
        let mut digests: Vec<[u8; 32]> = items.collect();
        digests.sort_unstable();
        digests
    }
    fn hash_sorted(hasher: &mut Sha256, digests: &[[u8; 32]]) {
        hasher.update((digests.len() as u64).to_le_bytes());
        for digest in digests {
            hasher.update(digest);
        }
    }

    let mut hasher = Sha256::new();
    hasher.update(MANIFEST_DOMAIN);
    hasher.update(manifest.schema_version.to_le_bytes());
    hash_sorted(
        &mut hasher,
        &sorted_subdigests(manifest.records.iter().map(|record| {
            let mut item = Sha256::new();
            item.update(b"record\0");
            hash_bytes(&mut item, record.id.as_bytes());
            item.update([role_tag(record.role)]);
            match &record.bytes {
                ByteClaim::Observed(identity) => {
                    item.update([1]);
                    hash_bytes(&mut item, identity.object_id.as_bytes());
                    hash_bytes(&mut item, identity.sha256.as_bytes());
                    item.update(identity.length.to_le_bytes());
                }
                ByteClaim::Unknown => item.update([2]),
                ByteClaim::NotApplicable {
                    scope,
                    evidence_ref,
                } => {
                    item.update([3, role_tag(*scope)]);
                    hash_bytes(&mut item, evidence_ref.as_bytes());
                }
            }
            match &record.destination {
                Some(destination) => {
                    item.update([1]);
                    match &destination.root {
                        RootClaim::ApprovedSymbol(symbol) => {
                            item.update([1]);
                            hash_bytes(&mut item, symbol.as_bytes());
                        }
                        RootClaim::Unknown => item.update([2]),
                        RootClaim::Unsupported => item.update([3]),
                    }
                    hash_bytes(&mut item, destination.path.as_bytes());
                    hash_bytes(&mut item, destination.evidence_ref.as_bytes());
                }
                None => item.update([0]),
            }
            hash_optional_string(&mut item, record.byte_evidence_ref.as_deref());
            item.finalize().into()
        })),
    );
    hash_sorted(
        &mut hasher,
        &sorted_subdigests(manifest.relations.iter().map(|relation| {
            let mut item = Sha256::new();
            item.update(b"relation\0");
            item.update([relation_tag(relation.kind)]);
            hash_bytes(&mut item, relation.from.as_bytes());
            match &relation.to {
                RelationTarget::Record(id) => {
                    item.update([1]);
                    hash_bytes(&mut item, id.as_bytes());
                }
                RelationTarget::Unknown => item.update([2]),
                RelationTarget::NotApplicable {
                    scope,
                    evidence_ref,
                } => {
                    item.update([3, role_tag(*scope)]);
                    hash_bytes(&mut item, evidence_ref.as_bytes());
                }
            }
            hash_optional_string(&mut item, relation.evidence_ref.as_deref());
            item.update([match relation.coverage_scope {
                None => 0,
                Some(CoverageScope::SpecificComponent) => 1,
                Some(CoverageScope::BroadProduct) => 2,
            }]);
            item.finalize().into()
        })),
    );
    hash_sorted(
        &mut hasher,
        &sorted_subdigests(manifest.obligations.iter().map(|obligation| {
            let mut item = Sha256::new();
            item.update(b"obligation\0");
            hash_bytes(&mut item, obligation.subject.as_bytes());
            item.update([obligation_tag(obligation.kind)]);
            match &obligation.applicability {
                Applicability::Required => item.update([1]),
                Applicability::Unknown => item.update([2]),
                Applicability::NotApplicable {
                    scope,
                    evidence_ref,
                } => {
                    item.update([3, role_tag(*scope)]);
                    hash_bytes(&mut item, evidence_ref.as_bytes());
                }
            }
            item.finalize().into()
        })),
    );
    hasher.finalize().into()
}

#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
fn hash_optional_string(hasher: &mut Sha256, value: Option<&str>) {
    match value {
        Some(value) => {
            hasher.update([1]);
            hash_bytes(hasher, value.as_bytes());
        }
        None => hasher.update([0]),
    }
}

#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
fn hash_bytes(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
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

#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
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

#[cfg(any(
    test,
    feature = "manifest-inputs",
    all(
        windows,
        any(
            feature = "protected-transaction-storage",
            feature = "protected-image-staging"
        )
    )
))]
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

    #[test]
    fn r1_recovery_history_identifies_health_confirmed_before_commit() {
        let dir = TestDir::new();
        let attempt = attempt(101);
        let mut writer = create(&dir, attempt);
        for operation in [
            Operation::StageImage,
            Operation::AcquireStartBarrier,
            Operation::StopOldOwner,
            Operation::SwitchImage,
            Operation::RestoreStartMode,
            Operation::RequestServiceStart,
            Operation::CheckServiceHealth,
        ] {
            let receipt = writer.record_intent(operation).unwrap();
            writer
                .record_result(receipt, OperationResult::Confirmed)
                .unwrap();
        }
        drop(writer);

        let history = Journal::inspect_history(dir.file()).unwrap();
        assert_eq!(
            history.snapshot.recovery,
            RecoveryStatus::RecordedConfirmations
        );
        assert_eq!(history.entries.len(), 14);
        assert_eq!(
            history.entries[12],
            JournalEntry::Intent {
                sequence: 13,
                operation: Operation::CheckServiceHealth
            }
        );
        assert_eq!(
            history.entries[13],
            JournalEntry::Result {
                sequence: 14,
                operation: Operation::CheckServiceHealth,
                result: OperationResult::Confirmed
            }
        );
        let manifest = scoped_manifest();
        let mut recovery =
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(attempt)).unwrap();
        recovery
            .begin_recovery(RecoveryAction::ConfirmNewImage)
            .unwrap();
        recovery
            .finish_recovery(RecoveryAction::ConfirmNewImage, OperationResult::Confirmed)
            .unwrap();
        assert_eq!(
            recovery.history().snapshot.recovery,
            RecoveryStatus::RecoveredNewImage
        );
        drop(recovery);
        assert_eq!(
            Journal::inspect(dir.file()).unwrap().recovery,
            RecoveryStatus::RecoveredNewImage
        );
    }

    #[test]
    fn r2_recovery_history_identifies_commit_as_terminal_without_replay() {
        let dir = TestDir::new();
        let attempt = attempt(102);
        let mut writer = create(&dir, attempt);
        for operation in [
            Operation::StageImage,
            Operation::AcquireStartBarrier,
            Operation::StopOldOwner,
            Operation::SwitchImage,
            Operation::RestoreStartMode,
            Operation::RequestServiceStart,
            Operation::CheckServiceHealth,
            Operation::CommitImage,
        ] {
            let receipt = writer.record_intent(operation).unwrap();
            writer
                .record_result(receipt, OperationResult::Confirmed)
                .unwrap();
        }
        drop(writer);

        let history = Journal::inspect_history(dir.file()).unwrap();
        assert_eq!(
            history.snapshot.recovery,
            RecoveryStatus::RecordedConfirmations
        );
        assert_eq!(history.entries.len(), 16);
        assert_eq!(
            history.entries[14],
            JournalEntry::Intent {
                sequence: 15,
                operation: Operation::CommitImage
            }
        );
        assert_eq!(
            history.entries[15],
            JournalEntry::Result {
                sequence: 16,
                operation: Operation::CommitImage,
                result: OperationResult::Confirmed
            }
        );
        let manifest = scoped_manifest();
        let mut recovery =
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(attempt)).unwrap();
        assert_eq!(
            recovery.begin_recovery(RecoveryAction::ConfirmNewImage),
            Err(JournalError::InvalidTransition)
        );
        assert_eq!(
            recovery.history().snapshot.record_count,
            history.snapshot.record_count
        );
        drop(recovery);
        assert_eq!(
            Journal::inspect(dir.file()).unwrap().record_count,
            history.snapshot.record_count
        );
    }

    #[test]
    fn r4_recovery_suffix_cannot_confirm_without_health_history() {
        let dir = TestDir::new();
        let attempt = attempt(103);
        let mut writer = create(&dir, attempt);
        let stage = writer.record_intent(Operation::StageImage).unwrap();
        writer
            .record_result(stage, OperationResult::Confirmed)
            .unwrap();
        let binding = writer.manifest_binding;
        let previous_digest = writer.previous_digest;
        drop(writer);

        let recovery_intent = encode_recovery_record(
            3,
            attempt,
            binding,
            Event::RecoveryIntent(RecoveryAction::ConfirmNewImage),
            previous_digest,
        )
        .unwrap();
        OpenOptions::new()
            .append(true)
            .open(dir.file())
            .unwrap()
            .write_all(&recovery_intent)
            .unwrap();
        assert_eq!(
            Journal::inspect_history(dir.file()).err(),
            Some(JournalError::Corrupt)
        );
    }

    #[test]
    fn r3_interrupted_old_image_recovery_resumes_without_a_second_intent() {
        let dir = TestDir::new();
        let attempt = attempt(104);
        let mut writer = create(&dir, attempt);
        for operation in [
            Operation::StageImage,
            Operation::AcquireStartBarrier,
            Operation::StopOldOwner,
            Operation::SwitchImage,
            Operation::RestoreStartMode,
            Operation::RequestServiceStart,
        ] {
            let receipt = writer.record_intent(operation).unwrap();
            let result = if operation == Operation::RequestServiceStart {
                OperationResult::Failed
            } else {
                OperationResult::Confirmed
            };
            assert_eq!(
                writer.record_result(receipt, result),
                if result == OperationResult::Failed {
                    Err(JournalError::UnknownOutcome)
                } else {
                    Ok(())
                }
            );
        }
        drop(writer);

        let manifest = scoped_manifest();
        let mut recovery =
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(attempt)).unwrap();
        recovery
            .begin_recovery(RecoveryAction::RestoreOldImagePreservingData)
            .unwrap();
        assert_eq!(
            recovery.history().snapshot.recovery,
            RecoveryStatus::PendingIntent
        );
        drop(recovery);

        let mut resumed =
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(attempt)).unwrap();
        resumed
            .finish_recovery(
                RecoveryAction::RestoreOldImagePreservingData,
                OperationResult::Confirmed,
            )
            .unwrap();
        assert_eq!(
            resumed.history().snapshot.recovery,
            RecoveryStatus::OldImageRestoredAwaitingStart
        );
        resumed
            .begin_recovery(RecoveryAction::FinalizeRestoredOldImageStart)
            .unwrap();
        assert_eq!(
            resumed.history().snapshot.recovery,
            RecoveryStatus::PendingIntent
        );
        drop(resumed);

        let mut finalizing =
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(attempt)).unwrap();
        let reopened = finalizing.history();
        assert!(reopened.entries.iter().any(|entry| matches!(
            entry,
            JournalEntry::RecoveryResult {
                action: RecoveryAction::RestoreOldImagePreservingData,
                result: OperationResult::Confirmed,
                ..
            }
        )));
        assert!(reopened.entries.iter().any(|entry| matches!(
            entry,
            JournalEntry::RecoveryIntent {
                action: RecoveryAction::FinalizeRestoredOldImageStart,
                ..
            }
        )));
        assert_eq!(reopened.snapshot.recovery, RecoveryStatus::PendingIntent);
        finalizing
            .finish_recovery(
                RecoveryAction::FinalizeRestoredOldImageStart,
                OperationResult::Confirmed,
            )
            .unwrap();
        assert_eq!(
            finalizing.history().snapshot.recovery,
            RecoveryStatus::RecoveredOldImage
        );
        let records = finalizing.history().snapshot.record_count;
        assert_eq!(
            finalizing.begin_recovery(RecoveryAction::RestoreOldImagePreservingData),
            Err(JournalError::InvalidTransition)
        );
        assert_eq!(finalizing.history().snapshot.record_count, records);
        drop(finalizing);
        assert_eq!(
            Journal::inspect(dir.file()).unwrap().recovery,
            RecoveryStatus::RecoveredOldImage
        );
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

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn recovery_journal_bindings_keep_old_and_new_images_on_the_same_attempt() {
        let id = attempt(91);
        let mut manifest = scoped_manifest();
        let old_installed = manifest
            .records
            .iter()
            .find(|record| record.id == "old-installed")
            .unwrap()
            .clone();
        manifest
            .records
            .iter_mut()
            .find(|record| record.id == "old-package")
            .unwrap()
            .bytes = old_installed.bytes.clone();
        let new_installed = manifest
            .records
            .iter()
            .find(|record| record.id == "new-installed")
            .unwrap()
            .clone();
        manifest
            .records
            .iter_mut()
            .find(|record| record.id == "new-package")
            .unwrap()
            .bytes = new_installed.bytes.clone();

        let old_destination = manifest
            .records
            .iter_mut()
            .find(|record| record.id == "old-installed")
            .unwrap()
            .destination
            .as_mut()
            .unwrap();
        old_destination.root = RootClaim::ApprovedSymbol("ProgramFilesNextfo".into());
        old_destination.path = "nextfo-cli.exe".into();

        let (new_sha, new_length) = observed_identity(&new_installed).unwrap();
        let generation = "15337f906e00ced945ec8ff7981e94886820ae086e55e6ceae84bbec682837c2";
        let new_destination = manifest
            .records
            .iter_mut()
            .find(|record| record.id == "new-installed")
            .unwrap()
            .destination
            .as_mut()
            .unwrap();
        new_destination.root = RootClaim::ApprovedSymbol("ProgramFilesNextfo".into());
        new_destination.path = format!("images/{generation}/nextfo-cli.exe");
        assert_eq!(validate(&manifest).verdict, Verdict::ContractConsistent);

        let dir = TestDir::new();
        let mut writer = Journal::create(dir.file(), &manifest, scope(id)).unwrap();
        let receipt = writer.record_intent(Operation::StageImage).unwrap();
        writer
            .record_result(receipt, OperationResult::Confirmed)
            .unwrap();
        drop(writer);

        let recovery =
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(id)).unwrap();
        let old = recovery
            .old_service_image_binding(&manifest, &scope(id))
            .unwrap();
        let new = recovery
            .service_image_binding(&manifest, &scope(id))
            .unwrap();
        assert_eq!(old.sha256, observed_identity(&old_installed).unwrap().0);
        assert_eq!(old.length, observed_identity(&old_installed).unwrap().1);
        assert_eq!(old.destination_path, "nextfo-cli.exe");
        assert_eq!(new.sha256, new_sha);
        assert_eq!(new.length, new_length);
        assert_eq!(new.generation, generation);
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
            // I-5: a torn first frame has no durable intent and reports
            // empty; it still produces no writer or history.
            (
                original[..RECORD_BYTES - 1].to_vec(),
                JournalError::EmptyJournal,
            ),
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
    fn manifest_binding_is_insensitive_to_field_order() {
        // I-17: recovery re-supplying the same manifest with records,
        // relations, or obligations in another order must bind identically;
        // any content change must not.
        let attempt = attempt(17);
        let manifest = scoped_manifest();
        let binding = validate_scope(&manifest, &scope(attempt)).unwrap();

        let mut shuffled = scoped_manifest();
        shuffled.records.reverse();
        shuffled.relations.reverse();
        shuffled.obligations.reverse();
        assert_eq!(validate_scope(&shuffled, &scope(attempt)).unwrap(), binding);

        let mut changed = scoped_manifest();
        changed.records[0].id = "renamed-record".into();
        assert_ne!(manifest_digest(&changed), manifest_digest(&manifest));
        let mut duplicated = scoped_manifest();
        let extra = scoped_manifest().obligations.into_iter().next().unwrap();
        duplicated.obligations.push(extra);
        assert_ne!(manifest_digest(&duplicated), manifest_digest(&manifest));
    }

    #[test]
    fn v1_journal_is_inspection_only_and_recovery_refuses_it() {
        // I-14: a V1 journal with the correct manifest binding and attempt
        // still cannot enter recovery; recovery records (V3) are appended
        // only to V2/V3 journals. A V1 interrupted transaction can only
        // hold for manual adjudication.
        let dir = TestDir::new();
        let attempt = attempt(14);
        let manifest = scoped_manifest();
        let binding = validate_scope(&manifest, &scope(attempt)).unwrap();
        let intent = encode_record_for(
            JournalFormat::V1,
            1,
            attempt,
            binding,
            Event::Intent(Operation::StopOldOwner),
            ZERO_DIGEST,
        )
        .unwrap();
        let result = encode_record_for(
            JournalFormat::V1,
            2,
            attempt,
            binding,
            Event::Result(Operation::StopOldOwner, OperationResult::Confirmed),
            frame_digest(&intent),
        )
        .unwrap();
        let mut bytes = intent;
        bytes.extend_from_slice(&result);
        fs::write(dir.file(), &bytes).unwrap();

        assert_eq!(Journal::inspect(dir.file()).unwrap().record_count, 2);
        assert_eq!(
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(attempt)).err(),
            Some(JournalError::InvalidScope)
        );
        assert_eq!(fs::read(dir.file()).unwrap(), bytes);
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
        // I-17: field order alone must not change the binding.
        let second_dir = TestDir::new();
        let mut reordered_manifest = scoped_manifest();
        reordered_manifest.obligations.reverse();
        reordered_manifest.records.reverse();
        let mut second =
            Journal::create(second_dir.file(), &reordered_manifest, scope(attempt(17))).unwrap();
        second.record_intent(Operation::StopOldOwner).unwrap();
        drop(second);
        let second_digest = Journal::inspect(second_dir.file())
            .unwrap()
            .manifest_binding;
        assert_ne!(first_digest, ZERO_DIGEST);
        assert_eq!(first_digest, second_digest);
        // Content change still changes the digest.
        let mut changed_manifest = scoped_manifest();
        changed_manifest.records[0].id = "renamed-record".into();
        assert_ne!(
            manifest_digest(&changed_manifest),
            manifest_digest(&scoped_manifest())
        );
    }

    #[test]
    fn i5_torn_partial_tail_is_ignored_and_truncated_before_recovery_append() {
        let dir = TestDir::new();
        let attempt = attempt(201);
        let mut writer = create(&dir, attempt);
        for operation in [
            Operation::StageImage,
            Operation::AcquireStartBarrier,
            Operation::StopOldOwner,
            Operation::SwitchImage,
            Operation::RestoreStartMode,
            Operation::RequestServiceStart,
            Operation::CheckServiceHealth,
        ] {
            let receipt = writer.record_intent(operation).unwrap();
            writer
                .record_result(receipt, OperationResult::Confirmed)
                .unwrap();
        }
        drop(writer);
        let complete_len = fs::metadata(dir.file()).unwrap().len();
        // Simulate a power loss part-way through appending the next frame.
        OpenOptions::new()
            .append(true)
            .open(dir.file())
            .unwrap()
            .write_all(&[0xA5; 61])
            .unwrap();
        let history = Journal::inspect_history(dir.file()).unwrap();
        assert_eq!(history.entries.len(), 14);
        assert_eq!(history.snapshot.record_count, 14);

        let manifest = scoped_manifest();
        let mut recovery =
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(attempt)).unwrap();
        assert_eq!(fs::metadata(dir.file()).unwrap().len(), complete_len);
        recovery
            .begin_recovery(RecoveryAction::ConfirmNewImage)
            .unwrap();
        recovery
            .finish_recovery(RecoveryAction::ConfirmNewImage, OperationResult::Confirmed)
            .unwrap();
        drop(recovery);
        assert_eq!(
            Journal::inspect(dir.file()).unwrap().recovery,
            RecoveryStatus::RecoveredNewImage
        );
    }

    #[test]
    fn i5_torn_result_leaves_intent_pending_and_complete_corrupt_frame_still_refused() {
        let dir = TestDir::new();
        let mut writer = create(&dir, attempt(202));
        let receipt = writer.record_intent(Operation::StageImage).unwrap();
        writer
            .record_result(receipt, OperationResult::Confirmed)
            .unwrap();
        drop(writer);
        // Tear the result frame: keep only part of it.
        let file = OpenOptions::new().write(true).open(dir.file()).unwrap();
        file.set_len((RECORD_BYTES + 40) as u64).unwrap();
        drop(file);
        let history = Journal::inspect_history(dir.file()).unwrap();
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.snapshot.recovery, RecoveryStatus::PendingIntent);

        // A complete frame with a broken hash chain is corruption, not a
        // torn append, and must still be refused.
        let dir = TestDir::new();
        let mut writer = create(&dir, attempt(203));
        writer.record_intent(Operation::StageImage).unwrap();
        drop(writer);
        let mut bytes = fs::read(dir.file()).unwrap();
        bytes[80] ^= 0xFF;
        fs::write(dir.file(), bytes).unwrap();
        assert_eq!(
            Journal::inspect_history(dir.file()).err(),
            Some(JournalError::Corrupt)
        );

        // Only a torn first frame: no durable intent, reported empty.
        let dir = TestDir::new();
        fs::write(dir.file(), [0xA5; 50]).unwrap();
        assert_eq!(
            Journal::inspect_history(dir.file()).err(),
            Some(JournalError::EmptyJournal)
        );
    }

    #[test]
    fn i2_pre_switch_prefixes_allow_only_pre_switch_recovery() {
        // Barrier confirmed, owner stop unknown: pre-switch recovery allowed,
        // image-switch recoveries are not.
        let dir = TestDir::new();
        let attempt_id = attempt(211);
        let mut writer = create(&dir, attempt_id);
        for (operation, result) in [
            (Operation::StageImage, OperationResult::Confirmed),
            (Operation::AcquireStartBarrier, OperationResult::Confirmed),
            (Operation::StopOldOwner, OperationResult::Unknown),
        ] {
            let receipt = writer.record_intent(operation).unwrap();
            if result == OperationResult::Unknown {
                // Non-confirmed results are durably held and reported unknown.
                assert_eq!(
                    writer.record_result(receipt, result),
                    Err(JournalError::UnknownOutcome)
                );
            } else {
                writer.record_result(receipt, result).unwrap();
            }
        }
        drop(writer);
        let history = Journal::inspect_history(dir.file()).unwrap();
        assert!(history.validated_recovery_checkpoint().is_some());
        assert!(history.allows_recovery_action(RecoveryAction::RestorePreSwitchStartMode));
        assert!(!history.allows_recovery_action(RecoveryAction::RestoreOldImagePreservingData));
        assert!(!history.allows_recovery_action(RecoveryAction::ConfirmNewImage));
        let manifest = scoped_manifest();
        let mut recovery =
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(attempt_id)).unwrap();
        recovery
            .begin_recovery(RecoveryAction::RestorePreSwitchStartMode)
            .unwrap();
        recovery
            .finish_recovery(
                RecoveryAction::RestorePreSwitchStartMode,
                OperationResult::Confirmed,
            )
            .unwrap();
        assert_eq!(
            recovery.history().snapshot.recovery,
            RecoveryStatus::RecoveredOldImage
        );

        // Legacy barrier-only history (no stage step) is also recoverable.
        let dir = TestDir::new();
        let mut writer = create(&dir, attempt(212));
        let receipt = writer
            .record_intent(Operation::AcquireStartBarrier)
            .unwrap();
        writer
            .record_result(receipt, OperationResult::Confirmed)
            .unwrap();
        drop(writer);
        let history = Journal::inspect_history(dir.file()).unwrap();
        assert!(history.allows_recovery_action(RecoveryAction::RestorePreSwitchStartMode));

        // Stage failure before any barrier: no service effect to undo, and
        // no pre-switch recovery is offered.
        let dir = TestDir::new();
        let mut writer = create(&dir, attempt(213));
        let receipt = writer.record_intent(Operation::StageImage).unwrap();
        assert_eq!(
            writer.record_result(receipt, OperationResult::Failed),
            Err(JournalError::UnknownOutcome)
        );
        drop(writer);
        let history = Journal::inspect_history(dir.file()).unwrap();
        assert!(history.validated_recovery_checkpoint().is_some());
        assert!(!history.allows_recovery_action(RecoveryAction::RestorePreSwitchStartMode));

        // Once a switch intent exists the image may already be new:
        // pre-switch recovery must never be offered.
        let dir = TestDir::new();
        let mut writer = create(&dir, attempt(214));
        for operation in [
            Operation::StageImage,
            Operation::AcquireStartBarrier,
            Operation::StopOldOwner,
        ] {
            let receipt = writer.record_intent(operation).unwrap();
            writer
                .record_result(receipt, OperationResult::Confirmed)
                .unwrap();
        }
        writer.record_intent(Operation::SwitchImage).unwrap();
        drop(writer);
        let history = Journal::inspect_history(dir.file()).unwrap();
        assert!(!history.allows_recovery_action(RecoveryAction::RestorePreSwitchStartMode));
        assert!(history.allows_recovery_action(RecoveryAction::RestoreOldImagePreservingData));
    }

    #[test]
    fn i3_failed_or_unknown_recovery_can_retry_or_be_superseded() {
        // Health confirmed, confirmation recorded Failed, then superseded by
        // old-image restore in the same writer session.
        let dir = TestDir::new();
        let attempt_id = attempt(221);
        let mut writer = create(&dir, attempt_id);
        for operation in [
            Operation::StageImage,
            Operation::AcquireStartBarrier,
            Operation::StopOldOwner,
            Operation::SwitchImage,
            Operation::RestoreStartMode,
            Operation::RequestServiceStart,
            Operation::CheckServiceHealth,
        ] {
            let receipt = writer.record_intent(operation).unwrap();
            writer
                .record_result(receipt, OperationResult::Confirmed)
                .unwrap();
        }
        drop(writer);
        let manifest = scoped_manifest();
        let mut recovery =
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(attempt_id)).unwrap();
        recovery
            .begin_recovery(RecoveryAction::ConfirmNewImage)
            .unwrap();
        recovery
            .finish_recovery(RecoveryAction::ConfirmNewImage, OperationResult::Failed)
            .unwrap();
        recovery
            .begin_recovery(RecoveryAction::RestoreOldImagePreservingData)
            .unwrap();
        // Unknown holds this writer; retry requires reopening.
        assert_eq!(
            recovery.finish_recovery(
                RecoveryAction::RestoreOldImagePreservingData,
                OperationResult::Unknown
            ),
            Err(JournalError::UnknownOutcome)
        );
        drop(recovery);
        let mut reopened =
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(attempt_id)).unwrap();
        reopened
            .begin_recovery(RecoveryAction::RestoreOldImagePreservingData)
            .unwrap();
        reopened
            .finish_recovery(
                RecoveryAction::RestoreOldImagePreservingData,
                OperationResult::Confirmed,
            )
            .unwrap();
        reopened
            .begin_recovery(RecoveryAction::FinalizeRestoredOldImageStart)
            .unwrap();
        assert_eq!(
            reopened.finish_recovery(
                RecoveryAction::FinalizeRestoredOldImageStart,
                OperationResult::Unknown
            ),
            Err(JournalError::UnknownOutcome)
        );
        drop(reopened);
        let mut finalizing =
            RecoveryJournal::from_existing_path(dir.file(), &manifest, scope(attempt_id)).unwrap();
        finalizing
            .begin_recovery(RecoveryAction::FinalizeRestoredOldImageStart)
            .unwrap();
        finalizing
            .finish_recovery(
                RecoveryAction::FinalizeRestoredOldImageStart,
                OperationResult::Confirmed,
            )
            .unwrap();
        assert_eq!(
            finalizing.history().snapshot.recovery,
            RecoveryStatus::RecoveredOldImage
        );
        // A confirmed terminal recovery allows nothing further.
        assert_eq!(
            finalizing.begin_recovery(RecoveryAction::RestoreOldImagePreservingData),
            Err(JournalError::InvalidTransition)
        );
        drop(finalizing);
        assert_eq!(
            Journal::inspect(dir.file()).unwrap().recovery,
            RecoveryStatus::RecoveredOldImage
        );
    }

    #[test]
    fn i1_close_out_only_for_terminal_histories() {
        fn history_of(
            operations: &[(Operation, OperationResult)],
            recovery: &[(RecoveryAction, Option<OperationResult>)],
        ) -> JournalHistory {
            let mut entries = Vec::new();
            let mut sequence = 1;
            for (operation, result) in operations {
                entries.push(JournalEntry::Intent {
                    sequence,
                    operation: *operation,
                });
                sequence += 1;
                entries.push(JournalEntry::Result {
                    sequence,
                    operation: *operation,
                    result: *result,
                });
                sequence += 1;
            }
            for (action, result) in recovery {
                entries.push(JournalEntry::RecoveryIntent {
                    sequence,
                    action: *action,
                });
                sequence += 1;
                if let Some(result) = result {
                    entries.push(JournalEntry::RecoveryResult {
                        sequence,
                        action: *action,
                        result: *result,
                    });
                    sequence += 1;
                }
            }
            JournalHistory {
                snapshot: JournalSnapshot {
                    record_count: entries.len() as u64,
                    manifest_binding: [7; 32],
                    recovery: RecoveryStatus::RecordedConfirmations,
                },
                entries,
            }
        }
        use Operation as Op;
        use OperationResult as R;
        let full = [
            (Op::StageImage, R::Confirmed),
            (Op::AcquireStartBarrier, R::Confirmed),
            (Op::StopOldOwner, R::Confirmed),
            (Op::SwitchImage, R::Confirmed),
            (Op::RestoreStartMode, R::Confirmed),
            (Op::RequestServiceStart, R::Confirmed),
            (Op::CheckServiceHealth, R::Confirmed),
            (Op::CommitImage, R::Confirmed),
        ];
        assert_eq!(
            history_of(&full, &[]).close_out(),
            Some(TransactionCloseOut::CommittedNewImage)
        );
        assert_eq!(
            history_of(
                &full[..7],
                &[(RecoveryAction::ConfirmNewImage, Some(R::Confirmed))]
            )
            .close_out(),
            Some(TransactionCloseOut::RecoveredNewImage)
        );
        assert_eq!(
            history_of(
                &full[..5],
                &[
                    (
                        RecoveryAction::RestoreOldImagePreservingData,
                        Some(R::Confirmed)
                    ),
                    (
                        RecoveryAction::FinalizeRestoredOldImageStart,
                        Some(R::Confirmed)
                    ),
                ]
            )
            .close_out(),
            Some(TransactionCloseOut::RecoveredOldImage)
        );
        // Awaiting finalize: evidence still needed.
        assert_eq!(
            history_of(
                &full[..5],
                &[(
                    RecoveryAction::RestoreOldImagePreservingData,
                    Some(R::Confirmed)
                )]
            )
            .close_out(),
            None
        );
        // Barrier taken, not recovered: evidence still needed.
        assert_eq!(history_of(&full[..2], &[]).close_out(), None);
        // Pre-switch recovery confirmed: terminal abort.
        assert_eq!(
            history_of(
                &full[..3],
                &[(
                    RecoveryAction::RestorePreSwitchStartMode,
                    Some(R::Confirmed)
                )]
            )
            .close_out(),
            Some(TransactionCloseOut::AbortedBeforeSwitch)
        );
        // Stage-only histories never touched the service.
        assert_eq!(
            history_of(&[(Op::StageImage, R::Failed)], &[]).close_out(),
            Some(TransactionCloseOut::AbortedBeforeSwitch)
        );
        assert_eq!(
            history_of(&[(Op::StageImage, R::Confirmed)], &[]).close_out(),
            Some(TransactionCloseOut::AbortedBeforeSwitch)
        );
        // Unknown recovery outcome: held.
        assert_eq!(
            history_of(
                &full[..7],
                &[(RecoveryAction::ConfirmNewImage, Some(R::Unknown))]
            )
            .close_out(),
            None
        );
    }

    #[test]
    fn i6_unauthenticated_manifest_is_refused() {
        assert_eq!(
            ManifestAuthentication::Unauthenticated.require(),
            Err(JournalError::ManifestUnauthenticated)
        );
        assert_eq!(
            ManifestAuthentication::HostVerifiedPackageSignature.require(),
            Ok(())
        );
    }
}
