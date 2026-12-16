//! Audit directory policy and shared service startup. The service uses the
//! pinned checks in `service_dirs`. The single-directory API below remains
//! available for callers requiring an unconditional reset.
//!
//! `%ProgramData%` is writable by standard users, so `%ProgramData%\Nextfo`
//! (and `…\logs`) may already exist, created by someone else, possibly as a
//! junction / symlink pointing elsewhere, or with a permissive ACL. At
//! startup the service checks each level, parent first:
//!
//! | Found | Action |
//! | --- | --- |
//! | missing | create with the protected DACL (SYSTEM / Administrators) |
//! | directory, not a reparse point | reset: owner Administrators, protected DACL SYSTEM / Administrators only (inheritance from `%ProgramData%` removed) |
//! | reparse point (junction, symlink, mount point) | **disable file logging**, `audit_degraded` |
//! | not a directory | disable file logging, `audit_degraded` |
//! | probe / create / reset fails | disable file logging, `audit_degraded` |
//!
//! Existing `audit.log*` files inside get the same treatment (reset, or
//! disable if one is a reparse point). After a create or reset each level is
//! probed again and must still be a plain directory. File logging being
//! disabled never blocks a request: unlock must stay reachable.
//!
//! The Windows glue (`windows::logdir`) implements [`DirOps`] with handles
//! opened `FILE_FLAG_OPEN_REPARSE_POINT` so the reset applies to the object
//! that was checked, not to a link target. Tests use a fake [`DirOps`] and
//! never touch `%ProgramData%`.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::audit::{
    AuditSink, DisabledSink, RotatingFileSink, AUDIT_FILE, DEFAULT_MAX_BYTES, DEFAULT_MAX_FILES,
};

#[cfg(any(windows, test))]
#[path = "service_dir_policy.rs"]
pub(crate) mod service_dirs;

/// What is at a path (links are not followed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PathProbe {
    /// Something exists at the path.
    pub exists: bool,
    /// It is a directory.
    pub is_dir: bool,
    /// It is a symlink / junction / other reparse point.
    pub is_reparse_point: bool,
}

/// What to do with a directory level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirAction {
    /// Create it with the protected DACL.
    Create,
    /// Reset owner and DACL.
    ResetDacl,
}

/// Why file logging was disabled. Carries no paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogDirRefusal {
    /// A level (or an existing log file) is a reparse point.
    ReparsePoint,
    /// A level exists but is not a directory.
    NotADirectory,
    /// Could not inspect a path.
    ProbeFailed,
    /// Could not create a level.
    CreateFailed,
    /// Could not reset owner / DACL.
    ResetFailed,
}

impl fmt::Display for LogDirRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LogDirRefusal::ReparsePoint => {
                "log path is a reparse point (link); file logging disabled"
            }
            LogDirRefusal::NotADirectory => "log path is not a directory; file logging disabled",
            LogDirRefusal::ProbeFailed => "log path could not be inspected; file logging disabled",
            LogDirRefusal::CreateFailed => {
                "log directory could not be created; file logging disabled"
            }
            LogDirRefusal::ResetFailed => {
                "log directory ACL could not be reset; file logging disabled"
            }
        })
    }
}

/// Decision for one directory level.
pub fn plan_dir(p: PathProbe) -> Result<DirAction, LogDirRefusal> {
    if !p.exists {
        Ok(DirAction::Create)
    } else if p.is_reparse_point {
        Err(LogDirRefusal::ReparsePoint)
    } else if !p.is_dir {
        Err(LogDirRefusal::NotADirectory)
    } else {
        Ok(DirAction::ResetDacl)
    }
}

