//! Embedded CJK font first, system fonts as fallback.
//!
//! The UI embeds a subset of Noto Sans CJK SC (see `assets/README.md`)
//! covering every character in the copy table, the hardcoded marks the
//! renderer draws, and printable ASCII. It is loaded first, so all fixed
//! UI text renders even on a machine with no CJK system font. Glyphs
//! outside the subset (file names, node names, other user-supplied text)
//! fall back to a system CJK font loaded from the Windows font directory
//! at runtime, then a Latin system font. egui's bundled fonts are not
//! compiled in (eframe without `default_fonts`).

use std::path::{Path, PathBuf};

/// The embedded Noto Sans CJK SC subset (`assets/`), compiled in.
pub const EMBEDDED_CJK: &[u8] = include_bytes!("../assets/noto-sans-cjk-sc-subset.ttf");

/// Name of the embedded font in the egui font definitions.
pub const EMBEDDED_CJK_NAME: &str = "embedded-cjk";

/// Code points in the embedded subset, one `U+XXXX` per line, taken from
/// the subset's own cmap (`assets/subset-unicodes.txt`).
pub const EMBEDDED_CJK_UNICODES: &str = include_str!("../assets/subset-unicodes.txt");

/// Upper bound on the embedded subset (it must stay small; see
/// `assets/README.md`).
pub const MAX_EMBEDDED_CJK_BYTES: usize = 1024 * 1024;

/// A candidate font file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    /// File name in the font directory.
    pub file: &'static str,
    /// Face index inside a `.ttc` collection.
    pub index: u32,
}

/// Candidates, best first: 微软雅黑, 等线, then older system fonts.
pub const CANDIDATES: &[Candidate] = &[
    Candidate {
        file: "msyh.ttc",
        index: 0,
    },
    Candidate {
        file: "Deng.ttf",
        index: 0,
    },
    Candidate {
        file: "simhei.ttf",
        index: 0,
    },
    Candidate {
        file: "simsun.ttc",
        index: 0,
    },
];

/// Latin-only fallback when no CJK font exists (CJK then shows as boxes).
pub const LATIN_FALLBACK: &[Candidate] = &[
    Candidate {
        file: "segoeui.ttf",
        index: 0,
    },
    Candidate {
        file: "arial.ttf",
        index: 0,
    },
    Candidate {
        file: "tahoma.ttf",
        index: 0,
    },
];

/// Upper bound on a font file the UI will load.
pub const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;

/// Retain at most the existing limit plus one sentinel byte from one opened
/// input. Errors propagate to the existing candidate fallback; no font is
/// returned from a partial read. This is not an atomic content snapshot.
#[cfg(any(windows, test))]
pub(crate) fn read_bounded(reader: impl std::io::Read) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    reader.take(MAX_FONT_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FONT_BYTES {
        return Err(std::io::Error::other("font too large"));
    }
    Ok(bytes)
}

/// A loaded font.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedFont {
    /// Which candidate.
    pub candidate: Candidate,
    /// File contents.
    pub bytes: Vec<u8>,
}

