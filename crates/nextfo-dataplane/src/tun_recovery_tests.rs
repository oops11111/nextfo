//! Fake routing/DNS contracts. Never executes route/DNS cmdlets.
use super::*;
use std::os::windows::process::ExitStatusExt;
use std::process::ExitStatus;
use std::sync::Mutex;
include!("ledger_seed_tests.rs");

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    identity: RouteIdentity,
    metric: u16,
    protocol: &'static str,
}

#[derive(Default)]
struct Table {
    rows: Vec<Row>,
    calls: Vec<String>,
    dns_modified: bool,
    fail_dns_after_write: bool,
    fail_dns_restore: bool,
    fail_create_after_write: bool,
    fail_create_number: Option<usize>,
    creates: usize,
    fail_remove: Option<RouteIdentity>,
}

#[derive(Default)]
struct FixtureRunner(Mutex<Table>);

fn output(code: u32, bytes: &[u8]) -> Output {
    Output {
        status: ExitStatus::from_raw(code),
        stdout: bytes.to_vec(),
        stderr: Vec::new(),
    }
}

fn receipt(state: &str) -> std::io::Result<Output> {
    Ok(output(0, format!(r#"{{"state":"{state}"}}"#).as_bytes()))
}

fn variable<'a>(script: &'a str, name: &str) -> &'a str {
    script
        .lines()
        .find_map(|line| line.strip_prefix(&format!("${name} = ")))
        .unwrap()
        .trim_matches('\'')
}

impl Runner for FixtureRunner {
    fn run(&self, program: &str, args: &[&str]) -> std::io::Result<Output> {
        assert_eq!(
            program, "powershell",
            "no broad route/netsh cleanup is allowed"
        );
        let script = *args.last().unwrap();
        let mut table = self.0.lock().unwrap();
        table.calls.push(script.to_string());
        if script.contains("Set-DnsClientServerAddress") {
            if script.contains("-ResetServerAddresses") {
                if std::mem::take(&mut table.fail_dns_restore) {
                    return Ok(output(1, b""));
                }
                table.dns_modified = false;
            } else {
                table.dns_modified = true;
                if std::mem::take(&mut table.fail_dns_after_write) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "synthetic-private-input",
                    ));
                }
            }
            return Ok(output(0, b""));
        }
        if script.contains("nextfo-split-default-cleanup") {
            // Fixture convention: the TUN adapter is interface 44 and the
            // TUN gateway is 198.18.0.1. Only a single row matching the
            // exact split-default key is removed; anything else is a
            // conflict and is left alone.
            let mut states = Vec::new();
            for (dest, prefix) in [
                (IpAddr::from([0, 0, 0, 0]), 1u8),
                (IpAddr::from([128, 0, 0, 0]), 1u8),
            ] {
                let matching: Vec<_> = table
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| {
                        row.identity.destination == dest
                            && row.identity.prefix == prefix
                            && row.identity.interface == 44
                            && row.identity.next_hop == IpAddr::from([198, 18, 0, 1])
                    })
                    .map(|(i, _)| i)
                    .collect();
                if matching.is_empty() {
                    states.push("absent");
                } else if matching.len() == 1 {
                    table.rows.remove(matching[0]);
                    states.push("removed");
                } else {
                    states.push("conflict");
                }
            }
            return Ok(output(
                0,
                format!(r#"{{"lower":"{}","upper":"{}"}}"#, states[0], states[1]).as_bytes(),
            ));
        }
        // DNS setup now snapshots all IPv4 default-route NICs before it
        // mutates any adapter. These recovery tests use a single-NIC
        // fixture, so the read-only route inventory is empty.
        // G-11 switched that inventory to -ErrorAction Stop and G-12
        // widened it to both families plus NRPT state; match the
        // current script (the cleanup script also queries IPv4 routes
        // with -ErrorAction Stop, but is handled above and never
        // reaches this branch).
        if script.contains("$rows = Get-NetRoute -ErrorAction Stop") {
            return Ok(output(0, br#"{"routes":[],"nrpt":"absent"}"#));
        }
        assert!(script.contains("-PolicyStore ActiveStore"));
        assert!(script.contains("$_.DestinationPrefix -eq $destination"));
        assert!(script.contains("$_.InterfaceIndex -eq $interface"));
        assert!(script.contains("$_.NextHop -eq $nextHop"));
        assert!(script.contains("-ErrorAction Stop"));
        let (address, prefix) = variable(script, "destination").split_once('/').unwrap();
        let identity = RouteIdentity {
            destination: address.parse().unwrap(),
            prefix: prefix.parse().unwrap(),
            interface: variable(script, "interface").parse().unwrap(),
            next_hop: variable(script, "nextHop").parse().unwrap(),
        };
        let matching: Vec<_> = table
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.identity == identity)
            .map(|(i, _)| i)
            .collect();
        if script.contains("New-NetRoute") {
            assert!(script.contains("-RouteMetric 1 -Protocol NetMgmt -PolicyStore ActiveStore"));
            if !matching.is_empty() {
                return receipt("preexisting");
            }
            table.rows.push(Row {
                identity,
                metric: 1,
                protocol: "NetMgmt",
            });
            table.creates += 1;
            if std::mem::take(&mut table.fail_create_after_write)
                || table.fail_create_number == Some(table.creates)
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "synthetic-private-input",
                ));
            }
            return receipt("created");
        }
        if script.contains("Remove-NetRoute") {
            assert!(script.contains("$rows[0] | Remove-NetRoute -Confirm:$false -ErrorAction Stop"));
            assert!(script.contains("$rows[0].RouteMetric -ne 1"));
            assert!(script.contains("$rows[0].Protocol -ne 'NetMgmt'"));
            if matching.is_empty() {
                return receipt("absent");
            }
            let row = &table.rows[matching[0]];
            if matching.len() != 1 || row.metric != 1 || row.protocol != "NetMgmt" {
                return receipt("conflict");
            }
            if table.fail_remove.as_ref() == Some(&identity) {
                table.fail_remove = None;
                return Ok(output(1, b""));
            }
            table.rows.remove(matching[0]);
            return receipt("removed");
        }
        receipt(if matching.is_empty() {
            "absent"
        } else {
            "present"
        })
    }
}

