//! Fixed manual-worker contract. No process, pipe or clock is opened here.
use nextfo_service::client::{ClientError, FailureKind, FailureStage};
use nextfo_service::protocol::{ErrorCode, Request, Response, UNLOCK_CONFIRM};
use std::io::{self, BufRead, Write};

pub const LINE_LIMIT: usize = 128;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Status,
    Unlock,
}
impl Role {
    pub fn text(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Unlock => "unlock",
        }
    }
    pub fn request(self) -> Request {
        match self {
            Self::Status => Request::Status,
            Self::Unlock => Request::Unlock {
                confirm: UNLOCK_CONFIRM.into(),
            },
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct Mode {
    pub role: Role,
    pub token: String,
}
pub fn mode(args: &[String]) -> Option<Mode> {
    let (role, token) = match args {
        [flag, role, token] if flag == "--run-live-control-interleave" && role == "status" => {
            (Role::Status, token)
        }
        [flag, role, token, ack]
            if flag == "--run-live-control-interleave"
                && role == "unlock"
                && ack == "--i-understand" =>
        {
            (Role::Unlock, token)
        }
        _ => return None,
    };
    (token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit())).then(|| Mode {
        role,
        token: token.clone(),
    })
}
/// Fixed ASCII line bound; no unbounded read_line allocation.
pub fn line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut bytes = Vec::with_capacity(LINE_LIMIT);
    loop {
        let mut b = [0];
        if reader.read(&mut b)? == 0 {
            return if bytes.is_empty() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        if b[0] == b'\n' {
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
            return String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| io::ErrorKind::InvalidData.into());
        }
        if !b[0].is_ascii() || bytes.len() == LINE_LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        bytes.push(b[0]);
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Class {
    pub outcome: &'static str,
    pub stage: &'static str,
    pub kind: &'static str,
    pub code: &'static str,
    pub unknown: bool,
}
fn code(c: ErrorCode) -> &'static str {
    match c {
        ErrorCode::BadRequest => "bad_request",
        ErrorCode::LineTooLong => "line_too_long",
        ErrorCode::VersionMismatch => "version_mismatch",
        ErrorCode::HelloRequired => "hello_required",
        ErrorCode::ConfirmRequired => "confirm_required",
        ErrorCode::AlreadyConnected => "already_connected",
        ErrorCode::NotConnected => "not_connected",
        ErrorCode::NothingToRetry => "nothing_to_retry",
        ErrorCode::BlockedNoSession => "blocked_no_session",
        ErrorCode::DisconnectFirst => "disconnect_first",
        ErrorCode::Unsupported => "unsupported",
        ErrorCode::ForbiddenNotElevatedAdmin => "forbidden_not_elevated_admin",
        ErrorCode::Failed => "failed",
    }
}
/// Only fixed labels; never formats a response, payload or error message.
pub fn classify(role: Role, result: &Result<Response, ClientError>) -> Class {
    let mut c = Class {
        outcome: "protocol",
        stage: "decode",
        kind: "protocol",
        code: "none",
        unknown: false,
    };
    match result {
        Ok(Response::Status { .. }) if role == Role::Status => {
            c = Class {
                outcome: "ok",
                stage: "none",
                kind: "none",
                code: "none",
                unknown: false,
            }
        }
        Ok(Response::Unlocked { .. }) if role == Role::Unlock => {
            c = Class {
                outcome: "ok",
                stage: "none",
                kind: "none",
                code: "none",
                unknown: false,
            }
        }
        Err(ClientError::Rejected(e)) => {
            c = Class {
                outcome: "rejected",
                stage: "none",
                kind: "none",
                code: code(e.code),
                unknown: false,
            }
        }
        Err(ClientError::Failed(f)) => {
            c.stage = match f.stage {
                FailureStage::Open => "open",
                FailureStage::Hello => "hello",
                FailureStage::Write => "write",
                FailureStage::Flush => "flush",
                FailureStage::Read => "read",
                FailureStage::Decode => "decode",
            };
            c.kind = match f.kind {
                FailureKind::Busy => "busy",
                FailureKind::Unreachable => "unreachable",
                FailureKind::Timeout => "timeout",
                FailureKind::Protocol => "protocol",
            };
            c.unknown = f.outcome_unknown;
            c.outcome = if f.outcome_unknown { "unknown" } else { c.kind };
        }
        Ok(_) => {}
    }
    c
}
pub trait Clock {
    fn frequency(&self) -> Option<u64>;
    fn now(&mut self) -> Option<u64>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub frequency: Option<u64>,
    pub start: Option<u64>,
    pub end: Option<u64>,
    pub class: Class,
}
impl Sample {
    pub fn clock_valid(self) -> bool {
        self.frequency.is_some_and(|f| f > 0)
            && matches!((self.start,self.end), (Some(s),Some(e)) if e >= s)
    }
}
/// Clock geometry only: typed business outcomes are a separate acceptance gate.
/// Only strict, more-than-one-tick client intersection is certified.
pub fn intersection(a: Sample, b: Sample) -> Option<u64> {
    if !a.clock_valid() || !b.clock_valid() || a.frequency != b.frequency {
        return None;
    }
    a.end?
        .min(b.end?)
        .checked_sub(a.start?.max(b.start?))
        .filter(|ticks| *ticks > 1)
}
fn number(value: Option<u64>) -> String {
    value.map_or_else(|| "null".into(), |n| n.to_string())
}
fn send(writer: &mut impl Write, text: &str) -> io::Result<()> {
    writeln!(writer, "{text}")?;
    writer.flush()
}
/// Actual worker sequence used by the manual entry; caller owns its OS process.
/// A failed post-call clock or output never causes another business call.
pub fn worker(
    mode: &Mode,
    reader: &mut impl BufRead,
    writer: &mut impl Write,
    clock: &mut impl Clock,
    mut call: impl FnMut(Request) -> Result<Response, ClientError>,
) -> io::Result<Option<Sample>> {
    if line(reader)?.as_deref() != Some(&format!("HELLO 1 {} {}", mode.role.text(), mode.token)) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let frequency = clock.frequency();
    if !frequency.is_some_and(|f| f > 0) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    send(
        writer,
        &format!(
            "READY 1 {} frequency={}",
            mode.role.text(),
            number(frequency)
        ),
    )?;
    if line(reader)?.as_deref() != Some(&format!("GO 1 {}", mode.role.text())) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let request = mode.role.request();
    let start = clock.now();
    if start.is_none() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let result = call(request);
    let end = clock.now();
    let sample = Sample {
        frequency,
        start,
        end,
        class: classify(mode.role, &result),
    };
    drop(result);
    send(writer, &format!("SAMPLE 1 {} frequency={} start={} end={} clock_valid={} outcome={} stage={} kind={} code={} outcome_unknown={}", mode.role.text(), number(frequency), number(start), number(end), sample.clock_valid(), sample.class.outcome, sample.class.stage, sample.class.kind, sample.class.code, sample.class.unknown))?;
    Ok(Some(sample))
}
