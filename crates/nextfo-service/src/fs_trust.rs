//! Trust decisions for files the service opens on a client's behalf
//! (platform-independent; M5 PR-d1).
//!
//! The service runs as LocalSystem, so any path a pipe client sends must not
//! let the client read files it could not read itself, or make the service
//! execute a binary the client can replace.
//!
//! **Client config files** (landing exit file, subscription file):
//! [`check_path_text`] then [`check_client_file`]. The object at the path
//! itself (opened without following links) must be a regular file, not a
//! reparse point, at most a size cap, and owned by the caller's SID or by
//! BUILTIN\Administrators; its DACL must not be NULL and must grant no
//! dangerous write-type right ([`dangerous_mask`]) to anyone other than
//! the caller or an admin trustee. Anything else is refused with a message that
//! carries no path and no file content. Connect requests carry references
//! (paths), never the secrets themselves.
//!
//! **clash-rs binary** (`--clash-bin`): [`check_clash_bin`]. The file must
//! lie under `%ProgramFiles%` / `%ProgramFiles(x86)%`, or be a path listed in
//! the admin-owned service config ([`parse_registered`]) -- which also
//! covers the `wintun.dll` sitting next to a registered clash-rs binary
//! (P1-17), so an install outside Program Files works once an administrator
//! registers the clash-rs path; and every path
//! component, from the drive root to the file, must be a non-reparse object
//! owned by SYSTEM / Administrators / TrustedInstaller whose DACL grants no
//! dangerous right ([`dangerous_mask`]) to anyone else. The location check
//! alone is not trusted: a registered path must pass the same ACL check, so
//! registering a user-writable directory does not help.
//!
//! The Windows glue (`windows::fs_trust`) collects the facts through handles
//! opened with `FILE_FLAG_OPEN_REPARSE_POINT` and reads the client file from
//! the same handle it checked.

use std::fmt;

/// `S-1-5-18`.
pub const SID_SYSTEM: &str = "S-1-5-18";
/// `S-1-5-32-544` (BUILTIN\Administrators).
pub const SID_ADMINISTRATORS: &str = "S-1-5-32-544";
/// NT SERVICE\TrustedInstaller.
pub const SID_TRUSTED_INSTALLER: &str =
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
/// CREATOR OWNER (resolves to the owner, which is checked separately).
pub const SID_CREATOR_OWNER: &str = "S-1-3-0";
/// OWNER RIGHTS (likewise).
pub const SID_OWNER_RIGHTS: &str = "S-1-3-4";

/// Maximum size of an exit / subscription file read for a client.
pub const MAX_CLIENT_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Why a path text was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathRefusal {
    /// Empty.
    Empty,
    /// Not `X:\…`.
    NotDriveAbsolute,
    /// UNC, `\\?\`, `\\.\` or other device / remote form.
    RemoteOrDevice,
    /// A `.` or `..` component.
    DotComponent,
    /// A `:` after the drive (alternate data stream) or a NUL / control char.
    BadCharacter,
}

/// Textual checks on a client-supplied Windows path.
pub fn check_path_text(p: &str) -> Result<(), PathRefusal> {
    if p.is_empty() {
        return Err(PathRefusal::Empty);
    }
    if p.starts_with("\\\\") || p.starts_with("//") {
        return Err(PathRefusal::RemoteOrDevice);
    }
    let b = p.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || (b[2] != b'\\' && b[2] != b'/')
    {
        return Err(PathRefusal::NotDriveAbsolute);
    }
    if p[2..].contains(':') || p.chars().any(|c| c.is_control()) {
        return Err(PathRefusal::BadCharacter);
    }
    if p[3..].split(['\\', '/']).any(|c| {
        c == "." || c == ".." || c.trim_end_matches([' ', '.']).is_empty() && !c.is_empty()
    }) {
        return Err(PathRefusal::DotComponent);
    }
    Ok(())
}

/// Path components from the drive root to the full path, e.g.
/// `C:\`, `C:\A`, `C:\A\b.exe` (after [`check_path_text`]).
pub fn component_prefixes(p: &str) -> Vec<String> {
    let norm = p.replace('/', "\\");
    let mut out = vec![norm[..3].to_string()];
    let mut cur = norm[..2].to_string();
    for c in norm[3..].split('\\').filter(|c| !c.is_empty()) {
        cur.push('\\');
        cur.push_str(c);
        out.push(cur.clone());
    }
    out
}

/// Facts about one object, read without following links.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ObjectFacts {
    /// `FILE_ATTRIBUTE_REPARSE_POINT`.
    pub is_reparse_point: bool,
    /// A directory.
    pub is_directory: bool,
    /// Owner SID string.
    pub owner_sid: String,
    /// Size in bytes (files).
    pub size: u64,
    /// The DACL is NULL (everyone has full access).
    pub null_dacl: bool,
    /// Effective allow ACEs (inherit-only ACEs dropped; deny ACEs ignored,
    /// which can only overstate access): `(trustee SID, access mask)`.
    pub allow_aces: Vec<(String, u32)>,
}

/// Why a client file was refused. Messages carry no path or content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRefusal {
    /// The path text was refused.
    Path(PathRefusal),
    /// The object is a symlink / junction / other reparse point.
    ReparsePoint,
    /// Not a regular file.
    NotAFile,
    /// Owned by someone other than the caller or Administrators.
    OwnerNotAllowed,
    /// Larger than the cap.
    TooLarge,
    /// Could not be opened or inspected.
    Unreadable,
    /// The DACL is NULL (everyone has full access).
    NullDacl,
    /// A non-administrator other than the caller holds a dangerous
    /// (write-type) right on the file.
    DangerousAcl,
}