fn route(last: u8, interface: u32) -> RouteIdentity {
    RouteIdentity {
        destination: IpAddr::from([192, 0, 2, last]),
        prefix: 32,
        interface,
        next_hop: IpAddr::from([192, 0, 2, 1]),
    }
}

fn guard(runner: Arc<FixtureRunner>) -> WindowsTunGuard {
    WindowsTunGuard {
        runner,
        recovery: None,
        nic: PhysicalNic {
            index: 12,
            identity: "fixture-adapter".into(),
            alias: "fixture".into(),
            gateway_v4: Some(IpAddr::from([192, 0, 2, 1])),
            subnets: Vec::new(),
            dns_v4: Vec::new(),
            dns_v4_dhcp: true,
            dns_v6: Vec::new(),
            dns_v6_dhcp: true,
        },
        extra_dns_nics: Vec::new(),
        added: Vec::new(),
        dns_changed: false,
        dns_applied_prefix: 0,
        dns_restore_pending: false,
        restored: false,
        routes_applied: false,
        split_defaults_cleaned: false,
    }
}

fn add(guard: &mut WindowsTunGuard, route: RouteIdentity) -> Result<(), TunSessionError> {
    guard.ensure_route(route, RoutePurpose::Bypass(ExceptionKind::Landing))
}

#[test]
fn original_owner_keeps_partial_apply_ledger_when_a_later_route_fails() {
    let runner = Arc::new(FixtureRunner::default());
    runner.0.lock().unwrap().fail_create_number = Some(2);
    let mut guard = guard(runner.clone());
    assert!(!guard.has_cleanup_resources());
    assert!(guard
        .apply_routes(
            "landing.fixture.invalid",
            &[route(9, 12).destination],
            Some("front.fixture.invalid"),
            &[route(10, 12).destination]
        )
        .is_err());
    assert!(guard.has_cleanup_resources());
    assert_eq!(guard.added.len(), 2);
    assert_eq!(guard.added[0].ownership, RouteOwnership::Created);
    assert_eq!(guard.added[1].ownership, RouteOwnership::Uncertain);
    assert!(guard.restore().is_err());
    assert_eq!(guard.added.len(), 1);
    assert_eq!(runner.0.lock().unwrap().rows.len(), 1);
    runner.0.lock().unwrap().rows.clear();
    guard.restore().unwrap();
    assert!(!guard.has_cleanup_resources());
}

