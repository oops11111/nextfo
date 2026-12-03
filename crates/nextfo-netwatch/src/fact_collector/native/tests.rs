//! Owned memory only. No test invokes NativeApi, collect_native or FreeMibTable.
use super::*;
use std::cell::Cell;

thread_local! { static RELEASED: Cell<usize> = const { Cell::new(0) }; }
#[repr(C)]
struct IfFixture {
    count: u32,
    rows: [MIB_IF_ROW2; 2],
}
#[repr(C)]
struct RouteFixture {
    count: u32,
    rows: [MIB_IPFORWARD_ROW2; 2],
}

unsafe fn free_interfaces(ptr: *const c_void) {
    // SAFETY: tests allocate exactly IfFixture and pass its base once.
    drop(unsafe { Box::from_raw(ptr.cast_mut().cast::<IfFixture>()) });
    RELEASED.with(|n| n.set(n.get() + 1));
}
unsafe fn free_routes(ptr: *const c_void) {
    // SAFETY: tests allocate exactly RouteFixture and pass its base once.
    drop(unsafe { Box::from_raw(ptr.cast_mut().cast::<RouteFixture>()) });
    RELEASED.with(|n| n.set(n.get() + 1));
}

#[test]
fn generated_layout_projects_second_rows_and_uses_paired_memory_releasers() {
    assert_eq!(
        std::mem::offset_of!(IfFixture, rows),
        std::mem::offset_of!(MIB_IF_TABLE2, Table)
    );
    assert_eq!(
        std::mem::offset_of!(RouteFixture, rows),
        std::mem::offset_of!(MIB_IPFORWARD_TABLE2, Table)
    );
    let mut rows = [MIB_IF_ROW2::default(); 2];
    rows[0].InterfaceLuid.Value = 7;
    rows[0].InterfaceIndex = 2;
    rows[1].InterfaceLuid.Value = 8;
    rows[1].InterfaceIndex = 3;
    rows[1].Type = 6;
    rows[1].OperStatus = IfOperStatusUp;
    let base = Box::into_raw(Box::new(IfFixture { count: 2, rows }));
    let before = RELEASED.with(Cell::get);
    // SAFETY: exact repr(C) fixture layout proven above, correct Rust releaser.
    let table =
        Interfaces(unsafe { Owned::new(NonNull::new(base.cast()).unwrap(), free_interfaces) });
    assert_eq!(table.len(), 2);
    let second = table.row(1).unwrap_or_else(|_| panic!("interface fixture"));
    assert!(second.identity.luid == 8 && second.identity.index == 3 && second.up);
    assert!(second.physical().is_none());
    assert!(table.row(2).is_err());
    drop(table);
    assert_eq!(RELEASED.with(Cell::get), before + 1);

    let mut rows = [MIB_IPFORWARD_ROW2::default(); 2];
    rows[0].DestinationPrefix.Prefix.si_family = AF_INET;
    rows[1].DestinationPrefix.Prefix.si_family = AF_INET6;
    rows[1].InterfaceLuid.Value = 8;
    rows[1].InterfaceIndex = 3;
    rows[1].Metric = 9;
    let base = Box::into_raw(Box::new(RouteFixture { count: 2, rows }));
    // SAFETY: exact RouteFixture allocation, paired releaser, no native API.
    let table = Routes(unsafe { Owned::new(NonNull::new(base.cast()).unwrap(), free_routes) });
    let second = table.row(1).unwrap_or_else(|_| panic!("route fixture"));
    assert!(second.family == Family::V6 && second.route_metric == 9);
    assert_eq!(second.prefix, PrefixKind::Default);
    drop(table);
    assert_eq!(RELEASED.with(Cell::get), before + 2);
}

