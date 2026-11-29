//! Pure bounded phase contract; shared transport classification stays unchanged.
#[allow(dead_code)]
#[path = "overlap_measurement.rs"]
pub mod shared;
pub use shared::{bounded_line, classify, drain, Class, Drain, Outcome, Role, Sample};
use std::io::BufRead;
pub const ROUNDS: usize = 3;
pub const BUDGET_NS: u64 = 2_000_000_000;
#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    Usage,
    Parent,
    Worker(Role, String),
}
pub fn mode(args: &[String]) -> Mode {
    match args {
        [flag] if flag == "--run-live-client-phases" => Mode::Parent,
        [flag, role, token]
            if flag == "--client-phases-worker"
                && token.len() == 32
                && token.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            Role::parse(role).map_or(Mode::Usage, |r| Mode::Worker(r, token.clone()))
        }
        _ => Mode::Usage,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Open,
    Hello,
    Status,
}
impl Phase {
    pub const ALL: [Self; 3] = [Self::Open, Self::Hello, Self::Status];
    pub fn text(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Hello => "hello",
            Self::Status => "status",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.text() == s)
    }
}
#[derive(Clone, Copy)]
pub struct Mark {
    pub qpc: u64,
    pub ns: u64,
}
pub trait Calls {
    type Result;
    fn mark(&mut self) -> Option<Mark>;
    fn call(&mut self, phase: Phase) -> Self::Result;
    fn classify(&mut self, result: Self::Result) -> Class;
    fn close(&mut self);
}
pub const OK: Class = Class {
    outcome: Outcome::Ok,
    stage: "none",
    kind: "none",
    code: "none",
    unknown: false,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub phases: [Option<Sample>; 3],
    pub remaining: Option<(u64, u64)>,
}
pub fn remaining_bounds(i0: u64, i1: u64, i2: u64) -> Option<(u64, u64)> {
    (i0 <= i1 && i1 <= i2).then(|| {
        (
            BUDGET_NS.saturating_sub(i2 - i0),
            BUDGET_NS.saturating_sub(i2 - i1),
        )
    })
}
pub fn run_attempt(calls: &mut impl Calls, round: usize) -> Result<Attempt, &'static str> {
    if round >= ROUNDS {
        return Err("round_invalid");
    }
    let mut result = Attempt {
        phases: [None; 3],
        remaining: None,
    };
    let mut marks = [Mark { qpc: 0, ns: 0 }; 3];
    let mut previous = None;
    for (index, phase) in Phase::ALL.into_iter().enumerate() {
        let start = calls.mark().ok_or("clock_unconfirmed")?;
        if previous.is_some_and(|p: Mark| start.qpc < p.qpc || start.ns < p.ns) {
            return Err("clock_nonmonotonic");
        }
        let pending = calls.call(phase);
        let end = calls.mark().ok_or("clock_unconfirmed")?;
        let class = calls.classify(pending);
        if end.qpc < start.qpc || end.ns < start.ns {
            return Err("clock_nonmonotonic");
        }
        if index == 0 {
            marks[0] = start;
            marks[1] = end;
        }
        if index == 1 && class.outcome == Outcome::Ok {
            marks[2] = end;
            result.remaining = remaining_bounds(marks[0].ns, marks[1].ns, marks[2].ns);
        }
        result.phases[index] = Some(Sample {
            round,
            start: start.qpc,
            end: end.qpc,
            class,
        });
        previous = Some(end);
        if class.outcome != Outcome::Ok {
            break;
        }
    }
    Ok(result)
}
/// No IPC/logging callback can run between the production phase calls.
/// Connection ownership ends even when local clock sampling fails.
pub fn collect_attempt(
    calls: &mut impl Calls,
    round: usize,
    emit: impl FnOnce(Attempt) -> bool,
) -> Result<bool, &'static str> {
    let result = run_attempt(calls, round);
    calls.close();
    result.map(emit)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectorFailure {
    ClockUnconfirmed,
    ClockNonmonotonic,
}
impl CollectorFailure {
    pub fn text(self) -> &'static str {
        match self {
            Self::ClockUnconfirmed => "clock_unconfirmed",
            Self::ClockNonmonotonic => "clock_nonmonotonic",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        match s {
            "clock_unconfirmed" => Some(Self::ClockUnconfirmed),
            "clock_nonmonotonic" => Some(Self::ClockNonmonotonic),
            _ => None,
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum Wire {
    Ready(Role, u64),
    Phase(Role, Phase, Option<Sample>, usize),
    Budget(Role, usize, Option<(u64, u64)>),
    Done(Role),
    Failed(Role, CollectorFailure),
}
pub fn phase_line(role: Role, phase: Phase, round: usize, sample: Option<Sample>) -> String {
    match sample {
        Some(s) => format!("PHASE {} {}", phase.text(), shared::sample_line(role, s)),
        None => format!("SKIP 1 {} {round} {}", role.text(), phase.text()),
    }
}
pub fn budget_line(role: Role, round: usize, b: Option<(u64, u64)>) -> String {
    match b {
        Some((a, z)) => format!("BUDGET 1 {} {round} {a} {z}", role.text()),
        None => format!("BUDGET 1 {} {round} null null", role.text()),
    }
}
pub fn parse_wire(line: &str) -> Option<Wire> {
    let words: Vec<_> = line.split_ascii_whitespace().collect();
    match words.as_slice() {
        ["FAILED", "1", r, reason] => Some(Wire::Failed(
            Role::parse(r)?,
            CollectorFailure::parse(reason)?,
        )),
        ["PHASE", phase, rest @ ..] => match shared::parse_wire(&rest.join(" "))? {
            shared::Wire::Sample(r, s) if s.round < ROUNDS => {
                Some(Wire::Phase(r, Phase::parse(phase)?, Some(s), s.round))
            }
            _ => None,
        },
        ["SKIP", "1", r, n, p] => {
            let n = n.parse().ok()?;
            (n < ROUNDS).then_some(Wire::Phase(Role::parse(r)?, Phase::parse(p)?, None, n))
        }
        ["BUDGET", "1", r, n, a, z] => {
            let n = n.parse().ok()?;
            if n >= ROUNDS {
                return None;
            }
            let budget = if *a == "null" && *z == "null" {
                None
            } else {
                let a = a.parse::<u64>().ok()?;
                let z = z.parse::<u64>().ok()?;
                if a > z || z > BUDGET_NS {
                    return None;
                }
                Some((a, z))
            };
            Some(Wire::Budget(Role::parse(r)?, n, budget))
        }
        _ => match shared::parse_wire(line)? {
            shared::Wire::Ready(r, f) => Some(Wire::Ready(r, f)),
            shared::Wire::Done(r) => Some(Wire::Done(r)),
            _ => None,
        },
    }
}
/// Every malformed tail is sticky, even after DONE and receiver closure.
pub fn read_worker_output(
    mut reader: impl BufRead,
    mut emit: impl FnMut(Option<Wire>) -> bool,
) -> Drain {
    let mut count = 0;
    loop {
        match bounded_line(&mut reader) {
            Ok(Some(line)) => {
                count += 1;
                let parsed = parse_wire(&line);
                let invalid = parsed.is_none() || count > 5 * ROUNDS + 1;
                let sent = emit(if invalid { None } else { parsed });
                if invalid || !sent {
                    let mut d = drain(reader);
                    d.failed |= invalid;
                    return d;
                }
            }
            Ok(None) => return Drain::default(),
            Err(_) => {
                let _ = emit(None);
                let mut d = drain(reader);
                d.failed = true;
                return d;
            }
        }
    }
}
pub fn valid_attempt(a: &Attempt, round: usize) -> bool {
    if round >= ROUNDS {
        return false;
    }
    let mut failed = false;
    let mut previous = None;
    for sample in a.phases {
        match sample {
            Some(s)
                if !failed
                    && s.round == round
                    && s.start <= s.end
                    && previous.is_none_or(|p| s.start >= p) =>
            {
                previous = Some(s.end);
                failed = s.class.outcome != Outcome::Ok;
            }
            None if failed => {}
            _ => return false,
        }
    }
    let hello_ok = a.phases[1].is_some_and(|s| s.class.outcome == Outcome::Ok);
    hello_ok == a.remaining.is_some() && a.remaining.is_none_or(|(a, z)| a <= z && z <= BUDGET_NS)
}
pub fn cooldown_valid(attempts: &[Attempt], frequency: u64) -> bool {
    frequency > 0
        && attempts.windows(2).all(|w| {
            let end = w[0].phases.iter().flatten().last().map(|s| s.end);
            let start = w[1].phases[0].map(|s| s.start);
            end.zip(start)
                .is_some_and(|(e, s)| s >= e && s - e >= frequency.div_ceil(10))
        })
}
