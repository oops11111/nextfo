//! Client side of the pipe protocol, over any `BufRead` / `Write`.
//! [`connect_pipe`] opens `\\.\pipe\NextfoGuard` on Windows.

use std::fmt;
use std::io::{self, BufRead, Write};

use crate::protocol::{
    decode_response, encode_request, ProtocolError, Request, RequestLine, Response,
    PROTOCOL_VERSION,
};
use crate::server::{read_line_limited, LineRead};

/// Client errors.
#[derive(Debug)]
pub enum ClientError {
    /// Transport error.
    Io(io::Error),
    /// The service closed the connection or sent something unreadable.
    Protocol(String),
    /// The service answered with an error.
    Rejected(ProtocolError),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::Io(e) => write!(f, "pipe I/O error: {e}"),
            ClientError::Protocol(m) => write!(f, "protocol error: {m}"),
            ClientError::Rejected(e) => write!(f, "service refused: {e}"),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<io::Error> for ClientError {
    fn from(e: io::Error) -> Self {
        ClientError::Io(e)
    }
}

/// A protocol client.
#[derive(Debug)]
pub struct Client<R, W> {
    reader: R,
    writer: W,
    next_id: u64,
}

impl<R: BufRead, W: Write> Client<R, W> {
    /// Wraps a transport. Call [`Client::hello`] first.
    pub fn new(reader: R, writer: W) -> Self {
        Self {
            reader,
            writer,
            next_id: 1,
        }
    }

    /// Sends one request and reads its reply.
    pub fn call(&mut self, request: Request) -> Result<Response, ClientError> {
        let id = self.next_id;
        self.next_id += 1;
        self.writer
            .write_all(encode_request(&RequestLine::new(id, request)).as_bytes())?;
        self.writer.flush()?;
        let mut buf = Vec::new();
        match read_line_limited(&mut self.reader, &mut buf)? {
            LineRead::Eof => {
                return Err(ClientError::Protocol(
                    "service closed the connection".into(),
                ))
            }
            LineRead::TooLong => return Err(ClientError::Protocol("reply too long".into())),
            LineRead::Line => {}
        }
        let resp = decode_response(&buf).map_err(ClientError::Protocol)?;
        if resp.id != id {
            return Err(ClientError::Protocol(format!(
                "reply id {} does not match request id {id}",
                resp.id
            )));
        }
        match (resp.result, resp.error) {
            (Some(r), None) => Ok(r),
            (None, Some(e)) => Err(ClientError::Rejected(e)),
            _ => Err(ClientError::Protocol("malformed reply".into())),
        }
    }

    /// Sends `hello`; returns the server name.
    pub fn hello(&mut self, client: &str) -> Result<String, ClientError> {
        match self.call(Request::Hello {
            version: PROTOCOL_VERSION,
            client: client.into(),
        })? {
            Response::Hello { server, .. } => Ok(server),
            other => Err(ClientError::Protocol(format!(
                "unexpected reply to hello: {other:?}"
            ))),
        }
    }
}

/// A client on the real pipe.
pub type PipeClient = Client<io::BufReader<std::fs::File>, std::fs::File>;

/// Opens `\\.\pipe\NextfoGuard` with the minimal access the pipe DACL grants
/// to the interactive user (read + write data; no pipe-instance creation).
#[cfg(windows)]
pub fn connect_pipe() -> io::Result<PipeClient> {
    use std::os::windows::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .access_mode(crate::pipe_security::CLIENT_ACCESS_MASK)
        .open(crate::protocol::PIPE_NAME)?;
    let reader = io::BufReader::new(file.try_clone()?);
    Ok(Client::new(reader, file))
}

/// Not available off Windows.
#[cfg(not(windows))]
pub fn connect_pipe() -> io::Result<PipeClient> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "the Nextfo Guard service pipe is Windows only",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::fakes::{FakeGuard, FakeSession};
    use crate::core::{Connection, ServiceCore};
    use crate::protocol::{
        decode_request, encode_response, ConnectParams, Decoded, ErrorCode, ResponseLine,
        SessionState, UNLOCK_CONFIRM,
    };
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::io::{BufReader, Read};
    use std::rc::Rc;

