//! Fixed synthetic authoring only. Generated MSI files are never executed.
use embala_msi::{FileSpec, MsiArch, MsiSpec};
use msi::{Delete, Expr, Package, Select, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Cursor, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const PAYLOADS: [(&str, &[u8], &str); 2] = [
    (
        "fixture.txt",
        b"Nextfo synthetic fixture only.\n",
        "5bd5f85c987c3e752fc33ef3d4d2cc6d9b663370edba2eb9354fb1d9ef93ffa7",
    ),
    (
        "readme.txt",
        b"Not a product binary or installer acceptance.\n",
        "e8bf0f4e73ad772b02e9114ca51f301e4ae70abc61fa754f2c883e37d2e14836",
    ),
];
const MAX_MSI: u64 = 2 * 1024 * 1024;
const REMOVED: [&str; 3] = ["AppShortcut", "ShortcutComponent", "ShortcutRegistry"];
type Snapshot = BTreeMap<String, Vec<Vec<Value>>>;

fn invalid(category: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, category)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn link_flags(symlink: bool, attributes: u32) -> bool {
    symlink || attributes & 0x400 != 0
}

fn link_or_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        link_flags(meta.file_type().is_symlink(), meta.file_attributes())
    }
    #[cfg(not(windows))]
    {
        link_flags(meta.file_type().is_symlink(), 0)
    }
}

// Checks every existing ancestor too. Not an atomic no-follow guarantee
// against a concurrently hostile writer; this fixture owns its fresh directory.
fn trusted_path(path: &Path, file: bool) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(invalid("absolute_fixture_root_required"));
    }
    for ancestor in path.ancestors() {
        let meta = fs::symlink_metadata(ancestor)?;
        if link_or_reparse(&meta) {
            return Err(invalid("link_or_reparse"));
        }
        if ancestor != path && !meta.is_dir() {
            return Err(invalid("ancestor_not_directory"));
        }
    }
    if fs::symlink_metadata(path)?.is_file() != file {
        return Err(invalid("wrong_path_kind"));
    }
    Ok(())
}

fn leaf(name: &str) -> io::Result<()> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        || name == "."
        || name.contains("..")
        || Path::new(name)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(invalid("invalid_leaf"));
    }
    Ok(())
}

#[derive(Clone)]
struct Entry {
    source: String,
    destination: String,
    length: u64,
    sha256: String,
}

fn manifest() -> Vec<Entry> {
    PAYLOADS
        .iter()
        .map(|(name, bytes, hash)| Entry {
            source: (*name).into(),
            destination: (*name).into(),
            length: bytes.len() as u64,
            sha256: (*hash).into(),
        })
        .collect()
}

fn validate(root: &Path, entries: &[Entry], output: &str) -> io::Result<()> {
    trusted_path(root, false)?;
    leaf(output)?;
    if output != "fixture.msi" || root.join(output).try_exists()? {
        return Err(invalid("output_not_fresh"));
    }
    if entries.len() != PAYLOADS.len() {
        return Err(invalid("manifest_count"));
    }
    let mut seen = BTreeSet::new();
    for entry in entries {
        leaf(&entry.source)?;
        leaf(&entry.destination)?;
        if !seen.insert(entry.destination.as_str()) {
            return Err(invalid("duplicate_destination"));
        }
        let Some((_, expected, hash)) = PAYLOADS
            .iter()
            .find(|p| p.0 == entry.source && p.0 == entry.destination)
        else {
            return Err(invalid("not_fixed_payload"));
        };
        if entry.length != expected.len() as u64 || entry.sha256 != *hash || entry.length > 1024 {
            return Err(invalid("manifest_integrity"));
        }
        let path = root.join(&entry.source);
        trusted_path(&path, true)?;
        let mut source = File::open(&path)?;
        if source.metadata()?.len() != entry.length {
            return Err(invalid("payload_length"));
        }
        let mut data = Vec::new();
        Read::by_ref(&mut source)
            .take(entry.length + 1)
            .read_to_end(&mut data)?;
        trusted_path(&path, true)?;
        if data != *expected || hex(&Sha256::digest(&data)) != entry.sha256 {
            return Err(invalid("payload_digest"));
        }
    }
    Ok(())
}

struct OwnedCase {
    root: PathBuf,
    files: Vec<PathBuf>,
}

