use super::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Counts {
    interfaces: usize,
    routes: usize,
    freed: [usize; 2],
    reads: [usize; 2],
}

struct Table<T> {
    rows: Vec<T>,
    count: usize,
    error: Option<Unknown>,
    panic: bool,
    which: usize,
    counts: Rc<RefCell<Counts>>,
    owned: bool,
}
impl<T: Copy> Rows<T> for Table<T> {
    fn len(&self) -> usize {
        self.count
    }
    fn row(&self, index: usize) -> Result<T, Unknown> {
        self.counts.borrow_mut().reads[self.which] += 1;
        assert!(!self.panic, "fixed fake projection panic");
        if let Some(error) = self.error {
            return Err(error);
        }
        self.rows.get(index).copied().ok_or(Unknown::Malformed)
    }
}
impl<T> Drop for Table<T> {
    fn drop(&mut self) {
        if self.owned {
            self.counts.borrow_mut().freed[self.which] += 1;
        }
    }
}
struct Fake {
    interfaces: Option<Result<Table<InterfaceFact>, Unknown>>,
    interfaces_recheck: Option<Result<Table<InterfaceFact>, Unknown>>,
    routes: Option<Result<Table<RouteFact>, Unknown>>,
    counts: Rc<RefCell<Counts>>,
}
impl Api for Fake {
    type Interfaces = Table<InterfaceFact>;
    type Routes = Table<RouteFact>;
    fn interfaces(&mut self) -> Result<Self::Interfaces, Unknown> {
        self.counts.borrow_mut().interfaces += 1;
        // S-31: collect queries interfaces twice (bracketing routes).
        let slot = if self.interfaces.is_some() {
            &mut self.interfaces
        } else {
            &mut self.interfaces_recheck
        };
        let mut table = slot.take().expect("no third interface query")?;
        table.owned = true;
        Ok(table)
    }
    fn routes(&mut self) -> Result<Self::Routes, Unknown> {
        self.counts.borrow_mut().routes += 1;
        let mut table = self.routes.take().expect("no second route query")?;
        table.owned = true;
        Ok(table)
    }
}
fn fake() -> Fake {
    let counts = Rc::new(RefCell::new(Counts::default()));
    let identity = Identity { luid: 7, index: 2 };
    Fake {
        interfaces: Some(Ok(Table {
            rows: vec![InterfaceFact {
                identity,
                if_type: 6,
                tunnel_type: 0,
                up: true,
                os_reported_flags: OsReportedFlags::from_bits(0),
            }],
            count: 1,
            error: None,
            panic: false,
            which: 0,
            counts: counts.clone(),
            owned: false,
        })),
        interfaces_recheck: Some(Ok(Table {
            rows: vec![InterfaceFact {
                identity,
                if_type: 6,
                tunnel_type: 0,
                up: true,
                os_reported_flags: OsReportedFlags::from_bits(0),
            }],
            count: 1,
            error: None,
            panic: false,
            which: 0,
            counts: counts.clone(),
            owned: false,
        })),
        routes: Some(Ok(Table {
            rows: vec![RouteFact {
                identity,
                family: Family::V4,
                prefix: PrefixKind::Default,
                route_metric: 1,
            }],
            count: 1,
            error: None,
            panic: false,
            which: 1,
            counts: counts.clone(),
            owned: false,
        })),
        counts,
    }
}
fn failure(api: &mut Fake) -> Unknown {
    match collect(api) {
        Err(error) => error,
        Ok(_) => panic!("unexpected complete facts"),
    }
}

#[test]
fn fixed_calls_return_only_unbound_facts_and_release_both_tables() {
    let mut api = fake();
    let facts = collect(&mut api).unwrap_or_else(|_| panic!("fake facts"));
    assert_eq!(api.counts.borrow().interfaces, 2);
    assert_eq!(api.counts.borrow().routes, 1);
    assert_eq!(api.counts.borrow().freed, [2, 1]);
    assert_eq!(facts.interfaces.len(), 1);
    assert_eq!(facts.routes.len(), 1);
    assert!(facts.interfaces[0].physical().is_none());
    assert!(facts.independent_path_evidence().is_none());
    assert!(facts.generation_binding().is_none());
    assert!(facts.age_policy().is_none());
}

#[test]
fn each_query_failure_preserves_error_and_does_not_retry() {
    for error in [
        Unknown::AccessDenied,
        Unknown::Unsupported,
        Unknown::NoRows,
        Unknown::ApiFailed,
        Unknown::Malformed,
    ] {
        let mut api = fake();
        api.interfaces = Some(Err(error));
        assert_eq!(failure(&mut api), error);
        assert_eq!(api.counts.borrow().interfaces, 1);
        assert_eq!(api.counts.borrow().routes, 0);
        assert_eq!(api.counts.borrow().freed, [0, 0]);
        let mut api = fake();
        api.routes = Some(Err(error));
        assert_eq!(failure(&mut api), error);
        assert_eq!(api.counts.borrow().freed[0], 1);
        assert_eq!(api.counts.borrow().freed[1], 0);
        assert_eq!(api.counts.borrow().routes, 1);
    }
}

