//! Accelerator subscription parser.
//!
//! This crate parses Clash YAML `proxies:` lists and share-link text
//! (`ss://`, `vmess://`, `vless://`, `trojan://`, `hysteria2://`, `hy2://`).
//! Clash YAML `type: anytls` is also accepted as a front hop. Rules, rule
//! providers, and proxy groups are ignored. Parsed nodes are front-hop
//! candidates only; they are never treated as landings.
//!
//! Shadowsocks entries that set `plugin`, `plugin-opts`, or a non-TCP `network`
//! are skipped the same way (those fields are read only to filter, not stored).
//! AnyTLS entries missing a required field (`name`, `server`, `port`,
//! `password`) or carrying mTLS (`tls-cert` / `tls-key`) are recorded in
//! [`ParseResult::skipped`] with a reason. Unsupported types such as
//! `wireguard` or `ssh` are recorded the same way. They are not offered as
//! manual nodes and are not dropped silently.

mod base64;
mod sha256;

use std::fs;
use std::path::Path;
use std::time::SystemTime;

use std::collections::BTreeMap;

use nextfo_core::secret::{
    zero_string as zero_string_capacity, zero_vec as zero_bytes_capacity, SecretBytes,
};
use nextfo_core::{NodeId, ProxyKind, ProxyNode, Secret, VlessRealityFront, VlessWsOpts};
use serde::de::{self, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, VariantAccess, Visitor};
use serde::Deserialize;
use thiserror::Error;
use url::Url;

fn zero_option_string(value: &mut Option<String>) {
    if let Some(inner) = value {
        zero_string_capacity(inner);
    }
}

/// Zeroes every string inside a YAML value tree in place.
fn zero_yaml_value(value: &mut serde_yaml::Value) {
    match value {
        serde_yaml::Value::String(inner) => zero_string_capacity(inner),
        serde_yaml::Value::Sequence(items) => {
            for item in items {
                zero_yaml_value(item);
            }
        }
        serde_yaml::Value::Mapping(mapping) => {
            for (_key, item) in mapping.iter_mut() {
                // Keys cannot be mutated through this iterator; they
                // are field names in every tree this is applied to.
                zero_yaml_value(item);
            }
        }
        serde_yaml::Value::Tagged(tagged) => zero_yaml_value(&mut tagged.value),
        _ => {}
    }
}

/// Zeroes every string inside a JSON value tree in place.
fn zero_json_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(inner) => zero_string_capacity(inner),
        serde_json::Value::Array(items) => {
            for item in items {
                zero_json_value(item);
            }
        }
        serde_json::Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                // Keys are not secret-bearing here (vmess field names)
                // and cannot be mutated through the map iterator.
                let _ = key;
                zero_json_value(item);
            }
        }
        _ => {}
    }
}

/// Zeroes decoded share-link query pairs (they can carry a Reality
/// public key or an obfs password) once node fields are cloned out.
fn zero_query_pairs(pairs: &mut [(String, String)]) {
    for (key, value) in pairs {
        zero_string_capacity(key);
        zero_string_capacity(value);
    }
}

/// Errors raised while parsing a subscription body.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SubError {
    /// The text was not valid YAML when a Clash document was expected.
    /// Payload is position only ("line L, column C"): the serde message
    /// can quote the offending scalar, which may be a misplaced secret
    /// (C-28), so it must never be carried here.
    #[error("invalid yaml: {0}")]
    InvalidYaml(String),
    /// The document had no `proxies` list and was not share-link text.
    #[error("no proxies found")]
    NoProxies,
    /// A share link could not be parsed. Retained for API compatibility;
    /// per-line failures are reported as [`SkippedNode`] entries instead
    /// of aborting the whole file.
    #[error("invalid share link: {0}")]
    InvalidShareLink(String),
    /// The file could not be read or was not UTF-8.
    #[error("io error: {0}")]
    Io(String),
    /// The input exceeded the size or node-count limit (C-16).
    #[error("subscription too large")]
    TooLarge,
}

/// Largest subscription body accepted, aligned with the service's
/// client-file cap (C-16).
pub const MAX_SUBSCRIPTION_BYTES: usize = 4 * 1024 * 1024;
/// Largest number of entries (nodes + skipped) accepted (C-16).
pub const MAX_SUBSCRIPTION_ENTRIES: usize = 4096;

/// A proxy type that was recognized but is not a supported front-hop node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedNode {
    /// Display name, if one was present.
    pub name: Option<String>,
    /// Original type name (`wireguard`, `ssh`, ...).
    pub type_name: String,
    /// Why the entry was skipped.
    pub reason: String,
}

/// Result of parsing a subscription body.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParseResult {
    /// Supported accelerator nodes.
    pub nodes: Vec<ProxyNode>,
    /// Unsupported or skipped entries, each with a reason.
    pub skipped: Vec<SkippedNode>,
}

/// In-memory subscription cache.
///
/// A failed refresh keeps the last successful `nodes` / `skipped` / timestamp
/// and only records [`SubscriptionCache::last_error`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SubscriptionCache {
    /// Nodes from the last successful parse.
    pub nodes: Vec<ProxyNode>,
    /// Skipped entries from the last successful parse.
    pub skipped: Vec<SkippedNode>,
    /// Time of the last successful refresh, if any.
    pub last_success_at: Option<SystemTime>,
    /// Error from the most recent failed refresh, if any.
    pub last_error: Option<String>,
}

impl SubscriptionCache {
    /// Replaces the cache with a successful parse and clears `last_error`.
    ///
    /// An all-skipped parse (no usable nodes, at least one skipped entry)
    /// never replaces a non-empty cache (C-10): a garbage refresh body
    /// that happens to parse must not wipe the last good nodes. The
    /// refusal is recorded in `last_error`; nodes, skipped and the
    /// success timestamp keep their previous values.
    pub fn apply_success(&mut self, parsed: ParseResult, at: SystemTime) {
        if parsed.nodes.is_empty() && !parsed.skipped.is_empty() && !self.nodes.is_empty() {
            self.last_error =
                Some("refresh produced no usable nodes; keeping previous nodes".to_string());
            return;
        }
        self.nodes = parsed.nodes;
        self.skipped = parsed.skipped;
        self.last_success_at = Some(at);
        self.last_error = None;
    }

    /// Records a refresh failure without dropping the last successful nodes.
    pub fn apply_failure(&mut self, error: impl Into<String>) {
        self.last_error = Some(error.into());
    }
}

/// Masks everything in a subscription URL that could carry a token:
/// username, password, path segments, query values and the fragment.
/// Only scheme, host, port and query keys survive, which is enough to
/// identify the endpoint in a log line (C-9).
///
/// Example: `https://sub.example.com/path?token=secret-value`
/// becomes `https://sub.example.com/•••?token=•••`.
///
/// Input that does not parse as a URL is reduced to a scheme/host
/// skeleton when one is recognizable, and to `•••` otherwise; it is
/// never echoed back verbatim.
pub fn mask_subscription_url(raw: &str) -> String {
    match Url::parse(raw) {
        Ok(url) => reconstruct_masked(&url),
        Err(_) => mask_unparsed_skeleton(raw),
    }
}

fn reconstruct_masked(url: &Url) -> String {
    let mut out = String::new();
    out.push_str(url.scheme());
    out.push_str("://");
    if !url.username().is_empty() {
        out.push_str("•••");
        if url.password().is_some() {
            out.push_str(":•••");
        }
        out.push('@');
    }
    if let Some(host) = url.host_str() {
        out.push_str(host);
    }
    if let Some(port) = url.port() {
        out.push(':');
        out.push_str(&port.to_string());
    }
    // Path segments routinely embed subscription tokens
    // (`/sub/<token>`), so no segment survives.
    for segment in url.path().split('/') {
        if !segment.is_empty() {
            out.push_str("/•••");
        }
    }
    if url.query().is_some() {
        let masked = url
            .query_pairs()
            .map(|(key, value)| {
                if value.is_empty() {
                    // A bare pair may itself be the token.
                    "•••".to_string()
                } else {
                    format!("{key}=•••")
                }
            })
            .collect::<Vec<_>>()
            .join("&");
        out.push('?');
        out.push_str(&masked);
    }
    // The fragment is dropped entirely: it is a common token carrier
    // and never identifies the endpoint.
    out
}

/// Best-effort scheme/host skeleton for input `Url::parse` rejected.
/// Anything beyond the authority (userinfo, path, query, fragment) is
/// discarded; unrecognizable input collapses to `•••`.
fn mask_unparsed_skeleton(raw: &str) -> String {
    let Some((scheme, rest)) = raw.split_once("://") else {
        return "•••".to_string();
    };
    let scheme_ok = !scheme.is_empty()
        && scheme.as_bytes()[0].is_ascii_alphabetic()
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
    if !scheme_ok {
        return "•••".to_string();
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // Strip any userinfo: only the host[:port] tail may survive.
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host_ok = !host_port.is_empty()
        && host_port
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'));
    if !host_ok {
        return "•••".to_string();
    }
    format!("{}://{}", scheme.to_ascii_lowercase(), host_port)
}

/// Parses a subscription file from a path, auto-detecting Clash YAML vs share links.
pub fn parse_path(path: &Path) -> Result<ParseResult, SubError> {
    let file = fs::File::open(path).map_err(|e| SubError::Io(e.to_string()))?;
    let bytes = SecretBytes::read_prefix(file, MAX_SUBSCRIPTION_BYTES)
        .map_err(|e| SubError::Io(e.to_string()))?;
    if bytes.len() > MAX_SUBSCRIPTION_BYTES {
        return Err(SubError::TooLarge);
    }
    let text = std::str::from_utf8(&bytes).map_err(|e| SubError::Io(e.to_string()))?;
    parse_subscription(text)
}

/// Auto-detects Clash YAML (`proxies:`) versus share-link text.
pub fn parse_subscription(text: &str) -> Result<ParseResult, SubError> {
    if text.len() > MAX_SUBSCRIPTION_BYTES {
        return Err(SubError::TooLarge);
    }
    let text = text.trim_start_matches('\u{feff}').trim();
    if looks_like_share_links(text) {
        return parse_share_links(text);
    }
    // A single Base64 envelope around a share-link list, possibly line-wrapped.
    // Bound the input before allocation and never pass opaque credentials to YAML errors.
    if !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=_-\r\n".contains(&b))
    {
        let compact = SecretBytes::from(
            text.bytes()
                .filter(|b| !matches!(b, b'\r' | b'\n'))
                .collect::<Vec<_>>(),
        );
        let decoded = SecretBytes::from(
            base64::decode(std::str::from_utf8(&compact).map_err(|_| SubError::NoProxies)?)
                .map_err(|_| SubError::NoProxies)?,
        );
        let links = std::str::from_utf8(&decoded)
            .map_err(|_| SubError::NoProxies)?
            .trim_start_matches('\u{feff}');
        if !looks_like_share_links(links) {
            return Err(SubError::NoProxies);
        }
        return parse_share_links(links);
    }
    parse_clash_yaml(text)
}

#[test]
fn outer_base64_subscription_is_bounded_and_not_recursive() {
    let encoded = "c3M6Ly9hZXMtMTI4LWdjbTpmaXh0dXJlQGZyb250LmludmFsaWQ6NDQzI2RlbW8=";
    let parsed =
        parse_subscription(&format!("\u{feff}{}\r\n{}", &encoded[..24], &encoded[24..])).unwrap();
    assert_eq!(parsed.nodes.len(), 1);
    assert_eq!(parsed.nodes[0].name, "demo");
    assert!(parse_subscription(
        "YzNNNkx5OWhaWE10TVRJNExXZGpiVHBtYVhoMGRYSmxRR1p5YjI1MExtbHVkbUZzYVdRNk5EUXpJMlJsYlc4PQ=="
    )
    .is_err());
    assert!(parse_subscription("bm90IGEgc3Vic2NyaXB0aW9u").is_err());
    assert!(parse_subscription(&format!("{encoded}=")).is_err());
}

fn looks_like_share_links(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim();
        share_scheme(trimmed).is_some()
    })
}

fn share_scheme(line: &str) -> Option<&str> {
    const SCHEMES: &[&str] = &[
        "ss://",
        "vmess://",
        "vless://",
        "trojan://",
        "hysteria2://",
        "hy2://",
        "wireguard://",
        "ssh://",
        "ssr://",
    ];
    SCHEMES
        .iter()
        .copied()
        .find(|scheme| starts_with_ignore_ascii(line, scheme))
}

fn starts_with_ignore_ascii(line: &str, prefix: &str) -> bool {
    line.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// Parses a Clash YAML document, honoring only the `proxies:` list.
pub fn parse_clash_yaml(text: &str) -> Result<ParseResult, SubError> {
    // P1-28: entries deserialize one at a time from `Value`, so one
    // entry with a field type mismatch (e.g. `name: [..]`,
    // `cipher: {..}`) is skipped with a reason instead of aborting
    // the whole document and discarding every usable node. Only a
    // structurally invalid document (not YAML, `proxies` not a list)
    // still fails the parse as a whole.
    let doc = parse_clash_doc(text)?;
    let Some(proxies) = doc.proxies else {
        return Err(SubError::NoProxies);
    };
    let mut result = ParseResult::default();
    for mut entry_value in proxies {
        let (name, type_name) = clash_entry_label(&entry_value);
        let is_mapping = match &entry_value {
            serde_yaml::Value::Mapping(_) => true,
            serde_yaml::Value::Tagged(tagged) => {
                matches!(tagged.value, serde_yaml::Value::Mapping(_))
            }
            _ => false,
        };
        if !is_mapping {
            skip(
                &mut result,
                name,
                type_name,
                "invalid proxy entry: not a mapping".to_string(),
            );
            continue;
        }
        // Anchored common fields (`<<: *anchor`) must merge the same
        // way they did when the whole document deserialized at once.
        if entry_value.apply_merge().is_err() {
            skip(
                &mut result,
                name,
                type_name,
                "invalid proxy entry: bad merge key".to_string(),
            );
            continue;
        }
        match serde_yaml::from_value::<ClashProxy>(entry_value) {
            Ok(mut entry) => {
                ingest_clash_entry(&entry, &mut result);
                // P1-31: node fields are clones; the entry's own
                // password/uuid/key strings must not drop unzeroed.
                zero_clash_entry(&mut entry);
            }
            // The serde error is not echoed: it can quote the offending
            // value, which may be a password.
            Err(_) => skip(
                &mut result,
                name,
                type_name,
                "invalid proxy entry: field type mismatch".to_string(),
            ),
        }
    }
    dedup_nodes(&mut result);
    Ok(result)
}

/// Deepest YAML nesting accepted inside a proxy entry (C-30). Real
/// entries nest a handful of levels (`ws-opts.headers`); the cap
/// stops parser/visitor recursion long before stack limits.
const MAX_YAML_ENTRY_DEPTH: usize = 64;
/// Budget for the expanded entry tree (C-30): one unit per node plus
/// one per string byte, summed over all entries. A non-alias
/// document charges at most roughly its own byte size (input is
/// capped at 4 MiB), so 8M units leaves headroom for legitimate
/// merge-anchor expansion while aborting alias blow-ups
/// (`*a` repeated / nested anchors) during materialization instead
/// of after gigabytes of clones. Entry count is separately capped
/// at [`MAX_SUBSCRIPTION_ENTRIES`] during the same pass, so a flat
/// list of 200k aliases to one entry aborts at the cap instead of
/// cloning every copy first (measured: 350 KB of aliases took
/// ~17 s in a debug build before this bound).
const MAX_YAML_EXPANDED_CHARGE: usize = 8 * 1024 * 1024;
/// Cap on alias references in the whole document (C-30), bounding
/// expansion work in sections this parser ignores (`rules:`,
/// `proxy-groups:`), which the entry budget does not charge. The
/// scan is textual, so a `*word` inside a quoted name counts too;
/// the cap is set far above any plausible legitimate count (one
/// merge alias per entry at the entry cap is 4096).
const MAX_YAML_ALIAS_REFS: usize = 32768;
/// Sentinel error message distinguishing budget aborts (reported as
/// [`SubError::TooLarge`]) from structural YAML errors. It carries
/// no input data.
const YAML_TOO_LARGE_SENTINEL: &str = "nextfo-yaml-too-large";

/// Counts `*anchor` alias references textually (C-30). An alias
/// starts after whitespace or a flow indicator and is followed by
/// an anchor-name character.
fn count_yaml_alias_refs(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut count = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'*' {
            continue;
        }
        let prev_ok = i == 0
            || matches!(
                bytes[i - 1],
                b' ' | b'\t' | b'\n' | b'\r' | b'[' | b'{' | b',' | b':'
            );
        let next_ok = bytes
            .get(i + 1)
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'));
        if prev_ok && next_ok {
            count += 1;
        }
    }
    count
}

