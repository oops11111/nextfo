#![windows_subsystem = "windows"]
use std::{
    env, fs,
    io::{self, Read, Write},
    os::windows::ffi::OsStrExt,
    os::windows::fs::OpenOptionsExt,
    ptr,
    time::SystemTime,
};
const PRODUCT: &str = "{69980A67-993F-4BEC-A1F3-4D2E9F2AB7D3}";
static MSI: &[u8] = include_bytes!(env!("NEXTFO_UPDATE_MSI"));
#[link(name = "msi")]
extern "system" {
    fn MsiGetProductInfoExW(
        product: *const u16,
        sid: *const u16,
        context: u32,
        key: *const u16,
        value: *mut u16,
        length: *mut u32,
    ) -> u32;
    fn MsiInstallProductW(path: *const u16, params: *const u16) -> u32;
}
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: isize, message: *const u16, title: *const u16, flags: u32) -> i32;
}
fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn message(s: &str, flags: u32) -> i32 {
    // SAFETY: both UTF-16 buffers live through the modal call.
    unsafe { MessageBoxW(0, w(s).as_ptr(), w("跨步 Nextfo · 0.1.21").as_ptr(), flags) }
}
fn eligible() -> bool {
    let mut buf = [0u16; 64];
    let mut len = buf.len() as u32;
    // SAFETY: machine context requires a null SID. Length is in UTF-16 units.
    let rc = unsafe {
        MsiGetProductInfoExW(
            w(PRODUCT).as_ptr(),
            ptr::null(),
            4,
            w("VersionString").as_ptr(),
            buf.as_mut_ptr(),
            &mut len,
        )
    };
    rc == 0 && buf.get(..len as usize) == Some(&w("0.1.20")[..6])
}
fn stage(verify_only: bool) -> io::Result<u32> {
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let path = env::temp_dir().join(format!("Nextfo-{}-{stamp}.msi", std::process::id()));
    let mut out = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)?;
    let result = (move |path: &std::path::Path| -> io::Result<u32> {
        out.write_all(MSI)?;
        out.sync_all()?;
        drop(out);
        let mut pin = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .custom_flags(0x00200000)
            .open(path)?;
        let meta = pin.metadata()?;
        if !meta.is_file() || meta.len() != MSI.len() as u64 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut buf = [0u8; 65536];
        for chunk in MSI.chunks(buf.len()) {
            pin.read_exact(&mut buf[..chunk.len()])?;
            if &buf[..chunk.len()] != chunk {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        if verify_only {
            return Ok(0);
        }
        let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the verified MSI remains open for shared reading until MSI returns.
        Ok(unsafe {
            MsiInstallProductW(
                name.as_ptr(),
                w("REINSTALL=ALL REINSTALLMODE=vamus").as_ptr(),
            )
        })
    })(&path);
    let cleanup = fs::remove_file(path);
    if verify_only {
        cleanup?
    }
    result
}
fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--verify-only" {
        std::process::exit(if matches!(stage(true), Ok(0)) { 0 } else { 1 });
    }
    if !args.is_empty() {
        std::process::exit(87);
    }
    if !eligible() {
        message("未找到匹配的 Nextfo 0.1.20 安装记录，未进行更新。", 48);
        std::process::exit(1605);
    }
    if message("请确认已解除保护并从托盘退出 Nextfo，保留守卫服务运行。更新将暂时停止并重启守卫。继续更新到 0.1.21 吗？",0x124)!=6 {std::process::exit(1602);}
    let rc = stage(false).unwrap_or(1619);
    match rc {
        0 => {
            message("更新完成，请打开 Nextfo 检查连接。", 64);
        }
        3010 => {
            message("请重启 Windows 完成更新。", 64);
        }
        1602 => (),
        _ => {
            message(
                &format!("更新未完成，Windows Installer 返回 {rc}。请保留原安装目录和服务。"),
                48,
            );
        }
    }
    std::process::exit(rc as i32);
}