#[test]
fn zero_or_over_cap_tables_stop_before_projection_and_free_owners() {
    for (n, expected) in [(0, Unknown::NoRows), (MAX_INTERFACES + 1, Unknown::OverCap)] {
        let mut api = fake();
        api.interfaces.as_mut().unwrap().as_mut().unwrap().count = n;
        assert_eq!(failure(&mut api), expected);
        assert_eq!(api.counts.borrow().routes, 0);
        assert_eq!(api.counts.borrow().reads[0], 0);
        assert_eq!(api.counts.borrow().freed[0], 1);
    }
    for (n, expected) in [(0, Unknown::NoRows), (MAX_ROUTES + 1, Unknown::OverCap)] {
        let mut api = fake();
        api.routes.as_mut().unwrap().as_mut().unwrap().count = n;
        assert_eq!(failure(&mut api), expected);
        assert_eq!(api.counts.borrow().reads[1], 0);
        assert_eq!(api.counts.borrow().freed, [1, 1]);
    }
    assert_eq!(count(MAX_INTERFACES, MAX_INTERFACES), Ok(()));
    assert_eq!(count(MAX_ROUTES, MAX_ROUTES), Ok(()));
}

#[test]
fn projection_error_or_panic_releases_already_owned_tables() {
    for which in 0..2 {
        let mut api = fake();
        if which == 0 {
            api.interfaces.as_mut().unwrap().as_mut().unwrap().error = Some(Unknown::Malformed);
        } else {
            api.routes.as_mut().unwrap().as_mut().unwrap().error = Some(Unknown::Malformed);
        }
        assert_eq!(failure(&mut api), Unknown::Malformed);
        assert_eq!(api.counts.borrow().freed[0], 1);
        if which == 1 {
            assert_eq!(api.counts.borrow().freed[1], 1);
        }
    }
    let mut api = fake();
    api.routes.as_mut().unwrap().as_mut().unwrap().panic = true;
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| collect(&mut api))).is_err());
    assert_eq!(api.counts.borrow().freed, [1, 1]);
}

#[test]
fn duplicate_unknown_or_inconsistent_identity_is_not_partial_success() {
    for case in 0..4 {
        let mut api = fake();
        if case < 2 {
            let table = api.interfaces.as_mut().unwrap().as_mut().unwrap();
            if case == 0 {
                table.rows[0].identity.luid = 0;
            } else {
                table.rows.push(table.rows[0]);
                table.count = 2;
            }
        } else {
            let table = api.routes.as_mut().unwrap().as_mut().unwrap();
            if case == 2 {
                table.rows[0].identity.index = 0;
            } else {
                table.rows[0].identity.luid = 99;
            }
        }
        assert_eq!(
            failure(&mut api),
            if case == 3 {
                Unknown::MissingInterface
            } else {
                Unknown::Malformed
            }
        );
        assert_eq!(api.counts.borrow().freed[0], 1);
    }
}

#[test]
fn prefix_projection_retains_only_kind_and_rejects_malformed_host_bits() {
    for bytes in [&[0u8; 4][..], &[0u8; 16][..]] {
        assert_eq!(project_prefix(bytes, 0), Ok(PrefixKind::Default));
        assert_eq!(
            project_prefix(bytes, 1),
            Ok(PrefixKind::SplitDefault { upper_half: false })
        );
    }
    let mut bytes = [0u8; 16];
    bytes[0] = 0x80;
    assert_eq!(
        project_prefix(&bytes, 1),
        Ok(PrefixKind::SplitDefault { upper_half: true })
    );
    assert_eq!(project_prefix(&bytes, 0), Err(Unknown::Malformed));
    assert_eq!(project_prefix(&bytes, 129), Err(Unknown::Malformed));
    assert_eq!(project_prefix(&[0; 4], 33), Err(Unknown::Malformed));
    assert_eq!(project_prefix(&[0; 3], 0), Err(Unknown::Malformed));
    assert_eq!(project_prefix(&[0, 0, 0, 1], 24), Err(Unknown::Malformed));
}

#[test]
fn os_reported_bits_preserve_zero_each_bit_and_all_combinations() {
    for bits in 0..=u8::MAX {
        let flags = OsReportedFlags::from_bits(bits);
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
        let fact = InterfaceFact {
            identity: Identity { luid: 7, index: 2 },
            if_type: 6,
            tunnel_type: 0,
            up: true,
            os_reported_flags: flags,
        };
        assert!(fact.physical().is_none());
    }
}

#[test]
fn s31_interface_set_change_between_queries_is_rejected() {
    let mut api = fake();
    api.interfaces_recheck
        .as_mut()
        .unwrap()
        .as_mut()
        .unwrap()
        .rows[0]
        .identity
        .luid = 8;
    assert_eq!(failure(&mut api), Unknown::SnapshotChanged);
    assert_eq!(api.counts.borrow().interfaces, 2);
    assert_eq!(api.counts.borrow().freed, [2, 1]);
}
