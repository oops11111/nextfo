// Uses the real start/compensation sequence and real ConnectionPlan predicates.
struct PlannedSteps {
    plan: crate::plan::ConnectionPlan,
    authority: crate::plan::PlanAuthority,
    checks: usize,
    invalidate_at: usize,
    routes: usize,
    spawns: usize,
    dns: usize,
    restores: usize,
    pending: bool,
    restore_fails: bool,
}
impl PlannedSteps {
    fn new(invalidate_at: usize, restore_fails: bool) -> Self {
        let authority = crate::plan::PlanAuthority::default();
        let egress = crate::plan::PhysicalEgress { index: 12, identity: "fixture".into(), alias: "fixture".into(), gateway: Some(ip("192.168.50.1")), subnets: vec![(ip("192.168.50.23"), 24)] };
        let plan = crate::plan::ConnectionPlan::build(authority.ticket().unwrap(), crate::plan::SourceRevision { landing: [1; 32], subscription: None }, egress, &landing("192.0.2.10"), None, &[ip("192.0.2.10")], &[], lan(), "127.0.0.1:17890".into()).unwrap();
        Self { plan, authority, checks: 0, invalidate_at, routes: 0, spawns: 0, dns: 0, restores: 0, pending: false, restore_fails }
    }
    fn validate(&mut self) -> Result<(), String> {
        if self.checks == self.invalidate_at { self.authority.session_changed(); }
        self.checks += 1;
        self.plan.validate(self.plan.revision(), self.plan.egress()).map_err(|e| e.to_string())
    }
}
impl TunSteps for PlannedSteps {
    fn validate_plan(&mut self, hop: &FirstHopInput, lan: &LanSelection) -> Result<(), String> {
        self.plan.validate_policy(hop, lan).map_err(|e| e.to_string())?;
        self.validate()
    }
    fn start_tun(&mut self) -> Result<u64, String> {
        self.validate()?;
        self.routes += 1;
        self.pending = true;
        self.validate()?;
        self.spawns += 1;
        Ok(TUN)
    }
    fn finish_setup(&mut self) -> Result<(), String> { self.dns += 1; Ok(()) }
    fn restore(&mut self) -> Result<(), String> {
        self.restores += 1;
        if self.restore_fails { return Err("synthetic pending cleanup".into()); }
        self.pending = false;
        Ok(())
    }
}

#[test]
fn stale_plan_at_each_effect_stops_later_effects_and_keeps_block_and_owner() {
    for (at, guard_count, routes, spawns) in [(0, 0, 0, 0), (1, 1, 0, 0), (2, 1, 1, 0), (3, 1, 1, 1), (4, 2, 1, 1)] {
        for restore_fails in [false, true] {
            let mut steps = PlannedSteps::new(at, restore_fails);
            let mut guard = FakeGuard::default();
            let hop = steps.plan.first_hop().clone();
            let lan = steps.plan.lan().clone();
            let result = start(&mut guard, &mut steps, &hop, &lan, Debouncer::default(), &mut |_| {}, &mut |_| {});
            assert!(result.is_err());
            assert_eq!(guard.applied.len(), guard_count);
            assert_eq!((steps.routes, steps.spawns, steps.dns), (routes, spawns, 0));
            assert_eq!(guard.cleanups, 0);
            assert_eq!(guard.installed, at != 0);
            assert_eq!(steps.restores, usize::from(at != 0));
            assert_eq!(steps.pending, restore_fails && routes != 0);
        }
    }
}

#[test]
fn refresh_rechecks_after_detection_and_preserves_fixed_first_hop_and_tun() {
    struct ChangedLan;
    impl LanDetector for ChangedLan {
        fn detect(&mut self) -> Result<Vec<(IpAddr, u8)>, String> { Ok(vec![(ip("192.168.60.2"), 24)]) }
    }
    let mut steps = PlannedSteps::new(usize::MAX, false);
    let mut guard = FakeGuard::default();
    let hop = steps.plan.first_hop().clone();
    let initial_lan = steps.plan.lan().clone();
    let mut session = start(&mut guard, &mut steps, &hop, &initial_lan, Debouncer::default(), &mut |_| {}, &mut |_| {}).unwrap();
    steps.authority.network_changed();
    let ticket = steps.plan.refresh_ticket().unwrap();
    let mut current = steps.plan.egress().clone(); current.subnets = vec![(ip("192.168.60.2"), 24)];
    assert!(matches!(session.refresh_checked(&mut guard, &mut ChangedLan, &mut |policy| steps.plan.validate_refresh(steps.plan.revision(), &current, &ticket).and_then(|()| steps.plan.validate_refreshed_lan(policy, &current)).map_err(|e| e.to_string())), ReapplyOutcome::Applied { .. }));
    let accepted = guard.policies.last().unwrap().clone();
    assert_eq!(accepted.first_hop_addrs, vec![ip("192.0.2.10")]);
    assert_eq!(accepted.tun, TunPermit::Luid(TUN));
    let mut stale_lan = accepted.clone(); stale_lan.lan = initial_lan.accepted.clone();
    assert_eq!(steps.plan.validate_refreshed_lan(&stale_lan, &current), Err(crate::plan::PlanError::PolicyMismatch));
    current.gateway = Some(ip("192.168.60.1"));
    struct AnotherLan;
    impl LanDetector for AnotherLan { fn detect(&mut self) -> Result<Vec<(IpAddr, u8)>, String> { Ok(vec![(ip("192.168.70.2"), 24)]) } }
    let applied = guard.applied.len();
    assert!(matches!(session.refresh_checked(&mut guard, &mut AnotherLan, &mut |policy| steps.plan.validate_refresh(steps.plan.revision(), &current, &ticket).and_then(|()| steps.plan.validate_refreshed_lan(policy, &current)).map_err(|e| e.to_string())), ReapplyOutcome::KeptPrevious { .. }));
    assert_eq!(guard.applied.len(), applied);
    assert_eq!(guard.policies.last(), Some(&accepted));
    assert_eq!(guard.cleanups, 0);
}
