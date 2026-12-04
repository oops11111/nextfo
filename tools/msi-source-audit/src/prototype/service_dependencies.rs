//! Synthetic database edit only: no MSI execution or service operations.
use super::*;
use embala_msi::{ServiceSpec, ServiceStart};
use msi::Update;

const DEPENDENCIES: &str = "BFE[~][~]";

fn service_spec(root: &Path) -> MsiSpec {
    let mut value = spec(root);
    value.service = Some(ServiceSpec {
        name: "NextfoSyntheticService".into(),
        display_name: Some("NextfoSyntheticService".into()),
        description: Some("Synthetic table inspection only".into()),
        start: ServiceStart::Auto,
        arguments: Some("synthetic-only".into()),
        executable: Some("fixture.txt".into()),
    });
    value
}

fn expected_service() -> Vec<Value> {
    vec![
        Value::from("AppService"),
        Value::from("NextfoSyntheticService"),
        Value::from("NextfoSyntheticService"),
        Value::Int(16),
        Value::Int(2),
        Value::Int(1),
        Value::Null,
        Value::Null,
        Value::Null,
        Value::Null,
        Value::from("synthetic-only"),
        Value::from("c0"),
        Value::from("Synthetic table inspection only"),
    ]
}

fn expected_edit(before: &Snapshot) -> io::Result<Snapshot> {
    if before.get("ServiceInstall") != Some(&vec![expected_service()]) {
        return Err(invalid("service_full_row_or_cardinality"));
    }
    // Entire fixed relation tables, not a first matching c0/f0 row.
    let mut components = vec![shortcut_tuple().remove("Component").unwrap()];
    let mut files = Vec::new();
    let mut features = vec![strings(&["MainFeature", "ShortcutComponent"])];
    let guids = [
        "{38469480-0394-5159-927A-5DD2C5DBEA99}",
        "{71F33209-6C6E-5A63-B2C2-74E22AA5B58E}",
    ];
    for (i, (name, bytes, _)) in PAYLOADS.iter().enumerate() {
        let c = format!("c{i}");
        let f = format!("f{i}");
        components.push(vec![
            Value::from(c.clone()),
            Value::from(guids[i]),
            Value::from("INSTALLDIR"),
            Value::Int(256),
            Value::Null,
            Value::from(f.clone()),
        ]);
        files.push(vec![
            Value::from(f),
            Value::from(c.clone()),
            Value::from(format!("F{}.TXT|{name}", i + 2)),
            Value::Int(bytes.len() as i32),
            Value::Null,
            Value::Null,
            Value::Int(512),
            Value::Int(i as i32 + 1),
        ]);
        features.push(strings(&["MainFeature", &c]));
    }
    for (table, mut expected) in [
        ("Component", components),
        ("File", files),
        ("FeatureComponents", features),
    ] {
        expected.sort();
        if before.get(table) != Some(&expected) {
            return Err(invalid("fixed_relationship_table"));
        }
    }
    let control = vec![
        Value::from("AppServiceControl"),
        Value::from("NextfoSyntheticService"),
        Value::Int(0xa3),
        Value::Null,
        Value::Int(1),
        Value::from("c0"),
    ];
    if before.get("ServiceControl") != Some(&vec![control]) {
        return Err(invalid("service_control"));
    }
    let mut after = before.clone();
    after.get_mut("ServiceInstall").unwrap()[0][7] = Value::from(DEPENDENCIES);
    Ok(after)
}

fn edit<F: Read + Write + Seek>(package: &mut Package<F>) -> io::Result<Snapshot> {
    let expected = expected_edit(&snapshot(package)?)?;
    package.update_rows(
        Update::table("ServiceInstall")
            .set("Dependencies", Value::from(DEPENDENCIES))
            .with(Expr::col("ServiceInstall").eq(Expr::string("AppService"))),
    )?;
    package.flush()?;
    Ok(expected)
}

type Preserved = (Vec<String>, String, BTreeMap<String, Vec<u8>>);

