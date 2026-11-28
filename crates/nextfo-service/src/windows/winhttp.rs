//! WinHTTP GET for the service (M5 PR-e2): the subscription fetch and the
//! egress probe. No default test calls it (CI must not reach the network);
//! the live checks are `#[ignore]`.
//!
//! - `WINHTTP_ACCESS_TYPE_NO_PROXY`: no system / user proxy, the routing
//!   table decides (the tunnel while a session runs). No WFP permit is
//!   opened for it.
//! - Cookies and server authentication are disabled; redirects follow the
//!   WinHTTP default (never https → http).
//! - Status 200 only; the body is capped at `max_bytes`.
//! - Errors are [`FetchError`] values: never the URL, host, or body.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_DISABLE_AUTHENTICATION,
    WINHTTP_DISABLE_COOKIES, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

use crate::http::{parse_url, FetchError};

/// Resolve / connect / send / receive timeouts (ms).
const TIMEOUTS_MS: [i32; 4] = [10_000, 10_000, 10_000, 15_000];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a handle returned by WinHttpOpen / Connect / OpenRequest,
            // closed exactly once.
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn check(h: *mut c_void) -> Result<Handle, FetchError> {
    if h.is_null() {
        Err(FetchError::Network)
    } else {
        Ok(Handle(h))
    }
}

/// GET `url` (http or https), status 200 only, at most `max_bytes`.
pub fn get(url: &str, max_bytes: usize) -> Result<Vec<u8>, FetchError> {
    let parts = parse_url(url)?;
    let agent = wide(concat!("Nextfo/", env!("CARGO_PKG_VERSION")));
    // SAFETY: every pointer passed below is either null (documented as
    // allowed) or points to a NUL-terminated UTF-16 buffer / plain value
    // that outlives the call; handles are owned by `Handle` guards.
    unsafe {
        let session = check(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            0,
        ))?;
        let [r, c, s, rcv] = TIMEOUTS_MS;
        if WinHttpSetTimeouts(session.0, r, c, s, rcv) == 0 {
            return Err(FetchError::Network);
        }
        let host = wide(&parts.host);
        let connect = check(WinHttpConnect(session.0, host.as_ptr(), parts.port, 0))?;
        let verb = wide("GET");
        let path = wide(&parts.path);
        let flags = if parts.secure { WINHTTP_FLAG_SECURE } else { 0 };
        let request = check(WinHttpOpenRequest(
            connect.0,
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            flags,
        ))?;
        let disable: u32 = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        if WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&disable as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        ) == 0
        {
            return Err(FetchError::Network);
        }
        if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(FetchError::Network);
        }
        let mut status: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut len,
            null_mut(),
        ) == 0
        {
            return Err(FetchError::Network);
        }
        if status != 200 {
            return Err(FetchError::HttpStatus(u16::try_from(status).unwrap_or(0)));
        }
        let mut body = Vec::new();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let mut read: u32 = 0;
            if WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut read,
            ) == 0
            {
                return Err(FetchError::Network);
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
            if body.len() > max_bytes {
                return Err(FetchError::TooLarge);
            }
        }
        drop(request);
        drop(connect);
        drop(session);
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
