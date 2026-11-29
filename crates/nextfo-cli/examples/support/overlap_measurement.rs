//! Pure measurement/IPC contract. No pipe, GUI or process is opened here.
use std::io::{self, BufRead, Read};

use nextfo_service::client::{ClientError, FailureKind, FailureStage};
use nextfo_service::protocol::{ErrorCode, Response};

pub const ROUNDS: usize = 100;
pub const LINE_LIMIT: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    A,
    B,
}
impl Role {
    pub fn text(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "A" => Some(Self::A),
            "B" => Some(Self::B),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Usage,
    Parent,
    Worker(Role, String),
}
pub fn mode(args: &[String]) -> Mode {
    match args {
        [flag] if flag == "--run-live-status-baseline" => Mode::Parent,
        [flag, role, token]
            if flag == "--live-status-worker"
                && token.len() == 32
                && token.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            Role::parse(role).map_or(Mode::Usage, |r| Mode::Worker(r, token.clone()))
        }
        _ => Mode::Usage,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Busy,
    Unreachable,
    Timeout,
    Protocol,
    Rejected,
    Unknown,
}
impl Outcome {
    pub const ALL: [Self; 7] = [
        Self::Ok,
        Self::Busy,
        Self::Unreachable,
        Self::Timeout,
        Self::Protocol,
        Self::Rejected,
        Self::Unknown,
    ];
    pub fn text(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Busy => "busy",
            Self::Unreachable => "unreachable",
            Self::Timeout => "timeout",
            Self::Protocol => "protocol",
            Self::Rejected => "rejected",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Class {
    pub outcome: Outcome,
    pub stage: &'static str,
    pub kind: &'static str,
    pub code: &'static str,
    pub unknown: bool,
}
fn stage(s: FailureStage) -> &'static str {
    match s {
        FailureStage::Open => "open",
        FailureStage::Hello => "hello",
        FailureStage::Write => "write",
        FailureStage::Flush => "flush",
        FailureStage::Read => "read",
        FailureStage::Decode => "decode",
    }
}
fn kind(k: FailureKind) -> &'static str {
    match k {
        FailureKind::Busy => "busy",
        FailureKind::Unreachable => "unreachable",
        FailureKind::Timeout => "timeout",
        FailureKind::Protocol => "protocol",
    }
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

/// Deliberately never formats a response or ProtocolError.message.
pub fn classify(result: &Result<Response, ClientError>) -> Class {
    let mut c = Class {
        outcome: Outcome::Protocol,
        stage: "decode",
        kind: "protocol",
        code: "none",
        unknown: false,
    };
    match result {
        Ok(Response::Status { .. }) => {
            c.outcome = Outcome::Ok;
            c.stage = "none";
            c.kind = "none";
        }
        Err(ClientError::Failed(f)) => {
            c.stage = stage(f.stage);
            c.kind = kind(f.kind);
            c.unknown = f.outcome_unknown;
            c.outcome = if f.outcome_unknown {
                Outcome::Unknown
            } else {
                match f.kind {
                    FailureKind::Busy => Outcome::Busy,
                    FailureKind::Unreachable => Outcome::Unreachable,
                    FailureKind::Timeout => Outcome::Timeout,
                    FailureKind::Protocol => Outcome::Protocol,
                }
            };
        }
        Err(ClientError::Rejected(e)) => {
            c.outcome = Outcome::Rejected;
            c.stage = "none";
            c.kind = "none";
            c.code = code(e.code);
        }
        Ok(_) => {}
    }
    c
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub round: usize,
    pub start: u64,
    pub end: u64,
    pub class: Class,
}
pub fn sample_line(role: Role, sample: Sample) -> String {
    format!(
        "SAMPLE 1 {} {} {} {} {} {} {} {} {}",
        role.text(),
        sample.round,
        sample.start,
        sample.end,
        sample.class.outcome.text(),
        sample.class.stage,
        sample.class.kind,
        sample.class.code,
        u8::from(sample.class.unknown)
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum Wire {
    Ready(Role, u64),
    Sample(Role, Sample),
    Done(Role),
    Failed(Role),
}
fn fixed(s: &str, choices: &[&'static str]) -> Option<&'static str> {
    choices.iter().copied().find(|v| *v == s)
}
pub fn parse_wire(line: &str) -> Option<Wire> {
    let v: Vec<_> = line.split_ascii_whitespace().collect();
    if v.get(1) != Some(&"1") {
        return None;
    }
    match v.as_slice() {
        ["READY", _, r, f] => {
            let frequency = f.parse::<u64>().ok()?;
            (frequency > 0 && frequency <= i64::MAX as u64)
                .then_some(Wire::Ready(Role::parse(r)?, frequency))
        }
        ["DONE", _, r] => Some(Wire::Done(Role::parse(r)?)),
        ["FAILED", _, r] => Some(Wire::Failed(Role::parse(r)?)),
        ["SAMPLE", _, r, n, a, b, o, s, k, c, u] => {
            let round = n.parse::<usize>().ok()?;
            let start = a.parse::<u64>().ok()?;
            let end = b.parse::<u64>().ok()?;
            if round >= ROUNDS || start > end || end > i64::MAX as u64 {
                return None;
            }
            let outcome = Outcome::ALL.into_iter().find(|v| v.text() == *o)?;
            let stage = fixed(
                s,
                &["none", "open", "hello", "write", "flush", "read", "decode"],
            )?;
            let kind = fixed(k, &["none", "busy", "unreachable", "timeout", "protocol"])?;
            let code = fixed(
                c,
                &[
                    "none",
                    "bad_request",
                    "line_too_long",
                    "version_mismatch",
                    "hello_required",
                    "confirm_required",
                    "already_connected",
                    "not_connected",
                    "nothing_to_retry",
                    "blocked_no_session",
                    "disconnect_first",
                    "unsupported",
                    "forbidden_not_elevated_admin",
                    "failed",
                ],
            )?;
            let unknown = match *u {
                "0" => false,
                "1" => true,
                _ => return None,
            };
            let valid = match outcome {
                Outcome::Ok => stage == "none" && kind == "none" && code == "none" && !unknown,
                Outcome::Rejected => {
                    stage == "none" && kind == "none" && code != "none" && !unknown
                }
                Outcome::Unknown => stage != "none" && kind != "none" && code == "none" && unknown,
                other => stage != "none" && kind == other.text() && code == "none" && !unknown,
            };
            valid.then_some(Wire::Sample(
                Role::parse(r)?,
                Sample {
                    round,
                    start,
                    end,
                    class: Class {
                        outcome,
                        stage,
                        kind,
                        code,
                        unknown,
                    },
                },
            ))
        }
        _ => None,
    }
}

/// Buffers at most LINE_LIMIT input bytes, including for a flooded line.
pub fn bounded_line<R: BufRead>(reader: &mut R) -> io::Result<Option<String>> {
    let mut out = Vec::new();
    loop {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            return if out.is_empty() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        let used = bytes
            .iter()
            .position(|b| *b == b'\n')
            .map_or(bytes.len(), |n| n + 1);
        if out.len() + used > LINE_LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        out.extend_from_slice(&bytes[..used]);
        reader.consume(used);
        if out.last() == Some(&b'\n') {
            out.pop();
            if out.last() == Some(&b'\r') {
                out.pop();
            }
            return String::from_utf8(out)
                .map(Some)
                .map_err(|_| io::ErrorKind::InvalidData.into());
        }
    }
}

#[derive(Default)]
pub struct Drain {
    pub bytes: u64,
    pub failed: bool,
}
pub fn drain(mut reader: impl Read) -> Drain {
    let mut result = Drain::default();
    let mut buffer = [0u8; 4096];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return result,
            Ok(n) => result.bytes = result.bytes.saturating_add(n as u64),
            Err(_) => {
                result.failed = true;
                return result;
            }
        }
    }
}

/// Same worker-output reader used by the OS owner; emitter failure cannot
/// replace the sticky validity result returned to the joining owner.
pub fn read_worker_output(
    mut reader: impl BufRead,
    mut emit: impl FnMut(Option<Wire>) -> bool,
) -> Drain {
    let mut messages = 0;
    loop {
        match bounded_line(&mut reader) {
            Ok(Some(line)) => {
                messages += 1;
                if messages > 2 * ROUNDS + 1 {
                    let _ = emit(None);
                    let mut discarded = drain(reader);
                    discarded.failed = true;
                    return discarded;
                }
                let parsed = parse_wire(&line);
                let valid = parsed.is_some();
                if !emit(parsed) || !valid {
                    let mut discarded = drain(reader);
                    discarded.failed |= !valid;
                    return discarded;
                }
            }
            Ok(None) => return Drain::default(),
            Err(_) => {
                let _ = emit(None);
                let mut discarded = drain(reader);
                discarded.failed = true;
                return discarded;
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Overlap {
    pub paired: usize,
    pub strict: usize,
    pub ambiguous: usize,
    pub certified_ticks: Vec<u64>,
}
pub fn analyze(a: &[Sample], b: &[Sample]) -> Result<Overlap, &'static str> {
    if a.len() != b.len() || a.len() > ROUNDS {
        return Err("measurement_incomplete");
    }
    let mut result = Overlap {
        paired: a.len(),
        strict: 0,
        ambiguous: 0,
        certified_ticks: Vec::new(),
    };
    let mut previous = None;
    for (round, (a, b)) in a.iter().zip(b).enumerate() {
        if a.round != round || b.round != round || a.start > a.end || b.start > b.end {
            return Err("round_or_clock_invalid");
        }
        if previous.is_some_and(|(end_a, end_b)| a.start < end_a || b.start < end_b) {
            return Err("round_or_clock_invalid");
        }
        previous = Some((a.end, b.end));
        let start = a.start.max(b.start);
        let end = a.end.min(b.end);
        if start < end {
            result.strict += 1;
            if end - start <= 1 {
                result.ambiguous += 1;
            } else {
                result.certified_ticks.push(end - start);
            }
        }
    }
    Ok(result)
}
pub fn cooldown_valid(samples: &[Sample], frequency: u64) -> bool {
    if frequency == 0 {
        return false;
    }
    let minimum = frequency.div_ceil(10);
    samples.windows(2).all(|pair| {
        pair[1]
            .start
            .checked_sub(pair[0].end)
            .is_some_and(|gap| gap >= minimum)
    })
}
pub fn micros(ticks: u64, frequency: u64) -> Option<u128> {
    (frequency > 0).then(|| u128::from(ticks) * 1_000_000 / u128::from(frequency))
}
pub fn distribution(values: &mut [u128]) -> Option<(u128, u128, u128)> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    Some((
        values[values.len() / 2],
        values[(values.len() * 95 / 100).min(values.len() - 1)],
        *values.last()?,
    ))
}
