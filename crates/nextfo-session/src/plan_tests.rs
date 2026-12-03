use super::*;
use crate::hop::fixtures::{anytls_front, hy2_front, ip, landing};
use nextfo_dataplane::route_exceptions::ExceptionKind;
use nextfo_guard::{HopRole, Transport};

fn nic() -> PhysicalEgress {
    PhysicalEgress {
        index: 12,
        identity: "fixture-adapter".into(),
        alias: "fixture-if".into(),
        gateway: Some(ip("192.168.50.1")),
        subnets: vec![(ip("192.168.50.23"), 24)],
    }
}
fn revision(two: bool) -> SourceRevision {
    SourceRevision {
        landing: [1; 32],
        subscription: two.then_some([2; 32]),
    }
}
fn build(authority: &PlanAuthority, two: bool) -> ConnectionPlan {
    let physical = nic();
    let lan = nextfo_netwatch::select_lan_prefixes(&physical.subnets);
    ConnectionPlan::build(
        authority.ticket().unwrap(),
        revision(two),
        physical,
        &landing("landing.example.invalid"),
        two.then(|| anytls_front("front.example.invalid", None))
            .as_ref(),
        &[ip("2001:db8::10"), ip("192.0.2.10"), ip("192.0.2.11")],
        &[ip("2001:db8::20"), ip("192.0.2.20")],
        lan,
        "127.0.0.1:17890".into(),
    )
    .unwrap()
}

#[test]
fn fixtures_share_targets_policy_routes_and_effective_interface() {
    for two in [false, true] {
        let plan = build(&PlanAuthority::default(), two);
        let policy = crate::flow::assemble_policy(plan.first_hop(), plan.lan(), None).unwrap();
        let dial = if two {
            &plan.chain().front.as_ref().unwrap().server
        } else {
            &plan.chain().landing.server
        };
        let dial: IpAddr = dial.parse().unwrap();
        assert!(policy.first_hop_addrs.contains(&dial));
        assert!(plan.bypass().iter().any(|r| r.addr == dial
            && r.kind
                == if two {
                    ExceptionKind::Front
                } else {
                    ExceptionKind::Landing
                }));
        assert_eq!(
            policy.role,
            if two {
                HopRole::Front
            } else {
                HopRole::Landing
            }
        );
        assert_eq!(policy.transport, Transport::Tcp);
        assert_eq!(plan.chain().landing.server, "192.0.2.10");
        if two {
            assert!(!policy.first_hop_addrs.contains(&ip("192.0.2.10")));
        }
        let yaml = nextfo_dataplane::clashrs_config::render_with_plan_runtime(
            plan.chain(),
            Some((&plan.egress().alias, 1053)),
            plan.dns(),
        )
        .unwrap();
        assert!(yaml.contains("interface=fixture-if"));
        assert!(yaml.contains(dial.to_string().as_str()));
        assert_eq!(plan.dns().physical_target(), ip("1.1.1.1"));
        let alternate = nextfo_dataplane::clashrs_config::render_with_plan_runtime(
            plan.chain(),
            Some((&plan.egress().alias, 49152)),
            plan.dns(),
        )
        .unwrap();
        assert_eq!(yaml.replace("127.0.0.1:1053", "127.0.0.1:49152"), alternate);
        plan.validate(&revision(two), &nic()).unwrap();
    }
}

#[test]
fn hysteria2_front_plan_is_rejected() {
    // P1-25: clash-rs v0.10.12 cannot use Hysteria2 as a connect-via
    // front, so a two-hop plan with a Hysteria2 front must not build.
    let physical = nic();
    assert_eq!(
        ConnectionPlan::build(
            PlanAuthority::default().ticket().unwrap(),
            revision(true),
            physical.clone(),
            &landing("landing.example.invalid"),
            Some(&hy2_front("front.example.invalid", None)),
            &[ip("192.0.2.10")],
            &[ip("192.0.2.20")],
            nextfo_netwatch::select_lan_prefixes(&physical.subnets),
            "127.0.0.1:17890".into()
        )
        .unwrap_err(),
        PlanError::Unsupported
    );
}