impl OwnedCase {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/synthetic-msi-fixtures");
        // Only create beneath this fixed tool root, after validating its parent.
        trusted_path(Path::new(env!("CARGO_MANIFEST_DIR")), false)?;
        let target = base.parent().unwrap();
        match fs::create_dir(target) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        trusted_path(target, false)?;
        match fs::create_dir(&base) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        trusted_path(&base, false)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| invalid("clock_before_epoch"))?
            .as_nanos();
        let root = base.join(format!(
            "fixture-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root)?;
        trusted_path(&root, false)?;
        let mut case = Self {
            root,
            files: Vec::new(),
        };
        for (name, bytes, _) in PAYLOADS {
            case.create(name, bytes)?;
        }
        Ok(case)
    }

    fn create(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        leaf(name)?;
        trusted_path(&self.root, false)?;
        let path = self.root.join(name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        self.files.push(path);
        file.write_all(data)?;
        file.sync_all()
    }

    fn cleanup(&mut self) -> io::Result<()> {
        trusted_path(&self.root, false)?;
        // No recursive removal, no unknown files, no external paths.
        let actual: BTreeSet<_> = fs::read_dir(&self.root)?
            .map(|r| r.map(|e| e.path()))
            .collect::<io::Result<_>>()?;
        if actual != self.files.iter().cloned().collect() {
            return Err(invalid("unknown_fixture_child"));
        }
        for path in &self.files {
            trusted_path(path, true)?;
        }
        for path in self.files.drain(..) {
            fs::remove_file(path)?;
        }
        fs::remove_dir(&self.root)
    }
}

// Deliberately retain failed/unknown evidence. No implicit recursive Drop.
fn spec(root: &Path) -> MsiSpec {
    MsiSpec {
        name: "nextfo-synthetic-msi".into(),
        display_name: "NextfoSynthetic".into(),
        version: "0.0.1".into(),
        identifier: "org.nextfo.synthetic.msi".into(),
        publisher: "NextfoSynthetic".into(),
        description: "Synthetic offline feasibility only".into(),
        homepage: None,
        arch: MsiArch::X86_64,
        main_executable: "fixture.txt".into(),
        files: PAYLOADS
            .iter()
            .map(|(name, _, _)| FileSpec {
                src: root.join(name),
                dest: (*name).into(),
            })
            .collect(),
        service: None,
        add_to_path: false,
        registry: Vec::new(),
    }
}

fn snapshot<F: Read + Seek>(package: &mut Package<F>) -> io::Result<Snapshot> {
    let names: Vec<_> = package.tables().map(|t| t.name().to_owned()).collect();
    let mut all = BTreeMap::new();
    for name in names {
        let mut rows: Vec<_> = package
            .select_rows(Select::table(&name))?
            .map(|r| (0..r.len()).map(|i| r[i].clone()).collect::<Vec<_>>())
            .collect();
        rows.sort();
        all.insert(name, rows);
    }
    Ok(all)
}

fn strings(values: &[&str]) -> Vec<Value> {
    values.iter().map(|v| Value::from(*v)).collect()
}

fn shortcut_tuple() -> BTreeMap<&'static str, Vec<Value>> {
    BTreeMap::from([
        (
            "Registry",
            vec![
                Value::from("ShortcutRegistry"),
                Value::Int(1),
                Value::from("Software\\NextfoSynthetic\\nextfo-synthetic-msi"),
                Value::from("installed"),
                Value::from("#1"),
                Value::from("ShortcutComponent"),
            ],
        ),
        (
            "FeatureComponents",
            strings(&["MainFeature", "ShortcutComponent"]),
        ),
        (
            "Component",
            vec![
                Value::from("ShortcutComponent"),
                Value::from("{7A0835C8-2FE0-5FCB-9A3D-458E66DDDE34}"),
                Value::from("ProgramMenuFolder"),
                Value::Int(260),
                Value::Null,
                Value::from("ShortcutRegistry"),
            ],
        ),
        (
            "Shortcut",
            vec![
                Value::from("AppShortcut"),
                Value::from("ProgramMenuFolder"),
                Value::from("F4|NextfoSynthetic"),
                Value::from("ShortcutComponent"),
                Value::from("[#f0]"),
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null,
                Value::from("INSTALLDIR"),
            ],
        ),
    ])
}