#[test]
fn owned_ipv4_fixture_exercises_default_and_upper_split_union_projection() {
    let mut rows = [MIB_IPFORWARD_ROW2::default(); 2];
    for row in &mut rows {
        row.DestinationPrefix.Prefix.si_family = AF_INET;
        row.InterfaceLuid.Value = 7;
        row.InterfaceIndex = 2;
    }
    rows[1].DestinationPrefix.PrefixLength = 1;
    // Writing the matching union arm is safe; these are synthetic bytes only.
    rows[1].DestinationPrefix.Prefix.Ipv4.sin_addr.S_un.S_addr =
        u32::from_ne_bytes([0x80, 0, 0, 0]);
    let base = Box::into_raw(Box::new(RouteFixture { count: 2, rows }));
    let before = RELEASED.with(Cell::get);
    // SAFETY: exact same repr(C) owned fixture and paired Rust releaser.
    let table = Routes(unsafe { Owned::new(NonNull::new(base.cast()).unwrap(), free_routes) });
    let default = table
        .row(0)
        .unwrap_or_else(|_| panic!("IPv4 default fixture"));
    assert!(default.family == Family::V4);
    assert_eq!(default.prefix, PrefixKind::Default);
    let split = table
        .row(1)
        .unwrap_or_else(|_| panic!("IPv4 split fixture"));
    assert!(split.family == Family::V4);
    assert_eq!(split.prefix, PrefixKind::SplitDefault { upper_half: true });
    drop(table);
    assert_eq!(RELEASED.with(Cell::get), before + 1);
}

#[test]
fn direct_return_codes_map_without_last_error_or_retries() {
    for (rc, expected) in [
        (0, Ok(())),
        (5, Err(Unknown::AccessDenied)),
        (50, Err(Unknown::Unsupported)),
        (1168, Err(Unknown::NoRows)),
        (1, Err(Unknown::ApiFailed)),
    ] {
        assert_eq!(status(rc), expected);
    }
}

#[test]
fn null_alias_and_overflow_are_rejected_before_any_owner_is_created() {
    assert!(matches!(
        success_pointer::<MIB_IF_TABLE2>(0, ptr::null_mut(), None),
        Err(Unknown::Malformed)
    ));
    let pointer = NonNull::<MIB_IF_TABLE2>::dangling();
    assert!(matches!(
        success_pointer(0, pointer.as_ptr(), Some(pointer.cast())),
        Err(Unknown::Malformed)
    ));
    assert!(matches!(
        success_pointer(5, pointer.as_ptr(), None),
        Err(Unknown::AccessDenied)
    ));
    assert!(success_pointer(0, pointer.as_ptr(), None).is_ok()); // not dereferenced or owned
    assert_eq!(
        valid_span::<MIB_IF_ROW2>(usize::MAX, 8),
        Err(Unknown::Malformed)
    );
}

#[test]
fn owned_interface_flag_byte_layout_and_all_combinations_are_preserved() {
    use windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2_0;

    assert_eq!(std::mem::size_of::<MIB_IF_ROW2_0>(), 1);
    assert_eq!(std::mem::align_of::<MIB_IF_ROW2_0>(), 1);
    assert_eq!(std::mem::offset_of!(MIB_IF_ROW2_0, _bitfield), 0);
    let flag_offset = std::mem::offset_of!(MIB_IF_ROW2, InterfaceAndOperStatusFlags);
    assert_eq!(
        flag_offset,
        std::mem::offset_of!(MIB_IF_ROW2, DirectionType) + std::mem::size_of::<i32>()
    );
    assert_eq!(
        std::mem::offset_of!(MIB_IF_ROW2, OperStatus),
        flag_offset + std::mem::size_of::<i32>()
    );
    assert_eq!(
        std::mem::offset_of!(IfFixture, rows),
        std::mem::offset_of!(MIB_IF_TABLE2, Table)
    );
    for bits in 0..=u8::MAX {
        let mut rows = [MIB_IF_ROW2::default(); 2];
        rows[1].InterfaceLuid.Value = 8;
        rows[1].InterfaceIndex = 3;
        rows[1].InterfaceAndOperStatusFlags._bitfield = bits;
        let base = Box::into_raw(Box::new(IfFixture { count: 2, rows }));
        let before = RELEASED.with(Cell::get);
        // SAFETY: owned repr(C) fixture, generated offsets and paired Rust free.
        let table =
            Interfaces(unsafe { Owned::new(NonNull::new(base.cast()).unwrap(), free_interfaces) });
        let fact = table.row(1).unwrap_or_else(|_| panic!("flag fixture"));
        let flags = fact.os_reported_flags;
        let observed = [
            flags.hardware_interface,
            flags.filter_interface,
            flags.connector_present,
            flags.not_authenticated,
            flags.not_media_connected,
            flags.paused,
            flags.low_power,
            flags.end_point_interface,
        ];
        for (bit, value) in observed.into_iter().enumerate() {
            assert_eq!(value, bits & (1 << bit) != 0);
        }
        assert!(fact.physical().is_none());
        drop(table);
        assert_eq!(RELEASED.with(Cell::get), before + 1);
    }
}
