//! Per-caller list of exits and the selected one (pure model).
//!
//! Holds only non-secret metadata. The credentials of each exit live in their
//! own stored blobs, keyed by [`ExitId`]; that storage is a later change. The
//! list never picks an exit for the user: `add` does not select, removing the
//! selected exit clears the selection instead of moving it, and ids are never
//! reused.
//!
//! Imported names come from files and subscriptions the user does not control,
//! so they are bounded and refused if they hold control or bidirectional
//! formatting characters.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::protocol::CountryCode;

/// Most exits one list holds.
pub const MAX_EXITS: usize = 64;
/// Largest stored form accepted by [`ExitList::from_json`].
pub const MAX_JSON_BYTES: usize = 64 * 1024;

const MAX_NAME_CHARS: usize = 64;
const MAX_PROTOCOL_CHARS: usize = 32;
/// Largest id number; ids are `e` plus at most nine digits.
const MAX_SEQ: u32 = 999_999_999;
const FORMAT_VERSION: u8 = 1;

/// Why an operation on the list was refused. Never carries the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitError {
    /// The list already holds [`MAX_EXITS`] entries.
    ListFull,
    /// No more ids can be issued.
    IdsExhausted,
    /// The name is empty, too long, or holds forbidden characters.
    BadName,
    /// The protocol label is empty, too long, or not `[a-z0-9-]`.
    BadProtocol,
    /// No entry has that id.
    NotFound,
    /// The stored form is malformed or breaks a list invariant.
    Invalid,
    /// The stored form is larger than [`MAX_JSON_BYTES`].
    TooLarge,
}

impl fmt::Display for ExitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ListFull => "exit list is full",
            Self::IdsExhausted => "exit ids are exhausted",
            Self::BadName => "exit name is not acceptable",
            Self::BadProtocol => "exit protocol label is not acceptable",
            Self::NotFound => "no such exit",
            Self::Invalid => "stored exit list is invalid",
            Self::TooLarge => "stored exit list is too large",
        })
    }
}

impl std::error::Error for ExitError {}

/// Stable id of one exit: `e` and a decimal number without leading zeros.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitId(u32);

impl ExitId {
    /// Parses the canonical text form, e.g. `e12`.
    pub fn parse(s: &str) -> Option<Self> {
        let digits = s.strip_prefix('e')?;
        let plain = (1..=9).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
        if !plain {
            return None;
        }
        let seq: u32 = digits.parse().ok()?;
        (seq > 0 && seq <= MAX_SEQ && seq.to_string() == digits).then_some(Self(seq))
    }

    /// The number part.
    pub fn seq(self) -> u32 {
        self.0
    }
}

impl fmt::Display for ExitId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "e{}", self.0)
    }
}

impl Serialize for ExitId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ExitId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::parse(&s).ok_or_else(|| serde::de::Error::custom("not an exit id"))
    }
}

/// How an exit was imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitKind {
    /// An exit file: a landing with its own `check_url`.
    LandingFile,
    /// A node taken from a subscription link.
    LinkNode,
}

impl ExitKind {
    /// Whether the interface may call a passed check "your landing". That
    /// wording is only true for an exit file; a subscription node has no
    /// `check_url` and is shown as an unverified exit.
    pub fn claims_own_landing(self) -> bool {
        matches!(self, Self::LandingFile)
    }
}

/// One exit's metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExitEntry {
    pub id: ExitId,
    pub kind: ExitKind,
    /// Display name, trimmed, at most 64 characters.
    pub name: String,
    /// Protocol family label, e.g. `vless-reality`.
    pub protocol: String,
    /// Estimated country of the exit's address, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<CountryCode>,
    /// Import time, seconds since the Unix epoch, supplied by the caller.
    pub imported_at: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: u8,
    next_seq: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selected: Option<ExitId>,
    entries: Vec<ExitEntry>,
}

/// The exits a caller has imported and which one is selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitList {
    entries: Vec<ExitEntry>,
    selected: Option<ExitId>,
    next_seq: u32,
}

impl Default for ExitList {
    fn default() -> Self {
        Self::new()
    }
}

