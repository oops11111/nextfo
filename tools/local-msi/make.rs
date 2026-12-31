use std::{
    collections::BTreeMap,
    ffi::{c_char, CString},
    fs,
    ptr::null,
};
type P = *const c_char;
#[link(name = "msi")]
extern "system" {
    fn MsiOpenDatabaseA(p: P, mode: P, h: *mut u32) -> u32;
    fn MsiDatabaseImportA(h: u32, d: P, f: P) -> u32;
    fn MsiDatabaseCommit(h: u32) -> u32;
    fn MsiGetSummaryInformationA(h: u32, p: P, n: u32, s: *mut u32) -> u32;
    fn MsiSummaryInfoSetPropertyA(h: u32, k: u32, t: u32, n: i32, time: P, s: P) -> u32;
    fn MsiSummaryInfoPersist(h: u32) -> u32;
    fn MsiDatabaseOpenViewW(h: u32, q: *const u16, v: *mut u32) -> u32;
    fn MsiDatabaseOpenViewA(h: u32, q: P, v: *mut u32) -> u32;
    fn MsiCreateRecord(n: u32) -> u32;
    fn MsiRecordSetStreamA(h: u32, i: u32, p: P) -> u32;
    fn MsiViewExecute(v: u32, r: u32) -> u32;
    fn MsiViewFetch(v: u32, r: *mut u32) -> u32;
    fn MsiRecordReadStream(r: u32, i: u32, b: *mut u8, n: *mut u32) -> u32;
    fn MsiCloseHandle(h: u32) -> u32;
}
fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}
#[track_caller]
fn ok(r: u32) {
    assert_eq!(r, 0)
}
fn table(db: u32, name: &str, keys: &str, fields: &str, types: &str, rows: &str) {
    let f = format!("{name}.idt");
    let mut txt = format!("{fields}\n{types}\n{name} {keys}\n").replace(' ', "\t")
        + rows.trim_end_matches('\n')
        + "\n";
    if rows.is_empty() {
        txt.pop();
    }
    for line in txt.lines().skip(3) {
        assert_eq!(
            line.split('\t').count(),
            fields.split(' ').count(),
            "{name} {line}"
        );
    }
    fs::write(&f, txt.replace('\n', "\r\n")).unwrap();
    let e = unsafe {
        MsiDatabaseImportA(
            db,
            c(std::env::current_dir().unwrap().to_str().unwrap()).as_ptr(),
            c(&f).as_ptr(),
        )
    };
    assert_eq!(e, 0, "import {name}");
}
// These local test builds are separate products, with no in-place upgrade.
// Allocate fresh Windows Installer identities for each changed package.
#[link(name = "ole32")]
extern "system" {
    fn CoCreateGuid(guid: *mut [u32; 4]) -> i32;
    fn StringFromGUID2(guid: *const [u32; 4], text: *mut u16, capacity: i32) -> i32;
}

fn new_code() -> String {
    let mut guid = [0; 4];
    let mut text = [0; 39];
    // SAFETY: GUID is 16 bytes, DWORD aligned. Output includes a terminator.
    unsafe {
        assert_eq!(CoCreateGuid(&mut guid), 0);
        assert_eq!(StringFromGUID2(&guid, text.as_mut_ptr(), 39), 39);
    }
    String::from_utf16(&text[..38]).unwrap()
}

