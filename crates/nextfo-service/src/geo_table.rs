//! Offline country lookup for line addresses.
//!
//! A pure in-memory table: no IO, no network, no embedded data. The text
//! form is one range per line, `start,end,CC`; blank lines and lines starting
//! with `#` are ignored. A later change supplies the data once its licence has
//! been reviewed; until then nothing builds a table outside tests.
//!
//! The country is an estimate of where a registry assigned an address block.
//! It says nothing about where the user is or who runs the server, and callers
//! must show it that way: a two-letter code with the estimate note, no flag.

use std::fmt;
use std::io::Read;
use std::net::IpAddr;
use std::path::Path;
use std::sync::OnceLock;

use crate::protocol::CountryCode;

/// Most ranges one table accepts. Bounds memory and parse time.
pub const MAX_RANGES: usize = 1_000_000;

/// File name of the data table placed beside the service executable.
pub const TABLE_FILE: &str = "geo-country.csv";
const MAX_TABLE_BYTES: u64 = 64 * 1024 * 1024;

/// The table beside the running executable, loaded once. `None` if there is
/// none or it does not parse; exits then carry no country.
pub fn installed() -> Option<&'static GeoTable> {
    static TABLE: OnceLock<Option<GeoTable>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            load(&exe.parent()?.join(TABLE_FILE))
        })
        .as_ref()
}

fn load(path: &Path) -> Option<GeoTable> {
    // S-47: same no-link stance as fs_trust — a link beside the exe must
    // not redirect the table read. On Windows the check is through the
    // opened handle (no swap between check and read).
    #[cfg(windows)]
    let file = crate::windows::fs_trust::open_regular_no_follow(path).ok()?;
    #[cfg(not(windows))]
    let file = {
        if std::fs::symlink_metadata(path)
            .ok()?
            .file_type()
            .is_symlink()
        {
            return None;
        }
        std::fs::File::open(path).ok()?
    };
    let mut text = String::new();
    let mut bounded = file.take(MAX_TABLE_BYTES + 1);
    bounded.read_to_string(&mut text).ok()?;
    if text.len() as u64 > MAX_TABLE_BYTES {
        return None;
    }
    GeoTable::parse(&text).ok()
}

/// Why a table text was refused. Never carries any part of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeoTableError {
    /// More ranges than [`MAX_RANGES`].
    TooManyRanges,
    /// A line is not `start,end,CC` with valid addresses and country code.
    BadLine,
    /// Start is after end, or the two addresses are of different families.
    BadRange,
    /// Two ranges share an address.
    Overlap,
}

impl fmt::Display for GeoTableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooManyRanges => "geo table has too many ranges",
            Self::BadLine => "geo table line is malformed",
            Self::BadRange => "geo table range is invalid",
            Self::Overlap => "geo table ranges overlap",
        })
    }
}

impl std::error::Error for GeoTableError {}

#[derive(Debug, Clone, Copy)]
struct Range<T> {
    start: T,
    end: T,
    country: CountryCode,
}

/// Sorted, non-overlapping address ranges mapped to country codes.
#[derive(Debug, Default)]
pub struct GeoTable {
    v4: Vec<Range<u32>>,
    v6: Vec<Range<u128>>,
}

impl GeoTable {
    /// Parses a table from its text form.
    pub fn parse(text: &str) -> Result<Self, GeoTableError> {
        Self::parse_with_limit(text, MAX_RANGES)
    }