fn invariants<F: Read + Seek>(p: &mut Package<F>) -> io::Result<Preserved> {
    let schema = p
        .tables()
        .map(|t| {
            format!(
                "{}:{:?}",
                t.name(),
                t.columns()
                    .iter()
                    .map(|c| (
                        c.name(),
                        c.coltype(),
                        c.is_localizable(),
                        c.is_nullable(),
                        c.is_primary_key(),
                        c.value_range(),
                        c.category(),
                        c.enum_values()
                    ))
                    .collect::<Vec<_>>()
            )
        })
        .collect();
    let s = p.summary_info();
    // All public SummaryInfo fields, rather than a partial property subset.
    let summary = format!(
        "{:?}",
        (
            s.arch(),
            s.author(),
            s.codepage(),
            s.comments(),
            s.creating_application(),
            s.creation_time(),
            s.last_printed(),
            s.last_saved_time(),
            s.languages(),
            s.keywords(),
            (
                s.subject(),
                s.title(),
                s.uuid(),
                s.word_count(),
                s.page_count(),
                s.doc_security(),
                s.character_count(),
                s.last_saved_by(),
                p.database_codepage()
            )
        )
    );
    let names: Vec<_> = p.streams().collect();
    let mut streams = BTreeMap::new();
    for name in names {
        let mut bytes = Vec::new();
        p.read_stream(&name)?
            .take(MAX_MSI + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_MSI {
            return Err(invalid("stream_cap"));
        }
        streams.insert(name, bytes);
    }
    Ok((schema, summary, streams))
}

fn payloads<F: Read + Seek>(p: &mut Package<F>, data: &Snapshot) -> io::Result<()> {
    let name = data["Media"][0][3]
        .as_str()
        .and_then(|s| s.strip_prefix('#'))
        .ok_or_else(|| invalid("media"))?;
    let mut bytes = Vec::new();
    p.read_stream(name)?
        .take(MAX_MSI + 1)
        .read_to_end(&mut bytes)?;
    let mut cabinet = cab::Cabinet::new(Cursor::new(bytes))?;
    let names: Vec<_> = cabinet
        .folder_entries()
        .flat_map(|f| f.file_entries().map(|e| e.name().to_owned()))
        .collect();
    if names.len() != 2
        || names.iter().collect::<BTreeSet<_>>()
            != BTreeSet::from([&"f0".to_owned(), &"f1".to_owned()])
    {
        return Err(invalid("cab_members"));
    }
    for (i, (_, expected, digest)) in PAYLOADS.iter().enumerate() {
        let mut actual = Vec::new();
        cabinet
            .read_file(&format!("f{i}"))?
            .take(1025)
            .read_to_end(&mut actual)?;
        if actual != *expected || hex(&Sha256::digest(&actual)) != *digest {
            return Err(invalid("cab_payload"));
        }
    }
    Ok(())
}

#[test]
fn service_dependency_update_preserves_all_logical_tables_schema_summary_and_cab() {
    let mut case = OwnedCase::new().unwrap();
    validate(&case.root, &manifest(), "fixture.msi").unwrap();
    case.create("fixture.msi", b"").unwrap();
    let original = case.root.join("fixture.msi");
    embala_msi::build(&service_spec(&case.root), &original).unwrap();
    let original_bytes = fs::read(&original).unwrap();
    case.create("edited.msi", &original_bytes).unwrap();
    let edited = case.root.join("edited.msi");
    let mut source = msi::open(&original).unwrap();
    let before = snapshot(&mut source).unwrap();
    let preserved = invariants(&mut source).unwrap();
    payloads(&mut source, &before).unwrap();
    drop(source);
    let mut writable = msi::open_rw(&edited).unwrap();
    let expected = edit(&mut writable).unwrap();
    drop(writable);
    let mut reopened = msi::open(&edited).unwrap();
    assert_eq!(snapshot(&mut reopened).unwrap(), expected);
    assert_eq!(invariants(&mut reopened).unwrap(), preserved);
    payloads(&mut reopened, &expected).unwrap();
    drop(reopened);
    assert_eq!(fs::read(&original).unwrap(), original_bytes);
    // Never claim msiexec/string-id ordering/SCM behavior from logical equality.
    case.cleanup().unwrap();
}

#[test]
fn service_preflight_refuses_missing_duplicate_extra_and_every_mutated_column() {
    let mut case = OwnedCase::new().unwrap();
    case.create("fixture.msi", b"").unwrap();
    let path = case.root.join("fixture.msi");
    embala_msi::build(&service_spec(&case.root), &path).unwrap();
    let bytes = fs::read(&path).unwrap();
    let before = snapshot(&mut msi::open(&path).unwrap()).unwrap();
    assert!(expected_edit(&before).is_ok());
    for i in 0..expected_service().len() + 3 {
        let mut bad = before.clone();
        let rows = bad.get_mut("ServiceInstall").unwrap();
        match i {
            0 => rows.clear(),
            1 => rows.push(expected_service()), // Pure projection, not an invalid database.
            2 => {
                let mut extra = expected_service();
                extra[0] = Value::from("Other");
                rows.push(extra);
            }
            _ => rows[0][i - 3] = Value::from("mutated"),
        }
        assert!(expected_edit(&bad).is_err());
    }
    for table in ["Component", "File", "ServiceControl"] {
        let mut bad = before.clone();
        bad.remove(table);
        assert!(expected_edit(&bad).is_err());
    }
    // Actual valid database with no service row must refuse before any edit.
    let mut writable = msi::open_rw(&path).unwrap();
    writable
        .delete_rows(Delete::from("ServiceInstall"))
        .unwrap();
    writable.flush().unwrap();
    drop(writable);
    let missing = fs::read(&path).unwrap();
    assert_ne!(missing, bytes);
    let mut writable = msi::open_rw(&path).unwrap();
    assert!(edit(&mut writable).is_err());
    drop(writable);
    assert_eq!(fs::read(&path).unwrap(), missing);
    case.cleanup().unwrap();
}

// Fault injection is in-memory only and never invokes an installer/native API.
struct FailingStorage {
    bytes: Cursor<Vec<u8>>,
    fail: std::rc::Rc<std::cell::Cell<u8>>,
}
impl Read for FailingStorage {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.bytes.read(bytes)
    }
}
impl Seek for FailingStorage {
    fn seek(&mut self, position: io::SeekFrom) -> io::Result<u64> {
        self.bytes.seek(position)
    }
}
impl Write for FailingStorage {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.fail.get() == 1 {
            return Err(io::Error::other("synthetic_write_failure"));
        }
        self.bytes.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.fail.get() == 2 {
            return Err(io::Error::other("synthetic_flush_failure"));
        }
        Ok(())
    }
}

