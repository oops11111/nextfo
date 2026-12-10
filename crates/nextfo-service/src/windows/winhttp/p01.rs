//! Phase-B private test capability. No service/request can construct this type.
//! Phase C must separately bind the child/config/readiness and in-memory origin
//! to a fresh reviewed run. A live Child alone does not attest socket ownership.
use super::*;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener};
use std::process::Child;
use windows_sys::Win32::Security::Cryptography::{CertFreeCertificateContext, CERT_CONTEXT};

const HOST: &str = "p01-origin.invalid";
const PATH: &str = "/nextfo-p0-1";
const RESPONSE: &[u8] = b"nextfo-p0-1-ok\n";
const MAX_LEAF_BYTES: usize = 64 * 1024;
const BODY_CAP: usize = 4096;
const TLS_FLAGS: u32 = SECURITY_FLAG_IGNORE_UNKNOWN_CA;
use super::machine::{DiagnosticTrace, TraceError, TraceStage};

#[derive(Clone, Copy)]
struct CheckedProxyPort(SocketAddrV4);
impl CheckedProxyPort {
    // Both values must come from this test's owned config/readiness evidence,
    // not an operator URL, environment variable or proxy discovery.
    fn from_config_and_readiness(
        config: SocketAddr,
        observed: SocketAddr,
    ) -> Result<Self, FetchError> {
        if config != observed {
            return Err(FetchError::InvalidUrl);
        }
        Ok(Self(loopback(config)?))
    }
}
fn loopback(address: SocketAddr) -> Result<SocketAddrV4, FetchError> {
    match address {
        SocketAddr::V4(a) if *a.ip() == Ipv4Addr::LOCALHOST && a.port() >= 49152 => Ok(a),
        _ => Err(FetchError::InvalidUrl),
    }
}
struct OriginFixture<'a> {
    _listener: &'a TcpListener,
    address: SocketAddrV4,
    leaf: &'a [u8],
}
impl<'a> OriginFixture<'a> {
    // The Phase-C fixture must supply its own generated leaf, retained only in
    // memory, with HOST in its SAN and an effective validity interval. Neither
    // this constructor nor a pin bypasses WinHTTP's hostname/date checks.
    fn from_memory(
        listener: &'a TcpListener,
        generated_leaf: &'a [u8],
    ) -> Result<Self, FetchError> {
        let address = loopback(listener.local_addr().map_err(|_| FetchError::Network)?)?;
        if generated_leaf.is_empty() || generated_leaf.len() > MAX_LEAF_BYTES {
            return Err(FetchError::InvalidUrl);
        }
        Ok(Self {
            _listener: listener,
            address,
            leaf: generated_leaf,
        })
    }
}
pub(super) struct CaseInputs {
    proxy: SocketAddrV4,
    url: String,
    leaf: Box<[u8]>,
    diagnostic: Arc<DiagnosticTrace>,
}
impl CaseInputs {
    pub(super) fn proxy_wide(&self) -> Vec<u16> {
        wide(&self.proxy.to_string())
    }
    pub(super) fn leaf_pin(&self) -> Box<[u8]> {
        self.leaf.clone()
    }
    pub(super) fn diagnostic(&self) -> Arc<DiagnosticTrace> {
        self.diagnostic.clone()
    }
}
struct Case<'a> {
    child: &'a mut Child,
    _origin: &'a OriginFixture<'a>,
    inputs: CaseInputs,
}
fn prepare(
    owner_running: Result<bool, ()>,
    proxy: Option<SocketAddr>,
    origin: Option<SocketAddr>,
    leaf: &[u8],
    context: &OperationContext,
) -> Result<CaseInputs, FetchError> {
    context.remaining().map_err(|_| FetchError::Network)?;
    if context.is_cleanup() || owner_running != Ok(true) {
        return Err(FetchError::Network);
    }
    let proxy = loopback(proxy.ok_or(FetchError::InvalidUrl)?)?;
    let origin = loopback(origin.ok_or(FetchError::InvalidUrl)?)?;
    if proxy == origin || leaf.is_empty() || leaf.len() > MAX_LEAF_BYTES {
        return Err(FetchError::InvalidUrl);
    }
    Ok(CaseInputs {
        proxy,
        url: format!("https://{HOST}:{}{PATH}", origin.port()),
        leaf: leaf.into(),
        diagnostic: DiagnosticTrace::new(),
    })
}
impl<'a> Case<'a> {
    fn new(
        child: &'a mut Child,
        proxy: CheckedProxyPort,
        origin: &'a OriginFixture<'a>,
        context: &OperationContext,
    ) -> Result<Self, FetchError> {
        let running = child.try_wait().map(|exit| exit.is_none()).map_err(|_| ());
        let inputs = prepare(
            running,
            Some(proxy.0.into()),
            Some(origin.address.into()),
            origin.leaf,
            context,
        )?;
        Ok(Self {
            child,
            _origin: origin,
            inputs,
        })
    }
    pub(super) fn diagnostic_snapshot(&self) -> machine::TraceSnapshot {
        self.inputs.diagnostic.snapshot()
    }
}
// Private, cfg(test), no general URL/DER/address entry point. This is not a
// runnable Phase-C test: that stage still needs its separately reviewed fixture.
fn get(case: &mut Case<'_>, context: &OperationContext) -> Result<(), FetchError> {
    let diagnostic = case.inputs.diagnostic.clone();
    diagnostic.stage(TraceStage::Precondition);
    if context.remaining().is_err() {
        diagnostic.fail(TraceStage::Deadline, TraceError::Timeout);
        return Err(FetchError::Network);
    }
    if context.is_cleanup()
        || case
            .child
            .try_wait()
            .map_err(|_| FetchError::Network)?
            .is_some()
    {
        diagnostic.fail(TraceStage::Precondition, TraceError::Other);
        return Err(FetchError::Network);
    }
    let owner = Native::open_policy(
        &case.inputs.url,
        context,
        OpenPolicy::p01(&case.inputs),
        |phase, owner| {
            if phase == InitPhase::RequestReady {
                owner.set_no_redirect()?;
                diagnostic.stage(TraceStage::TlsOption);
                set_test_tls(owner.request, &Some(diagnostic.clone()))?;
            }
            Ok(())
        },
    )?;
    // Same production callback, async state machine, context and close/drain.
    let body = machine::execute(owner, context, &SystemClock, BODY_CAP)?;
    fixed_response_gate(&body, &diagnostic)?;
    diagnostic.stage(TraceStage::Complete);
    Ok(())
}
fn fixed_response_gate(body: &[u8], diagnostic: &Arc<DiagnosticTrace>) -> Result<(), FetchError> {
    if body != RESPONSE {
        diagnostic.fail(TraceStage::BodyMatch, TraceError::Other);
        return Err(FetchError::Network);
    }
    Ok(())
}
fn set_test_tls(
    request: *mut c_void,
    diagnostic: &Option<Arc<DiagnosticTrace>>,
) -> Result<(), FetchError> {
    // Only this exact synthetic request: never CN/date/wrong-usage bypass,
    // never a session/global root or production caller exception.
    let flags = TLS_FLAGS;
    let ok = unsafe {
        WinHttpSetOption(
            request,
            WINHTTP_OPTION_SECURITY_FLAGS,
            (&flags as *const u32).cast(),
            size_of_val(&flags) as u32,
        )
    };
    if ok == 0 {
        let error = unsafe { GetLastError() };
        if let Some(trace) = diagnostic {
            trace.observe_api_failure(TraceStage::TlsOption, error);
        }
        return Err(FetchError::Network);
    }
    Ok(())
}
fn leaf_gate(
    expected: &[u8],
    observed: Result<&[u8], FetchError>,
    diagnostic: &Option<Arc<DiagnosticTrace>>,
) -> Result<(), FetchError> {
    let observed = match observed {
        Ok(observed) => observed,
        Err(error) => {
            if let Some(trace) = diagnostic {
                trace.fail(TraceStage::LeafQuery, TraceError::Unknown);
            }
            return Err(error);
        }
    };
    if expected.is_empty() || expected.len() > MAX_LEAF_BYTES || expected != observed {
        if let Some(trace) = diagnostic {
            trace.fail(TraceStage::LeafPin, TraceError::Secure);
        }
        return Err(FetchError::Network);
    }
    Ok(())
}
pub(super) fn verify_native_leaf(
    request: *mut c_void,
    expected: &[u8],
    diagnostic: &Option<Arc<DiagnosticTrace>>,
) -> Result<(), FetchError> {
    if let Some(trace) = diagnostic {
        trace.stage(TraceStage::LeafQuery);
    }
    let mut context: *mut CERT_CONTEXT = null_mut();
    let mut length = size_of_val(&context) as u32;
    let ok = unsafe {
        WinHttpQueryOption(
            request,
            WINHTTP_OPTION_SERVER_CERT_CONTEXT,
            (&mut context as *mut *mut CERT_CONTEXT).cast(),
            &mut length,
        )
    };
    if ok == 0 {
        let error = unsafe { GetLastError() };
        if let Some(trace) = diagnostic {
            trace.observe_api_failure(TraceStage::LeafQuery, error);
        }
        return Err(FetchError::Network);
    }
    if context.is_null() {
        if let Some(trace) = diagnostic {
            trace.fail(TraceStage::LeafQuery, TraceError::MalformedCallback);
        }
        return Err(FetchError::Network);
    }
    struct Certificate(*mut CERT_CONTEXT);
    impl Drop for Certificate {
        fn drop(&mut self) {
            unsafe {
                CertFreeCertificateContext(self.0);
            }
        }
    }
    let certificate = Certificate(context);
    if length as usize != size_of_val(&context) {
        if let Some(trace) = diagnostic {
            trace.fail(TraceStage::LeafQuery, TraceError::MalformedCallback);
        }
        return Err(FetchError::Network);
    }
    let certificate = unsafe { &*certificate.0 };
    if certificate.pbCertEncoded.is_null()
        || certificate.cbCertEncoded == 0
        || certificate.cbCertEncoded as usize > MAX_LEAF_BYTES
    {
        if let Some(trace) = diagnostic {
            trace.fail(TraceStage::LeafQuery, TraceError::MalformedCallback);
        }
        return Err(FetchError::Network);
    }
    // Queried after Receive but before status acceptance / any body read.
    let der = unsafe {
        std::slice::from_raw_parts(
            certificate.pbCertEncoded,
            certificate.cbCertEncoded as usize,
        )
    };
    leaf_gate(expected, Ok(der), diagnostic)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn context() -> OperationContext {
        OperationContext::with_budget(Duration::from_secs(1), Arc::new(|| false))
    }
    fn address(port: u16) -> SocketAddr {
        (Ipv4Addr::LOCALHOST, port).into()
    }
    fn valid() -> CaseInputs {
        prepare(
            Ok(true),
            Some(address(52000)),
            Some(address(52001)),
            b"synthetic-leaf",
            &context(),
        )
        .unwrap()
    }
    #[test]
    fn production_policy_stays_no_proxy_without_tls_override() {
        let policy = OpenPolicy::no_proxy();
        assert_eq!(policy.access_type, WINHTTP_ACCESS_TYPE_NO_PROXY);
        assert!(policy.proxy.is_none());
        assert!(policy.synthetic_leaf.is_none());
    }
    #[test]
    fn named_policy_and_fixed_request_are_sealed_and_pin_is_copied() {
        let mut leaf = b"synthetic-leaf".to_vec();
        let inputs = prepare(
            Ok(true),
            Some(address(52000)),
            Some(address(52001)),
            &leaf,
            &context(),
        )
        .unwrap();
        leaf[0] ^= 1;
        let policy = OpenPolicy::p01(&inputs);
        assert_eq!(policy.access_type, WINHTTP_ACCESS_TYPE_NAMED_PROXY);
        assert_eq!(policy.proxy, Some(wide(&address(52000).to_string())));
        assert_eq!(
            policy.synthetic_leaf.as_deref(),
            Some(b"synthetic-leaf".as_slice())
        );
        let parts = parse_url(&inputs.url).unwrap();
        assert!(parts.secure);
        assert_eq!(parts.host, HOST);
        assert_eq!(parts.path, PATH);
        assert_eq!(parts.port, 52001);
    }
    #[test]
    fn missing_owner_unknown_or_exited_owner_is_rejected() {
        for owner in [Err(()), Ok(false)] {
            assert!(prepare(
                owner,
                Some(address(52000)),
                Some(address(52001)),
                b"x",
                &context()
            )
            .is_err());
        }
    }
    #[test]
    fn missing_endpoint_or_same_endpoint_is_rejected() {
        for (p, o) in [
            (None, Some(address(52001))),
            (Some(address(52000)), None),
            (Some(address(52000)), Some(address(52000))),
        ] {
            assert!(prepare(Ok(true), p, o, b"x", &context()).is_err());
        }
    }
    #[test]
    fn non_loopback_ipv6_zero_and_low_ports_are_rejected_before_native() {
        for a in [
            "0.0.0.0:52000",
            "192.0.2.1:52000",
            "127.0.0.2:52000",
            "[::1]:52000",
            "127.0.0.1:0",
            "127.0.0.1:17890",
        ] {
            let a = a.parse().unwrap();
            assert!(prepare(Ok(true), Some(a), Some(address(52001)), b"x", &context()).is_err());
            assert!(prepare(Ok(true), Some(address(52001)), Some(a), b"x", &context()).is_err());
        }
    }
    #[test]
    fn checked_config_and_readiness_must_match() {
        assert!(
            CheckedProxyPort::from_config_and_readiness(address(52000), address(52000)).is_ok()
        );
        assert!(
            CheckedProxyPort::from_config_and_readiness(address(52000), address(52001)).is_err()
        );
    }
    #[test]
    fn empty_or_oversized_leaf_is_rejected() {
        for leaf in [vec![], vec![0; MAX_LEAF_BYTES + 1]] {
            assert!(prepare(
                Ok(true),
                Some(address(52000)),
                Some(address(52001)),
                &leaf,
                &context()
            )
            .is_err());
        }
    }
    #[test]
    fn cancelled_expired_and_cleanup_contexts_are_rejected() {
        for c in [
            OperationContext::with_budget(Duration::ZERO, Arc::new(|| false)),
            OperationContext::with_budget(Duration::from_secs(1), Arc::new(|| true)),
            OperationContext::cleanup(),
        ] {
            assert!(prepare(
                Ok(true),
                Some(address(52000)),
                Some(address(52001)),
                b"x",
                &c
            )
            .is_err());
        }
    }
    #[test]
    fn exact_leaf_is_required_before_fake_response_consumption() {
        let inputs = valid();
        for observed in [
            Ok(b"different-leaf".as_slice()),
            Ok(b"".as_slice()),
            Err(FetchError::Network),
        ] {
            let mut consumed = false;
            if leaf_gate(&inputs.leaf, observed, &None).is_ok() {
                consumed = true;
            }
            assert!(!consumed);
        }
        assert_eq!(leaf_gate(&inputs.leaf, Ok(&inputs.leaf), &None), Ok(()));
    }
    #[test]
    fn trace_gates_distinguish_wrong_leaf_pin_from_wrong_fixed_body() {
        let diagnostic = DiagnosticTrace::new();
        assert_eq!(
            leaf_gate(
                b"expected-leaf",
                Ok(b"different-leaf"),
                &Some(diagnostic.clone())
            ),
            Err(FetchError::Network)
        );
        assert_eq!(
            diagnostic.snapshot().first_failure.unwrap().stage,
            TraceStage::LeafPin
        );

        let diagnostic = DiagnosticTrace::new();
        assert_eq!(
            fixed_response_gate(b"different-body", &diagnostic),
            Err(FetchError::Network)
        );
        assert_eq!(
            diagnostic.snapshot().first_failure.unwrap().stage,
            TraceStage::BodyMatch
        );
    }
    #[test]
    fn test_tls_flags_ignore_only_unknown_ca() {
        assert_eq!(TLS_FLAGS, SECURITY_FLAG_IGNORE_UNKNOWN_CA);
        assert_eq!(
            TLS_FLAGS
                & (SECURITY_FLAG_IGNORE_CERT_CN_INVALID
                    | SECURITY_FLAG_IGNORE_CERT_DATE_INVALID
                    | SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE),
            0
        );
    }
    #[test]
    fn native_fixture_entry_is_typechecked_but_never_called() {
        // No Child spawn, socket bind, WinHTTP or certificate API is executed.
        let _ = OriginFixture::from_memory;
        let _ = Case::new;
        let _ = get;
    }
}

mod phase_c;
