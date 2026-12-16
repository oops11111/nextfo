//! Read only the per-interface static DNS override. An IP address acquired
//! through DHCP does not imply automatic DNS. Never log registry data.
use super::{same_adapter, PhysicalNic, TunSessionError};
use std::net::IpAddr;
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::{
        RegGetValueW, HKEY_LOCAL_MACHINE, REG_BINARY, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
    },
};
use TunSessionError::DnsSnapshotUnavailable as Unknown;

fn override_present(identity: &str, service: &str) -> Result<bool, TunSessionError> {
    let id = identity.trim_matches(['{', '}']);
    if id.len() != 36
        || !id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
    {
        return Err(Unknown);
    }
    let key: Vec<_> =
        format!(r"SYSTEM\CurrentControlSet\Services\{service}\Parameters\Interfaces\{{{id}}}")
            .encode_utf16()
            .chain([0])
            .collect();
    let mut kind = 0;
    let mut data = [0u16; 2048];
    let mut size = std::mem::size_of_val(&data) as u32;
    // SAFETY: NUL-terminated names, bounded writable buffer and size in bytes.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            windows_sys::w!("NameServer"),
            RRF_RT_REG_SZ | RRF_RT_REG_BINARY,
            &mut kind,
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match (rc, kind) {
        (ERROR_FILE_NOT_FOUND, _) => Ok(false),
        (ERROR_SUCCESS, REG_SZ) if size.is_multiple_of(2) => {
            let text = String::from_utf16(&data[..size as usize / 2]).map_err(|_| Unknown)?;
            Ok(!text.trim_end_matches('\0').trim().is_empty())
        }
        (ERROR_SUCCESS, REG_BINARY) => Ok(size != 0),
        _ => Err(Unknown),
    }
}

fn mode(servers: &[IpAddr], v4: bool, configured: bool) -> Result<bool, TunSessionError> {
    if (configured && servers.is_empty()) || servers.iter().any(|ip| ip.is_ipv4() != v4) {
        return Err(Unknown);
    }
    Ok(!configured)
}

pub(super) fn classify(nic: &mut PhysicalNic) -> Result<(), TunSessionError> {
    nic.dns_v4_dhcp = mode(&nic.dns_v4, true, override_present(&nic.identity, "Tcpip")?)?;
    nic.dns_v6_dhcp = mode(
        &nic.dns_v6,
        false,
        override_present(&nic.identity, "Tcpip6")?,
    )?;
    Ok(())
}

pub(super) fn verify(saved: &PhysicalNic, now: &PhysicalNic) -> Result<(), TunSessionError> {
    if saved.index != now.index
        || !same_adapter(saved, now)
        || saved.dns_v4_dhcp != now.dns_v4_dhcp
        || saved.dns_v6_dhcp != now.dns_v6_dhcp
        || (!saved.dns_v4_dhcp && saved.dns_v4 != now.dns_v4)
        || (!saved.dns_v6_dhcp && saved.dns_v6 != now.dns_v6)
    {
        return Err(TunSessionError::Command(
            "DNS restoration readback mismatch".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};
    #[test]
    fn static_override_survives_dhcp_address_assignment() {
        let list = [IpAddr::V4(Ipv4Addr::LOCALHOST)];
        assert_eq!(mode(&list, true, true), Ok(false));
        assert_eq!(mode(&list, true, false), Ok(true));
        assert!(mode(&[], true, true).is_err());
        assert!(mode(&list, false, true).is_err());
    }
    #[test]
    fn verify_both_families_and_identity_without_freezing_lease_values() {
        let orig = PhysicalNic {
            index: 1,
            identity: "fixture".into(),
            alias: "fixture".into(),
            gateway_v4: None,
            subnets: vec![],
            dns_v4: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            dns_v4_dhcp: false,
            dns_v6: vec![IpAddr::V6(Ipv6Addr::LOCALHOST)],
            dns_v6_dhcp: true,
        };
        let mut now = orig.clone();
        now.dns_v6.clear();
        assert!(verify(&orig, &now).is_ok());
        now.dns_v4.clear();
        assert!(verify(&orig, &now).is_err());
        now = orig.clone();
        now.dns_v6_dhcp = false;
        assert!(verify(&orig, &now).is_err());
        now = orig.clone();
        now.identity.push('x');
        assert!(verify(&orig, &now).is_err());
    }
}