impl ExitList {
    /// An empty list.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            selected: None,
            next_seq: 1,
        }
    }

    /// Adds an exit and returns its id. Never changes the selection.
    pub fn add(
        &mut self,
        kind: ExitKind,
        name: &str,
        protocol: &str,
        country: Option<CountryCode>,
        imported_at: u64,
    ) -> Result<ExitId, ExitError> {
        if self.entries.len() >= MAX_EXITS {
            return Err(ExitError::ListFull);
        }
        let name = name.trim();
        if !name_ok(name) {
            return Err(ExitError::BadName);
        }
        if !protocol_ok(protocol) {
            return Err(ExitError::BadProtocol);
        }
        if self.next_seq > MAX_SEQ {
            return Err(ExitError::IdsExhausted);
        }
        let id = ExitId(self.next_seq);
        self.next_seq += 1;
        self.entries.push(ExitEntry {
            id,
            kind,
            name: name.to_string(),
            protocol: protocol.to_string(),
            country,
            imported_at,
        });
        Ok(id)
    }

    /// Removes an exit. If it was selected, nothing is selected afterwards.
    pub fn remove(&mut self, id: ExitId) -> Result<ExitEntry, ExitError> {
        let pos = self.position(id).ok_or(ExitError::NotFound)?;
        if self.selected == Some(id) {
            self.selected = None;
        }
        Ok(self.entries.remove(pos))
    }

    /// Selects an exit.
    pub fn select(&mut self, id: ExitId) -> Result<(), ExitError> {
        self.position(id).ok_or(ExitError::NotFound)?;
        self.selected = Some(id);
        Ok(())
    }

    /// Sets or clears the estimated country of an exit.
    pub fn set_country(
        &mut self,
        id: ExitId,
        country: Option<CountryCode>,
    ) -> Result<(), ExitError> {
        let pos = self.position(id).ok_or(ExitError::NotFound)?;
        if let Some(entry) = self.entries.get_mut(pos) {
            entry.country = country;
        }
        Ok(())
    }

    /// The selected exit, if any.
    pub fn selected(&self) -> Option<&ExitEntry> {
        self.get(self.selected?)
    }

    /// One exit by id.
    pub fn get(&self, id: ExitId) -> Option<&ExitEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// All exits, in import order.
    pub fn entries(&self) -> &[ExitEntry] {
        &self.entries
    }

    /// Number of exits.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when the list holds no exit.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The stored form.
    pub fn to_json(&self) -> Result<Vec<u8>, ExitError> {
        let stored = Stored {
            version: FORMAT_VERSION,
            next_seq: self.next_seq,
            selected: self.selected,
            entries: self.entries.clone(),
        };
        let bytes = serde_json::to_vec(&stored);
        bytes.map_err(|_| ExitError::Invalid)
    }

    /// Reads the stored form and re-checks every list invariant.
    pub fn from_json(bytes: &[u8]) -> Result<Self, ExitError> {
        if bytes.len() > MAX_JSON_BYTES {
            return Err(ExitError::TooLarge);
        }
        let parsed = serde_json::from_slice::<Stored>(bytes);
        let Ok(stored) = parsed else {
            return Err(ExitError::Invalid);
        };
        if stored.version != FORMAT_VERSION
            || stored.entries.len() > MAX_EXITS
            || stored.next_seq == 0
            || stored.next_seq > MAX_SEQ + 1
        {
            return Err(ExitError::Invalid);
        }
        let mut seen = HashSet::new();
        for e in &stored.entries {
            let fresh = seen.insert(e.id.seq());
            let in_range = e.id.seq() < stored.next_seq;
            if !fresh || !in_range || !name_ok(&e.name) || !protocol_ok(&e.protocol) {
                return Err(ExitError::Invalid);
            }
        }
        let selected_known = stored.selected.is_none_or(|id| seen.contains(&id.seq()));
        if !selected_known {
            return Err(ExitError::Invalid);
        }
        Ok(Self {
            entries: stored.entries,
            selected: stored.selected,
            next_seq: stored.next_seq,
        })
    }

    fn position(&self, id: ExitId) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }
}

/// Turns any text into an acceptable name: forbidden characters dropped,
/// trimmed, cut to the limit; `exit` if nothing is left.
pub fn clean_name(raw: &str) -> String {
    let kept: String = raw.chars().filter(|c| !forbidden_char(*c)).collect();
    let cut: String = kept.trim().chars().take(MAX_NAME_CHARS).collect();
    let name = cut.trim();
    if name.is_empty() {
        "exit".to_string()
    } else {
        name.to_string()
    }
}

fn name_ok(name: &str) -> bool {
    let n = name.chars().count();
    (1..=MAX_NAME_CHARS).contains(&n) && name == name.trim() && !name.chars().any(forbidden_char)
}

/// Control characters and the bidirectional formatting characters that can
/// make a name display differently from its stored order.
fn forbidden_char(c: char) -> bool {
    match c {
        '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => true,
        _ => c.is_control(),
    }
}