struct YamlBudget {
    charge: usize,
}

impl YamlBudget {
    fn add<E: de::Error>(&mut self, units: usize) -> Result<(), E> {
        self.charge = self.charge.saturating_add(units);
        if self.charge > MAX_YAML_EXPANDED_CHARGE {
            return Err(E::custom(YAML_TOO_LARGE_SENTINEL));
        }
        Ok(())
    }
}

/// Parses the document shell, materializing proxy entries through
/// the budgeted [`CheckedValueSeed`] visitor (C-30) instead of
/// plain `serde_yaml::Value`, whose alias clones were unbounded
/// until after the whole tree existed. Duplicate mapping keys are
/// rejected in the visitor, matching `Value`'s own behaviour
/// (C-31); unknown top-level sections are skipped unmaterialized.
fn parse_clash_doc(text: &str) -> Result<ClashDoc, SubError> {
    if count_yaml_alias_refs(text) > MAX_YAML_ALIAS_REFS {
        return Err(SubError::TooLarge);
    }
    let mut budget = YamlBudget { charge: 0 };
    let mut documents = serde_yaml::Deserializer::from_str(text);
    let Some(deserializer) = documents.next() else {
        return Err(SubError::NoProxies);
    };
    let doc = ClashDocSeed {
        budget: &mut budget,
    }
    .deserialize(deserializer)
    .map_err(|e: serde_yaml::Error| {
        if e.to_string().contains(YAML_TOO_LARGE_SENTINEL) {
            SubError::TooLarge
        } else {
            SubError::InvalidYaml(match e.location() {
                Some(loc) => format!("line {}, column {}", loc.line(), loc.column()),
                None => "unknown position".to_string(),
            })
        }
    })?;
    if documents.next().is_some() {
        return Err(SubError::InvalidYaml("multiple documents".to_string()));
    }
    Ok(doc)
}

struct ClashDocSeed<'a> {
    budget: &'a mut YamlBudget,
}

impl<'de> DeserializeSeed<'de> for ClashDocSeed<'_> {
    type Value = ClashDoc;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<ClashDoc, D::Error> {
        deserializer.deserialize_map(ClashDocVisitor {
            budget: self.budget,
        })
    }
}

struct ClashDocVisitor<'a> {
    budget: &'a mut YamlBudget,
}

impl<'de> Visitor<'de> for ClashDocVisitor<'_> {
    type Value = ClashDoc;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a Clash YAML mapping")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<ClashDoc, A::Error> {
        let mut proxies: Option<Option<Vec<serde_yaml::Value>>> = None;
        while let Some(key) = map.next_key::<serde_yaml::Value>()? {
            if key.as_str() == Some("proxies") {
                if proxies.is_some() {
                    return Err(de::Error::custom("duplicate field `proxies`"));
                }
                proxies = Some(map.next_value_seed(ProxiesSeed {
                    budget: self.budget,
                })?);
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(ClashDoc {
            proxies: proxies.flatten(),
        })
    }
}

struct ProxiesSeed<'a> {
    budget: &'a mut YamlBudget,
}

impl<'de> DeserializeSeed<'de> for ProxiesSeed<'_> {
    type Value = Option<Vec<serde_yaml::Value>>;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_option(ProxiesVisitor {
            budget: self.budget,
        })
    }
}

struct ProxiesVisitor<'a> {
    budget: &'a mut YamlBudget,
}

impl<'de> Visitor<'de> for ProxiesVisitor<'_> {
    type Value = Option<Vec<serde_yaml::Value>>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a list of proxy entries")
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_some<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_seq(EntriesVisitor {
            budget: self.budget,
        })
    }
}

struct EntriesVisitor<'a> {
    budget: &'a mut YamlBudget,
}

impl<'de> Visitor<'de> for EntriesVisitor<'_> {
    type Value = Option<Vec<serde_yaml::Value>>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a list of proxy entries")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut entries = Vec::new();
        while let Some(entry) = seq.next_element_seed(CheckedValueSeed {
            budget: self.budget,
            depth: 1,
        })? {
            entries.push(entry);
            if entries.len() > MAX_SUBSCRIPTION_ENTRIES {
                return Err(de::Error::custom(YAML_TOO_LARGE_SENTINEL));
            }
        }
        Ok(Some(entries))
    }
}

/// Budgeted `serde_yaml::Value` materialization (C-30): charges
/// every expanded node and string byte against a shared budget,
/// caps nesting depth, and rejects duplicate mapping keys (C-31)
/// the way plain `Value` deserialization did.
struct CheckedValueSeed<'a> {
    budget: &'a mut YamlBudget,
    depth: usize,
}

impl<'de> DeserializeSeed<'de> for CheckedValueSeed<'_> {
    type Value = serde_yaml::Value;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<serde_yaml::Value, D::Error> {
        deserializer.deserialize_any(CheckedValueVisitor {
            budget: self.budget,
            depth: self.depth,
        })
    }
}

struct CheckedValueVisitor<'a> {
    budget: &'a mut YamlBudget,
    depth: usize,
}

impl CheckedValueVisitor<'_> {
    fn check_depth<E: de::Error>(&self) -> Result<(), E> {
        if self.depth > MAX_YAML_ENTRY_DEPTH {
            return Err(E::custom(YAML_TOO_LARGE_SENTINEL));
        }
        Ok(())
    }
}

impl<'de> Visitor<'de> for CheckedValueVisitor<'_> {
    type Value = serde_yaml::Value;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("any YAML value")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
        self.budget.add(1)?;
        Ok(value.into())
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        self.budget.add(1)?;
        Ok(value.into())
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        self.budget.add(1)?;
        Ok(value.into())
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
        self.budget.add(1)?;
        Ok(serde_yaml::Value::Number(value.into()))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        self.budget.add(1 + value.len())?;
        Ok(value.into())
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        self.budget.add(1 + value.len())?;
        Ok(value.into())
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        self.budget.add(1)?;
        Ok(serde_yaml::Value::Null)
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        self.budget.add(1)?;
        Ok(serde_yaml::Value::Null)
    }

    fn visit_some<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        CheckedValueSeed {
            budget: self.budget,
            depth: self.depth,
        }
        .deserialize(deserializer)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        self.check_depth()?;
        self.budget.add(1)?;
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(CheckedValueSeed {
            budget: self.budget,
            depth: self.depth + 1,
        })? {
            items.push(item);
        }
        Ok(serde_yaml::Value::Sequence(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        self.check_depth()?;
        self.budget.add(1)?;
        let mut mapping = serde_yaml::Mapping::new();
        let mut seen_keys: Vec<serde_yaml::Value> = Vec::new();
        while let Some(key) = map.next_key_seed(CheckedValueSeed {
            budget: self.budget,
            depth: self.depth + 1,
        })? {
            let value = map.next_value_seed(CheckedValueSeed {
                budget: self.budget,
                depth: self.depth + 1,
            })?;
            if seen_keys.contains(&key) {
                // Key text is not echoed: it could be a misplaced
                // secret (C-28).
                return Err(de::Error::custom("duplicate mapping key"));
            }
            seen_keys.push(key.clone());
            mapping.insert(key, value);
        }
        Ok(serde_yaml::Value::Mapping(mapping))
    }

    fn visit_enum<A: de::EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
        self.check_depth()?;
        let (tag, variant) = data.variant::<String>()?;
        let value = variant.newtype_variant_seed(CheckedValueSeed {
            budget: self.budget,
            depth: self.depth + 1,
        })?;
        Ok(serde_yaml::Value::Tagged(Box::new(
            serde_yaml::value::TaggedValue {
                tag: serde_yaml::value::Tag::new(tag),
                value,
            },
        )))
    }
}

/// Best-effort `name` / `type` label for a raw Clash entry, used when
/// the entry itself cannot be deserialized. Non-string values label
/// as absent / `unknown` rather than being rendered.
fn clash_entry_label(entry: &serde_yaml::Value) -> (Option<String>, String) {
    let mapping = match entry {
        serde_yaml::Value::Mapping(mapping) => Some(mapping),
        serde_yaml::Value::Tagged(tagged) => match &tagged.value {
            serde_yaml::Value::Mapping(mapping) => Some(mapping),
            _ => None,
        },
        _ => None,
    };
    let Some(mapping) = mapping else {
        return (None, "unknown".to_string());
    };
    let string_field = |key: &str| match mapping.get(key) {
        Some(serde_yaml::Value::String(value)) => Some(value.clone()),
        _ => None,
    };
    let name = string_field("name").filter(|value| !value.is_empty());
    let type_name = string_field("type")
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    (name, type_name)
}

struct ClashDoc {
    proxies: Option<Vec<serde_yaml::Value>>,
}

#[derive(Deserialize)]
struct ClashProxy {
    name: Option<String>,
    #[serde(rename = "type")]
    type_name: Option<String>,
    server: Option<serde_yaml::Value>,
    port: Option<serde_yaml::Value>,
    cipher: Option<String>,
    method: Option<String>,
    password: Option<String>,
    uuid: Option<String>,
    sni: Option<String>,
    /// Read only to filter/skip plugin-based Shadowsocks fronts. Not stored
    /// on [`ProxyKind`].
    plugin: Option<String>,
    /// Read only to filter/skip. Contents are never copied into skipped reasons.
    #[serde(rename = "plugin-opts")]
    plugin_opts: Option<serde_yaml::Value>,
    /// Read only to filter/skip non-TCP Shadowsocks fronts. Also used as VLESS transport.
    network: Option<String>,
    tls: Option<serde_yaml::Value>,
    #[serde(rename = "skip-cert-verify")]
    skip_cert_verify: Option<serde_yaml::Value>,
    flow: Option<String>,
    #[serde(rename = "server-name")]
    server_name: Option<String>,
    servername: Option<String>,
    #[serde(rename = "reality-opts")]
    reality_opts: Option<ClashRealityOpts>,
    #[serde(rename = "ws-opts")]
    ws_opts: Option<ClashWsOpts>,
    #[serde(rename = "grpc-opts")]
    grpc_opts: Option<ClashGrpcOpts>,
    /// Hysteria2 password alias.
    auth: Option<String>,
    obfs: Option<String>,
    #[serde(rename = "obfs-password")]
    obfs_password: Option<String>,
    ports: Option<serde_yaml::Value>,
    #[serde(rename = "hop-interval")]
    hop_interval: Option<serde_yaml::Value>,
    up: Option<serde_yaml::Value>,
    down: Option<serde_yaml::Value>,
    udp: Option<serde_yaml::Value>,
    alpn: Option<serde_yaml::Value>,
    /// Read only to skip AnyTLS mTLS fronts. Not stored on [`ProxyKind`].
    #[serde(rename = "tls-cert")]
    tls_cert: Option<serde_yaml::Value>,
    /// Read only to skip AnyTLS mTLS fronts. Not stored on [`ProxyKind`].
    #[serde(rename = "tls-key")]
    tls_key: Option<serde_yaml::Value>,
}

#[derive(Deserialize)]
struct ClashRealityOpts {
    #[serde(rename = "public-key")]
    public_key: Option<String>,
    #[serde(rename = "short-id")]
    short_id: Option<String>,
}

#[derive(Deserialize)]
struct ClashWsOpts {
    path: Option<String>,
    headers: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
struct ClashGrpcOpts {
    #[serde(rename = "grpc-service-name")]
    grpc_service_name: Option<String>,
}

// C-29: the intermediate Clash structs hold plaintext passwords,
// uuids, Reality keys and header values between deserialization and
// conversion into `Secret`s. Derived `Debug` printed them verbatim;
// these hand-written impls show only presence, never values (the
// entry `Value` tree in `ClashDoc` is reduced to a count for the
// same reason).
impl std::fmt::Debug for ClashDoc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClashDoc")
            .field("proxies", &self.proxies.as_ref().map(Vec::len))
            .finish()
    }
}

impl std::fmt::Debug for ClashProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClashProxy")
            .field("name", &self.name)
            .field("type_name", &self.type_name)
            .field("server_present", &self.server.is_some())
            .field("port_present", &self.port.is_some())
            .field("password", &self.password.as_ref().map(|_| "***"))
            .field("uuid", &self.uuid.as_ref().map(|_| "***"))
            .field("auth", &self.auth.as_ref().map(|_| "***"))
            .field("obfs_password", &self.obfs_password.as_ref().map(|_| "***"))
            .field("reality_opts", &self.reality_opts)
            .field("ws_opts", &self.ws_opts)
            .field("grpc_opts", &self.grpc_opts)
            .field("plugin_opts_present", &self.plugin_opts.is_some())
            .field("tls_cert_present", &self.tls_cert.is_some())
            .field("tls_key_present", &self.tls_key.is_some())
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for ClashRealityOpts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClashRealityOpts")
            .field("public_key", &self.public_key.as_ref().map(|_| "***"))
            .field("short_id_present", &self.short_id.is_some())
            .finish()
    }
}

impl std::fmt::Debug for ClashWsOpts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClashWsOpts")
            .field("path_present", &self.path.is_some())
            .field("headers", &self.headers.as_ref().map(|h| h.len()))
            .finish()
    }
}

impl std::fmt::Debug for ClashGrpcOpts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClashGrpcOpts")
            .field(
                "grpc_service_name_present",
                &self.grpc_service_name.is_some(),
            )
            .finish()
    }
}

/// Zeroes every string a parsed Clash entry owns (P1-31), including
/// nested opts and the mTLS key material that is read only to skip.
fn zero_clash_entry(entry: &mut ClashProxy) {
    zero_option_string(&mut entry.name);
    zero_option_string(&mut entry.type_name);
    if let Some(value) = &mut entry.server {
        zero_yaml_value(value);
    }
    if let Some(value) = &mut entry.port {
        zero_yaml_value(value);
    }
    zero_option_string(&mut entry.cipher);
    zero_option_string(&mut entry.method);
    zero_option_string(&mut entry.password);
    zero_option_string(&mut entry.uuid);
    zero_option_string(&mut entry.sni);
    zero_option_string(&mut entry.plugin);
    if let Some(value) = &mut entry.plugin_opts {
        zero_yaml_value(value);
    }
    zero_option_string(&mut entry.network);
    if let Some(value) = &mut entry.tls {
        zero_yaml_value(value);
    }
    if let Some(value) = &mut entry.skip_cert_verify {
        zero_yaml_value(value);
    }
    zero_option_string(&mut entry.flow);
    zero_option_string(&mut entry.server_name);
    zero_option_string(&mut entry.servername);
    if let Some(opts) = &mut entry.reality_opts {
        zero_option_string(&mut opts.public_key);
        zero_option_string(&mut opts.short_id);
    }
    if let Some(opts) = &mut entry.ws_opts {
        zero_option_string(&mut opts.path);
        if let Some(headers) = &mut opts.headers {
            for value in headers.values_mut() {
                zero_string_capacity(value);
            }
        }
    }
    if let Some(opts) = &mut entry.grpc_opts {
        zero_option_string(&mut opts.grpc_service_name);
    }
    zero_option_string(&mut entry.auth);
    zero_option_string(&mut entry.obfs);
    zero_option_string(&mut entry.obfs_password);
    for value in [
        &mut entry.ports,
        &mut entry.hop_interval,
        &mut entry.up,
        &mut entry.down,
        &mut entry.udp,
        &mut entry.alpn,
        &mut entry.tls_cert,
        &mut entry.tls_key,
    ]
    .into_iter()
    .flatten()
    {
        zero_yaml_value(value);
    }
}