/// File-system operations the decision needs.
pub trait DirOps {
    /// Inspects `p` without following links.
    fn probe(&self, p: &Path) -> io::Result<PathProbe>;
    /// Creates directory `p` with the protected DACL.
    fn create_protected(&mut self, p: &Path) -> io::Result<()>;
    /// Sets owner Administrators and the protected SYSTEM / Administrators
    /// DACL on the object at `p` itself (never a link target).
    fn reset_acl(&mut self, p: &Path, is_dir: bool) -> io::Result<()>;
    /// Existing `audit.log*` entries in `dir`.
    fn audit_files(&self, dir: &Path) -> io::Result<Vec<PathBuf>>;
}

/// Result of [`secure_log_dirs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogSetup {
    /// Log into this directory.
    Enabled(PathBuf),
    /// File logging disabled; `audit_degraded` will be reported.
    Disabled(LogDirRefusal),
}

fn still_plain_dir(ops: &dyn DirOps, p: &Path) -> Result<(), LogDirRefusal> {
    let after = ops.probe(p).map_err(|_| LogDirRefusal::ProbeFailed)?;
    match plan_dir(after) {
        Ok(DirAction::ResetDacl) => Ok(()),
        Ok(DirAction::Create) => Err(LogDirRefusal::CreateFailed),
        Err(e) => Err(e),
    }
}

fn secure(ops: &mut dyn DirOps, levels: &[PathBuf]) -> Result<PathBuf, LogDirRefusal> {
    let mut last = None;
    for dir in levels {
        let probe = ops.probe(dir).map_err(|_| LogDirRefusal::ProbeFailed)?;
        match plan_dir(probe)? {
            DirAction::Create => ops
                .create_protected(dir)
                .map_err(|_| LogDirRefusal::CreateFailed)?,
            DirAction::ResetDacl => ops
                .reset_acl(dir, true)
                .map_err(|_| LogDirRefusal::ResetFailed)?,
        }
        still_plain_dir(ops, dir)?;
        last = Some(dir.clone());
    }
    let dir = last.ok_or(LogDirRefusal::ProbeFailed)?;
    let files = ops
        .audit_files(&dir)
        .map_err(|_| LogDirRefusal::ProbeFailed)?;
    for f in files {
        let p = ops.probe(&f).map_err(|_| LogDirRefusal::ProbeFailed)?;
        if !p.exists {
            continue;
        }
        if p.is_reparse_point {
            return Err(LogDirRefusal::ReparsePoint);
        }
        ops.reset_acl(&f, p.is_dir)
            .map_err(|_| LogDirRefusal::ResetFailed)?;
    }
    Ok(dir)
}

/// Secures `levels` (parent first, e.g. `[…\Nextfo, …\Nextfo\logs]`).
pub fn secure_log_dirs(ops: &mut dyn DirOps, levels: &[PathBuf]) -> LogSetup {
    match secure(ops, levels) {
        Ok(d) => LogSetup::Enabled(d),
        Err(e) => LogSetup::Disabled(e),
    }
}

/// The audit sink for a [`LogSetup`].
pub fn sink_for(setup: &LogSetup) -> Box<dyn AuditSink> {
    match setup {
        LogSetup::Enabled(d) => Box::new(RotatingFileSink::new(
            d.clone(),
            DEFAULT_MAX_BYTES,
            DEFAULT_MAX_FILES,
        )),
        LogSetup::Disabled(r) => Box::new(DisabledSink {
            reason: r.to_string(),
        }),
    }
}