impl fmt::Display for FileRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FileRefusal::Path(PathRefusal::Empty) => "file path is empty",
            FileRefusal::Path(PathRefusal::NotDriveAbsolute) => {
                "file path must be an absolute local path (X:\\...)"
            }
            FileRefusal::Path(PathRefusal::RemoteOrDevice) => {
                "network, device and \\\\?\\ paths are not accepted"
            }
            FileRefusal::Path(PathRefusal::DotComponent) => {
                "file path must not contain . or .. components"
            }
            FileRefusal::Path(PathRefusal::BadCharacter) => {
                "file path contains a stream separator or control character"
            }
            FileRefusal::ReparsePoint => "file is a symlink or other reparse point; refused",
            FileRefusal::NotAFile => "path is not a regular file",
            FileRefusal::OwnerNotAllowed => {
                "file must be owned by the requesting user or by Administrators"
            }
            FileRefusal::TooLarge => "file is too large",
            FileRefusal::Unreadable => "file could not be opened or inspected",
            FileRefusal::NullDacl => "file has no access control list; refused",
            FileRefusal::DangerousAcl => {
                "file grants write access to an untrusted account; refused"
            }
        })
    }
}

/// Decision for a config file the client asked the service to read.
/// `caller_sid` is the pipe client's user SID (`None` when unknown: only
/// Administrators-owned files are accepted then).
pub fn check_client_file(
    facts: &ObjectFacts,
    caller_sid: Option<&str>,
    max_bytes: u64,
) -> Result<(), FileRefusal> {
    if facts.is_reparse_point {
        return Err(FileRefusal::ReparsePoint);
    }
    if facts.is_directory {
        return Err(FileRefusal::NotAFile);
    }
    if facts.null_dacl {
        return Err(FileRefusal::NullDacl);
    }
    let owner = facts.owner_sid.as_str();
    let by_caller = caller_sid.is_some_and(|c| {
        crate::authz::sanitize_sid(c) != "unknown" && c.eq_ignore_ascii_case(owner)
    });
    if !(by_caller || owner == SID_ADMINISTRATORS) {
        return Err(FileRefusal::OwnerNotAllowed);
    }
    if facts.size > max_bytes {
        return Err(FileRefusal::TooLarge);
    }
    // The collected facts already carry the DACL: a NULL DACL was
    // rejected above, and a dangerous write-type right held by anyone
    // other than the caller or an admin trustee is refused, mirroring
    // the clash-rs binary check. Without this, a world-writable client
    // file would let another user swap its contents between the check
    // and the service's read.
    let bad = dangerous_mask(ComponentRole::Binary);
    let caller = caller_sid.unwrap_or("");
    if facts.allow_aces.iter().any(|(sid, mask)| {
        mask & bad != 0 && !is_admin_trustee(sid) && !sid.eq_ignore_ascii_case(caller)
    }) {
        return Err(FileRefusal::DangerousAcl);
    }
    Ok(())
}

/// Trustees allowed to hold write-type rights on the clash-rs path.
pub fn is_admin_trustee(sid: &str) -> bool {
    [
        SID_SYSTEM,
        SID_ADMINISTRATORS,
        SID_TRUSTED_INSTALLER,
        SID_CREATOR_OWNER,
        SID_OWNER_RIGHTS,
    ]
    .iter()
    .any(|a| a.eq_ignore_ascii_case(sid))
}

/// Owners allowed for every clash-rs path component and the config file.
pub fn is_admin_owner(sid: &str) -> bool {
    [SID_SYSTEM, SID_ADMINISTRATORS, SID_TRUSTED_INSTALLER]
        .iter()
        .any(|a| a.eq_ignore_ascii_case(sid))
}

/// Role of a path component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentRole {
    /// Drive root or a directory above the binary's directory.
    Ancestor,
    /// The directory that contains the binary (DLL search path).
    BinaryDir,
    /// The binary.
    Binary,
}

/// `FILE_WRITE_DATA` / `FILE_ADD_FILE`.
pub const FILE_WRITE_DATA: u32 = 0x0002;
/// `FILE_APPEND_DATA` / `FILE_ADD_SUBDIRECTORY`.
pub const FILE_APPEND_DATA: u32 = 0x0004;
/// `FILE_DELETE_CHILD`.
pub const FILE_DELETE_CHILD: u32 = 0x0040;
/// `DELETE`.
pub const DELETE: u32 = 0x0001_0000;
/// `WRITE_DAC`.
pub const WRITE_DAC: u32 = 0x0004_0000;
/// `WRITE_OWNER`.
pub const WRITE_OWNER: u32 = 0x0008_0000;
/// `GENERIC_ALL`.
pub const GENERIC_ALL: u32 = 0x1000_0000;
/// `GENERIC_WRITE`.
pub const GENERIC_WRITE: u32 = 0x4000_0000;

/// Rights that would let a non-admin replace what the service executes:
///
/// - every component: `DELETE`, `WRITE_DAC`, `WRITE_OWNER`, `GENERIC_ALL`,
///   `GENERIC_WRITE`; plus `FILE_DELETE_CHILD` on directories (rename a
///   child out of the way);
/// - the binary's directory: also add file / subdirectory (DLL planting
///   next to the executable);
/// - the binary: also write / append data.
///
/// Adding a subdirectory to the drive root (the default for Authenticated
/// Users on `C:\`) is not dangerous for an existing path below it.
pub fn dangerous_mask(role: ComponentRole) -> u32 {
    let base = DELETE | WRITE_DAC | WRITE_OWNER | GENERIC_ALL | GENERIC_WRITE;
    match role {
        ComponentRole::Ancestor => base | FILE_DELETE_CHILD,
        ComponentRole::BinaryDir => base | FILE_DELETE_CHILD | FILE_WRITE_DATA | FILE_APPEND_DATA,
        ComponentRole::Binary => base | FILE_WRITE_DATA | FILE_APPEND_DATA,
    }
}