fn ingest_clash_entry(entry: &ClashProxy, result: &mut ParseResult) {
    let type_name = entry
        .type_name
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let name = entry.name.clone().unwrap_or_else(|| type_name.clone());

    match type_name.as_str() {
        "ss" | "ss-aead" => match clash_ss(entry, name) {
            Ok(node) => result.nodes.push(node),
            Err(reason) => skip(result, entry.name.clone(), type_name, reason),
        },
        "vmess" => match clash_uuid_node(entry, name, |uuid| ProxyKind::Vmess { uuid }) {
            Ok(node) => result.nodes.push(node),
            Err(reason) => skip(result, entry.name.clone(), type_name, reason),
        },
        "vless" => match clash_vless(entry, name) {
            Ok(node) => result.nodes.push(node),
            Err(reason) => skip(result, entry.name.clone(), type_name, reason),
        },
        "trojan" => match clash_password_node(entry, name, "trojan", |password| ProxyKind::Trojan {
            password,
        }) {
            Ok(node) => result.nodes.push(node),
            Err(reason) => skip(result, entry.name.clone(), type_name, reason),
        },
        "hysteria2" | "hy2" => match clash_hysteria2(entry, name) {
            Ok(node) => result.nodes.push(node),
            Err(reason) => skip(result, entry.name.clone(), type_name, reason),
        },
        "anytls" => match clash_anytls(entry, name) {
            Ok(node) => result.nodes.push(node),
            Err(reason) => skip(result, entry.name.clone(), type_name, reason),
        },
        other => {
            let label = if other.is_empty() {
                "unknown".to_string()
            } else {
                other.to_string()
            };
            skip(
                result,
                entry.name.clone(),
                label.clone(),
                format!("unsupported proxy type: {label}"),
            );
        }
    }
}

/// Longest display label kept for a node name (C-32).
const MAX_NODE_NAME_CHARS: usize = 128;
/// Longest type label kept for a skipped entry (C-32).
const MAX_TYPE_NAME_CHARS: usize = 64;
/// Longest skip reason kept (C-32).
const MAX_SKIP_REASON_CHARS: usize = 256;

/// Makes an untrusted display label safe to show and log (C-32):
/// control characters (including newlines and ANSI escapes) and
/// bidi/format controls become spaces, so a crafted name cannot
/// forge extra log lines or reorder displayed text, and the label
/// is truncated to `max_chars` with an ellipsis marker.
fn sanitize_label(value: &str, max_chars: usize) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| {
            if c.is_control()
                || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
            {
                ' '
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push('…');
    out
}

/// Records a skipped entry with sanitized labels (C-32). Every
/// skipped entry goes through here so no raw name/type/reason
/// reaches callers, logs, or the UI.
fn skip(result: &mut ParseResult, name: Option<String>, type_name: String, reason: String) {
    result.skipped.push(SkippedNode {
        name: name
            .map(|n| sanitize_label(&n, MAX_NODE_NAME_CHARS))
            .filter(|n| !n.is_empty()),
        type_name: sanitize_label(&type_name, MAX_TYPE_NAME_CHARS),
        reason: sanitize_label(&reason, MAX_SKIP_REASON_CHARS),
    });
}

fn clash_ss(entry: &ClashProxy, name: String) -> Result<ProxyNode, String> {
    if let Some(plugin) = entry
        .plugin
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let _ = plugin;
        return Err("shadowsocks plugin is not supported as a front hop".into());
    }
    if entry.plugin_opts.is_some() {
        return Err("shadowsocks plugin-opts are not supported as a front hop".into());
    }
    if let Some(network) = entry
        .network
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !network.eq_ignore_ascii_case("tcp") {
            return Err(
                "shadowsocks network is not TCP and is not supported as a front hop".into(),
            );
        }
    }
    let server = yaml_string(&entry.server)
        .map(|s| bare_host(&s))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing server".to_string())?;
    let port = yaml_port(&entry.port).ok_or_else(|| "missing or invalid port".to_string())?;
    // P1-28: store the canonical spelling (trim + lowercase). The
    // NodeId canon already lowercased the method (C-11), so this does
    // not change any node id; it only stops `AES-256-GCM` and
    // `aes-256-gcm` spellings from surviving as distinct stored
    // methods for downstream consumers.
    let method = entry
        .cipher
        .as_deref()
        .or(entry.method.as_deref())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing method".to_string())?;
    let password = required_secret_opt(&entry.password, "password")?;
    Ok(proxy_node(
        name,
        server,
        port,
        ProxyKind::Shadowsocks {
            method,
            password: Secret::new(password),
        },
    ))
}

fn clash_vless(entry: &ClashProxy, name: String) -> Result<ProxyNode, String> {
    let server = yaml_string(&entry.server)
        .map(|s| bare_host(&s))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing server".to_string())?;
    let port = yaml_port(&entry.port).ok_or_else(|| "missing or invalid port".to_string())?;
    let uuid = required_opt(&entry.uuid, "uuid")?;
    let network = entry
        .network
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("tcp")
        .to_string();
    let mut tls = yaml_bool(&entry.tls).unwrap_or(false);
    let skip_cert_verify = yaml_bool(&entry.skip_cert_verify);
    let server_name = first_nonempty(&[
        entry.server_name.as_deref(),
        entry.servername.as_deref(),
        entry.sni.as_deref(),
    ]);
    let flow = entry
        .flow
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let reality = match &entry.reality_opts {
        Some(opts) => {
            let public_key = opts
                .public_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            match public_key {
                Some(pk) => {
                    tls = true;
                    Some(VlessRealityFront {
                        public_key: Secret::new(pk),
                        short_id: opts.short_id.clone().unwrap_or_default(),
                    })
                }
                None => {
                    return Err("vless reality missing public key".into());
                }
            }
        }
        None => None,
    };
    let ws = entry.ws_opts.as_ref().map(|opts| VlessWsOpts {
        path: opts.path.clone().unwrap_or_default(),
        headers: opts.headers.clone().unwrap_or_default(),
    });
    let grpc_service_name = entry
        .grpc_opts
        .as_ref()
        .and_then(|o| o.grpc_service_name.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    Ok(proxy_node(
        name,
        server,
        port,
        ProxyKind::Vless {
            uuid: Secret::new(uuid),
            network,
            tls,
            skip_cert_verify,
            server_name,
            flow,
            reality,
            ws,
            grpc_service_name,
        },
    ))
}

fn clash_hysteria2(entry: &ClashProxy, name: String) -> Result<ProxyNode, String> {
    let server = yaml_string(&entry.server)
        .map(|s| bare_host(&s))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing server".to_string())?;
    let port = yaml_port(&entry.port).ok_or_else(|| "missing or invalid port".to_string())?;
    let password = entry
        .password
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            entry
                .auth
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
        })
        .ok_or_else(|| "missing password".to_string())?;
    Ok(proxy_node(
        name,
        server,
        port,
        ProxyKind::Hysteria2 {
            password: Secret::new(password),
            sni: first_nonempty(&[entry.sni.as_deref(), entry.server_name.as_deref()]),
            skip_cert_verify: yaml_bool(&entry.skip_cert_verify),
            obfs: entry
                .obfs
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned),
            obfs_password: entry
                .obfs_password
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(Secret::new),
            ports: yaml_scalar_string(&entry.ports),
            hop_interval: yaml_scalar_string(&entry.hop_interval),
            up: yaml_scalar_string(&entry.up),
            down: yaml_scalar_string(&entry.down),
        },
    ))
}

fn clash_anytls(entry: &ClashProxy, _name: String) -> Result<ProxyNode, String> {
    let name = entry
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing name".to_string())?
        .to_string();
    if yaml_present(&entry.tls_cert) || yaml_present(&entry.tls_key) {
        return Err("anytls mTLS (tls-cert/tls-key) is not supported in this stage".into());
    }
    let server = yaml_string(&entry.server)
        .map(|s| bare_host(&s))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing server".to_string())?;
    let port = yaml_port(&entry.port).ok_or_else(|| "missing or invalid port".to_string())?;
    let password = required_secret_opt(&entry.password, "password")?;
    Ok(proxy_node(
        name,
        server,
        port,
        ProxyKind::Anytls {
            password: Secret::new(password),
            sni: first_nonempty(&[
                entry.sni.as_deref(),
                entry.server_name.as_deref(),
                entry.servername.as_deref(),
            ]),
            skip_cert_verify: yaml_bool(&entry.skip_cert_verify),
            alpn: yaml_string_list(&entry.alpn)?,
            udp: yaml_bool(&entry.udp),
        },
    ))
}

fn yaml_present(value: &Option<serde_yaml::Value>) -> bool {
    match value {
        None | Some(serde_yaml::Value::Null) => false,
        Some(serde_yaml::Value::String(s)) => !s.trim().is_empty(),
        Some(_) => true,
    }
}

fn yaml_string_list(value: &Option<serde_yaml::Value>) -> Result<Option<Vec<String>>, String> {
    match value {
        None | Some(serde_yaml::Value::Null) => Ok(None),
        Some(serde_yaml::Value::String(s)) => {
            let items: Vec<String> = s
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            if items.is_empty() {
                Ok(None)
            } else {
                Ok(Some(items))
            }
        }
        Some(serde_yaml::Value::Sequence(seq)) => {
            let mut items = Vec::new();
            for item in seq {
                match item {
                    serde_yaml::Value::String(s) => {
                        let s = s.trim();
                        if !s.is_empty() {
                            items.push(s.to_string());
                        }
                    }
                    serde_yaml::Value::Number(n) => items.push(n.to_string()),
                    serde_yaml::Value::Null => {}
                    _ => return Err("invalid alpn".into()),
                }
            }
            if items.is_empty() {
                Ok(None)
            } else {
                Ok(Some(items))
            }
        }
        Some(_) => Err("invalid alpn".into()),
    }
}