#[test]
fn failed_dns_write_still_restores_the_original_snapshot() {
    let runner = Arc::new(FixtureRunner::default());
    runner.0.lock().unwrap().fail_dns_after_write = true;
    let mut guard = guard(runner.clone());
    let error = guard
        .apply_physical_dns_hijack_target()
        .unwrap_err()
        .to_string();
    assert!(!error.contains("synthetic-private-input"));
    assert!(runner.0.lock().unwrap().dns_modified);
    assert!(guard.dns_changed && guard.dns_applied_prefix == 0);
    assert_eq!(guard.pending_steps(), (false, true));
    guard.restore().unwrap();
    assert!(!runner.0.lock().unwrap().dns_modified);
    assert!(guard.restored && !guard.dns_changed);
    assert_eq!(guard.pending_steps(), (false, false));
}

#[test]
fn partial_restore_keeps_only_failed_steps_and_retries_them() {
    let runner = Arc::new(FixtureRunner::default());
    let mut guard = guard(runner.clone());
    guard.apply_physical_dns_hijack_target().unwrap();
    add(&mut guard, route(9, 12)).unwrap();
    add(&mut guard, route(10, 12)).unwrap();
    assert_eq!(guard.pending_steps(), (true, true));
    {
        let mut table = runner.0.lock().unwrap();
        table.fail_dns_restore = true;
        table.fail_remove = Some(route(10, 12));
    }
    assert!(guard.restore().is_err());
    assert!(!guard.restored && guard.dns_changed);
    assert_eq!(guard.added.len(), 1);
    assert_eq!(guard.added[0].identity, route(10, 12));
    let before_retry = runner.0.lock().unwrap().calls.len();
    guard.restore().unwrap();
    assert!(guard.restored && guard.added.is_empty() && !guard.dns_changed);
    assert_eq!(
        runner.0.lock().unwrap().calls.len(),
        before_retry + 2,
        "only failed DNS and route steps are retried"
    );
    guard.restore().unwrap();
    assert_eq!(runner.0.lock().unwrap().calls.len(), before_retry + 2);
}

#[test]
fn fixed_fault_dns_unknown_then_two_failed_recoveries_preserve_only_owned_steps() {
    let runner = Arc::new(FixtureRunner::default());
    let mut owner = guard(runner.clone());
    add(&mut owner, route(9, 12)).unwrap();
    runner.0.lock().unwrap().fail_dns_after_write = true;
    assert!(
        owner.apply_physical_dns_hijack_target().is_err(),
        "events=RouteCreated,DnsUnknown expected=WriteUnconfirmed actual=Mismatch"
    );
    for _ in 0..2 {
        runner.0.lock().unwrap().fail_dns_restore = true;
        assert!(
            owner.restore().is_err(),
            "events=DnsUnknown,RestoreFail,RestoreFail expected=RecoveryPending actual=Mismatch"
        );
        assert!(
            owner.pending_steps() == (false, true) && owner.has_cleanup_resources(),
            "events=RestoreFail expected=OnlyDnsRetained actual=Mismatch"
        );
        assert!(
            runner.0.lock().unwrap().rows.is_empty(),
            "event=RestoreFail expected=CreatedRouteRemoved actual=Mismatch"
        );
    }
    let removes_before = runner
        .0
        .lock()
        .unwrap()
        .calls
        .iter()
        .filter(|s| s.contains("Remove-NetRoute"))
        .count();
    assert!(
        removes_before == 1,
        "events=RestoreFail,RestoreFail expected=SuccessfulRouteStepRunOnce actual=RepeatedRemoval"
    );
    assert!(
        owner.restore().is_ok(),
        "event=RestoreSuccess expected=Clean actual=Mismatch"
    );
    assert!(
        !owner.has_cleanup_resources() && !runner.0.lock().unwrap().dns_modified,
        "event=RestoreSuccess expected=NoRetainedSteps actual=Mismatch"
    );
    let calls = runner.0.lock().unwrap().calls.len();
    assert!(
        owner.restore().is_ok(),
        "event=RestoreAgain expected=Idempotent actual=Mismatch"
    );
    let table = runner.0.lock().unwrap();
    assert!(
        table.calls.len() == calls
            && table
                .calls
                .iter()
                .filter(|s| s.contains("Remove-NetRoute"))
                .count()
                == removes_before,
        "event=RestoreAgain expected=NoRepeatedSuccessfulStep actual=Mismatch"
    );
}

