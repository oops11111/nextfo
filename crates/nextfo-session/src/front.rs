//! Front-hop classification and selection, shared by `nextfo-cli` and the
//! NextfoGuard service (moved from the CLI in M5 PR-d2).

use std::fmt;

use nextfo_core::{ProxyKind, ProxyNode};
use nextfo_dataplane::clashrs_config::is_allowed_front_ss_cipher;
use nextfo_sub::{ParseResult, SkippedNode};

/// Splits a parsed subscription into usable fronts and skipped nodes.
pub fn classify_fronts(parsed: &ParseResult) -> (Vec<ProxyNode>, Vec<SkippedNode>) {
    let mut usable = Vec::new();
    let mut skipped = parsed.skipped.clone();
    for node in &parsed.nodes {
        match front_skip_reason(&node.kind) {
            None => usable.push(node.clone()),
            Some(reason) => skipped.push(SkippedNode {
                name: Some(node.name.clone()),
                type_name: kind_type_name(&node.kind).into(),
                reason,
            }),
        }
    }
    (usable, skipped)
}

/// Why a node cannot be a front hop (`None`: usable).
pub fn front_skip_reason(kind: &ProxyKind) -> Option<String> {
    match kind {
        ProxyKind::Shadowsocks { method, .. } => {
            if is_allowed_front_ss_cipher(method) {
                None
            } else {
                Some("unsupported shadowsocks cipher as a front hop".into())
            }
        }
        other => other.front_protocol_or_skip().err(),
    }
}

/// Short protocol name.
pub fn kind_type_name(kind: &ProxyKind) -> &'static str {
    match kind {
        ProxyKind::Shadowsocks { .. } => "ss",
        ProxyKind::Vmess { .. } => "vmess",
        ProxyKind::Vless { .. } => "vless",
        ProxyKind::Trojan { .. } => "trojan",
        ProxyKind::Hysteria2 { .. } => "hysteria2",
        ProxyKind::Anytls { .. } => "anytls",
    }
}

/// Why no front was selected. `Display` is the CLI text (it echoes the
/// user's own selector); the service uses [`FrontError::redacted`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrontError {
    /// The subscription has no usable front.
    NoUsable,
    /// No selector given.
    NoSelector,
    /// No usable front with this id.
    NoSuchId(String),
    /// No usable front with this name.
    NoSuchName(String),
    /// The name matches several usable fronts.
    AmbiguousName {
        /// The name.
        name: String,
        /// Matching ids.
        ids: Vec<String>,
    },
    /// Id and name select different nodes.
    Conflict,
}

impl FrontError {
    /// Text without the selector, node names, or ids.
    pub fn redacted(&self) -> &'static str {
        match self {
            FrontError::NoUsable => "no usable front hop in the subscription",
            FrontError::NoSelector => "a front id or name is required with a subscription file",
            FrontError::NoSuchId(_) | FrontError::NoSuchName(_) => {
                "no usable front matches the requested id / name"
            }
            FrontError::AmbiguousName { .. } => "the front name is ambiguous; use the front id",
            FrontError::Conflict => "front id and front name refer to different nodes",
        }
    }
}

impl fmt::Display for FrontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrontError::NoUsable => f.write_str("no usable front hop in the subscription. 链式未测，等待协调方。"),
            FrontError::NoSelector => f.write_str("--front-id / --front-name is required with --sub-file."),
            FrontError::NoSuchId(id) => write!(
                f,
                "no usable front has id {id}. Use --list-fronts. Refusing to start without the requested front."
            ),
            FrontError::NoSuchName(name) => write!(
                f,
                "no usable front has name '{name}'. Use --list-fronts. Refusing to start without the requested front."
            ),
            FrontError::AmbiguousName { name, ids } => write!(
                f,
                "name '{name}' is ambiguous (ids: {}). Use --front-id.",
                ids.join(", ")
            ),
            FrontError::Conflict => f.write_str("--front-id and --front-name refer to different nodes."),
        }
    }
}

