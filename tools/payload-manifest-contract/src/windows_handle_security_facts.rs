//! Bounded owner/DACL observations from a caller-owned `READ_CONTROL` handle.
//!
//! The facts are not an access decision, trusted-root proof, path-opening
//! provenance, or an atomic snapshot with other handle observations.

use std::fs::File;
use std::marker::PhantomData;
use std::mem::{offset_of, size_of};

const MAX_DESCRIPTOR_BYTES: usize = 65_536;
const MAX_SID_SUBAUTHORITIES: u8 = 15;
const MAX_SID_BYTES: usize = 68;
/// Upper bound on parsed ACEs. The ACL size field is u16 and every ACE is
/// range-checked inside it, so parsing is already byte-bounded; this cap
/// only bounds allocation. 1024 stays well inside the byte bound while
/// not refusing real-world DACLs with a few hundred entries (I-19).
const MAX_ACE_COUNT: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservationErrorKind {
    QueryFailed,
    ReleaseUnconfirmed,
    InvalidDescriptor,
    UnsupportedDescriptor,
    DescriptorTooLarge,
    MalformedDescriptor,
    UnsupportedAce,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseStatus {
    NotApplicable,
    Released,
    Unconfirmed,
}

/// Fixed, non-sensitive error classification. It contains no path, SID or OS
/// error text. `release_status` preserves a primary parse/query failure when
/// cleanup could not be confirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecurityObservationError {
    kind: ObservationErrorKind,
    release_status: ReleaseStatus,
}

impl SecurityObservationError {
    fn new(kind: ObservationErrorKind, release_status: ReleaseStatus) -> Self {
        Self {
            kind,
            release_status,
        }
    }

    pub fn kind(&self) -> ObservationErrorKind {
        self.kind
    }

    pub fn release_status(&self) -> ReleaseStatus {
        self.release_status
    }
}

/// Owned binary SID bytes. No textual account lookup or formatting is done.
#[derive(Clone, PartialEq, Eq)]
pub struct SidBytes(Vec<u8>);

impl SidBytes {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DaclState {
    Absent,
    Null,
    Empty,
    Populated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessAceKind {
    Allow,
    Deny,
}

#[derive(Clone, PartialEq, Eq)]
pub struct AccessAce {
    kind: AccessAceKind,
    flags: u8,
    mask: u32,
    trustee: SidBytes,
}

impl AccessAce {
    pub fn kind(&self) -> AccessAceKind {
        self.kind
    }

    pub fn flags(&self) -> u8 {
        self.flags
    }

    pub fn mask(&self) -> u32 {
        self.mask
    }

    pub fn trustee(&self) -> &SidBytes {
        &self.trustee
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct DaclObservation {
    state: DaclState,
    aces: Vec<AccessAce>,
}

impl DaclObservation {
    pub fn state(&self) -> DaclState {
        self.state
    }

    pub fn aces(&self) -> &[AccessAce] {
        &self.aces
    }
}

/// Bounded owner/DACL field observations retained with the source handle
/// borrow. This value does not evaluate any ACE or authorize an operation.
#[derive(Clone, PartialEq, Eq)]
pub struct HandleSecurityFacts<'file> {
    owner: Option<SidBytes>,
    dacl: DaclObservation,
    dacl_protected: bool,
    _file_borrow: PhantomData<&'file File>,
}

impl HandleSecurityFacts<'_> {
    pub fn owner(&self) -> Option<&SidBytes> {
        self.owner.as_ref()
    }

    pub fn dacl(&self) -> &DaclObservation {
        &self.dacl
    }

    /// Whether the descriptor reports `SE_DACL_PROTECTED`.
    pub fn dacl_protected(&self) -> bool {
        self.dacl_protected
    }