#[test]
fn preexisting_same_prefix_other_interface_and_split_defaults_are_preserved() {
    let runner = Arc::new(FixtureRunner::default());
    let original = vec![
        Row {
            identity: route(9, 44),
            metric: 1,
            protocol: "NetMgmt",
        },
        Row {
            identity: route(10, 12),
            metric: 1,
            protocol: "NetMgmt",
        },
        Row {
            identity: RouteIdentity {
                destination: IpAddr::from([0, 0, 0, 0]),
                prefix: 1,
                interface: 44,
                next_hop: IpAddr::from([0, 0, 0, 0]),
            },
            metric: 1,
            protocol: "NetMgmt",
        },
    ];
    runner.0.lock().unwrap().rows = original.clone();
    let mut guard = guard(runner.clone());
    add(&mut guard, route(9, 12)).unwrap();
    add(&mut guard, route(10, 12)).unwrap();
    assert_eq!(
        guard.added.len(),
        1,
        "preexisting exact route must not become owned"
    );
    guard.restore().unwrap();
    assert_eq!(runner.0.lock().unwrap().rows, original);
}

#[test]
fn split_defaults_on_the_tun_interface_are_removed_but_foreign_ones_are_kept() {
    let runner = Arc::new(FixtureRunner::default());
    // Fixture convention: the TUN adapter is interface 44, the TUN
    // gateway is 198.18.0.1. Only the row matching that exact key is
    // the sidecar's split default; the same destination via another
    // interface/gateway belongs to someone else.
    let tun_split = Row {
        identity: RouteIdentity {
            destination: IpAddr::from([0, 0, 0, 0]),
            prefix: 1,
            interface: 44,
            next_hop: IpAddr::from([198, 18, 0, 1]),
        },
        metric: 1,
        protocol: "NetMgmt",
    };
    let foreign_split = Row {
        identity: RouteIdentity {
            destination: IpAddr::from([128, 0, 0, 0]),
            prefix: 1,
            interface: 12,
            next_hop: IpAddr::from([192, 0, 2, 1]),
        },
        metric: 1,
        protocol: "NetMgmt",
    };
    runner.0.lock().unwrap().rows = vec![tun_split, foreign_split.clone()];
    let mut guard = guard(runner.clone());
    let exceptions = build_route_exceptions(ExceptionRequest {
        landing_host: "landing.fixture.invalid",
        landing_resolved: &[route(9, 12).destination],
        front_host: None,
        front_resolved: &[],
        lan_subnets: &[],
    })
    .unwrap();
    guard.apply_planned_routes(&exceptions).unwrap();
    guard.restore().unwrap();
    assert_eq!(
        runner.0.lock().unwrap().rows,
        [foreign_split],
        "only the exact-key TUN split default is removed"
    );
    assert!(
        runner
            .0
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|s| s.contains("nextfo-split-default-cleanup")),
        "restore runs the split-default cleanup after a TUN session"
    );
}

#[test]
fn landing_and_front_sharing_an_address_reuse_one_created_route() {
    let runner = Arc::new(FixtureRunner::default());
    let mut guard = guard(runner.clone());
    let addresses = [route(9, 12).destination];
    let exceptions = build_route_exceptions(ExceptionRequest {
        landing_host: "landing.fixture.invalid",
        landing_resolved: &addresses,
        front_host: Some("front.fixture.invalid"),
        front_resolved: &addresses,
        lan_subnets: &[],
    })
    .unwrap();
    assert_eq!(
        exceptions.len(),
        2,
        "distinct landing/front roles retain their classifications"
    );
    guard.add_exceptions(&exceptions).unwrap();
    assert_eq!(guard.added.len(), 1);
    {
        let table = runner.0.lock().unwrap();
        assert_eq!(table.rows.len(), 1);
        assert_eq!(table.calls.len(), 1);
    }
    guard.restore().unwrap();
    let table = runner.0.lock().unwrap();
    assert!(table.rows.is_empty());
    assert_eq!(
        table
            .calls
            .iter()
            .filter(|script| script.contains("New-NetRoute"))
            .count(),
        1
    );
    assert_eq!(
        table
            .calls
            .iter()
            .filter(|script| script.contains("Remove-NetRoute"))
            .count(),
        1
    );
}