fn first_nonempty(values: &[Option<&str>]) -> Option<String> {
    values
        .iter()
        .flatten()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn yaml_bool(value: &Option<serde_yaml::Value>) -> Option<bool> {
    match value {
        Some(serde_yaml::Value::Bool(b)) => Some(*b),
        Some(serde_yaml::Value::String(s)) => parse_boolish(s),
        Some(serde_yaml::Value::Number(n)) => n.as_i64().map(|v| v != 0),
        _ => None,
    }
}

fn yaml_scalar_string(value: &Option<serde_yaml::Value>) -> Option<String> {
    match value {
        Some(serde_yaml::Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        Some(serde_yaml::Value::Number(n)) => Some(n.to_string()),
        Some(serde_yaml::Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

fn parse_boolish(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn clash_uuid_node(
    entry: &ClashProxy,
    name: String,
    kind: impl FnOnce(Secret) -> ProxyKind,
) -> Result<ProxyNode, String> {
    let server = yaml_string(&entry.server)
        .map(|s| bare_host(&s))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing server".to_string())?;
    let port = yaml_port(&entry.port).ok_or_else(|| "missing or invalid port".to_string())?;
    let uuid = required_opt(&entry.uuid, "uuid")?;
    Ok(proxy_node(name, server, port, kind(Secret::new(uuid))))
}

fn clash_password_node(
    entry: &ClashProxy,
    name: String,
    _protocol: &str,
    kind: impl FnOnce(Secret) -> ProxyKind,
) -> Result<ProxyNode, String> {
    let server = yaml_string(&entry.server)
        .map(|s| bare_host(&s))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing server".to_string())?;
    let port = yaml_port(&entry.port).ok_or_else(|| "missing or invalid port".to_string())?;
    let password = required_secret_opt(&entry.password, "password")?;
    Ok(proxy_node(name, server, port, kind(Secret::new(password))))
}

/// Password fields are never trimmed (C-15): leading/trailing spaces
/// can be part of the real password. Only a truly empty value counts
/// as missing.
fn required_secret_opt(value: &Option<String>, field: &str) -> Result<String, String> {
    value
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("missing {field}"))
}

fn required_opt(value: &Option<String>, field: &str) -> Result<String, String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("missing {field}"))
}

fn yaml_string(value: &Option<serde_yaml::Value>) -> Option<String> {
    match value {
        Some(serde_yaml::Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Some(serde_yaml::Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn yaml_port(value: &Option<serde_yaml::Value>) -> Option<u16> {
    match value {
        Some(serde_yaml::Value::Number(n)) => n
            .as_u64()
            .and_then(|v| u16::try_from(v).ok())
            .filter(|p| *p > 0),
        Some(serde_yaml::Value::String(s)) => s.trim().parse::<u16>().ok().filter(|p| *p > 0),
        _ => None,
    }
}

/// Parses share-link text, one URI per line. Blank lines and `#` comments are ignored.
///
/// `ss://` coverage: SIP002 userinfo Base64 (`ss://BASE64(method:password)@host:port#name`)
/// and plaintext userinfo (`ss://method:password@host:port#name`).
pub fn parse_share_links(text: &str) -> Result<ParseResult, SubError> {
    let mut result = ParseResult::default();
    let mut saw_any = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        saw_any = true;
        if result.nodes.len() + result.skipped.len() >= MAX_SUBSCRIPTION_ENTRIES {
            return Err(SubError::TooLarge);
        }
        match share_scheme(line) {
            Some("wireguard://") | Some("ssh://") | Some("ssr://") => {
                let type_name = line.split("://").next().unwrap_or("unknown").to_string();
                skip(
                    &mut result,
                    fragment_name(line),
                    type_name.clone(),
                    format!("unsupported share-link type: {type_name}"),
                );
            }
            Some(_) => match parse_share_link(line) {
                Ok(node) => result.nodes.push(node),
                Err(err) if is_skipped_front_reason(&err) => {
                    let type_name = line.split("://").next().unwrap_or("unknown").to_string();
                    skip(&mut result, fragment_name(line), type_name, err);
                }
                // Any other per-line failure skips just that line with
                // its reason instead of aborting the whole file: one
                // bad entry must not discard every usable node.
                Err(err) => {
                    let type_name = line.split("://").next().unwrap_or("unknown").to_string();
                    skip(&mut result, fragment_name(line), type_name, err);
                }
            },
            None => {
                skip(
                    &mut result,
                    fragment_name(line),
                    "unknown".to_string(),
                    "not a supported share link".to_string(),
                );
            }
        }
    }
    if !saw_any {
        return Err(SubError::NoProxies);
    }
    dedup_nodes(&mut result);
    Ok(result)
}

/// Drops later nodes whose id duplicates an earlier node's id, keeping
/// the first occurrence. Duplicates are recorded as skipped entries so
/// the drop is visible to callers. Both parse modes share
/// [`compute_node_id`], so the same node cannot appear twice in the
/// usable list however it was spelled.
fn dedup_nodes(result: &mut ParseResult) {
    let mut seen = std::collections::HashSet::new();
    let mut kept = Vec::new();
    for node in std::mem::take(&mut result.nodes) {
        if seen.insert(node.id.clone()) {
            kept.push(node);
        } else {
            skip(
                result,
                Some(node.name.clone()),
                node.kind.protocol_key().to_string(),
                "duplicate node id; first occurrence kept".to_string(),
            );
        }
    }
    result.nodes = kept;
}

fn fragment_name(line: &str) -> Option<String> {
    line.rsplit_once('#')
        .map(|(_, name)| percent_decode(name))
        .filter(|s| !s.is_empty())
}

/// Host/port from a parsed share-link URL (C-13): port must be
/// non-zero, host non-empty, and IPv6 hosts are stored bare (no
/// brackets), matching Clash YAML and exit-file spellings so identity
/// and rendering agree. `Url::host_str` returns IPv6 bracketed.
fn url_host_port(url: &Url, protocol: &str) -> Result<(String, u16), String> {
    let host = url
        .host_str()
        .map(bare_host)
        .filter(|h| !h.is_empty())
        .ok_or_else(|| format!("{protocol} missing host"))?;
    let port = url
        .port()
        .filter(|p| *p > 0)
        .ok_or_else(|| format!("{protocol} missing or invalid port"))?;
    Ok((host, port))
}

/// Strips IPv6 brackets and surrounding whitespace from a host spelling.
fn bare_host(host: &str) -> String {
    let trimmed = host.trim();
    trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(trimmed)
        .to_string()
}

fn parse_share_link(line: &str) -> Result<ProxyNode, String> {
    let scheme = share_scheme(line).ok_or_else(|| "missing scheme".to_string())?;
    match scheme {
        "ss://" => parse_ss_link(line),
        "vmess://" => parse_vmess_link(line),
        "vless://" => parse_vless_link(line),
        "trojan://" => parse_uri_link(line, "trojan", |_uuid, _sni, password| {
            Ok(ProxyKind::Trojan {
                password: Secret::new(password),
            })
        }),
        "hysteria2://" | "hy2://" => parse_hysteria2_link(line),
        other => Err(format!("unsupported scheme: {other}")),
    }
}

fn parse_ss_link(line: &str) -> Result<ProxyNode, String> {
    let rest = strip_scheme(line, "ss://")?;
    let (body, name) = split_fragment(rest);
    // SIP002: userinfo@host:port, where userinfo is Base64(method:password)
    // or plaintext method:password. Legacy: Base64(method:password@host:port).
    if body.contains('@') {
        let (userinfo, hostport) = body
            .rsplit_once('@')
            .ok_or_else(|| "invalid ss userinfo".to_string())?;
        let (hostport, query) = split_query(hostport);
        if query_has_plugin_or_opts(query) {
            return Err("shadowsocks plugin is not supported as a front hop".into());
        }
        let (server, port) = split_host_port(hostport)?;
        let (method, password) = parse_ss_userinfo(userinfo)?;
        let method = normalize_ss_method(method)?;
        Ok(proxy_node(
            name.unwrap_or_else(|| "ss".into()),
            server,
            port,
            ProxyKind::Shadowsocks {
                method,
                password: Secret::new(password),
            },
        ))
    } else {
        // Legacy form: the query follows the Base64 payload, so split
        // it off BEFORE decoding; otherwise a plugin link decodes to a
        // node and the plugin is silently stored as a usable front.
        let (body, query) = split_query(body);
        if query_has_plugin_or_opts(query) {
            return Err("shadowsocks plugin is not supported as a front hop".into());
        }
        let mut decoded = decode_b64_text(body)?;
        // P1-31: the decoded payload holds method:password in clear;
        // extract owned fields, then wipe it on every path.
        let extracted = (|| {
            let (userinfo, hostport) = decoded
                .rsplit_once('@')
                .ok_or_else(|| "invalid legacy ss payload".to_string())?;
            let (server, port) = split_host_port(hostport)?;
            let (method, password) = split_method_password(userinfo)?;
            let method = normalize_ss_method(method)?;
            Ok::<_, String>((server, port, method, password))
        })();
        zero_string_capacity(&mut decoded);
        let (server, port, method, password) = extracted?;
        Ok(proxy_node(
            name.unwrap_or_else(|| "ss".into()),
            server,
            port,
            ProxyKind::Shadowsocks {
                method,
                password: Secret::new(password),
            },
        ))
    }
}

/// Canonical stored SS method spelling (P1-28); see `clash_ss`.
fn normalize_ss_method(method: String) -> Result<String, String> {
    let normalized = method.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return Err("ss userinfo must be method:password".to_string());
    }
    Ok(normalized)
}

fn parse_ss_userinfo(userinfo: &str) -> Result<(String, String), String> {
    // P1-31: both intermediate spellings hold the password in clear.
    let mut decoded = percent_decode(userinfo);
    if let Some(pair) = try_split_method_password(&decoded) {
        zero_string_capacity(&mut decoded);
        return Ok(pair);
    }
    let decoded_b64 = decode_b64_text(&decoded);
    zero_string_capacity(&mut decoded);
    let mut as_text = decoded_b64?;
    let pair = split_method_password(&as_text);
    zero_string_capacity(&mut as_text);
    pair
}

fn try_split_method_password(text: &str) -> Option<(String, String)> {
    let (method, password) = text.split_once(':')?;
    if method.is_empty() || password.is_empty() {
        return None;
    }
    if method
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        Some((method.to_string(), password.to_string()))
    } else {
        None
    }
}

fn split_method_password(text: &str) -> Result<(String, String), String> {
    let (method, password) = text
        .split_once(':')
        .ok_or_else(|| "ss userinfo must be method:password".to_string())?;
    if method.is_empty() || password.is_empty() {
        return Err("ss userinfo must be method:password".to_string());
    }
    Ok((method.to_string(), password.to_string()))
}

/// Percent-decoded password part of the raw userinfo, if a literal
/// `:` separator is present. `Url::password` cannot be used for the
/// empty-password check: for these non-special schemes the `url`
/// crate normalizes `user:@host` to no password at all, which is
/// exactly the case P1-27 must distinguish from `password@host`.
/// A percent-encoded colon (`%3A`) is data, not a separator.
fn raw_password_slice(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let (userinfo, _) = authority.rsplit_once('@')?;
    let (_, password) = userinfo.split_once(':')?;
    Some(password)
}

fn raw_password_part(line: &str) -> Option<String> {
    raw_password_slice(line).map(percent_decode)
}

/// Presence check without allocating a decoded copy (P1-31): the
/// VLESS rejection path must not materialize the dropped secret.
fn has_raw_password_part(line: &str) -> bool {
    raw_password_slice(line).is_some()
}

fn parse_vless_link(line: &str) -> Result<ProxyNode, String> {
    let url = Url::parse(line).map_err(|e| format!("invalid vless uri: {e}"))?;
    let (host, port) = url_host_port(&url, "vless")?;
    // P1-27: a password part (`vless://uuid:extra@host`, including the
    // empty `uuid:@` form) has no meaning for VLESS; dropping it would
    // silently turn a different credential into this node. Skip instead.
    if has_raw_password_part(line) {
        return Err("vless password part is not supported".into());
    }
    let uuid = percent_decode(url.username());
    if uuid.is_empty() {
        return Err("vless missing userinfo".into());
    }
    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let q = |names: &[&str]| -> Option<String> { query_value(&pairs, names) };
    // Unknown security values must skip, never silently mean no TLS;
    // encryption/headerType this parser does not implement likewise
    // (C-12). `none` is the only accepted spelling for both.
    if let Some(enc) = q(&["encryption"]) {
        if !enc.eq_ignore_ascii_case("none") {
            zero_query_pairs(&mut pairs);
            return Err("unsupported vless encryption".into());
        }
    }
    if let Some(ht) = q(&["headerType", "header-type", "headertype"]) {
        if !ht.eq_ignore_ascii_case("none") {
            zero_query_pairs(&mut pairs);
            return Err("unsupported vless headerType".into());
        }
    }
    let mut tls = false;
    let security = q(&["security"]).unwrap_or_default();
    let security_l = security.to_ascii_lowercase();
    if !matches!(security_l.as_str(), "" | "none" | "tls" | "reality") {
        zero_query_pairs(&mut pairs);
        return Err(format!("unsupported vless security: {security}"));
    }
    let mut reality = None;
    if security_l == "reality" {
        tls = true;
        let pk = q(&["pbk", "public-key", "public_key"]).unwrap_or_default();
        if pk.is_empty() {
            zero_query_pairs(&mut pairs);
            return Err("vless reality missing public key".into());
        }
        reality = Some(VlessRealityFront {
            public_key: Secret::new(pk),
            short_id: q(&["sid", "short-id", "short_id"]).unwrap_or_default(),
        });
    } else if security_l == "tls" {
        tls = true;
    }
    let network = q(&["type", "network"]).unwrap_or_else(|| "tcp".into());
    let path = q(&["path"]);
    let host_header = q(&["host"]);
    let ws = if network.eq_ignore_ascii_case("ws") {
        let mut headers = BTreeMap::new();
        if let Some(h) = host_header {
            headers.insert("Host".into(), h);
        }
        Some(VlessWsOpts {
            path: path.unwrap_or_default(),
            headers,
        })
    } else {
        None
    };
    let name = url
        .fragment()
        .map(percent_decode)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "vless".into());
    let kind = ProxyKind::Vless {
        uuid: Secret::new(uuid),
        network,
        tls,
        skip_cert_verify: query_flag(&pairs, &["insecure", "allowInsecure", "allowinsecure"]),
        server_name: q(&["sni", "serverName", "servername", "server-name"]),
        flow: q(&["flow"]),
        reality,
        ws,
        grpc_service_name: q(&["serviceName", "service-name", "servicename"]),
    };
    // P1-31: pairs can carry the Reality public key.
    zero_query_pairs(&mut pairs);
    Ok(proxy_node(name, host, port, kind))
}

fn parse_hysteria2_link(line: &str) -> Result<ProxyNode, String> {
    let url = Url::parse(line).map_err(|e| format!("invalid hysteria2 uri: {e}"))?;
    let (host, port) = url_host_port(&url, "hysteria2")?;
    // The password is `url.password()` when present
    // (scheme://user:password@host); otherwise the username is the
    // password (scheme://password@host). The `url` crate puts the whole
    // userinfo in `username` for the second form, and puts nothing in
    // `username` for scheme://:password@host.
    // P1-27: `user:@host` carries an explicitly empty password; the
    // username must not be promoted to password in that case. Only the
    // no-colon form (`password@host`) uses the username as password.
    let password = match raw_password_part(line) {
        Some(password) => password,
        None => percent_decode(url.username()),
    };
    if password.is_empty() {
        return Err("hysteria2 missing userinfo".into());
    }
    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let name = url
        .fragment()
        .map(percent_decode)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "hysteria2".into());
    let kind = ProxyKind::Hysteria2 {
        password: Secret::new(password),
        sni: query_value(&pairs, &["sni"]),
        skip_cert_verify: query_flag(&pairs, &["insecure", "allowInsecure", "allowinsecure"]),
        obfs: query_value(&pairs, &["obfs"]),
        obfs_password: query_value_raw(&pairs, &["obfs-password", "obfs_password", "obfsPassword"])
            .map(Secret::new),
        ports: query_value(&pairs, &["ports"]),
        hop_interval: query_value(&pairs, &["hop-interval", "hop_interval"]),
        up: query_value(&pairs, &["up"]),
        down: query_value(&pairs, &["down"]),
    };
    // P1-31: pairs can carry the obfs password.
    zero_query_pairs(&mut pairs);
    Ok(proxy_node(name, host, port, kind))
}

fn query_value(pairs: &[(String, String)], names: &[&str]) -> Option<String> {
    for (k, v) in pairs {
        if names.iter().any(|n| k.eq_ignore_ascii_case(n)) {
            let t = v.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    None
}

/// Like [`query_value`] but preserves the value verbatim: password
/// query values are never trimmed (C-15).
fn query_value_raw(pairs: &[(String, String)], names: &[&str]) -> Option<String> {
    for (k, v) in pairs {
        if names.iter().any(|n| k.eq_ignore_ascii_case(n)) && !v.is_empty() {
            return Some(v.clone());
        }
    }
    None
}

fn query_flag(pairs: &[(String, String)], names: &[&str]) -> Option<bool> {
    for (k, v) in pairs {
        if names.iter().any(|n| k.eq_ignore_ascii_case(n)) {
            return parse_boolish(v);
        }
    }
    None
}

fn parse_vmess_link(line: &str) -> Result<ProxyNode, String> {
    let rest = strip_scheme(line, "vmess://")?;
    let (body, frag_name) = split_fragment(rest);
    // P1-31: the percent-decoded body, the JSON text and the parsed
    // JSON tree all hold the uuid in clear; wipe each after use, on
    // error paths too. Extracted fields are clones that move into
    // the node (uuid into its Secret).
    let mut decoded_body = percent_decode(body);
    let json_result = decode_b64_text(&decoded_body);
    zero_string_capacity(&mut decoded_body);
    let mut json = json_result?;
    // C-31: plain `serde_json::Value` keeps the last duplicate key
    // silently, so a link could carry two `add`/`id` values and
    // different readers would disagree on the node. The checked
    // visitor rejects duplicates at every object level. The serde
    // error is not echoed: it can quote the offending value (C-28).
    let mut deserializer = serde_json::Deserializer::from_str(&json);
    let value_result: Result<serde_json::Value, String> = CheckedJsonSeed
        .deserialize(&mut deserializer)
        .map_err(|_| "invalid vmess json".to_string());
    zero_string_capacity(&mut json);
    let mut value = value_result?;
    let extracted = (|| {
        let server = json_string(&value, &["add", "server"])
            .map(|s| bare_host(&s))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "vmess missing address".to_string())?;
        let port = json_port(&value, "port").ok_or_else(|| "vmess missing port".to_string())?;
        let uuid = json_string(&value, &["id"]).ok_or_else(|| "vmess missing id".to_string())?;
        let name = frag_name
            .clone()
            .or_else(|| json_string(&value, &["ps", "name"]))
            .unwrap_or_else(|| "vmess".into());
        Ok::<_, String>((name, server, port, uuid))
    })();
    zero_json_value(&mut value);
    let (name, server, port, uuid) = extracted?;
    Ok(proxy_node(
        name,
        server,
        port,
        ProxyKind::Vmess {
            uuid: Secret::new(uuid),
        },
    ))
}

/// `serde_json::Value` materialization that rejects duplicate
/// object keys (C-31) instead of silently keeping the last value.
struct CheckedJsonSeed;

impl<'de> DeserializeSeed<'de> for CheckedJsonSeed {
    type Value = serde_json::Value;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<serde_json::Value, D::Error> {
        deserializer.deserialize_any(CheckedJsonVisitor)
    }
}

struct CheckedJsonVisitor;

impl<'de> Visitor<'de> for CheckedJsonVisitor {
    type Value = serde_json::Value;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
        Ok(serde_json::Number::from_f64(value)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        Ok(value.into())
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        Ok(value.into())
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(serde_json::Value::Null)
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(serde_json::Value::Null)
    }

    fn visit_some<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        CheckedJsonSeed.deserialize(deserializer)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(CheckedJsonSeed)? {
            items.push(item);
        }
        Ok(serde_json::Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut object = serde_json::Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if object.contains_key(&key) {
                // Key text is not echoed (C-28).
                return Err(de::Error::custom("duplicate object key"));
            }
            let value = map.next_value_seed(CheckedJsonSeed)?;
            object.insert(key, value);
        }
        Ok(serde_json::Value::Object(object))
    }
}

fn parse_uri_link(
    line: &str,
    protocol: &str,
    kind: impl FnOnce(String, Option<String>, String) -> Result<ProxyKind, String>,
) -> Result<ProxyNode, String> {
    let url = Url::parse(line).map_err(|e| format!("invalid {protocol} uri: {e}"))?;
    let (host, port) = url_host_port(&url, protocol)?;
    let mut userinfo = percent_decode(url.username());
    let mut password_part = raw_password_part(line);
    let sni = url
        .query_pairs()
        .find(|(k, _)| k == "sni" || k == "serverName" || k == "servername")
        .map(|(_, v)| v.into_owned())
        .filter(|s| !s.is_empty());
    let name = url
        .fragment()
        .map(percent_decode)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| protocol.to_string());
    let kind = if protocol == "vless" {
        // P1-27: never drop a password part silently (see vless link).
        if password_part.is_some() {
            // P1-31: wipe both credential copies before skipping.
            zero_string_capacity(&mut userinfo);
            zero_option_string(&mut password_part);
            return Err("vless password part is not supported".into());
        }
        if userinfo.is_empty() {
            return Err(format!("{protocol} missing userinfo"));
        }
        kind(userinfo, sni, String::new())?
    } else {
        // trojan: the password is the part after `:` when a colon is
        // present (scheme://user:password@host); only the no-colon form
        // (scheme://password@host) uses the username as the password.
        // P1-27: `user:@host` is an explicitly empty password and must
        // skip, not fall back to the username.
        let mut password = match password_part {
            Some(password) => {
                // P1-31: the username copy is not the password here.
                zero_string_capacity(&mut userinfo);
                password
            }
            None => userinfo,
        };
        if password.is_empty() {
            zero_string_capacity(&mut password);
            return Err(format!("{protocol} missing userinfo"));
        }
        kind(String::new(), sni, password)?
    };
    Ok(proxy_node(name, host, port, kind))
}

fn json_string(value: &serde_json::Value, keys: &[&str]) -> Option<String> {
    let obj = value.as_object()?;
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if let Some(s) = v.as_str() {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
            if let Some(n) = v.as_u64() {
                return Some(n.to_string());
            }
        }
    }
    None
}

