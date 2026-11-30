//! Startup-only trusted input and teardown-only publication; no request-path I/O.
use super::*;
use crate::fs_trust::{
    dangerous_mask, is_admin_owner, is_admin_trustee, ComponentRole, ObjectFacts,
    SID_ADMINISTRATORS, SID_SYSTEM,
};
use crate::windows::{fs_trust, session_host};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn private(f: &ObjectFacts, directory: bool) -> bool {
    !f.is_reparse_point
        && f.is_directory == directory
        && !f.null_dacl
        && [SID_SYSTEM, SID_ADMINISTRATORS].contains(&f.owner_sid.as_str())
        && !f.allow_aces.is_empty()
        && f.allow_aces
            .iter()
            .all(|(sid, _)| [SID_SYSTEM, SID_ADMINISTRATORS].contains(&sid.as_str()))
}
fn ancestor_trusted(f: &ObjectFacts) -> bool {
    !f.is_reparse_point
        && f.is_directory
        && !f.null_dacl
        && is_admin_owner(&f.owner_sid)
        && f.allow_aces.iter().all(|(sid, mask)| {
            is_admin_trustee(sid) || mask & dangerous_mask(ComponentRole::Ancestor) == 0
        })
}
fn ancestors(path: &str) -> bool {
    let Ok(facts) = fs_trust::component_facts(path) else {
        return false;
    };
    facts.iter().all(ancestor_trusted)
}
fn save(path: &std::path::Path, bytes: &[u8]) -> bool {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| {
            if !fs_trust::timing_file_trusted(&f, |facts| private(facts, false)) {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            f.write_all(bytes)?;
            f.sync_all()
        })
        .is_ok()
}
fn frequency() -> Option<u64> {
    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceFrequency(v: *mut i64) -> i32;
    }
    let mut v = 0i64;
    // SAFETY: valid scalar output.
    (unsafe { QueryPerformanceFrequency(&mut v) } != 0 && v > 0).then_some(v as u64)
}
fn image_hash() -> Option<String> {
    let mut file = File::open(std::env::current_exe().ok()?).ok()?;
    if file.metadata().ok()?.len() > 64 * 1024 * 1024 {
        return None;
    }
    let mut hash = Sha256::new();
    let mut buf = [0u8; 16384];
    let mut count = 0u64;
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > 64 * 1024 * 1024 {
            return None;
        }
        hash.update(&buf[..n]);
    }
    Some(format!("{:x}", hash.finalize()))
}
pub(crate) struct Publication {
    dir: PathBuf,
    _control_pin: File,
}
pub(crate) fn initialize() -> Option<Publication> {
    startup_gate(candidate_build(), load).flatten()
}
fn creation() -> Option<u64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut created = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exit = created;
    let mut kernel = created;
    let mut user = created;
    // SAFETY: current process pseudo-handle and four valid scalar outputs.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    (ok != 0)
        .then_some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}
fn utc_ms() -> Option<u64> {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis(),
    )
    .ok()
}
fn load() -> Option<Publication> {
    if CAPTURE.get().is_some() {
        return None;
    }
    let dir = session_host::program_data_dir().join("status-timing");
    let text = dir.to_str()?;
    if !ancestors(text) || !private(&fs_trust::object_facts(text).ok()?, true) {
        return None;
    }
    let (bytes, control_pin) =
        fs_trust::timing_read(dir.join("control.json").to_str()?, 4096, |f| {
            private(f, false)
        })?;
    let control: Control = serde_json::from_slice(&bytes).ok()?;
    let utc_before = utc_ms()?;
    if !control.valid(utc_before) || !image_hash()?.eq_ignore_ascii_case(&control.candidate_sha256)
    {
        return None;
    }
    if dir.join("final.json").exists() {
        return None;
    }
    let process_creation = creation()?;
    let frequency = frequency()?;
    let qpc_before = now()?;
    let utc_after = utc_ms()?;
    let qpc_after = now()?;
    if !control.valid(utc_after) {
        return None;
    }
    let (start, ticks) = conservative_window(
        control.expires_unix_ms,
        utc_before,
        utc_after,
        qpc_before,
        qpc_after,
        frequency,
    )?;
    let expiry = control.expires_unix_ms;
    let mut capture = Capture::new(control, frequency, start, (expiry - utc_after).min(120_000))?;
    capture.window_ticks = ticks;
    capture.process_id = std::process::id();
    capture.process_creation = Some(process_creation);
    capture.control_digest = format!("{:x}", Sha256::digest(&bytes));
    let mut ready = serde_json::json!({"schema":capture.schema(),"ready":true,"process_id":capture.process_id,"process_creation":capture.process_creation,"candidate_build":true,"candidate_sha256":capture.control.candidate_sha256,"control_digest":capture.control_digest,"frequency":frequency,"start_qpc":start,"window_ticks":ticks,"utc_before_hash_ms":utc_before,"utc_after_hash_ms":utc_after,"qpc_after_utc":qpc_after,"source_pin":"external_root_evidence"});
    if capture.schema() == 2 {
        ready["leaf_capture"] = serde_json::json!(true);
    }
    let ready = serde_json::to_vec(&ready).ok()?;
    if !publish_ready(
        || save(&dir.join("ready.json"), &ready),
        || {
            if utc_ms().is_none_or(|utc| utc >= expiry)
                || now().is_none_or(|qpc| qpc < start || qpc - start > ticks)
            {
                return false;
            }
            CAPTURE.set(Mutex::new(capture)).is_ok()
        },
    ) {
        return None;
    }
    Some(Publication {
        dir,
        _control_pin: control_pin,
    })
}
pub(crate) fn publish(publication: Option<Publication>, worker_joined: bool, core_cleaned: bool) {
    let Some(publication) = publication else {
        return;
    };
    let Some(bytes) = update(|c| c.output(worker_joined, core_cleaned)).flatten() else {
        return;
    };
    if !save(&publication.dir.join("final.json"), &bytes) {
        update(|c| c.fail(Failure::Publication));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_private_file_and_directory_facts_refuse_untrusted_shapes() {
        let mut facts = ObjectFacts {
            owner_sid: SID_ADMINISTRATORS.into(),
            allow_aces: vec![
                (SID_SYSTEM.into(), 0x001f01ff),
                (SID_ADMINISTRATORS.into(), 0x001f01ff),
            ],
            ..ObjectFacts::default()
        };
        assert!(private(&facts, false));
        assert!(!private(&facts, true));
        facts.is_directory = true;
        assert!(private(&facts, true));
        assert!(ancestor_trusted(&facts));
        facts.allow_aces.push(("S-1-5-21-999".into(), 64));
        assert!(!private(&facts, true));
        assert!(!ancestor_trusted(&facts));
        facts.allow_aces.pop();
        facts.is_reparse_point = true;
        assert!(!private(&facts, true));
        assert!(!ancestor_trusted(&facts));
        facts.is_reparse_point = false;
        facts.null_dacl = true;
        assert!(!private(&facts, true));
    }
}
