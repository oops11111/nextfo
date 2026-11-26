//! Dataplane adapter trait and a synchronous mock.
//!
//! This crate does not start a real dataplane process or open any sockets
//! yet. [`clashrs_config`] renders a clash-rs profile from a [`ChainConfig`];
//! later milestones will provide a Rust implementation behind [`Dataplane`].
//!
//! Optional feature `clashrs` (off by default) links the pinned `clash-lib`
//! to validate generated profiles in library mode.

pub mod clashrs_config;
#[cfg(feature = "clashrs")]
pub mod clashrs_lib;

pub use clashrs_config::{render_clash_rs_config, ConfigGenError};

use nextfo_core::{LandingConfig, ProxyNode};
use thiserror::Error;

/// How traffic enters the dataplane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inbound {
    /// A local SOCKS inbound listening on `listen` (for example `127.0.0.1:1080`).
    Socks {
        /// Bind address.
        listen: String,
    },
    /// TUN inbound placeholder. Not implemented in M1.
    Tun,
}

/// Chain handed to [`Dataplane::start`]: optional front hop, then landing, plus inbound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainConfig {
    /// The single landing node.
    pub landing: LandingConfig,
    /// Optional accelerator / front node.
    pub front: Option<ProxyNode>,
    /// Inbound configuration.
    pub inbound: Inbound,
}

/// High-level dataplane status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataplaneStatus {
    /// The dataplane is not running.
    Stopped,
    /// The dataplane was started successfully (mock or later real implementation).
    Running,
}

/// Error returned by dataplane operations.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DataplaneError {
    /// `start` was configured or otherwise failed.
    #[error("dataplane start failed: {0}")]
    StartFailed(String),
    /// `stop` failed.
    #[error("dataplane stop failed: {0}")]
    StopFailed(String),
}

/// Dataplane adapter. M1 uses a synchronous mock; a later implementation may
/// be asynchronous but must preserve these operations.
pub trait Dataplane {
    /// Starts the dataplane with the given chain.
    fn start(&mut self, chain: &ChainConfig) -> Result<(), DataplaneError>;
    /// Stops the dataplane if it is running.
    fn stop(&mut self) -> Result<(), DataplaneError>;
    /// Returns the current status.
    fn status(&self) -> DataplaneStatus;
}

/// A configurable in-memory dataplane used by tests.
#[derive(Debug, Clone)]
pub struct MockDataplane {
    next_start_ok: bool,
    start_error: String,
    status: DataplaneStatus,
    last_chain: Option<ChainConfig>,
}

impl Default for MockDataplane {
    fn default() -> Self {
        Self::new()
    }
}

impl MockDataplane {
    /// Creates a mock that succeeds on the next `start`.
    pub fn new() -> Self {
        Self {
            next_start_ok: true,
            start_error: "mock start failed".to_string(),
            status: DataplaneStatus::Stopped,
            last_chain: None,
        }
    }

    /// Configures the next `start` to succeed.
    pub fn succeed_next_start(&mut self) {
        self.next_start_ok = true;
    }

    /// Configures the next `start` to fail with `message`.
    pub fn fail_next_start(&mut self, message: impl Into<String>) {
        self.next_start_ok = false;
        self.start_error = message.into();
    }

    /// Returns the last chain passed to `start`, if any.
    pub fn last_chain(&self) -> Option<&ChainConfig> {
        self.last_chain.as_ref()
    }
}

impl Dataplane for MockDataplane {
    fn start(&mut self, chain: &ChainConfig) -> Result<(), DataplaneError> {
        self.last_chain = Some(chain.clone());
        if self.next_start_ok {
            self.status = DataplaneStatus::Running;
            Ok(())
        } else {
            self.status = DataplaneStatus::Stopped;
            Err(DataplaneError::StartFailed(self.start_error.clone()))
        }
    }

    fn stop(&mut self) -> Result<(), DataplaneError> {
        self.status = DataplaneStatus::Stopped;
        Ok(())
    }

    fn status(&self) -> DataplaneStatus {
        self.status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nextfo_core::{LandingConfig, LandingParams, LandingSupport, Secret, SsMethod};

    fn sample_chain() -> ChainConfig {
        ChainConfig {
            landing: LandingConfig {
                name: "ss-vps".into(),
                server: "203.0.113.10".into(),
                port: 8388,
                params: LandingParams::SsAead {
                    method: SsMethod::Aes256Gcm,
                    password: Secret::new("example-password-not-real"),
                },
                support: LandingSupport::ConnectReady,
            },
            front: None,
            inbound: Inbound::Socks {
                listen: "127.0.0.1:1080".into(),
            },
        }
    }

    #[test]
    fn mock_start_can_succeed_or_fail() {
        let mut dp = MockDataplane::new();
        let chain = sample_chain();
        dp.start(&chain).unwrap();
        assert_eq!(dp.status(), DataplaneStatus::Running);
        assert_eq!(dp.last_chain().unwrap().landing.name, "ss-vps");
        dp.stop().unwrap();
        assert_eq!(dp.status(), DataplaneStatus::Stopped);

        dp.fail_next_start("configured failure");
        let err = dp.start(&chain).unwrap_err();
        assert_eq!(
            err,
            DataplaneError::StartFailed("configured failure".into())
        );
        assert_eq!(dp.status(), DataplaneStatus::Stopped);

        dp.succeed_next_start();
        dp.start(&chain).unwrap();
        assert_eq!(dp.status(), DataplaneStatus::Running);
    }

    #[test]
    fn inbound_tun_is_a_placeholder_variant() {
        let inbound = Inbound::Tun;
        assert!(matches!(inbound, Inbound::Tun));
    }
}
