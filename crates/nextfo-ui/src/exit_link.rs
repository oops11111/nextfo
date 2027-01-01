//! HTTPS exit subscriptions. Only synthetic DNS needs a user-context fetch.
//! Ordinary hostnames keep the existing service-side DNS and authorization checks.
use super::*;
use crate::copy::Key;
use nextfo_service::http::{is_global_ip, validate_subscription_url, FetchError};
use nextfo_service::protocol::{ExitContent, MAX_LINE_BYTES};
use std::net::IpAddr;

fn error(key: Key) -> Failure {
    Failure::Subscription(key)
}

fn clean(read: &DiagnosticRead) -> Result<(), Failure> {
    match read {
        DiagnosticRead::Detailed(r)
            if r.freshness == Freshness::Current
                && r.session == DiagnosticSession::Idle
                && r.guard == GuardObservation::Clean
                && !r.cleanup_pending =>
        {
            Ok(())
        }
        DiagnosticRead::Fallback {
            diagnostic_failure: ReadFailure::Transport(f),
            ..
        } if f.kind == FailureKind::Busy => Err(Failure::Busy),
        _ => Err(error(Key::ExitNeedsIdle)),
    }
}

fn prepare(
    url: SecretUrl,
    mut verify: impl FnMut() -> Result<(), Failure>,
    resolve: impl FnOnce(&str, u16) -> Result<Vec<IpAddr>, Failure>,
    ordinary_user: impl FnOnce() -> bool,
    fetch: impl FnOnce(&str, usize) -> Result<Vec<u8>, FetchError>,
) -> Result<Request, Failure> {
    let parts = validate_subscription_url(url.expose()).map_err(|_| error(Key::FrSubBadUrl))?;
    verify()?;
    let ips = resolve(&parts.host, parts.port)?;
    if ips.is_empty() {
        return Err(error(Key::FrontFetch));
    }
    if ips.iter().all(|ip| is_global_ip(*ip)) {
        return Ok(Request::ImportExits {
            path: None,
            url: Some(url),
        });
    }
    // Explicit HTTPS FQDN only. Never allow a synthetic literal, local hostname,
    // mixed DNS result, private IP or an elevated process through this branch.
    let host = parts.host.trim_end_matches('.');
    if parts.port != 443
        || !host.contains('.')
        || !host.split('.').all(|s| !s.is_empty())
        || !host
            .rsplit('.')
            .next()
            .is_some_and(|s| s.bytes().any(|b| b.is_ascii_alphabetic()))
        || !ips.iter().all(
            |ip| matches!(ip.to_canonical(),IpAddr::V4(v) if matches!(v.octets(),[198,18|19,_,_])),
        )
    {
        return Err(error(Key::ExitAddress));
    }
    if !ordinary_user() {
        return Err(error(Key::ExitUserOnly));
    }
    verify()?;
    let bytes = fetch(url.expose(), MAX_LINE_BYTES).map_err(|e| {
        error(match e {
            FetchError::TooLarge => Key::ExitTooBig,
            _ => Key::FrontFetch,
        })
    })?;
    if bytes.is_empty() {
        return Err(error(Key::ExitInvalid));
    }
    let text = String::from_utf8(bytes).map_err(|_| error(Key::ExitInvalid))?;
    let content = ExitContent::new(text).ok_or(error(Key::ExitTooBig))?;
    Ok(Request::ImportExitContent { content })
}

#[cfg(windows)]
pub(super) fn request(url: SecretUrl) -> Result<Request, Failure> {
    use std::net::ToSocketAddrs;
    prepare(
        url,
        || clean(&PipeBackend.diagnose()),
        |host, port| {
            (host, port)
                .to_socket_addrs()
                .map(|it| it.map(|a| a.ip()).collect())
                .map_err(|_| error(Key::FrontFetch))
        },
        nextfo_service::windows::pipe::ordinary_interactive_user,
        nextfo_service::windows::winhttp::get_exit_subscription,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn url() -> SecretUrl {
        SecretUrl("https://example.invalid/sub?token=fixture".into())
    }
    fn fake() -> IpAddr {
        "198.18.0.65".parse().unwrap()
    }
    #[test]
    fn only_synthetic_dns_uses_ordinary_user_fetch() {
        let mut checks = 0;
        let result = prepare(
            url(),
            || {
                checks += 1;
                Ok(())
            },
            |_, _| Ok(vec![fake()]),
            || true,
            |_, limit| {
                assert_eq!(limit, MAX_LINE_BYTES);
                Ok(b"proxies: []".to_vec())
            },
        )
        .unwrap();
        assert_eq!(checks, 2);
        assert!(matches!(result, Request::ImportExitContent { .. }));
        assert!(!format!("{result:?}").contains("proxies"));
        let public = prepare(
            url(),
            || Ok(()),
            |_, _| Ok(vec!["1.1.1.1".parse().unwrap()]),
            || panic!(),
            |_, _| panic!(),
        )
        .unwrap();
        assert!(matches!(
            public,
            Request::ImportExits {
                url: Some(_),
                path: None
            }
        ));
    }
    #[test]
    fn reject_before_fetch() {
        for ips in [
            vec![],
            vec!["127.0.0.1".parse().unwrap()],
            vec![fake(), "10.0.0.1".parse().unwrap()],
            vec![fake(), "1.1.1.1".parse().unwrap()],
        ] {
            assert!(prepare(url(), || Ok(()), |_, _| Ok(ips), || true, |_, _| panic!()).is_err());
        }
        for input in [
            "http://example.org",
            "https://198.18.1.2",
            "https://local",
            "https://example.org:8443",
            "https://localhost",
        ] {
            assert!(prepare(
                SecretUrl(input.into()),
                || Ok(()),
                |_, _| Ok(vec![fake()]),
                || true,
                |_, _| panic!()
            )
            .is_err());
        }
        assert!(prepare(
            url(),
            || Ok(()),
            |_, _| Ok(vec![fake()]),
            || false,
            |_, _| panic!()
        )
        .is_err());
        let mut calls = 0;
        assert_eq!(
            prepare(
                url(),
                || {
                    calls += 1;
                    if calls == 1 {
                        Ok(())
                    } else {
                        Err(Failure::Busy)
                    }
                },
                |_, _| Ok(vec![fake()]),
                || true,
                |_, _| panic!()
            ),
            Err(Failure::Busy)
        );
        assert!(clean(&unavailable_diagnostic()).is_err());
    }
    #[test]
    fn refuses_oversized_or_malformed_responses() {
        for body in [vec![], vec![255], vec![b'x'; MAX_LINE_BYTES]] {
            assert!(prepare(
                url(),
                || Ok(()),
                |_, _| Ok(vec![fake()]),
                || true,
                |_, _| Ok(body)
            )
            .is_err());
        }
    }
}