fn json_port(value: &serde_json::Value, key: &str) -> Option<u16> {
    let obj = value.as_object()?;
    let v = obj.get(key)?;
    if let Some(n) = v.as_u64() {
        return u16::try_from(n).ok().filter(|p| *p > 0);
    }
    if let Some(s) = v.as_str() {
        return s.trim().parse::<u16>().ok().filter(|p| *p > 0);
    }
    None
}

fn strip_scheme<'a>(line: &'a str, scheme: &str) -> Result<&'a str, String> {
    if starts_with_ignore_ascii(line, scheme) {
        Ok(&line[scheme.len()..])
    } else {
        Err(format!("missing {scheme}"))
    }
}

fn split_fragment(body: &str) -> (&str, Option<String>) {
    match body.split_once('#') {
        Some((body, name)) => {
            let name = percent_decode(name);
            if name.is_empty() {
                (body, None)
            } else {
                (body, Some(name))
            }
        }
        None => (body, None),
    }
}

fn is_skipped_front_reason(reason: &str) -> bool {
    reason == "shadowsocks plugin is not supported as a front hop"
}

fn split_query(s: &str) -> (&str, Option<&str>) {
    match s.split_once('?') {
        Some((head, query)) => (head, Some(query)),
        None => (s, None),
    }
}

/// Whether an SS share-link query carries a plugin front (P1-29).
/// Keys are percent-decoded before comparison, so `%70lugin=` and
/// `plugin%2Dopts=` cannot smuggle a plugin past the filter, and
/// `plugin-opts` on its own (no `plugin` key) also skips, matching
/// the Clash `plugin-opts` filter. An empty `plugin=` value names no
/// plugin and stays usable, as before; a present `plugin-opts` key
/// skips even when bare/empty, like a present Clash `plugin-opts`.
fn query_has_plugin_or_opts(query: Option<&str>) -> bool {
    let Some(query) = query else {
        return false;
    };
    for part in query.split('&') {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let key = percent_decode(key);
        let key = key.trim();
        if key.eq_ignore_ascii_case("plugin") && !percent_decode(value).trim().is_empty() {
            return true;
        }
        if key.eq_ignore_ascii_case("plugin-opts") || key.eq_ignore_ascii_case("plugin_opts") {
            return true;
        }
    }
    false
}

fn split_host_port(hostport: &str) -> Result<(String, u16), String> {
    let hostport = percent_decode(hostport);
    if let Some(rest) = hostport.strip_prefix('[') {
        let (host, port_part) = rest
            .split_once("]:")
            .ok_or_else(|| "invalid ipv6 host:port".to_string())?;
        let port: u16 = port_part.parse().map_err(|_| "invalid port".to_string())?;
        if port == 0 || host.trim().is_empty() {
            return Err("invalid host or port".to_string());
        }
        return Ok((host.trim().to_string(), port));
    }
    let (host, port_part) = hostport
        .rsplit_once(':')
        .ok_or_else(|| "missing port".to_string())?;
    let port: u16 = port_part.parse().map_err(|_| "invalid port".to_string())?;
    if port == 0 || host.is_empty() {
        return Err("invalid host or port".to_string());
    }
    Ok((host.to_string(), port))
}

fn decode_b64_text(input: &str) -> Result<String, String> {
    let bytes = crate::base64::decode(input).map_err(|_| "invalid base64".to_string())?;
    String::from_utf8(bytes).map_err(|e| {
        // P1-31: the rejected payload can still hold credentials.
        zero_bytes_capacity(&mut e.into_bytes());
        "invalid utf-8 in base64 payload".to_string()
    })
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| {
        zero_bytes_capacity(&mut e.into_bytes());
        input.to_string()
    })
}

fn from_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn proxy_node(name: String, server: String, port: u16, kind: ProxyKind) -> ProxyNode {
    let id = compute_node_id(kind.protocol_key(), &server, port, &kind);
    // C-32: the display name is untrusted subscription text; it is
    // shown in the UI and written to logs.
    let name = sanitize_label(&name, MAX_NODE_NAME_CHARS);
    let name = if name.is_empty() {
        kind.protocol_key().to_string()
    } else {
        name
    };
    ProxyNode {
        id,
        name,
        server,
        port,
        kind,
    }
}

/// Stable node id: SHA-256 over canonical protocol, server, port, and
/// identity fields (`method` / `uuid` / `password`). The display name is
/// not included, so renaming a node does not change its id.
pub fn compute_node_id(protocol: &str, server: &str, port: u16, kind: &ProxyKind) -> NodeId {
    // C-11: every field is length-prefixed (`key=<byte_len>:<value>`), so
    // a value containing newlines or `key=` text cannot forge another
    // field and collide with a different node. Values are normalized to
    // the capability rules (method/host/flow lowercased, server brackets
    // and trailing dot removed, IPv6 canonicalized) so the same node
    // spelled differently keeps one id. This changed every NodeId
    // relative to the pre-C-11 newline-joined canon: a stored front
    // selection by id no longer matches and falls back to re-selection,
    // while dedup inside one parse stays consistent.
    // P1-31: pre-size the canon so building it never reallocates;
    // a reallocation would copy the clear-text secrets into a new
    // buffer and free the old one unzeroed. Normalization writes
    // lowercased bytes straight into the canon instead of through
    // temporary Strings that would hold uuid/method copies.
    let mut canon = String::with_capacity(canon_capacity_hint(protocol, server, kind));
    canon_field_lower_trimmed(&mut canon, "protocol", protocol);
    canon_field(&mut canon, "server", &normalize_server(server));
    canon_field(&mut canon, "port", &port.to_string());

    let (method, uuid, password) = identity_fields(kind);
    if let Some(method) = method {
        canon_field_lower_trimmed(&mut canon, "method", method);
    }
    if let Some(uuid) = uuid {
        canon_field_lower_trimmed(&mut canon, "uuid", uuid);
    }
    if let Some(password) = password {
        canon_field(&mut canon, "password", password);
    }
    append_kind_identity(&mut canon, kind);

    // Hash first, then wipe the canonical buffer before it leaves scope:
    // it concatenates passwords, UUIDs, and Reality keys in the clear.
    let hex = sha256::sha256_hex_prefix16(canon.as_bytes());
    zero_string_capacity(&mut canon);
    NodeId::from_hex(hex)
}

/// Appends one length-prefixed identity field (C-11).
fn canon_field(canon: &mut String, key: &str, value: &str) {
    canon.push_str(key);
    canon.push('=');
    canon.push_str(&value.len().to_string());
    canon.push(':');
    canon.push_str(value);
    canon.push('\n');
}

/// Like [`canon_field`] but writes `value` trimmed and ASCII-
/// lowercased directly, without a temporary copy (P1-31). The byte
/// length prefix is the trimmed length, matching the previous
/// `value.trim().to_ascii_lowercase()` spelling exactly.
fn canon_field_lower_trimmed(canon: &mut String, key: &str, value: &str) {
    let trimmed = value.trim();
    canon.push_str(key);
    canon.push('=');
    canon.push_str(&trimmed.len().to_string());
    canon.push(':');
    for byte in trimmed.bytes() {
        canon.push(byte.to_ascii_lowercase() as char);
    }
    canon.push('\n');
}

/// Upper bound on the canon length for `kind`, so the buffer is
/// allocated once (P1-31). Every value that can be appended is
/// counted, plus generous per-field overhead.
fn canon_capacity_hint(protocol: &str, server: &str, kind: &ProxyKind) -> usize {
    let (method, uuid, password) = identity_fields(kind);
    let mut total = 1024usize
        .saturating_add(protocol.len())
        .saturating_add(server.len())
        .saturating_add(method.map_or(0, str::len))
        .saturating_add(uuid.map_or(0, str::len))
        .saturating_add(password.map_or(0, str::len));
    match kind {
        ProxyKind::Vless {
            network,
            server_name,
            flow,
            reality,
            ws,
            grpc_service_name,
            ..
        } => {
            total = total
                .saturating_add(network.len())
                .saturating_add(server_name.as_deref().map_or(0, str::len))
                .saturating_add(flow.as_deref().map_or(0, str::len))
                .saturating_add(grpc_service_name.as_deref().map_or(0, str::len));
            if let Some(reality) = reality {
                total = total
                    .saturating_add(reality.public_key.expose().len())
                    .saturating_add(reality.short_id.len());
            }
            if let Some(ws) = ws {
                total = total.saturating_add(ws.path.len());
                for (key, value) in &ws.headers {
                    total = total
                        .saturating_add(key.len())
                        .saturating_add(value.len())
                        .saturating_add(64);
                }
            }
        }
        ProxyKind::Hysteria2 {
            sni,
            obfs,
            obfs_password,
            ports,
            hop_interval,
            up,
            down,
            ..
        } => {
            for value in [sni, obfs, ports, hop_interval, up, down] {
                total = total.saturating_add(value.as_deref().map_or(0, str::len));
            }
            if let Some(password) = obfs_password {
                total = total.saturating_add(password.expose().len());
            }
        }
        ProxyKind::Anytls { sni, alpn, .. } => {
            total = total.saturating_add(sni.as_deref().map_or(0, str::len));
            if let Some(alpn) = alpn {
                for item in alpn {
                    total = total.saturating_add(item.len()).saturating_add(64);
                }
            }
        }
        ProxyKind::Shadowsocks { .. } | ProxyKind::Vmess { .. } | ProxyKind::Trojan { .. } => {}
    }
    total
}

/// Canonical server spelling for identity: trimmed, lowercased, IPv6
/// brackets removed and address canonicalized, hostname trailing dot
/// removed.
fn normalize_server(server: &str) -> String {
    let trimmed = server.trim();
    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(trimmed);
    if let Ok(ip) = unbracketed.parse::<std::net::IpAddr>() {
        return ip.to_string();
    }
    unbracketed.trim_end_matches('.').to_ascii_lowercase()
}

/// Canonical `skip-cert-verify` identity (C-33): absent and
/// explicit `false` are the same effective node (clash-rs defaults
/// to verifying), so only `true` is written. This changes NodeIds
/// only for nodes that explicitly set `false`; absent/`true` ids
/// are unchanged, as are ids of nodes without non-Host WS headers
/// (the other C-33 change). Stored selections for affected nodes
/// fall back to re-selection, like C-11.
fn canon_skip_cert_verify(canon: &mut String, flag: Option<bool>) {
    if flag == Some(true) {
        canon_field(canon, "skip_cert_verify", "true");
    }
}

fn append_kind_identity(canon: &mut String, kind: &ProxyKind) {
    match kind {
        ProxyKind::Shadowsocks { .. } | ProxyKind::Vmess { .. } | ProxyKind::Trojan { .. } => {}
        ProxyKind::Vless {
            network,
            tls,
            skip_cert_verify,
            server_name,
            flow,
            reality,
            ws,
            grpc_service_name,
            ..
        } => {
            let network = if network.trim().is_empty() {
                "tcp"
            } else {
                network.trim()
            };
            canon_field_lower_trimmed(canon, "network", network);
            canon_field(
                canon,
                "tls",
                if *tls || reality.is_some() {
                    "true"
                } else {
                    "false"
                },
            );
            canon_skip_cert_verify(canon, *skip_cert_verify);
            if let Some(name) = server_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                canon_field_lower_trimmed(canon, "server_name", name);
            }
            if let Some(flow) = flow.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                canon_field_lower_trimmed(canon, "flow", flow);
            }
            if let Some(reality) = reality {
                canon_field(
                    canon,
                    "reality_public_key",
                    reality.public_key.expose().trim(),
                );
                canon_field_lower_trimmed(canon, "reality_short_id", &reality.short_id);
            }
            if let Some(ws) = ws {
                canon_field(canon, "ws_path", &ws.path);
                for (k, v) in &ws.headers {
                    if k.eq_ignore_ascii_case("host") {
                        canon_field_lower_trimmed(canon, "ws_host", v);
                    } else {
                        // C-33: key and value are separate
                        // length-prefixed fields; the old joined
                        // `key=value` form let {a: "b=c"} collide
                        // with {"a=b": "c"}.
                        canon_field_lower_trimmed(canon, "ws_header_key", k);
                        canon_field(canon, "ws_header_value", v);
                    }
                }
            }
            if let Some(svc) = grpc_service_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                canon_field(canon, "grpc_service_name", svc);
            }
        }
        ProxyKind::Hysteria2 {
            sni,
            skip_cert_verify,
            obfs,
            obfs_password,
            ports,
            hop_interval,
            up,
            down,
            ..
        } => {
            if let Some(sni) = sni.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                canon_field_lower_trimmed(canon, "sni", sni);
            }
            canon_skip_cert_verify(canon, *skip_cert_verify);
            if let Some(obfs) = obfs.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                canon_field_lower_trimmed(canon, "obfs", obfs);
            }
            if let Some(pw) = obfs_password {
                canon_field(canon, "obfs_password", pw.expose());
            }
            if let Some(ports) = ports.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                canon_field(canon, "ports", ports);
            }
            if let Some(hop) = hop_interval
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                canon_field(canon, "hop_interval", hop);
            }
            if let Some(up) = up.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                canon_field(canon, "up", up);
            }
            if let Some(down) = down.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                canon_field(canon, "down", down);
            }
        }
        ProxyKind::Anytls {
            sni,
            skip_cert_verify,
            alpn,
            ..
        } => {
            if let Some(sni) = sni.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                canon_field_lower_trimmed(canon, "sni", sni);
            }
            canon_skip_cert_verify(canon, *skip_cert_verify);
            if let Some(alpn) = alpn.as_ref().filter(|v| !v.is_empty()) {
                for item in alpn {
                    canon_field_lower_trimmed(canon, "alpn", item);
                }
            }
            // Stored AnyTLS `udp` is not identity: capability clamps it
            // to false for every generated profile (C-6), so two
            // spellings differing only in stored udp are the same node.
        }
    }
}

/// Borrowed identity fields (P1-31): cloning the uuid/method into
/// owned Strings left unzeroed secret copies behind.
fn identity_fields(kind: &ProxyKind) -> (Option<&str>, Option<&str>, Option<&str>) {
    match kind {
        ProxyKind::Shadowsocks { method, password } => {
            (Some(method.as_str()), None, Some(password.expose()))
        }
        ProxyKind::Vmess { uuid } | ProxyKind::Vless { uuid, .. } => {
            (None, Some(uuid.expose()), None)
        }
        ProxyKind::Trojan { password } => (None, None, Some(password.expose())),
        ProxyKind::Hysteria2 { password, .. } | ProxyKind::Anytls { password, .. } => {
            (None, None, Some(password.expose()))
        }
    }
}

