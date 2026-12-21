//! Keep the subscription's untrusted label out of public responses when it
//! carries connection data. Selection always uses the original opaque ref.
use nextfo_core::ProxyNode;

fn control(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' |
        '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

fn host_or_endpoint(text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '-' | ':' | '_')))
        .any(|part| {
            let name = part.trim_matches('.');
            if let Some((host, port)) = name.rsplit_once(':') {
                if !host.is_empty() && port.parse::<u16>().is_ok() {
                    return true;
                }
            }
            name.rsplit_once('.').is_some_and(|(prefix, suffix)| {
                !prefix.is_empty()
                    && (suffix.starts_with("xn--")
                        || (suffix.chars().count() >= 2 && suffix.chars().all(char::is_alphabetic)))
            })
        })
}

fn opaque_id(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '/')))
        .any(|word| {
            let bytes = word.as_bytes();
            bytes.windows(36).any(|w| {
                w.iter().enumerate().all(|(i, b)| {
                    if matches!(i, 8 | 13 | 18 | 23) {
                        *b == b'-'
                    } else {
                        b.is_ascii_hexdigit()
                    }
                })
            }) || bytes
                .windows(32)
                .any(|w| w.iter().all(u8::is_ascii_hexdigit))
                || (bytes.len() >= 24
                    && bytes.iter().any(u8::is_ascii_digit)
                    && bytes.iter().any(u8::is_ascii_alphabetic))
        })
}

pub(super) fn needs_alias(node: &ProxyNode) -> bool {
    let name = &node.name;
    if name.trim().is_empty()
        || name.chars().any(control)
        || name.contains(['@', '?', '=', '\\', '＠', '＝'])
        || name.contains("//")
        || name.contains("：／／")
        || name
            .as_bytes()
            .windows(3)
            .any(|w| w[0] == b'%' && w[1..].iter().all(u8::is_ascii_hexdigit))
        || crate::audit::contains_ip_like(name)
        || opaque_id(name)
    {
        return true;
    }
    let value = name.to_ascii_lowercase().replace(['。', '．', '｡'], ".");
    host_or_endpoint(&value)
        || (!node.server.is_empty() && value.contains(&node.server.to_ascii_lowercase()))
        || value
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| {
                matches!(
                    word,
                    "password"
                        | "passwd"
                        | "pwd"
                        | "token"
                        | "key"
                        | "apikey"
                        | "uuid"
                        | "secret"
                        | "bearer"
                        | "sni"
                )
            })
        || name.contains("密码")
        || name.contains("密钥")
        || node.redaction_secrets().mentioned_in(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nextfo_core::{NodeId, ProxyKind, Secret};

    fn check(name: &str) -> bool {
        needs_alias(&ProxyNode {
            id: NodeId::from_hex("b".repeat(32)),
            name: name.into(),
            server: "privatehost".into(),
            port: 443,
            kind: ProxyKind::Trojan {
                password: Secret::new("sensitive-fixture"),
            },
        })
    }

    #[test]
    fn hide_addresses_identifiers_credentials_and_controls() {
        for name in [
            "https://example.invalid/mock",
            "edge.invalid:443",
            "abc.invalid",
            "edge。invalid",
            "PRIVATEHOST",
            "<EGRESS>@node",
            "host:8443",
            "节点 [2001:db8::1]",
            "192.0.2.10",
            "token=mock",
            "key: mock",
            "密码：mock",
            "Bearer mock",
            "SENSITIVE-fixture",
            "https%3A%2F%2Fmock",
            "a\nb",
            "x\u{202e}y",
            "",
        ] {
            assert!(check(name));
        }
        assert!(check(&"a".repeat(32)));
        let parts = [8, 4, 4, 4, 12].map(|len| "b".repeat(len));
        assert!(check(&parts.join("-")));
    }

    #[test]
    fn ordinary_display_names_are_retained() {
        for name in [
            "香港 01 | 1.5x",
            "ss-plain",
            "🇯🇵 东京 2 倍",
            "VLESS Reality",
            "trojan",
            "US-01",
            "Netflix · 0.5x",
            "AnyTLS",
            "新加坡 50%",
        ] {
            assert!(!check(name));
        }
    }
}