/// Stable component identity for one installed file (I-25). MSI component
/// rules require a ComponentId to always mean the same keypath and
/// contents across products; deriving it from the list index reassigned
/// GUIDs to different files whenever list.txt order changed. Hash the
/// install-relative path instead, so the same file keeps the same GUID in
/// every build and a moved/renamed file gets a new one. Two FNV-1a lanes
/// with distinct seeds fill the 128 bits; this is an identity, not a
/// security boundary. GUIDs differ from the old index-derived ones for
/// every file: safe here because there is no in-place upgrade — the old
/// product must be fully uninstalled (removing its components) before a
/// new package installs.
fn component_guid(path: &str) -> String {
    let mut lanes = [0xcbf2_9ce4_8422_2325u64, 0x8422_2325_cbf2_9ce4u64];
    for (i, lane) in lanes.iter_mut().enumerate() {
        for byte in b"nextfo-component\0".iter().chain(path.as_bytes()) {
            *lane ^= u64::from(*byte) + i as u64;
            *lane = lane.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&lanes[0].to_le_bytes());
    b[8..].copy_from_slice(&lanes[1].to_le_bytes());
    b[6] = (b[6] & 0x0f) | 0x50; // version 5 shape
    b[8] = (b[8] & 0x3f) | 0x80; // RFC 4122 variant
    format!(
        "{{{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12],
        b[13], b[14], b[15]
    )
}

fn main() {
    unsafe {
        let name = c(&std::env::args().nth(1).unwrap());
        let mut db = 0;
        ok(MsiOpenDatabaseA(name.as_ptr(), 3usize as P, &mut db));
        fs::write("cp.idt", b"\r\n\r\n936\t_ForceCodepage\r\n").unwrap();
        ok(MsiDatabaseImportA(
            db,
            c(std::env::current_dir().unwrap().to_str().unwrap()).as_ptr(),
            c("cp.idt").as_ptr(),
        ));
        macro_rules! t {
            ($n:expr,$key:expr,$f:expr,$ty:expr,$r:expr) => {
                table(db, $n, $key, $f, $ty, $r)
            };
        }
        let list = fs::read_to_string("list.txt").unwrap();
        let mut files = String::new();
        let mut comps = String::new();
        let mut fc = String::new();
        let mut dir = String::from(concat!(
            "TARGETDIR\t\tSourceDir\n",
            "ProgramFiles64Folder\tTARGETDIR\t.\n",
            "APPDIR\tProgramFiles64Folder\tNextfo\n",
            "ProgramMenuFolder\tTARGETDIR\t.\n",
        ));
        let mut ds = BTreeMap::new();
        ds.insert(String::new(), "APPDIR".to_string());
        let mut guids = std::collections::BTreeSet::new();
        let mut hdr = vec![];
        let mut data = vec![];
        let mut ui = 0;
        let mut cli = 0;
        let count = list.lines().count();
        assert!((708..=32767).contains(&count));
        assert_eq!(
            list.lines()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            count
        );
        for required in [
            "clash-rs.exe",
            "nextfo-cli.exe",
            "nextfo-ui.exe",
            "licenses/recipient-materials/wintun/LICENSE.txt",
            "licenses/fix14-sidecar/NOTICE.md",
        ] {
            assert!(list.lines().any(|p| p == required), "missing {required}");
        }
        assert!(!list
            .lines()
            .any(|p| p.to_ascii_lowercase().ends_with("wintun.dll")));
        for (num, path) in list.lines().enumerate() {
            let i = num + 1;
            let mut d = "APPDIR".to_string();
            let mut key = String::new();
            let mut parts = path.split('/').peekable();
            while let Some(p) = parts.next() {
                if parts.peek().is_none() {
                    let b = fs::read(format!("input/{path}")).unwrap();
                    let leaf = if p.len() <= 8 && !p.contains('.') {
                        p.to_string()
                    } else {
                        format!("N{i:07}.BIN|{p}")
                    };
                    files += &format!("F{i}\tC{i}\t{leaf}\t{}\t\t\t512\t{i}\n", b.len());
                    let guid = component_guid(path);
                    assert!(
                        guids.insert(guid.clone()),
                        "component GUID collision {path}"
                    );
                    comps += &format!("C{i}\t{guid}\t{d}\t256\t\tF{i}\n");
                    fc += &format!("Main\tC{i}\n");
                    if path == "nextfo-cli.exe" {
                        cli = i;
                    }
                    if path == "nextfo-ui.exe" {
                        ui = i
                    }
                    hdr.extend((b.len() as u32).to_le_bytes());
                    hdr.extend((data.len() as u32).to_le_bytes());
                    hdr.extend([0, 0, 0x8e, 0x5d, 0, 0, 32, 0]);
                    hdr.extend(format!("F{i}\0").bytes());
                    data.extend(b);
                } else {
                    key += p;
                    key.push('/');
                    let n = ds.len();
                    d = ds
                        .entry(key.clone())
                        .or_insert_with(|| {
                            dir += &format!("D{n}\t{d}\tD{n:07}|{p}\n");
                            format!("D{n}")
                        })
                        .clone();
                }
            }
        }
        assert_ne!(ui, 0);
        let blocks = data.len().div_ceil(32768);
        let off = 44 + hdr.len();
        let size = off + data.len() + blocks * 8;
        let mut cab = b"MSCF".to_vec();
        for v in [0, size, 0, 44, 0] {
            cab.extend((v as u32).to_le_bytes())
        }
        cab.extend([3, 1]);
        for v in [1, count, 0, 1, 0] {
            cab.extend((v as u16).to_le_bytes())
        }
        cab.extend((off as u32).to_le_bytes());
        cab.extend((blocks as u16).to_le_bytes());
        cab.extend([0, 0]);
        cab.extend(hdr);
        for chunk in data.chunks(32768) {
            cab.extend([0; 4]);
            for _ in 0..2 {
                cab.extend((chunk.len() as u16).to_le_bytes())
            }
            cab.extend(chunk)
        }
        assert_eq!(cab.len(), size);
        fs::write("data.cab", &cab).unwrap();
        // Preserve the existing x64 product family for MSI minor updates.
        let product = "{69980A67-993F-4BEC-A1F3-4D2E9F2AB7D3}";
        let package = new_code();
        t!("Property","Property","Property Value","s72 l0",&format!("ProductName\tNextfo\nARPPRODUCTICON\tNextfo.ico\nProductVersion\t0.1.24\nProductLanguage\t1033\nProductCode\t{product}\nManufacturer\tNextfo\nALLUSERS\t1\nLIMITUI\t1\nMsiLogging\tiwearmo\nMSIRESTARTMANAGERCONTROL\tDisableShutdown\nARPNOMODIFY\t1\nARPNOREPAIR\t1\nINSTALLLEVEL\t1"));
        t!(
            "Directory",
            "Directory",
            "Directory Directory_Parent DefaultDir",
            "s72 S72 l255",
            &dir
        );
        t!(
            "Feature",
            "Feature",
            "Feature Feature_Parent Title Description Display Level Directory_ Attributes",
            "s38 S38 L64 L255 I2 i2 S72 i2",
            "Main\t\tNextfo\tLocal build\t1\t1\tAPPDIR\t0"
        );
        t!(
            "Component",
            "Component",
            "Component ComponentId Directory_ Attributes Condition KeyPath",
            "s72 S38 s72 i2 S255 S72",
            &comps
        );
        t!(
            "FeatureComponents",
            "Feature_ Component_",
            "Feature_ Component_",
            "s38 s72",
            &fc
        );
        t!(
            "File",
            "File",
            "File Component_ FileName FileSize Version Language Attributes Sequence",
            "s72 s72 l255 i4 S72 S20 I2 i2",
            &files
        );
        t!(
            "Media",
            "DiskId",
            "DiskId LastSequence DiskPrompt Cabinet VolumeLabel Source",
            "i2 i2 L64 S255 S32 S72",
            &format!("1\t{count}\t\t#data.cab\t\t")
        );
        // The single machine-wide shortcut belongs to the installed UI
        // component. R1 decision: no autostart, so no Startup-folder link;
        // RemoveShortcuts handles removal with no separate login hook.
        let shortcuts = [("StartNextfo", "ProgramMenuFolder", "")]
        .map(|(id, folder, args)| {
            format!("{id}\t{folder}\tNEXTFO|Nextfo\tC{ui}\t[#F{ui}]\t{args}\tNextfo\t\tNextfo.ico\t0\t1\tAPPDIR")
        })
        .join("\n");
        t!(
            "Shortcut",
            "Shortcut",
            "Shortcut Directory_ Name Component_ Target Arguments Description Hotkey Icon_ IconIndex ShowCmd WkDir",
            "s72 s72 l128 s72 s72 S255 L255 I2 S72 I2 I2 S72",
            &shortcuts
        );
        t!(
            "Signature",
            "Signature",
            "Signature FileName MinVersion MaxVersion MinSize MaxSize MinDate MaxDate Languages",
            "s72 s255 S20 S20 I4 I4 I4 I4 S255",
            ""
        );
        t!(
            "RegLocator",
            "Signature_",
            "Signature_ Root Key Name Type",
            "s72 i2 s255 S255 I2",
            "GuardReg\t2\tSYSTEM\\CurrentControlSet\\Services\\NextfoGuard\tImagePath\t18"
        );
        t!(
            "AppSearch",
            "Property Signature_",
            "Property Signature_",
            "s72 s72",
            "HASGUARD\tGuardReg"
        );
        t!("LaunchCondition","Condition","Condition Description","s255 l255","VersionNT64 >= 603\tA modern x64 Windows system is required.\nInstalled OR NOT HASGUARD\tNextfoGuard is registered under another product. Check the installed Nextfo product code before updating.");
        t!("Icon", "Name", "Name Data", "s72 v0", "");
        for sql in [
            "UPDATE `Property` SET `Value`='跨步 Nextfo' WHERE `Property`='ProductName'",
            "UPDATE `Shortcut` SET `Name`='NEXTFO|跨步 Nextfo', `Description`='跨步 Nextfo' WHERE `Shortcut`='StartNextfo'",
            "INSERT INTO `Icon` (`Name`, `Data`) VALUES ('Nextfo.ico', ?)",
        ] {
            let mut view=0;
            let w:Vec<u16>=sql.encode_utf16().chain([0]).collect();
            ok(MsiDatabaseOpenViewW(db,w.as_ptr(),&mut view));
            let record=if sql.starts_with("INSERT"){
                let r=MsiCreateRecord(1);
                ok(MsiRecordSetStreamA(r,1,c("Nextfo.ico").as_ptr()));
                r
            }else{0};
            ok(MsiViewExecute(view,record));
            MsiCloseHandle(view);
            if record!=0 {MsiCloseHandle(record);}
        }
        assert_ne!(cli, 0);
        // Declare uninstall-stop (32) on the CLI component for files-in-use
        // detection. Keep standard StopServices/StartServices upgrade-only.
        // On removal NextfoRemoveGuard exclusively owns verified network
        // restoration, unlock, stop and deletion before RemoveFiles.
        t!(
            "ServiceControl",
            "ServiceControl",
            "ServiceControl Name Event Arguments Wait Component_",
            "s72 l255 i2 L255 I2 s72",
            &format!("NextfoUpgradeService\tNextfoGuard\t35\t\t1\tC{cli}")
        );
        // Only the cached Binary stream can supply code to the deferred action.
        t!("Binary", "Name", "Name Data", "s72 v0", "");
        t!("CustomAction","Action","Action Type Source Target","s72 i2 S72 S255",
            "NextfoSetTarget\t51\tNextfoCheckInstall\t[APPDIR]|[ProductCode]\nNextfoCheckInstall\t3073\tGuardAction\tNextfoCheckInstall\nNextfoRemovalId\t1\tGuardAction\tNextfoRemovalId\nNextfoRemoveGuard\t3073\tGuardAction\tNextfoRemoveGuard\nNextfoRollbackGuard\t3329\tGuardAction\tNextfoRollbackGuard\nNextfoCommitCleanup\t3585\tGuardAction\tNextfoCommitCleanup\nNextfoRequireRollback\t19\t\tFull removal requires Windows Installer rollback. No changes made.\nNextfoRejectMaintenance\t19\t\tClose Nextfo, ensure the installed guard is running and idle, then use msiexec /i with REINSTALL=ALL REINSTALLMODE=vamus and rollback enabled.\nNextfoUpgradeTarget\t51\tNextfoCheckUpgrade\t[APPDIR]|[ProductCode]\nNextfoCheckUpgrade\t3073\tGuardAction\tNextfoCheckUpgrade\nNextfoStopped\t3073\tGuardAction\tNextfoStopped\nNextfoHealthy\t3073\tGuardAction\tNextfoHealthy");
        let mut action_view = 0;
        ok(MsiDatabaseOpenViewA(
            db,
            c("INSERT INTO `Binary` (`Name`, `Data`) VALUES ('GuardAction', ?)").as_ptr(),
            &mut action_view,
        ));
        let action_record = MsiCreateRecord(1);
        ok(MsiRecordSetStreamA(
            action_record,
            1,
            c("msi_remove.dll").as_ptr(),
        ));
        ok(MsiViewExecute(action_view, action_record));
        MsiCloseHandle(action_view);
        MsiCloseHandle(action_record);
        let mut seq = String::new();
        seq += "NextfoSetTarget\tNOT Installed\t710\nNextfoCheckInstall\tNOT Installed\t720\n";
        // InstallValidate 600, InstallInitialize 700, RemoveFiles 1100.
        let update = r#"Installed AND HASGUARD AND NOT REMOVE AND NOT UPGRADINGPRODUCTCODE AND (REINSTALL~="ALL" OR REINSTALL~="Main") AND REINSTALLMODE~="vamus" AND NOT RollbackDisabled AND NOT DISABLEROLLBACK"#;
        let eligible = update.strip_prefix("Installed AND ").unwrap();
        seq += &format!("NextfoRejectMaintenance\tInstalled AND NOT ((REMOVE~=\"ALL\" AND NOT UPGRADINGPRODUCTCODE) OR ({eligible}))\t650\n");
        for (name, index) in [
            ("NextfoUpgradeTarget", 810),
            ("NextfoCheckUpgrade", 820),
            ("StopServices", 850),
            ("NextfoStopped", 860),
            ("StartServices", 1250),
            ("NextfoHealthy", 1260),
        ] {
            seq += &format!("{name}\t{update}\t{index}\n");
        }
        seq +=
            "NextfoRemovalId\tInstalled AND REMOVE~=\"ALL\" AND NOT UPGRADINGPRODUCTCODE\t740\nNextfoRollbackGuard\tInstalled AND REMOVE~=\"ALL\" AND NOT UPGRADINGPRODUCTCODE\t749\n";
        seq +=
            "NextfoRemoveGuard\tInstalled AND REMOVE~=\"ALL\" AND NOT UPGRADINGPRODUCTCODE\t750\n";
        seq+="NextfoRequireRollback\tInstalled AND REMOVE~=\"ALL\" AND NOT UPGRADINGPRODUCTCODE AND (RollbackDisabled OR DISABLEROLLBACK)\t725\n";
        seq+="NextfoCommitCleanup\tInstalled AND REMOVE~=\"ALL\" AND NOT UPGRADINGPRODUCTCODE\t775\n";
        for (i,a) in "AppSearch LaunchConditions CostInitialize FileCost CostFinalize InstallValidate InstallInitialize ProcessComponents UnpublishFeatures RemoveShortcuts RemoveFiles InstallFiles CreateShortcuts RegisterUser RegisterProduct PublishFeatures PublishProduct InstallFinalize".split(' ').enumerate(){seq+=&format!("{a}\t\t{}\n",100*(i+1))}
        t!(
            "InstallExecuteSequence",
            "Action",
            "Action Condition Sequence",
            "s72 S255 I2",
            &seq
        );
        let mut v = 0;
        ok(MsiDatabaseOpenViewA(
            db,
            c("INSERT INTO `_Streams` (`Name`, `Data`) VALUES ('data.cab', ?)").as_ptr(),
            &mut v,
        ));
        let rec = MsiCreateRecord(1);
        ok(MsiRecordSetStreamA(rec, 1, c("data.cab").as_ptr()));
        ok(MsiViewExecute(v, rec));
        MsiCloseHandle(v);
        MsiCloseHandle(rec);
        let mut s = 0;
        ok(MsiGetSummaryInformationA(db, null(), 10, &mut s));
        for (k, x) in [
            (2, "Installation Database"),
            (3, "Nextfo 0.1.24"),
            (4, "Nextfo"),
            (7, "x64;1033"),
            (9, package.as_str()),
        ] {
            ok(MsiSummaryInfoSetPropertyA(
                s,
                k,
                30,
                0,
                null(),
                c(x).as_ptr(),
            ))
        }
        for (k, x) in [(14, 500), (15, 2), (19, 2)] {
            ok(MsiSummaryInfoSetPropertyA(s, k, 3, x, null(), null()))
        }
        ok(MsiSummaryInfoPersist(s));
        MsiCloseHandle(s);
        ok(MsiDatabaseCommit(db));
        MsiCloseHandle(db);
        ok(MsiOpenDatabaseA(name.as_ptr(), null(), &mut db));
        ok(MsiDatabaseOpenViewA(
            db,
            c("SELECT `Data` FROM `_Streams` WHERE `Name`='data.cab'").as_ptr(),
            &mut v,
        ));
        ok(MsiViewExecute(v, 0));
        let mut r = 0;
        ok(MsiViewFetch(v, &mut r));
        let mut action_view = 0;
        ok(MsiDatabaseOpenViewA(
            db,
            c("SELECT `Data` FROM `Binary` WHERE `Name`='GuardAction'").as_ptr(),
            &mut action_view,
        ));
        ok(MsiViewExecute(action_view, 0));
        let mut rec = 0;
        ok(MsiViewFetch(action_view, &mut rec));
        let expected = fs::read("msi_remove.dll").unwrap();
        let mut bytes = vec![0; expected.len() + 1];
        let mut len = bytes.len() as u32;
        ok(MsiRecordReadStream(rec, 1, bytes.as_mut_ptr(), &mut len));
        bytes.truncate(len as usize);
        assert!(bytes == expected);
        println!("MSI GuardAction readback OK, {len} bytes");
        MsiCloseHandle(rec);
        MsiCloseHandle(action_view);
        let mut buf = vec![0; size + 1];
        let mut n = buf.len() as u32;
        ok(MsiRecordReadStream(r, 1, buf.as_mut_ptr(), &mut n));
        buf.truncate(n as usize);
        assert!(buf == cab);
        fs::write("readback.cab", buf).unwrap();
        println!("MSI readback OK, {count} files, {size} CAB bytes");
    }
}
