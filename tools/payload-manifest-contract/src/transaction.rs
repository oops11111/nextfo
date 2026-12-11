//! A synthetic, in-memory upgrade decision model.
//!
//! This module exercises intent ordering and recovery decisions only. It does
//! not persist state, inspect or modify files, contact SCM, stop a real owner,
//! switch an image, or establish product/release acceptance. All observations
//! are explicitly synthetic and tied to one in-memory attempt.

use std::sync::Arc;

use crate::{validate, ByteClaim, Manifest, Record, RelationKind, RelationTarget, Role, Verdict};

const OLD_PACKAGE: &str = "synthetic-old-package";
const NEW_PACKAGE: &str = "synthetic-new-package";
const OLD_IMAGE: &str = "synthetic-old-image";
const NEW_IMAGE: &str = "synthetic-new-image";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    BeginSyntheticAttempt,
    RequestStopOldOwner,
    WaitForOldOwner,
    OwnerTerminalObserved,
    RequestImageSwitch,
    RequestCommit,
    RequestRestoreOldImagePreservingData,
    Hold(HoldReason),
    SyntheticSwitchRecorded,
    SyntheticHealthPassed,
    SyntheticCompensationEligible,
    SyntheticCommitted,
    SyntheticCompensated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldReason {
    InvalidManifest,
    InvalidSyntheticScope,
    UnknownOwner,
    UnknownSideEffect,
    HealthUnknown,
    CompatibilityUnknown,
    RecoveryUncertain,
    WrongAttempt,
    InvalidTransition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrepareError {
    ManifestNotConsistent,
    SyntheticScopeInvalid,
    RecoveryUncertain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryObservation {
    FreshSyntheticAttempt,
    MissingJournal,
    PendingIntent,
    PriorAttemptConfirmed,
    CorruptJournal,
    UnsupportedSchema,
    Unknown,
}

/// Classifies recovery inputs without reconstructing or replaying a transaction.
/// Only an explicitly new synthetic attempt can start; every restart-like or
/// uncertain condition remains held for review.
pub fn recovery_decision(observation: RecoveryObservation) -> Decision {
    match observation {
        RecoveryObservation::FreshSyntheticAttempt => Decision::BeginSyntheticAttempt,
        RecoveryObservation::MissingJournal
        | RecoveryObservation::PendingIntent
        | RecoveryObservation::PriorAttemptConfirmed
        | RecoveryObservation::CorruptJournal
        | RecoveryObservation::UnsupportedSchema
        | RecoveryObservation::Unknown => Decision::Hold(HoldReason::RecoveryUncertain),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Prepared,
    StopIntent,
    OwnerTerminal,
    SwitchIntent,
    SwitchConfirmed,
    CommitReady,
    CommitIntent,
    Committed,
    CompensationReady,
    RestoreIntent,
    Compensated,
    Hold(HoldReason),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OwnerResult {
    Running,
    Terminal,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SwitchResult {
    Confirmed,
    Failed,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CheckResult {
    Healthy,
    Failed,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Compatibility {
    KnownCompatible,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirmation {
    Confirmed,
    Failed,
    Unknown,
}

/// Opaque evidence produced by this synthetic model; it cannot be transferred
/// between transaction attempts and carries no caller-provided strings.
pub struct SyntheticObservation {
    attempt: Arc<AttemptToken>,
    kind: ObservationKind,
}

struct AttemptToken {
    _unique_allocation: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObservationKind {
    Owner(OwnerResult),
    Switch(SwitchResult),
    Health(CheckResult, Compatibility),
    Commit(Confirmation),
    Restore(Confirmation),
}

/// State is private so callers cannot fabricate a completed phase or import a
/// snapshot from another attempt. This is an in-memory model, not a journal.
pub struct Transaction {
    attempt: Arc<AttemptToken>,
    phase: Phase,
}

impl Transaction {
    /// Validate the manifest internally and bind it to this module's fixed
    /// synthetic old/new package and installed-image records. No input record,
    /// path, or identifier is retained or rendered by the transaction.
    pub fn prepare(
        manifest: &Manifest,
        recovery: RecoveryObservation,
    ) -> Result<Self, PrepareError> {
        if recovery_decision(recovery) != Decision::BeginSyntheticAttempt {
            return Err(PrepareError::RecoveryUncertain);
        }
        if validate(manifest).verdict != Verdict::ContractConsistent {
            return Err(PrepareError::ManifestNotConsistent);
        }
        if !valid_scope(manifest) {
            return Err(PrepareError::SyntheticScopeInvalid);
        }
        Ok(Self {
            attempt: Arc::new(AttemptToken {
                _unique_allocation: 0,
            }),
            phase: Phase::Prepared,
        })
    }

    /// Records stop intent before returning the single stop request. Subsequent
    /// calls only wait; they never issue a second stop for an unknown outcome.
    pub fn request_stop(&mut self) -> Decision {
        match self.phase {
            Phase::Prepared => {
                self.phase = Phase::StopIntent;
                Decision::RequestStopOldOwner
            }
            Phase::StopIntent => Decision::WaitForOldOwner,
            Phase::OwnerTerminal => self.hold(HoldReason::InvalidTransition),
            Phase::Hold(reason) => Decision::Hold(reason),
            _ => self.hold(HoldReason::InvalidTransition),
        }
    }

    pub fn synthetic_owner_observation(
        &self,
        result: SyntheticOwnerResult,
    ) -> Option<SyntheticObservation> {
        (self.phase == Phase::StopIntent).then_some(SyntheticObservation {
            attempt: Arc::clone(&self.attempt),
            kind: ObservationKind::Owner(match result {
                SyntheticOwnerResult::Running => OwnerResult::Running,
                SyntheticOwnerResult::Terminal => OwnerResult::Terminal,
                SyntheticOwnerResult::Unknown => OwnerResult::Unknown,
            }),
        })
    }

    pub fn observe_owner(&mut self, observation: SyntheticObservation) -> Decision {
        if !self.accepts(&observation, Phase::StopIntent) {
            return self.hold(HoldReason::WrongAttempt);
        }
        match observation.kind {
            ObservationKind::Owner(OwnerResult::Running) => Decision::WaitForOldOwner,
            ObservationKind::Owner(OwnerResult::Terminal) => {
                self.phase = Phase::OwnerTerminal;
                Decision::OwnerTerminalObserved
            }
            ObservationKind::Owner(OwnerResult::Unknown) => self.hold(HoldReason::UnknownOwner),
            _ => self.hold(HoldReason::InvalidTransition),
        }
    }

    /// The first call after a terminal owner observation records switch intent.
    /// Re-entry at that intent holds instead of repeating an unknown switch.
    pub fn request_switch(&mut self) -> Decision {
        match self.phase {
            Phase::OwnerTerminal => {
                self.phase = Phase::SwitchIntent;
                Decision::RequestImageSwitch
            }
            Phase::SwitchIntent => self.hold(HoldReason::UnknownSideEffect),
            Phase::Hold(reason) => Decision::Hold(reason),
            _ => self.hold(HoldReason::InvalidTransition),
        }
    }

    pub fn synthetic_switch_observation(
        &self,
        result: SyntheticSwitchResult,
    ) -> Option<SyntheticObservation> {
        (self.phase == Phase::SwitchIntent).then_some(SyntheticObservation {
            attempt: Arc::clone(&self.attempt),
            kind: ObservationKind::Switch(match result {
                SyntheticSwitchResult::Confirmed => SwitchResult::Confirmed,
                SyntheticSwitchResult::Failed => SwitchResult::Failed,
                SyntheticSwitchResult::Unknown => SwitchResult::Unknown,
            }),
        })
    }

    pub fn observe_switch(&mut self, observation: SyntheticObservation) -> Decision {
        if !self.accepts(&observation, Phase::SwitchIntent) {
            return self.hold(HoldReason::WrongAttempt);
        }
        match observation.kind {
            ObservationKind::Switch(SwitchResult::Confirmed) => {
                self.phase = Phase::SwitchConfirmed;
                Decision::SyntheticSwitchRecorded
            }
            ObservationKind::Switch(SwitchResult::Failed | SwitchResult::Unknown) => {
                self.hold(HoldReason::UnknownSideEffect)
            }
            _ => self.hold(HoldReason::InvalidTransition),
        }
    }

    pub fn synthetic_health_observation(
        &self,
        check: SyntheticCheckResult,
        compatibility: SyntheticCompatibility,
    ) -> Option<SyntheticObservation> {
        (self.phase == Phase::SwitchConfirmed).then_some(SyntheticObservation {
            attempt: Arc::clone(&self.attempt),
            kind: ObservationKind::Health(
                match check {
                    SyntheticCheckResult::Healthy => CheckResult::Healthy,
                    SyntheticCheckResult::Failed => CheckResult::Failed,
                    SyntheticCheckResult::Unknown => CheckResult::Unknown,
                },
                match compatibility {
                    SyntheticCompatibility::KnownCompatible => Compatibility::KnownCompatible,
                    SyntheticCompatibility::Unknown => Compatibility::Unknown,
                },
            ),
        })
    }

    pub fn observe_health(&mut self, observation: SyntheticObservation) -> Decision {
        if !self.accepts(&observation, Phase::SwitchConfirmed) {
            return self.hold(HoldReason::WrongAttempt);
        }
        match observation.kind {
            ObservationKind::Health(CheckResult::Healthy, _) => {
                self.phase = Phase::CommitReady;
                Decision::SyntheticHealthPassed
            }
            ObservationKind::Health(CheckResult::Failed, Compatibility::KnownCompatible) => {
                self.phase = Phase::CompensationReady;
                Decision::SyntheticCompensationEligible
            }
            ObservationKind::Health(CheckResult::Unknown, _) => {
                self.hold(HoldReason::HealthUnknown)
            }
            ObservationKind::Health(CheckResult::Failed, Compatibility::Unknown) => {
                self.hold(HoldReason::CompatibilityUnknown)
            }
            _ => self.hold(HoldReason::InvalidTransition),
        }
    }

    pub fn request_commit(&mut self) -> Decision {
        match self.phase {
            Phase::CommitReady => {
                self.phase = Phase::CommitIntent;
                Decision::RequestCommit
            }
            Phase::CommitIntent => self.hold(HoldReason::UnknownSideEffect),
            Phase::Hold(reason) => Decision::Hold(reason),
            _ => self.hold(HoldReason::InvalidTransition),
        }
    }

    pub fn synthetic_commit_observation(
        &self,
        result: SyntheticConfirmation,
    ) -> Option<SyntheticObservation> {
        (self.phase == Phase::CommitIntent).then_some(SyntheticObservation {
            attempt: Arc::clone(&self.attempt),
            kind: ObservationKind::Commit(result.into()),
        })
    }

    pub fn observe_commit(&mut self, observation: SyntheticObservation) -> Decision {
        if !self.accepts(&observation, Phase::CommitIntent) {
            return self.hold(HoldReason::WrongAttempt);
        }
        match observation.kind {
            ObservationKind::Commit(Confirmation::Confirmed) => {
                self.phase = Phase::Committed;
                Decision::SyntheticCommitted
            }
            ObservationKind::Commit(Confirmation::Failed | Confirmation::Unknown) => {
                self.hold(HoldReason::UnknownSideEffect)
            }
            _ => self.hold(HoldReason::InvalidTransition),
        }
    }

    pub fn request_compensation(&mut self) -> Decision {
        match self.phase {
            Phase::CompensationReady => {
                self.phase = Phase::RestoreIntent;
                Decision::RequestRestoreOldImagePreservingData
            }
            Phase::RestoreIntent => self.hold(HoldReason::UnknownSideEffect),
            Phase::Hold(reason) => Decision::Hold(reason),
            _ => self.hold(HoldReason::InvalidTransition),
        }
    }

    pub fn synthetic_restore_observation(
        &self,
        result: SyntheticConfirmation,
    ) -> Option<SyntheticObservation> {
        (self.phase == Phase::RestoreIntent).then_some(SyntheticObservation {
            attempt: Arc::clone(&self.attempt),
            kind: ObservationKind::Restore(result.into()),
        })
    }

    pub fn observe_restore(&mut self, observation: SyntheticObservation) -> Decision {
        if !self.accepts(&observation, Phase::RestoreIntent) {
            return self.hold(HoldReason::WrongAttempt);
        }
        match observation.kind {
            ObservationKind::Restore(Confirmation::Confirmed) => {
                self.phase = Phase::Compensated;
                Decision::SyntheticCompensated
            }
            ObservationKind::Restore(Confirmation::Failed | Confirmation::Unknown) => {
                self.hold(HoldReason::UnknownSideEffect)
            }
            _ => self.hold(HoldReason::InvalidTransition),
        }
    }

    fn accepts(&self, observation: &SyntheticObservation, expected: Phase) -> bool {
        Arc::ptr_eq(&observation.attempt, &self.attempt) && self.phase == expected
    }

    fn hold(&mut self, reason: HoldReason) -> Decision {
        if let Phase::Hold(first_reason) = self.phase {
            return Decision::Hold(first_reason);
        }
        self.phase = Phase::Hold(reason);
        Decision::Hold(reason)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntheticOwnerResult {
    Running,
    Terminal,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntheticSwitchResult {
    Confirmed,
    Failed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntheticCheckResult {
    Healthy,
    Failed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntheticCompatibility {
    KnownCompatible,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntheticConfirmation {
    Confirmed,
    Failed,
    Unknown,
}

impl From<SyntheticConfirmation> for Confirmation {
    fn from(result: SyntheticConfirmation) -> Self {
        match result {
            SyntheticConfirmation::Confirmed => Self::Confirmed,
            SyntheticConfirmation::Failed => Self::Failed,
            SyntheticConfirmation::Unknown => Self::Unknown,
        }
    }
}

fn valid_scope(manifest: &Manifest) -> bool {
    if manifest.records.is_empty() {
        return false;
    }
    let Some(old_package) = record(manifest, OLD_PACKAGE, Role::PackageMember) else {
        return false;
    };
    let Some(new_package) = record(manifest, NEW_PACKAGE, Role::PackageMember) else {
        return false;
    };
    let Some(old_image) = record(manifest, OLD_IMAGE, Role::InstalledFile) else {
        return false;
    };
    let Some(new_image) = record(manifest, NEW_IMAGE, Role::InstalledFile) else {
        return false;
    };

    if !distinct_identity(old_package, new_package)
        || !distinct_identity(old_image, new_image)
        || !installs(manifest, OLD_PACKAGE, OLD_IMAGE)
        || !installs(manifest, NEW_PACKAGE, NEW_IMAGE)
    {
        return false;
    }
    true
}

fn record<'a>(manifest: &'a Manifest, id: &str, role: Role) -> Option<&'a Record> {
    manifest
        .records
        .iter()
        .find(|record| record.id == id && record.role == role)
}

fn distinct_identity(left: &Record, right: &Record) -> bool {
    match (&left.bytes, &right.bytes) {
        (ByteClaim::Observed(left), ByteClaim::Observed(right)) => {
            left.sha256 != right.sha256 || left.length != right.length
        }
        _ => false,
    }
}

fn installs(manifest: &Manifest, package_id: &str, image_id: &str) -> bool {
    manifest.relations.iter().any(|relation| {
        relation.kind == RelationKind::Installs
            && relation.from == package_id
            && matches!(&relation.to, RelationTarget::Record(target) if target == image_id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tests::valid_fixture, Applicability, Obligation, ObligationKind};

    fn prepare(manifest: &Manifest) -> Result<Transaction, PrepareError> {
        Transaction::prepare(manifest, RecoveryObservation::FreshSyntheticAttempt)
    }

    fn transaction_fixture() -> Manifest {
        let mut manifest = valid_fixture();
        for record in &mut manifest.records {
            if record.id == "package" {
                record.id = OLD_PACKAGE.to_owned();
            } else if record.id == "installed" {
                record.id = OLD_IMAGE.to_owned();
            }
        }
        for relation in &mut manifest.relations {
            if relation.from == "package" {
                relation.from = OLD_PACKAGE.to_owned();
            }
            if let RelationTarget::Record(target) = &mut relation.to {
                if target == "package" {
                    *target = OLD_PACKAGE.to_owned();
                } else if target == "installed" {
                    *target = OLD_IMAGE.to_owned();
                }
            }
        }
        for obligation in &mut manifest.obligations {
            if obligation.subject == "package" {
                obligation.subject = OLD_PACKAGE.to_owned();
            } else if obligation.subject == "installed" {
                obligation.subject = OLD_IMAGE.to_owned();
            }
        }

        let old_package = manifest
            .records
            .iter()
            .find(|record| record.id == OLD_PACKAGE)
            .unwrap()
            .clone();
        let mut new_package = old_package;
        new_package.id = NEW_PACKAGE.to_owned();
        set_identity(&mut new_package, "synthetic-new-package-bytes", 'a', 26);
        manifest.records.push(new_package);

        let old_image = manifest
            .records
            .iter()
            .find(|record| record.id == OLD_IMAGE)
            .unwrap()
            .clone();
        let mut new_image = old_image;
        new_image.id = NEW_IMAGE.to_owned();
        set_identity(&mut new_image, "synthetic-new-image-bytes", 'b', 27);
        if let Some(destination) = &mut new_image.destination {
            destination.path = "bin/nextfo-new.dll".to_owned();
        }
        manifest.records.push(new_image);

        let package_relations = manifest
            .relations
            .iter()
            .filter(|relation| {
                relation.kind == RelationKind::Packages
                    && relation.to == RelationTarget::Record(OLD_PACKAGE.to_owned())
            })
            .cloned()
            .map(|mut relation| {
                relation.to = RelationTarget::Record(NEW_PACKAGE.to_owned());
                relation
            })
            .collect::<Vec<_>>();
        manifest.relations.extend(package_relations);

        let mut install_relation = manifest
            .relations
            .iter()
            .find(|relation| {
                relation.kind == RelationKind::Installs && relation.from == OLD_PACKAGE
            })
            .unwrap()
            .clone();
        install_relation.from = NEW_PACKAGE.to_owned();
        install_relation.to = RelationTarget::Record(NEW_IMAGE.to_owned());
        manifest.relations.push(install_relation);

        let mut covers = manifest
            .relations
            .iter()
            .find(|relation| {
                relation.kind == RelationKind::Covers
                    && relation.to == RelationTarget::Record(OLD_IMAGE.to_owned())
            })
            .unwrap()
            .clone();
        covers.to = RelationTarget::Record(NEW_IMAGE.to_owned());
        manifest.relations.push(covers);
        manifest.obligations.push(Obligation {
            subject: NEW_PACKAGE.to_owned(),
            kind: ObligationKind::PackageObservation,
            applicability: Applicability::Required,
        });
        manifest.obligations.push(Obligation {
            subject: NEW_IMAGE.to_owned(),
            kind: ObligationKind::MaterialCoverage,
            applicability: Applicability::Required,
        });
        assert_eq!(
            validate(&manifest).verdict,
            Verdict::ContractConsistent,
            "{:?}",
            validate(&manifest)
        );
        manifest
    }

    fn set_identity(record: &mut Record, object_id: &str, digest: char, length: u64) {
        if let ByteClaim::Observed(identity) = &mut record.bytes {
            identity.object_id = object_id.to_owned();
            identity.sha256 = digest.to_string().repeat(64);
            identity.length = length;
        }
    }

    fn advance_to_switch_intent(transaction: &mut Transaction) {
        assert_eq!(transaction.request_stop(), Decision::RequestStopOldOwner);
        let owner = transaction
            .synthetic_owner_observation(SyntheticOwnerResult::Terminal)
            .unwrap();
        transaction.observe_owner(owner);
        assert_eq!(transaction.request_switch(), Decision::RequestImageSwitch);
    }

    fn advance_to_confirmed_switch(transaction: &mut Transaction) {
        advance_to_switch_intent(transaction);
        let switch = transaction
            .synthetic_switch_observation(SyntheticSwitchResult::Confirmed)
            .unwrap();
        transaction.observe_switch(switch);
    }

    #[test]
    fn t1_constructor_validates_manifest_and_fixed_nonempty_distinct_scope() {
        let manifest = transaction_fixture();
        assert!(prepare(&manifest).is_ok());

        let empty = Manifest {
            schema_version: 1,
            records: Vec::new(),
            relations: Vec::new(),
            obligations: Vec::new(),
        };
        assert_eq!(
            prepare(&empty).err(),
            Some(PrepareError::SyntheticScopeInvalid)
        );

        let mut missing = transaction_fixture();
        missing.records.retain(|record| record.id != NEW_PACKAGE);
        assert_eq!(
            prepare(&missing).err(),
            Some(PrepareError::ManifestNotConsistent)
        );

        let mut same_identity = transaction_fixture();
        let old = same_identity
            .records
            .iter()
            .find(|record| record.id == OLD_PACKAGE)
            .unwrap()
            .clone();
        let new = same_identity
            .records
            .iter_mut()
            .find(|record| record.id == NEW_PACKAGE)
            .unwrap();
        new.bytes = old.bytes;
        assert_eq!(
            prepare(&same_identity).err(),
            Some(PrepareError::SyntheticScopeInvalid)
        );

        let mut same_bytes_different_label = transaction_fixture();
        let old = same_bytes_different_label
            .records
            .iter()
            .find(|record| record.id == OLD_PACKAGE)
            .unwrap()
            .clone();
        let new = same_bytes_different_label
            .records
            .iter_mut()
            .find(|record| record.id == NEW_PACKAGE)
            .unwrap();
        if let (ByteClaim::Observed(old), ByteClaim::Observed(new)) = (&old.bytes, &mut new.bytes) {
            new.object_id = "different-label-same-bytes".to_owned();
            new.sha256.clone_from(&old.sha256);
            new.length = old.length;
        }
        assert_eq!(
            prepare(&same_bytes_different_label).err(),
            Some(PrepareError::SyntheticScopeInvalid)
        );

        assert_eq!(
            prepare(&valid_fixture()).err(),
            Some(PrepareError::SyntheticScopeInvalid)
        );

        let mut held_manifest = transaction_fixture();
        held_manifest.schema_version = 99;
        assert_eq!(
            prepare(&held_manifest).err(),
            Some(PrepareError::ManifestNotConsistent)
        );
    }

    #[test]
    fn t2_owner_unknown_holds_running_waits_and_stop_is_not_reissued() {
        let mut running = prepare(&transaction_fixture()).unwrap();
        assert_eq!(running.request_stop(), Decision::RequestStopOldOwner);
        assert_eq!(running.request_stop(), Decision::WaitForOldOwner);
        let evidence = running
            .synthetic_owner_observation(SyntheticOwnerResult::Running)
            .unwrap();
        assert_eq!(running.observe_owner(evidence), Decision::WaitForOldOwner);
        assert_eq!(running.request_stop(), Decision::WaitForOldOwner);

        let mut unknown = prepare(&transaction_fixture()).unwrap();
        unknown.request_stop();
        let evidence = unknown
            .synthetic_owner_observation(SyntheticOwnerResult::Unknown)
            .unwrap();
        assert_eq!(
            unknown.observe_owner(evidence),
            Decision::Hold(HoldReason::UnknownOwner)
        );
        assert_eq!(
            unknown.request_stop(),
            Decision::Hold(HoldReason::UnknownOwner)
        );

        let mut terminal = prepare(&transaction_fixture()).unwrap();
        assert_eq!(terminal.request_stop(), Decision::RequestStopOldOwner);
        let evidence = terminal
            .synthetic_owner_observation(SyntheticOwnerResult::Terminal)
            .unwrap();
        assert_eq!(
            terminal.observe_owner(evidence),
            Decision::OwnerTerminalObserved
        );
        assert_eq!(
            terminal.request_stop(),
            Decision::Hold(HoldReason::InvalidTransition)
        );
    }

    #[test]
    fn t3_switch_requires_terminal_owner_and_unknown_switch_is_not_replayed() {
        let mut before_terminal = prepare(&transaction_fixture()).unwrap();
        assert_eq!(
            before_terminal.request_switch(),
            Decision::Hold(HoldReason::InvalidTransition)
        );

        let mut transaction = prepare(&transaction_fixture()).unwrap();
        advance_to_switch_intent(&mut transaction);
        let uncertain = transaction
            .synthetic_switch_observation(SyntheticSwitchResult::Unknown)
            .unwrap();
        assert_eq!(
            transaction.observe_switch(uncertain),
            Decision::Hold(HoldReason::UnknownSideEffect)
        );
        assert_eq!(
            transaction.request_switch(),
            Decision::Hold(HoldReason::UnknownSideEffect)
        );

        let mut reentered = prepare(&transaction_fixture()).unwrap();
        advance_to_switch_intent(&mut reentered);
        let late_confirmation = reentered
            .synthetic_switch_observation(SyntheticSwitchResult::Confirmed)
            .unwrap();
        assert_eq!(
            reentered.request_switch(),
            Decision::Hold(HoldReason::UnknownSideEffect)
        );
        assert_eq!(
            reentered.observe_switch(late_confirmation),
            Decision::Hold(HoldReason::UnknownSideEffect)
        );
    }

    #[test]
    fn t4_confirmed_switch_requires_health_and_commit_confirmation() {
        let mut invalid = prepare(&transaction_fixture()).unwrap();
        assert_eq!(
            invalid.request_commit(),
            Decision::Hold(HoldReason::InvalidTransition)
        );

        let mut confirmed_boundary = prepare(&transaction_fixture()).unwrap();
        advance_to_confirmed_switch(&mut confirmed_boundary);
        let late_health = confirmed_boundary
            .synthetic_health_observation(
                SyntheticCheckResult::Healthy,
                SyntheticCompatibility::Unknown,
            )
            .unwrap();
        assert_eq!(
            confirmed_boundary.request_switch(),
            Decision::Hold(HoldReason::InvalidTransition)
        );
        assert_eq!(
            confirmed_boundary.observe_health(late_health),
            Decision::Hold(HoldReason::InvalidTransition)
        );

        let mut transaction = prepare(&transaction_fixture()).unwrap();
        advance_to_confirmed_switch(&mut transaction);
        let health = transaction
            .synthetic_health_observation(
                SyntheticCheckResult::Healthy,
                SyntheticCompatibility::Unknown,
            )
            .unwrap();
        assert_eq!(
            transaction.observe_health(health),
            Decision::SyntheticHealthPassed
        );
        assert_eq!(transaction.request_commit(), Decision::RequestCommit);
        let uncertain = transaction
            .synthetic_commit_observation(SyntheticConfirmation::Unknown)
            .unwrap();
        assert_eq!(
            transaction.observe_commit(uncertain),
            Decision::Hold(HoldReason::UnknownSideEffect)
        );

        let mut reentered = prepare(&transaction_fixture()).unwrap();
        advance_to_confirmed_switch(&mut reentered);
        let health = reentered
            .synthetic_health_observation(
                SyntheticCheckResult::Healthy,
                SyntheticCompatibility::KnownCompatible,
            )
            .unwrap();
        reentered.observe_health(health);
        assert_eq!(reentered.request_commit(), Decision::RequestCommit);
        let late_confirmation = reentered
            .synthetic_commit_observation(SyntheticConfirmation::Confirmed)
            .unwrap();
        assert_eq!(
            reentered.request_commit(),
            Decision::Hold(HoldReason::UnknownSideEffect)
        );
        assert_eq!(
            reentered.observe_commit(late_confirmation),
            Decision::Hold(HoldReason::UnknownSideEffect)
        );

        let mut committed = prepare(&transaction_fixture()).unwrap();
        advance_to_confirmed_switch(&mut committed);
        let health = committed
            .synthetic_health_observation(
                SyntheticCheckResult::Healthy,
                SyntheticCompatibility::Unknown,
            )
            .unwrap();
        committed.observe_health(health);
        committed.request_commit();
        let confirmation = committed
            .synthetic_commit_observation(SyntheticConfirmation::Confirmed)
            .unwrap();
        assert_eq!(
            committed.observe_commit(confirmation),
            Decision::SyntheticCommitted
        );
        assert_eq!(
            committed.request_commit(),
            Decision::Hold(HoldReason::InvalidTransition)
        );
        assert!(committed
            .synthetic_commit_observation(SyntheticConfirmation::Confirmed)
            .is_none());
    }

    #[test]
    fn t5_compensation_requires_confirmed_switch_and_known_compatibility() {
        let mut unknown_compat = prepare(&transaction_fixture()).unwrap();
        advance_to_confirmed_switch(&mut unknown_compat);
        let health = unknown_compat
            .synthetic_health_observation(
                SyntheticCheckResult::Failed,
                SyntheticCompatibility::Unknown,
            )
            .unwrap();
        assert_eq!(
            unknown_compat.observe_health(health),
            Decision::Hold(HoldReason::CompatibilityUnknown)
        );
        assert_eq!(
            unknown_compat.request_compensation(),
            Decision::Hold(HoldReason::CompatibilityUnknown)
        );

        let mut unknown_health = prepare(&transaction_fixture()).unwrap();
        advance_to_confirmed_switch(&mut unknown_health);
        let health = unknown_health
            .synthetic_health_observation(
                SyntheticCheckResult::Unknown,
                SyntheticCompatibility::KnownCompatible,
            )
            .unwrap();
        assert_eq!(
            unknown_health.observe_health(health),
            Decision::Hold(HoldReason::HealthUnknown)
        );
        assert_eq!(
            unknown_health.request_compensation(),
            Decision::Hold(HoldReason::HealthUnknown)
        );

        let mut compatible = prepare(&transaction_fixture()).unwrap();
        advance_to_confirmed_switch(&mut compatible);
        let health = compatible
            .synthetic_health_observation(
                SyntheticCheckResult::Failed,
                SyntheticCompatibility::KnownCompatible,
            )
            .unwrap();
        assert_eq!(
            compatible.observe_health(health),
            Decision::SyntheticCompensationEligible
        );
        assert_eq!(
            compatible.request_compensation(),
            Decision::RequestRestoreOldImagePreservingData
        );
        let late_restore = compatible
            .synthetic_restore_observation(SyntheticConfirmation::Confirmed)
            .unwrap();
        assert_eq!(
            compatible.request_compensation(),
            Decision::Hold(HoldReason::UnknownSideEffect)
        );
        assert_eq!(
            compatible.observe_restore(late_restore),
            Decision::Hold(HoldReason::UnknownSideEffect)
        );

        for result in [
            SyntheticConfirmation::Failed,
            SyntheticConfirmation::Unknown,
        ] {
            let mut unknown_restore = prepare(&transaction_fixture()).unwrap();
            advance_to_confirmed_switch(&mut unknown_restore);
            let health = unknown_restore
                .synthetic_health_observation(
                    SyntheticCheckResult::Failed,
                    SyntheticCompatibility::KnownCompatible,
                )
                .unwrap();
            unknown_restore.observe_health(health);
            unknown_restore.request_compensation();
            let uncertain = unknown_restore
                .synthetic_restore_observation(result)
                .unwrap();
            assert_eq!(
                unknown_restore.observe_restore(uncertain),
                Decision::Hold(HoldReason::UnknownSideEffect)
            );
            assert_eq!(
                unknown_restore.request_compensation(),
                Decision::Hold(HoldReason::UnknownSideEffect)
            );
        }

        let mut restored = prepare(&transaction_fixture()).unwrap();
        advance_to_confirmed_switch(&mut restored);
        let health = restored
            .synthetic_health_observation(
                SyntheticCheckResult::Failed,
                SyntheticCompatibility::KnownCompatible,
            )
            .unwrap();
        restored.observe_health(health);
        restored.request_compensation();
        let confirmation = restored
            .synthetic_restore_observation(SyntheticConfirmation::Confirmed)
            .unwrap();
        assert_eq!(
            restored.observe_restore(confirmation),
            Decision::SyntheticCompensated
        );
        assert_eq!(
            restored.request_compensation(),
            Decision::Hold(HoldReason::InvalidTransition)
        );
        assert!(restored
            .synthetic_restore_observation(SyntheticConfirmation::Confirmed)
            .is_none());
    }

    #[test]
    fn t6_recovery_unknowns_never_default_to_prepared_or_replay() {
        for recovery in [
            RecoveryObservation::MissingJournal,
            RecoveryObservation::PendingIntent,
            RecoveryObservation::PriorAttemptConfirmed,
            RecoveryObservation::CorruptJournal,
            RecoveryObservation::UnsupportedSchema,
            RecoveryObservation::Unknown,
        ] {
            assert_eq!(
                recovery_decision(recovery),
                Decision::Hold(HoldReason::RecoveryUncertain)
            );
            assert_eq!(
                Transaction::prepare(&transaction_fixture(), recovery).err(),
                Some(PrepareError::RecoveryUncertain)
            );
        }
        assert_eq!(
            recovery_decision(RecoveryObservation::FreshSyntheticAttempt),
            Decision::BeginSyntheticAttempt
        );
    }

    #[test]
    fn t7_observation_cannot_move_between_attempts() {
        let mut first = prepare(&transaction_fixture()).unwrap();
        let mut second = prepare(&transaction_fixture()).unwrap();
        first.request_stop();
        second.request_stop();
        let evidence = first
            .synthetic_owner_observation(SyntheticOwnerResult::Terminal)
            .unwrap();
        assert_eq!(
            second.observe_owner(evidence),
            Decision::Hold(HoldReason::WrongAttempt)
        );
        assert_eq!(
            second.request_switch(),
            Decision::Hold(HoldReason::WrongAttempt)
        );

        let mut switch_source = prepare(&transaction_fixture()).unwrap();
        let mut switch_target = prepare(&transaction_fixture()).unwrap();
        advance_to_switch_intent(&mut switch_source);
        advance_to_switch_intent(&mut switch_target);
        let switch = switch_source
            .synthetic_switch_observation(SyntheticSwitchResult::Confirmed)
            .unwrap();
        assert_eq!(
            switch_target.observe_switch(switch),
            Decision::Hold(HoldReason::WrongAttempt)
        );
    }

    #[test]
    fn t8_outputs_are_fixed_and_have_no_release_acceptance_variant() {
        let text = format!("{:?}", Decision::Hold(HoldReason::RecoveryUncertain));
        assert_eq!(text, "Hold(RecoveryUncertain)");
        assert!(!text.contains(OLD_PACKAGE));
        assert!(!text.contains(NEW_PACKAGE));
    }
}
