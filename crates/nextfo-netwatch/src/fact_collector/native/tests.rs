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

// S-28: Owned must be neither Send nor Sync. Ambiguity-based
// static assertions: each check only compiles while the negative
// bound holds.
trait AmbiguousIfSend<A> {
    fn check() {}
}
impl<T: ?Sized> AmbiguousIfSend<()> for T {}
impl<T: ?Sized + Send> AmbiguousIfSend<u8> for T {}
trait AmbiguousIfSync<A> {
    fn check() {}
}
impl<T: ?Sized> AmbiguousIfSync<()> for T {}
impl<T: ?Sized + Sync> AmbiguousIfSync<u8> for T {}
const _: fn() = || {
    let _ = <Owned<MIB_IF_TABLE2> as AmbiguousIfSend<_>>::check;
    let _ = <Owned<MIB_IF_TABLE2> as AmbiguousIfSync<_>>::check;
};

thread_local! {
    static SUCCESS_POINTER_RELEASES: Cell<usize> = const { Cell::new(0) };
}

unsafe fn count_release(_ptr: *const c_void) {
    SUCCESS_POINTER_RELEASES.with(|count| count.set(count.get() + 1));
}

#[test]
fn null_alias_and_overflow_are_rejected_before_any_owner_is_created() {
    assert!(matches!(
        success_pointer::<MIB_IF_TABLE2>(0, ptr::null_mut(), None, count_release),
        Err(Unknown::Malformed)
    ));
    let pointer = NonNull::<MIB_IF_TABLE2>::dangling();
    assert!(matches!(
        success_pointer(0, pointer.as_ptr(), Some(pointer.cast()), count_release),
        Err(Unknown::Malformed)
    ));
    // S-27: failure with a non-null distinct pointer releases it once;
    // an alias of the prior allocation is never freed here.
    let before = SUCCESS_POINTER_RELEASES.with(Cell::get);
    assert!(matches!(
        success_pointer(5, pointer.as_ptr(), None, count_release),
        Err(Unknown::AccessDenied)
    ));
    assert_eq!(SUCCESS_POINTER_RELEASES.with(Cell::get), before + 1);
    assert!(matches!(
        success_pointer(5, pointer.as_ptr(), Some(pointer.cast()), count_release),
        Err(Unknown::AccessDenied)
    ));
    assert_eq!(SUCCESS_POINTER_RELEASES.with(Cell::get), before + 1);
    assert!(success_pointer(0, pointer.as_ptr(), None, count_release).is_ok()); // not dereferenced or owned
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

thread_local! {
    static PROJECTOR_RELEASES: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

unsafe fn free_projector_interfaces(ptr: *const c_void) {
    // SAFETY: this releaser receives exactly one owned IfFixture allocation.
    drop(unsafe { Box::from_raw(ptr.cast_mut().cast::<IfFixture>()) });
    PROJECTOR_RELEASES.with(|n| {
        let (interfaces, routes) = n.get();
        n.set((interfaces + 1, routes));
    });
}

unsafe fn free_projector_routes(ptr: *const c_void) {
    // SAFETY: this releaser receives exactly one owned RouteFixture allocation.
    drop(unsafe { Box::from_raw(ptr.cast_mut().cast::<RouteFixture>()) });
    PROJECTOR_RELEASES.with(|n| {
        let (interfaces, routes) = n.get();
        n.set((interfaces, routes + 1));
    });
}

struct ProjectorApi {
    interfaces: Option<Interfaces>,
    recheck: Option<Box<IfFixture>>,
    routes: Option<Routes>,
    calls: (usize, usize),
}

impl Api for ProjectorApi {
    type Interfaces = Interfaces;
    type Routes = Routes;

    fn interfaces(&mut self) -> Result<Interfaces, Unknown> {
        self.calls.0 += 1;
        if let Some(first) = self.interfaces.take() {
            return Ok(first);
        }
        assert_eq!(self.calls, (2, 1), "recheck follows the route query");
        let table = self.recheck.take().expect("one interface recheck");
        // SAFETY: a separate IfFixture with the layout checked in projector_tables,
        // transferred once to the matching releaser.
        Ok(Interfaces(unsafe {
            Owned::new(
                NonNull::new(Box::into_raw(table).cast()).unwrap(),
                free_projector_interfaces,
            )
        }))
    }

    fn routes(&mut self) -> Result<Routes, Unknown> {
        self.calls.1 += 1;
        Ok(self.routes.take().expect("one route fixture query"))
    }
}

fn projector_api(rows: [MIB_IPFORWARD_ROW2; 2]) -> ProjectorApi {
    let interfaces = [projector_interface(7, 2), MIB_IF_ROW2::default()];
    projector_tables(interfaces, 1, rows)
}

fn projector_interface(luid: u64, index: u32) -> MIB_IF_ROW2 {
    let mut row = MIB_IF_ROW2::default();
    row.InterfaceLuid.Value = luid;
    row.InterfaceIndex = index;
    row
}

fn projector_tables(
    interfaces: [MIB_IF_ROW2; 2],
    interface_count: u32,
    rows: [MIB_IPFORWARD_ROW2; 2],
) -> ProjectorApi {
    assert!((1..=2).contains(&interface_count));
    assert_eq!(
        std::mem::offset_of!(IfFixture, rows),
        std::mem::offset_of!(MIB_IF_TABLE2, Table)
    );
    assert_eq!(
        std::mem::offset_of!(RouteFixture, rows),
        std::mem::offset_of!(MIB_IPFORWARD_TABLE2, Table)
    );
    let interface_ptr = Box::into_raw(Box::new(IfFixture {
        count: interface_count,
        rows: interfaces,
    }));
    let route_ptr = Box::into_raw(Box::new(RouteFixture { count: 2, rows }));
    // SAFETY: the two distinct Rust allocations use the asserted repr(C)
    // offsets, sufficient row storage, and their exact paired Rust releasers.
    ProjectorApi {
        recheck: Some(Box::new(IfFixture {
            count: interface_count,
            rows: interfaces,
        })),
        interfaces: Some(Interfaces(unsafe {
            Owned::new(
                NonNull::new(interface_ptr.cast()).unwrap(),
                free_projector_interfaces,
            )
        })),
        routes: Some(Routes(unsafe {
            Owned::new(
                NonNull::new(route_ptr.cast()).unwrap(),
                free_projector_routes,
            )
        })),
        calls: (0, 0),
    }
}

fn projector_route(family: u16, length: u8) -> MIB_IPFORWARD_ROW2 {
    let mut row = MIB_IPFORWARD_ROW2::default();
    row.InterfaceLuid.Value = 7;
    row.InterfaceIndex = 2;
    row.DestinationPrefix.Prefix.si_family = family;
    row.DestinationPrefix.PrefixLength = length;
    row
}

#[test]
fn owned_route_projector_rejects_malformed_rows_without_partial_facts() {
    let good = projector_route(AF_INET, 0);
    let mut bad_v4_host = projector_route(AF_INET, 24);
    bad_v4_host
        .DestinationPrefix
        .Prefix
        .Ipv4
        .sin_addr
        .S_un
        .S_addr = u32::from_ne_bytes([0, 0, 0, 1]);
    let mut bad_v6_host = projector_route(AF_INET6, 64);
    let mut v6 = [0; 16];
    v6[15] = 1;
    bad_v6_host.DestinationPrefix.Prefix.Ipv6.sin6_addr.u.Byte = v6;
    for bad in [
        projector_route(AF_UNSPEC, 0),
        projector_route(AF_INET, 33),
        projector_route(AF_INET6, 129),
        bad_v4_host,
        bad_v6_host,
    ] {
        // Both positions: an invalid first row and a valid row followed by an
        // invalid row must return only Malformed, never a partial Facts value.
        for (bad_index, rows) in [(0, [bad, good]), (1, [good, bad])] {
            let before = PROJECTOR_RELEASES.with(Cell::get);
            let mut api = projector_api(rows);
            let table = api.routes.as_ref().unwrap();
            assert!(matches!(table.row(bad_index), Err(Unknown::Malformed)));
            assert!(table.row(1 - bad_index).is_ok());
            assert!(matches!(collect(&mut api), Err(Unknown::Malformed)));
            assert_eq!(api.calls, (1, 1));
            assert!(api.interfaces.is_none() && api.routes.is_none());
            assert_eq!(
                PROJECTOR_RELEASES.with(Cell::get),
                (before.0 + 1, before.1 + 1)
            );
            drop(api);
            assert_eq!(
                PROJECTOR_RELEASES.with(Cell::get),
                (before.0 + 1, before.1 + 1)
            );
        }
    }
}

#[test]
fn owned_route_projector_accepts_exact_family_prefix_limits_as_unbound_facts() {
    let before = PROJECTOR_RELEASES.with(Cell::get);
    let mut api = projector_api([projector_route(AF_INET, 32), projector_route(AF_INET6, 128)]);
    let facts = collect(&mut api).unwrap_or_else(|_| panic!("valid prefix limits"));
    assert_eq!(facts.routes.len(), 2);
    assert!(facts.routes[0].family == Family::V4 && facts.routes[1].family == Family::V6);
    assert!(facts.routes.iter().all(|r| r.prefix == PrefixKind::Other));
    assert!(facts.independent_path_evidence().is_none());
    assert!(facts.generation_binding().is_none());
    assert!(facts.age_policy().is_none());
    assert_eq!(api.calls, (2, 1));
    drop(api);
    assert_eq!(
        PROJECTOR_RELEASES.with(Cell::get),
        (before.0 + 2, before.1 + 1)
    );
}

#[test]
fn owned_identity_projector_rejects_interface_identities_before_route_query() {
    // Zero fields, duplicate LUID, duplicate index and exact duplicate pair.
    // Reversal exercises both row positions without returning partial Facts.
    for identities in [
        [(7, 2), (0, 3)],
        [(7, 2), (8, 0)],
        [(7, 2), (7, 3)],
        [(7, 2), (8, 2)],
        [(7, 2), (7, 2)],
    ] {
        for values in [identities, [identities[1], identities[0]]] {
            let before = PROJECTOR_RELEASES.with(Cell::get);
            let mut api = projector_tables(
                values.map(|(luid, index)| projector_interface(luid, index)),
                2,
                [projector_route(AF_INET, 0); 2],
            );
            for (i, (luid, index)) in values.into_iter().enumerate() {
                let row = api.interfaces.as_ref().unwrap().row(i).unwrap();
                assert!(row.identity == Identity { luid, index });
            }
            assert!(matches!(collect(&mut api), Err(Unknown::Malformed)));
            assert_eq!(api.calls, (1, 0));
            assert!(api.interfaces.is_none() && api.routes.is_some());
            // The unqueried route table is still owned by the fake Api.
            assert_eq!(PROJECTOR_RELEASES.with(Cell::get), (before.0 + 1, before.1));
            drop(api);
            assert_eq!(
                PROJECTOR_RELEASES.with(Cell::get),
                (before.0 + 1, before.1 + 1)
            );
        }
    }
}

#[test]
fn owned_identity_projector_rejects_route_identities_without_partial_facts() {
    for (luid, index, expected) in [
        (0, 2, Unknown::Malformed),
        (7, 0, Unknown::Malformed),
        (9, 2, Unknown::MissingInterface),
        (7, 9, Unknown::MissingInterface),
        // Each field exists in the interface table, but not this pair.
        (7, 3, Unknown::MissingInterface),
        (8, 2, Unknown::MissingInterface),
    ] {
        let good = projector_route(AF_INET, 0);
        let mut bad = projector_route(AF_INET6, 0);
        bad.InterfaceLuid.Value = luid;
        bad.InterfaceIndex = index;
        for (bad_index, rows) in [(0, [bad, good]), (1, [good, bad])] {
            let before = PROJECTOR_RELEASES.with(Cell::get);
            let mut api = projector_tables(
                [projector_interface(7, 2), projector_interface(8, 3)],
                2,
                rows,
            );
            let row = api.routes.as_ref().unwrap().row(bad_index).unwrap();
            assert!(row.identity == Identity { luid, index });
            assert!(matches!(collect(&mut api), Err(actual) if actual == expected));
            assert_eq!(api.calls, (1, 1));
            assert!(api.interfaces.is_none() && api.routes.is_none());
            assert_eq!(
                PROJECTOR_RELEASES.with(Cell::get),
                (before.0 + 1, before.1 + 1)
            );
            drop(api);
            assert_eq!(
                PROJECTOR_RELEASES.with(Cell::get),
                (before.0 + 1, before.1 + 1)
            );
        }
    }
}

#[test]
fn owned_identity_projector_preserves_high_luid_bits_in_both_tables() {
    // Same low 32 bits: a truncated LUID would collide or misbind the pair.
    let identities = [(0x1_0000_0007, 2), (0x2_0000_0007, 3)];
    let interfaces = identities.map(|(luid, index)| projector_interface(luid, index));
    let routes = identities.map(|(luid, index)| {
        let mut row = projector_route(AF_INET, 0);
        row.InterfaceLuid.Value = luid;
        row.InterfaceIndex = index;
        row
    });
    let before = PROJECTOR_RELEASES.with(Cell::get);
    let mut api = projector_tables(interfaces, 2, routes);
    let facts = collect(&mut api).unwrap_or_else(|_| panic!("valid high-bit identity pairs"));
    assert_eq!(api.calls, (2, 1));
    assert_eq!(facts.interfaces.len(), 2);
    assert_eq!(facts.routes.len(), 2);
    for (i, (luid, index)) in identities.into_iter().enumerate() {
        let expected = Identity { luid, index };
        assert!(facts.interfaces[i].identity == expected);
        assert!(facts.routes[i].identity == expected);
    }
    assert!(facts.independent_path_evidence().is_none());
    assert!(facts.generation_binding().is_none());
    assert!(facts.age_policy().is_none());
    assert!(api.interfaces.is_none() && api.routes.is_none());
    assert_eq!(
        PROJECTOR_RELEASES.with(Cell::get),
        (before.0 + 2, before.1 + 1)
    );
    drop(facts);
    drop(api);
    assert_eq!(
        PROJECTOR_RELEASES.with(Cell::get),
        (before.0 + 2, before.1 + 1)
    );
}