fn without_shortcut(before: &Snapshot) -> io::Result<Snapshot> {
    let expected = shortcut_tuple();
    for (table, row) in &expected {
        let rows = before
            .get(*table)
            .ok_or_else(|| invalid("tuple_table_missing"))?;
        if rows.iter().filter(|r| *r == row).count() != 1 {
            return Err(invalid("tuple_mismatch"));
        }
        if matches!(*table, "Registry" | "Shortcut") && rows.len() != 1 {
            return Err(invalid("extra_tuple_row"));
        }
    }
    let mut after = before.clone();
    for (table, row) in expected {
        after.get_mut(table).unwrap().retain(|r| r != &row);
    }
    // No other row may reference any removed identifier, in any table.
    for rows in after.values() {
        for row in rows {
            if row
                .iter()
                .any(|v| v.as_str().is_some_and(|s| REMOVED.contains(&s)))
            {
                return Err(invalid("external_tuple_reference"));
            }
        }
    }
    Ok(after)
}

fn remove_shortcut(path: &Path) -> io::Result<()> {
    trusted_path(path, true)?;
    let mut package = msi::open_rw(path)?;
    let before = snapshot(&mut package)?;
    let expected = without_shortcut(&before)?; // All guards before any edit.
    for (table, key, value) in [
        ("Shortcut", "Shortcut", "AppShortcut"),
        ("FeatureComponents", "Component_", "ShortcutComponent"),
        ("Registry", "Registry", "ShortcutRegistry"),
        ("Component", "Component", "ShortcutComponent"),
    ] {
        package.delete_rows(Delete::from(table).with(Expr::col(key).eq(Expr::string(value))))?;
    }
    package.flush()?;
    drop(package);
    let mut reopened = msi::open(path)?;
    if snapshot(&mut reopened)? != expected {
        return Err(invalid("unexpected_table_change"));
    }
    Ok(())
}