#[test]
fn duplicate_uncertain_route_is_rejected_without_another_helper_call() {
    let runner = Arc::new(FixtureRunner::default());
    runner.0.lock().unwrap().fail_create_after_write = true;
    let mut guard = guard(runner.clone());
    let exceptions = [RouteException {
        addr: route(9, 12).destination,
        prefix_len: 32,
        kind: ExceptionKind::Landing,
    }];
    assert!(guard.add_exceptions(&exceptions).is_err());
    let mut duplicate = exceptions[0].clone();
    duplicate.kind = ExceptionKind::Front;
    let error = guard.add_exceptions(&[duplicate]).unwrap_err().to_string();
    assert!(error.contains("pending ownership record"));
    assert_eq!(guard.added.len(), 1);
    assert_eq!(guard.added[0].ownership, RouteOwnership::Uncertain);
    assert_eq!(runner.0.lock().unwrap().calls.len(), 1);
    runner.0.lock().unwrap().rows.clear();
    guard.restore().unwrap();
}

#[test]
fn unknown_create_result_does_not_become_owned_because_the_route_exists() {
    let runner = Arc::new(FixtureRunner::default());
    runner.0.lock().unwrap().fail_create_after_write = true;
    let mut guard = guard(runner.clone());
    let error = add(&mut guard, route(9, 12)).unwrap_err().to_string();
    assert!(!error.contains("synthetic-private-input"));
    assert_eq!(guard.added[0].ownership, RouteOwnership::Uncertain);
    assert!(guard.restore().is_err());
    {
        let table = runner.0.lock().unwrap();
        assert_eq!(table.rows.len(), 1);
        assert!(!table.calls.iter().any(|c| c.contains("Remove-NetRoute")));
    }
    // An external fake recovery removes it; only verified absence clears
    // the uncertain record. This is not automatic ownership recovery.
    runner.0.lock().unwrap().rows.clear();
    guard.restore().unwrap();
    assert!(guard.restored);
}

#[test]
fn changed_metadata_is_not_deleted_and_failed_cleanup_remains_retryable() {
    let runner = Arc::new(FixtureRunner::default());
    let mut guard = guard(runner.clone());
    add(&mut guard, route(9, 12)).unwrap();
    runner.0.lock().unwrap().rows[0].metric = 9;
    assert!(guard.restore().is_err());
    assert_eq!(runner.0.lock().unwrap().rows.len(), 1);
    assert_eq!(guard.added.len(), 1);
    runner.0.lock().unwrap().rows[0].metric = 1;
    guard.restore().unwrap();
    assert!(runner.0.lock().unwrap().rows.is_empty());
}

#[test]
fn preexisting_ipv6_route_is_not_owned_or_deleted() {
    let runner = Arc::new(FixtureRunner::default());
    let original = Row {
        identity: RouteIdentity {
            destination: IpAddr::V6(std::net::Ipv6Addr::new(0x2000, 0, 0, 0, 0, 0, 0, 0)),
            prefix: 3,
            interface: 1,
            next_hop: IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED),
        },
        metric: 1,
        protocol: "NetMgmt",
    };
    runner.0.lock().unwrap().rows.push(original.clone());
    let mut guard = guard(runner.clone());
    guard.add_ipv6_unreachability().unwrap();
    assert!(guard.added.is_empty());
    guard.restore().unwrap();
    assert_eq!(runner.0.lock().unwrap().rows, [original]);
    assert_eq!(runner.0.lock().unwrap().calls.len(), 1);
}

#[test]
fn receipt_parser_rejects_error_text_and_unknown_fields_without_echoing_them() {
    struct Reply(Vec<u8>, u32);
    impl Runner for Reply {
        fn run(&self, _: &str, _: &[&str]) -> std::io::Result<Output> {
            Ok(output(self.1, &self.0))
        }
    }
    for (bytes, code) in [
        (b"already exists".to_vec(), 1),
        (b"not found".to_vec(), 1),
        (
            br#"{"state":"created","host":"synthetic-private-input"}"#.to_vec(),
            0,
        ),
    ] {
        let error = route_receipt(&Reply(bytes, code), "fixture").unwrap_err();
        assert!(!error.contains("synthetic-private-input"));
    }
    assert_eq!(format!("{:?}", route(9, 12)), "RouteIdentity(<redacted>)");
}

