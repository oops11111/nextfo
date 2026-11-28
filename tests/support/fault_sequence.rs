// Included only from cfg(test) harness modules. std-only, no production API.
use std::fmt::Debug;
pub const STEPS: usize = 64;
pub const CORPUS: [u64; 16] = [
    0,
    1,
    2,
    3,
    7,
    11,
    17,
    31,
    63,
    127,
    255,
    1024,
    4096,
    65535,
    0xC0FFEE,
    u64::MAX,
];
pub const INVALID_SEED: &str = "invalid simulation seed";
pub fn parse_seed(value: Option<&str>) -> Result<Option<u64>, &'static str> {
    match value {
        None => Ok(None),
        Some(s) if !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse().map(Some).map_err(|_| INVALID_SEED)
        }
        Some(_) => Err(INVALID_SEED),
    }
}
pub fn seeds_from_text(value: Option<&str>) -> Result<Vec<u64>, &'static str> {
    let mut seeds = CORPUS.to_vec();
    if let Some(extra) = parse_seed(value)? {
        seeds.push(extra);
    }
    Ok(seeds)
}
pub fn seeds() -> Vec<u64> {
    let value = std::env::var_os("NEXTFO_SIM_SEED");
    let parsed = match value.as_ref() {
        Some(raw) => raw
            .to_str()
            .ok_or(INVALID_SEED)
            .and_then(|s| seeds_from_text(Some(s))),
        None => seeds_from_text(None),
    };
    parsed.unwrap_or_else(|_| panic!("{INVALID_SEED}"))
}
// Version 1: stable wrapping LCG; this is test input generation, not cryptography.
pub fn sequence<E: Copy>(seed: u64, events: &[E]) -> Vec<E> {
    assert!(!events.is_empty(), "empty simulation event set");
    let mut state = seed ^ 0x9e3779b97f4a7c15;
    (0..STEPS)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            events[((state >> 32) % events.len() as u64) as usize]
        })
        .collect()
}
pub fn check<E: Debug>(seed: u64, trace: &[E], invariant: &'static str, actual: bool) {
    assert!(
        actual,
        "seed={seed} events={trace:?} invariant={invariant} expected=Pass actual=Fail"
    );
}
pub fn report<E: Debug + Copy>(
    adapter: &'static str,
    seed_count: usize,
    events: &[E],
    counts: &[usize],
) {
    let observed: Vec<_> = events.iter().copied().zip(counts.iter().copied()).collect();
    println!(
        "adapter={adapter} seeds={seed_count} generated={} observed={observed:?}",
        seed_count * STEPS
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_parser_rejects_without_echo_and_accepts_decimal_boundaries() {
        for input in [
            "",
            " 1",
            "1 ",
            "+1",
            "-1",
            "0xff",
            "18446744073709551616",
            "SENSITIVE_TOKEN_PATH",
            "１２",
        ] {
            assert_eq!(parse_seed(Some(input)).unwrap_err(), INVALID_SEED);
        }
        assert_eq!(parse_seed(None), Ok(None));
        assert_eq!(parse_seed(Some("0")), Ok(Some(0)));
        assert_eq!(parse_seed(Some("18446744073709551615")), Ok(Some(u64::MAX)));
    }
    #[test]
    fn optional_seed_appends_and_never_replaces_fixed_corpus() {
        let seeds = seeds_from_text(Some("1")).unwrap();
        assert_eq!(&seeds[..16], &CORPUS);
        assert_eq!(seeds.len(), 17);
        assert_eq!(seeds[16], 1);
    }
    #[test]
    fn same_seed_replays_the_identical_bounded_sequence() {
        assert_eq!(
            &sequence(0, &[0u8, 1, 2, 3])[..12],
            &[1, 1, 2, 2, 1, 2, 1, 1, 1, 3, 3, 1]
        );
        for seed in CORPUS {
            let a = sequence(seed, &[0u8, 1, 2, 3]);
            assert_eq!(a.len(), STEPS);
            assert_eq!(a, sequence(seed, &[0u8, 1, 2, 3]));
        }
    }
}
