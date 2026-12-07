//! Async NO_PROXY GET. Only the worker issues APIs; callbacks publish fixed
//! events. Request close is drained before buffers, token or parents retire.
use super::winhttp_async::{self as machine, Completion, Engine, Operation, State, READ_CAPACITY};
use crate::http::{parse_url, FetchError};
use nextfo_core::operation::{OperationContext, SystemClock};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Networking::WinHttp::*;

#[cfg(test)]
mod p01;

struct OpenPolicy {
    access_type: u32,
    proxy: Option<Vec<u16>>,
    #[cfg(test)]
    synthetic_leaf: Option<Box<[u8]>>,
}
impl OpenPolicy {
    fn no_proxy() -> Self {
        Self {
            access_type: WINHTTP_ACCESS_TYPE_NO_PROXY,
            proxy: None,
            #[cfg(test)]
            synthetic_leaf: None,
        }
    }
    #[cfg(test)]
    fn p01(case: &p01::CaseInputs) -> Self {
        Self {
            access_type: WINHTTP_ACCESS_TYPE_NAMED_PROXY,
            proxy: Some(case.proxy_wide()),
            synthetic_leaf: Some(case.leaf_pin()),
        }
    }
}

const TIMEOUTS_MS: [i32; 4] = [10_000, 10_000, 10_000, 15_000];
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

unsafe extern "system" fn callback(
    _handle: *mut c_void,
    token: usize,
    status: u32,
    information: *mut c_void,
    length: u32,
) {
    let Some(state) = machine::lookup(token) else {
        return;
    };
    // No native API, formatting, payload copying or recursive reads here.
    // A paused callback owns this Arc even if HANDLE_CLOSING retires its token.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let event = match status {
            WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => Completion::Sent,
            WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Completion::Headers,
            WINHTTP_CALLBACK_STATUS_READ_COMPLETE => {
                if length as usize > READ_CAPACITY
                    || (length != 0 && information != state.buffer_ptr().cast())
                {
                    Completion::Failed
                } else {
                    Completion::Read(length as usize)
                }
            }
            WINHTTP_CALLBACK_STATUS_REQUEST_ERROR | WINHTTP_CALLBACK_STATUS_SECURE_FAILURE => {
                Completion::Failed
            }
            WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING => Completion::Closing,
            _ => return,
        };
        // SAFETY: native completion notification, validated read shape; the
        // state additionally waits for the issuing API's return before use.
        unsafe {
            state.notify(event);
        }
    }));
    if result.is_err() {
        unsafe {
            state.notify(Completion::Failed);
        }
    }
}

struct Native {
    state: Arc<State>,
    token: usize,
    session: *mut c_void,
    connect: *mut c_void,
    request: *mut c_void,
    callback_registered: bool,
    issued: bool,
    close_attempted: bool,
    retired: bool,
    #[cfg(test)]
    synthetic_leaf: Option<Box<[u8]>>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum InitPhase {
    RequestReady,
    ContextReady,
    Registered,
}
impl Native {
    /// Never follow redirects (S-12): a subscription fetch or egress
    /// probe must stay on the URL it was given. WinHTTP's default policy
    /// follows redirects to arbitrary hosts; the production path
    /// previously left it unset. A 3xx answer now surfaces as
    /// `FetchError::HttpStatus` instead of being followed: a provider
    /// that redirects must be given its final URL.
    ///
    /// Certificate revocation is deliberately NOT configured here: the
    /// correct `WINHTTP_OPTION_SECURITY_FLAGS` use of
    /// `WINHTTP_ENABLE_SSL_REVOCATION` was not established from the
    /// pinned windows-sys source, so this fix stays Partial on that
    /// half (see REPORT.md).
    fn set_no_redirect(&self) -> Result<(), FetchError> {
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        // SAFETY: valid request handle; the policy is a plain u32 value.
        let result = unsafe {
            WinHttpSetOption(
                self.request,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&policy as *const u32).cast(),
                std::mem::size_of_val(&policy) as u32,
            )
        };
        if result == 0 {
            return Err(FetchError::Network);
        }
        Ok(())
    }

