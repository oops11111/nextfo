//! On-disk cache of the last resolved first-hop address, per hostname.
//!
//! A kept Nextfo WFP block also blocks system DNS, so a later
//! `connect --tun --guard` cannot resolve a domain landing or front.
//! After a successful resolve the addresses are stored keyed by hostname
//! so a different hop cannot reuse the wrong IP. When a kept block is
//! present and resolution fails, the cached addresses are used and the
//! user is told so, with the address redacted as `<FIRST-HOP>`.
//!
//! Locations (S-17): the canonical cache is the service's
//! `%ProgramData%\Nextfo\run\first-hop-cache.txt` (SYSTEM/Administrators
//! directory, secured at service start; it survives service restarts
//! because only leftover session directories are cleaned). The legacy
//! CLI location `%USERPROFILE%\.nextfo\first-hop-cache.txt` is
//! deprecated: the service must never read it (a user-writable file must
//! not choose the address the service permits). G-14: legacy entries are
//! never copied into the canonical file either — a planted legacy entry
//! for another hostname must not become an address the service trusts.
//! Only a fresh resolution for the host being stored reaches canonical.
//! The CLI therefore uses [`MigratingFileHopCache`]: reads
//! canonical-then-legacy (its own fallback), writes canonical (existing
//! canonical entries plus the fresh one, never deleting the legacy file)
//! when the run directory already exists, and falls back to writing the
//! legacy file when canonical is inaccessible (unelevated CLI, service
//! never installed) so standalone cache semantics are not silently lost.
//! The CLI never creates the run directory: creating
//! `%ProgramData%\Nextfo\run` from a user process would plant a
//! user-owned directory/file where the service later trusts contents.
//!
//! File I/O and the "kept block present" check are traits so the unit
//! tests use fakes (or a temp directory) and never touch WFP or the
//! real home directory.

use std::collections::BTreeMap;
use std::fs;
use std::net::IpAddr;
use std::path::PathBuf;

use nextfo_dataplane::route_exceptions::{classify_host, HostLiteral};

/// Redacted stand-in for a first-hop address in user-facing output.
pub const FIRST_HOP_REDACTION: &str = "<FIRST-HOP>";

/// Cache file name in both the canonical and legacy locations.
pub const CACHE_FILE_NAME: &str = "first-hop-cache.txt";

/// Loads and stores resolved addresses, keyed by a normalised hostname.
pub trait HopCache {
    fn load(&self, host: &str) -> Option<Vec<IpAddr>>;
    fn store(&mut self, host: &str, addrs: &[IpAddr]) -> Result<(), String>;
}

/// Whether a Nextfo WFP policy is currently installed.
pub trait BlockPresence {
    fn nextfo_block_present(&self) -> Result<bool, String>;
}

/// The production "is a Nextfo block installed?" check (`guard status`).
pub struct RealBlockPresence;

impl BlockPresence for RealBlockPresence {
    fn nextfo_block_present(&self) -> Result<bool, String> {
        nextfo_guard::status()
            .map(|s| !s.is_clean())
            .map_err(|e| e.to_string())
    }
}

/// On-disk cache. The path is injected so tests can use a temp directory.
#[derive(Debug, Clone)]
pub struct FileHopCache {
    path: PathBuf,
    /// Create the parent directory on store. False for the canonical
    /// service location when used from the CLI (see module docs).
    create_parent: bool,
}

