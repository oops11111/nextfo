//! Offline Windows Installer readback. No install actions or service calls.

#[link(name = "msi")]
extern "system" {
    fn MsiOpenPackageExW(p: *const u16, flags: u32, h: *mut u32) -> u32;
    fn MsiGetActiveDatabase(h: u32) -> u32;
    fn MsiDatabaseOpenViewW(db: u32, q: *const u16, v: *mut u32) -> u32;
    fn MsiViewExecute(v: u32, r: u32) -> u32;
    fn MsiViewFetch(v: u32, r: *mut u32) -> u32;
    fn MsiRecordGetStringW(r: u32, i: u32, b: *mut u16, n: *mut u32) -> u32;
    fn MsiSetPropertyW(h: u32, k: *const u16, v: *const u16) -> u32;
    fn MsiEvaluateConditionW(h: u32, c: *const u16) -> i32;
    fn MsiCloseHandle(h: u32) -> u32;
}
fn w(x: &str) -> Vec<u16> {
    x.encode_utf16().chain([0]).collect()
}
#[track_caller]
fn ok(x: u32) {
    assert_eq!(x, 0)
}
unsafe fn cell(db: u32, table: &str, col: &str, key: &str, value: &str) -> String {
    let q = format!("SELECT `{col}` FROM `{table}` WHERE `{key}`='{value}'");
    let mut v = 0;
    ok(MsiDatabaseOpenViewW(db, w(&q).as_ptr(), &mut v));
    ok(MsiViewExecute(v, 0));
    let mut r = 0;
    ok(MsiViewFetch(v, &mut r));
    let mut buf = [0u16; 512];
    let mut size = 512;
    ok(MsiRecordGetStringW(r, 1, buf.as_mut_ptr(), &mut size));
    ok(MsiCloseHandle(r));
    ok(MsiCloseHandle(v));
    String::from_utf16(&buf[..size as usize]).unwrap()
}
unsafe fn verify_shortcuts(db: u32) {
    // A product can own only these two launch points. Do not rely on a
    // particular file order in the author's staging manifest.
    let mut view = 0;
    let query = w("SELECT `Shortcut` FROM `Shortcut`");
    ok(MsiDatabaseOpenViewW(db, query.as_ptr(), &mut view));
    ok(MsiViewExecute(view, 0));
    let mut row = 0;
    for _ in 0..1 {
        ok(MsiViewFetch(view, &mut row));
        ok(MsiCloseHandle(row));
    }
    assert_eq!(MsiViewFetch(view, &mut row), 259);
    ok(MsiCloseHandle(view));

    let link = |name, col| cell(db, "Shortcut", col, "Shortcut", name);
    let owner = link("StartNextfo", "Component_");
    let component = |col| cell(db, "Component", col, "Component", &owner);
    let key = component("KeyPath");
    assert_eq!(component("Directory_"), "APPDIR");
    assert_eq!(
        cell(db, "FeatureComponents", "Feature_", "Component_", &owner),
        "Main"
    );
    assert_eq!(cell(db, "File", "Component_", "File", &key), owner);
    assert_eq!(
        cell(db, "File", "FileName", "File", &key)
            .rsplit('|')
            .next(),
        Some("nextfo-ui.exe")
    );
    for (name, directory, args) in [("StartNextfo", "ProgramMenuFolder", "")] {
        assert_eq!(
            cell(db, "Directory", "Directory_Parent", "Directory", directory),
            "TARGETDIR"
        );
        assert_eq!(
            cell(db, "Directory", "DefaultDir", "Directory", directory),
            "."
        );
        assert_eq!(link(name, "Directory_"), directory);
        assert_eq!(link(name, "Name"), "NEXTFO|跨步 Nextfo");
        assert_eq!(link(name, "Component_"), owner);
        assert_eq!(link(name, "Target"), format!("[#{key}]"));
        assert_eq!(link(name, "Arguments"), args);
        assert_eq!(link(name, "WkDir"), "APPDIR");
        assert_eq!(link(name, "Icon_"), "Nextfo.ico");
    }
    for action in ["CreateShortcuts", "RemoveShortcuts"] {
        assert!(cell(db, "InstallExecuteSequence", "Condition", "Action", action).is_empty());
    }
}