    fn open(url: &str, context: &OperationContext) -> Result<Self, FetchError> {
        Self::open_with_hook(url, context, |phase, owner| {
            if phase == InitPhase::RequestReady {
                owner.set_no_redirect()?;
            }
            Ok(())
        })
    }
    fn open_with_hook(
        url: &str,
        context: &OperationContext,
        hook: impl FnMut(InitPhase, &Self) -> Result<(), FetchError>,
    ) -> Result<Self, FetchError> {
        Self::open_policy(url, context, OpenPolicy::no_proxy(), hook)
    }
    fn open_policy(
        url: &str,
        context: &OperationContext,
        policy: OpenPolicy,
        mut hook: impl FnMut(InitPhase, &Self) -> Result<(), FetchError>,
    ) -> Result<Self, FetchError> {
        let parts = parse_url(url)?;
        let remaining = context.remaining().map_err(|_| FetchError::Network)?;
        let state = State::new();
        let token = machine::register(state.clone())?;
        // Own initialization failures too; no issued request can outlive this.
        let mut owner = Self {
            state,
            token,
            session: null_mut(),
            connect: null_mut(),
            request: null_mut(),
            callback_registered: false,
            issued: false,
            close_attempted: false,
            retired: false,
            #[cfg(test)]
            synthetic_leaf: policy.synthetic_leaf,
        };
        unsafe {
            owner.session = WinHttpOpen(
                wide(concat!("Nextfo/", env!("CARGO_PKG_VERSION"))).as_ptr(),
                policy.access_type,
                policy.proxy.as_ref().map_or(null(), |value| value.as_ptr()),
                null(),
                WINHTTP_FLAG_ASYNC,
            );
            if owner.session.is_null() {
                return Err(FetchError::Network);
            }
            let cap = remaining.as_millis().clamp(1, i32::MAX as u128) as i32;
            let [r, c, s, recv] = TIMEOUTS_MS.map(|n| n.min(cap));
            if WinHttpSetTimeouts(owner.session, r, c, s, recv) == 0 {
                return Err(FetchError::Network);
            }
            owner.connect =
                WinHttpConnect(owner.session, wide(&parts.host).as_ptr(), parts.port, 0);
            if owner.connect.is_null() {
                return Err(FetchError::Network);
            }
            owner.request = WinHttpOpenRequest(
                owner.connect,
                wide("GET").as_ptr(),
                wide(&parts.path).as_ptr(),
                null(),
                null(),
                null(),
                if parts.secure { WINHTTP_FLAG_SECURE } else { 0 },
            );
            if owner.request.is_null() {
                return Err(FetchError::Network);
            }
            hook(InitPhase::RequestReady, &owner)?;
            let disabled: u32 = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
            if WinHttpSetOption(
                owner.request,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&disabled as *const u32).cast(),
                size_of_val(&disabled) as u32,
            ) == 0
            {
                return Err(FetchError::Network);
            }
            if WinHttpSetOption(
                owner.request,
                WINHTTP_OPTION_CONTEXT_VALUE,
                (&owner.token as *const usize).cast(),
                size_of_val(&owner.token) as u32,
            ) == 0
            {
                return Err(FetchError::Network);
            }
            hook(InitPhase::ContextReady, &owner)?;
            let flags = WINHTTP_CALLBACK_FLAG_SENDREQUEST_COMPLETE
                | WINHTTP_CALLBACK_FLAG_HEADERS_AVAILABLE
                | WINHTTP_CALLBACK_FLAG_READ_COMPLETE
                | WINHTTP_CALLBACK_FLAG_REQUEST_ERROR
                | WINHTTP_CALLBACK_FLAG_SECURE_FAILURE
                | WINHTTP_CALLBACK_STATUS_HANDLE_CREATED
                | WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING;
            let previous = WinHttpSetStatusCallback(owner.request, Some(callback), flags, 0);
            if previous.is_some_and(|function| function as usize == usize::MAX) {
                return Err(FetchError::Network);
            }
            owner.callback_registered = true;
            hook(InitPhase::Registered, &owner)?;
        }
        context.remaining().map_err(|_| FetchError::Network)?;
        Ok(owner)
    }
}
impl Engine for Native {
    fn state(&self) -> Arc<State> {
        self.state.clone()
    }
    fn issue(&mut self, operation: Operation) -> Result<(), FetchError> {
        if !self.callback_registered || self.close_attempted {
            return Err(FetchError::Network);
        }
        self.issued = true;
        // SAFETY: input strings were copied at setup, output bytes reside in
        // Arc<State>'s UnsafeCell and survive completion/HANDLE_CLOSING. Async
        // ReadData's count is NULL; TRUE still requires its callback.
        let ok = unsafe {
            match operation {
                Operation::Send => {
                    WinHttpSendRequest(self.request, null(), 0, null(), 0, 0, self.token)
                }
                Operation::Receive => WinHttpReceiveResponse(self.request, null_mut()),
                Operation::Read => WinHttpReadData(
                    self.request,
                    self.state.buffer_ptr().cast(),
                    READ_CAPACITY as u32,
                    null_mut(),
                ),
            }
        };
        if ok == 0 {
            Err(FetchError::Network)
        } else {
            Ok(())
        }
    }
    fn status(&mut self) -> Result<u16, FetchError> {
        #[cfg(test)]
        if let Some(pin) = self.synthetic_leaf.as_deref() {
            p01::verify_native_leaf(self.request, pin)?;
        }
        let mut status = 0u32;
        let mut length = size_of_val(&status) as u32;
        // QueryHeaders is synchronous, including for an asynchronous session.
        if unsafe {
            WinHttpQueryHeaders(
                self.request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status as *mut u32).cast(),
                &mut length,
                null_mut(),
            )
        } == 0
        {
            return Err(FetchError::Network);
        }
        Ok(u16::try_from(status).unwrap_or(0))
    }
    fn wait(&mut self, duration: Duration) {
        self.state.wait(duration);
    }
    fn close_once(&mut self) {
        if self.close_attempted {
            return;
        }
        self.close_attempted = true;
        if self.request.is_null() {
            debug_assert!(!self.issued);
            unsafe {
                self.state.notify(Completion::Closing);
            }
        } else {
            // Sole worker: the issuing API has already returned. Closing the
            // request, not its parent, cancels any remaining async operation.
            let closed = unsafe { WinHttpCloseHandle(self.request) } != 0;
            if closed && !self.callback_registered {
                debug_assert!(!self.issued);
                // No async API/buffer/callback was installed in this init path.
                unsafe {
                    self.state.notify(Completion::Closing);
                }
            }
        }
    }
    fn expects_closing(&self) -> bool {
        true
    }
    fn retired(&self) -> bool {
        self.retired
    }
    fn retire(&mut self) {
        machine::unregister(self.token);
        self.request = null_mut();
        // Bounded close retries (S-3): a handle whose close never
        // succeeds must not hang the worker forever. After the budget the
        // handle is abandoned (leaked, never reused) and the engine is
        // marked retired; the SCM stop path then proceeds to route/DNS
        // restore instead of staying in StopPending behind a wedged close.
        const MAX_CLOSE_ATTEMPTS: usize = 100;
        unsafe {
            if !self.connect.is_null() {
                for _ in 0..MAX_CLOSE_ATTEMPTS {
                    if WinHttpCloseHandle(self.connect) != 0 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                self.connect = null_mut();
            }
            if !self.session.is_null() {
                for _ in 0..MAX_CLOSE_ATTEMPTS {
                    if WinHttpCloseHandle(self.session) != 0 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                self.session = null_mut();
            }
        }
        self.retired = true;
    }
}
impl Drop for Native {
    fn drop(&mut self) {
        machine::close_and_drain(self);
    }
}

pub fn get(url: &str, max_bytes: usize) -> Result<Vec<u8>, FetchError> {
    get_with_context(url, max_bytes, &OperationContext::setup(Arc::new(|| false)))
}
pub fn get_with_context(
    url: &str,
    max_bytes: usize,
    context: &OperationContext,
) -> Result<Vec<u8>, FetchError> {
    machine::execute(
        Native::open(url, context)?,
        context,
        &SystemClock,
        max_bytes,
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const SUBSCRIPTION_ACK: &str = "fixed-public-corpus-temp-only-v1";

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum SubscriptionCorpus {
        Anytls,
        Broken,
    }
    impl SubscriptionCorpus {
        pub(crate) fn url(self) -> &'static str {
            match self {
                Self::Anytls => "https://raw.githubusercontent.com/oops11111/nextfo/60b1bb190323ea6d1043855bba9e8c96af1c128a/fixtures/sub/clash-anytls-fronts.yaml",
                Self::Broken => "https://raw.githubusercontent.com/oops11111/nextfo/60b1bb190323ea6d1043855bba9e8c96af1c128a/fixtures/sub/broken.yaml",
            }
        }
        pub(crate) fn from_url(url: &str) -> Result<Self, FetchError> {
            [Self::Anytls, Self::Broken]
                .into_iter()
                .find(|corpus| corpus.url() == url)
                .ok_or(FetchError::InvalidUrl)
        }
    }

    // No arbitrary URL entry; caller and bridge both require explicit acknowledgment.
    pub(crate) fn subscription_get_no_redirect(
        corpus: SubscriptionCorpus,
        acknowledgment: &str,
        max_bytes: usize,
        context: &OperationContext,
    ) -> Result<Vec<u8>, FetchError> {
        if acknowledgment != SUBSCRIPTION_ACK
            || max_bytes != crate::fs_trust::MAX_CLIENT_FILE_BYTES as usize
        {
            return Err(FetchError::InvalidUrl);
        }
        let owner = Native::open_with_hook(corpus.url(), context, |phase, owner| {
            if phase == InitPhase::RequestReady {
                // Same shared helper as the production open path.
                owner.set_no_redirect()?;
            }
            Ok(())
        })?;
        let token = owner.token;
        let result = machine::execute(owner, context, &SystemClock, max_bytes);
        // Only our token: other tests may own unrelated requests concurrently.
        if machine::lookup(token).is_some() {
            return Err(FetchError::Network);
        }
        result
    }

    #[test]
    fn actual_callback_rejects_invalid_read_shapes_and_secure_failures() {
        for mode in ["count", "pointer", "secure", "request"] {
            let state = State::prepared_for_callback_test(Operation::Read);
            let token = machine::register(state.clone()).unwrap();
            let (status, pointer, length) = match mode {
                "count" => (
                    WINHTTP_CALLBACK_STATUS_READ_COMPLETE,
                    state.buffer_ptr().cast(),
                    (READ_CAPACITY + 1) as u32,
                ),
                "pointer" => (
                    WINHTTP_CALLBACK_STATUS_READ_COMPLETE,
                    std::ptr::dangling_mut::<u8>().cast(),
                    1,
                ),
                "secure" => (WINHTTP_CALLBACK_STATUS_SECURE_FAILURE, null_mut(), 0),
                _ => (WINHTTP_CALLBACK_STATUS_REQUEST_ERROR, null_mut(), 0),
            };
            // Actual extern callback entry; no native request or network.
            unsafe {
                callback(null_mut(), token, status, pointer, length);
            }
            assert_eq!(
                state.callback_result_for_test(),
                Some(Err(FetchError::Network))
            );
            machine::unregister(token);
        }
        let state = State::prepared_for_callback_test(Operation::Read);
        let token = machine::register(state.clone()).unwrap();
        unsafe {
            callback(
                null_mut(),
                token,
                WINHTTP_CALLBACK_STATUS_READ_COMPLETE,
                null_mut(),
                0,
            );
        }
        assert_eq!(
            state.callback_result_for_test(),
            Some(Ok(Completion::Read(0)))
        );
        machine::unregister(token);
    }

    #[test]
    #[ignore = "explicit unsent WinHTTP request create/close only; never SendRequest"]
    fn native_unsent_request_closes_and_retires_callback_context() {
        let context = OperationContext::setup(Arc::new(|| false));
        let mut owner = Native::open("https://request.invalid/", &context).unwrap();
        assert!(!owner.issued);
        let token = owner.token;
        let weak = Arc::downgrade(&owner.state);
        machine::close_and_drain(&mut owner);
        assert!(owner.state.closed());
        assert!(machine::lookup(token).is_none());
        drop(owner);
        let until = std::time::Instant::now() + Duration::from_secs(2);
        while weak.upgrade().is_some() && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        assert!(weak.upgrade().is_none());

        for target in [
            InitPhase::RequestReady,
            InitPhase::ContextReady,
            InitPhase::Registered,
        ] {
            for unwind in [false, true] {
                let mut token = 0;
                let mut weak = None;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    Native::open_with_hook("https://request.invalid/", &context, |phase, owner| {
                        if phase == target {
                            assert!(!owner.issued);
                            token = owner.token;
                            weak = Some(Arc::downgrade(&owner.state));
                            assert!(!unwind, "synthetic initialization unwind");
                            return Err(FetchError::Network);
                        }
                        Ok(())
                    })
                }));
                if unwind {
                    assert!(result.is_err());
                } else {
                    assert!(matches!(result, Ok(Err(FetchError::Network))));
                }
                assert_ne!(token, 0);
                assert!(machine::lookup(token).is_none());
                let weak = weak.unwrap();
                let until = std::time::Instant::now() + Duration::from_secs(2);
                while weak.upgrade().is_some() && std::time::Instant::now() < until {
                    std::thread::yield_now();
                }
                assert!(weak.upgrade().is_none());
            }
        }
    }

    // Never run in CI (no network there). Live only, on a machine where a
    // request is allowed: set NEXTFO_LIVE_HTTP_URL to an https URL that
    // answers 200, then
    // `cargo test -p nextfo-service winhttp -- --ignored`.
    #[test]
    #[ignore = "reaches the network; live only"]
    fn live_get_answers_200() {
        let url = std::env::var("NEXTFO_LIVE_HTTP_URL").expect("set NEXTFO_LIVE_HTTP_URL");
        let body = get(&url, 1 << 20).expect("GET");
        assert!(!body.is_empty());
    }

    #[test]
    fn invalid_urls_fail_before_any_request() {
        assert_eq!(get("ftp://example.com/", 10), Err(FetchError::InvalidUrl));
        assert_eq!(
            get("https://user@example.com/", 10),
            Err(FetchError::InvalidUrl)
        );
    }
}