/// Where a clash-rs binary may live.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustRoots {
    /// `%ProgramFiles%`, `%ProgramFiles(x86)%`, `%ProgramW6432%` values.
    pub program_files: Vec<String>,
    /// Exact binary paths from the admin-owned service config.
    pub registered: Vec<String>,
}

/// Why a clash-rs binary was refused. Messages carry no path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinRefusal {
    /// The path text was refused.
    Path(PathRefusal),
    /// Not under Program Files and not registered.
    NotInTrustedLocation,
    /// A component is a reparse point.
    ReparsePoint,
    /// Not a regular file.
    NotAFile,
    /// A component is not owned by SYSTEM / Administrators / TrustedInstaller.
    OwnerNotAdmin,
    /// A component grants a dangerous right to a non-admin trustee.
    WritableByNonAdmin,
    /// A component has a NULL DACL.
    NullDacl,
    /// A component could not be inspected.
    Unreadable,
}

impl fmt::Display for BinRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BinRefusal::Path(_) => "--clash-bin must be an absolute local path (X:\\...)",
            BinRefusal::NotInTrustedLocation => {
                "--clash-bin must be under Program Files or registered by an administrator as clash_bin in the admin-owned service config (a wintun.dll next to a registered clash-rs binary is covered by that registration)"
            }
            BinRefusal::ReparsePoint => "--clash-bin path contains a symlink or junction; refused",
            BinRefusal::NotAFile => "--clash-bin is not a regular file",
            BinRefusal::OwnerNotAdmin => {
                "--clash-bin path is not owned by SYSTEM / Administrators / TrustedInstaller"
            }
            BinRefusal::WritableByNonAdmin => {
                "--clash-bin or one of its directories is writable by a non-administrator; refused"
            }
            BinRefusal::NullDacl => "--clash-bin path has no access control list; refused",
            BinRefusal::Unreadable => "--clash-bin path could not be inspected",
        })
    }
}

fn norm(p: &str) -> String {
    p.replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

/// Whether `path` is under a Program Files root (directory boundary), is
/// exactly a registered path, or is the `wintun.dll` next to a registered
/// binary (P1-17). Case-insensitive.
///
/// The sibling rule waives only the location: the DLL still goes through
/// the same pin, owner and DACL checks as the registered binary itself
/// ([`check_clash_bin`] / [`pin_trusted_binary`]), its directory must be
/// admin-only writable, and the official-hash check still applies. An
/// administrator who registers `D:\\Tools\\clash-rs.exe` has already
/// vouched for that admin-only directory; requiring a second registration
/// for the DLL the service loads from the same directory added no trust
/// decision, only a dead end. Any other file name, a subdirectory, or a
/// different directory is not covered.
pub fn location_trusted(path: &str, roots: &TrustRoots) -> bool {
    let p = norm(path);
    roots
        .program_files
        .iter()
        .filter(|r| !r.trim().is_empty())
        .any(|r| {
            let r = norm(r);
            p.len() > r.len() + 1 && p.starts_with(&r) && p.as_bytes()[r.len()] == b'\\'
        })
        || roots.registered.iter().any(|r| {
            let r = norm(r);
            r == p
                || (p.ends_with("\\wintun.dll")
                    && r.rsplit_once('\\').is_some_and(|(dir, _)| {
                        // Not the drive root: a bare directory entry
                        // must not cover a root-level DLL.
                        dir.len() > 2
                            && p.len() == dir.len() + "\\wintun.dll".len()
                            && p.starts_with(dir)
                    }))
        })
}

/// Decision for a clash-rs binary. `components` are the facts for
/// [`component_prefixes`] of `path`, in order (root … binary).
pub fn check_clash_bin(
    path: &str,
    components: &[ObjectFacts],
    roots: &TrustRoots,
) -> Result<(), BinRefusal> {
    check_path_text(path).map_err(BinRefusal::Path)?;
    if !location_trusted(path, roots) {
        return Err(BinRefusal::NotInTrustedLocation);
    }
    let expected = component_prefixes(path).len();
    if components.len() != expected || expected < 2 {
        return Err(BinRefusal::Unreadable);
    }
    for (i, c) in components.iter().enumerate() {
        let role = if i == expected - 1 {
            ComponentRole::Binary
        } else if i == expected - 2 {
            ComponentRole::BinaryDir
        } else {
            ComponentRole::Ancestor
        };
        if c.is_reparse_point {
            return Err(BinRefusal::ReparsePoint);
        }
        if (role == ComponentRole::Binary) == c.is_directory {
            return Err(BinRefusal::NotAFile);
        }
        if !is_admin_owner(&c.owner_sid) {
            return Err(BinRefusal::OwnerNotAdmin);
        }
        if c.null_dacl {
            return Err(BinRefusal::NullDacl);
        }
        let bad = dangerous_mask(role);
        if c.allow_aces
            .iter()
            .any(|(sid, mask)| mask & bad != 0 && !is_admin_trustee(sid))
        {
            return Err(BinRefusal::WritableByNonAdmin);
        }
    }
    Ok(())
}

/// Parses the admin-owned service config
/// (`%ProgramData%\Nextfo\service.json`): `{"clash_bin": ["C:\\…\\clash-rs.exe"]}`.
/// Every entry must pass [`check_path_text`]. Registering the clash-rs
/// path also covers the sibling `wintun.dll` (see [`location_trusted`]);
/// a DLL kept elsewhere must be listed as its own entry. The file itself
/// must be accepted by [`check_admin_file`] before it is parsed.
pub fn parse_registered(text: &str) -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Config {
        #[serde(default)]
        clash_bin: Vec<String>,
    }
    let c: Config = serde_json::from_str(text)
        .map_err(|_| "service config is not valid JSON of the expected shape".to_string())?;
    for p in &c.clash_bin {
        check_path_text(p).map_err(|_| {
            "service config lists a clash_bin path that is not an absolute local path".to_string()
        })?;
    }
    Ok(c.clash_bin)
}