fn verify(path: &Path) -> io::Result<Snapshot> {
    trusted_path(path, true)?;
    if fs::metadata(path)?.len() > MAX_MSI {
        return Err(invalid("msi_size"));
    }
    let mut package = msi::open(path)?;
    for table in [
        "ServiceInstall",
        "ServiceControl",
        "CustomAction",
        "Binary",
        "Environment",
    ] {
        if package.has_table(table) {
            return Err(invalid("forbidden_table"));
        }
    }
    let data = snapshot(&mut package)?;
    for name in ["Registry", "Shortcut"] {
        if !data.get(name).is_some_and(Vec::is_empty) {
            return Err(invalid("remaining_registry_or_shortcut"));
        }
    }
    let properties: BTreeMap<_, _> = data["Property"]
        .iter()
        .map(|r| (r[0].as_str().unwrap(), r[1].as_str().unwrap()))
        .collect();
    for (key, value) in [
        ("ProductName", "NextfoSynthetic"),
        ("ProductVersion", "0.0.1"),
        ("Manufacturer", "NextfoSynthetic"),
        ("ALLUSERS", "1"),
        ("ARPCOMMENTS", "Synthetic offline feasibility only"),
    ] {
        if properties.get(key) != Some(&value) {
            return Err(invalid("arp_property"));
        }
    }
    let dirs: BTreeMap<_, _> = data["Directory"]
        .iter()
        .map(|r| (r[0].as_str().unwrap(), (&r[1], &r[2])))
        .collect();
    if dirs.get("ProgramFiles64Folder") != Some(&(&Value::from("TARGETDIR"), &Value::from(".")))
        || dirs.get("INSTALLDIR")
            != Some(&(
                &Value::from("ProgramFiles64Folder"),
                &Value::from("D1|NextfoSynthetic"),
            ))
    {
        return Err(invalid("program_files_layout"));
    }
    let components = &data["Component"];
    let files = &data["File"];
    if components.len() != 2 || files.len() != 2 || data["FeatureComponents"].len() != 2 {
        return Err(invalid("file_component_count"));
    }
    for (i, (name, bytes, _)) in PAYLOADS.iter().enumerate() {
        let f = format!("f{i}");
        let c = format!("c{i}");
        let row = files
            .iter()
            .find(|r| r[0].as_str() == Some(&f))
            .ok_or_else(|| invalid("missing_file"))?;
        if row[1] != Value::from(c.as_str())
            || row[2] != Value::from(format!("F{}.TXT|{name}", i + 2))
            || row[3] != Value::Int(bytes.len() as i32)
        {
            return Err(invalid("file_mapping"));
        }
        if !components.iter().any(|r| {
            r[0] == Value::from(c.as_str())
                && r[2] == Value::from("INSTALLDIR")
                && r[3] == Value::Int(256)
                && r[5] == Value::from(f.as_str())
        }) || !data["FeatureComponents"].contains(&strings(&["MainFeature", &c]))
        {
            return Err(invalid("orphan_file_component"));
        }
    }
    for table in ["InstallExecuteSequence", "InstallUISequence"] {
        for row in &data[table] {
            if matches!(
                row[0].as_str(),
                Some(
                    "StopServices"
                        | "DeleteServices"
                        | "InstallServices"
                        | "StartServices"
                        | "WriteEnvironmentStrings"
                        | "RemoveEnvironmentStrings"
                )
            ) {
                return Err(invalid("forbidden_action"));
            }
        }
    }
    if data["Media"].len() != 1 {
        return Err(invalid("media_count"));
    }
    let cabinet_name = data["Media"][0][3]
        .as_str()
        .and_then(|s| s.strip_prefix('#'))
        .ok_or_else(|| invalid("cabinet_reference"))?;
    let mut cab_bytes = Vec::new();
    package
        .read_stream(cabinet_name)?
        .take(MAX_MSI + 1)
        .read_to_end(&mut cab_bytes)?;
    if cab_bytes.len() as u64 > MAX_MSI {
        return Err(invalid("cabinet_size"));
    }
    let mut cabinet = cab::Cabinet::new(Cursor::new(cab_bytes))?;
    let names: BTreeSet<_> = cabinet
        .folder_entries()
        .flat_map(|f| f.file_entries().map(|e| e.name().to_owned()))
        .collect();
    if names != BTreeSet::from(["f0".into(), "f1".into()]) {
        return Err(invalid("extra_cabinet_file"));
    }
    for (i, (_, bytes, hash)) in PAYLOADS.iter().enumerate() {
        let mut actual = Vec::new();
        cabinet
            .read_file(&format!("f{i}"))?
            .take(1025)
            .read_to_end(&mut actual)?;
        if actual != *bytes || hex(&Sha256::digest(&actual)) != *hash {
            return Err(invalid("cabinet_payload"));
        }
    }
    Ok(data)
}

/// Non-secret summary of one fixed synthetic case, never installer acceptance.
#[derive(Debug)]
pub struct FixtureSummary {
    /// SHA-256 of the final synthetic MSI, not a release artifact.
    pub sha256: String,
    /// Exactly two verified synthetic payload files.
    pub files: usize,
}

/// Author, edit, reopen and inspect one fixed synthetic MSI, then remove only
/// its exact owned files/directory. Never executes an MSI or arbitrary payload.
pub fn synthetic_fixture() -> io::Result<FixtureSummary> {
    let mut case = OwnedCase::new()?;
    validate(&case.root, &manifest(), "fixture.msi")?;
    case.create("fixture.msi", b"")?; // Own the output before upstream writes it.
    embala_msi::build(&spec(&case.root), &case.root.join("fixture.msi"))
        .map_err(|_| invalid("authoring_failed"))?;
    remove_shortcut(&case.root.join("fixture.msi"))?;
    verify(&case.root.join("fixture.msi"))?;
    let sha256 = hex(&Sha256::digest(fs::read(case.root.join("fixture.msi"))?));
    case.cleanup()?;
    Ok(FixtureSummary { sha256, files: 2 })
}