impl FileHopCache {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            create_parent: true,
        }
    }

    /// Like [`Self::new`], but a store fails instead of creating the
    /// parent directory when it does not already exist.
    pub fn new_in_existing_dir(path: PathBuf) -> Self {
        Self {
            path,
            create_parent: false,
        }
    }

    /// Legacy location: `%USERPROFILE%\.nextfo\first-hop-cache.txt`, or
    /// `HOME` if `USERPROFILE` is unset. `None` when neither is set.
    /// Deprecated in favour of [`canonical_cache_path`] (S-17); kept as
    /// the CLI migration/fallback source.
    pub fn from_default_path() -> Option<Self> {
        default_cache_path().map(Self::new)
    }

    fn read_map(&self) -> BTreeMap<String, Vec<IpAddr>> {
        fs::read_to_string(&self.path)
            .ok()
            .map(|text| parse_cache(&text))
            .unwrap_or_default()
    }

    fn write_map(&self, map: &BTreeMap<String, Vec<IpAddr>>) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            if self.create_parent {
                fs::create_dir_all(dir)
                    .map_err(|e| format!("failed to create hop-cache directory: {e}"))?;
            } else if !dir.is_dir() {
                return Err("hop-cache directory does not exist".into());
            }
        }
        // G-34: write atomically. The old path used one fixed tmp
        // name (concurrent writers clobbered each other, and a
        // planted link at that name was followed), then deleted the
        // live cache before renaming — a crash in between lost the
        // cache entirely. Use a unique create_new tmp in the same
        // directory, fsync it, and rename over the destination
        // (rename replaces atomically on Unix and Windows).
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};
        static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = self
            .path
            .with_extension(format!("txt.tmp-{}-{nonce}-{seq}", std::process::id()));
        let write_tmp = || -> std::io::Result<()> {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?;
            file.write_all(render_cache(map).as_bytes())?;
            file.sync_all()
        };
        if let Err(e) = write_tmp() {
            let _ = fs::remove_file(&tmp);
            return Err(format!("failed to write hop-cache: {e}"));
        }
        fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("failed to replace hop-cache: {e}")
        })?;
        // Best-effort directory fsync so the rename itself is durable.
        #[cfg(unix)]
        if let Some(dir) = self.path.parent() {
            if let Ok(dir_file) = fs::File::open(dir) {
                let _ = dir_file.sync_all();
            }
        }
        Ok(())
    }
}

impl HopCache for FileHopCache {
    fn load(&self, host: &str) -> Option<Vec<IpAddr>> {
        let key = normalize_host(host)?;
        let addrs = self.read_map().remove(&key)?;
        if addrs.is_empty() {
            None
        } else {
            Some(addrs)
        }
    }

    fn store(&mut self, host: &str, addrs: &[IpAddr]) -> Result<(), String> {
        let key = normalize_host(host)
            .ok_or_else(|| "refusing to cache a host that is not a domain".to_string())?;
        if addrs.is_empty() {
            return Err("refusing to cache an empty address list".into());
        }
        let mut map = self.read_map();
        map.insert(key, addrs.to_vec());
        self.write_map(&map)
    }
}

/// CLI cache over the canonical (service run-directory) and legacy
/// (user-profile) locations; see the module docs for the S-17 trade-off.
/// The service does not use this type: it reads the canonical file only.
#[derive(Debug, Clone)]
pub struct MigratingFileHopCache {
    primary: FileHopCache,
    legacy: Option<FileHopCache>,
}

impl MigratingFileHopCache {
    pub fn new(primary: FileHopCache, legacy: Option<FileHopCache>) -> Self {
        Self { primary, legacy }
    }
}

impl HopCache for MigratingFileHopCache {
    fn load(&self, host: &str) -> Option<Vec<IpAddr>> {
        self.primary
            .load(host)
            .or_else(|| self.legacy.as_ref().and_then(|legacy| legacy.load(host)))
    }

    fn store(&mut self, host: &str, addrs: &[IpAddr]) -> Result<(), String> {
        let key = normalize_host(host)
            .ok_or_else(|| "refusing to cache a host that is not a domain".to_string())?;
        if addrs.is_empty() {
            return Err("refusing to cache an empty address list".into());
        }
        // G-14: only the fresh resolution for this host may enter the
        // canonical file. Legacy entries are user-writable and are
        // never copied across; other canonical entries are preserved.
        let mut map = self.primary.read_map();
        map.insert(key.clone(), addrs.to_vec());
        match self.primary.write_map(&map) {
            Ok(()) => Ok(()),
            Err(primary_error) => match &self.legacy {
                // Canonical inaccessible (unelevated, run directory not
                // created by the service): keep standalone semantics by
                // writing legacy-plus-fresh to the legacy file instead.
                Some(legacy) => {
                    let mut legacy_map = legacy.read_map();
                    legacy_map.insert(key, addrs.to_vec());
                    legacy
                        .write_map(&legacy_map)
                        .map_err(|legacy_error| format!("{primary_error}; {legacy_error}"))
                }
                None => Err(primary_error),
            },
        }
    }
}

/// A cache that never hits and whose stores are ignored (no home directory).
pub struct EmptyCache;

impl HopCache for EmptyCache {
    fn load(&self, _host: &str) -> Option<Vec<IpAddr>> {
        None
    }
    fn store(&mut self, _host: &str, _addrs: &[IpAddr]) -> Result<(), String> {
        Ok(())
    }
}

/// Legacy path: `%USERPROFILE%\.nextfo\first-hop-cache.txt`.
/// Deprecated (S-17); see the module docs.
pub fn default_cache_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".nextfo").join(CACHE_FILE_NAME))
}