#[test]
fn stale_sources_instance_network_and_nic_are_rejected() {
    let authority = PlanAuthority::default();
    let plan = build(&authority, true);
    let mut changed = revision(true);
    changed.subscription = Some([3; 32]);
    assert_eq!(
        plan.validate(&changed, &nic()),
        Err(PlanError::SourcesChanged)
    );
    changed = revision(true);
    changed.landing = [3; 32];
    assert_eq!(
        plan.validate(&changed, &nic()),
        Err(PlanError::SourcesChanged)
    );
    for field in 0..5 {
        let mut changed = nic();
        match field {
            0 => changed.index += 1,
            1 => changed.identity.push('x'),
            2 => changed.alias.push('x'),
            3 => changed.gateway = Some(ip("192.168.50.2")),
            _ => changed.subnets.clear(),
        }
        assert_eq!(
            plan.validate(&revision(true), &changed),
            Err(PlanError::EgressChanged)
        );
        assert_eq!(plan.owns_egress(&changed), field >= 2);
    }
    authority.network_changed();
    assert_eq!(
        plan.validate(&revision(true), &nic()),
        Err(PlanError::Stale)
    );
    let refreshed = plan.refresh_ticket().unwrap();
    let mut changed_lan = nic();
    changed_lan.subnets = vec![(ip("192.168.60.23"), 24)];
    plan.validate_refresh(&revision(true), &changed_lan, &refreshed)
        .unwrap();
    assert_eq!(plan.first_hop().role, HopRole::Front);
    assert_eq!(
        plan.validate_refresh(
            &revision(true),
            &nic(),
            &PlanAuthority::default().ticket().unwrap()
        ),
        Err(PlanError::Stale)
    );
    authority.network_changed();
    assert_eq!(
        plan.validate_refresh(&revision(true), &nic(), &refreshed),
        Err(PlanError::Stale)
    );
    authority.session_changed();
    assert!(plan.refresh_ticket().is_err());
}

#[test]
fn invalid_inputs_do_not_produce_a_plan_and_debug_is_redacted() {
    for field in 0..5 {
        let physical = nic();
        let mut l = landing("landing.example.invalid");
        let mut changed = physical.clone();
        let mut lan = nextfo_netwatch::select_lan_prefixes(&physical.subnets);
        let mut unsupported = hy2_front("front.example.invalid", None);
        unsupported.kind = nextfo_core::ProxyKind::Vmess {
            uuid: nextfo_core::Secret::new("fixture"),
        };
        match field {
            0 => changed.index = 0,
            1 => changed.identity.clear(),
            2 => l.support = nextfo_core::LandingSupport::ParsedOnly,
            3 => lan.accepted.clear(),
            _ => {}
        }
        assert!(ConnectionPlan::build(
            PlanAuthority::default().ticket().unwrap(),
            revision(field == 4),
            changed,
            &l,
            (field == 4).then_some(&unsupported),
            &[ip("192.0.2.10")],
            &[ip("192.0.2.20")],
            lan,
            "127.0.0.1:17890".into()
        )
        .is_err());
    }
    let plan = build(&PlanAuthority::default(), true);
    let mut wrong_hop = plan.first_hop().clone();
    wrong_hop.port += 1;
    assert_eq!(
        plan.validate_policy(&wrong_hop, plan.lan()),
        Err(PlanError::PolicyMismatch)
    );
    let debug = format!(
        "{plan:?} {:?} {:?} {:?}",
        plan.egress(),
        plan.revision(),
        plan.ticket
    );
    for sensitive in [
        "landing.example.invalid",
        "front.example.invalid",
        "fixture-adapter",
        "fixture-if",
        "fixture-password",
        "192.0.2",
        "192.168.50",
        "2001:db8",
    ] {
        assert!(!debug.contains(sensitive));
    }
}