    fn parse_with_limit(text: &str, limit: usize) -> Result<Self, GeoTableError> {
        let mut table = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if table.len() >= limit {
                return Err(GeoTableError::TooManyRanges);
            }
            let mut fields = line.split(',');
            let (Some(start), Some(end), Some(code), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(GeoTableError::BadLine);
            };
            let start = parse_ip(start)?;
            let end = parse_ip(end)?;
            let Some(country) = CountryCode::parse(code.trim()) else {
                return Err(GeoTableError::BadLine);
            };
            match (start.to_canonical(), end.to_canonical()) {
                (IpAddr::V4(a), IpAddr::V4(b)) => {
                    let (a, b) = (u32::from(a), u32::from(b));
                    if a > b {
                        return Err(GeoTableError::BadRange);
                    }
                    table.v4.push(Range {
                        start: a,
                        end: b,
                        country,
                    });
                }
                (IpAddr::V6(a), IpAddr::V6(b)) => {
                    let (a, b) = (u128::from(a), u128::from(b));
                    if a > b {
                        return Err(GeoTableError::BadRange);
                    }
                    table.v6.push(Range {
                        start: a,
                        end: b,
                        country,
                    });
                }
                _ => return Err(GeoTableError::BadRange),
            }
        }
        if !sorted_disjoint(&mut table.v4) || !sorted_disjoint(&mut table.v6) {
            return Err(GeoTableError::Overlap);
        }
        Ok(table)
    }

    /// The estimated country of `ip`, if the table covers it. An IPv4-mapped
    /// IPv6 address is looked up as the IPv4 address it stands for.
    pub fn lookup(&self, ip: IpAddr) -> Option<CountryCode> {
        match ip.to_canonical() {
            IpAddr::V4(a) => find(&self.v4, u32::from(a)),
            IpAddr::V6(a) => find(&self.v6, u128::from(a)),
        }
    }

    /// Number of ranges.
    pub fn len(&self) -> usize {
        self.v4.len() + self.v6.len()
    }

    /// True when the table holds no range.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn parse_ip(s: &str) -> Result<IpAddr, GeoTableError> {
    s.trim().parse().map_err(|_| GeoTableError::BadLine)
}

/// Sorts by start and reports whether no two ranges share an address.
fn sorted_disjoint<T: Ord + Copy>(ranges: &mut [Range<T>]) -> bool {
    ranges.sort_unstable_by_key(|r| r.start);
    ranges.windows(2).all(|w| w[0].end < w[1].start)
}

