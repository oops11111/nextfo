use super::*;
use std::os::windows::process::ExitStatusExt;
use std::sync::Mutex;

fn identity(i: u32) -> String {
    format!("{i:08x}-{:04x}-{:04x}-{:04x}-{:012x}", i, i, i, i)
}

fn nic() -> PhysicalNic {
    PhysicalNic {
        index: 12,
        identity: identity(12),
        alias: "do-not-persist".into(),
        gateway_v4: Some(IpAddr::from([192, 0, 2, 1])),
        subnets: vec![],
        dns_v4: vec![IpAddr::from([192, 0, 2, 4])],
        dns_v4_dhcp: false,
        dns_v6: vec![],
        dns_v6_dhcp: true,
    }
}

#[derive(Default)]
struct Recording {
    records: Mutex<Vec<Vec<u8>>>,
    fail_at: Mutex<Option<usize>>,
}
impl Recording {
    fn writer(self: &Arc<Self>) -> RecoveryWriter {
        let log = self.clone();
        Arc::new(move |data| {
            let mut records = log.records.lock().unwrap();
            if Some(records.len()) == *log.fail_at.lock().unwrap() {
                return Err(std::io::Error::other("confidential detail"));
            }
            records.push(data.to_vec());
            Ok(())
        })
    }
    fn latest(&self) -> Vec<u8> {
        self.records.lock().unwrap().last().unwrap().clone()
    }
}

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<String>>,
    answers: Mutex<std::collections::VecDeque<String>>,
}
impl Fake {
    fn give(&self, text: &str) {
        self.answers.lock().unwrap().push_back(text.into());
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}
impl Runner for Fake {
    fn run(&self, program: &str, args: &[&str]) -> std::io::Result<Output> {
        assert_eq!(program, "powershell");
        self.calls
            .lock()
            .unwrap()
            .push(args.last().unwrap().to_string());
        let answer = self
            .answers
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| std::io::Error::other("unexpected helper"))?;
        Ok(Output {
            status: std::process::ExitStatus::from_raw(0),
            stdout: answer.into_bytes(),
            stderr: vec![],
        })
    }
}

fn setup(fake: &Arc<Fake>, log: &Arc<Recording>) -> WindowsTunGuard {
    let mut g = WindowsTunGuard::new(nic()).with_recovery_writer(log.writer());
    g.runner = fake.clone();
    g
}

fn add(g: &mut WindowsTunGuard) -> Result<(), TunSessionError> {
    g.ensure_route(
        RouteIdentity {
            destination: IpAddr::from([192, 0, 2, 9]),
            prefix: 32,
            interface: 12,
            next_hop: nic().gateway_v4.unwrap(),
        },
        RoutePurpose::Bypass(ExceptionKind::Landing),
    )
}

#[test]
fn rejected_checkpoint_blocks_route_and_redacts_error() {
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    *log.fail_at.lock().unwrap() = Some(0);
    let mut g = setup(&fake, &log);
    assert!(!add(&mut g)
        .unwrap_err()
        .to_string()
        .contains("confidential"));
    assert!(!g.has_cleanup_resources());
    drop(g);
    assert!(fake.calls().is_empty());
}

const CREATED: &str = r#"{"state":"created"}"#;
const ABSENT: &str = r#"{"state":"absent"}"#;
const REMOVED: &str = r#"{"state":"removed"}"#;
const PRESENT: &str = r#"{"state":"present"}"#;

#[test]
fn created_checkpoint_is_only_authority_to_delete_and_is_retired_on_cleanup() {
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    let mut g = setup(&fake, &log);
    fake.give(CREATED);
    add(&mut g).unwrap();
    let attempts = log.records.lock().unwrap().clone();
    assert_eq!(attempts.len(), 2);
    let replay = Fake::default();
    replay.give(PRESENT);
    assert!(journal::replay_with(&attempts[0], &replay).is_err());
    assert_eq!(replay.calls().len(), 1);
    assert!(!replay.calls()[0].contains("Remove-NetRoute"));
    replay.give(ABSENT);
    journal::replay_with(&attempts[0], &replay).unwrap();
    replay.give(REMOVED);
    journal::replay_with(&attempts[1], &replay).unwrap();
    let script = &replay.calls()[2];
    assert!(
        script.contains("Remove-NetRoute")
            && script.contains("InterfaceGuid")
            && script.contains("RouteMetric")
    );
    replay.give(ABSENT);
    journal::replay_with(&attempts[1], &replay).unwrap();
    fake.give(REMOVED);
    g.restore().unwrap();
    journal::replay_with(&log.latest(), &replay).unwrap();
    assert_eq!(replay.calls().len(), 4);
}

