//! Default profile: pure, in-memory contract checks for R4 payload-manifest records.
//!
//! The default profile does not inspect files, package metadata, signatures,
//! or a real product layout. With the optional `fs-journal` feature, the
//! separate [`journal`] module performs bounded file I/O for an append-only
//! journal; it still does not perform installer or service operations. A
//! consistent result means only that supplied records and references agree
//! with this structural contract; it is never release acceptance or legal
//! clearance.

use std::collections::{BTreeMap, BTreeSet};

pub mod transaction;

#[cfg(feature = "fs-journal")]
pub mod journal;

#[cfg(feature = "manifest-inputs")]
pub mod package_inputs;

#[cfg(all(windows, feature = "windows-handle-facts"))]
pub mod windows_handle_facts;

#[cfg(all(windows, feature = "windows-handle-security-facts"))]
pub mod windows_handle_security_facts;

#[cfg(all(windows, feature = "windows-relative-child"))]
pub mod windows_relative_child;

#[cfg(all(windows, feature = "protected-transaction-storage"))]
pub mod protected_storage;

#[cfg(all(windows, feature = "windows-service-owner-observation"))]
pub mod windows_service_owner_observation;

#[cfg(all(windows, feature = "windows-relative-child"))]
mod windows_nt_request;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Evidence,
    SourceInput,
    BuildTool,
    GeneratedOutput,
    UnsignedOutput,
    SignedOutput,
    PackageMember,
    InstalledFile,
    EmbeddedContent,
    SourceMaterial,
    RecipientMaterial,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ByteIdentity {
    pub object_id: String,
    pub sha256: String,
    pub length: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub enum ByteClaim {
    Observed(ByteIdentity),
    Unknown,
    NotApplicable { scope: Role, evidence_ref: String },
}

#[derive(Clone, PartialEq, Eq)]
pub enum RootClaim {
    /// An opaque symbol only; this is not mapped to any real product path.
    ApprovedSymbol(String),
    Unknown,
    Unsupported,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DestinationClaim {
    pub root: RootClaim,
    pub path: String,
    pub evidence_ref: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub role: Role,
    pub bytes: ByteClaim,
    /// Present only for installed files and recipient-facing materials.
    pub destination: Option<DestinationClaim>,
    /// An observed byte identity for non-evidence records must point to a
    /// record whose role is `Evidence`. Evidence records are terminal anchors.
    pub byte_evidence_ref: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RelationKind {
    BuildsFrom,
    Produces,
    Signs,
    Packages,
    Installs,
    Contains,
    Covers,
    DeliversMaterial,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CoverageScope {
    SpecificComponent,
    BroadProduct,
}

#[derive(Clone, PartialEq, Eq)]
pub enum RelationTarget {
    Record(String),
    Unknown,
    NotApplicable { scope: Role, evidence_ref: String },
}

#[derive(Clone, PartialEq, Eq)]
pub struct Relation {
    pub kind: RelationKind,
    pub from: String,
    pub to: RelationTarget,
    /// Missing evidence is incomplete and therefore HOLD. A dangling or
    /// wrong-role reference is contradictory and therefore REJECT.
    pub evidence_ref: Option<String>,
    pub coverage_scope: Option<CoverageScope>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ObligationKind {
    SourceIdentity,
    SignatureBinding,
    MaterialCoverage,
    PackageObservation,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Applicability {
    Required,
    Unknown,
    NotApplicable { scope: Role, evidence_ref: String },
}

#[derive(Clone, PartialEq, Eq)]
pub struct Obligation {
    pub subject: String,
    pub kind: ObligationKind,
    pub applicability: Applicability,
}

pub struct Manifest {
    pub schema_version: u32,
    pub records: Vec<Record>,
    pub relations: Vec<Relation>,
    pub obligations: Vec<Obligation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    ContractConsistent,
    Hold,
    Reject,
}

/// Fixed categories only: results never retain or render caller-supplied data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    UnsupportedSchema,
    EmptyId,
    DuplicateId,
    MissingReference,
    WrongRoleReference,
    InvalidRelation,
    RelationCycle,
    InvalidDigest,
    IdentityConflict,
    UnsafeDestination,
    DestinationCollision,
    UnknownRoot,
    UnsupportedRoot,
    UnknownEvidence,
    MissingEvidence,
    MissingApplicability,
    UnknownApplicability,
    NotApplicableLimited,
    MissingRequiredRelation,
    MissingMaterialCoverage,
    BroadMaterialCoverage,
    MaterialIdentityMismatch,
    MissingSignedIdentity,
    InvalidToolPayloadRole,
}

impl Category {
    pub fn code(self) -> &'static str {
        match self {
            Self::UnsupportedSchema => "unsupported_schema",
            Self::EmptyId => "empty_id",
            Self::DuplicateId => "duplicate_id",
            Self::MissingReference => "missing_reference",
            Self::WrongRoleReference => "wrong_role_reference",
            Self::InvalidRelation => "invalid_relation",
            Self::RelationCycle => "relation_cycle",
            Self::InvalidDigest => "invalid_digest",
            Self::IdentityConflict => "identity_conflict",
            Self::UnsafeDestination => "unsafe_destination",
            Self::DestinationCollision => "destination_collision",
            Self::UnknownRoot => "unknown_root",
            Self::UnsupportedRoot => "unsupported_root",
            Self::UnknownEvidence => "unknown_evidence",
            Self::MissingEvidence => "missing_evidence",
            Self::MissingApplicability => "missing_applicability",
            Self::UnknownApplicability => "unknown_applicability",
            Self::NotApplicableLimited => "not_applicable_limited",
            Self::MissingRequiredRelation => "missing_required_relation",
            Self::MissingMaterialCoverage => "missing_material_coverage",
            Self::BroadMaterialCoverage => "broad_material_coverage",
            Self::MaterialIdentityMismatch => "material_identity_mismatch",
            Self::MissingSignedIdentity => "missing_signed_identity",
            Self::InvalidToolPayloadRole => "invalid_tool_payload_role",
        }
    }

    fn is_rejection(self) -> bool {
        !matches!(
            self,
            Self::UnsupportedSchema
                | Self::UnknownRoot
                | Self::UnknownEvidence
                | Self::MissingEvidence
                | Self::MissingApplicability
                | Self::UnknownApplicability
                | Self::NotApplicableLimited
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationResult {
    pub verdict: Verdict,
    pub categories: Vec<Category>,
}

impl ValidationResult {
    fn from_set(categories: BTreeSet<Category>) -> Self {
        let verdict = if categories.iter().any(|item| item.is_rejection()) {
            Verdict::Reject
        } else if categories.is_empty() {
            Verdict::ContractConsistent
        } else {
            Verdict::Hold
        };
        Self {
            verdict,
            categories: categories.into_iter().collect(),
        }
    }
}

/// Validate only the supplied in-memory graph. No release-accepted state exists.
pub fn validate(manifest: &Manifest) -> ValidationResult {
    let mut findings = BTreeSet::new();
    if manifest.schema_version != 1 {
        findings.insert(Category::UnsupportedSchema);
        return ValidationResult::from_set(findings);
    }

    let mut records = BTreeMap::<&str, &Record>::new();
    for record in &manifest.records {
        if record.id.is_empty() {
            findings.insert(Category::EmptyId);
        }
        if records.insert(&record.id, record).is_some() {
            findings.insert(Category::DuplicateId);
        }
    }
    if findings.contains(&Category::DuplicateId) {
        return ValidationResult::from_set(findings);
    }

    let mut identities = BTreeMap::<&str, (&str, u64)>::new();
    let mut destinations = BTreeMap::<(String, String), String>::new();
    for record in &manifest.records {
        match &record.bytes {
            ByteClaim::Observed(identity) => {
                if !valid_digest(&identity.sha256) || identity.object_id.is_empty() {
                    findings.insert(Category::InvalidDigest);
                }
                if let Some((sha, length)) = identities.get(identity.object_id.as_str()) {
                    if *sha != identity.sha256 || *length != identity.length {
                        findings.insert(Category::IdentityConflict);
                    }
                } else {
                    identities.insert(
                        identity.object_id.as_str(),
                        (&identity.sha256, identity.length),
                    );
                }
                if record.role == Role::Evidence {
                    if record.byte_evidence_ref.is_some() {
                        findings.insert(Category::InvalidRelation);
                    }
                } else if !check_evidence_ref(
                    record.byte_evidence_ref.as_deref(),
                    &records,
                    &mut findings,
                ) {
                    // Missing observation evidence is HOLD; bad references are
                    // already classified as structural contradictions.
                }
            }
            ByteClaim::Unknown => {
                findings.insert(Category::UnknownEvidence);
            }
            ByteClaim::NotApplicable {
                scope,
                evidence_ref,
            } => {
                if *scope != record.role {
                    findings.insert(Category::InvalidRelation);
                } else if check_evidence_ref(Some(evidence_ref), &records, &mut findings) {
                    findings.insert(Category::NotApplicableLimited);
                }
            }
        }

        let requires_destination =
            matches!(record.role, Role::InstalledFile | Role::RecipientMaterial);
        match (&record.destination, requires_destination) {
            (Some(destination), true) => {
                if !check_evidence_ref(Some(&destination.evidence_ref), &records, &mut findings) {
                    // The fixed finding is supplied by check_evidence_ref.
                }
                let root_key = root_symbol_key(&destination.root, &mut findings);
                if let Some(path_key) = windows_path_key(&destination.path) {
                    if let Some(root_key) = root_key {
                        if destinations
                            .insert((root_key, path_key), record.id.clone())
                            .is_some()
                        {
                            findings.insert(Category::DestinationCollision);
                        }
                    }
                } else {
                    findings.insert(Category::UnsafeDestination);
                }
            }
            (None, true) => {
                findings.insert(Category::UnknownEvidence);
            }
            (Some(_), false) => {
                findings.insert(Category::InvalidRelation);
            }
            (None, false) => {}
        }
    }

    for (root, path) in destinations.keys() {
        if destinations.keys().any(|(other_root, other_path)| {
            other_root == root && other_path != path && other_path.starts_with(&format!("{path}/"))
        }) {
            findings.insert(Category::DestinationCollision);
        }
    }

    let mut relation_keys = BTreeSet::new();
    let mut adjacency = BTreeMap::<String, Vec<String>>::new();
    let mut incoming: BTreeMap<(String, RelationKind), usize> = BTreeMap::new();
    let mut outgoing: BTreeMap<(String, RelationKind), usize> = BTreeMap::new();
    for relation in &manifest.relations {
        let Some(from) = records.get(relation.from.as_str()).copied() else {
            findings.insert(Category::MissingReference);
            continue;
        };
        if !check_evidence_ref(relation.evidence_ref.as_deref(), &records, &mut findings) {
            // Unknown evidence is HOLD; invalid evidence references reject.
        }
        if !relation_keys.insert((
            relation.kind,
            relation.from.as_str(),
            target_key(&relation.to),
        )) {
            findings.insert(Category::InvalidRelation);
        }
        if relation.kind != RelationKind::Covers && relation.coverage_scope.is_some() {
            findings.insert(Category::InvalidRelation);
        }
        let RelationTarget::Record(to_id) = &relation.to else {
            match &relation.to {
                RelationTarget::Unknown => {
                    findings.insert(Category::UnknownEvidence);
                }
                RelationTarget::NotApplicable {
                    scope,
                    evidence_ref,
                } => {
                    if *scope != from.role {
                        findings.insert(Category::InvalidRelation);
                    } else if check_evidence_ref(Some(evidence_ref), &records, &mut findings) {
                        findings.insert(Category::NotApplicableLimited);
                    }
                }
                RelationTarget::Record(_) => unreachable!(),
            }
            continue;
        };
        let Some(to) = records.get(to_id.as_str()).copied() else {
            findings.insert(Category::MissingReference);
            continue;
        };
        if !valid_role_pair(relation.kind, from.role, to.role) {
            findings.insert(Category::WrongRoleReference);
            if from.role == Role::BuildTool && to.role == Role::PackageMember {
                findings.insert(Category::InvalidToolPayloadRole);
            }
            continue;
        }
        *incoming.entry((to.id.clone(), relation.kind)).or_default() += 1;
        *outgoing
            .entry((from.id.clone(), relation.kind))
            .or_default() += 1;
        if matches!(
            relation.kind,
            RelationKind::Contains | RelationKind::Produces
        ) {
            if from.id == to.id {
                findings.insert(Category::RelationCycle);
            }
            adjacency
                .entry(from.id.clone())
                .or_default()
                .push(to.id.clone());
        }
        if relation.kind == RelationKind::Covers
            && relation.coverage_scope != Some(CoverageScope::SpecificComponent)
        {
            findings.insert(Category::BroadMaterialCoverage);
        }
        if relation.kind == RelationKind::DeliversMaterial {
            match (&from.bytes, &to.bytes) {
                (ByteClaim::Observed(a), ByteClaim::Observed(b))
                    if a.sha256 == b.sha256 && a.length == b.length => {}
                (ByteClaim::Observed(_), ByteClaim::Observed(_)) => {
                    findings.insert(Category::MaterialIdentityMismatch);
                }
                _ => {
                    findings.insert(Category::UnknownEvidence);
                }
            }
        }
    }

    if has_cycle(&adjacency) {
        findings.insert(Category::RelationCycle);
    }

    for record in &manifest.records {
        let required = match record.role {
            Role::GeneratedOutput => Some((RelationKind::Produces, true)),
            Role::SignedOutput => Some((RelationKind::Signs, true)),
            Role::InstalledFile => Some((RelationKind::Installs, true)),
            Role::EmbeddedContent => Some((RelationKind::Contains, true)),
            Role::RecipientMaterial => Some((RelationKind::DeliversMaterial, true)),
            _ => None,
        };
        if let Some((kind, required_incoming)) = required {
            let count = if required_incoming {
                incoming
                    .get(&(record.id.clone(), kind))
                    .copied()
                    .unwrap_or(0)
            } else {
                outgoing
                    .get(&(record.id.clone(), kind))
                    .copied()
                    .unwrap_or(0)
            };
            if count == 0 {
                findings.insert(Category::MissingRequiredRelation);
            }
        }
        if record.role == Role::RecipientMaterial
            && outgoing
                .get(&(record.id.clone(), RelationKind::Packages))
                .copied()
                .unwrap_or(0)
                == 0
        {
            findings.insert(Category::MissingRequiredRelation);
        }
    }

    validate_obligations(manifest, &records, &incoming, &outgoing, &mut findings);
    ValidationResult::from_set(findings)
}

fn root_symbol_key(root: &RootClaim, findings: &mut BTreeSet<Category>) -> Option<String> {
    match root {
        RootClaim::ApprovedSymbol(symbol)
            if !symbol.is_empty()
                && symbol
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')) =>
        {
            Some(symbol.to_ascii_lowercase())
        }
        RootClaim::Unknown => {
            findings.insert(Category::UnknownRoot);
            None
        }
        RootClaim::Unsupported | RootClaim::ApprovedSymbol(_) => {
            findings.insert(Category::UnsupportedRoot);
            None
        }
    }
}

fn check_evidence_ref(
    reference: Option<&str>,
    records: &BTreeMap<&str, &Record>,
    findings: &mut BTreeSet<Category>,
) -> bool {
    match reference {
        None | Some("") => {
            findings.insert(Category::MissingEvidence);
            false
        }
        Some(id) => match records.get(id) {
            None => {
                findings.insert(Category::MissingReference);
                false
            }
            Some(record) if record.role != Role::Evidence => {
                findings.insert(Category::WrongRoleReference);
                false
            }
            Some(record) if !matches!(record.bytes, ByteClaim::Observed(_)) => {
                findings.insert(Category::UnknownEvidence);
                false
            }
            Some(_) => true,
        },
    }
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn windows_path_key(path: &str) -> Option<String> {
    if path.is_empty() || !path.is_ascii() || path.starts_with('/') || path.contains('\\') {
        return None;
    }
    let mut components = Vec::new();
    for component in path.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.ends_with('.')
            || component.ends_with(' ')
            || component
                .bytes()
                .any(|byte| byte < 0x20 || byte == 0x7f || b"<>:\"|?*".contains(&byte))
        {
            return None;
        }
        let basename = component
            .split('.')
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        if matches!(
            basename.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ["COM", "LPT"].iter().any(|prefix| {
            basename.len() == 4
                && basename.starts_with(prefix)
                && matches!(basename.as_bytes()[3], b'1'..=b'9')
        }) {
            return None;
        }
        components.push(component.to_ascii_lowercase());
    }
    Some(components.join("/"))
}

fn valid_role_pair(kind: RelationKind, from: Role, to: Role) -> bool {
    match kind {
        RelationKind::BuildsFrom => {
            matches!(from, Role::GeneratedOutput | Role::UnsignedOutput)
                && matches!(
                    to,
                    Role::SourceInput | Role::BuildTool | Role::GeneratedOutput
                )
        }
        RelationKind::Produces => {
            matches!(from, Role::BuildTool | Role::GeneratedOutput) && to == Role::GeneratedOutput
        }
        RelationKind::Signs => from == Role::UnsignedOutput && to == Role::SignedOutput,
        RelationKind::Packages => {
            matches!(
                from,
                Role::GeneratedOutput
                    | Role::UnsignedOutput
                    | Role::SignedOutput
                    | Role::RecipientMaterial
            ) && to == Role::PackageMember
        }
        RelationKind::Installs => from == Role::PackageMember && to == Role::InstalledFile,
        RelationKind::Contains => {
            matches!(
                from,
                Role::PackageMember | Role::InstalledFile | Role::EmbeddedContent
            ) && to == Role::EmbeddedContent
        }
        RelationKind::Covers => {
            from == Role::RecipientMaterial
                && matches!(
                    to,
                    Role::GeneratedOutput
                        | Role::UnsignedOutput
                        | Role::SignedOutput
                        | Role::InstalledFile
                        | Role::EmbeddedContent
                )
        }
        RelationKind::DeliversMaterial => {
            from == Role::SourceMaterial && to == Role::RecipientMaterial
        }
    }
}

fn has_cycle(adjacency: &BTreeMap<String, Vec<String>>) -> bool {
    fn visit(
        node: &str,
        adjacency: &BTreeMap<String, Vec<String>>,
        active: &mut BTreeSet<String>,
        done: &mut BTreeSet<String>,
    ) -> bool {
        if done.contains(node) {
            return false;
        }
        if !active.insert(node.to_owned()) {
            return true;
        }
        if adjacency
            .get(node)
            .into_iter()
            .flatten()
            .any(|next| visit(next, adjacency, active, done))
        {
            return true;
        }
        active.remove(node);
        done.insert(node.to_owned());
        false
    }
    let mut active = BTreeSet::new();
    let mut done = BTreeSet::new();
    adjacency
        .keys()
        .any(|node| visit(node, adjacency, &mut active, &mut done))
}

fn validate_obligations(
    manifest: &Manifest,
    records: &BTreeMap<&str, &Record>,
    incoming: &BTreeMap<(String, RelationKind), usize>,
    outgoing: &BTreeMap<(String, RelationKind), usize>,
    findings: &mut BTreeSet<Category>,
) {
    let mut obligations = BTreeMap::<(&str, ObligationKind), &Applicability>::new();
    for obligation in &manifest.obligations {
        let Some(record) = records.get(obligation.subject.as_str()).copied() else {
            findings.insert(Category::MissingReference);
            continue;
        };
        if !valid_obligation_role(obligation.kind, record.role) {
            findings.insert(Category::WrongRoleReference);
            continue;
        }
        if obligations
            .insert(
                (obligation.subject.as_str(), obligation.kind),
                &obligation.applicability,
            )
            .is_some()
        {
            findings.insert(Category::InvalidRelation);
        }
        match &obligation.applicability {
            Applicability::Required => match obligation.kind {
                ObligationKind::SourceIdentity => {
                    if incoming
                        .get(&(record.id.clone(), RelationKind::BuildsFrom))
                        .copied()
                        .unwrap_or(0)
                        == 0
                    {
                        findings.insert(Category::MissingRequiredRelation);
                    }
                }
                ObligationKind::SignatureBinding => {
                    if outgoing
                        .get(&(record.id.clone(), RelationKind::Signs))
                        .copied()
                        .unwrap_or(0)
                        == 0
                    {
                        findings.insert(Category::MissingRequiredRelation);
                    }
                    for relation in manifest.relations.iter().filter(|relation| {
                        relation.kind == RelationKind::Signs && relation.from == record.id
                    }) {
                        if let RelationTarget::Record(target) = &relation.to {
                            if records.get(target.as_str()).is_some_and(|signed| {
                                !matches!(signed.bytes, ByteClaim::Observed(_))
                            }) {
                                findings.insert(Category::MissingSignedIdentity);
                            }
                        }
                    }
                }
                ObligationKind::MaterialCoverage => {
                    if incoming
                        .get(&(record.id.clone(), RelationKind::Covers))
                        .copied()
                        .unwrap_or(0)
                        == 0
                    {
                        findings.insert(Category::MissingMaterialCoverage);
                    }
                }
                ObligationKind::PackageObservation => {
                    if incoming
                        .get(&(record.id.clone(), RelationKind::Packages))
                        .copied()
                        .unwrap_or(0)
                        == 0
                    {
                        findings.insert(Category::MissingRequiredRelation);
                    }
                }
            },
            Applicability::Unknown => {
                findings.insert(Category::UnknownApplicability);
            }
            Applicability::NotApplicable {
                scope,
                evidence_ref,
            } => {
                if *scope != record.role {
                    findings.insert(Category::InvalidRelation);
                } else if check_evidence_ref(Some(evidence_ref), records, findings) {
                    findings.insert(Category::NotApplicableLimited);
                }
            }
        }
    }

    for record in &manifest.records {
        for kind in required_obligations(record.role) {
            if !obligations.contains_key(&(record.id.as_str(), *kind)) {
                findings.insert(Category::MissingApplicability);
            }
        }
    }
}

fn valid_obligation_role(kind: ObligationKind, role: Role) -> bool {
    match kind {
        ObligationKind::SourceIdentity => role == Role::SourceInput,
        ObligationKind::SignatureBinding => role == Role::UnsignedOutput,
        ObligationKind::MaterialCoverage => matches!(
            role,
            Role::GeneratedOutput
                | Role::UnsignedOutput
                | Role::SignedOutput
                | Role::InstalledFile
                | Role::EmbeddedContent
        ),
        ObligationKind::PackageObservation => role == Role::PackageMember,
    }
}

fn required_obligations(role: Role) -> &'static [ObligationKind] {
    match role {
        Role::SourceInput => &[ObligationKind::SourceIdentity],
        Role::UnsignedOutput => &[
            ObligationKind::SignatureBinding,
            ObligationKind::MaterialCoverage,
        ],
        Role::PackageMember => &[ObligationKind::PackageObservation],
        Role::GeneratedOutput
        | Role::SignedOutput
        | Role::InstalledFile
        | Role::EmbeddedContent => &[ObligationKind::MaterialCoverage],
        _ => &[],
    }
}

fn target_key(target: &RelationTarget) -> String {
    match target {
        RelationTarget::Record(id) => format!("record:{id}"),
        RelationTarget::Unknown => "unknown".to_owned(),
        RelationTarget::NotApplicable {
            scope,
            evidence_ref,
        } => {
            format!("not-applicable:{scope:?}:{evidence_ref}")
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    struct Fixture {
        manifest: Manifest,
        next: usize,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                manifest: Manifest {
                    schema_version: 1,
                    records: Vec::new(),
                    relations: Vec::new(),
                    obligations: Vec::new(),
                },
                next: 0,
            }
        }

        fn evidence(&mut self) -> String {
            let index = self.next;
            self.next += 1;
            let id = format!("evidence-{index}");
            self.manifest.records.push(Record {
                id: id.clone(),
                role: Role::Evidence,
                bytes: ByteClaim::Observed(ByteIdentity {
                    object_id: format!("evidence-bytes-{index}"),
                    sha256: format!("{:064x}", index + 1),
                    length: 10 + index as u64,
                }),
                destination: None,
                byte_evidence_ref: None,
            });
            id
        }

        fn record(&mut self, id: &str, role: Role, object_id: &str, sha: char, length: u64) {
            let evidence = self.evidence();
            self.manifest.records.push(Record {
                id: id.to_owned(),
                role,
                bytes: ByteClaim::Observed(ByteIdentity {
                    object_id: object_id.to_owned(),
                    sha256: sha.to_string().repeat(64),
                    length,
                }),
                destination: None,
                byte_evidence_ref: Some(evidence),
            });
        }

        fn destination(&mut self, id: &str, path: &str) {
            let evidence_ref = self.evidence();
            let record = self
                .manifest
                .records
                .iter_mut()
                .find(|record| record.id == id)
                .expect("synthetic record exists");
            record.destination = Some(DestinationClaim {
                root: RootClaim::ApprovedSymbol("root-a".to_owned()),
                path: path.to_owned(),
                evidence_ref,
            });
        }

        fn relation(
            &mut self,
            kind: RelationKind,
            from: &str,
            to: &str,
            coverage_scope: Option<CoverageScope>,
        ) {
            let evidence_ref = self.evidence();
            self.manifest.relations.push(Relation {
                kind,
                from: from.to_owned(),
                to: RelationTarget::Record(to.to_owned()),
                evidence_ref: Some(evidence_ref),
                coverage_scope,
            });
        }

        fn obligation(
            &mut self,
            subject: &str,
            kind: ObligationKind,
            applicability: Applicability,
        ) {
            self.manifest.obligations.push(Obligation {
                subject: subject.to_owned(),
                kind,
                applicability,
            });
        }
    }

    pub(crate) fn valid_fixture() -> Manifest {
        let mut fixture = Fixture::new();
        fixture.record("source", Role::SourceInput, "source-bytes", '1', 11);
        fixture.record("tool", Role::BuildTool, "tool-bytes", '2', 12);
        fixture.record(
            "generated",
            Role::GeneratedOutput,
            "generated-bytes",
            '3',
            13,
        );
        fixture.record("unsigned", Role::UnsignedOutput, "unsigned-bytes", '4', 14);
        fixture.record("signed", Role::SignedOutput, "signed-bytes", '5', 15);
        fixture.record("package", Role::PackageMember, "package-bytes", '6', 16);
        fixture.record("installed", Role::InstalledFile, "installed-bytes", '7', 17);
        fixture.record("embedded", Role::EmbeddedContent, "embedded-bytes", '8', 18);
        fixture.record(
            "material-source",
            Role::SourceMaterial,
            "pbl-bytes",
            '9',
            19,
        );
        fixture.record(
            "material-delivered",
            Role::RecipientMaterial,
            "pbl-bytes",
            '9',
            19,
        );
        fixture.destination("installed", "bin/nextfo.dll");
        fixture.destination("material-delivered", "licenses/pbl.txt");

        fixture.relation(RelationKind::Produces, "tool", "generated", None);
        fixture.relation(RelationKind::BuildsFrom, "generated", "source", None);
        fixture.relation(RelationKind::BuildsFrom, "unsigned", "generated", None);
        fixture.relation(RelationKind::Signs, "unsigned", "signed", None);
        fixture.relation(RelationKind::Packages, "signed", "package", None);
        fixture.relation(RelationKind::Installs, "package", "installed", None);
        fixture.relation(RelationKind::Contains, "package", "embedded", None);
        fixture.relation(
            RelationKind::DeliversMaterial,
            "material-source",
            "material-delivered",
            None,
        );
        fixture.relation(
            RelationKind::Packages,
            "material-delivered",
            "package",
            None,
        );
        for target in ["generated", "unsigned", "signed", "installed", "embedded"] {
            fixture.relation(
                RelationKind::Covers,
                "material-delivered",
                target,
                Some(CoverageScope::SpecificComponent),
            );
        }
        fixture.obligation(
            "source",
            ObligationKind::SourceIdentity,
            Applicability::Required,
        );
        fixture.obligation(
            "unsigned",
            ObligationKind::SignatureBinding,
            Applicability::Required,
        );
        fixture.obligation(
            "package",
            ObligationKind::PackageObservation,
            Applicability::Required,
        );
        for target in ["generated", "unsigned", "signed", "installed", "embedded"] {
            fixture.obligation(
                target,
                ObligationKind::MaterialCoverage,
                Applicability::Required,
            );
        }
        fixture.manifest
    }

    fn has(result: &ValidationResult, category: Category) -> bool {
        result.categories.contains(&category)
    }

    #[test]
    fn c1_consistent_synthetic_graph_is_contract_only() {
        let result = validate(&valid_fixture());
        assert_eq!(result.verdict, Verdict::ContractConsistent);
        assert!(result.categories.is_empty());
    }

    #[test]
    fn c2_duplicate_dangling_wrong_role_self_and_cycles_reject() {
        let mut empty_id = valid_fixture();
        empty_id.records[0].id.clear();
        assert!(has(&validate(&empty_id), Category::EmptyId));

        let mut duplicate = valid_fixture();
        duplicate.records.push(duplicate.records[0].clone());
        assert_eq!(validate(&duplicate).verdict, Verdict::Reject);
        assert!(has(&validate(&duplicate), Category::DuplicateId));

        let mut dangling = valid_fixture();
        dangling.relations[0].to = RelationTarget::Record("missing-id".into());
        assert!(has(&validate(&dangling), Category::MissingReference));

        let mut wrong_role = valid_fixture();
        wrong_role.relations[0].to = RelationTarget::Record("package".into());
        assert!(has(&validate(&wrong_role), Category::WrongRoleReference));

        let mut self_containment = valid_fixture();
        let evidence_ref = self_containment.relations[6].evidence_ref.clone();
        self_containment.relations.push(Relation {
            kind: RelationKind::Contains,
            from: "embedded".into(),
            to: RelationTarget::Record("embedded".into()),
            evidence_ref,
            coverage_scope: None,
        });
        assert!(has(&validate(&self_containment), Category::RelationCycle));

        let mut cycle = valid_fixture();
        let mut generated_child = cycle
            .records
            .iter()
            .find(|record| record.id == "generated")
            .unwrap()
            .clone();
        generated_child.id = "generated-child".into();
        cycle.records.push(generated_child);
        let evidence_ref = cycle.relations[0].evidence_ref.clone();
        cycle.relations.push(Relation {
            kind: RelationKind::Produces,
            from: "generated".into(),
            to: RelationTarget::Record("generated-child".into()),
            evidence_ref: evidence_ref.clone(),
            coverage_scope: None,
        });
        cycle.relations.push(Relation {
            kind: RelationKind::Produces,
            from: "generated-child".into(),
            to: RelationTarget::Record("generated".into()),
            evidence_ref,
            coverage_scope: None,
        });
        assert!(has(&validate(&cycle), Category::RelationCycle));

        let mut containment_cycle = valid_fixture();
        let mut embedded_child = containment_cycle
            .records
            .iter()
            .find(|record| record.id == "embedded")
            .unwrap()
            .clone();
        embedded_child.id = "embedded-child".into();
        containment_cycle.records.push(embedded_child);
        let evidence_ref = containment_cycle.relations[6].evidence_ref.clone();
        containment_cycle.relations.push(Relation {
            kind: RelationKind::Contains,
            from: "embedded".into(),
            to: RelationTarget::Record("embedded-child".into()),
            evidence_ref: evidence_ref.clone(),
            coverage_scope: None,
        });
        containment_cycle.relations.push(Relation {
            kind: RelationKind::Contains,
            from: "embedded-child".into(),
            to: RelationTarget::Record("embedded".into()),
            evidence_ref,
            coverage_scope: None,
        });
        assert!(has(&validate(&containment_cycle), Category::RelationCycle));
    }

    #[test]
    fn c3_conflicting_digest_or_length_for_same_object_rejects() {
        let mut digest = valid_fixture();
        let mut clone = digest
            .records
            .iter()
            .find(|record| record.id == "source")
            .unwrap()
            .clone();
        if let ByteClaim::Observed(identity) = &mut clone.bytes {
            identity.sha256 = "a".repeat(64);
        }
        clone.id = "source-copy".into();
        digest.records.push(clone);
        assert!(has(&validate(&digest), Category::IdentityConflict));

        let mut length = valid_fixture();
        let mut clone = length
            .records
            .iter()
            .find(|record| record.id == "source")
            .unwrap()
            .clone();
        if let ByteClaim::Observed(identity) = &mut clone.bytes {
            identity.length += 1;
        }
        clone.id = "source-copy".into();
        length.records.push(clone);
        assert!(has(&validate(&length), Category::IdentityConflict));
    }

    #[test]
    fn c4_material_delivery_identity_and_explicit_target_coverage_are_required() {
        let mut changed = valid_fixture();
        let record = changed
            .records
            .iter_mut()
            .find(|record| record.id == "material-delivered")
            .unwrap();
        if let ByteClaim::Observed(identity) = &mut record.bytes {
            identity.sha256 = "a".repeat(64);
        }
        assert!(has(&validate(&changed), Category::IdentityConflict));

        let mut missing = valid_fixture();
        missing.relations.retain(|relation| {
            !(relation.kind == RelationKind::Covers
                && relation.to == RelationTarget::Record("installed".into()))
        });
        assert!(has(&validate(&missing), Category::MissingMaterialCoverage));

        let mut wrong = valid_fixture();
        let cover = wrong
            .relations
            .iter_mut()
            .find(|relation| {
                relation.kind == RelationKind::Covers
                    && relation.to == RelationTarget::Record("installed".into())
            })
            .unwrap();
        cover.to = RelationTarget::Record("source".into());
        assert!(has(&validate(&wrong), Category::WrongRoleReference));
    }

    #[test]
    fn c5_embedded_material_requires_specific_coverage() {
        let mut missing = valid_fixture();
        missing.relations.retain(|relation| {
            !(relation.kind == RelationKind::Covers
                && relation.to == RelationTarget::Record("embedded".into()))
        });
        assert!(has(&validate(&missing), Category::MissingMaterialCoverage));

        let mut broad = valid_fixture();
        let cover = broad
            .relations
            .iter_mut()
            .find(|relation| {
                relation.kind == RelationKind::Covers
                    && relation.to == RelationTarget::Record("embedded".into())
            })
            .unwrap();
        cover.coverage_scope = Some(CoverageScope::BroadProduct);
        assert!(has(&validate(&broad), Category::BroadMaterialCoverage));
    }

    #[test]
    fn c6_tool_and_generated_output_roles_are_distinct() {
        let mut tool_packaged = valid_fixture();
        tool_packaged.relations.push(Relation {
            kind: RelationKind::Packages,
            from: "tool".into(),
            to: RelationTarget::Record("package".into()),
            evidence_ref: Some("evidence-0".into()),
            coverage_scope: None,
        });
        assert!(has(
            &validate(&tool_packaged),
            Category::InvalidToolPayloadRole
        ));

        let mut orphan = valid_fixture();
        orphan.relations.retain(|relation| {
            !(relation.kind == RelationKind::Produces
                && relation.to == RelationTarget::Record("generated".into()))
        });
        assert!(has(&validate(&orphan), Category::MissingRequiredRelation));
    }

    #[test]
    fn c7_noncanonical_or_unsafe_windows_destinations_reject() {
        for path in [
            "C:/file.bin",
            "C:file.bin",
            "//host/share/file.bin",
            "\\\\?\\C:\\file.bin",
            "../file.bin",
            "dir/../file.bin",
            "dir//file.bin",
            "/rooted.bin",
            "dir/file.bin:stream",
            "dir/file\0.bin",
            "dir/control\u{7f}.bin",
            "dir/CON",
            "dir/con.txt",
            "dir/LPT1.log",
            "dir/name.",
            "dir/name ",
            "dir\\name.bin",
            "dir/naïve.bin",
        ] {
            let mut manifest = valid_fixture();
            manifest
                .records
                .iter_mut()
                .find(|record| record.id == "installed")
                .unwrap()
                .destination
                .as_mut()
                .unwrap()
                .path = path.into();
            assert!(has(&validate(&manifest), Category::UnsafeDestination));
        }

        let mut unsupported_root = valid_fixture();
        unsupported_root
            .records
            .iter_mut()
            .find(|record| record.id == "installed")
            .unwrap()
            .destination
            .as_mut()
            .unwrap()
            .root = RootClaim::Unsupported;
        let result = validate(&unsupported_root);
        assert_eq!(result.verdict, Verdict::Reject);
        assert!(has(&result, Category::UnsupportedRoot));

        let mut invalid_root_symbol = valid_fixture();
        invalid_root_symbol
            .records
            .iter_mut()
            .find(|record| record.id == "installed")
            .unwrap()
            .destination
            .as_mut()
            .unwrap()
            .root = RootClaim::ApprovedSymbol("root/a".into());
        assert_eq!(validate(&invalid_root_symbol).verdict, Verdict::Reject);
        assert!(has(
            &validate(&invalid_root_symbol),
            Category::UnsupportedRoot
        ));
    }

    #[test]
    fn c8_case_trailing_duplicate_and_prefix_collisions_cross_roles_reject() {
        let mut case = valid_fixture();
        case.records
            .iter_mut()
            .find(|record| record.id == "material-delivered")
            .unwrap()
            .destination
            .as_mut()
            .unwrap()
            .path = "BIN/NEXTFO.DLL".into();
        assert!(has(&validate(&case), Category::DestinationCollision));

        let mut trailing = valid_fixture();
        trailing
            .records
            .iter_mut()
            .find(|record| record.id == "material-delivered")
            .unwrap()
            .destination
            .as_mut()
            .unwrap()
            .path = "licenses/pbl.txt.".into();
        assert!(has(&validate(&trailing), Category::UnsafeDestination));

        let mut trailing_space = valid_fixture();
        trailing_space
            .records
            .iter_mut()
            .find(|record| record.id == "material-delivered")
            .unwrap()
            .destination
            .as_mut()
            .unwrap()
            .path = "licenses/pbl.txt ".into();
        assert!(has(&validate(&trailing_space), Category::UnsafeDestination));

        let mut duplicate = valid_fixture();
        duplicate
            .records
            .iter_mut()
            .find(|record| record.id == "material-delivered")
            .unwrap()
            .destination
            .as_mut()
            .unwrap()
            .path = "bin/nextfo.dll".into();
        assert!(has(&validate(&duplicate), Category::DestinationCollision));

        let mut prefix = valid_fixture();
        prefix
            .records
            .iter_mut()
            .find(|record| record.id == "material-delivered")
            .unwrap()
            .destination
            .as_mut()
            .unwrap()
            .path = "bin/nextfo.dll/licenses.txt".into();
        assert!(has(&validate(&prefix), Category::DestinationCollision));

        let mut separate_roots = valid_fixture();
        let material = separate_roots
            .records
            .iter_mut()
            .find(|record| record.id == "material-delivered")
            .unwrap();
        let destination = material.destination.as_mut().unwrap();
        destination.root = RootClaim::ApprovedSymbol("root-b".into());
        destination.path = "bin/nextfo.dll".into();
        assert!(!has(
            &validate(&separate_roots),
            Category::DestinationCollision
        ));
    }

    #[test]
    fn c9_unknown_source_signature_material_and_package_observation_hold() {
        let mut source = valid_fixture();
        source
            .records
            .iter_mut()
            .find(|record| record.id == "source")
            .unwrap()
            .bytes = ByteClaim::Unknown;
        assert_eq!(validate(&source).verdict, Verdict::Hold);
        assert!(has(&validate(&source), Category::UnknownEvidence));

        let mut signature = valid_fixture();
        signature
            .obligations
            .iter_mut()
            .find(|obligation| obligation.kind == ObligationKind::SignatureBinding)
            .unwrap()
            .applicability = Applicability::Unknown;
        assert_eq!(validate(&signature).verdict, Verdict::Hold);

        let mut material = valid_fixture();
        material
            .obligations
            .iter_mut()
            .find(|obligation| {
                obligation.subject == "installed"
                    && obligation.kind == ObligationKind::MaterialCoverage
            })
            .unwrap()
            .applicability = Applicability::Unknown;
        assert_eq!(validate(&material).verdict, Verdict::Hold);

        let mut package = valid_fixture();
        package
            .records
            .iter_mut()
            .find(|record| record.id == "package")
            .unwrap()
            .bytes = ByteClaim::Unknown;
        assert_eq!(validate(&package).verdict, Verdict::Hold);

        let mut missing_applicability = valid_fixture();
        missing_applicability.obligations.retain(|obligation| {
            !(obligation.subject == "installed"
                && obligation.kind == ObligationKind::MaterialCoverage)
        });
        let result = validate(&missing_applicability);
        assert_eq!(result.verdict, Verdict::Hold);
        assert!(has(&result, Category::MissingApplicability));

        let mut unknown_root = valid_fixture();
        unknown_root
            .records
            .iter_mut()
            .find(|record| record.id == "installed")
            .unwrap()
            .destination
            .as_mut()
            .unwrap()
            .root = RootClaim::Unknown;
        let result = validate(&unknown_root);
        assert_eq!(result.verdict, Verdict::Hold);
        assert!(has(&result, Category::UnknownRoot));
    }

    #[test]
    fn unsupported_schema_version_fails_closed_with_hold() {
        let mut manifest = valid_fixture();
        manifest.schema_version += 1;
        let result = validate(&manifest);
        assert_eq!(result.verdict, Verdict::Hold);
        assert!(has(&result, Category::UnsupportedSchema));
    }

    #[test]
    fn c10_required_signature_without_unsigned_to_signed_binding_rejects() {
        let mut manifest = valid_fixture();
        manifest
            .relations
            .retain(|relation| relation.kind != RelationKind::Signs);
        assert_eq!(validate(&manifest).verdict, Verdict::Reject);
        assert!(has(&validate(&manifest), Category::MissingRequiredRelation));

        let mut missing_signed_identity = valid_fixture();
        missing_signed_identity
            .records
            .iter_mut()
            .find(|record| record.id == "signed")
            .unwrap()
            .bytes = ByteClaim::Unknown;
        let result = validate(&missing_signed_identity);
        assert_eq!(result.verdict, Verdict::Reject);
        assert!(has(&result, Category::MissingSignedIdentity));
    }

    #[test]
    fn c11_role_scoped_not_applicable_is_limited_hold() {
        let mut manifest = valid_fixture();
        let evidence_ref = manifest
            .relations
            .iter()
            .find_map(|relation| relation.evidence_ref.clone())
            .unwrap();
        let material = manifest
            .obligations
            .iter_mut()
            .find(|obligation| {
                obligation.subject == "installed"
                    && obligation.kind == ObligationKind::MaterialCoverage
            })
            .unwrap();
        material.applicability = Applicability::NotApplicable {
            scope: Role::InstalledFile,
            evidence_ref,
        };
        let result = validate(&manifest);
        assert_eq!(result.verdict, Verdict::Hold);
        assert!(has(&result, Category::NotApplicableLimited));
    }

    #[test]
    fn c12_complete_synthetic_graph_never_means_release_accepted() {
        let result = validate(&valid_fixture());
        assert_eq!(result.verdict, Verdict::ContractConsistent);
        assert_eq!(result.categories, Vec::<Category>::new());
        assert!(!result
            .categories
            .iter()
            .any(|category| category.code() == "release_accepted"));
    }

    #[test]
    fn fixed_categories_do_not_reveal_caller_data() {
        let mut manifest = valid_fixture();
        let secret_path = "PRIVATE/sentinel-secret-path";
        manifest
            .records
            .iter_mut()
            .find(|record| record.id == "installed")
            .unwrap()
            .destination
            .as_mut()
            .unwrap()
            .path = secret_path.into();
        let summary = format!("{:?}", validate(&manifest));
        assert!(!summary.contains(secret_path));
        assert!(!summary.contains("installed-bytes"));
    }
}