    /// In-memory duplex: every line the client writes is handled by a core
    /// immediately, and the reply is queued for the client to read.
    struct Loopback {
        core: ServiceCore<FakeGuard, FakeSession>,
        conn: Connection,
        pending: Vec<u8>,
        out: VecDeque<u8>,
        closed: bool,
    }

    #[derive(Clone)]
    struct Shared(Rc<RefCell<Loopback>>);

    impl Write for Shared {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            let mut lb = self.0.borrow_mut();
            if lb.closed {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            lb.pending.extend_from_slice(data);
            while let Some(pos) = lb.pending.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = lb.pending.drain(..=pos).collect();
                let (resp, close) = match decode_request(&line) {
                    Decoded::Reject { id, error, close } => (ResponseLine::err(id, error), close),
                    Decoded::Request(req) => {
                        let lb = &mut *lb;
                        let r = lb.core.handle(&mut lb.conn, req);
                        (r.line, r.close)
                    }
                };
                lb.out.extend(encode_response(&resp).bytes());
                lb.closed |= close;
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Read for Shared {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut lb = self.0.borrow_mut();
            let n = buf.len().min(lb.out.len());
            for b in buf.iter_mut().take(n) {
                *b = lb.out.pop_front().unwrap();
            }
            Ok(n)
        }
    }

    fn client(guard: FakeGuard) -> (Client<BufReader<Shared>, Shared>, Shared) {
        let shared = Shared(Rc::new(RefCell::new(Loopback {
            core: ServiceCore::new(guard, FakeSession::default()),
            conn: Connection::with_caller(Some(crate::authz::fakes::elevated_admin())),
            pending: Vec::new(),
            out: VecDeque::new(),
            closed: false,
        })));
        (
            Client::new(BufReader::new(shared.clone()), shared.clone()),
            shared,
        )
    }

    #[test]
    fn full_round_trip_through_codec_and_core() {
        let (mut c, shared) = client(FakeGuard {
            installed: true,
            ..Default::default()
        });
        assert!(c.hello("test").unwrap().starts_with("nextfo-service "));
        match c.call(Request::Status).unwrap() {
            Response::Status { status } => {
                assert_eq!(status.session, SessionState::Idle);
                assert!(!status.guard.unwrap().is_clean());
            }
            other => panic!("{other:?}"),
        }
        c.call(Request::Connect {
            params: ConnectParams {
                exit_file: r"C:\nextfo\exit.yaml".into(),
                sub_file: None,
                front_id: None,
                front_name: None,
                front_ref: None,
                unlock_on_exit: false,
                clash_bin: None,
                wintun_dll: None,
                imported_landing: false,
                stored_subscription: false,
            },
        })
        .unwrap();
        match c.call(Request::Unlock {
            confirm: UNLOCK_CONFIRM.into(),
        }) {
            Err(ClientError::Rejected(e)) => assert_eq!(e.code, ErrorCode::DisconnectFirst),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            c.call(Request::Disconnect).unwrap(),
            Response::Disconnected { block_kept: true }
        );
        assert!(matches!(
            c.call(Request::Unlock {
                confirm: UNLOCK_CONFIRM.into()
            })
            .unwrap(),
            Response::Unlocked {
                filters_deleted: 5,
                ..
            }
        ));
        assert_eq!(shared.0.borrow().core.guard().unlock_calls, 1);
    }

    #[test]
    fn calls_before_hello_are_rejected() {
        let (mut c, _) = client(FakeGuard::default());
        match c.call(Request::Status) {
            Err(ClientError::Rejected(e)) => assert_eq!(e.code, ErrorCode::HelloRequired),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn closed_connection_is_a_protocol_error() {
        let (mut c, shared) = client(FakeGuard::default());
        c.hello("t").unwrap();
        shared.0.borrow_mut().closed = true;
        assert!(c.call(Request::Status).is_err());
    }

    #[test]
    fn mismatched_reply_id_is_detected() {
        let reply = encode_response(&ResponseLine::ok(99, Response::Connected));
        let mut c = Client::new(io::Cursor::new(reply.into_bytes()), Vec::new());
        match c.call(Request::Status) {
            Err(ClientError::Protocol(m)) => assert!(m.contains("does not match")),
            other => panic!("{other:?}"),
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn pipe_is_windows_only() {
        assert_eq!(
            connect_pipe().unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }
}
