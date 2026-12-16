//! Secure the common root once. Every operation on an existing object
//! takes its pin, including the post-repair read. Independent resources
//! are unavailable if their own subtree cannot be verified.
use super::{is_audit_file_name, LogDirRefusal as Refusal, LogSetup};
use crate::startup_trace::{mark, Stage};
use std::path::{Path, PathBuf};

#[cfg(test)]
#[path = "service_dir_tests.rs"]
mod tests;

pub(crate) trait Ops {
    type Pin;
    type Entries: Iterator<Item = Result<(PathBuf, bool), Refusal>>;
    fn open(&mut self, p: &Path, dir: bool, managed: bool) -> Result<Option<Self::Pin>, Refusal>;
    fn create(&mut self, p: &Path) -> Result<(), Refusal>;
    fn is_already_secured(&mut self, pin: &Self::Pin) -> Result<bool, Refusal>;
    fn reset(&mut self, pin: &Self::Pin) -> Result<(), Refusal>;
    fn scan(&mut self, p: &Path) -> Result<Self::Entries, Refusal>;
}

fn secure<O: Ops>(
    ops: &mut O,
    path: &Path,
    dir: bool,
    level: bool,
    managed: bool,
) -> Result<O::Pin, Refusal> {
    let pin = match ops.open(path, dir, managed)? {
        Some(pin) => pin,
        None if level => {
            // Includes ERROR_ALREADY_EXISTS. The winning object still has
            // to pass exactly the same checks as any pre-existing directory.
            ops.create(path)?;
            ops.open(path, true, true)?.ok_or(Refusal::CreateFailed)?
        }
        None => return Err(Refusal::ProbeFailed),
    };
    if !ops.is_already_secured(&pin)? {
        // Existing data can have a deliberately narrower policy. Refuse
        // unproven data instead of granting access by replacing that policy.
        if !managed {
            return Err(Refusal::ResetFailed);
        }
        ops.reset(&pin)?;
        if !ops.is_already_secured(&pin)? {
            return Err(Refusal::ResetFailed);
        }
    }
    Ok(pin)
}

fn subtree<O: Ops>(ops: &mut O, base: &Path, logs: bool) -> Result<(), Refusal> {
    let pin = secure(ops, base, true, true, true)?;
    // Reapplying an inheritable DACL can propagate to existing children.
    // Prove their effective rights even when the parent needs no write.
    // Retain each ancestor pin while enumerating. Depth uses no call stack.
    let mut stack = vec![(pin, ops.scan(base)?)];
    while let Some((_, entries)) = stack.last_mut() {
        let Some(entry) = entries.next() else {
            stack.pop();
            continue;
        };
        let (path, dir) = entry?;
        let audit = logs
            && path.parent() == Some(base)
            && path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|name| is_audit_file_name(&name.to_ascii_lowercase()));
        if audit && dir {
            return Err(Refusal::ProbeFailed);
        }
        let child = secure(ops, &path, dir, false, audit)?;
        if dir {
            stack.push((child, ops.scan(&path)?));
        }
    }
    Ok(())
}

pub(crate) fn setup<O: Ops>(ops: Result<O, Refusal>, root: &Path) -> [LogSetup; 3] {
    let pinned = ops.and_then(|mut ops| {
        let pin = secure(&mut ops, root, true, true, true)?;
        Ok((ops, pin))
    });
    mark(Stage::RootReady, pinned.is_ok());
    let mut pinned = pinned;
    [
        ("logs", Stage::LogsReady),
        ("run", Stage::RunReady),
        ("config", Stage::ConfigReady),
    ]
    .map(|(name, stage)| {
        let path = root.join(name);
        let result = match &mut pinned {
            Ok((ops, _)) => subtree(ops, &path, name == "logs"),
            Err(reason) => Err(*reason),
        };
        mark(stage, result.is_ok());
        match result {
            Ok(()) => LogSetup::Enabled(path),
            Err(reason) => LogSetup::Disabled(reason),
        }
    })
}
