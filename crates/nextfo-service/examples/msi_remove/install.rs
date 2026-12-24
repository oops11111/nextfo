//! Deferred, non-impersonating admission for a fresh x64 installation.
use super::{message, program_files};
use nextfo_service::{
    fs_trust,
    windows::{fs_trust::object_facts, scm},
};
use std::{fs, path::Path, ptr::null_mut};
use windows_sys::Win32::Foundation::ERROR_NO_MORE_ITEMS;

#[link(name = "msi")]
extern "system" {
    fn MsiGetPropertyW(install: u32, property: *const u16, buf: *mut u16, len: *mut u32) -> u32;
    fn MsiEnumProductsExW(
        product: *const u16,
        sid: *const u16,
        context: u32,
        index: u32,
        code: *mut u16,
        actual: *mut u32,
        user: *mut u16,
        len: *mut u32,
    ) -> u32;
    fn MsiGetProductInfoExW(
        product: *const u16,
        sid: *const u16,
        context: u32,
        property: *const u16,
        buf: *mut u16,
        len: *mut u32,
    ) -> u32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn read_value(read: impl FnOnce(*mut u16, *mut u32) -> u32) -> Result<String, ()> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    if read(buf.as_mut_ptr(), &mut len) != 0 || len == 0 || len as usize >= buf.len() {
        return Err(());
    }
    String::from_utf16(&buf[..len as usize]).map_err(|_| ())
}

fn conflicts(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    let s = lower.strip_prefix("跨步 ").unwrap_or(&lower);
    s == "nextfo" || s.starts_with("nextfo ") || s.starts_with("nextfo-")
}