/// A type whose Debug output never contains the original subscription URL.
pub struct SubscriptionUrl(String);

impl SubscriptionUrl {
    /// Wraps a subscription URL.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the original URL. Callers must not log this.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Returns the masked form used for logs and Debug.
    pub fn masked(&self) -> String {
        mask_subscription_url(&self.0)
    }
}

impl Drop for SubscriptionUrl {
    fn drop(&mut self) {
        // P1-31: the URL routinely embeds the subscription token.
        zero_string_capacity(&mut self.0);
    }
}

impl std::fmt::Debug for SubscriptionUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("SubscriptionUrl")
            .field(&self.masked())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/sub")
            .join(name)
    }

    #[test]
    fn clash_intermediate_debug_redacts_secrets() {
        // C-29: derived Debug on the intermediate structs printed
        // password/uuid/Reality key/header values verbatim.
        let secret = "fixture-secret-value";
        let doc = parse_clash_doc(&format!(
            "proxies:\n  - {{name: a, type: vless, server: 203.0.113.1, port: 443, uuid: {secret}, password: {secret}, reality-opts: {{public-key: {secret}}}, ws-opts: {{path: /{secret}, headers: {{Authorization: {secret}}}}}}}\n"
        ))
        .unwrap();
        let debug = format!("{doc:?}");
        assert!(!debug.contains(secret), "{debug}");
        let entry: ClashProxy =
            serde_yaml::from_value(doc.proxies.unwrap().into_iter().next().unwrap()).unwrap();
        let debug = format!("{entry:?}");
        assert!(!debug.contains(secret), "{debug}");
        assert!(debug.contains("***"), "{debug}");
    }

    #[test]
    fn clash_yaml_expansion_is_bounded() {
        // C-30: flat alias list aborts at the entry cap during
        // materialization instead of cloning every copy first.
        let mut doc = String::from(
            "base: &b {name: a, type: ss, server: 203.0.113.1, port: 443, cipher: aes-256-gcm, password: pw123456}\nproxies:\n",
        );
        for _ in 0..(MAX_SUBSCRIPTION_ENTRIES + 100) {
            doc.push_str("  - *b\n");
        }
        assert_eq!(parse_clash_yaml(&doc), Err(SubError::TooLarge));
        // Nested anchors (billion-laughs shape) inside one entry are
        // rejected by the expanded-charge budget or the YAML
        // library's own budget, never materialized in full.
        let mut doc = String::from(
            "proxies:\n  - name: a\n    type: ss\n    server: 203.0.113.1\n    port: 443\n    cipher: aes-256-gcm\n    password: pw123456\n    plugin-opts:\n      l0: &a0 [\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\", \"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\"]\n",
        );
        for i in 1..18 {
            doc.push_str(&format!("      l{i}: &a{i} [*a{}, *a{}]\n", i - 1, i - 1));
        }
        assert!(parse_clash_yaml(&doc).is_err());
        // Deep flow nesting hits the depth cap.
        let doc = format!(
            "proxies:\n  - {{name: a, type: ss, server: 203.0.113.1, port: 443, cipher: aes-256-gcm, password: pw123456, plugin-opts: {}{}}}\n",
            "[".repeat(200),
            "]".repeat(200)
        );
        assert_eq!(parse_clash_yaml(&doc), Err(SubError::TooLarge));
        // Alias references in ignored sections are capped textually.
        let mut doc = String::from("x: [");
        for _ in 0..(MAX_YAML_ALIAS_REFS + 1) {
            doc.push_str("*b,");
        }
        doc.push_str("]\nproxies: []\n");
        assert_eq!(parse_clash_yaml(&doc), Err(SubError::TooLarge));
        // Legitimate merge anchors and tagged entries still parse.
        let doc = "base: &b {cipher: aes-256-gcm}\nproxies:\n  - {<<: *b, name: a, type: ss, server: 203.0.113.1, port: 443, password: pw123456}\n  - !!map {name: c, type: ss, server: 203.0.113.2, port: 443, cipher: aes-128-gcm, password: pw123456}\n";
        let parsed = parse_clash_yaml(doc).unwrap();
        assert_eq!(parsed.nodes.len(), 2);
        // A second YAML document is not silently ignored.
        assert!(parse_clash_yaml("proxies: []\n---\nproxies: []\n").is_err());
    }

    #[test]
    fn duplicate_keys_are_rejected_not_last_wins() {
        // C-31: Clash entry duplicates (known, unknown, nested) fail
        // the document instead of silently keeping the last value.
        for doc in [
            "proxies:\n  - {name: a, name: b, type: ss, server: 203.0.113.1, port: 443, cipher: aes-256-gcm, password: pw123456}\n",
            "proxies:\n  - {name: a, type: ss, server: 203.0.113.1, port: 443, cipher: aes-256-gcm, cipher: aes-128-gcm, password: pw123456}\n",
            "proxies:\n  - {name: a, type: ss, server: 203.0.113.1, port: 443, cipher: aes-256-gcm, password: pw123456, foo: 1, foo: 2}\n",
            "proxies:\n  - {name: a, type: vless, server: 203.0.113.1, port: 443, uuid: u1, network: ws, ws-opts: {path: /a, path: /b}}\n",
            "proxies: []\nproxies: []\n",
        ] {
            assert!(parse_clash_yaml(doc).is_err(), "{doc}");
        }
        // vmess JSON duplicates skip the link instead of last-wins.
        // Base64 of {"add":"203.0.113.1","add":"203.0.113.2",
        // "port":443,"id":"u1","ps":"a"}.
        let link = "vmess://eyJhZGQiOiIyMDMuMC4xMTMuMSIsImFkZCI6IjIwMy4wLjExMy4yIiwicG9ydCI6NDQzLCJpZCI6InUxIiwicHMiOiJhIn0=";
        let parsed = parse_share_links(link).unwrap();
        assert!(parsed.nodes.is_empty());
        assert_eq!(parsed.skipped.len(), 1);
    }

    #[test]
    fn labels_are_sanitized_and_capped() {
        // C-32: newline/ANSI/bidi in a name cannot forge log lines,
        // and over-long labels are truncated.
        let long = "x".repeat(500);
        let doc = format!(
            "proxies:\n  - name: \"evil\\nFORGED\\u001b[31m\\u202eevil {long}\"\n    type: wireguard\n  - name: \"ok\\nname\"\n    type: ss\n    server: 203.0.113.1\n    port: 443\n    cipher: aes-256-gcm\n    password: pw123456\n"
        );
        let parsed = parse_clash_yaml(&doc).unwrap();
        assert_eq!(parsed.nodes.len(), 1);
        assert_eq!(parsed.nodes[0].name, "ok name");
        let skipped = &parsed.skipped[0];
        let name = skipped.name.as_deref().unwrap();
        assert!(!name.contains('\n'), "{name:?}");
        assert!(!name.contains('\u{1b}'), "{name:?}");
        assert!(!name.contains('\u{202e}'), "{name:?}");
        assert!(name.chars().count() <= MAX_NODE_NAME_CHARS + 1, "{name:?}");
        assert!(name.ends_with('…'), "{name:?}");
        // Share-link fragment names go through the same cleaning.
        let parsed =
            parse_share_links("ss://aes-256-gcm:pw123456@203.0.113.1:443#bad%0AFORGED%1B%5B31m")
                .unwrap();
        assert_eq!(parsed.nodes[0].name, "bad FORGED [31m");
    }

    #[test]
    fn clash_parses_ss_and_skips_wireguard() {
        let parsed = parse_path(&fixture("clash-ss-and-wireguard.yaml")).unwrap();
        assert_eq!(parsed.nodes.len(), 1);
        assert_eq!(parsed.skipped.len(), 1);
        let node = &parsed.nodes[0];
        assert_eq!(node.name, "ss-example");
        assert_eq!(node.server, "203.0.113.20");
        assert_eq!(node.port, 8388);
        match &node.kind {
            ProxyKind::Shadowsocks { method, password } => {
                assert_eq!(method, "aes-256-gcm");
                assert_eq!(password.expose(), "example-password-not-real");
            }
            other => panic!("expected ss, got {other:?}"),
        }
        let skipped = &parsed.skipped[0];
        assert_eq!(skipped.type_name, "wireguard");
        assert!(skipped.reason.contains("unsupported"));
        assert_eq!(skipped.name.as_deref(), Some("wg-skip"));
    }

    #[test]
    fn clash_skips_ss_with_plugin_and_keeps_plugin_free_ss() {
        let parsed = parse_path(&fixture("clash-ss-plugin.yaml")).unwrap();
        let names: Vec<&str> = parsed.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["ss-plain", "vless-incomplete"]);
        let plugin = parsed
            .skipped
            .iter()
            .find(|s| s.name.as_deref() == Some("ss-obfs"))
            .expect("plugin ss should be skipped");
        assert_eq!(plugin.type_name, "ss");
        assert!(plugin.reason.contains("plugin"));
        assert!(!plugin.reason.contains("example-password"));
        assert!(!plugin.reason.to_lowercase().contains("obfs-host"));
        let ws = parsed
            .skipped
            .iter()
            .find(|s| s.name.as_deref() == Some("ss-ws"))
            .expect("ws ss should be skipped");
        assert!(ws.reason.contains("TCP"));
        // vless is still parsed as a node (not a landing, not a usable front)
        assert!(parsed.nodes.iter().any(|n| n.name == "vless-incomplete"));
    }

    #[test]
    fn share_link_ss_with_plugin_is_skipped() {
        let parsed = parse_path(&fixture("share-ss-plugin.txt")).unwrap();
        assert!(parsed.nodes.iter().any(|n| n.name == "ss-plain"));
        // Both the plaintext and the legacy Base64 plugin links are
        // skipped; neither becomes a node.
        assert_eq!(
            parsed
                .skipped
                .iter()
                .filter(|s| s.reason.contains("plugin"))
                .count(),
            2
        );
        assert!(parsed
            .skipped
            .iter()
            .any(|s| s.name.as_deref() == Some("ss-legacy-obfs-link")));
        let skipped = parsed
            .skipped
            .iter()
            .find(|s| s.reason.contains("plugin"))
            .expect("plugin link should be skipped");
        assert!(!skipped.reason.contains("example-password"));
        assert_eq!(
            parsed
                .nodes
                .iter()
                .filter(|n| matches!(n.kind, ProxyKind::Shadowsocks { .. }))
                .count(),
            1
        );
    }

    #[test]
    fn ss_plugin_query_encoded_keys_and_plugin_opts_are_skipped() {
        // P1-29: percent-encoded plugin keys and a lone plugin-opts
        // must skip in both SIP002 and legacy forms, never parse as a
        // usable plugin-free front.
        let legacy =
            "ss://YWVzLTI1Ni1nY206ZXhhbXBsZS1wYXNzd29yZC1ub3QtcmVhbEAyMDMuMC4xMTMuMjM6ODM4OA==";
        for line in [
            "ss://aes-256-gcm:fixture-only@203.0.113.21:8388?%70lugin=obfs-local#enc\n".to_string(),
            "ss://aes-256-gcm:fixture-only@203.0.113.21:8388?plugin-opts=obfs%3Dhttp#opts\n".to_string(),
            "ss://aes-256-gcm:fixture-only@203.0.113.21:8388?%70lugin%2Dopts=obfs%3Dhttp#enc-opts\n".to_string(),
            "ss://aes-256-gcm:fixture-only@203.0.113.21:8388?plugin-opts#bare-opts\n".to_string(),
            "ss://aes-256-gcm:fixture-only@203.0.113.21:8388?PLUGIN=obfs-local#upper\n".to_string(),
            format!("{legacy}?%70lugin=obfs-local#legacy-enc\n"),
            format!("{legacy}?plugin-opts=obfs%3Dhttp#legacy-opts\n"),
        ] {
            let parsed = parse_share_links(&line).unwrap();
            assert!(parsed.nodes.is_empty(), "{line}");
            assert_eq!(parsed.skipped.len(), 1, "{line}");
            assert!(parsed.skipped[0].reason.contains("plugin"), "{line}");
            assert!(!parsed.skipped[0].reason.contains("fixture-only"), "{line}");
        }
        // No plugin named: empty plugin= and unrelated keys still parse.
        for line in [
            "ss://aes-256-gcm:fixture-only@203.0.113.21:8388?plugin=#empty\n",
            "ss://aes-256-gcm:fixture-only@203.0.113.21:8388?other=plugin#other\n",
            "ss://aes-256-gcm:fixture-only@203.0.113.21:8388#plain\n",
        ] {
            let parsed = parse_share_links(line).unwrap();
            assert_eq!(parsed.nodes.len(), 1, "{line}");
        }
    }

    #[test]
    fn share_links_cover_base64_and_plaintext_ss_and_other_schemes() {
        // Covers SIP002 userinfo Base64 and plaintext userinfo forms of ss://.
        let parsed = parse_path(&fixture("share-links.txt")).unwrap();
        let names: Vec<&str> = parsed.nodes.iter().map(|n| n.name.as_str()).collect();
        assert!(
            names.contains(&"ss-b64"),
            "missing SIP002 Base64 ss: {names:?}"
        );
        assert!(
            names.contains(&"ss-plain"),
            "missing plaintext ss: {names:?}"
        );
        assert!(names.contains(&"vless-r"));
        assert!(names.contains(&"trojan-ex"));
        assert!(names.contains(&"hy2-ex"));
        assert!(names.contains(&"hy2-alias"));
        assert!(names.contains(&"vmess-ex"));
        assert_eq!(parsed.nodes.len(), 7);
        assert!(parsed.skipped.is_empty());
    }

    #[test]
    fn broken_yaml_is_rejected() {
        match parse_path(&fixture("broken.yaml")).unwrap_err() {
            SubError::InvalidYaml(_) => {}
            other => panic!("expected invalid yaml, got {other:?}"),
        }
    }

    #[test]
    fn document_error_never_echoes_misplaced_secret() {
        // C-28: a secret pasted where a list belongs must not come back
        // in the error (serde quotes the offending scalar).
        let err = parse_clash_yaml("proxies: fixture-secret-value\n").unwrap_err();
        assert!(matches!(err, SubError::InvalidYaml(_)));
        assert!(!err.to_string().contains("fixture-secret-value"), "{err}");
        assert!(!format!("{err:?}").contains("fixture-secret-value"));
    }

    #[test]
    fn node_id_is_stable_and_ignores_name() {
        let a = parse_share_links(
            "ss://aes-256-gcm:example-password-not-real@203.0.113.21:8388#first\n",
        )
        .unwrap();
        let b = parse_share_links(
            "ss://aes-256-gcm:example-password-not-real@203.0.113.21:8388#renamed\n",
        )
        .unwrap();
        assert_eq!(a.nodes[0].id, b.nodes[0].id);
        assert_ne!(a.nodes[0].name, b.nodes[0].name);
        assert_eq!(a.nodes[0].id.as_str().len(), 32);
    }

    #[test]
    fn mask_subscription_url_keeps_only_scheme_host_and_query_keys() {
        // C-9: path segments are masked too; they routinely embed the
        // subscription token.
        let masked = mask_subscription_url("https://sub.example.com/path?token=secret-value");
        assert_eq!(masked, "https://sub.example.com/•••?token=•••");
        assert!(!masked.contains("secret-value"));
    }

    #[test]
    fn mask_subscription_url_hides_username_fragment_and_bare_pairs() {
        // C-9: username, fragment and value-less query pairs can each
        // be the token.
        let masked = mask_subscription_url(
            "https://token-user:secret-pass@sub.example.com/sub/secret-path?secret-bare#secret-frag",
        );
        for leaked in [
            "token-user",
            "secret-pass",
            "secret-path",
            "secret-bare",
            "secret-frag",
        ] {
            assert!(!masked.contains(leaked), "{leaked} in {masked}");
        }
        assert!(
            masked.starts_with("https://•••:•••@sub.example.com/"),
            "{masked}"
        );
    }

    #[test]
    fn mask_subscription_url_unparsed_input_never_echoes_verbatim() {
        // C-9: unparseable input collapses to a scheme/host skeleton
        // or to the mask alone.
        assert_eq!(
            mask_subscription_url(
                "https://user:secret@sub.example.com:99999/sub/secret?token=secret#secret"
            ),
            "https://sub.example.com:99999"
        );
        assert_eq!(mask_subscription_url("not a url secret-value"), "•••");
        assert_eq!(mask_subscription_url("secret-value"), "•••");
    }

    #[test]
    fn zero_string_capacity_wipes_beyond_len() {
        // P1-31: bytes past `len` (a truncated longer secret, spare
        // capacity) are wiped too, not just the live prefix.
        let mut value = String::with_capacity(64);
        value.push_str("example-password-not-real-longer");
        let capacity = value.capacity();
        while value.len() < capacity {
            value.push('x');
        }
        value.truncate(7);
        zero_string_capacity(&mut value);
        assert!(value.is_empty());
        assert_eq!(value.capacity(), capacity);
        // SAFETY: read-only inspection of the fully initialized allocation.
        let slots = unsafe { value.as_mut_vec() }.spare_capacity_mut();
        assert!(slots.iter().all(|slot| unsafe { slot.assume_init() } == 0));

        let mut raw = Vec::with_capacity(32);
        raw.extend_from_slice(b"example-password-not-real");
        let capacity = raw.capacity();
        raw.resize(capacity, b'x');
        raw.truncate(3);
        zero_bytes_capacity(&mut raw);
        assert!(raw.is_empty());
        assert_eq!(raw.capacity(), capacity);
        // SAFETY: resize initialized every slot before truncation.
        assert!(raw
            .spare_capacity_mut()
            .iter()
            .all(|slot| unsafe { slot.assume_init() } == 0));
    }

    #[test]
    fn subscription_url_debug_is_masked() {
        let url = SubscriptionUrl::new("https://sub.example.com/path?token=secret-value");
        let rendered = format!("{url:?}");
        assert!(rendered.contains("•••"));
        assert!(!rendered.contains("secret-value"));
        assert!(rendered.contains("sub.example.com"));
        assert!(!rendered.contains("/path"));
    }

    #[test]
    fn cache_keeps_nodes_on_update_failure() {
        let parsed = parse_path(&fixture("clash-ss-and-wireguard.yaml")).unwrap();
        let mut cache = SubscriptionCache::default();
        let t0 = SystemTime::UNIX_EPOCH;
        cache.apply_success(parsed.clone(), t0);
        assert_eq!(cache.nodes.len(), 1);
        assert!(cache.last_error.is_none());
        cache.apply_failure("simulated refresh failure");
        assert_eq!(cache.nodes, parsed.nodes);
        assert_eq!(cache.skipped, parsed.skipped);
        assert_eq!(cache.last_success_at, Some(t0));
        assert_eq!(
            cache.last_error.as_deref(),
            Some("simulated refresh failure")
        );
    }

    #[test]
    fn cache_refuses_all_skipped_refresh_over_good_nodes() {
        // C-10: one garbage response must not clear good nodes.
        let good = parse_path(&fixture("clash-ss-and-wireguard.yaml")).unwrap();
        let mut cache = SubscriptionCache::default();
        let t0 = SystemTime::UNIX_EPOCH;
        cache.apply_success(good.clone(), t0);
        let garbage = parse_share_links("ss://bogus@@@#bad\n").unwrap();
        assert!(garbage.nodes.is_empty() && !garbage.skipped.is_empty());
        cache.apply_success(garbage, t0 + std::time::Duration::from_secs(60));
        assert_eq!(cache.nodes, good.nodes);
        assert_eq!(cache.skipped, good.skipped);
        assert_eq!(cache.last_success_at, Some(t0));
        assert!(cache.last_error.is_some());
        // A first load with only skipped entries is still accepted, so
        // the skipped reasons stay visible.
        let mut fresh = SubscriptionCache::default();
        let only_bad = parse_share_links("ss://bogus@@@#bad\n").unwrap();
        fresh.apply_success(only_bad, t0);
        assert!(fresh.nodes.is_empty());
        assert_eq!(fresh.skipped.len(), 1);
        assert!(fresh.last_error.is_none());
    }

    #[test]
    fn clash_yaml_with_cjk_names_does_not_panic_on_scheme_scan() {
        // "  - name: " is 10 bytes; a 3-byte CJK scalar starting there makes
        // byte index 12 (the length of "hysteria2://") fall inside the character.
        // share_scheme used to slice by byte length and panic.
        let text = concat!(
            "proxies:\n",
            "  - name: 剩余示例节点\n",
            "    type: ss\n",
            "    server: 203.0.113.20\n",
            "    port: 8388\n",
            "    cipher: aes-256-gcm\n",
            "    password: example-password-not-real\n",
        );
        let parsed = parse_subscription(text).expect("CJK names must not panic the scheme scanner");
        assert_eq!(parsed.nodes.len(), 1);
        assert_eq!(parsed.nodes[0].name, "剩余示例节点");
        assert!(share_scheme("  - name: 剩余示例节点").is_none());
        assert_eq!(share_scheme("hysteria2://example"), Some("hysteria2://"));
    }

    #[test]
    fn clash_parses_vless_and_hysteria2_fronts_and_skips_incomplete() {
        let parsed = parse_path(&fixture("clash-vless-hy2-fronts.yaml")).unwrap();
        let names: Vec<&str> = parsed.nodes.iter().map(|n| n.name.as_str()).collect();
        for expected in [
            "vless-tcp-tls",
            "vless-tcp-reality",
            "vless-ws-tls",
            "vless-grpc-tls",
            "hy2-plain",
            "hy2-auth-alias",
            "vless-xhttp",
            "vless-ws-nopath",
            "hy2-bad-obfs",
        ] {
            assert!(names.contains(&expected), "missing {expected} in {names:?}");
        }
        let skipped_names: Vec<_> = parsed
            .skipped
            .iter()
            .filter_map(|s| s.name.as_deref())
            .collect();
        // plugin SS still skipped at parse; illegal obfs/xhttp stay as nodes
        // (classify decides usable vs skipped).
        for item in &parsed.skipped {
            assert!(!item.reason.to_lowercase().contains("example-password"));
            assert!(!item.reason.contains("00000000"));
            assert!(!item.reason.contains("AAAAAAAAAAAAAAAA"));
        }
        let reality = parsed
            .nodes
            .iter()
            .find(|n| n.name == "vless-tcp-reality")
            .unwrap();
        match &reality.kind {
            ProxyKind::Vless {
                tls,
                reality,
                flow,
                network,
                ..
            } => {
                assert_eq!(network, "tcp");
                assert!(*tls);
                assert!(reality.is_some());
                assert_eq!(flow.as_deref(), Some("xtls-rprx-vision"));
                assert!(!reality.as_ref().unwrap().public_key.expose().is_empty());
            }
            other => panic!("expected vless, got {other:?}"),
        }
        let _ = skipped_names;
    }

    #[test]
    fn share_links_parse_complete_vless_and_hy2_fields() {
        let parsed = parse_path(&fixture("share-vless-hy2.txt")).unwrap();
        let tcp_tls = parsed
            .nodes
            .iter()
            .find(|n| n.name == "vless-tcp-tls")
            .unwrap();
        match &tcp_tls.kind {
            ProxyKind::Vless {
                tls,
                network,
                reality,
                ..
            } => {
                assert_eq!(network, "tcp");
                assert!(*tls);
                assert!(reality.is_none());
            }
            other => panic!("expected vless, got {other:?}"),
        }
        let ws = parsed
            .nodes
            .iter()
            .find(|n| n.name == "vless-ws-tls")
            .unwrap();
        match &ws.kind {
            ProxyKind::Vless {
                network, ws, tls, ..
            } => {
                assert_eq!(network, "ws");
                assert!(*tls);
                assert_eq!(ws.as_ref().unwrap().path, "/vless-ws");
                assert_eq!(
                    ws.as_ref().unwrap().headers.get("Host").map(String::as_str),
                    Some("example.com")
                );
            }
            other => panic!("expected vless, got {other:?}"),
        }
        let hy2 = parsed
            .nodes
            .iter()
            .find(|n| n.name == "hy2-salamander")
            .unwrap();
        match &hy2.kind {
            ProxyKind::Hysteria2 {
                obfs,
                obfs_password,
                sni,
                ..
            } => {
                assert_eq!(obfs.as_deref(), Some("salamander"));
                assert!(obfs_password.is_some());
                assert_eq!(sni.as_deref(), Some("example.com"));
            }
            other => panic!("expected hy2, got {other:?}"),
        }
        for node in &parsed.nodes {
            let dbg = format!("{node:?}");
            assert!(!dbg.contains("example-password-not-real"));
            assert!(!dbg.contains("example-obfs-password"));
        }
    }

    #[test]
    fn trojan_and_hysteria2_password_forms() {
        fn trojan_password(line: &str) -> String {
            match parse_share_links(line).unwrap().nodes.pop().unwrap().kind {
                ProxyKind::Trojan { password } => password.expose().to_string(),
                other => panic!("expected trojan, got {other:?}"),
            }
        }
        fn hy2_password(line: &str) -> String {
            match parse_share_links(line).unwrap().nodes.pop().unwrap().kind {
                ProxyKind::Hysteria2 { password, .. } => password.expose().to_string(),
                other => panic!("expected hysteria2, got {other:?}"),
            }
        }
        // user:password form: the password part wins, the username is not it.
        assert_eq!(
            trojan_password("trojan://alice:secret-pw@203.0.113.21:443#t\n"),
            "secret-pw"
        );
        assert_eq!(
            hy2_password("hysteria2://alice:secret-pw@203.0.113.21:443#h\n"),
            "secret-pw"
        );
        // Bare password form: the username is the password.
        assert_eq!(
            trojan_password("trojan://secret-pw@203.0.113.21:443#t\n"),
            "secret-pw"
        );
        assert_eq!(
            hy2_password("hy2://secret-pw@203.0.113.21:443#h\n"),
            "secret-pw"
        );
        // Empty username with a password part.
        assert_eq!(
            trojan_password("trojan://:secret-pw@203.0.113.21:443#t\n"),
            "secret-pw"
        );
        assert_eq!(
            hy2_password("hysteria2://:secret-pw@203.0.113.21:443#h\n"),
            "secret-pw"
        );
        // Percent-decoding applies to the password part too.
        assert_eq!(
            trojan_password("trojan://alice:p%40ss%3Aw0rd@203.0.113.21:443#t\n"),
            "p@ss:w0rd"
        );
        // No userinfo at all is skipped with a reason, not an empty
        // password (per-line skip semantics).
        for line in [
            "trojan://203.0.113.21:443#t\n",
            "hysteria2://203.0.113.21:443#h\n",
        ] {
            let parsed = parse_share_links(line).unwrap();
            assert!(parsed.nodes.is_empty());
            assert_eq!(parsed.skipped.len(), 1);
            assert!(parsed.skipped[0].reason.contains("missing userinfo"));
        }
    }

    #[test]
    fn empty_password_part_and_vless_password_part_are_skipped() {
        // P1-27: `user:@host` must not promote the username to password,
        // and a VLESS password part must not be silently dropped.
        for line in [
            "trojan://alice:@203.0.113.21:443#t\n",
            "hysteria2://alice:@203.0.113.21:443#h\n",
            "hy2://alice:@203.0.113.21:443#h\n",
            "vless://00000000-0000-4000-8000-000000000001:extra@203.0.113.10:443?security=tls#a\n",
            "vless://00000000-0000-4000-8000-000000000001:@203.0.113.10:443?security=tls#a\n",
        ] {
            let parsed = parse_share_links(line).unwrap();
            assert!(parsed.nodes.is_empty(), "{line}");
            assert_eq!(parsed.skipped.len(), 1, "{line}");
            assert!(
                !parsed.skipped[0].reason.contains("alice"),
                "{line}: {}",
                parsed.skipped[0].reason
            );
        }
        // The legitimate forms still parse: bare password, user:password
        // and :password for trojan/hy2; bare uuid for vless.
        for line in [
            "trojan://secret-pw@203.0.113.21:443#t\n",
            "trojan://alice:secret-pw@203.0.113.21:443#t\n",
            "hysteria2://:secret-pw@203.0.113.21:443#h\n",
            "vless://00000000-0000-4000-8000-000000000001@203.0.113.10:443?security=tls#a\n",
        ] {
            let parsed = parse_share_links(line).unwrap();
            assert_eq!(parsed.nodes.len(), 1, "{line}");
        }
    }

    #[test]
    fn bad_share_link_lines_are_skipped_and_duplicates_dropped() {
        let text = "ss://aes-256-gcm:example-password-not-real@203.0.113.21:8388#first\nss://aes-256-gcm:example-password-not-real@203.0.113.21:8388#second-name\nss://bogus@@@#bad\nnot-a-link\n";
        let parsed = parse_share_links(text).unwrap();
        // The duplicate (same id, different display name) keeps the
        // first occurrence; the bad and unknown lines are skipped, and
        // neither aborts the file.
        assert_eq!(parsed.nodes.len(), 1);
        assert_eq!(parsed.nodes[0].name, "first");
        assert_eq!(parsed.skipped.len(), 3);
        assert!(parsed
            .skipped
            .iter()
            .any(|s| s.reason.contains("duplicate node id")));
        assert!(parsed
            .skipped
            .iter()
            .any(|s| s.reason.contains("not a supported share link")));
        // A file of only bad lines parses to no nodes, not an error.
        let only_bad = parse_share_links("ss://bogus@@@#bad\n").unwrap();
        assert!(only_bad.nodes.is_empty());
        assert_eq!(only_bad.skipped.len(), 1);
    }

    #[test]
    fn clash_bad_entries_are_skipped_not_fatal() {
        // P1-28: one entry with a field type mismatch, a scalar entry
        // and a bad nested opts block skip individually; the usable
        // entries around them still parse.
        let text = concat!(
            "proxies:\n",
            "  - name: good-ss\n",
            "    type: ss\n",
            "    server: 203.0.113.21\n",
            "    port: 8388\n",
            "    cipher: aes-256-gcm\n",
            "    password: fixture-only\n",
            "  - name: [not, a, string]\n",
            "    type: ss\n",
            "    server: 203.0.113.22\n",
            "    port: 8388\n",
            "    cipher: aes-256-gcm\n",
            "    password: fixture-secret-bad-name\n",
            "  - name: bad-cipher\n",
            "    type: ss\n",
            "    server: 203.0.113.23\n",
            "    port: 8388\n",
            "    cipher: {nested: map}\n",
            "    password: fixture-secret-bad-cipher\n",
            "  - just-a-scalar\n",
            "  - name: bad-ws-opts\n",
            "    type: vless\n",
            "    server: 203.0.113.24\n",
            "    port: 443\n",
            "    uuid: 00000000-0000-4000-8000-000000000001\n",
            "    ws-opts: not-a-mapping\n",
            "  - name: good-trojan\n",
            "    type: trojan\n",
            "    server: 203.0.113.25\n",
            "    port: 443\n",
            "    password: fixture-only\n",
        );
        let parsed = parse_clash_yaml(text).unwrap();
        let names: Vec<&str> = parsed.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["good-ss", "good-trojan"]);
        assert_eq!(parsed.skipped.len(), 4);
        assert!(parsed
            .skipped
            .iter()
            .any(|s| s.name.as_deref() == Some("bad-cipher")
                && s.type_name == "ss"
                && s.reason.contains("field type mismatch")));
        assert!(parsed
            .skipped
            .iter()
            .any(|s| s.reason.contains("not a mapping")));
        for item in &parsed.skipped {
            assert!(!item.reason.contains("fixture-secret"), "{}", item.reason);
        }
        // A structurally invalid document still fails as a whole.
        assert!(matches!(
            parse_clash_yaml("proxies: not-a-list\n"),
            Err(SubError::InvalidYaml(_))
        ));
        assert_eq!(parse_clash_yaml("other: 1\n"), Err(SubError::NoProxies));
    }

    #[test]
    fn clash_anchored_entry_fields_still_merge() {
        // P1-28 regression guard: per-entry Value parsing must keep
        // YAML anchor/merge behaviour for common-field anchors.
        let text = concat!(
            "proxies:\n",
            "  - &common\n",
            "    type: ss\n",
            "    server: 203.0.113.21\n",
            "    port: 8388\n",
            "    cipher: aes-256-gcm\n",
            "    password: fixture-only\n",
            "    name: anchored-one\n",
            "  - <<: *common\n",
            "    name: anchored-two\n",
            "    server: 203.0.113.22\n",
        );
        let parsed = parse_clash_yaml(text).unwrap();
        let names: Vec<&str> = parsed.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["anchored-one", "anchored-two"]);
        assert!(parsed.skipped.is_empty(), "{:?}", parsed.skipped);
    }

    #[test]
    fn ss_method_case_dedups_and_stores_canonical_spelling() {
        // P1-28: method case alone must not keep two copies of a node,
        // in either parse mode, and the stored spelling is canonical.
        let clash = parse_clash_yaml(
            "proxies:\n  - name: upper\n    type: ss\n    server: 203.0.113.21\n    port: 8388\n    cipher: AES-256-GCM\n    password: fixture-only\n  - name: lower\n    type: ss\n    server: 203.0.113.21\n    port: 8388\n    cipher: aes-256-gcm\n    password: fixture-only\n",
        )
        .unwrap();
        assert_eq!(clash.nodes.len(), 1);
        assert_eq!(clash.skipped.len(), 1);
        assert!(clash.skipped[0].reason.contains("duplicate node id"));
        match &clash.nodes[0].kind {
            ProxyKind::Shadowsocks { method, .. } => assert_eq!(method, "aes-256-gcm"),
            other => panic!("expected ss, got {other:?}"),
        }
        let share = parse_share_links(
            "ss://AES-256-GCM:fixture-only@203.0.113.21:8388#upper\nss://aes-256-gcm:fixture-only@203.0.113.21:8388#lower\n",
        )
        .unwrap();
        assert_eq!(share.nodes.len(), 1);
        assert_eq!(share.nodes[0].id, clash.nodes[0].id);
        match &share.nodes[0].kind {
            ProxyKind::Shadowsocks { method, .. } => assert_eq!(method, "aes-256-gcm"),
            other => panic!("expected ss, got {other:?}"),
        }
    }

    #[test]
    fn clash_duplicate_proxies_keep_first_occurrence() {
        let text = "proxies:\n  - name: one\n    type: ss\n    server: 203.0.113.21\n    port: 8388\n    cipher: aes-256-gcm\n    password: fixture-only\n  - name: two\n    type: ss\n    server: 203.0.113.21\n    port: 8388\n    cipher: aes-256-gcm\n    password: fixture-only\n";
        let parsed = parse_clash_yaml(text).unwrap();
        assert_eq!(parsed.nodes.len(), 1);
        assert_eq!(parsed.nodes[0].name, "one");
        assert_eq!(parsed.skipped.len(), 1);
        assert!(parsed.skipped[0].reason.contains("duplicate node id"));
    }

    #[test]
    fn ss_node_id_stays_stable_and_vless_ids_depend_on_transport() {
        let a = parse_share_links(
            "ss://aes-256-gcm:example-password-not-real@203.0.113.21:8388#first\n",
        )
        .unwrap();
        // Pin updated for the C-11 length-prefixed canon; every NodeId
        // changed, stored selections by id must be re-made.
        assert_eq!(a.nodes[0].id.as_str(), "c64634c02f3e958e32062b2886d893b9");

        let tcp = parse_share_links(
            "vless://00000000-0000-4000-8000-000000000001@203.0.113.10:443?security=tls&sni=example.com#a\n",
        )
        .unwrap();
        let ws = parse_share_links(
            "vless://00000000-0000-4000-8000-000000000001@203.0.113.10:443?security=tls&type=ws&path=/ws&host=example.com#b\n",
        )
        .unwrap();
        assert_ne!(tcp.nodes[0].id, ws.nodes[0].id);
        assert_eq!(tcp.nodes[0].id, tcp.nodes[0].id);
        let renamed = parse_share_links(
            "vless://00000000-0000-4000-8000-000000000001@203.0.113.10:443?security=tls&sni=example.com#renamed\n",
        )
        .unwrap();
        assert_eq!(tcp.nodes[0].id, renamed.nodes[0].id);
    }

    #[test]
    fn node_id_canon_cannot_be_forged_and_normalizes_spelling() {
        // C-11: a password embedding a forged field line must not
        // collide with a node whose real fields spell that line.
        let forged = compute_node_id(
            "ss",
            "203.0.113.21",
            8388,
            &ProxyKind::Shadowsocks {
                method: "aes-256-gcm".into(),
                password: Secret::new("x\nmethod=aes-128-gcm"),
            },
        );
        let plain = compute_node_id(
            "ss",
            "203.0.113.21",
            8388,
            &ProxyKind::Shadowsocks {
                method: "aes-128-gcm".into(),
                password: Secret::new("x"),
            },
        );
        assert_ne!(forged, plain);
        // Same node, different spelling: method case, host case and
        // trailing dot, IPv6 brackets and expansion.
        let a =
            parse_share_links("ss://AES-256-GCM:example-password-not-real@Example.COM.:8388#a\n")
                .unwrap();
        let b =
            parse_share_links("ss://aes-256-gcm:example-password-not-real@example.com:8388#b\n")
                .unwrap();
        assert_eq!(a.nodes[0].id, b.nodes[0].id);
        let v6a = compute_node_id(
            "ss",
            "[2001:0db8:0000:0000:0000:0000:0000:0020]",
            8388,
            &ProxyKind::Shadowsocks {
                method: "aes-256-gcm".into(),
                password: Secret::new("fixture-only"),
            },
        );
        let v6b = compute_node_id(
            "ss",
            "2001:db8::20",
            8388,
            &ProxyKind::Shadowsocks {
                method: "aes-256-gcm".into(),
                password: Secret::new("fixture-only"),
            },
        );
        assert_eq!(v6a, v6b);
    }

    #[test]
    fn node_id_canon_ws_header_and_skip_cert_verify() {
        // C-33: {a: "b=c"} must not collide with {"a=b": "c"}, and
        // skip-cert-verify absent must equal explicit false.
        fn vless(headers: &[(&str, &str)], skip: Option<bool>) -> ProxyKind {
            ProxyKind::Vless {
                uuid: Secret::new("00000000-0000-4000-8000-000000000001"),
                network: "ws".into(),
                tls: true,
                skip_cert_verify: skip,
                server_name: Some("example.com".into()),
                flow: None,
                reality: None,
                ws: Some(VlessWsOpts {
                    path: "/ws".into(),
                    headers: headers
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect(),
                }),
                grpc_service_name: None,
            }
        }
        let a = compute_node_id("vless", "203.0.113.10", 443, &vless(&[("a", "b=c")], None));
        let b = compute_node_id("vless", "203.0.113.10", 443, &vless(&[("a=b", "c")], None));
        assert_ne!(a, b);
        let absent = compute_node_id("vless", "203.0.113.10", 443, &vless(&[], None));
        let explicit_false =
            compute_node_id("vless", "203.0.113.10", 443, &vless(&[], Some(false)));
        let explicit_true = compute_node_id("vless", "203.0.113.10", 443, &vless(&[], Some(true)));
        assert_eq!(absent, explicit_false);
        assert_ne!(absent, explicit_true);
    }

    #[test]
    fn vless_share_link_unknown_security_encryption_headertype_skip() {
        // C-12: unknown security must not silently mean no TLS.
        for link in [
            "vless://00000000-0000-4000-8000-000000000001@203.0.113.10:443?security=xtls#a",
            "vless://00000000-0000-4000-8000-000000000001@203.0.113.10:443?security=tls&encryption=aes-128-gcm#a",
            "vless://00000000-0000-4000-8000-000000000001@203.0.113.10:443?security=tls&headerType=http#a",
        ] {
            let parsed = parse_share_links(&format!("{link}\n")).unwrap();
            assert!(parsed.nodes.is_empty(), "{link}");
            assert_eq!(parsed.skipped.len(), 1, "{link}");
        }
        let ok = parse_share_links(
            "vless://00000000-0000-4000-8000-000000000001@203.0.113.10:443?security=none&encryption=none&headerType=none#a\n",
        )
        .unwrap();
        assert_eq!(ok.nodes.len(), 1);
    }

    #[test]
    fn share_link_host_port_validation_and_bare_ipv6() {
        // C-13: port 0 and empty IPv6 host skip; IPv6 stored bare.
        for link in [
            "vless://00000000-0000-4000-8000-000000000001@203.0.113.10:0#a",
            "trojan://fixture-only@203.0.113.10:0#a",
            "hysteria2://fixture-only@203.0.113.10:0#a",
            "ss://aes-256-gcm:fixture-only@[]:8388#a",
        ] {
            let parsed = parse_share_links(&format!("{link}\n")).unwrap();
            assert!(parsed.nodes.is_empty(), "{link}");
            assert_eq!(parsed.skipped.len(), 1, "{link}");
        }
        let v6 = parse_share_links(
            "vless://00000000-0000-4000-8000-000000000001@[2001:db8::10]:443?security=tls#a\n",
        )
        .unwrap();
        assert_eq!(v6.nodes[0].server, "2001:db8::10");
        let clash = parse_clash_yaml(
            "proxies:\n  - name: v6\n    type: ss\n    server: '[2001:db8::20]'\n    port: 8388\n    cipher: aes-256-gcm\n    password: fixture-only\n",
        )
        .unwrap();
        assert_eq!(clash.nodes[0].server, "2001:db8::20");
    }

    #[test]
    fn clash_password_spaces_are_preserved() {
        // C-15: quoted spaces survive for ss/hy2/anytls passwords.
        let parsed = parse_clash_yaml(
            "proxies:\n  - name: ss\n    type: ss\n    server: 203.0.113.21\n    port: 8388\n    cipher: aes-256-gcm\n    password: ' fixture-only '\n  - name: hy2\n    type: hysteria2\n    server: 203.0.113.22\n    port: 443\n    password: ' fixture-only '\n    obfs-password: ' obfs-only '\n",
        )
        .unwrap();
        assert_eq!(parsed.nodes.len(), 2);
        for node in &parsed.nodes {
            match &node.kind {
                ProxyKind::Shadowsocks { password, .. } => {
                    assert_eq!(password.expose(), " fixture-only ");
                }
                ProxyKind::Hysteria2 {
                    password,
                    obfs_password,
                    ..
                } => {
                    assert_eq!(password.expose(), " fixture-only ");
                    assert_eq!(
                        obfs_password.as_ref().map(|s| s.expose()),
                        Some(" obfs-only ")
                    );
                }
                other => panic!("unexpected kind {other:?}"),
            }
        }
    }

    #[test]
    fn oversized_subscription_is_refused() {
        // C-16: byte cap and entry cap both fail closed.
        let big = "x".repeat(MAX_SUBSCRIPTION_BYTES + 1);
        assert_eq!(parse_subscription(&big), Err(SubError::TooLarge));
        let many = "ss://bogus@@@#bad\n".repeat(MAX_SUBSCRIPTION_ENTRIES + 1);
        assert_eq!(parse_share_links(&many), Err(SubError::TooLarge));
    }

    #[test]
    fn clash_parses_anytls_fronts_and_skips_incomplete() {
        let parsed = parse_path(&fixture("clash-anytls-fronts.yaml")).unwrap();
        let names: Vec<&str> = parsed.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "anytls-plain",
                "anytls-full",
                "anytls-alpn-string",
                "anytls-ignored-fields",
            ]
        );
        let plain = parsed
            .nodes
            .iter()
            .find(|n| n.name == "anytls-plain")
            .unwrap();
        match &plain.kind {
            ProxyKind::Anytls {
                password,
                sni,
                skip_cert_verify,
                alpn,
                udp,
            } => {
                assert_eq!(password.expose(), "example-password-not-real");
                assert_eq!(sni.as_deref(), Some("example.com"));
                assert!(skip_cert_verify.is_none());
                assert!(alpn.is_none());
                assert!(udp.is_none());
            }
            other => panic!("expected anytls, got {other:?}"),
        }
        let full = parsed
            .nodes
            .iter()
            .find(|n| n.name == "anytls-full")
            .unwrap();
        match &full.kind {
            ProxyKind::Anytls {
                skip_cert_verify,
                alpn,
                udp,
                sni,
                ..
            } => {
                assert_eq!(sni.as_deref(), Some("example.com"));
                assert_eq!(*skip_cert_verify, Some(true));
                assert_eq!(
                    alpn.as_deref(),
                    Some(["h2".to_string(), "http/1.1".to_string()].as_slice())
                );
                assert_eq!(*udp, Some(true));
            }
            other => panic!("expected anytls, got {other:?}"),
        }
        let alpn_s = parsed
            .nodes
            .iter()
            .find(|n| n.name == "anytls-alpn-string")
            .unwrap();
        match &alpn_s.kind {
            ProxyKind::Anytls { alpn, .. } => {
                assert_eq!(alpn.as_deref(), Some(["h2".to_string()].as_slice()));
            }
            other => panic!("expected anytls, got {other:?}"),
        }
        assert_eq!(alpn_s.server, "2001:db8::50");

        let reasons: Vec<_> = parsed
            .skipped
            .iter()
            .map(|s| (s.name.as_deref(), s.type_name.as_str(), s.reason.as_str()))
            .collect();
        assert!(
            reasons.iter().any(|(n, t, r)| {
                *n == Some("anytls-missing-password")
                    && *t == "anytls"
                    && r.contains("missing password")
            }),
            "{reasons:?}"
        );
        assert!(
            reasons.iter().any(
                |(n, _, r)| *n == Some("anytls-missing-server") && r.contains("missing server")
            ),
            "{reasons:?}"
        );
        assert!(
            reasons.iter().any(|(n, _, r)| {
                *n == Some("anytls-missing-port") && r.contains("missing or invalid port")
            }),
            "{reasons:?}"
        );
        assert!(
            reasons.iter().any(|(n, _, r)| {
                *n == Some("anytls-mtls")
                    && r.contains("mTLS")
                    && r.contains("tls-cert")
                    && r.contains("tls-key")
            }),
            "{reasons:?}"
        );
        assert!(
            reasons
                .iter()
                .any(|(n, _, r)| n.is_none() && r.contains("missing name")),
            "{reasons:?}"
        );
        for item in &parsed.skipped {
            assert!(!item.reason.contains("example-password"));
            assert!(!item.reason.to_lowercase().contains("begin "));
            assert!(!item.reason.contains("example-client"));
        }
        for node in &parsed.nodes {
            let dbg = format!("{node:?}");
            assert!(!dbg.contains("example-password-not-real"));
        }

        let renamed = parse_clash_yaml(
            r#"
proxies:
  - name: "renamed"
    type: anytls
    server: 203.0.113.50
    port: 443
    password: "example-password-not-real"
    sni: example.com
"#,
        )
        .unwrap();
        assert_eq!(plain.id, renamed.nodes[0].id);

        let different_sni = parse_clash_yaml(
            r#"
proxies:
  - name: "anytls-plain"
    type: anytls
    server: 203.0.113.50
    port: 443
    password: "example-password-not-real"
    sni: other.example.com
"#,
        )
        .unwrap();
        assert_ne!(plain.id, different_sni.nodes[0].id);
    }
}