fn main() {
    let path = std::env::current_dir()
        .unwrap()
        .join("Nextfo-Fix20-x64.msi");
    unsafe {
        let mut h = 0;
        ok(MsiOpenPackageExW(
            w(path.to_str().unwrap()).as_ptr(),
            1,
            &mut h,
        ));
        let db = MsiGetActiveDatabase(h);
        assert_ne!(db, 0);
        let action = "NextfoRemoveGuard";
        for (col, v) in [
            ("Type", "3073"),
            ("Source", "GuardAction"),
            ("Target", action),
        ] {
            assert_eq!(cell(db, "CustomAction", col, "Action", action), v);
        }
        let commit = "NextfoCommitCleanup";
        for (col, value) in [
            ("Type", "3585"),
            ("Source", "GuardAction"),
            ("Target", commit),
        ] {
            assert_eq!(cell(db, "CustomAction", col, "Action", commit), value);
        }
        assert_eq!(
            cell(
                db,
                "CustomAction",
                "Type",
                "Action",
                "NextfoRequireRollback"
            ),
            "19"
        );
        // I-21: rollback action (DLL + rollback + deferred + no-impersonate)
        // bound to the same GuardAction stream and entry-point name.
        for (col, v) in [
            ("Type", "3329"),
            ("Source", "GuardAction"),
            ("Target", "NextfoRollbackGuard"),
        ] {
            assert_eq!(
                cell(db, "CustomAction", col, "Action", "NextfoRollbackGuard"),
                v
            );
        }
        let prop = |k| cell(db, "Property", "Value", "Property", k);
        assert_eq!(prop("ALLUSERS"), "1");
        verify_shortcuts(db);

        assert_eq!(prop("MsiLogging"), "iwearmo");
        assert_eq!(prop("ProductName"), "跨步 Nextfo");
        assert_eq!(prop("MSIRESTARTMANAGERCONTROL"), "DisableShutdown");
        let seq = |a| {
            cell(db, "InstallExecuteSequence", "Sequence", "Action", a)
                .parse::<u16>()
                .unwrap()
        };
        assert_eq!(
            prop("ProductCode"),
            "{69980A67-993F-4BEC-A1F3-4D2E9F2AB7D3}"
        );
        assert_eq!(prop("ProductVersion"), "0.1.24");
        let service = |col| {
            cell(
                db,
                "ServiceControl",
                col,
                "ServiceControl",
                "NextfoUpgradeService",
            )
        };
        assert_eq!(service("Name"), "NextfoGuard");
        // Install start/stop and uninstall stop, never delete or restart on removal.
        let event = service("Event").parse::<u16>().unwrap();
        assert_eq!(event, 1 | 2 | 32);
        assert_eq!(event & (8 | 16 | 128), 0);
        assert_eq!(service("Wait"), "1");
        let key = cell(
            db,
            "Component",
            "KeyPath",
            "Component",
            &service("Component_"),
        );
        assert!(cell(db, "File", "FileName", "File", &key).ends_with("|nextfo-cli.exe"));
        let upgrade = cell(
            db,
            "InstallExecuteSequence",
            "Condition",
            "Action",
            "NextfoCheckUpgrade",
        );
        for name in [
            "NextfoUpgradeTarget",
            "StopServices",
            "NextfoStopped",
            "StartServices",
            "NextfoHealthy",
        ] {
            assert_eq!(
                cell(db, "InstallExecuteSequence", "Condition", "Action", name),
                upgrade
            );
        }
        for name in ["NextfoCheckUpgrade", "NextfoStopped", "NextfoHealthy"] {
            assert_eq!(cell(db, "CustomAction", "Type", "Action", name), "3073");
            assert_eq!(
                cell(db, "CustomAction", "Source", "Action", name),
                "GuardAction"
            );
            assert_eq!(cell(db, "CustomAction", "Target", "Action", name), name);
        }
        let check = "NextfoCheckInstall";
        let setter = "NextfoSetTarget";
        for (name, ty, source, target) in [
            (check, "3073", "GuardAction", check),
            (setter, "51", check, "[APPDIR]|[ProductCode]"),
        ] {
            for (col, expected) in [("Type", ty), ("Source", source), ("Target", target)] {
                assert_eq!(cell(db, "CustomAction", col, "Action", name), expected);
            }
            assert_eq!(
                cell(db, "InstallExecuteSequence", "Condition", "Action", name),
                "NOT Installed"
            );
        }
        let order = [
            "InstallValidate",
            "NextfoRejectMaintenance",
            "InstallInitialize",
            setter,
            check,
            "NextfoRequireRollback",
            "NextfoRemovalId",
            "NextfoRollbackGuard",
            action,
            commit,
            "ProcessComponents",
            "NextfoUpgradeTarget",
            "NextfoCheckUpgrade",
            "StopServices",
            "NextfoStopped",
            "RemoveShortcuts",
            "RemoveFiles",
            "InstallFiles",
            "StartServices",
            "NextfoHealthy",
            "CreateShortcuts",
            "InstallFinalize",
        ]
        .map(seq);
        assert!(order.windows(2).all(|x| x[0] < x[1]));
        let c = cell(db, "InstallExecuteSequence", "Condition", "Action", action);
        assert_eq!(
            c,
            cell(db, "InstallExecuteSequence", "Condition", "Action", commit)
        );
        assert_eq!(
            cell(
                db,
                "InstallExecuteSequence",
                "Condition",
                "Action",
                "NextfoRollbackGuard"
            ),
            c
        );
        for (col, value) in [
            ("Type", "1"),
            ("Source", "GuardAction"),
            ("Target", "NextfoRemovalId"),
        ] {
            assert_eq!(
                cell(db, "CustomAction", col, "Action", "NextfoRemovalId"),
                value
            );
        }
        assert_eq!(
            cell(
                db,
                "InstallExecuteSequence",
                "Condition",
                "Action",
                "NextfoRemovalId"
            ),
            c
        );
        let gate = cell(
            db,
            "InstallExecuteSequence",
            "Condition",
            "Action",
            "NextfoRequireRollback",
        );
        let m = cell(
            db,
            "InstallExecuteSequence",
            "Condition",
            "Action",
            "NextfoRejectMaintenance",
        );
        // An unconditional directory-exists launch gate would reject trusted
        // empty folders before the deferred action could inspect them.
        let mut view = 0;
        let old = w("SELECT `Condition` FROM `LaunchCondition` WHERE `Condition`='Installed OR NOT OLDNEXTFO'");
        ok(MsiDatabaseOpenViewW(db, old.as_ptr(), &mut view));
        ok(MsiViewExecute(view, 0));
        let mut row = 0;
        assert_eq!(MsiViewFetch(view, &mut row), 259); // ERROR_NO_MORE_ITEMS
        ok(MsiCloseHandle(view));
        let launch = "Installed OR NOT HASGUARD";
        assert!(!cell(db, "LaunchCondition", "Description", "Condition", launch).is_empty());
        for (key, val) in [
            ("Installed", "1"),
            ("HASGUARD", "1"),
            ("REINSTALL", "ALL"),
            ("REINSTALLMODE", "vamus"),
        ] {
            ok(MsiSetPropertyW(h, w(key).as_ptr(), w(val).as_ptr()));
        }
        for (key, bad, original) in [
            ("REMOVE", "ALL", ""),
            ("UPGRADINGPRODUCTCODE", "1", ""),
            ("REINSTALL", "Other", "ALL"),
            ("REINSTALLMODE", "omus", "vamus"),
            ("DISABLEROLLBACK", "1", ""),
            ("RollbackDisabled", "1", ""),
            ("HASGUARD", "", "1"),
        ] {
            assert_eq!(MsiEvaluateConditionW(h, w(&upgrade).as_ptr()), 1);
            assert_eq!(MsiEvaluateConditionW(h, w(&m).as_ptr()), 0);
            assert_eq!(MsiEvaluateConditionW(h, w(&c).as_ptr()), 0);
            ok(MsiSetPropertyW(h, w(key).as_ptr(), w(bad).as_ptr()));
            assert_eq!(MsiEvaluateConditionW(h, w(&upgrade).as_ptr()), 0, "{key}");
            if key != "REMOVE" {
                assert_eq!(MsiEvaluateConditionW(h, w(&m).as_ptr()), 1, "{key}");
            }
            ok(MsiSetPropertyW(h, w(key).as_ptr(), w(original).as_ptr()));
        }
        for key in ["REINSTALL", "REINSTALLMODE"] {
            ok(MsiSetPropertyW(h, w(key).as_ptr(), w("").as_ptr()));
        }
        for (installed, remove, upgrading, registered, should_run, refuse, allowed) in [
            ("", "", "", "", 0, 0, 1),
            ("", "", "", "1", 0, 0, 0),
            ("", "ALL", "", "1", 0, 0, 0),
            ("1", "", "", "1", 0, 1, 1),
            ("1", "", "", "", 0, 1, 1),
            ("1", "ALL", "", "", 1, 0, 1),
            ("1", "ALL", "", "1", 1, 0, 1),
            ("1", "all", "", "1", 1, 0, 1),
            ("1", "Main", "", "1", 0, 1, 1),
            ("1", "ALL", "1", "1", 0, 1, 1),
        ] {
            for (k, v) in [
                ("Installed", installed),
                ("REMOVE", remove),
                ("UPGRADINGPRODUCTCODE", upgrading),
                ("HASGUARD", registered),
            ] {
                ok(MsiSetPropertyW(h, w(k).as_ptr(), w(v).as_ptr()));
            }
            for key in ["RollbackDisabled", "DISABLEROLLBACK"] {
                ok(MsiSetPropertyW(h, w(key).as_ptr(), w("1").as_ptr()));
                assert_eq!(MsiEvaluateConditionW(h, w(&gate).as_ptr()), should_run);
                ok(MsiSetPropertyW(h, w(key).as_ptr(), w("").as_ptr()));
            }
            for (expr, expected) in [
                ("NOT Installed", i32::from(installed.is_empty())),
                (upgrade.as_str(), 0),
                (gate.as_str(), 0),
                (c.as_str(), should_run),
                (m.as_str(), refuse),
                (launch, allowed),
            ] {
                assert_eq!(
                    MsiEvaluateConditionW(h, w(expr).as_ptr()),
                    expected,
                    "{expr} with {installed} {remove} {upgrading} {registered}"
                );
            }
        }
        ok(MsiCloseHandle(db));
        ok(MsiCloseHandle(h));
        println!(
            "PASS MSI metadata, manual shortcut ownership (no autostart), action binding, order {order:?}, 10 base and 8 upgrade scenarios"
        );
    }
}