/// The Windows font directory (`%WINDIR%\Fonts`, default `C:\Windows\Fonts`).
pub fn windows_font_dir() -> PathBuf {
    let windir = std::env::var_os("WINDIR")
        .or_else(|| std::env::var_os("SystemRoot"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    windir.join("Fonts")
}

/// Loads the first CJK candidate, else the first Latin fallback, that
/// `read` can return and that looks like a font (TrueType / OpenType /
/// collection header, size within bounds).
pub fn load_first(
    dir: &Path,
    read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>,
) -> Option<LoadedFont> {
    CANDIDATES.iter().chain(LATIN_FALLBACK).find_map(|c| {
        let bytes = read(&dir.join(c.file)).ok()?;
        if !looks_like_font(&bytes) || bytes.len() as u64 > MAX_FONT_BYTES {
            return None;
        }
        Some(LoadedFont {
            candidate: *c,
            bytes,
        })
    })
}

/// TrueType (`00 01 00 00`, `true`), OpenType (`OTTO`) or collection
/// (`ttcf`) header.
pub fn looks_like_font(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..4),
        Some([0x00, 0x01, 0x00, 0x00]) | Some(b"OTTO") | Some(b"ttcf") | Some(b"true")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    fn fake_dir(
        files: &'static [(&'static str, &'static [u8])],
    ) -> impl Fn(&Path) -> io::Result<Vec<u8>> {
        move |p: &Path| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            files
                .iter()
                .find(|(f, _)| *f == name)
                .map(|(_, b)| b.to_vec())
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
        }
    }

    struct FakeFontReader {
        total: u64,
        consumed: u64,
        chunk: usize,
        fail_after: Option<u64>,
    }
    impl FakeFontReader {
        fn new(total: u64) -> Self {
            Self {
                total,
                consumed: 0,
                chunk: usize::MAX,
                fail_after: None,
            }
        }
    }
    impl std::io::Read for FakeFontReader {
        fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
            if self.fail_after.is_some_and(|at| self.consumed >= at) {
                return Err(std::io::Error::other("synthetic read failure"));
            }
            let count = (output.len().min(self.chunk) as u64)
                .min(self.total - self.consumed)
                .min(self.fail_after.map_or(u64::MAX, |at| at - self.consumed))
                as usize;
            output[..count].fill(0);
            for (i, byte) in output[..count].iter_mut().enumerate().take(4) {
                if let Some(header) = b"ttcf".get(self.consumed as usize + i) {
                    *byte = *header;
                }
            }
            self.consumed += count as u64;
            Ok(count)
        }
    }

    #[test]
    fn bounded_reader_preserves_legal_font_bytes() {
        let mut reader = FakeFontReader::new(8);
        let bytes = read_bounded(&mut reader).unwrap();
        assert_eq!(bytes, b"ttcf\0\0\0\0");
        assert_eq!(reader.consumed, 8);
    }

    #[test]
    fn bounded_reader_empty_remains_unusable() {
        let mut reader = FakeFontReader::new(0);
        let bytes = read_bounded(&mut reader).unwrap();
        assert!(bytes.is_empty());
        assert!(!looks_like_font(&bytes));
        assert_eq!(reader.consumed, 0);
    }

    #[test]
    fn bounded_reader_accepts_exact_font_limit() {
        let mut reader = FakeFontReader::new(MAX_FONT_BYTES);
        let bytes = read_bounded(&mut reader).unwrap();
        assert_eq!(bytes.len() as u64, MAX_FONT_BYTES);
        assert_eq!(reader.consumed, MAX_FONT_BYTES);
        assert!(looks_like_font(&bytes));
    }

    #[test]
    fn bounded_reader_rejects_oversize_at_limit_plus_one() {
        for total in [MAX_FONT_BYTES + 1, MAX_FONT_BYTES + 8192] {
            let mut reader = FakeFontReader::new(total);
            let error = read_bounded(&mut reader).unwrap_err();
            assert_eq!(error.to_string(), "font too large");
            assert_eq!(reader.consumed, MAX_FONT_BYTES + 1);
        }
    }

    #[test]
    fn bounded_reader_handles_short_font_reads() {
        for chunk in [1, 2, 3] {
            let mut reader = FakeFontReader::new(8);
            reader.chunk = chunk;
            assert_eq!(read_bounded(&mut reader).unwrap(), b"ttcf\0\0\0\0");
            assert_eq!(reader.consumed, 8);
        }
    }

    #[test]
    fn bounded_reader_propagates_error_after_partial_font() {
        let mut reader = FakeFontReader::new(16);
        reader.fail_after = Some(8);
        let error = read_bounded(&mut reader).unwrap_err();
        assert_eq!(error.to_string(), "synthetic read failure");
        assert_eq!(reader.consumed, 8);
    }

    #[test]
    fn bounded_reader_oversize_keeps_existing_candidate_fallback() {
        use std::cell::{Cell, RefCell};
        let names = RefCell::new(Vec::new());
        let consumed = Cell::new(0);
        let loaded = load_first(Path::new("synthetic-fonts"), &|path| {
            let name = path.file_name().unwrap().to_str().unwrap();
            names.borrow_mut().push(name.to_owned());
            if name == "msyh.ttc" {
                let mut reader = FakeFontReader::new(MAX_FONT_BYTES + 8192);
                let result = read_bounded(&mut reader);
                consumed.set(reader.consumed);
                result
            } else {
                assert_eq!(name, "Deng.ttf");
                read_bounded(FakeFontReader::new(8))
            }
        })
        .unwrap();
        assert_eq!(names.into_inner(), ["msyh.ttc", "Deng.ttf"]);
        assert_eq!(consumed.get(), MAX_FONT_BYTES + 1);
        assert_eq!(loaded.candidate, CANDIDATES[1]);
        assert_eq!(loaded.bytes, b"ttcf\0\0\0\0");
    }

    #[test]
    fn prefers_yahei_then_dengxian() {
        let dir = Path::new("Fonts");
        let both = fake_dir(&[
            ("msyh.ttc", b"ttcf-yahei"),
            ("Deng.ttf", b"\x00\x01\x00\x00deng"),
        ]);
        let f = load_first(dir, &both).unwrap();
        assert_eq!(f.candidate.file, "msyh.ttc");
        let deng_only = fake_dir(&[("Deng.ttf", b"\x00\x01\x00\x00deng")]);
        assert_eq!(
            load_first(dir, &deng_only).unwrap().candidate.file,
            "Deng.ttf"
        );
    }

    #[test]
    fn falls_back_when_nothing_usable_is_found() {
        let dir = Path::new("Fonts");
        assert!(load_first(dir, &fake_dir(&[])).is_none());
        // Not a font: skipped.
        let junk = fake_dir(&[("msyh.ttc", b"<html>"), ("simsun.ttc", b"ttcf")]);
        assert_eq!(load_first(dir, &junk).unwrap().candidate.file, "simsun.ttc");
        // No CJK font at all: a Latin system font.
        let latin = fake_dir(&[("arial.ttf", b"\x00\x01\x00\x00arial")]);
        assert_eq!(load_first(dir, &latin).unwrap().candidate.file, "arial.ttf");
    }

    #[test]
    fn font_headers() {
        assert!(looks_like_font(b"ttcf...."));
        assert!(looks_like_font(b"OTTO...."));
        assert!(looks_like_font(&[0, 1, 0, 0, 9]));
        assert!(!looks_like_font(b"PK\x03\x04"));
        assert!(!looks_like_font(b"tt"));
    }

    #[test]
    fn font_dir_ends_in_fonts() {
        assert!(windows_font_dir().ends_with("Fonts"));
    }

    /// The embedded subset: a real font, small, and covering every
    /// character the copy table and the hardcoded marks can show.
    #[test]
    fn embedded_subset_covers_the_copy_table() {
        assert!(!EMBEDDED_CJK.is_empty());
        assert!(EMBEDDED_CJK.len() <= MAX_EMBEDDED_CJK_BYTES);
        assert!(looks_like_font(EMBEDDED_CJK));
        let covered: std::collections::HashSet<u32> = EMBEDDED_CJK_UNICODES
            .lines()
            .filter_map(|l| l.strip_prefix("U+"))
            .filter_map(|h| u32::from_str_radix(h, 16).ok())
            .collect();
        assert!(!covered.is_empty());
        let mut missing = Vec::new();
        for key in crate::copy::Key::ALL {
            for text in [key.zh(), key.en()] {
                for c in text.chars() {
                    if (c as u32) >= 0x20 && !covered.contains(&(c as u32)) {
                        missing.push(c);
                    }
                }
            }
        }
        // Hardcoded marks drawn outside the copy table (the same set the
        // regeneration script adds).
        for c in [
            '\u{2460}', '\u{2461}', '\u{2462}', '\u{2463}', '\u{2464}', '\u{2039}', '\u{26a0}',
            '\u{2022}', '\u{b7}', '\u{2014}', '\u{2026}',
        ] {
            if !covered.contains(&(c as u32)) {
                missing.push(c);
            }
        }
        // The masked subscription link.
        for c in crate::model::MASKED_SUB_URL.chars() {
            if (c as u32) >= 0x20 && !covered.contains(&(c as u32)) {
                missing.push(c);
            }
        }
        assert!(
            missing.is_empty(),
            "not in the embedded subset: {missing:?}"
        );
    }
}