/// Canonical path: `%ProgramData%\Nextfo\run\first-hop-cache.txt`, the
/// service run directory. `None` when `ProgramData` is unset/empty (the
/// service itself falls back to `C:\\ProgramData`; the CLI must not
/// guess a location the service may not have secured).
pub fn canonical_cache_path() -> Option<PathBuf> {
    canonical_cache_path_from(std::env::var_os("ProgramData"))
}

/// [`canonical_cache_path`] over an explicit `ProgramData` value.
pub fn canonical_cache_path_from(program_data: Option<std::ffi::OsString>) -> Option<PathBuf> {
    // G-14: the environment is caller-controlled. Accept only an
    // absolute local drive path (the shape Windows sets); a relative
    // or UNC value must not redirect the trusted cache location.
    let program_data = program_data.filter(|value| {
        let text = value.to_string_lossy();
        let bytes = text.as_bytes();
        bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
            && !text.contains("..")
    })?;
    Some(
        PathBuf::from(program_data)
            .join("Nextfo")
            .join("run")
            .join(CACHE_FILE_NAME),
    )
}

fn normalize_host(host: &str) -> Option<String> {
    let trimmed = host.trim();
    if trimmed.is_empty() || trimmed.split_whitespace().nth(1).is_some() {
        return None;
    }
    match classify_host(trimmed) {
        HostLiteral::Literal(_) => None,
        HostLiteral::Domain(d) => {
            let key = d.to_ascii_lowercase();
            if key.is_empty() {
                None
            } else {
                Some(key)
            }
        }
    }
}

fn parse_cache(text: &str) -> BTreeMap<String, Vec<IpAddr>> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(host) = parts.next() else {
            continue;
        };
        let Some(key) = normalize_host(host) else {
            continue;
        };
        let mut addrs = Vec::new();
        for raw in parts {
            if let Ok(ip) = raw.parse::<IpAddr>() {
                if !addrs.contains(&ip) {
                    addrs.push(ip);
                }
            }
        }
        if !addrs.is_empty() {
            map.insert(key, addrs);
        }
    }
    map
}

fn render_cache(map: &BTreeMap<String, Vec<IpAddr>>) -> String {
    let mut out = String::from("# nextfo first-hop cache v1\n# <hostname> <ip> [<ip>...]\n");
    for (host, addrs) in map {
        out.push_str(host);
        for ip in addrs {
            out.push(' ');
            out.push_str(&ip.to_string());
        }
        out.push('\n');
    }
    out
}

/// Result of [`resolve_with_cache`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedHop {
    pub addrs: Vec<IpAddr>,
    /// True when the addresses came from the cache, not a fresh resolve.
    pub from_cache: bool,
}

/// Resolves `host` once. A literal is returned as-is and is never cached.
/// A domain is resolved, and on success the addresses are stored. On
/// failure, if a Nextfo block is known to be installed and a cache entry
/// exists for this hostname, the cached addresses are returned; otherwise
/// the original error is kept.
pub fn resolve_with_cache(
    host: &str,
    resolve: &mut dyn FnMut(&str) -> Result<Vec<IpAddr>, String>,
    cache: &mut dyn HopCache,
    block: &dyn BlockPresence,
    say: &mut dyn FnMut(String),
    warn: &mut dyn FnMut(String),
) -> Result<ResolvedHop, String> {
    match classify_host(host) {
        HostLiteral::Literal(ip) => Ok(ResolvedHop {
            addrs: vec![ip],
            from_cache: false,
        }),
        HostLiteral::Domain(_) => match resolve(host) {
            Ok(addrs) => {
                if addrs.is_empty() {
                    return Err(
                        "system DNS returned no addresses for a host that must be resolved before TUN is up"
                            .into(),
                    );
                }
                if let Err(e) = cache.store(host, &addrs) {
                    warn(format!("could not update the first-hop address cache: {e}"));
                }
                Ok(ResolvedHop {
                    addrs,
                    from_cache: false,
                })
            }
            Err(err) => {
                let kept = match block.nextfo_block_present() {
                    Ok(v) => v,
                    Err(e) => {
                        warn(format!(
                            "could not check whether a Nextfo block is installed: {e}"
                        ));
                        false
                    }
                };
                if kept {
                    if let Some(addrs) = cache.load(host) {
                        say(format!(
                            "first-hop resolution failed (a kept Nextfo block also blocks system DNS); using the cached address for {FIRST_HOP_REDACTION}. If this hop changed, run `{UNLOCK}` and reconnect.",
                            UNLOCK = crate::UNLOCK_COMMAND
                        ));
                        return Ok(ResolvedHop {
                            addrs,
                            from_cache: true,
                        });
                    }
                    return Err(format!(
                        "{err}. A previous Nextfo block is still installed and also blocks system DNS; no cached address for this hop was found. Check `nextfo-cli guard status`, or use a literal IP, or run `{}`.",
                        crate::UNLOCK_COMMAND
                    ));
                }
                Err(err)
            }
        },
    }
}