/// Whether a directory entry name is an audit log file.
pub fn is_audit_file_name(name: &str) -> bool {
    name == AUDIT_FILE
        || name
            .strip_prefix(AUDIT_FILE)
            .and_then(|r| r.strip_prefix('.'))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Debug, Default)]
    struct FakeFs {
        entries: BTreeMap<PathBuf, PathProbe>,
        fail_probe: bool,
        fail_create: bool,
        fail_reset: bool,
        /// Simulates a swap: after reset, this path turns into a link.
        swap_after_reset: Option<PathBuf>,
        log: Vec<String>,
    }

    fn dir() -> PathProbe {
        PathProbe {
            exists: true,
            is_dir: true,
            is_reparse_point: false,
        }
    }
    fn link() -> PathProbe {
        PathProbe {
            exists: true,
            is_dir: true,
            is_reparse_point: true,
        }
    }
    fn file() -> PathProbe {
        PathProbe {
            exists: true,
            is_dir: false,
            is_reparse_point: false,
        }
    }

    impl DirOps for FakeFs {
        fn probe(&self, p: &Path) -> io::Result<PathProbe> {
            if self.fail_probe {
                return Err(io::Error::other("probe"));
            }
            Ok(self.entries.get(p).copied().unwrap_or_default())
        }
        fn create_protected(&mut self, p: &Path) -> io::Result<()> {
            self.log.push(format!("create {}", p.display()));
            if self.fail_create {
                return Err(io::Error::other("create"));
            }
            self.entries.insert(p.to_path_buf(), dir());
            Ok(())
        }
        fn reset_acl(&mut self, p: &Path, is_dir: bool) -> io::Result<()> {
            self.log.push(format!("reset {} {is_dir}", p.display()));
            if self.fail_reset {
                return Err(io::Error::other("reset"));
            }
            if self.swap_after_reset.as_deref() == Some(p) {
                self.entries.insert(p.to_path_buf(), link());
            }
            Ok(())
        }
        fn audit_files(&self, d: &Path) -> io::Result<Vec<PathBuf>> {
            Ok(self
                .entries
                .keys()
                .filter(|k| k.parent() == Some(d))
                .filter(|k| {
                    k.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(is_audit_file_name)
                })
                .cloned()
                .collect())
        }
    }

    fn levels() -> Vec<PathBuf> {
        vec![PathBuf::from("PD/Nextfo"), PathBuf::from("PD/Nextfo/logs")]
    }

    #[test]
    fn plan_table() {
        assert_eq!(plan_dir(PathProbe::default()), Ok(DirAction::Create));
        assert_eq!(plan_dir(dir()), Ok(DirAction::ResetDacl));
        assert_eq!(plan_dir(link()), Err(LogDirRefusal::ReparsePoint));
        assert_eq!(plan_dir(file()), Err(LogDirRefusal::NotADirectory));
        let file_link = PathProbe {
            is_dir: false,
            ..link()
        };
        assert_eq!(plan_dir(file_link), Err(LogDirRefusal::ReparsePoint));
    }

    #[test]
    fn missing_dirs_are_created_protected() {
        let mut fs = FakeFs::default();
        assert_eq!(
            secure_log_dirs(&mut fs, &levels()),
            LogSetup::Enabled(PathBuf::from("PD/Nextfo/logs"))
        );
        assert_eq!(fs.log, ["create PD/Nextfo", "create PD/Nextfo/logs"]);
    }

    #[test]
    fn existing_plain_dirs_and_log_files_get_their_acl_reset() {
        let mut fs = FakeFs::default();
        fs.entries.insert("PD/Nextfo".into(), dir());
        fs.entries.insert("PD/Nextfo/logs".into(), dir());
        fs.entries.insert("PD/Nextfo/logs/audit.log".into(), file());
        fs.entries
            .insert("PD/Nextfo/logs/audit.log.1".into(), file());
        fs.entries.insert("PD/Nextfo/logs/other.txt".into(), file());
        assert!(matches!(
            secure_log_dirs(&mut fs, &levels()),
            LogSetup::Enabled(_)
        ));
        assert_eq!(
            fs.log,
            [
                "reset PD/Nextfo true",
                "reset PD/Nextfo/logs true",
                "reset PD/Nextfo/logs/audit.log false",
                "reset PD/Nextfo/logs/audit.log.1 false",
            ]
        );
    }

    #[test]
    fn reparse_point_at_any_level_disables_without_touching_it() {
        for which in 0..2 {
            let mut fs = FakeFs::default();
            fs.entries.insert("PD/Nextfo".into(), dir());
            fs.entries.insert("PD/Nextfo/logs".into(), dir());
            fs.entries.insert(levels()[which].clone(), link());
            assert_eq!(
                secure_log_dirs(&mut fs, &levels()),
                LogSetup::Disabled(LogDirRefusal::ReparsePoint)
            );
            assert!(
                !fs.log
                    .iter()
                    .any(|l| l.contains(levels()[which].to_str().unwrap())
                        && l.ends_with(&format!("{} true", levels()[which].display()))),
                "{:?}",
                fs.log
            );
        }
    }

    #[test]
    fn linked_audit_file_disables() {
        let mut fs = FakeFs::default();
        fs.entries.insert("PD/Nextfo".into(), dir());
        fs.entries.insert("PD/Nextfo/logs".into(), dir());
        let mut l = link();
        l.is_dir = false;
        fs.entries.insert("PD/Nextfo/logs/audit.log".into(), l);
        assert_eq!(
            secure_log_dirs(&mut fs, &levels()),
            LogSetup::Disabled(LogDirRefusal::ReparsePoint)
        );
    }

    #[test]
    fn failures_disable_file_logging() {
        let mut fs = FakeFs {
            fail_reset: true,
            ..Default::default()
        };
        fs.entries.insert("PD/Nextfo".into(), dir());
        assert_eq!(
            secure_log_dirs(&mut fs, &levels()),
            LogSetup::Disabled(LogDirRefusal::ResetFailed)
        );
        let mut fs = FakeFs {
            fail_create: true,
            ..Default::default()
        };
        assert_eq!(
            secure_log_dirs(&mut fs, &levels()),
            LogSetup::Disabled(LogDirRefusal::CreateFailed)
        );
        let mut fs = FakeFs {
            fail_probe: true,
            ..Default::default()
        };
        assert_eq!(
            secure_log_dirs(&mut fs, &levels()),
            LogSetup::Disabled(LogDirRefusal::ProbeFailed)
        );
        let mut fs = FakeFs::default();
        fs.entries.insert("PD/Nextfo".into(), file());
        assert_eq!(
            secure_log_dirs(&mut fs, &levels()),
            LogSetup::Disabled(LogDirRefusal::NotADirectory)
        );
    }

    #[test]
    fn swap_to_link_after_reset_is_caught() {
        let mut fs = FakeFs {
            swap_after_reset: Some("PD/Nextfo/logs".into()),
            ..Default::default()
        };
        fs.entries.insert("PD/Nextfo".into(), dir());
        fs.entries.insert("PD/Nextfo/logs".into(), dir());
        assert_eq!(
            secure_log_dirs(&mut fs, &levels()),
            LogSetup::Disabled(LogDirRefusal::ReparsePoint)
        );
    }

    #[test]
    fn disabled_setup_gives_a_degraded_sink() {
        assert!(sink_for(&LogSetup::Disabled(LogDirRefusal::ReparsePoint)).degraded());
        let d = std::env::temp_dir();
        assert!(!sink_for(&LogSetup::Enabled(d)).degraded());
    }

    #[test]
    fn refusal_text_has_no_paths() {
        for r in [
            LogDirRefusal::ReparsePoint,
            LogDirRefusal::NotADirectory,
            LogDirRefusal::ProbeFailed,
            LogDirRefusal::CreateFailed,
            LogDirRefusal::ResetFailed,
        ] {
            let t = r.to_string();
            assert!(!t.contains('\\') && !t.contains("ProgramData"), "{t}");
            assert!(t.contains("disabled"));
        }
    }

    #[test]
    fn audit_file_names() {
        for ok in ["audit.log", "audit.log.1", "audit.log.4"] {
            assert!(is_audit_file_name(ok), "{ok}");
        }
        for bad in [
            "audit.log.",
            "audit.log.x",
            "audit.logx",
            "other.log",
            "audit.log.1.tmp",
        ] {
            assert!(!is_audit_file_name(bad), "{bad}");
        }
    }
}
