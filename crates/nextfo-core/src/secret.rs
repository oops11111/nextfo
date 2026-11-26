//! Redacted secret wrapper for passwords, UUIDs, and keys.

use std::fmt;

/// A sensitive string that redacts its value in [`Debug`] output.
///
/// Library code must not write the inner value to ordinary log formats.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps an owned secret value.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the inner value. Callers must not log this.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

#[cfg(test)]
mod tests {
    use super::Secret;

    #[test]
    fn debug_does_not_reveal_value() {
        let secret = Secret::new("example-password-not-real");
        let rendered = format!("{secret:?}");
        assert_eq!(rendered, "***");
        assert!(!rendered.contains("example-password-not-real"));
        assert_eq!(secret.expose(), "example-password-not-real");
    }

    #[test]
    fn debug_does_not_reveal_uuid() {
        let secret = Secret::new("00000000-0000-4000-8000-000000000001");
        let rendered = format!("{secret:?}");
        assert_eq!(rendered, "***");
        assert!(!rendered.contains("00000000"));
    }
}