fn protocol_ok(p: &str) -> bool {
    let plain = p
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    (1..=MAX_PROTOCOL_CHARS).contains(&p.len()) && plain
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const T0: u64 = 1_766_400_000;

    fn cc(s: &str) -> CountryCode {
        CountryCode::parse(s).unwrap()
    }

    fn add(list: &mut ExitList, name: &str) -> ExitId {
        let added = list.add(ExitKind::LandingFile, name, "ss-aead", None, T0);
        added.unwrap()
    }

    fn try_name(name: &str) -> Result<ExitId, ExitError> {
        let mut list = ExitList::new();
        list.add(ExitKind::LinkNode, name, "ss-aead", None, T0)
    }

    fn try_protocol(protocol: &str) -> Result<ExitId, ExitError> {
        let mut list = ExitList::new();
        list.add(ExitKind::LinkNode, "n", protocol, None, T0)
    }

    fn load_err(bytes: &[u8]) -> ExitError {
        ExitList::from_json(bytes).unwrap_err()
    }

    fn base_list() -> ExitList {
        let mut list = ExitList::new();
        let a = add(&mut list, "tokyo");
        let b = list.add(ExitKind::LinkNode, "paris", "hysteria2", None, T0);
        let b = b.unwrap();
        add(&mut list, "oslo");
        list.set_country(a, Some(cc("jp"))).unwrap();
        list.select(b).unwrap();
        list
    }

    fn base_json() -> serde_json::Value {
        let bytes = base_list().to_json().unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    fn assert_invalid(mutate: impl FnOnce(&mut serde_json::Value)) {
        let mut v = base_json();
        mutate(&mut v);
        let bytes = serde_json::to_vec(&v).unwrap();
        assert_eq!(load_err(&bytes), ExitError::Invalid);
    }

    #[test]
    fn add_never_selects_and_ids_are_sequential() {
        let mut list = ExitList::new();
        assert!(list.is_empty());
        let a = add(&mut list, "tokyo");
        let b = add(&mut list, "paris");
        assert_eq!(a.to_string(), "e1");
        assert_eq!(b.to_string(), "e2");
        assert_eq!(list.len(), 2);
        assert!(list.selected().is_none());
        assert_eq!(list.entries().len(), 2);
    }

    #[test]
    fn removing_the_selected_exit_clears_the_selection() {
        let mut list = ExitList::new();
        let a = add(&mut list, "tokyo");
        let b = add(&mut list, "paris");
        list.select(b).unwrap();
        assert_eq!(list.selected().unwrap().name, "paris");

        list.remove(a).unwrap();
        assert_eq!(list.selected().unwrap().id, b);

        let removed = list.remove(b).unwrap();
        assert_eq!(removed.name, "paris");
        assert!(list.selected().is_none());
        assert_eq!(list.remove(b).unwrap_err(), ExitError::NotFound);
    }

    #[test]
    fn ids_are_never_reused() {
        let mut list = ExitList::new();
        let a = add(&mut list, "tokyo");
        list.remove(a).unwrap();
        let b = add(&mut list, "paris");
        assert_eq!(b.to_string(), "e2");
    }

    #[test]
    fn unknown_ids_are_refused() {
        let mut list = ExitList::new();
        let ghost = ExitId::parse("e99").unwrap();
        assert_eq!(list.select(ghost).unwrap_err(), ExitError::NotFound);
        assert_eq!(list.remove(ghost).unwrap_err(), ExitError::NotFound);
        let set = list.set_country(ghost, None);
        assert_eq!(set.unwrap_err(), ExitError::NotFound);
        assert!(list.get(ghost).is_none());
    }

    #[test]
    fn country_can_be_set_and_cleared() {
        let mut list = ExitList::new();
        let a = add(&mut list, "tokyo");
        assert_eq!(list.get(a).unwrap().country, None);
        list.set_country(a, Some(cc("nl"))).unwrap();
        assert_eq!(list.get(a).unwrap().country, Some(cc("NL")));
        list.set_country(a, None).unwrap();
        assert_eq!(list.get(a).unwrap().country, None);
    }

    #[test]
    fn the_list_is_bounded() {
        let mut list = ExitList::new();
        for i in 0..MAX_EXITS {
            add(&mut list, &format!("n{i}"));
        }
        let overflow = list.add(ExitKind::LinkNode, "x", "ss-aead", None, T0);
        assert_eq!(overflow.unwrap_err(), ExitError::ListFull);
        assert_eq!(list.len(), MAX_EXITS);
    }

    #[test]
    fn names_are_checked_and_trimmed() {
        for bad in "|   |line\nbreak|bell\u{7}|\u{202e}evil|a\u{2066}b".split('|') {
            let err = try_name(bad).unwrap_err();
            assert_eq!(err, ExitError::BadName, "{bad:?}");
        }
        let long = "x".repeat(65);
        assert_eq!(try_name(&long).unwrap_err(), ExitError::BadName);
        assert!(try_name(&"x".repeat(64)).is_ok());
        assert!(try_name("东京-01").is_ok());

        let mut list = ExitList::new();
        let id = add(&mut list, "  tokyo ");
        assert_eq!(list.get(id).unwrap().name, "tokyo");
    }

    #[test]
    fn cleaned_names_are_always_acceptable() {
        assert_eq!(clean_name("  tokyo "), "tokyo");
        assert_eq!(clean_name("a\u{202e}b\nc"), "abc");
        assert_eq!(clean_name(" \u{7} "), "exit");
        let long = clean_name(&"x ".repeat(80));
        assert!(try_name(&long).is_ok());
    }

    #[test]
    fn protocol_labels_are_checked() {
        for bad in "|Vless|vless reality|vless_reality".split('|') {
            let err = try_protocol(bad).unwrap_err();
            assert_eq!(err, ExitError::BadProtocol, "{bad:?}");
        }
        let long = "x".repeat(33);
        assert_eq!(try_protocol(&long).unwrap_err(), ExitError::BadProtocol);
        assert!(try_protocol("hysteria2").is_ok());
        assert!(try_protocol("vless-reality").is_ok());
    }

    #[test]
    fn exit_ids_parse_only_in_canonical_form() {
        for good in "e1|e12|e999999999".split('|') {
            let id = ExitId::parse(good).unwrap();
            assert_eq!(id.to_string(), good);
        }
        for bad in "|e|e0|e01|x1|E1|e-1|e+1|e1 |e1234567890".split('|') {
            assert!(ExitId::parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn only_exit_files_may_be_called_your_landing() {
        assert!(ExitKind::LandingFile.claims_own_landing());
        assert!(!ExitKind::LinkNode.claims_own_landing());
    }

    #[test]
    fn the_stored_form_round_trips() {
        let list = base_list();
        let bytes = list.to_json().unwrap();
        let back = ExitList::from_json(&bytes).unwrap();
        assert_eq!(back, list);
        assert_eq!(back.selected().unwrap().name, "paris");
        assert_eq!(back.entries()[0].country, Some(cc("JP")));
        let again = back.to_json().unwrap();
        assert_eq!(again, bytes);
    }

    #[test]
    fn an_empty_list_round_trips() {
        let bytes = ExitList::new().to_json().unwrap();
        assert_eq!(ExitList::from_json(&bytes).unwrap(), ExitList::new());
    }

    #[test]
    fn the_stored_form_is_rechecked_on_load() {
        assert_invalid(|v| v["extra"] = json!(1));
        assert_invalid(|v| v["version"] = json!(2));
        assert_invalid(|v| v["selected"] = json!("e9"));
        assert_invalid(|v| v["selected"] = json!("tokyo"));
        assert_invalid(|v| v["next_seq"] = json!(0));
        assert_invalid(|v| v["next_seq"] = json!(1));
        assert_invalid(|v| v["next_seq"] = json!(1_000_000_001u32));
        assert_invalid(|v| v["entries"][0]["name"] = json!(" padded "));
        assert_invalid(|v| v["entries"][0]["name"] = json!("bad\nname"));
        assert_invalid(|v| v["entries"][0]["protocol"] = json!("Bad Proto"));
        assert_invalid(|v| v["entries"][0]["country"] = json!("NLD"));
        assert_invalid(|v| v["entries"][0]["secret"] = json!("x"));
        assert_invalid(|v| {
            let first = v["entries"][0]["id"].clone();
            v["entries"][1]["id"] = first;
        });
        assert_invalid(|v| v["entries"][0]["id"] = json!("e0"));
    }

    #[test]
    fn oversized_or_garbled_input_is_refused() {
        let big = vec![b' '; MAX_JSON_BYTES + 1];
        assert_eq!(load_err(&big), ExitError::TooLarge);
        assert_eq!(load_err(b"not json"), ExitError::Invalid);

        let mut entries = Vec::new();
        for i in 1..=MAX_EXITS + 1 {
            entries.push(json!({
                "id": format!("e{i}"),
                "kind": "link_node",
                "name": "n",
                "protocol": "ss-aead",
                "imported_at": 1
            }));
        }
        let doc = json!({"version": 1, "next_seq": 100, "entries": entries});
        let bytes = serde_json::to_vec(&doc).unwrap();
        assert_eq!(load_err(&bytes), ExitError::Invalid);
    }

    #[test]
    fn errors_never_echo_the_input() {
        let err = try_name("secret-\nname").unwrap_err();
        assert!(!err.to_string().contains("secret-name"));
    }
}
