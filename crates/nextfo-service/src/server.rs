//! Line framing for the service side, over any `BufRead` / `Write`. The
//! Windows pipe glue and the in-memory tests both use [`serve_connection`].

use std::io::{self, BufRead, Read, Write};
use std::sync::Mutex;

use crate::core::{Connection, GuardBackend, ServiceCore, SessionBackend};
use crate::protocol::{decode_request, encode_response, Decoded, ResponseLine, MAX_LINE_BYTES};

/// One read from [`read_line_limited`].
#[derive(Debug, PartialEq, Eq)]
pub enum LineRead {
    /// End of stream, nothing read.
    Eof,
    /// A line (the newline, if any, is still in the buffer).
    Line,
    /// More than [`MAX_LINE_BYTES`] without a newline.
    TooLong,
}

/// Reads one line into `buf` (cleared first), never buffering more than
/// [`MAX_LINE_BYTES`] + 2 bytes.
pub fn read_line_limited<R: BufRead>(reader: &mut R, buf: &mut Vec<u8>) -> io::Result<LineRead> {
    buf.clear();
    let limit = (MAX_LINE_BYTES + 2) as u64;
    let n = reader.by_ref().take(limit).read_until(b'\n', buf)?;
    if n == 0 {
        return Ok(LineRead::Eof);
    }
    if buf.ends_with(b"\n") || (buf.len() as u64) < limit {
        Ok(LineRead::Line)
    } else {
        Ok(LineRead::TooLong)
    }
}

fn send<W: Write>(writer: &mut W, line: &ResponseLine) -> io::Result<()> {
    writer.write_all(encode_response(line).as_bytes())?;
    writer.flush()
}

/// Serves one client until it disconnects or a reply asks to close. The core
/// lock is held only while a request is handled, never while waiting for
/// input, so a service stop can always reach [`ServiceCore::on_stop`].
pub fn serve_connection<R, W, G, S>(
    core: &Mutex<ServiceCore<G, S>>,
    mut reader: R,
    mut writer: W,
) -> io::Result<()>
where
    R: BufRead,
    W: Write,
    G: GuardBackend,
    S: SessionBackend,
{
    let mut conn = Connection::new();
    let mut buf = Vec::new();
    loop {
        match read_line_limited(&mut reader, &mut buf)? {
            LineRead::Eof => return Ok(()),
            LineRead::TooLong => {
                let d = decode_request(&buf);
                if let Decoded::Reject { id, error, .. } = d {
                    send(&mut writer, &ResponseLine::err(id, error))?;
                }
                return Ok(());
            }
            LineRead::Line => {}
        }
        if buf.iter().all(|b| b.is_ascii_whitespace()) {
            continue;
        }
        let (line, close) = match decode_request(&buf) {
            Decoded::Reject { id, error, close } => (ResponseLine::err(id, error), close),
            Decoded::Request(req) => {
                let mut guard = core.lock().unwrap_or_else(|p| p.into_inner());
                let reply = guard.handle(&mut conn, req);
                (reply.line, reply.close)
            }
        };
        send(&mut writer, &line)?;
        if close {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::fakes::{FakeGuard, FakeSession};
    use crate::protocol::{
        decode_response, encode_request, ErrorCode, Request, RequestLine, Response,
        PROTOCOL_VERSION, UNLOCK_CONFIRM,
    };
    use std::io::Cursor;

    fn core() -> Mutex<ServiceCore<FakeGuard, FakeSession>> {
        Mutex::new(ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            FakeSession::default(),
        ))
    }

    fn run(core: &Mutex<ServiceCore<FakeGuard, FakeSession>>, input: &[u8]) -> Vec<ResponseLine> {
        let mut out = Vec::new();
        serve_connection(core, Cursor::new(input.to_vec()), &mut out).unwrap();
        out.split(|b| *b == b'\n')
            .filter(|l| !l.is_empty())
            .map(|l| decode_response(l).unwrap())
            .collect()
    }

    fn hello_line() -> String {
        encode_request(&RequestLine::new(
            1,
            Request::Hello {
                version: PROTOCOL_VERSION,
                client: "t".into(),
            },
        ))
    }

    #[test]
    fn serves_a_session_of_lines() {
        let c = core();
        let mut input = hello_line();
        input.push('\n'); // blank lines are skipped
        input += &encode_request(&RequestLine::new(2, Request::Status));
        input += "{\"v\":1,\"id\":3,\"request\":{\"type\":\"unlock\"}}\n";
        input += &encode_request(&RequestLine::new(
            4,
            Request::Unlock {
                confirm: UNLOCK_CONFIRM.into(),
            },
        ));
        let out = run(&c, input.as_bytes());
        assert_eq!(out.len(), 4);
        assert_eq!(out.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert!(matches!(out[0].result, Some(Response::Hello { .. })));
        assert!(matches!(out[1].result, Some(Response::Status { .. })));
        assert_eq!(
            out[2].error.as_ref().unwrap().code,
            ErrorCode::ConfirmRequired
        );
        assert!(matches!(out[3].result, Some(Response::Unlocked { .. })));
        assert_eq!(c.lock().unwrap().guard().unlock_calls, 1);
    }

    #[test]
    fn version_mismatch_closes_the_connection() {
        let c = core();
        let mut input = "{\"v\":2,\"id\":1,\"request\":{\"type\":\"status\"}}\n".to_string();
        input += &hello_line();
        let out = run(&c, input.as_bytes());
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].error.as_ref().unwrap().code,
            ErrorCode::VersionMismatch
        );
    }

    #[test]
    fn overlong_line_closes_the_connection() {
        let c = core();
        let mut input = vec![b'x'; MAX_LINE_BYTES + 10];
        input.push(b'\n');
        input.extend_from_slice(hello_line().as_bytes());
        let out = run(&c, &input);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].error.as_ref().unwrap().code, ErrorCode::LineTooLong);
    }

    #[test]
    fn last_line_without_newline_is_served() {
        let c = core();
        let input = hello_line().trim_end().to_string();
        let out = run(&c, input.as_bytes());
        assert_eq!(out.len(), 1);
        assert!(out[0].result.is_some());
    }

    #[test]
    fn read_line_limited_bounds() {
        let mut buf = Vec::new();
        let mut r = Cursor::new(b"ab\ncd".to_vec());
        assert_eq!(read_line_limited(&mut r, &mut buf).unwrap(), LineRead::Line);
        assert_eq!(buf, b"ab\n");
        assert_eq!(read_line_limited(&mut r, &mut buf).unwrap(), LineRead::Line);
        assert_eq!(buf, b"cd");
        assert_eq!(read_line_limited(&mut r, &mut buf).unwrap(), LineRead::Eof);
        let mut r = Cursor::new(vec![b'a'; MAX_LINE_BYTES * 2]);
        assert_eq!(
            read_line_limited(&mut r, &mut buf).unwrap(),
            LineRead::TooLong
        );
        assert_eq!(buf.len(), MAX_LINE_BYTES + 2);
    }
}
