//! System CJK font lookup. No font file is shipped or committed: the UI
//! loads Microsoft YaHei / DengXian (or another common Windows CJK font)
//! from the Windows font directory at runtime, then a Latin system font
//! (Segoe UI / Arial / Tahoma) as a last fallback. egui's bundled fonts are
//! not compiled in (eframe without `default_fonts`).

use std::path::{Path, PathBuf};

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
}