/// Decision for the admin-owned service config file: not a reparse point,
/// a regular file, owned by SYSTEM / Administrators / TrustedInstaller, and
/// not writable by anyone else.
pub fn check_admin_file(facts: &ObjectFacts) -> Result<(), BinRefusal> {
    if facts.is_reparse_point {
        return Err(BinRefusal::ReparsePoint);
    }
    if facts.is_directory {
        return Err(BinRefusal::NotAFile);
    }
    if !is_admin_owner(&facts.owner_sid) {
        return Err(BinRefusal::OwnerNotAdmin);
    }
    if facts.null_dacl {
        return Err(BinRefusal::NullDacl);
    }
    let bad = dangerous_mask(ComponentRole::Binary);
    if facts
        .allow_aces
        .iter()
        .any(|(sid, mask)| mask & bad != 0 && !is_admin_trustee(sid))
    {
        return Err(BinRefusal::WritableByNonAdmin);
    }
    Ok(())
}

/// Decision for a directory holding the admin-owned service config
/// (C-18): not a reparse point, a directory, owned by SYSTEM /
/// Administrators / TrustedInstaller, non-NULL DACL, and no dangerous
/// write-type right for non-admin trustees (the binary-directory mask:
/// adding or deleting a child there replaces the config).
pub fn check_admin_dir(facts: &ObjectFacts) -> Result<(), BinRefusal> {
    if facts.is_reparse_point {
        return Err(BinRefusal::ReparsePoint);
    }
    if !facts.is_directory {
        return Err(BinRefusal::NotAFile);
    }
    if !is_admin_owner(&facts.owner_sid) {
        return Err(BinRefusal::OwnerNotAdmin);
    }
    if facts.null_dacl {
        return Err(BinRefusal::NullDacl);
    }
    let bad = dangerous_mask(ComponentRole::BinaryDir);
    if facts
        .allow_aces
        .iter()
        .any(|(sid, mask)| mask & bad != 0 && !is_admin_trustee(sid))
    {
        return Err(BinRefusal::WritableByNonAdmin);
    }
    Ok(())
}

/// `FILE_SHARE_READ`.
pub const FILE_SHARE_READ: u32 = 0x1;
/// `FILE_SHARE_WRITE`.
pub const FILE_SHARE_WRITE: u32 = 0x2;
/// `FILE_SHARE_DELETE`.
pub const FILE_SHARE_DELETE: u32 = 0x4;

/// Share mode of the handle that pins a verified binary: read only. While
/// it is open nobody (admin included) can open the file for writing,
/// deleting or renaming, so the bytes the service copies / executes are the
/// bytes it verified. Process creation and `LoadLibrary` only need read /
/// execute sharing, so they still work.
pub const PIN_SHARE_MODE: u32 = FILE_SHARE_READ;

/// Operations behind [`pin_trusted_binary`] (real: `windows::fs_trust`).
pub trait PinOps {
    /// The open, read-share-only handle.
    type Pin;
    /// Opens `path` without following links, sharing [`PIN_SHARE_MODE`].
    fn open_pinned(&mut self, path: &str) -> Result<Self::Pin, BinRefusal>;
    /// Facts of the pinned object, read through its handle.
    fn pinned_facts(&mut self, pin: &Self::Pin) -> Result<ObjectFacts, BinRefusal>;
    /// Facts of a directory component, read without following links.
    fn dir_facts(&mut self, dir: &str) -> Result<ObjectFacts, BinRefusal>;
}