// Separate test-only authoring experiment; never a release/runtime path.
#[cfg(test)]
mod service_dependencies;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symlink_and_windows_reparse_flags_are_rejected() {
        assert!(!link_flags(false, 0));
        assert!(link_flags(true, 0));
        assert!(link_flags(false, 0x400));
        assert!(link_flags(true, 0x410));
    }

    #[test]
    fn real_authoring_edit_cabinet_tables_and_owned_cleanup() {
        let first = synthetic_fixture().unwrap();
        let second = synthetic_fixture().unwrap();
        assert_eq!(first.files, 2);
        assert_eq!(first.sha256, second.sha256);
        println!(
            "synthetic_files=2; byte_reproducible=true; owned_cleanup=true; msi_executed=false"
        );
        println!("synthetic_msi_sha256={}", first.sha256);
    }

    #[test]
    fn manifest_and_path_fail_before_any_msi_output() {
        let mut case = OwnedCase::new().unwrap();
        for bad in [
            "../fixture.txt",
            "/fixture.txt",
            "C:fixture.txt",
            "\\\\host\\file",
            "a/b",
            "a\\b",
            ".",
            "",
        ] {
            let mut entries = manifest();
            entries[0].destination = bad.into();
            assert!(validate(&case.root, &entries, "fixture.msi").is_err());
            assert!(validate(&case.root, &manifest(), bad).is_err());
        }
        for change in 0..5 {
            let mut entries = manifest();
            match change {
                0 => {
                    entries.pop();
                }
                1 => entries[1] = entries[0].clone(),
                2 => entries[0].length += 1,
                3 => entries[0].sha256 = "00".repeat(32),
                _ => entries[0].source = "unknown.txt".into(),
            }
            assert!(validate(&case.root, &entries, "fixture.msi").is_err());
        }
        let mut altered = PAYLOADS[0].1.to_vec();
        altered[0] ^= 1; // Same length: exercises actual payload digest refusal.
        fs::write(case.root.join("fixture.txt"), altered).unwrap();
        assert_eq!(
            validate(&case.root, &manifest(), "fixture.msi")
                .unwrap_err()
                .to_string(),
            "payload_digest"
        );
        assert!(!case.root.join("fixture.msi").exists());
        case.create("fixture.msi", b"owned sentinel").unwrap();
        assert!(validate(&case.root, &manifest(), "fixture.msi").is_err());
        assert_eq!(
            fs::read(case.root.join("fixture.msi")).unwrap(),
            b"owned sentinel"
        );
        case.cleanup().unwrap();
    }

    #[test]
    fn tuple_missing_duplicate_mutated_and_external_reference_refuse_edits() {
        let mut case = OwnedCase::new().unwrap();
        case.create("fixture.msi", b"").unwrap();
        let path = case.root.join("fixture.msi");
        embala_msi::build(&spec(&case.root), &path).unwrap();
        let before_bytes = fs::read(&path).unwrap();
        let before = snapshot(&mut msi::open(&path).unwrap()).unwrap();
        for (table, expected) in shortcut_tuple() {
            for kind in 0..3 {
                let mut changed = before.clone();
                let rows = changed.get_mut(table).unwrap();
                match kind {
                    0 => rows.retain(|r| r != &expected),
                    1 => rows.push(expected.clone()),
                    _ => {
                        let row = rows.iter_mut().find(|r| **r == expected).unwrap();
                        row[0] = Value::from("changed");
                    }
                }
                assert!(without_shortcut(&changed).is_err());
            }
        }
        let mut external = before.clone();
        external
            .get_mut("FeatureComponents")
            .unwrap()
            .push(strings(&["UnexpectedFeature", "ShortcutComponent"]));
        assert!(without_shortcut(&external).is_err());
        // Execute an actual malformed MSI guard, not just a projected snapshot.
        let mut package = msi::open_rw(&path).unwrap();
        package.delete_rows(Delete::from("Shortcut")).unwrap();
        package.flush().unwrap();
        drop(package);
        let malformed = fs::read(&path).unwrap();
        assert_ne!(before_bytes, malformed);
        assert!(remove_shortcut(&path).is_err());
        assert_eq!(malformed, fs::read(&path).unwrap());
        case.cleanup().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn native_symlink_source_and_ancestor_rejected() {
        use std::os::unix::fs::symlink;
        let mut case = OwnedCase::new().unwrap();
        let link = case.root.join("link");
        symlink(case.root.join("fixture.txt"), &link).unwrap();
        assert!(trusted_path(&link, true).is_err());
        fs::remove_file(&link).unwrap();
        symlink(&case.root, &link).unwrap();
        assert!(trusted_path(&link.join("fixture.txt"), true).is_err());
        fs::remove_file(link).unwrap();
        case.cleanup().unwrap();
    }
}
