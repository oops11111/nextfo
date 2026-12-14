//! Read-only comparison with an independently reviewed recipient file list.

use super::{
    check_parent_directories, hash_staged_file, linked, normalize_spec_line_endings, read_bounded,
    reject_non_local_path, reject_non_local_path_text, valid_digest, HashedInput,
    PackageInputError, MAX_STAGED_FILE_BYTES,
};
use crate::windows_path_key;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const MAX_LIST_BYTES: usize = 1024 * 1024;
const MAX_FILES: usize = 4096;
const MAX_PATH_BYTES: usize = 512;
const MAX_COMPONENTS: usize = 16;

// Lowercase Windows key -> exact spelling and file identity.
// A directory has no byte identity and must be implied by a listed file.
type ExpectedTree<'a> = BTreeMap<String, (&'a str, Option<HashedInput>)>;

fn parse_list(text: &str) -> Result<ExpectedTree<'_>, ()> {
    let mut expected = ExpectedTree::new();
    if text.is_empty() {
        return Err(());
    }
    for (index, line) in text.lines().enumerate() {
        let (sha256, rest) = line.split_once('\t').ok_or(())?;
        let (size, path) = rest.split_once('\t').ok_or(())?;
        if index >= MAX_FILES
            || !valid_digest(sha256)
            || size.starts_with('0')
            || !size.bytes().all(|b| b.is_ascii_digit())
            || path.len() > MAX_PATH_BYTES
            || path.split('/').count() > MAX_COMPONENTS
        {
            return Err(());
        }
        let length = size.parse::<u64>().map_err(|_| ())?;
        if length > MAX_STAGED_FILE_BYTES {
            return Err(());
        }
        reject_non_local_path_text(path)?;
        let key = windows_path_key(path).ok_or(())?;
        let content = HashedInput {
            sha256: sha256.to_owned(),
            length,
        };
        if expected.insert(key, (path, Some(content))).is_some() {
            return Err(());
        }
        let mut child = path;
        while let Some((parent, _)) = child.rsplit_once('/') {
            let (original, file) = expected
                .entry(parent.to_ascii_lowercase())
                .or_insert((parent, None));
            if *original != parent || file.is_some() {
                return Err(());
            }
            child = parent;
        }
    }
    Ok(expected)
}

fn check_tree(root: &Path, mut expected: ExpectedTree<'_>) -> std::io::Result<()> {
    use std::io::ErrorKind::InvalidData;

    check_parent_directories(root)?;
    let mut pending = vec![(root.to_owned(), "")];
    while let Some((dir, prefix)) = pending.pop() {
        let metadata = fs::symlink_metadata(&dir)?;
        if linked(&metadata) || !metadata.is_dir() {
            return Err(InvalidData.into());
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().into_string().map_err(|_| InvalidData)?;
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            // Never descend into an unexpected directory. Consume each
            // expected key exactly once, including across case aliases.
            let (spelling, content) = expected
                .remove(&relative.to_ascii_lowercase())
                .ok_or(InvalidData)?;
            if relative != spelling {
                return Err(InvalidData.into());
            }
            match content {
                Some(required) => {
                    if hash_staged_file(&entry.path()).map_err(|_| InvalidData)? != required {
                        return Err(InvalidData.into());
                    }
                }
                None => pending.push((entry.path(), spelling)),
            }
        }
    }
    if !expected.is_empty() {
        return Err(InvalidData.into());
    }
    Ok(())
}

/// Compare a static local expanded tree to an external trusted list.
/// This checks file membership and bytes, not authenticity or license coverage.
pub fn verify_tree(list: &Path, root: &Path) -> Result<(), PackageInputError> {
    use PackageInputError::{InvalidFileList, TreeMismatch};
    reject_non_local_path(list).map_err(|_| InvalidFileList)?;
    reject_non_local_path(root).map_err(|_| TreeMismatch)?;
    let bytes = read_bounded(list, MAX_LIST_BYTES).map_err(|_| InvalidFileList)?;
    let normalized = normalize_spec_line_endings(&bytes).map_err(|_| InvalidFileList)?;
    let text = std::str::from_utf8(&normalized).map_err(|_| InvalidFileList)?;
    let expected = parse_list(text).map_err(|_| InvalidFileList)?;
    check_tree(root, expected).map_err(|_| TreeMismatch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_list_rejects_malformed_entries_and_aliases() {
        let hash = "a".repeat(64);
        let line = |path: &str| format!("{hash}\t3\t{path}");
        assert!(parse_list(&line("licenses/NOTICE.md")).is_ok());
        assert!(parse_list("").is_err());
        for path in [
            "",
            "/root",
            "../escape",
            "dir/./file",
            "dir//file",
            "dir/",
            "dir\\file",
            "C:/member",
            "stream:ads",
            "AUX.txt",
            "COM0",
            "file.",
            "file ",
            "x\ty",
            "é",
        ] {
            assert!(parse_list(&line(path)).is_err());
        }
        for (first, second) in [
            ("a", "a"),
            ("a", "A"),
            ("Dir/a", "dir/b"),
            ("a", "a/b"),
            ("a/b", "a"),
        ] {
            assert!(parse_list(&format!("{}\n{}", line(first), line(second))).is_err());
        }
        for size in [
            "0",
            "01",
            "+1",
            "-1",
            "1 ",
            "1073741825",
            "18446744073709551616",
        ] {
            assert!(parse_list(&format!("{hash}\t{size}\tfile")).is_err());
        }
        for digest in ["a".repeat(63), "X".repeat(64), hash.to_uppercase()] {
            assert!(parse_list(&format!("{digest}\t1\tfile")).is_err());
        }
        assert!(parse_list(&format!("{}\n\n", line("a"))).is_err());
        assert!(parse_list(&line(&"a".repeat(MAX_PATH_BYTES + 1))).is_err());
        assert!(parse_list(&line(&format!("{}f", "a/".repeat(MAX_COMPONENTS)))).is_err());
        let mut full = String::new();
        for i in 0..MAX_FILES {
            full.push_str(&format!("{hash}\t1\t{i}\n"));
        }
        assert!(parse_list(&full).is_ok());
        full.push_str(&line("overflow"));
        assert!(parse_list(&full).is_err());
    }
}