#[test]
fn receipt_checkpoint_failure_stops_setup_but_keeps_original_owner() {
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    *log.fail_at.lock().unwrap() = Some(1);
    let mut g = setup(&fake, &log);
    fake.give(CREATED);
    let host = RouteException::host(IpAddr::from([192, 0, 2, 9]), ExceptionKind::Landing);
    assert!(g.apply_planned_routes(&[host]).is_err());
    assert_eq!(fake.calls().len(), 1);
    assert!(g.has_cleanup_resources());
    let replay = Fake::default();
    replay.give(PRESENT);
    assert!(journal::replay_with(&log.latest(), &replay).is_err());
    assert!(!replay.calls()[0].contains("Remove-NetRoute"));
    *log.fail_at.lock().unwrap() = None;
    fake.give(REMOVED);
    g.restore().unwrap();
    assert!(fake.calls()[1].contains("Remove-NetRoute"));
    assert!(!g.has_cleanup_resources());
}

#[test]
fn preexisting_and_unreceipted_split_defaults_never_deleted_by_replay() {
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    let mut g = setup(&fake, &log);
    fake.give(r#"{"state":"preexisting"}"#);
    fake.give(ABSENT);
    g.apply_planned_routes(&[]).unwrap();
    let replay = Fake::default();
    replay.give(PRESENT);
    assert!(journal::replay_with(&log.latest(), &replay).is_err());
    replay.give(ABSENT);
    journal::replay_with(&log.latest(), &replay).unwrap();
    assert_eq!(replay.calls().len(), 2);
    assert!(replay
        .calls()
        .iter()
        .all(|s| !s.contains("Remove-NetRoute")));
    fake.give(r#"{"lower":"absent","upper":"absent"}"#);
    g.restore().unwrap();
}

#[test]
fn authenticated_replay_deletes_split_defaults_exact_key_only() {
    // G-10: same record shape as the unauthenticated guard test, but
    // the authenticated entry may run the exact-key split cleanup.
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    let mut g = setup(&fake, &log);
    fake.give(r#"{"state":"preexisting"}"#);
    fake.give(ABSENT);
    g.apply_planned_routes(&[]).unwrap();
    let replay = Fake::default();
    replay.give(r#"{"lower":"removed","upper":"removed"}"#);
    journal::replay_authenticated_with(&log.latest(), &replay).unwrap();
    assert_eq!(replay.calls().len(), 1);
    assert!(replay.calls()[0].contains("nextfo-split-default-cleanup"));
    // A conflicting row is left alone and keeps the record pending.
    replay.give(r#"{"lower":"conflict","upper":"absent"}"#);
    assert!(journal::replay_authenticated_with(&log.latest(), &replay).is_err());
    fake.give(r#"{"lower":"absent","upper":"absent"}"#);
    g.restore().unwrap();
}

fn changed(v4: bool, v6: bool) -> PhysicalNic {
    let mut state = nic();
    if v4 {
        state.dns_v4 = vec![crate::TunnelDnsPolicy::default().physical_target()];
    }
    if v6 {
        state.dns_v6 = vec![IPV6_DNS_HIJACK_TARGET];
        state.dns_v6_dhcp = false;
    }
    state
}

fn snapshot(fake: &Fake, nic: &PhysicalNic) {
    fake.give(
        &serde_json::json!({
            "identity":nic.identity, "alias":nic.alias, "subnets":[],
            "dns":nic.dns_v4,"dns6":nic.dns_v6,
            "dhcpDns":nic.dns_v4_dhcp, "dhcpDns6":nic.dns_v6_dhcp,
        })
        .to_string(),
    )
}

fn dns_record() -> (Vec<u8>, Vec<u8>) {
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    let mut g = setup(&fake, &log);
    fake.give("[]");
    snapshot(&fake, &nic());
    fake.give("");
    snapshot(&fake, &changed(true, false));
    fake.give("");
    snapshot(&fake, &changed(true, true));
    g.apply_physical_dns_hijack_target().unwrap();
    let records = log.records.lock().unwrap().clone();
    assert_eq!(records.len(), 2);
    assert!(!String::from_utf8_lossy(&records[1]).contains("do-not-persist"));
    snapshot(&fake, &nic());
    g.restore().unwrap();
    let empty = Fake::default();
    journal::replay_with(&log.latest(), &empty).unwrap();
    assert!(empty.calls().is_empty());
    (records[0].clone(), records[1].clone())
}

#[test]
fn dns_replay_partial_and_complete_preserves_static_and_automatic_families() {
    let (partial, complete) = dns_record();
    let replay = Fake::default();
    snapshot(&replay, &changed(true, false));
    replay.give("");
    snapshot(&replay, &nic());
    journal::replay_with(&partial, &replay).unwrap();
    assert!(
        replay.calls()[1].contains("AddressFamily IPv4")
            && !replay.calls()[1].contains("-ResetServerAddresses")
    );
    snapshot(&replay, &changed(true, true));
    replay.give("");
    snapshot(&replay, &changed(false, true));
    replay.give("");
    snapshot(&replay, &nic());
    journal::replay_with(&complete, &replay).unwrap();
    assert!(
        replay.calls()[6].contains("AddressFamily IPv6")
            && replay.calls()[6].contains("-ResetServerAddresses")
    );
    let mut new_lease = nic();
    new_lease.dns_v6 = vec![IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)];
    snapshot(&replay, &new_lease);
    journal::replay_with(&complete, &replay).unwrap();
    assert_eq!(replay.calls().len(), 9);
}

#[test]
fn changed_nic_foreign_dns_or_unattempted_target_are_not_ours() {
    let (partial, complete) = dns_record();
    let replay = Fake::default();
    let mut foreign = changed(true, true);
    foreign.identity = identity(13);
    snapshot(&replay, &foreign);
    assert!(journal::replay_with(&complete, &replay).is_err());
    foreign = changed(true, true);
    foreign.dns_v4.push(IpAddr::from([192, 0, 2, 7]));
    snapshot(&replay, &foreign);
    assert!(journal::replay_with(&complete, &replay).is_err());
    snapshot(&replay, &changed(true, true));
    assert!(journal::replay_with(&partial, &replay).is_err());
    assert_eq!(replay.calls().len(), 3);
    assert!(replay
        .calls()
        .iter()
        .all(|s| !s.contains("Set-DnsClientServerAddress")));
}

#[test]
fn dns_second_checkpoint_failure_keeps_first_family_for_retry() {
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    *log.fail_at.lock().unwrap() = Some(1);
    let mut g = setup(&fake, &log);
    fake.give("[]");
    snapshot(&fake, &nic());
    fake.give("");
    snapshot(&fake, &changed(true, false));
    assert!(g.apply_physical_dns_hijack_target().is_err());
    assert_eq!(fake.calls().len(), 4);
    assert!(g.has_cleanup_resources());
    *log.fail_at.lock().unwrap() = None;
    snapshot(&fake, &changed(true, false));
    fake.give("");
    snapshot(&fake, &changed(true, false));
    assert!(g.restore().is_err());
    assert!(g.has_cleanup_resources());
    snapshot(&fake, &changed(true, false));
    fake.give("");
    snapshot(&fake, &nic());
    g.restore().unwrap();
    assert!(!g.has_cleanup_resources());
}

#[test]
fn malformed_future_and_oversized_records_fail_before_helpers() {
    let (data, _) = dns_record();
    let replay = Fake::default();
    let plain = journal::unseal_record(&data).unwrap();
    let mut altered: serde_json::Value = serde_json::from_slice(&plain).unwrap();
    altered["version"] = serde_json::json!(2);
    let wrong_version = altered.to_string();
    altered["version"] = serde_json::json!(1);
    altered["dns"][0]["device"]["guid"] = serde_json::json!("malformed");
    for bytes in [
        b"".as_slice(),
        b"{}",
        &data[..data.len() - 1],
        wrong_version.as_bytes(),
        altered.to_string().as_bytes(),
        &vec![0; 65537],
    ] {
        assert!(journal::replay_with(bytes, &replay).is_err());
    }
    assert!(replay.calls().is_empty());
}
#[test]
fn preexisting_split_defaults_refuse_sidecar_and_no_drop_cleanup() {
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    let mut g = setup(&fake, &log);
    fake.give(r#"{"state":"preexisting"}"#);
    fake.give(PRESENT);
    assert!(g.apply_planned_routes(&[]).is_err());
    drop(g);
    assert_eq!(fake.calls().len(), 2);
    assert!(fake.calls().iter().all(|s| !s.contains("Remove-NetRoute")));
}

#[test]
fn later_family_cannot_undo_an_earlier_target_and_still_report_ready() {
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    let mut g = setup(&fake, &log);
    fake.give("[]");
    snapshot(&fake, &nic());
    fake.give("");
    snapshot(&fake, &changed(true, false));
    fake.give("");
    snapshot(&fake, &changed(false, true));
    assert!(g.apply_physical_dns_hijack_target().is_err());
    snapshot(&fake, &changed(false, true));
    fake.give("");
    snapshot(&fake, &nic());
    g.restore().unwrap();
    assert!(fake.calls()[7].contains("AddressFamily IPv6"));
}
#[test]
fn replay_commits_each_route_before_moving_on_and_retries_only_outstanding_work() {
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    let mut g = setup(&fake, &log);
    fake.give(CREATED);
    fake.give(CREATED);
    add(&mut g).unwrap();
    g.add_ipv6_unreachability().unwrap();
    let data = log.latest();
    fake.give(REMOVED);
    fake.give(REMOVED);
    g.restore().unwrap();

    let replay = Fake::default();
    let writer = Arc::new(Recording::default());
    replay.give(REMOVED);
    replay.give(r#"{"state":"conflict"}"#);
    assert!(journal::replay_with_writer(&data, &replay, writer.writer(), false).is_err());
    assert_eq!(writer.records.lock().unwrap().len(), 1);
    let next = writer.latest();
    replay.give(REMOVED);
    journal::replay_with_writer(&next, &replay, writer.writer(), false).unwrap();
    assert_eq!(replay.calls().len(), 3);
    assert!(replay.calls()[1] == replay.calls()[2]);
    journal::replay_with(&writer.latest(), &replay).unwrap();
    assert_eq!(replay.calls().len(), 3);

    let failing = Arc::new(Recording::default());
    *failing.fail_at.lock().unwrap() = Some(0);
    replay.give(REMOVED);
    assert!(journal::replay_with_writer(&data, &replay, failing.writer(), false).is_err());
    assert_eq!(replay.calls().len(), 4);
}

#[test]
fn replay_checkpoint_retires_one_dns_family_and_stops_on_writer_failure() {
    let (_, data) = dns_record();
    let replay = Fake::default();
    let writer = Arc::new(Recording::default());
    snapshot(&replay, &changed(true, true));
    replay.give("");
    snapshot(&replay, &changed(false, true));
    assert!(journal::replay_with_writer(&data, &replay, writer.writer(), false).is_err());
    let next = writer.latest();
    snapshot(&replay, &changed(false, true));
    replay.give("");
    snapshot(&replay, &nic());
    journal::replay_with_writer(&next, &replay, writer.writer(), false).unwrap();
    assert_eq!(replay.calls().len(), 7);
    assert!(replay.calls()[5].contains("AddressFamily IPv6"));
    let failing = Arc::new(Recording::default());
    *failing.fail_at.lock().unwrap() = Some(0);
    snapshot(&replay, &changed(true, true));
    replay.give("");
    snapshot(&replay, &changed(false, true));
    assert!(journal::replay_with_writer(&data, &replay, failing.writer(), false).is_err());
    assert_eq!(replay.calls().len(), 10);
}
#[test]
fn normal_retirement_failure_keeps_owner_and_retries_only_the_smaller_record() {
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    let mut g = setup(&fake, &log);
    fake.give(CREATED);
    fake.give(CREATED);
    add(&mut g).unwrap();
    g.add_ipv6_unreachability().unwrap();
    *log.fail_at.lock().unwrap() = Some(4);
    fake.give(REMOVED);
    assert!(g.restore().is_err());
    assert!(g.restore().is_err());
    assert_eq!(fake.calls().len(), 3);
    assert!(g.has_cleanup_resources());
    assert_eq!(g.pending_steps(), (true, false));
    *log.fail_at.lock().unwrap() = Some(5);
    fake.give(REMOVED);
    assert!(g.restore().is_err());
    assert_eq!(fake.calls().len(), 4);
    assert!(g.has_cleanup_resources());
    *log.fail_at.lock().unwrap() = None;
    g.restore().unwrap();
    assert_eq!(fake.calls().len(), 4);
    assert!(!g.has_cleanup_resources());
    journal::replay_with(&log.latest(), fake.as_ref()).unwrap();
}

#[test]
fn replay_stuck_entry_does_not_stall_later_entries() {
    // G-10: an Uncertain route still present stays pending, but the
    // Created route behind it is still removed and retired.
    let route = |last: u8| {
        serde_json::json!({
            "destination": format!("192.0.2.{last}"),
            "prefix": 32,
            "interface": 12,
            "next_hop": "192.0.2.1",
        })
    };
    let record = serde_json::json!({
        "version": 1,
        "primary": {"index": 12, "guid": identity(12)},
        "routes": [[route(9), "Uncertain"], [route(10), "Created"]],
        "dns": [],
        "check_splits": false,
    })
    .to_string()
    .into_bytes();
    let log = Arc::new(Recording::default());
    let replay = Fake::default();
    replay.give(PRESENT);
    replay.give(REMOVED);
    assert!(journal::replay_with_writer(&record, &replay, log.writer(), false).is_err());
    assert_eq!(replay.calls().len(), 2);
    assert!(replay.calls()[1].contains("Remove-NetRoute"));
    let saved: serde_json::Value =
        serde_json::from_slice(&journal::unseal_record(&log.latest()).unwrap()).unwrap();
    assert_eq!(saved["routes"].as_array().unwrap().len(), 1);
}

#[test]
fn tampered_sealed_record_fails_before_helpers() {
    // G-27: a checkpoint is DPAPI-sealed by the journal itself;
    // flipping any sealed byte (or truncating) fails authentication
    // before a single helper call, and the writer never sees plain
    // JSON.
    let (data, _) = dns_record();
    assert!(!data.starts_with(b"{"));
    let replay = Fake::default();
    for at in [0, data.len() / 2, data.len() - 1] {
        let mut tampered = data.clone();
        tampered[at] ^= 0xff;
        assert!(
            journal::replay_with(&tampered, &replay).is_err(),
            "byte {at}"
        );
    }
    assert!(replay.calls().is_empty());
}

#[test]
fn forged_record_shapes_never_reach_the_helper() {
    // G-27: even before caller authentication is considered, records
    // naming private bypass destinations, nonsensical next hops, or
    // multicast DNS originals are rejected with zero helper calls.
    let guid = identity(12);
    for record in [
        // Private destination (LAN route deletion attempt).
        format!(
            r#"{{"version":1,"primary":{{"index":12,"guid":"{guid}"}},"routes":[[{{"destination":"192.168.1.1","prefix":32,"interface":12,"next_hop":"192.168.1.254"}},"Created"]],"dns":[],"check_splits":false}}"#
        ),
        // Loopback next hop.
        format!(
            r#"{{"version":1,"primary":{{"index":12,"guid":"{guid}"}},"routes":[[{{"destination":"203.0.113.9","prefix":32,"interface":12,"next_hop":"127.0.0.1"}},"Created"]],"dns":[],"check_splits":false}}"#
        ),
        // Multicast DNS original.
        format!(
            r#"{{"version":1,"primary":{{"index":12,"guid":"{guid}"}},"routes":[],"dns":[{{"device":{{"index":12,"guid":"{guid}"}},"original":[{{"Static":["224.0.0.53"]}},"Automatic"],"attempted":[true,false]}}],"check_splits":false}}"#
        ),
        // Oversized DNS entry list (G-26 cap).
        format!(
            r#"{{"version":1,"primary":{{"index":12,"guid":"{guid}"}},"routes":[],"dns":[{}],"check_splits":false}}"#,
            (0..9)
                .map(|i| format!(
                    r#"{{"device":{{"index":{},"guid":"{}"}},"original":["Automatic","Automatic"],"attempted":[true,false]}}"#,
                    20 + i,
                    identity(20 + i)
                ))
                .collect::<Vec<_>>()
                .join(",")
        ),
    ] {
        let fake = Fake::default();
        assert!(
            journal::replay_with(record.as_bytes(), &fake).is_err(),
            "{record}"
        );
        assert!(fake.calls().is_empty(), "{record}");
    }
}

#[test]
fn failed_dns_and_single_bypass_route_retire_together_on_retry() {
    let fake = Arc::new(Fake::default());
    let log = Arc::new(Recording::default());
    let mut g = setup(&fake, &log);
    fake.give(CREATED);
    add(&mut g).unwrap();
    *log.fail_at.lock().unwrap() = Some(3);
    fake.give("[]");
    snapshot(&fake, &nic());
    fake.give("");
    snapshot(&fake, &changed(true, false));
    assert!(g.apply_physical_dns_hijack_target().is_err());
    *log.fail_at.lock().unwrap() = None;
    snapshot(&fake, &changed(true, false));
    fake.give("");
    snapshot(&fake, &changed(true, false));
    fake.give(PRESENT);
    assert!(g.restore().is_err());
    assert_eq!(g.pending_steps(), (true, true));
    snapshot(&fake, &changed(true, false));
    fake.give("");
    snapshot(&fake, &nic());
    fake.give(REMOVED);
    g.restore().unwrap();
    assert!(!g.has_cleanup_resources());
    let empty = Fake::default();
    journal::replay_with(&log.latest(), &empty).unwrap();
    assert!(empty.calls().is_empty());
}