#[test]
fn update_and_flush_failures_are_errors_and_corrupt_reopen_refuses() {
    let mut case = OwnedCase::new().unwrap();
    case.create("fixture.msi", b"").unwrap();
    let path = case.root.join("fixture.msi");
    embala_msi::build(&service_spec(&case.root), &path).unwrap();
    let bytes = fs::read(&path).unwrap();
    for mode in [1, 2] {
        let fail = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut package = Package::open(FailingStorage {
            bytes: Cursor::new(bytes.clone()),
            fail: fail.clone(),
        })
        .unwrap();
        fail.set(mode);
        assert!(edit(&mut package).is_err());
        // Do not rely on Drop success; it intentionally discards finisher errors.
        fail.set(0);
    }
    assert!(Package::open(Cursor::new(b"malformed synthetic database".to_vec())).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    case.cleanup().unwrap();
}

#[test]
fn all_relationship_rows_must_be_unique_complete_and_exact() {
    let mut case = OwnedCase::new().unwrap();
    case.create("fixture.msi", b"").unwrap();
    let path = case.root.join("fixture.msi");
    embala_msi::build(&service_spec(&case.root), &path).unwrap();
    let original = fs::read(&path).unwrap();
    let before = snapshot(&mut msi::open(&path).unwrap()).unwrap();
    assert_eq!(before["Component"].len(), 3);
    assert_eq!(before["File"].len(), 2);
    assert_eq!(before["FeatureComponents"].len(), 3);
    assert!(expected_edit(&before).is_ok());
    for table in ["Component", "File", "FeatureComponents", "ServiceControl"] {
        for (index, row) in before[table].iter().enumerate() {
            for mode in 0..3 {
                let mut bad = before.clone();
                let rows = bad.get_mut(table).unwrap();
                match mode {
                    0 => {
                        rows.remove(index);
                    }
                    1 => rows.push(row.clone()),
                    _ => {
                        let mut unrelated = row.clone();
                        unrelated[0] = Value::from("Unrelated");
                        rows.push(unrelated);
                    }
                }
                rows.sort();
                assert!(expected_edit(&bad).is_err());
            }
            for col in 0..row.len() {
                let mut bad = before.clone();
                let rows = bad.get_mut(table).unwrap();
                rows[index][col] = Value::from("mutated");
                rows.sort();
                assert!(expected_edit(&bad).is_err());
            }
        }
    }
    assert_eq!(fs::read(&path).unwrap(), original);
    case.cleanup().unwrap();
}

// Fixed MSI stream names from the pinned table-name encoding, not a parser.
const RAW_SERVICE: &str = "\u{4840}\u{421c}\u{4675}\u{41ac}\u{3ca8}\u{45b1}\u{4137}\u{43ef}";
const RAW_POOL: &str = "\u{4840}\u{3f3f}\u{4577}\u{446c}\u{3e6a}\u{44b2}\u{482f}";
const RAW_DATA: &str = "\u{4840}\u{3f3f}\u{4577}\u{446c}\u{3b6a}\u{45e4}\u{4824}";
const RAW_SUMMARY: &str = "\u{5}SummaryInformation";

#[derive(Clone, Debug, PartialEq, Eq)]
struct RawEntry {
    stream: bool,
    storage: bool,
    root: bool,
    clsid: String,
    state_bits: u32,
    created: std::time::SystemTime,
    modified: std::time::SystemTime,
    bytes: Option<Vec<u8>>,
}
type RawSnapshot = BTreeMap<PathBuf, RawEntry>;

fn raw_snapshot(path: &Path) -> io::Result<RawSnapshot> {
    trusted_path(path, true)?;
    if fs::metadata(path)?.len() > MAX_MSI {
        return Err(invalid("raw_file_cap"));
    }
    let mut comp = cfb::open(path)?;
    let entries: Vec<_> = comp.walk().collect();
    if entries.len() > 128 {
        return Err(invalid("raw_entry_cap"));
    }
    let mut out = BTreeMap::new();
    let mut total = 0usize;
    for entry in entries {
        let bytes = if entry.is_stream() {
            if entry.len() > MAX_MSI {
                return Err(invalid("raw_stream_cap"));
            }
            let mut data = Vec::new();
            comp.open_stream(entry.path())?
                .take(MAX_MSI + 1)
                .read_to_end(&mut data)?;
            if data.len() as u64 != entry.len() {
                return Err(invalid("raw_length"));
            }
            total = total
                .checked_add(data.len())
                .ok_or_else(|| invalid("raw_total_cap"))?;
            if total as u64 > MAX_MSI {
                return Err(invalid("raw_total_cap"));
            }
            Some(data)
        } else {
            None
        };
        let value = RawEntry {
            stream: entry.is_stream(),
            storage: entry.is_storage(),
            root: entry.is_root(),
            clsid: entry.clsid().to_string(),
            state_bits: entry.state_bits(),
            created: entry.created(),
            modified: entry.modified(),
            bytes,
        };
        if out.insert(entry.path().to_owned(), value).is_some() {
            return Err(invalid("raw_duplicate_path"));
        }
    }
    Ok(out)
}

fn compare_raw(before: &RawSnapshot, after: &RawSnapshot) -> io::Result<()> {
    if before.keys().ne(after.keys()) {
        return Err(invalid("raw_entry_set"));
    }
    for name in [RAW_SERVICE, RAW_POOL, RAW_DATA, RAW_SUMMARY] {
        if !before
            .get(&PathBuf::from("/").join(name))
            .is_some_and(|e| e.stream && e.bytes.is_some())
        {
            return Err(invalid("raw_required_stream"));
        }
    }
    for (path, entry) in before {
        let other = &after[path];
        let allowed = [RAW_SERVICE, RAW_POOL, RAW_DATA]
            .iter()
            .any(|name| path == &PathBuf::from("/").join(name));
        if allowed {
            let mut expected = entry.clone();
            expected.bytes = other.bytes.clone();
            if &expected != other || !other.stream || other.bytes.is_none() {
                return Err(invalid("raw_metadata_change"));
            }
        } else if entry != other {
            return Err(invalid("raw_unrelated_change"));
        }
    }
    Ok(())
}

#[test]
fn raw_cfb_summary_unrelated_streams_and_entry_metadata_preserved() {
    let mut case = OwnedCase::new().unwrap();
    case.create("fixture.msi", b"").unwrap();
    let original = case.root.join("fixture.msi");
    embala_msi::build(&service_spec(&case.root), &original).unwrap();
    case.create("edited.msi", &fs::read(&original).unwrap())
        .unwrap();
    let edited = case.root.join("edited.msi");
    let before = raw_snapshot(&original).unwrap();
    let mut p = msi::open_rw(&edited).unwrap();
    let expected = edit(&mut p).unwrap();
    drop(p);
    let after = raw_snapshot(&edited).unwrap();
    compare_raw(&before, &after).unwrap();
    assert_ne!(
        before[&PathBuf::from("/").join(RAW_SERVICE)].bytes,
        after[&PathBuf::from("/").join(RAW_SERVICE)].bytes
    );
    let mut reopened = msi::open(&edited).unwrap();
    assert_eq!(snapshot(&mut reopened).unwrap(), expected);
    payloads(&mut reopened, &expected).unwrap();
    drop(reopened);
    assert_eq!(raw_snapshot(&original).unwrap(), before);
    case.cleanup().unwrap();
}

#[test]
fn raw_comparison_rejects_missing_extra_unknown_mutation_and_metadata() {
    let mut case = OwnedCase::new().unwrap();
    case.create("fixture.msi", b"").unwrap();
    let path = case.root.join("fixture.msi");
    embala_msi::build(&service_spec(&case.root), &path).unwrap();
    let before = raw_snapshot(&path).unwrap();
    assert!(compare_raw(&before, &before).is_ok());
    for path in before.keys() {
        let mut bad = before.clone();
        bad.remove(path);
        assert!(compare_raw(&before, &bad).is_err());
        let mut bad = before.clone();
        bad.get_mut(path).unwrap().state_bits ^= 1;
        assert!(compare_raw(&before, &bad).is_err());
        let mut bad = before.clone();
        bad.get_mut(path).unwrap().modified += std::time::Duration::from_secs(1);
        assert!(compare_raw(&before, &bad).is_err());
        let allowed = [RAW_SERVICE, RAW_POOL, RAW_DATA]
            .iter()
            .any(|n| path == &PathBuf::from("/").join(n));
        if !allowed {
            let mut bad = before.clone();
            if let Some(bytes) = bad.get_mut(path).unwrap().bytes.as_mut() {
                bytes.push(0);
                assert!(compare_raw(&before, &bad).is_err());
            }
        }
    }
    let mut absent = before.clone();
    absent.remove(&PathBuf::from("/").join(RAW_SUMMARY));
    assert!(compare_raw(&absent, &absent).is_err());
    let mut extra = before.clone();
    extra.insert(
        PathBuf::from("/unrelated"),
        before.values().next().unwrap().clone(),
    );
    assert!(compare_raw(&before, &extra).is_err());
    case.cleanup().unwrap();
}