#[test]
fn ipv6_only_first_hop_is_rejected_before_any_change() {
    let physical = nic();
    let lan = nextfo_netwatch::select_lan_prefixes(&physical.subnets);
    // Single-hop, IPv6-only landing resolution.
    assert_eq!(
        ConnectionPlan::build(
            PlanAuthority::default().ticket().unwrap(),
            revision(false),
            physical.clone(),
            &landing("landing.example.invalid"),
            None,
            &[ip("2001:db8::10")],
            &[],
            lan.clone(),
            "127.0.0.1:17890".into()
        )
        .unwrap_err(),
        PlanError::Ipv6OnlyFirstHop
    );
    // Two-hop, IPv6-only front resolution: the front is the first hop.
    let front = hy2_front("front.example.invalid", None);
    assert_eq!(
        ConnectionPlan::build(
            PlanAuthority::default().ticket().unwrap(),
            revision(true),
            physical.clone(),
            &landing("landing.example.invalid"),
            Some(&front),
            &[ip("192.0.2.10")],
            &[ip("2001:db8::20")],
            lan.clone(),
            "127.0.0.1:17890".into()
        )
        .unwrap_err(),
        PlanError::Ipv6OnlyFirstHop
    );
    // Dual-stack resolutions still build: pinning prefers IPv4.
    assert!(ConnectionPlan::build(
        PlanAuthority::default().ticket().unwrap(),
        revision(false),
        physical,
        &landing("landing.example.invalid"),
        None,
        &[ip("2001:db8::10"), ip("192.0.2.10")],
        &[],
        lan,
        "127.0.0.1:17890".into()
    )
    .is_ok());
}

#[test]
fn poison_and_exhaustion_fail_closed() {
    let authority = PlanAuthority::default();
    let ticket = authority.ticket().unwrap();
    let clone = authority.clone();
    let _ = std::panic::catch_unwind(move || {
        let _guard = clone.0.lock().unwrap();
        panic!("synthetic poison");
    });
    authority.session_changed();
    assert_eq!(ticket.validate(), Err(PlanError::Stale));
    assert!(authority.ticket().is_err());
    let authority = PlanAuthority::default();
    authority.0.lock().unwrap().network = u64::MAX;
    authority.network_changed();
    assert!(authority.ticket().is_err());
}

#[test]
#[ignore = "explicit pinned sidecar offline -t only; no tunnel or sockets"]
fn plan_fixtures_pass_pinned_sidecar_offline() {
    assert_eq!(
        std::env::var("NEXTFO_PLAN_SIDECAR_CHECK").as_deref(),
        Ok("OFFLINE_PINNED_FIXTURES_ONLY")
    );
    let bin = std::env::var_os("NEXTFO_CLASH_BIN").expect("pinned binary required");
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/plan-sidecar-check");
    std::fs::create_dir_all(&root).unwrap();
    let dir = root.join(format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    for two in [false, true] {
        let mut front = hy2_front("front.example.invalid", None);
        front.kind = nextfo_core::ProxyKind::Shadowsocks {
            method: "aes-256-gcm".into(),
            password: nextfo_core::Secret::new("fixture-password"),
        };
        let physical = nic();
        let plan = ConnectionPlan::build(
            PlanAuthority::default().ticket().unwrap(),
            revision(two),
            physical.clone(),
            &landing("landing.example.invalid"),
            two.then_some(&front),
            &[ip("192.0.2.10")],
            &[ip("192.0.2.20")],
            nextfo_netwatch::select_lan_prefixes(&physical.subnets),
            "127.0.0.1:17890".into(),
        )
        .unwrap();
        for port in [1053, 49152] {
            let path = dir.join(format!("two-{two}-{port}.yaml"));
            let yaml = nextfo_dataplane::clashrs_config::render_with_plan_runtime(
                plan.chain(),
                Some((&plan.egress().alias, port)),
                plan.dns(),
            )
            .unwrap();
            use std::io::Write;
            std::fs::File::create_new(&path)
                .unwrap()
                .write_all(yaml.as_bytes())
                .unwrap();
            let output = std::process::Command::new(&bin)
                .arg("-d")
                .arg(&dir)
                .arg("-t")
                .arg("-c")
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "offline parser rejected fixture two={two} port={port}, code={:?}",
                output.status.code()
            );
            std::fs::remove_file(path).unwrap();
        }
    }
    // Do not delete anything the binary unexpectedly created.
    let _ = std::fs::remove_dir(dir);
}
