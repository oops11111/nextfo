//! On-disk cache of the last resolved first-hop address, per hostname.
//!
//! A kept Nextfo WFP block also blocks system DNS, so a later
//! `connect --tun --guard` cannot resolve a domain landing or front.
//! After a successful resolve the addresses are stored under
//! `%USERPROFILE%\.nextfo\` (never in the repository), keyed by hostname
//! so a different hop cannot reuse the wrong IP. When a kept block is
//! present and resolution fails, the cached addresses are used and the
//! user is told so, with the address redacted as `<FIRST-HOP>`.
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

/// Relative path under the user's home (`.nextfo/`).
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
}

impl FileHopCache {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// `%USERPROFILE%\.nextfo\first-hop-cache.txt`, or `HOME` if
    /// `USERPROFILE` is unset. `None` when neither is set.
    pub fn from_default_path() -> Option<Self> {
        default_cache_path().map(Self::new)
    }

    fn read_map(&self) -> BTreeMap<String, Vec<IpAddr>> {
        fs::read_to_string(&self.path)
            .ok()
            .map(|text| parse_cache(&text))
            .unwrap_or_default()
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
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)
                .map_err(|e| format!("failed to create hop-cache directory: {e}"))?;
        }
        let tmp = self.path.with_extension("txt.tmp");
        fs::write(&tmp, render_cache(&map))
            .map_err(|e| format!("failed to write hop-cache: {e}"))?;
        if self.path.exists() {
            let _ = fs::remove_file(&self.path);
        }
        fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("failed to replace hop-cache: {e}")
        })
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

/// Default path: `%USERPROFILE%\.nextfo\first-hop-cache.txt`.
pub fn default_cache_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".nextfo").join(CACHE_FILE_NAME))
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
}