    #[cfg(all(test, feature = "protected-transaction-storage"))]
    pub(crate) fn synthetic_for_policy_test(
        owner: Option<Vec<u8>>,
        dacl_state: DaclState,
        dacl_protected: bool,
        aces: Vec<(AccessAceKind, u8, u32, Vec<u8>)>,
    ) -> HandleSecurityFacts<'static> {
        HandleSecurityFacts {
            owner: owner.map(SidBytes),
            dacl: DaclObservation {
                state: dacl_state,
                aces: aces
                    .into_iter()
                    .map(|(kind, flags, mask, trustee)| AccessAce {
                        kind,
                        flags,
                        mask,
                        trustee: SidBytes(trustee),
                    })
                    .collect(),
            },
            dacl_protected,
            _file_borrow: PhantomData,
        }
    }
}

fn checked_range(
    bytes: &[u8],
    start: usize,
    length: usize,
) -> Result<std::ops::Range<usize>, ObservationErrorKind> {
    let end = start
        .checked_add(length)
        .ok_or(ObservationErrorKind::MalformedDescriptor)?;
    if end > bytes.len() {
        return Err(ObservationErrorKind::MalformedDescriptor);
    }
    Ok(start..end)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, ObservationErrorKind> {
    let range = checked_range(bytes, offset, std::mem::size_of::<u16>())?;
    Ok(u16::from_le_bytes([
        bytes[range.start],
        bytes[range.start + 1],
    ]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, ObservationErrorKind> {
    let range = checked_range(bytes, offset, std::mem::size_of::<u32>())?;
    Ok(u32::from_le_bytes([
        bytes[range.start],
        bytes[range.start + 1],
        bytes[range.start + 2],
        bytes[range.start + 3],
    ]))
}

fn parse_sid(
    bytes: &[u8],
    offset: usize,
    enclosing_end: usize,
) -> Result<(SidBytes, usize), ObservationErrorKind> {
    use windows_sys::Win32::Security::{SECURITY_MAX_SID_SIZE, SID};

    let revision_offset = offset_of!(SID, Revision);
    let count_offset = offset_of!(SID, SubAuthorityCount);
    let subauthority_offset = offset_of!(SID, SubAuthority);
    let header = subauthority_offset;
    let base = offset
        .checked_add(header)
        .ok_or(ObservationErrorKind::MalformedDescriptor)?;
    let revision_at = offset
        .checked_add(revision_offset)
        .ok_or(ObservationErrorKind::MalformedDescriptor)?;
    if base > enclosing_end || bytes.get(revision_at) != Some(&1) {
        return Err(ObservationErrorKind::MalformedDescriptor);
    }
    let count = *bytes
        .get(offset + count_offset)
        .ok_or(ObservationErrorKind::MalformedDescriptor)?;
    if count > MAX_SID_SUBAUTHORITIES {
        return Err(ObservationErrorKind::MalformedDescriptor);
    }
    let length = header
        .checked_add(usize::from(count) * std::mem::size_of::<u32>())
        .ok_or(ObservationErrorKind::MalformedDescriptor)?;
    if length > MAX_SID_BYTES || length > SECURITY_MAX_SID_SIZE as usize {
        return Err(ObservationErrorKind::MalformedDescriptor);
    }
    let range = checked_range(bytes, offset, length)?;
    if range.end > enclosing_end {
        return Err(ObservationErrorKind::MalformedDescriptor);
    }
    Ok((SidBytes(bytes[range.clone()].to_vec()), range.end))
}

fn parse_acl(bytes: &[u8], offset: usize) -> Result<DaclObservation, ObservationErrorKind> {
    use windows_sys::Win32::Security::{ACL, ACL_REVISION, ACL_REVISION_DS};

    let revision_offset = offset_of!(ACL, AclRevision);
    let size_offset = offset_of!(ACL, AclSize);
    let count_offset = offset_of!(ACL, AceCount);
    let acl_header_size = size_of::<ACL>();
    let header_range = checked_range(bytes, offset, acl_header_size)?;
    let revision = bytes[header_range.start + revision_offset];
    if revision != ACL_REVISION as u8 && revision != ACL_REVISION_DS as u8 {
        return Err(ObservationErrorKind::UnsupportedDescriptor);
    }
    let acl_size = usize::from(read_u16(bytes, offset + size_offset)?);
    if acl_size < acl_header_size {
        return Err(ObservationErrorKind::MalformedDescriptor);
    }
    let acl_range = checked_range(bytes, offset, acl_size)?;
    let count = usize::from(read_u16(bytes, offset + count_offset)?);
    if count > MAX_ACE_COUNT {
        return Err(ObservationErrorKind::UnsupportedDescriptor);
    }

    let mut cursor = acl_range.start + acl_header_size;
    let mut aces = Vec::with_capacity(count);
    for _ in 0..count {
        use windows_sys::Win32::Security::{ACCESS_ALLOWED_ACE, ACE_HEADER};

        let header = checked_range(bytes, cursor, size_of::<ACE_HEADER>())?;
        let ace_type = bytes[header.start + offset_of!(ACE_HEADER, AceType)];
        let flags = bytes[header.start + offset_of!(ACE_HEADER, AceFlags)];
        let ace_size = usize::from(read_u16(bytes, cursor + offset_of!(ACE_HEADER, AceSize))?);
        if ace_size < size_of::<ACE_HEADER>() {
            return Err(ObservationErrorKind::MalformedDescriptor);
        }
        let ace_range = checked_range(bytes, cursor, ace_size)?;
        if ace_range.end > acl_range.end {
            return Err(ObservationErrorKind::MalformedDescriptor);
        }
        let kind = match ace_type {
            0 => AccessAceKind::Allow, // ACCESS_ALLOWED_ACE_TYPE
            1 => AccessAceKind::Deny,  // ACCESS_DENIED_ACE_TYPE
            _ => return Err(ObservationErrorKind::UnsupportedAce),
        };
        let mask_offset = offset_of!(ACCESS_ALLOWED_ACE, Mask);
        let sid_offset = offset_of!(ACCESS_ALLOWED_ACE, SidStart);
        if ace_size < sid_offset {
            return Err(ObservationErrorKind::MalformedDescriptor);
        }
        let mask = read_u32(bytes, cursor + mask_offset)?;
        let (trustee, sid_end) = parse_sid(bytes, cursor + sid_offset, ace_range.end)?;
        if sid_end != ace_range.end {
            return Err(ObservationErrorKind::MalformedDescriptor);
        }
        aces.push(AccessAce {
            kind,
            flags,
            mask,
            trustee,
        });
        cursor = ace_range.end;
    }
    let state = if count == 0 {
        DaclState::Empty
    } else {
        DaclState::Populated
    };
    Ok(DaclObservation { state, aces })
}

fn parse_relative_descriptor(
    bytes: &[u8],
) -> Result<(Option<SidBytes>, DaclObservation, bool), ObservationErrorKind> {
    use windows_sys::Win32::Security::{
        SECURITY_DESCRIPTOR_CONTROL, SECURITY_DESCRIPTOR_RELATIVE, SE_DACL_PRESENT,
        SE_DACL_PROTECTED, SE_SELF_RELATIVE,
    };

    let header_size = size_of::<SECURITY_DESCRIPTOR_RELATIVE>();
    if bytes.len() > MAX_DESCRIPTOR_BYTES {
        return Err(ObservationErrorKind::DescriptorTooLarge);
    }
    if bytes.len() < header_size {
        return Err(ObservationErrorKind::MalformedDescriptor);
    }
    let revision_offset = offset_of!(SECURITY_DESCRIPTOR_RELATIVE, Revision);
    let control_offset = offset_of!(SECURITY_DESCRIPTOR_RELATIVE, Control);
    let owner_offset = offset_of!(SECURITY_DESCRIPTOR_RELATIVE, Owner);
    let dacl_offset = offset_of!(SECURITY_DESCRIPTOR_RELATIVE, Dacl);
    if bytes[revision_offset] != 1 {
        return Err(ObservationErrorKind::UnsupportedDescriptor);
    }
    let control: SECURITY_DESCRIPTOR_CONTROL = read_u16(bytes, control_offset)?;
    if control & SE_SELF_RELATIVE == 0 {
        return Err(ObservationErrorKind::UnsupportedDescriptor);
    }
    let owner_at = read_u32(bytes, owner_offset)? as usize;
    let dacl_protected = control & SE_DACL_PROTECTED != 0;
    let owner = if owner_at == 0 {
        None
    } else {
        if owner_at < header_size || !owner_at.is_multiple_of(size_of::<u32>()) {
            return Err(ObservationErrorKind::MalformedDescriptor);
        }
        Some(parse_sid(bytes, owner_at, bytes.len())?.0)
    };
    if control & SE_DACL_PRESENT == 0 {
        return Ok((
            owner,
            DaclObservation {
                state: DaclState::Absent,
                aces: Vec::new(),
            },
            dacl_protected,
        ));
    }
    let dacl_at = read_u32(bytes, dacl_offset)? as usize;
    if dacl_at == 0 {
        return Ok((
            owner,
            DaclObservation {
                state: DaclState::Null,
                aces: Vec::new(),
            },
            dacl_protected,
        ));
    }
    if dacl_at < header_size || !dacl_at.is_multiple_of(size_of::<u32>()) {
        return Err(ObservationErrorKind::MalformedDescriptor);
    }
    Ok((owner, parse_acl(bytes, dacl_at)?, dacl_protected))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AllocationState {
    Owned,
    Attempted,
    Released,
    Unconfirmed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AcquisitionDecision {
    QueryFailedNoOutput,
    QueryFailedUnownedOutput,
    MissingDescriptor,
    OwnDescriptor,
}

fn acquisition_decision(query_succeeded: bool, has_output_pointer: bool) -> AcquisitionDecision {
    match (query_succeeded, has_output_pointer) {
        (false, false) => AcquisitionDecision::QueryFailedNoOutput,
        (false, true) => AcquisitionDecision::QueryFailedUnownedOutput,
        (true, false) => AcquisitionDecision::MissingDescriptor,
        (true, true) => AcquisitionDecision::OwnDescriptor,
    }
}

/// The native and fake cleanup paths share this one-shot transition. A failed
/// release is sticky; later Drop or retry paths cannot claim it succeeded.
struct ReleaseOnce(AllocationState);

impl ReleaseOnce {
    fn new() -> Self {
        Self(AllocationState::Owned)
    }

    fn release(&mut self, release: impl FnOnce() -> bool) -> ReleaseStatus {
        if self.0 != AllocationState::Owned {
            return match self.0 {
                AllocationState::Released => ReleaseStatus::Released,
                AllocationState::Unconfirmed | AllocationState::Attempted => {
                    ReleaseStatus::Unconfirmed
                }
                AllocationState::Owned => unreachable!(),
            };
        }
        self.0 = AllocationState::Attempted;
        if release() {
            self.0 = AllocationState::Released;
            ReleaseStatus::Released
        } else {
            self.0 = AllocationState::Unconfirmed;
            ReleaseStatus::Unconfirmed
        }
    }

    fn is_owned(&self) -> bool {
        self.0 == AllocationState::Owned
    }
}

fn parse_after_release<T>(
    copied: Result<Vec<u8>, ObservationErrorKind>,
    release: impl FnOnce() -> ReleaseStatus,
    parse: impl FnOnce(&[u8]) -> Result<T, ObservationErrorKind>,
) -> Result<T, SecurityObservationError> {
    let release_status = release();
    let bytes = copied.map_err(|kind| SecurityObservationError::new(kind, release_status))?;
    if release_status != ReleaseStatus::Released {
        return Err(SecurityObservationError::new(
            ObservationErrorKind::ReleaseUnconfirmed,
            ReleaseStatus::Unconfirmed,
        ));
    }
    parse(&bytes).map_err(|kind| SecurityObservationError::new(kind, ReleaseStatus::Released))
}

#[cfg(all(windows, feature = "windows-handle-security-facts"))]
struct NativeDescriptorAllocation {
    pointer: std::ptr::NonNull<std::ffi::c_void>,
    release: ReleaseOnce,
}

#[cfg(all(windows, feature = "windows-handle-security-facts"))]
impl NativeDescriptorAllocation {
    fn release_once(&mut self) -> ReleaseStatus {
        use windows_sys::Win32::Foundation::LocalFree;

        let pointer = self.pointer.as_ptr();
        // SAFETY: GetSecurityInfo allocated this descriptor, and this owner is
        // its unique LocalFree owner. The component pointers borrow from it.
        self.release
            .release(|| unsafe { LocalFree(pointer).is_null() })
    }

    fn preserve_after_failed_release(self) {
        // Keep both allocation bookkeeping and the native allocation itself
        // for process lifetime; no path can retry or claim clean.
        let _retained = Box::into_raw(Box::new(self));
    }
}

#[cfg(all(windows, feature = "windows-handle-security-facts"))]
impl Drop for NativeDescriptorAllocation {
    fn drop(&mut self) {
        if self.release.is_owned() {
            let _ = self.release_once();
        }
    }
}

#[cfg(all(windows, feature = "windows-handle-security-facts"))]
fn copy_native_descriptor(
    allocation: &NativeDescriptorAllocation,
) -> Result<Vec<u8>, ObservationErrorKind> {
    use windows_sys::Win32::Security::{
        GetSecurityDescriptorControl, GetSecurityDescriptorLength, IsValidSecurityDescriptor,
        SE_SELF_RELATIVE,
    };

    let descriptor = allocation.pointer.as_ptr();
    // SAFETY: pointer is the live descriptor returned by GetSecurityInfo and
    // remains owned for the duration of validation/copy.
    if unsafe { IsValidSecurityDescriptor(descriptor) } == 0 {
        return Err(ObservationErrorKind::InvalidDescriptor);
    }
    let mut control = 0u16;
    let mut revision = 0u32;
    // SAFETY: descriptor was validated above; output pointers reference live
    // local values with the SDK-declared widths.
    if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
        return Err(ObservationErrorKind::InvalidDescriptor);
    }
    if revision != 1 || control & SE_SELF_RELATIVE == 0 {
        return Err(ObservationErrorKind::UnsupportedDescriptor);
    }
    // The API documentation leaves the returned length undefined for an
    // invalid descriptor, so this call deliberately follows validation.
    // SAFETY: descriptor has passed IsValidSecurityDescriptor and is live.
    let length = unsafe { GetSecurityDescriptorLength(descriptor) } as usize;
    if length > MAX_DESCRIPTOR_BYTES {
        return Err(ObservationErrorKind::DescriptorTooLarge);
    }
    if length < size_of::<windows_sys::Win32::Security::SECURITY_DESCRIPTOR_RELATIVE>() {
        return Err(ObservationErrorKind::MalformedDescriptor);
    }
    let mut copied = Vec::new();
    copied
        .try_reserve_exact(length)
        .map_err(|_| ObservationErrorKind::DescriptorTooLarge)?;
    // SAFETY: the validated descriptor reports `length` bytes, which is
    // bounded above, and the allocation remains live until after this copy.
    let source = unsafe { std::slice::from_raw_parts(descriptor.cast::<u8>(), length) };
    copied.extend_from_slice(source);
    Ok(copied)
}

#[cfg(all(windows, feature = "windows-handle-security-facts"))]
/// Observe the owner and bounded DACL bytes from a caller-owned handle opened
/// with `READ_CONTROL`. This is not an access check, trust policy, or path
/// provenance result. The descriptor returned by Windows is copied before its
/// single allocation is released; its owner/DACL component pointers are never
/// freed separately. Raw SIDs are not formatted.
///
/// ```compile_fail
/// use std::fs::File;
/// use nextfo_payload_manifest_contract::windows_handle_security_facts::observe_handle_security;
/// let facts = {
///     let file = File::open("caller-selected-path").unwrap();
///     observe_handle_security(&file).unwrap()
/// };
/// let _ = facts.dacl().state();
/// ```
pub fn observe_handle_security<'file>(
    file: &'file File,
) -> Result<HandleSecurityFacts<'file>, SecurityObservationError> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HANDLE};
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION};

    let handle = file.as_raw_handle() as HANDLE;
    let mut descriptor = std::ptr::null_mut();
    // SAFETY: `file` owns a live caller-supplied handle for the duration of
    // this call. All component-output pointers are null, and only the single
    // returned security descriptor allocation is owned/freed here. The API
    // only reads metadata from this handle; the handle is never closed.
    let status = unsafe {
        GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    let has_output_pointer = !descriptor.is_null();
    let pointer = match acquisition_decision(status == ERROR_SUCCESS, has_output_pointer) {
        AcquisitionDecision::QueryFailedNoOutput => {
            return Err(SecurityObservationError::new(
                ObservationErrorKind::QueryFailed,
                ReleaseStatus::NotApplicable,
            ));
        }
        AcquisitionDecision::QueryFailedUnownedOutput => {
            return Err(SecurityObservationError::new(
                ObservationErrorKind::QueryFailed,
                ReleaseStatus::Unconfirmed,
            ));
        }
        AcquisitionDecision::MissingDescriptor => {
            return Err(SecurityObservationError::new(
                ObservationErrorKind::InvalidDescriptor,
                ReleaseStatus::NotApplicable,
            ));
        }
        AcquisitionDecision::OwnDescriptor => {
            // A nonnull output becomes owned only on the API's success result.
            // SAFETY: that success establishes the documented single SD allocation.
            std::ptr::NonNull::new(descriptor).expect("checked nonnull output")
        }
    };
    let mut allocation = NativeDescriptorAllocation {
        pointer,
        release: ReleaseOnce::new(),
    };
    let copied = copy_native_descriptor(&allocation);
    let mut release_unconfirmed = false;
    let parsed = parse_after_release(
        copied,
        || {
            let status = allocation.release_once();
            release_unconfirmed = status == ReleaseStatus::Unconfirmed;
            status
        },
        parse_relative_descriptor,
    );
    if release_unconfirmed {
        allocation.preserve_after_failed_release();
    }
    let (owner, dacl, dacl_protected) = parsed?;
    Ok(HandleSecurityFacts {
        owner,
        dacl,
        dacl_protected,
        _file_borrow: PhantomData,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::fs::{self, OpenOptions};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    const SD_HEADER: usize = 20;
    const DACL_PRESENT: u16 = 0x0004;
    const SELF_RELATIVE: u16 = 0x8000;
    const DACL_PROTECTED: u16 = 0x1000;

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn sid(sub: u32) -> Vec<u8> {
        let mut bytes = vec![1, 1, 0, 0, 0, 0, 0, 5];
        bytes.extend_from_slice(&sub.to_le_bytes());
        bytes
    }

    fn empty_descriptor(dacl_present: bool) -> Vec<u8> {
        let mut bytes = vec![0; SD_HEADER];
        bytes[0] = 1;
        let control = SELF_RELATIVE | if dacl_present { DACL_PRESENT } else { 0 };
        put_u16(&mut bytes, 2, control);
        bytes
    }

    fn with_acl(ace_bodies: &[Vec<u8>]) -> Vec<u8> {
        let owner = sid(18);
        let owner_offset = SD_HEADER;
        let acl_offset = owner_offset + owner.len();
        let acl_len = 8 + ace_bodies.iter().map(Vec::len).sum::<usize>();
        let mut bytes = vec![0; acl_offset + acl_len];
        bytes[0] = 1;
        put_u16(&mut bytes, 2, SELF_RELATIVE | DACL_PRESENT);
        put_u32(&mut bytes, 4, owner_offset as u32);
        put_u32(&mut bytes, 16, acl_offset as u32);
        bytes[owner_offset..acl_offset].copy_from_slice(&owner);
        bytes[acl_offset] = 2;
        put_u16(&mut bytes, acl_offset + 2, acl_len as u16);
        put_u16(&mut bytes, acl_offset + 4, ace_bodies.len() as u16);
        let mut cursor = acl_offset + 8;
        for ace in ace_bodies {
            bytes[cursor..cursor + ace.len()].copy_from_slice(ace);
            cursor += ace.len();
        }
        bytes
    }

    fn with_protected_acl(ace_bodies: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = with_acl(ace_bodies);
        let control = u16::from_le_bytes([bytes[2], bytes[3]]) | DACL_PROTECTED;
        put_u16(&mut bytes, 2, control);
        bytes
    }

    fn basic_ace(kind: u8, flags: u8, mask: u32, trustee: &[u8]) -> Vec<u8> {
        let size = 8 + trustee.len();
        let mut ace = vec![kind, flags, size as u8, (size >> 8) as u8];
        ace.extend_from_slice(&mask.to_le_bytes());
        ace.extend_from_slice(trustee);
        ace
    }

    #[test]
    fn distinguishes_absent_null_empty_and_populated_dacl() {
        let absent = parse_relative_descriptor(&empty_descriptor(false)).unwrap();
        assert_eq!(absent.1.state(), DaclState::Absent);
        assert!(!absent.2);

        let null = parse_relative_descriptor(&empty_descriptor(true)).unwrap();
        assert_eq!(null.1.state(), DaclState::Null);

        let empty = parse_relative_descriptor(&with_acl(&[])).unwrap();
        assert_eq!(empty.1.state(), DaclState::Empty);
        assert!(empty.1.aces().is_empty());

        let allow = basic_ace(0, 0x08, 0x0012_0089, &sid(18));
        let deny = basic_ace(1, 0x10, 0x0001_0000, &sid(19));
        let populated = parse_relative_descriptor(&with_acl(&[allow, deny])).unwrap();
        assert_eq!(populated.1.state(), DaclState::Populated);
        assert_eq!(populated.1.aces().len(), 2);
        assert_eq!(populated.1.aces()[0].kind(), AccessAceKind::Allow);
        assert_eq!(populated.1.aces()[0].flags(), 0x08);
        assert_eq!(populated.1.aces()[1].kind(), AccessAceKind::Deny);
        assert_eq!(populated.1.aces()[1].trustee().as_bytes(), sid(19));
        assert!(!populated.2);

        let protected = parse_relative_descriptor(&with_protected_acl(&[])).unwrap();
        assert!(protected.2);
    }

    #[test]
    fn rejects_unknown_ace_and_truncated_sid() {
        let unknown = basic_ace(0x0b, 0, 1, &sid(18));
        assert!(matches!(
            parse_relative_descriptor(&with_acl(&[unknown])),
            Err(ObservationErrorKind::UnsupportedAce)
        ));

        let mut malformed = with_acl(&[basic_ace(0, 0, 1, &sid(18))]);
        malformed.pop();
        assert!(parse_relative_descriptor(&malformed).is_err());

        let excessive_aces = with_acl(&vec![Vec::new(); MAX_ACE_COUNT + 1]);
        assert!(matches!(
            parse_relative_descriptor(&excessive_aces),
            Err(ObservationErrorKind::UnsupportedDescriptor)
        ));

        let oversized = vec![0; MAX_DESCRIPTOR_BYTES + 1];
        assert!(matches!(
            parse_relative_descriptor(&oversized),
            Err(ObservationErrorKind::DescriptorTooLarge)
        ));

        let mut excessive_sid = sid(18);
        excessive_sid[1] = MAX_SID_SUBAUTHORITIES + 1;
        let invalid_sid = with_acl(&[basic_ace(0, 0, 1, &excessive_sid)]);
        assert!(matches!(
            parse_relative_descriptor(&invalid_sid),
            Err(ObservationErrorKind::MalformedDescriptor)
        ));

        let mut unsupported_form = empty_descriptor(false);
        put_u16(&mut unsupported_form, 2, 0);
        assert!(matches!(
            parse_relative_descriptor(&unsupported_form),
            Err(ObservationErrorKind::UnsupportedDescriptor)
        ));
    }

    #[test]
    fn rejects_invalid_header_and_relative_offsets() {
        let mut no_self_relative = empty_descriptor(false);
        put_u16(&mut no_self_relative, 2, 0);
        assert!(matches!(
            parse_relative_descriptor(&no_self_relative),
            Err(ObservationErrorKind::UnsupportedDescriptor)
        ));

        let valid = with_acl(&[]);
        for (field_offset, bad_offset) in [(4, u32::MAX), (4, 21), (16, u32::MAX), (16, 21)] {
            let mut malformed = valid.clone();
            put_u32(&mut malformed, field_offset, bad_offset);
            assert!(matches!(
                parse_relative_descriptor(&malformed),
                Err(ObservationErrorKind::MalformedDescriptor)
            ));
        }
    }

    #[test]
    fn rejects_acl_and_ace_sizes_beyond_enclosing_bounds() {
        let mut acl_too_large = with_acl(&[basic_ace(0, 0, 1, &sid(18))]);
        let acl_offset = read_u32(&acl_too_large, 16).unwrap() as usize;
        put_u16(&mut acl_too_large, acl_offset + 2, u16::MAX);
        assert!(matches!(
            parse_relative_descriptor(&acl_too_large),
            Err(ObservationErrorKind::MalformedDescriptor)
        ));

        let mut ace_too_large_for_acl = with_acl(&[basic_ace(0, 0, 1, &sid(18))]);
        let acl_offset = read_u32(&ace_too_large_for_acl, 16).unwrap() as usize;
        put_u16(&mut ace_too_large_for_acl, acl_offset + 2, 16);
        assert!(matches!(
            parse_relative_descriptor(&ace_too_large_for_acl),
            Err(ObservationErrorKind::MalformedDescriptor)
        ));

        let mut ace_too_large_for_descriptor = with_acl(&[basic_ace(0, 0, 1, &sid(18))]);
        let acl_offset = read_u32(&ace_too_large_for_descriptor, 16).unwrap() as usize;
        put_u16(
            &mut ace_too_large_for_descriptor,
            acl_offset + 8 + 2,
            u16::MAX,
        );
        assert!(matches!(
            parse_relative_descriptor(&ace_too_large_for_descriptor),
            Err(ObservationErrorKind::MalformedDescriptor)
        ));
    }

    #[test]
    fn rejects_sid_truncated_inside_an_otherwise_bounded_acl() {
        let sid_header_without_subauthority = [1, 1, 0, 0, 0, 0, 0, 5];
        let truncated_ace = basic_ace(0, 0, 1, &sid_header_without_subauthority);
        let descriptor = with_acl(&[truncated_ace]);
        assert!(matches!(
            parse_relative_descriptor(&descriptor),
            Err(ObservationErrorKind::MalformedDescriptor)
        ));
    }

    #[test]
    fn release_once_is_shared_sticky_and_never_retries() {
        let calls = Cell::new(0);
        let mut released = ReleaseOnce::new();
        assert_eq!(
            released.release(|| {
                calls.set(calls.get() + 1);
                true
            }),
            ReleaseStatus::Released
        );
        assert_eq!(
            released.release(|| {
                calls.set(calls.get() + 1);
                false
            }),
            ReleaseStatus::Released
        );
        assert_eq!(calls.get(), 1);

        let failed_calls = Cell::new(0);
        let mut failed = ReleaseOnce::new();
        assert_eq!(
            failed.release(|| {
                failed_calls.set(failed_calls.get() + 1);
                false
            }),
            ReleaseStatus::Unconfirmed
        );
        assert_eq!(
            failed.release(|| {
                failed_calls.set(failed_calls.get() + 1);
                true
            }),
            ReleaseStatus::Unconfirmed
        );
        assert_eq!(failed_calls.get(), 1);
    }

    #[test]
    fn copied_bytes_are_parsed_only_after_release_and_survive_it() {
        let source_bytes = with_acl(&[basic_ace(0, 0x08, 0x0012_0089, &sid(18))]);
        let source = std::cell::RefCell::new(Some(source_bytes));
        let mut release_state = ReleaseOnce::new();
        let released = Cell::new(false);
        let copied = Ok(source.borrow().as_ref().unwrap().clone());
        let parsed = parse_after_release(
            copied,
            || {
                drop(
                    source
                        .borrow_mut()
                        .take()
                        .expect("owned source before release"),
                );
                release_state.release(|| {
                    released.set(true);
                    assert!(source.borrow().is_none());
                    true
                })
            },
            |bytes| {
                assert!(released.get());
                assert!(source.borrow().is_none());
                parse_relative_descriptor(bytes)
            },
        )
        .unwrap();
        assert_eq!(parsed.1.state(), DaclState::Populated);
        assert_eq!(parsed.1.aces().len(), 1);
        assert_eq!(parsed.1.aces()[0].trustee().as_bytes(), sid(18));
    }

    #[test]
    fn unconfirmed_release_never_parses_copied_bytes() {
        let mut release_state = ReleaseOnce::new();
        let parsed = Cell::new(false);
        let result = parse_after_release(
            Ok(empty_descriptor(false)),
            || release_state.release(|| false),
            |_| {
                parsed.set(true);
                Ok(())
            },
        );
        assert!(matches!(
            result,
            Err(SecurityObservationError {
                kind: ObservationErrorKind::ReleaseUnconfirmed,
                release_status: ReleaseStatus::Unconfirmed,
            })
        ));
        assert!(!parsed.get());
    }

    #[test]
    fn copy_error_keeps_primary_kind_with_release_status_and_skips_parser() {
        for expected_release in [ReleaseStatus::Released, ReleaseStatus::Unconfirmed] {
            let mut release_state = ReleaseOnce::new();
            let parser_called = Cell::new(false);
            let result = parse_after_release(
                Err(ObservationErrorKind::InvalidDescriptor),
                || release_state.release(|| expected_release == ReleaseStatus::Released),
                |_| {
                    parser_called.set(true);
                    Ok(())
                },
            );
            assert!(matches!(
                result,
                Err(SecurityObservationError {
                    kind: ObservationErrorKind::InvalidDescriptor,
                    release_status,
                }) if release_status == expected_release
            ));
            assert!(!parser_called.get());
        }
    }

    #[test]
    fn query_failure_outputs_never_become_owned_or_released() {
        for has_pointer in [false, true] {
            assert_eq!(
                acquisition_decision(false, has_pointer),
                if has_pointer {
                    AcquisitionDecision::QueryFailedUnownedOutput
                } else {
                    AcquisitionDecision::QueryFailedNoOutput
                }
            );
        }
        assert_eq!(
            acquisition_decision(true, false),
            AcquisitionDecision::MissingDescriptor
        );
        assert_eq!(
            acquisition_decision(true, true),
            AcquisitionDecision::OwnDescriptor
        );

        let mut descriptor_reads = 0;
        let mut releases = 0;
        // Failed output cases do not enter the owned-pointer path, so neither
        // descriptor access nor LocalFree is permitted.
        for has_pointer in [false, true] {
            let decision = acquisition_decision(false, has_pointer);
            if decision == AcquisitionDecision::OwnDescriptor {
                descriptor_reads += 1;
                releases += 1;
            }
        }
        assert_eq!(descriptor_reads, 0);
        assert_eq!(releases, 0);
    }

    #[cfg(all(windows, feature = "windows-handle-security-facts"))]
    struct TestDir {
        path: PathBuf,
        files: Vec<PathBuf>,
    }

    #[cfg(all(windows, feature = "windows-handle-security-facts"))]
    impl TestDir {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "nextfo-handle-security-{}-{stamp}",
                std::process::id()
            ));
            fs::create_dir(&path).expect("create unique owned temp directory");
            assert!(path.is_absolute());
            Self {
                path,
                files: Vec::new(),
            }
        }

        fn create_file(&mut self, name: &str, contents: &[u8]) -> PathBuf {
            let path = self.path.join(name);
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .expect("create owned temp file exclusively");
            self.files.push(path.clone());
            file.write_all(contents).expect("write owned temp file");
            path
        }
    }

    #[cfg(all(windows, feature = "windows-handle-security-facts"))]
    impl Drop for TestDir {
        fn drop(&mut self) {
            for path in self.files.drain(..) {
                if let Err(error) = fs::remove_file(path) {
                    if error.kind() != std::io::ErrorKind::NotFound && !std::thread::panicking() {
                        panic!("remove owned temp file");
                    }
                }
            }
            if let Err(error) = fs::remove_dir(&self.path) {
                if error.kind() != std::io::ErrorKind::NotFound && !std::thread::panicking() {
                    panic!("remove owned temp directory");
                }
            }
        }
    }

    #[cfg(all(windows, feature = "windows-handle-security-facts"))]
    #[test]
    fn observes_owned_temp_file_without_changing_contents_or_cursor() {
        let mut dir = TestDir::new();
        let path = dir.create_file("payload.bin", b"security facts are observational");
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .expect("open own temp file with READ_CONTROL-capable access");
        file.seek(SeekFrom::Start(5)).unwrap();
        let before = file.stream_position().unwrap();
        let (has_owner, dacl_state, ace_count) = {
            let facts = observe_handle_security(&file).expect("query own temp file security");
            (
                facts.owner().is_some(),
                facts.dacl().state(),
                facts.dacl().aces().len(),
            )
        };
        assert!(has_owner);
        match dacl_state {
            DaclState::Populated => assert!(ace_count > 0),
            DaclState::Absent | DaclState::Null | DaclState::Empty => assert_eq!(ace_count, 0),
        }
        assert!(ace_count <= MAX_ACE_COUNT);
        assert_eq!(file.stream_position().unwrap(), before);
        file.seek(SeekFrom::Start(0)).unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"security facts are observational");
        drop(file);
        assert_eq!(dir.files.len(), 1);
    }
}