#[test]
#[ignore = "explicit offline PowerShell route-function mocks; no system route/DNS cmdlets"]
fn production_route_scripts_select_only_the_owned_mock_object() {
    let route = route(9, 12);
    // Separate runspace keeps the production script's `exit 0` from
    // skipping assertions. Mocks shadow cmdlets before the script runs;
    // every synthetic object has a fixture ID checked by Remove-NetRoute.
    let setup = r#"
$global:FixtureRoutes = @()
$global:RemovedIds = @()
$global:NewCalls = 0
$global:ReadCalls = 0
function New-FixtureRow($id, $destination, $interface, $hop, $metric, $protocol) {
  [pscustomobject]@{ FixtureId=$id; DestinationPrefix=$destination; InterfaceIndex=$interface; NextHop=$hop; RouteMetric=$metric; Protocol=$protocol }
}
$global:FixtureRoutes += New-FixtureRow 'foreign-interface' $env:NEXTFO_TEST_DESTINATION 44 $env:NEXTFO_TEST_HOP 1 'NetMgmt'
$global:FixtureRoutes += New-FixtureRow 'foreign-hop' $env:NEXTFO_TEST_DESTINATION 12 $env:NEXTFO_TEST_FOREIGN_HOP 1 'NetMgmt'
if ($env:NEXTFO_TEST_CASE -ne 'ensure-foreign') {
  $metric = 1
  $protocol = 'NetMgmt'
  if ($env:NEXTFO_TEST_CASE -eq 'conflict-metric') { $metric = 9 }
  if ($env:NEXTFO_TEST_CASE -eq 'conflict-protocol') { $protocol = 'Local' }
  $global:FixtureRoutes += New-FixtureRow 'target' $env:NEXTFO_TEST_DESTINATION 12 $env:NEXTFO_TEST_HOP $metric $protocol
}
function Get-NetRoute {
  [CmdletBinding()] param([string]$AddressFamily, [string]$PolicyStore)
  if ($AddressFamily -ne 'IPv4' -or $PolicyStore -ne 'ActiveStore') { throw 'unexpected mock query scope' }
  $global:ReadCalls++
  $global:FixtureRoutes
}
function New-NetRoute {
  [CmdletBinding()] param([string]$DestinationPrefix, [uint32]$InterfaceIndex, [string]$NextHop, [uint16]$RouteMetric, [string]$Protocol, [string]$PolicyStore)
  if ($env:NEXTFO_TEST_CASE -ne 'ensure-foreign') { throw 'preexisting mock route must not be created again' }
  if ($InterfaceIndex -ne 12 -or $NextHop -ne $env:NEXTFO_TEST_HOP -or $DestinationPrefix -ne $env:NEXTFO_TEST_DESTINATION -or $RouteMetric -ne 1 -or $Protocol -ne 'NetMgmt' -or $PolicyStore -ne 'ActiveStore') { throw 'unexpected mock creation identity' }
  $global:NewCalls++
  $global:FixtureRoutes += New-FixtureRow 'created' $DestinationPrefix $InterfaceIndex $NextHop $RouteMetric $Protocol
}
function Remove-NetRoute {
  [CmdletBinding(SupportsShouldProcess=$true)] param([Parameter(ValueFromPipeline=$true)]$InputObject)
  process {
    if ($env:NEXTFO_TEST_CASE -ne 'remove-owned' -or $InputObject.FixtureId -ne 'target') { throw 'attempted removal of a foreign mock object' }
    $global:RemovedIds += $InputObject.FixtureId
    $global:FixtureRoutes = @($global:FixtureRoutes | Where-Object { $_.FixtureId -ne $InputObject.FixtureId })
  }
}
foreach ($name in @('Get-NetRoute','New-NetRoute','Remove-NetRoute')) {
  if ((Get-Command $name -CommandType Function -ErrorAction Stop).CommandType -ne 'Function') { throw 'route mock missing' }
}
"#;
    let harness = r#"
$ErrorActionPreference = 'Stop'
$shell = [powershell]::Create()
try {
  [void]$shell.AddScript($env:NEXTFO_TEST_ROUTE_SETUP + "`n" + $env:NEXTFO_TEST_ROUTE_SCRIPT)
  $null = $shell.Invoke()
  if ($shell.HadErrors) { throw 'production script failed inside mock runspace' }
  $rows = @($shell.Runspace.SessionStateProxy.GetVariable('FixtureRoutes'))
  $removed = @($shell.Runspace.SessionStateProxy.GetVariable('RemovedIds'))
  $created = $shell.Runspace.SessionStateProxy.GetVariable('NewCalls')
  $reads = $shell.Runspace.SessionStateProxy.GetVariable('ReadCalls')
  if ($reads -lt 1) { throw 'mock query was not called' }
  if (@($rows | Where-Object { $_.FixtureId -in @('foreign-interface','foreign-hop') }).Count -ne 2) { throw 'foreign route lost' }
  switch ($env:NEXTFO_TEST_CASE) {
    'ensure-foreign' { if ($created -ne 1 -or $rows.Count -ne 3 -or $removed.Count -ne 0) { throw 'ensure-only-foreign was misclassified' } }
    'remove-owned' { if ($removed.Count -ne 1 -or $removed[0] -ne 'target' -or $rows.Count -ne 2 -or $created -ne 0) { throw 'wrong removal identity' } }
    default { if ($removed.Count -ne 0 -or $created -ne 0 -or $rows.Count -ne 3) { throw 'preexisting/conflicting route was changed' } }
  }
  [Console]::Out.Write('MOCK_ASSERTIONS_PASSED')
} finally { $shell.Dispose() }
"#;
    for (case, action, expected) in [
        ("ensure-foreign", RouteAction::Ensure, "created"),
        ("ensure-preexisting", RouteAction::Ensure, "preexisting"),
        ("remove-owned", RouteAction::RemoveOwned, "removed"),
        ("conflict-metric", RouteAction::RemoveOwned, "conflict"),
        ("conflict-protocol", RouteAction::RemoveOwned, "conflict"),
        ("inspect-uncertain", RouteAction::Inspect, "present"),
    ] {
        let output = Command::new("powershell")
            .args(ps_args(harness))
            .env("NEXTFO_TEST_ROUTE_SETUP", setup)
            .env("NEXTFO_TEST_ROUTE_SCRIPT", route_script(&route, action))
            .env("NEXTFO_TEST_CASE", case)
            .env(
                "NEXTFO_TEST_DESTINATION",
                format!("{}/{}", route.destination, route.prefix),
            )
            .env("NEXTFO_TEST_HOP", route.next_hop.to_string())
            .env(
                "NEXTFO_TEST_FOREIGN_HOP",
                IpAddr::from([192, 0, 2, 254]).to_string(),
            )
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stdout = decode_console(&output.stdout);
        assert!(
            output.status.success() && stdout.ends_with("MOCK_ASSERTIONS_PASSED"),
            "offline mock case {case} failed: {}",
            decode_console(&output.stderr)
        );
        assert!(
            stdout.starts_with(&format!(r#"{{"state":"{expected}"}}"#)),
            "wrong receipt for offline mock case {case}"
        );
    }
}

#[test]
#[ignore = "explicit offline PowerShell syntax parser; never executes route/DNS scripts"]
fn route_scripts_parse_offline_without_executing_cmdlets() {
    let ipv6 = RouteIdentity {
        destination: IpAddr::V6(std::net::Ipv6Addr::new(0x2000, 0, 0, 0, 0, 0, 0, 0)),
        prefix: 3,
        interface: 1,
        next_hop: IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED),
    };
    for route in [route(9, 12), ipv6] {
        for action in [
            RouteAction::Ensure,
            RouteAction::Inspect,
            RouteAction::RemoveOwned,
        ] {
            let script = route_script(&route, action);
            let parser = "$tokens=$null; $parseErrors=$null; [System.Management.Automation.Language.Parser]::ParseInput($env:NEXTFO_TEST_PS_SCRIPT,[ref]$tokens,[ref]$parseErrors) | Out-Null; if ($parseErrors.Count -ne 0) { exit 1 }; exit 0";
            let status = Command::new("powershell")
                .args(ps_args(parser))
                .env("NEXTFO_TEST_PS_SCRIPT", script)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "synthetic route script must parse");
        }
    }
}