fn find<T: Ord + Copy>(ranges: &[Range<T>], key: T) -> Option<CountryCode> {
    let idx = ranges.partition_point(|r| r.start <= key);
    let range = ranges.get(idx.checked_sub(1)?)?;
    (key <= range.end).then_some(range.country)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# documentation ranges\n\
        203.0.113.0,203.0.113.255,NL\n\
        \n\
        198.51.100.10, 198.51.100.20, jp\n\
        2001:db8::,2001:db8::ffff,DE\n";

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn cc(s: &str) -> CountryCode {
        CountryCode::parse(s).unwrap()
    }

    fn err(text: &str) -> GeoTableError {
        GeoTable::parse(text).unwrap_err()
    }

    #[test]
    fn lookup_hits_misses_and_boundaries() {
        let t = GeoTable::parse(SAMPLE).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(t.lookup(ip("203.0.113.0")), Some(cc("NL")));
        assert_eq!(t.lookup(ip("203.0.113.255")), Some(cc("NL")));
        assert_eq!(t.lookup(ip("203.0.114.0")), None);
        assert_eq!(t.lookup(ip("203.0.112.255")), None);
        assert_eq!(t.lookup(ip("198.51.100.9")), None);
        assert_eq!(t.lookup(ip("198.51.100.10")), Some(cc("JP")));
        assert_eq!(t.lookup(ip("198.51.100.20")), Some(cc("JP")));
        assert_eq!(t.lookup(ip("198.51.100.21")), None);
        assert_eq!(t.lookup(ip("2001:db8::1")), Some(cc("DE")));
        assert_eq!(t.lookup(ip("2001:db9::")), None);
    }

    #[test]
    fn country_codes_are_normalised_to_upper_case() {
        let t = GeoTable::parse(SAMPLE).unwrap();
        let code = t.lookup(ip("198.51.100.15")).unwrap();
        assert_eq!(code.as_str(), "JP");
    }

    #[test]
    fn ipv4_mapped_addresses_use_the_ipv4_table() {
        let t = GeoTable::parse(SAMPLE).unwrap();
        assert_eq!(t.lookup(ip("::ffff:203.0.113.5")), Some(cc("NL")));
        let mapped_range = "::ffff:192.0.2.0,::ffff:192.0.2.255,AU\n";
        let mapped = GeoTable::parse(mapped_range).unwrap();
        assert_eq!(mapped.lookup(ip("192.0.2.7")), Some(cc("AU")));
    }

    #[test]
    fn crlf_line_endings_are_accepted() {
        let t = GeoTable::parse(&SAMPLE.replace('\n', "\r\n")).unwrap();
        assert_eq!(t.len(), 3);
    }

    #[test]
    fn adjacent_ranges_are_allowed_and_overlaps_are_not() {
        let adjacent = "10.0.0.0,10.0.0.9,AA\n10.0.0.10,10.0.0.19,BB\n";
        let t = GeoTable::parse(adjacent).unwrap();
        assert_eq!(t.lookup(ip("10.0.0.9")), Some(cc("AA")));
        assert_eq!(t.lookup(ip("10.0.0.10")), Some(cc("BB")));

        for overlap in [
            "10.0.0.0,10.0.0.10,AA\n10.0.0.10,10.0.0.20,BB\n",
            "10.0.0.10,10.0.0.20,BB\n10.0.0.0,10.0.0.10,AA\n",
            "10.0.0.0,10.0.0.255,AA\n10.0.0.5,10.0.0.6,BB\n",
        ] {
            assert_eq!(err(overlap), GeoTableError::Overlap);
        }
    }

    #[test]
    fn full_address_space_ranges_work() {
        let t = GeoTable::parse("0.0.0.0,255.255.255.255,ZZ\n").unwrap();
        assert_eq!(t.lookup(ip("0.0.0.0")), Some(cc("ZZ")));
        assert_eq!(t.lookup(ip("255.255.255.255")), Some(cc("ZZ")));
        assert_eq!(t.lookup(ip("2001:db8::")), None);
    }

    #[test]
    fn bad_lines_and_ranges_are_refused() {
        for bad in [
            "10.0.0.1,NL\n",
            "10.0.0.1,10.0.0.2,NL,extra\n",
            "10.0.0.1,10.0.0.2,\n",
            "10.0.0.1,10.0.0.2,NLD\n",
            "10.0.0.1,10.0.0.2,N1\n",
            "example.com,example.org,NL\n",
        ] {
            assert_eq!(err(bad), GeoTableError::BadLine);
        }
        for bad in ["10.0.0.5,10.0.0.1,NL\n", "10.0.0.1,2001:db8::,NL\n"] {
            assert_eq!(err(bad), GeoTableError::BadRange);
        }
    }

    #[test]
    fn range_count_is_bounded() {
        assert_eq!(
            GeoTable::parse_with_limit(SAMPLE, 2).unwrap_err(),
            GeoTableError::TooManyRanges
        );
        assert!(GeoTable::parse_with_limit(SAMPLE, 3).is_ok());
    }

    #[test]
    fn empty_table_finds_nothing() {
        let t = GeoTable::default();
        assert!(t.is_empty());
        assert_eq!(t.lookup(ip("203.0.113.1")), None);
        let comments = GeoTable::parse("# only a comment\n\n").unwrap();
        assert!(comments.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_table_is_refused() {
        let dir = std::env::temp_dir().join(format!("nextfo-geo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let real = dir.join("real.csv");
        std::fs::write(&real, SAMPLE).unwrap();
        let link = dir.join(TABLE_FILE);
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(load(&link).is_none(), "link must not be followed");
        assert!(load(&real).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn errors_never_echo_the_input() {
        let text = err("203.0.113.9,203.0.113.1,NL\n").to_string();
        assert!(!text.contains("203.0.113"));
        assert!(!text.contains("NL"));
    }
}