// Local build variants have different product codes, including pre-upgrade
// packages with no UpgradeCode. Never log other product names or codes.
// `current` is this package's own product code: during the transaction the
// in-flight product is already listed but its ProductName is not readable
// until commit, so it must be skipped rather than treated as an unverifiable
// record or as an existing Nextfo installation. Records whose ProductName is
// empty or unreadable (orphaned registrations) cannot name a Nextfo product
// and are skipped as well; an enumeration error is still reported.
fn existing_product(current: &str) -> Result<bool, (u32, u32)> {
    const MACHINE: u32 = 4;
    let key = wide("ProductName");
    for index in 0..u32::MAX {
        let mut code = [0u16; 39];
        // SAFETY: fixed MSI product-code buffer. Machine scope takes no user SID.
        let rc = unsafe {
            MsiEnumProductsExW(
                std::ptr::null(),
                std::ptr::null(),
                MACHINE,
                index,
                code.as_mut_ptr(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if rc == ERROR_NO_MORE_ITEMS {
            return Ok(false);
        }
        if rc != 0 || code[38] != 0 {
            return Err((rc, index));
        }
        let code_text = String::from_utf16_lossy(&code[..38]);
        if code_text.eq_ignore_ascii_case(current) {
            continue;
        }
        // SAFETY: terminated strings, read_value owns both output buffers.
        let Ok(name) = read_value(|buf, len| unsafe {
            MsiGetProductInfoExW(
                code.as_ptr(),
                std::ptr::null(),
                MACHINE,
                key.as_ptr(),
                buf,
                len,
            )
        }) else {
            continue;
        };
        if conflicts(&name) {
            return Ok(true);
        }
    }
    Err((0, u32::MAX))
}

fn trusted(path: &Path) -> bool {
    path.to_str()
        .and_then(|p| object_facts(p).ok())
        .is_some_and(|facts| fs_trust::check_admin_dir(&facts).is_ok())
}

fn validate_target(root: &Path, target: &str, check_acl: impl Fn(&Path) -> bool) -> Result<(), ()> {
    let dir = root.join("Nextfo");
    if !dir
        .to_str()
        .ok_or(())?
        .eq_ignore_ascii_case(target.strip_suffix('\\').unwrap_or(target))
    {
        return Err(());
    }
    let _pins = super::cleanup::pin_ancestors(root)?;
    if !check_acl(root) {
        return Err(());
    }
    let pin = match super::cleanup::open(&dir, 0) {
        Ok(file) => file,
        Err(e)
            if e.raw_os_error()
                == Some(windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND as i32) =>
        {
            return Ok(())
        }
        Err(_) => return Err(()),
    };
    super::cleanup::check(&pin, true)?;
    if !check_acl(&dir) || fs::read_dir(&dir).map_err(|_| ())?.next().is_some() {
        return Err(());
    }
    Ok(())
}

fn admit(install: u32) -> Result<(), String> {
    if !super::authorized_action(install, false) {
        return Err("无法验证安装权限，请重新启动安装程序。 (I01)".into());
    }
    if !matches!(scm::query(), Ok(scm::InstalledState::NotInstalled)) {
        return Err("检测到守卫服务或无法核实服务状态。请先完成旧版卸载。 (I02)".into());
    }
    // The installer token cannot open the SYSTEM-only data tree that a
    // previous service run left behind, so the uninstall preflight would
    // refuse. Re-apply the service's own protected policy to the known root
    // before accepting the installation. A tree that is already exact is
    // left untouched; a missing tree is created later by the service.
    let repaired = match super::cleanup::repair_root_policy() {
        Ok(repaired) => repaired,
        Err(step) => {
            message(
                install,
                0x04000000,
                &format!("Nextfo install | service data directory policy refused at {step}"),
            );
            if step == "not-admin" {
                // The engine runs deferred actions as LocalSystem; say which
                // identity actually arrived so a refusal here is diagnosable
                // without a second build. Only fixed flags, never names/SIDs.
                let (system, elevated, admin, interactive) = super::cleanup::token_facts_for_log();
                message(
                    install,
                    0x04000000,
                    &format!(
                        "Nextfo install | repair identity system={system} elevated={elevated} admin={admin} interactive={interactive}"
                    ),
                );
                message(
                    install,
                    0x04000000,
                    &format!(
                        "Nextfo install | data tree policy {}",
                        super::cleanup::diagnose_root_policy()
                    ),
                );
                // Name the shape of unknown directories under the root: the
                // step code alone cannot tell a leftover user directory from
                // a SYSTEM-owned or unreadable one. Codes only, never paths.
                for entry in super::cleanup::diagnose_root_entries() {
                    message(
                        install,
                        0x04000000,
                        &format!("Nextfo install | data tree entry {entry}"),
                    );
                }
            }
            return Err(
                "无法确认服务数据目录的访问策略，未继续安装。请检查 %ProgramData%\\Nextfo 的目录结构和权限后重试。 (I08)"
                    .to_string(),
            );
        }
    };
    if repaired {
        message(
            install,
            0x04000000,
            "Nextfo install | service data directory policy restored",
        );
    }
    let root = program_files().map_err(|_| "无法定位系统程序目录。 (I05)")?;
    // SAFETY: the deferred session supplies only this action's target
    // directory and this package's product code, joined by `|`.
    let data = read_value(|buf, len| unsafe {
        MsiGetPropertyW(install, wide("CustomActionData").as_ptr(), buf, len)
    })
    .map_err(|()| "无法读取安装目录。 (I06)".to_string())?;
    let (target, product) = data.rsplit_once('|').ok_or("无法读取安装目录。 (I06)")?;
    match existing_product(product) {
        Ok(false) => (),
        Ok(true) => return Err("检测到已安装的 Nextfo。请先在已安装应用中卸载旧版。 (I03)".into()),
        Err((rc, index)) => {
            return Err(format!(
                "无法核实 Windows Installer 的产品记录。请检查安装状态后重试。 (I04 rc={rc} idx={index})"
            ))
        }
    }
    validate_target(Path::new(&root), target, trusted).map_err(|()| {
        "安装目录非空、路径异常或权限不安全。请检查旧版残留。未覆盖任何文件。 (I07)".to_string()
    })
}

#[no_mangle]
pub extern "system" fn NextfoCheckInstall(install: u32) -> u32 {
    std::panic::catch_unwind(|| match admit(install) {
        Ok(()) => {
            message(install, 0x04000000, "Nextfo install | target preflight ok");
            0
        }
        Err(msg) => {
            message(install, 0x01000000, &msg);
            1603
        }
    })
    .unwrap_or(1603)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recognizes_local_and_localized_products_only() {
        for n in ["Nextfo", "跨步 Nextfo", "Nextfo Local (test)", "NEXTFO-x64"] {
            assert!(conflicts(n));
        }
        for n in ["Nextfoobar", "Another app"] {
            assert!(!conflicts(n));
        }
    }
    #[test]
    fn fresh_install_only_accepts_missing_or_trusted_empty_directory() {
        let root = super::super::cleanup::tests::temp("admit");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("Nextfo");
        let name = path.to_str().unwrap();
        assert!(validate_target(&root, name, |_| true).is_ok());
        assert!(validate_target(&root, name, |_| false).is_err());
        fs::create_dir(&path).unwrap();
        assert!(validate_target(&root, &format!("{name}\\"), |_| true).is_ok());
        assert!(validate_target(&root, name, |p| p == root).is_err());
        assert!(validate_target(&root, &format!("{name}\\.."), |_| true).is_err());
        let extra = path.join("leftover");
        fs::write(&extra, b"kept").unwrap();
        assert!(validate_target(&root, name, |_| true).is_err());
        assert_eq!(fs::read(&extra).unwrap(), b"kept");
        fs::remove_file(extra).unwrap();
        fs::remove_dir(&path).unwrap();
        fs::write(&path, b"file").unwrap();
        assert!(validate_target(&root, name, |_| true).is_err());
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