/// Picks the requested front among `usable` by id and / or name.
pub fn select_usable_front(
    usable: &[ProxyNode],
    front_id: Option<&str>,
    front_name: Option<&str>,
) -> Result<ProxyNode, FrontError> {
    let by_id = match front_id {
        Some(id) => {
            let want = id.trim().to_ascii_lowercase();
            match usable.iter().find(|n| n.id.as_str() == want) {
                Some(n) => Some(n.clone()),
                None => return Err(FrontError::NoSuchId(want)),
            }
        }
        None => None,
    };
    let by_name = match front_name {
        Some(name) => {
            let matches: Vec<&ProxyNode> = usable.iter().filter(|n| n.name == name).collect();
            match matches.len() {
                0 => return Err(FrontError::NoSuchName(name.to_string())),
                1 => Some(matches[0].clone()),
                _ => {
                    return Err(FrontError::AmbiguousName {
                        name: name.to_string(),
                        ids: matches.iter().map(|n| n.id.as_str().to_string()).collect(),
                    })
                }
            }
        }
        None => None,
    };
    match (by_id, by_name) {
        (Some(a), Some(b)) if a.id != b.id => Err(FrontError::Conflict),
        (Some(a), _) => Ok(a),
        (None, Some(b)) => Ok(b),
        (None, None) => Err(FrontError::NoSelector),
    }
}

/// Classify + select in one step (subscription text already parsed).
pub fn pick_front(
    parsed: &ParseResult,
    front_id: Option<&str>,
    front_name: Option<&str>,
) -> Result<ProxyNode, FrontError> {
    let (usable, _) = classify_fronts(parsed);
    if usable.is_empty() {
        return Err(FrontError::NoUsable);
    }
    select_usable_front(&usable, front_id, front_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUB: &str = r#"
proxies:
  - name: front-a
    type: ss
    server: 203.0.113.30
    port: 8388
    cipher: aes-256-gcm
    password: example-password-not-real
  - name: twin
    type: ss
    server: 203.0.113.31
    port: 8388
    cipher: aes-256-gcm
    password: example-password-not-real
  - name: twin
    type: ss
    server: 203.0.113.32
    port: 8388
    cipher: aes-256-gcm
    password: example-password-not-real
"#;

    fn parsed() -> ParseResult {
        nextfo_sub::parse_subscription(SUB).unwrap()
    }

    #[test]
    fn select_by_name_id_and_errors() {
        let p = parsed();
        let a = pick_front(&p, None, Some("front-a")).unwrap();
        assert_eq!(a.name, "front-a");
        let by_id = pick_front(&p, Some(a.id.as_str()), None).unwrap();
        assert_eq!(by_id.id, a.id);
        assert_eq!(
            pick_front(&p, Some(a.id.as_str()), Some("front-a"))
                .unwrap()
                .id,
            a.id
        );
        assert!(matches!(
            pick_front(&p, None, Some("twin")),
            Err(FrontError::AmbiguousName { .. })
        ));
        assert!(matches!(
            pick_front(&p, None, Some("missing")),
            Err(FrontError::NoSuchName(_))
        ));
        assert!(matches!(
            pick_front(&p, Some("0000000000000000"), None),
            Err(FrontError::NoSuchId(_))
        ));
        assert_eq!(pick_front(&p, None, None), Err(FrontError::NoSelector));
        let twin = classify_fronts(&p)
            .0
            .into_iter()
            .find(|n| n.name == "twin")
            .unwrap();
        assert_eq!(
            pick_front(&p, Some(twin.id.as_str()), Some("front-a")),
            Err(FrontError::Conflict)
        );
        let empty = nextfo_sub::parse_subscription("proxies: []\n").unwrap();
        assert_eq!(
            pick_front(&empty, None, Some("x")),
            Err(FrontError::NoUsable)
        );
    }

    #[test]
    fn redacted_texts_carry_no_selector_or_node() {
        for e in [
            FrontError::NoUsable,
            FrontError::NoSelector,
            FrontError::NoSuchId("abcdef".into()),
            FrontError::NoSuchName("front-a".into()),
            FrontError::AmbiguousName {
                name: "twin".into(),
                ids: vec!["abcdef".into()],
            },
            FrontError::Conflict,
        ] {
            let t = e.redacted();
            assert!(!t.contains("abcdef") && !t.contains("front-a") && !t.contains("twin"));
        }
    }
}