/// clash-bin TOCTOU fix (PR #16 review): **pin first, then verify**. The
/// binary is opened with [`PIN_SHARE_MODE`] before any fact is read, the
/// binary's own facts come from that handle (not from the path again), the
/// directories must pass [`check_clash_bin`] (admin-only, so nobody else can
/// rename them), and the pin is returned to be held until the session has
/// copied / started the binary. On any refusal the pin is dropped.
pub fn pin_trusted_binary<O: PinOps>(
    ops: &mut O,
    path: &str,
    roots: &TrustRoots,
) -> Result<O::Pin, BinRefusal> {
    check_path_text(path).map_err(BinRefusal::Path)?;
    if !location_trusted(path, roots) {
        return Err(BinRefusal::NotInTrustedLocation);
    }
    let pin = ops.open_pinned(path)?;
    let prefixes = component_prefixes(path);
    let mut facts = Vec::with_capacity(prefixes.len());
    for dir in &prefixes[..prefixes.len() - 1] {
        facts.push(ops.dir_facts(dir)?);
    }
    facts.push(ops.pinned_facts(&pin)?);
    check_clash_bin(path, &facts, roots)?;
    Ok(pin)
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: &str = "S-1-5-21-1000000001-1000000002-1000000003-1002";
    const OTHER: &str = "S-1-5-21-1000000001-1000000002-1000000003-1003";
    const USERS: &str = "S-1-5-32-545";
    const AUTH_USERS: &str = "S-1-5-11";
    const READ_EXECUTE: u32 = 0x0012_00a9;
    const FULL: u32 = 0x001f_01ff;
    const MODIFY: u32 = 0x0013_01bf;

    fn file(owner: &str) -> ObjectFacts {
        ObjectFacts {
            owner_sid: owner.into(),
            size: 100,
            ..Default::default()
        }
    }

    // ---------- path text ----------

    #[test]
    fn path_text_rules() {
        for ok in [
            r"C:\nextfo\exit.yaml",
            r"d:\Users\me\sub.yaml",
            "C:/nextfo/exit.yaml",
            r"C:\Program Files\Nextfo\clash-rs.exe",
        ] {
            assert_eq!(check_path_text(ok), Ok(()), "{ok}");
        }
        let cases = [
            ("", PathRefusal::Empty),
            (r"\\server\share\exit.yaml", PathRefusal::RemoteOrDevice),
            (r"\\?\C:\exit.yaml", PathRefusal::RemoteOrDevice),
            (r"\\.\pipe\x", PathRefusal::RemoteOrDevice),
            ("exit.yaml", PathRefusal::NotDriveAbsolute),
            (r"C:exit.yaml", PathRefusal::NotDriveAbsolute),
            (r"\nextfo\exit.yaml", PathRefusal::NotDriveAbsolute),
            (r"C:\nextfo\..\Windows\x", PathRefusal::DotComponent),
            (r"C:\nextfo\.\x", PathRefusal::DotComponent),
            (r"C:\nextfo\... \x", PathRefusal::DotComponent),
            (r"C:\nextfo\exit.yaml:secret", PathRefusal::BadCharacter),
            ("C:\\nextfo\\exit\u{0}.yaml", PathRefusal::BadCharacter),
        ];
        for (p, want) in cases {
            assert_eq!(check_path_text(p), Err(want), "{p:?}");
        }
    }

    #[test]
    fn admin_dir_dacl_matrix() {
        // C-18: config directory DACL, not only ownership.
        let mut dir = file(SID_ADMINISTRATORS);
        dir.is_directory = true;
        assert_eq!(check_admin_dir(&dir), Ok(()));
        dir.allow_aces = vec![(USERS.into(), FILE_WRITE_DATA)];
        assert_eq!(check_admin_dir(&dir), Err(BinRefusal::WritableByNonAdmin));
        dir.allow_aces = vec![(USERS.into(), FILE_DELETE_CHILD)];
        assert_eq!(check_admin_dir(&dir), Err(BinRefusal::WritableByNonAdmin));
        dir.allow_aces = vec![(USERS.into(), READ_EXECUTE), (SID_SYSTEM.into(), FULL)];
        assert_eq!(check_admin_dir(&dir), Ok(()));
        dir.null_dacl = true;
        assert_eq!(check_admin_dir(&dir), Err(BinRefusal::NullDacl));
        let mut user_dir = file(USER);
        user_dir.is_directory = true;
        assert_eq!(check_admin_dir(&user_dir), Err(BinRefusal::OwnerNotAdmin));
    }

    #[test]
    fn prefixes_from_root() {
        assert_eq!(
            component_prefixes(r"C:\Program Files\Nextfo\clash-rs.exe"),
            vec![
                r"C:\",
                r"C:\Program Files",
                r"C:\Program Files\Nextfo",
                r"C:\Program Files\Nextfo\clash-rs.exe"
            ]
        );
    }

    // ---------- client files ----------

    #[test]
    fn client_file_owner_matrix() {
        let max = MAX_CLIENT_FILE_BYTES;
        assert_eq!(check_client_file(&file(USER), Some(USER), max), Ok(()));
        assert_eq!(
            check_client_file(&file(SID_ADMINISTRATORS), Some(USER), max),
            Ok(())
        );
        assert_eq!(
            check_client_file(&file(SID_ADMINISTRATORS), None, max),
            Ok(())
        );
        for (owner, caller) in [
            (OTHER, Some(USER)),
            (USER, None),
            (SID_SYSTEM, Some(USER)),
            (USERS, Some(USER)),
            ("unknown", Some("unknown")),
        ] {
            assert_eq!(
                check_client_file(&file(owner), caller, max),
                Err(FileRefusal::OwnerNotAllowed),
                "{owner} {caller:?}"
            );
        }
    }

    #[test]
    fn client_file_acl_matrix() {
        let max = MAX_CLIENT_FILE_BYTES;
        // NULL DACL is refused even for a caller-owned file.
        let mut f = file(USER);
        f.null_dacl = true;
        assert_eq!(
            check_client_file(&f, Some(USER), max),
            Err(FileRefusal::NullDacl)
        );
        // A write-type right held by anyone else is refused.
        for (trustee, mask) in [
            (USERS, FILE_WRITE_DATA),
            (AUTH_USERS, FILE_APPEND_DATA),
            (OTHER, WRITE_DAC),
            (OTHER, GENERIC_WRITE),
        ] {
            let mut f = file(USER);
            f.allow_aces = vec![(trustee.into(), mask)];
            assert_eq!(
                check_client_file(&f, Some(USER), max),
                Err(FileRefusal::DangerousAcl),
                "{trustee} {mask:x}"
            );
        }
        // The caller may hold full control, others may only read/execute,
        // and admin trustees may hold anything.
        let mut f = file(USER);
        f.allow_aces = vec![
            (USER.into(), FULL),
            (USERS.into(), READ_EXECUTE),
            (SID_SYSTEM.into(), FULL),
            (SID_ADMINISTRATORS.into(), FULL),
        ];
        assert_eq!(check_client_file(&f, Some(USER), max), Ok(()));
        // With an unknown caller, only admin trustees may hold
        // dangerous rights on an Administrators-owned file.
        let mut f = file(SID_ADMINISTRATORS);
        f.allow_aces = vec![(SID_SYSTEM.into(), FULL)];
        assert_eq!(check_client_file(&f, None, max), Ok(()));
        let mut f = file(SID_ADMINISTRATORS);
        f.allow_aces = vec![(USERS.into(), FILE_WRITE_DATA)];
        assert_eq!(
            check_client_file(&f, None, max),
            Err(FileRefusal::DangerousAcl)
        );
    }

    #[test]
    fn client_file_links_dirs_and_size() {
        let mut f = file(USER);
        f.is_reparse_point = true;
        assert_eq!(
            check_client_file(&f, Some(USER), 1000),
            Err(FileRefusal::ReparsePoint)
        );
        let mut d = file(USER);
        d.is_directory = true;
        assert_eq!(
            check_client_file(&d, Some(USER), 1000),
            Err(FileRefusal::NotAFile)
        );
        let mut big = file(USER);
        big.size = 1001;
        assert_eq!(
            check_client_file(&big, Some(USER), 1000),
            Err(FileRefusal::TooLarge)
        );
    }

    #[test]
    fn refusal_texts_carry_no_path_or_content() {
        let all = [
            FileRefusal::Path(PathRefusal::Empty),
            FileRefusal::Path(PathRefusal::NotDriveAbsolute),
            FileRefusal::Path(PathRefusal::RemoteOrDevice),
            FileRefusal::Path(PathRefusal::DotComponent),
            FileRefusal::Path(PathRefusal::BadCharacter),
            FileRefusal::ReparsePoint,
            FileRefusal::NotAFile,
            FileRefusal::OwnerNotAllowed,
            FileRefusal::TooLarge,
            FileRefusal::Unreadable,
            FileRefusal::NullDacl,
            FileRefusal::DangerousAcl,
        ];
        for r in all {
            let t = r.to_string();
            assert!(
                !t.contains("yaml") && !t.contains("S-1-5") && !t.contains("example.com"),
                "{t}"
            );
            assert!(!crate::audit::contains_ip_like(&t), "{t}");
        }
        for r in [
            BinRefusal::Path(PathRefusal::Empty),
            BinRefusal::NotInTrustedLocation,
            BinRefusal::ReparsePoint,
            BinRefusal::NotAFile,
            BinRefusal::OwnerNotAdmin,
            BinRefusal::WritableByNonAdmin,
            BinRefusal::NullDacl,
            BinRefusal::Unreadable,
        ] {
            let t = r.to_string();
            assert!(t.contains("--clash-bin"), "{t}");
            assert!(!t.contains("Program Files\\"), "{t}");
        }
    }

    // ---------- clash-rs binary ----------

    const BIN: &str = r"C:\Program Files\Nextfo\clash-rs.exe";

    fn roots() -> TrustRoots {
        TrustRoots {
            program_files: vec![r"C:\Program Files".into(), r"C:\Program Files (x86)".into()],
            registered: vec![],
        }
    }

    fn dir(owner: &str, aces: &[(&str, u32)]) -> ObjectFacts {
        ObjectFacts {
            is_directory: true,
            owner_sid: owner.into(),
            allow_aces: aces.iter().map(|(s, m)| (s.to_string(), *m)).collect(),
            ..Default::default()
        }
    }

    fn exe(owner: &str, aces: &[(&str, u32)]) -> ObjectFacts {
        ObjectFacts {
            is_directory: false,
            ..dir(owner, aces)
        }
    }

    /// A stock `C:\Program Files\Nextfo\clash-rs.exe` installed by an admin.
    fn stock() -> Vec<ObjectFacts> {
        vec![
            // C:\ : Authenticated Users may add subfolders to the root only.
            dir(
                SID_TRUSTED_INSTALLER,
                &[
                    (SID_SYSTEM, FULL),
                    (SID_ADMINISTRATORS, FULL),
                    (USERS, READ_EXECUTE),
                    (AUTH_USERS, FILE_APPEND_DATA),
                ],
            ),
            dir(
                SID_TRUSTED_INSTALLER,
                &[
                    (SID_TRUSTED_INSTALLER, FULL),
                    (SID_SYSTEM, MODIFY),
                    (SID_ADMINISTRATORS, MODIFY),
                    (USERS, READ_EXECUTE),
                ],
            ),
            dir(
                SID_ADMINISTRATORS,
                &[
                    (SID_SYSTEM, FULL),
                    (SID_ADMINISTRATORS, FULL),
                    (USERS, READ_EXECUTE),
                ],
            ),
            exe(
                SID_ADMINISTRATORS,
                &[
                    (SID_SYSTEM, FULL),
                    (SID_ADMINISTRATORS, FULL),
                    (USERS, READ_EXECUTE),
                ],
            ),
        ]
    }

    #[test]
    fn stock_program_files_install_is_trusted() {
        assert_eq!(check_clash_bin(BIN, &stock(), &roots()), Ok(()));
    }

    #[test]
    fn location_must_be_program_files_or_registered() {
        let r = roots();
        assert!(location_trusted(BIN, &r));
        assert!(location_trusted(&BIN.to_ascii_uppercase(), &r));
        assert!(location_trusted(
            r"C:\Program Files (x86)\N\clash-rs.exe",
            &r
        ));
        assert!(!location_trusted(r"C:\Program FilesX\clash-rs.exe", &r));
        assert!(!location_trusted(r"C:\Program Files", &r));
        assert!(!location_trusted(r"C:\Users\me\clash-rs.exe", &r));
        assert!(!location_trusted(r"D:\Tools\clash-rs.exe", &r));
        let reg = TrustRoots {
            registered: vec![r"D:\Tools\clash-rs.exe".into()],
            ..r.clone()
        };
        assert!(location_trusted(r"d:\tools\CLASH-RS.exe", &reg));
        assert!(!location_trusted(r"D:\Tools\other.exe", &reg));
        // P1-17: the sibling wintun.dll of a registered binary is
        // location-trusted; nothing else in that directory is.
        assert!(location_trusted(r"D:\Tools\wintun.dll", &reg));
        assert!(location_trusted(r"d:\tools\WINTUN.DLL", &reg));
        assert!(!location_trusted(r"D:\Tools\other.dll", &reg));
        assert!(!location_trusted(r"D:\Tools\sub\wintun.dll", &reg));
        assert!(!location_trusted(r"D:\wintun.dll", &reg));
        assert!(!location_trusted(r"D:\ToolsX\wintun.dll", &reg));
        // Without the registration the same DLL is not trusted.
        assert!(!location_trusted(r"D:\Tools\wintun.dll", &r));
        assert_eq!(
            check_clash_bin(r"C:\Users\me\clash-rs.exe", &stock(), &r),
            Err(BinRefusal::NotInTrustedLocation)
        );
        assert_eq!(
            check_clash_bin(r"C:\Program Files\..\Users\x.exe", &stock(), &r),
            Err(BinRefusal::Path(PathRefusal::DotComponent))
        );
    }

    #[test]
    fn registered_path_still_needs_admin_only_acl() {
        let reg = TrustRoots {
            program_files: vec![],
            registered: vec![r"D:\Tools\clash-rs.exe".into()],
        };
        let mut c = stock();
        c.remove(1); // D:\, D:\Tools, D:\Tools\clash-rs.exe
        assert_eq!(check_clash_bin(r"D:\Tools\clash-rs.exe", &c, &reg), Ok(()));
        // A user-owned tools directory is refused even though registered.
        c[1].owner_sid = USER.into();
        assert_eq!(
            check_clash_bin(r"D:\Tools\clash-rs.exe", &c, &reg),
            Err(BinRefusal::OwnerNotAdmin)
        );
        // P1-17: the sibling wintun.dll passes the location check on
        // the clash-rs registration alone, but every other check is
        // unchanged: admin-owned, admin-only writable, no links.
        let mut c = stock();
        c.remove(1); // D:\, D:\Tools, D:\Tools\wintun.dll
        assert_eq!(check_clash_bin(r"D:\Tools\wintun.dll", &c, &reg), Ok(()));
        let mut user_dll = c.clone();
        user_dll[2].owner_sid = USER.into();
        assert_eq!(
            check_clash_bin(r"D:\Tools\wintun.dll", &user_dll, &reg),
            Err(BinRefusal::OwnerNotAdmin)
        );
        let mut writable_dll = c.clone();
        writable_dll[2].allow_aces.push((USERS.into(), MODIFY));
        assert_eq!(
            check_clash_bin(r"D:\Tools\wintun.dll", &writable_dll, &reg),
            Err(BinRefusal::WritableByNonAdmin)
        );
        let mut writable_dir = c.clone();
        writable_dir[1]
            .allow_aces
            .push((USERS.into(), FILE_WRITE_DATA));
        assert_eq!(
            check_clash_bin(r"D:\Tools\wintun.dll", &writable_dir, &reg),
            Err(BinRefusal::WritableByNonAdmin)
        );
        let mut linked_dll = c;
        linked_dll[2].is_reparse_point = true;
        assert_eq!(
            check_clash_bin(r"D:\Tools\wintun.dll", &linked_dll, &reg),
            Err(BinRefusal::ReparsePoint)
        );
    }

    #[test]
    fn user_writable_binary_or_directory_is_refused() {
        // Users can write the binary.
        let mut c = stock();
        c[3].allow_aces.push((USERS.into(), MODIFY));
        assert_eq!(
            check_clash_bin(BIN, &c, &roots()),
            Err(BinRefusal::WritableByNonAdmin)
        );
        // Users can add files next to the binary (DLL planting).
        let mut c = stock();
        c[2].allow_aces.push((USERS.into(), FILE_WRITE_DATA));
        assert_eq!(
            check_clash_bin(BIN, &c, &roots()),
            Err(BinRefusal::WritableByNonAdmin)
        );
        // Someone can rename a directory out of the way.
        let mut c = stock();
        c[1].allow_aces.push((AUTH_USERS.into(), FILE_DELETE_CHILD));
        assert_eq!(
            check_clash_bin(BIN, &c, &roots()),
            Err(BinRefusal::WritableByNonAdmin)
        );
        // Someone can rewrite the DACL of an ancestor.
        let mut c = stock();
        c[0].allow_aces.push((OTHER.into(), WRITE_DAC));
        assert_eq!(
            check_clash_bin(BIN, &c, &roots()),
            Err(BinRefusal::WritableByNonAdmin)
        );
        // GENERIC_WRITE on the binary.
        let mut c = stock();
        c[3].allow_aces.push((OTHER.into(), GENERIC_WRITE));
        assert_eq!(
            check_clash_bin(BIN, &c, &roots()),
            Err(BinRefusal::WritableByNonAdmin)
        );
    }

    #[test]
    fn links_owners_null_dacl_and_shape() {
        for i in 0..4 {
            let mut c = stock();
            c[i].is_reparse_point = true;
            assert_eq!(
                check_clash_bin(BIN, &c, &roots()),
                Err(BinRefusal::ReparsePoint),
                "{i}"
            );
            let mut c = stock();
            c[i].owner_sid = USER.into();
            assert_eq!(
                check_clash_bin(BIN, &c, &roots()),
                Err(BinRefusal::OwnerNotAdmin),
                "{i}"
            );
            let mut c = stock();
            c[i].null_dacl = true;
            assert_eq!(
                check_clash_bin(BIN, &c, &roots()),
                Err(BinRefusal::NullDacl),
                "{i}"
            );
        }
        let mut c = stock();
        c[3].is_directory = true;
        assert_eq!(
            check_clash_bin(BIN, &c, &roots()),
            Err(BinRefusal::NotAFile)
        );
        let mut c = stock();
        c[2].is_directory = false;
        assert_eq!(
            check_clash_bin(BIN, &c, &roots()),
            Err(BinRefusal::NotAFile)
        );
        let c = stock();
        assert_eq!(
            check_clash_bin(BIN, &c[..3], &roots()),
            Err(BinRefusal::Unreadable)
        );
    }

    #[test]
    fn admin_trustees_and_owners() {
        for s in [SID_SYSTEM, SID_ADMINISTRATORS, SID_TRUSTED_INSTALLER] {
            assert!(is_admin_owner(s) && is_admin_trustee(s));
        }
        assert!(is_admin_trustee(SID_CREATOR_OWNER) && !is_admin_owner(SID_CREATOR_OWNER));
        for s in [USERS, AUTH_USERS, USER, "S-1-1-0"] {
            assert!(!is_admin_owner(s) && !is_admin_trustee(s), "{s}");
        }
    }

    // ---------- admin-owned service config ----------

    #[test]
    fn registered_config_parsing() {
        assert_eq!(
            parse_registered(r#"{"clash_bin":["D:\\Tools\\clash-rs.exe"]}"#).unwrap(),
            vec![r"D:\Tools\clash-rs.exe".to_string()]
        );
        assert_eq!(parse_registered("{}").unwrap(), Vec::<String>::new());
        assert!(parse_registered(r#"{"clash_bin":["clash-rs.exe"]}"#).is_err());
        assert!(parse_registered(r#"{"clash_bin":["\\\\server\\x.exe"]}"#).is_err());
        assert!(parse_registered(r#"{"other":1}"#).is_err());
        assert!(parse_registered("not json").is_err());
    }

    #[test]
    fn config_file_must_be_admin_owned_and_admin_writable() {
        let ok = exe(
            SID_ADMINISTRATORS,
            &[(SID_SYSTEM, FULL), (USERS, READ_EXECUTE)],
        );
        assert_eq!(check_admin_file(&ok), Ok(()));
        let mut user_owned = ok.clone();
        user_owned.owner_sid = USER.into();
        assert_eq!(
            check_admin_file(&user_owned),
            Err(BinRefusal::OwnerNotAdmin)
        );
        let mut writable = ok.clone();
        writable.allow_aces.push((USERS.into(), FILE_WRITE_DATA));
        assert_eq!(
            check_admin_file(&writable),
            Err(BinRefusal::WritableByNonAdmin)
        );
        let mut link = ok;
        link.is_reparse_point = true;
        assert_eq!(check_admin_file(&link), Err(BinRefusal::ReparsePoint));
    }

    // ---------- pin-then-verify (TOCTOU) ----------

    use std::cell::RefCell;
    use std::rc::Rc;

    struct FakePin {
        log: Rc<RefCell<Vec<String>>>,
    }

    impl Drop for FakePin {
        fn drop(&mut self) {
            self.log.borrow_mut().push("unpin".into());
        }
    }

    struct FakePinOps {
        log: Rc<RefCell<Vec<String>>>,
        dirs: Vec<ObjectFacts>,
        file: ObjectFacts,
        /// What a path lookup of the file would say (an attacker's swap).
        swapped_file_by_path: ObjectFacts,
    }

    impl PinOps for FakePinOps {
        type Pin = FakePin;
        fn open_pinned(&mut self, path: &str) -> Result<FakePin, BinRefusal> {
            self.log.borrow_mut().push(format!("pin {path}"));
            Ok(FakePin {
                log: Rc::clone(&self.log),
            })
        }
        fn pinned_facts(&mut self, _pin: &FakePin) -> Result<ObjectFacts, BinRefusal> {
            self.log.borrow_mut().push("facts pinned".into());
            Ok(self.file.clone())
        }
        fn dir_facts(&mut self, dir: &str) -> Result<ObjectFacts, BinRefusal> {
            self.log.borrow_mut().push(format!("facts {dir}"));
            if dir == BIN {
                // Never asked: the binary's facts come from the pin.
                return Ok(self.swapped_file_by_path.clone());
            }
            let i = component_prefixes(BIN)
                .iter()
                .position(|p| p == dir)
                .unwrap();
            Ok(self.dirs[i].clone())
        }
    }

    fn pin_ops() -> FakePinOps {
        let mut c = stock();
        let file = c.pop().unwrap();
        let mut swapped = file.clone();
        swapped.owner_sid = USER.into();
        FakePinOps {
            log: Rc::new(RefCell::new(Vec::new())),
            dirs: c,
            file,
            swapped_file_by_path: swapped,
        }
    }

    #[test]
    fn pin_share_mode_is_read_only() {
        assert_eq!(PIN_SHARE_MODE & FILE_SHARE_WRITE, 0);
        assert_eq!(PIN_SHARE_MODE & FILE_SHARE_DELETE, 0);
        assert_eq!(PIN_SHARE_MODE, FILE_SHARE_READ);
    }

    #[test]
    fn binary_is_pinned_before_any_fact_and_its_facts_come_from_the_pin() {
        let mut ops = pin_ops();
        let log = Rc::clone(&ops.log);
        let pin = pin_trusted_binary(&mut ops, BIN, &roots()).expect("trusted");
        let got = log.borrow().clone();
        assert_eq!(got[0], format!("pin {BIN}"), "{got:?}");
        assert_eq!(got.last().unwrap(), "facts pinned", "{got:?}");
        assert!(!got.contains(&format!("facts {BIN}")), "{got:?}");
        assert!(!got.contains(&"unpin".to_string()), "held on success");
        drop(pin);
        assert_eq!(log.borrow().last().unwrap(), "unpin");
    }

    #[test]
    fn refusal_releases_the_pin_and_untrusted_location_never_opens() {
        let mut ops = pin_ops();
        ops.file.allow_aces.push((USERS.into(), MODIFY));
        let log = Rc::clone(&ops.log);
        assert_eq!(
            pin_trusted_binary(&mut ops, BIN, &roots()).err(),
            Some(BinRefusal::WritableByNonAdmin)
        );
        assert_eq!(log.borrow().last().unwrap(), "unpin");

        let mut ops = pin_ops();
        let log = Rc::clone(&ops.log);
        assert_eq!(
            pin_trusted_binary(&mut ops, r"C:\Users\me\clash-rs.exe", &roots()).err(),
            Some(BinRefusal::NotInTrustedLocation)
        );
        assert!(log.borrow().is_empty());

        let mut ops = pin_ops();
        ops.dirs[2].allow_aces.push((USERS.into(), FILE_WRITE_DATA));
        assert_eq!(
            pin_trusted_binary(&mut ops, BIN, &roots()).err(),
            Some(BinRefusal::WritableByNonAdmin)
        );
    }
}