/// Hint used when resolution failed and the cache could not help.
pub fn resolution_failed_hint() -> String {
    format!(
        "first-hop resolution failed; nothing was started. If a previous Nextfo block is still installed it also blocks system DNS: check `nextfo-cli guard status`, or use a literal IP, or run `{}`.",
        crate::UNLOCK_COMMAND
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEMP_DIR_SUFFIX: AtomicU64 = AtomicU64::new(0);
    const TEMP_DIR_CREATE_ATTEMPTS: usize = 32;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[derive(Default)]
    struct MemCache(BTreeMap<String, Vec<IpAddr>>);

    impl HopCache for MemCache {
        fn load(&self, host: &str) -> Option<Vec<IpAddr>> {
            let key = normalize_host(host)?;
            self.0.get(&key).cloned()
        }
        fn store(&mut self, host: &str, addrs: &[IpAddr]) -> Result<(), String> {
            let key = normalize_host(host).ok_or("not a domain")?;
            self.0.insert(key, addrs.to_vec());
            Ok(())
        }
    }

    struct Present(bool);

    impl BlockPresence for Present {
        fn nextfo_block_present(&self) -> Result<bool, String> {
            Ok(self.0)
        }
    }

    struct StatusFails;

    impl BlockPresence for StatusFails {
        fn nextfo_block_present(&self) -> Result<bool, String> {
            Err("status broke".into())
        }
    }

    fn run(
        host: &str,
        resolve: Result<Vec<IpAddr>, String>,
        cache: &mut dyn HopCache,
        block: &dyn BlockPresence,
    ) -> (Result<ResolvedHop, String>, Vec<String>, Vec<String>) {
        let mut pending = Some(resolve);
        let mut say = Vec::new();
        let mut warn = Vec::new();
        let out = resolve_with_cache(
            host,
            &mut |_| {
                pending
                    .take()
                    .unwrap_or_else(|| Err("already resolved".into()))
            },
            cache,
            block,
            &mut |s| say.push(s),
            &mut |s| warn.push(s),
        );
        (out, say, warn)
    }

    #[test]
    fn literal_is_returned_and_never_cached() {
        let mut cache = MemCache::default();
        let (out, say, warn) = run(
            "203.0.113.9",
            Err("must not be called".into()),
            &mut cache,
            &Present(true),
        );
        assert_eq!(
            out.unwrap(),
            ResolvedHop {
                addrs: vec![ip("203.0.113.9")],
                from_cache: false
            }
        );
        assert!(cache.0.is_empty());
        assert!(say.is_empty() && warn.is_empty());
    }

    #[test]
    fn successful_resolve_is_written_keyed_by_hostname() {
        let mut cache = MemCache::default();
        let addrs = vec![ip("203.0.113.10"), ip("2001:db8::1")];
        let (out, _, _) = run(
            "Example.COM",
            Ok(addrs.clone()),
            &mut cache,
            &Present(false),
        );
        assert_eq!(
            out.unwrap(),
            ResolvedHop {
                addrs: addrs.clone(),
                from_cache: false
            }
        );
        assert_eq!(cache.load("example.com"), Some(addrs.clone()));
        assert_eq!(cache.load("EXAMPLE.com"), Some(addrs));
        assert_eq!(cache.load("other.example.com"), None);
    }

    #[test]
    fn different_hosts_do_not_share_cached_addresses() {
        let mut cache = MemCache::default();
        cache
            .store("landing.example.com", &[ip("203.0.113.10")])
            .unwrap();
        cache
            .store("front.example.com", &[ip("203.0.113.30")])
            .unwrap();
        let (out, say, _) = run(
            "front.example.com",
            Err("blocked".into()),
            &mut cache,
            &Present(true),
        );
        let hop = out.unwrap();
        assert_eq!(hop.addrs, vec![ip("203.0.113.30")]);
        assert!(hop.from_cache);
        let text = say.join("\n");
        assert!(text.contains(FIRST_HOP_REDACTION), "{text}");
        assert!(!text.contains("203.0.113"), "{text}");
        assert!(!text.contains("front.example.com"), "{text}");
    }

    #[test]
    fn cache_is_used_only_when_a_kept_block_is_present() {
        let mut cache = MemCache::default();
        cache.store("example.com", &[ip("203.0.113.10")]).unwrap();

        let (out, say, _) = run(
            "example.com",
            Err("blocked".into()),
            &mut cache,
            &Present(true),
        );
        assert!(out.unwrap().from_cache);
        assert!(say.join("\n").contains(FIRST_HOP_REDACTION));

        let (out, say, _) = run(
            "example.com",
            Err("dns failed".into()),
            &mut cache,
            &Present(false),
        );
        assert_eq!(out.unwrap_err(), "dns failed");
        assert!(say.is_empty());
    }

    #[test]
    fn kept_block_without_cache_keeps_the_error() {
        let mut cache = MemCache::default();
        let (out, _, _) = run(
            "example.com",
            Err("dns failed".into()),
            &mut cache,
            &Present(true),
        );
        let err = out.unwrap_err();
        assert!(err.contains("dns failed"), "{err}");
        assert!(err.contains("no cached address"), "{err}");
        assert!(err.contains(crate::UNLOCK_COMMAND), "{err}");
    }

    #[test]
    fn status_failure_does_not_use_the_cache() {
        let mut cache = MemCache::default();
        cache.store("example.com", &[ip("203.0.113.10")]).unwrap();
        let (out, _, warn) = run(
            "example.com",
            Err("dns failed".into()),
            &mut cache,
            &StatusFails,
        );
        assert_eq!(out.unwrap_err(), "dns failed");
        assert!(warn.iter().any(|w| w.contains("status broke")), "{warn:?}");
    }

    fn unique_dir_for_stamp(nanos: u128) -> PathBuf {
        let temp = std::env::temp_dir();
        for _ in 0..TEMP_DIR_CREATE_ATTEMPTS {
            let suffix = loop {
                let current = TEMP_DIR_SUFFIX.load(Ordering::Relaxed);
                let next = current
                    .checked_add(1)
                    .expect("hop-cache test directory suffix exhausted");
                if TEMP_DIR_SUFFIX
                    .compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
                {
                    break current;
                }
            };
            let dir = temp.join(format!(
                "nextfo-hop-cache-test-{}-{nanos}-{suffix}",
                std::process::id()
            ));
            match fs::create_dir(&dir) {
                Ok(()) => return dir,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("failed to create hop-cache test directory: {error}"),
            }
        }
        panic!("hop-cache test directory collision retry limit exceeded");
    }

    fn unique_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        unique_dir_for_stamp(nanos)
    }

    #[test]
    fn temp_dir_helper_does_not_alias_repeated_stamp() {
        let first = unique_dir_for_stamp(123);
        let second = unique_dir_for_stamp(123);
        assert_ne!(first, second);
        assert!(first.is_dir());
        assert!(second.is_dir());
        fs::remove_dir(&first).unwrap();
        fs::remove_dir(&second).unwrap();
    }

    #[test]
    fn file_cache_round_trip_in_a_temp_dir() {
        let dir = unique_dir();
        let path = dir.join(CACHE_FILE_NAME);
        let mut cache = FileHopCache::new(path.clone());
        cache
            .store("example.com", &[ip("203.0.113.10"), ip("203.0.113.11")])
            .unwrap();
        cache
            .store("front.example.com", &[ip("203.0.113.30")])
            .unwrap();
        // A second store updates only that host.
        cache.store("example.com", &[ip("203.0.113.20")]).unwrap();
        let reopened = FileHopCache::new(path.clone());
        assert_eq!(reopened.load("EXAMPLE.com"), Some(vec![ip("203.0.113.20")]));
        assert_eq!(
            reopened.load("front.example.com"),
            Some(vec![ip("203.0.113.30")])
        );
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("example.com 203.0.113.20"));
        assert!(!text.contains("203.0.113.10"), "{text}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_cache_write_is_atomic_and_leaves_no_tmp() {
        // G-34: no fixed tmp name to plant/clobber, no delete-then-
        // rename window, no tmp litter after success or replacement.
        let dir = unique_dir();
        let path = dir.join(CACHE_FILE_NAME);
        // A planted link at the old fixed tmp name is never followed.
        let target = dir.join("target.txt");
        fs::write(&target, b"keep").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, path.with_extension("txt.tmp")).unwrap();
        let mut cache = FileHopCache::new(path.clone());
        cache.store("example.com", &[ip("203.0.113.10")]).unwrap();
        cache.store("example.com", &[ip("203.0.113.20")]).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"keep");
        assert_eq!(cache.load("example.com"), Some(vec![ip("203.0.113.20")]));
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().all(|n| !n.contains(".tmp-")),
            "tmp litter: {names:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_cache_ignores_corrupt_lines_and_literals() {
        let dir = unique_dir();
        let path = dir.join(CACHE_FILE_NAME);
        fs::write(
            &path,
            "# comment\n\nexample.com not-an-ip 203.0.113.10\n203.0.113.9 203.0.113.8\nbadline\n",
        )
        .unwrap();
        let cache = FileHopCache::new(path);
        assert_eq!(cache.load("example.com"), Some(vec![ip("203.0.113.10")]));
        assert_eq!(cache.load("203.0.113.9"), None);
        let _ = fs::remove_dir_all(&dir);
    }

    // ---------- S-17: canonical location with legacy migration ----------

    #[test]
    fn canonical_path_is_the_service_run_directory() {
        assert_eq!(
            canonical_cache_path_from(Some("C:\\ProgramData".into())),
            Some(
                PathBuf::from("C:\\ProgramData")
                    .join("Nextfo")
                    .join("run")
                    .join(CACHE_FILE_NAME)
            )
        );
        assert_eq!(canonical_cache_path_from(None), None);
        assert_eq!(canonical_cache_path_from(Some("".into())), None);
        // G-14: caller-controlled environment shapes are refused.
        assert_eq!(canonical_cache_path_from(Some("relative".into())), None);
        assert_eq!(
            canonical_cache_path_from(Some("\\\\server\\share".into())),
            None
        );
        assert_eq!(
            canonical_cache_path_from(Some("C:\\ProgramData\\..\\evil".into())),
            None
        );
    }

    #[test]
    fn migrating_cache_never_copies_legacy_into_primary() {
        let dir = unique_dir();
        let primary_path = dir.join("run").join(CACHE_FILE_NAME);
        fs::create_dir_all(primary_path.parent().unwrap()).unwrap();
        let legacy_path = dir.join(".nextfo").join(CACHE_FILE_NAME);
        let mut legacy = FileHopCache::new(legacy_path.clone());
        legacy.store("example.com", &[ip("203.0.113.10")]).unwrap();
        legacy
            .store("front.example.com", &[ip("203.0.113.30")])
            .unwrap();
        let mut primary = FileHopCache::new_in_existing_dir(primary_path.clone());
        primary.store("example.com", &[ip("203.0.113.20")]).unwrap();

        let mut cache = MigratingFileHopCache::new(primary, Some(legacy));
        // Primary wins on load; legacy-only entries still resolve.
        assert_eq!(cache.load("example.com"), Some(vec![ip("203.0.113.20")]));
        assert_eq!(
            cache.load("front.example.com"),
            Some(vec![ip("203.0.113.30")])
        );
        // G-14: a store writes only the fresh entry to primary; the
        // legacy-only entry must not cross into the trusted file.
        cache
            .store("new.example.com", &[ip("203.0.113.40")])
            .unwrap();
        let reopened = FileHopCache::new(primary_path);
        assert_eq!(reopened.load("front.example.com"), None);
        assert_eq!(reopened.load("example.com"), Some(vec![ip("203.0.113.20")]));
        assert_eq!(
            reopened.load("new.example.com"),
            Some(vec![ip("203.0.113.40")])
        );
        assert!(legacy_path.is_file(), "legacy cache is never deleted");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrating_cache_falls_back_to_legacy_without_creating_the_run_dir() {
        let dir = unique_dir();
        let primary_path = dir.join("run").join(CACHE_FILE_NAME);
        let legacy_path = dir.join(".nextfo").join(CACHE_FILE_NAME);
        let mut cache = MigratingFileHopCache::new(
            FileHopCache::new_in_existing_dir(primary_path.clone()),
            Some(FileHopCache::new(legacy_path.clone())),
        );
        cache.store("example.com", &[ip("203.0.113.10")]).unwrap();
        assert!(
            !primary_path.parent().unwrap().exists(),
            "the CLI must not create the service run directory"
        );
        assert_eq!(cache.load("example.com"), Some(vec![ip("203.0.113.10")]));
        assert_eq!(
            FileHopCache::new(legacy_path).load("example.com"),
            Some(vec![ip("203.0.113.10")])
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
