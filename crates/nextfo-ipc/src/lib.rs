//! Versioned IPC message types and a length-prefixed JSON codec.
//!
//! Framing is a 4-byte little-endian length followed by a UTF-8 JSON body.
//! This crate does not create a named pipe; that belongs to a later milestone.
//! The suggested pipe name is [`nextfo_core::SUGGESTED_PIPE_NAME`].

use nextfo_core::AppState;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Current IPC protocol version.
pub const PROTOCOL_VERSION: u16 = 1;

/// Client requests sent to the service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data")]
pub enum ClientRequest {
    /// Enable protection and then connect.
    EnableProtectAndConnect,
    /// Disconnect; remain blocked.
    Disconnect,
    /// Retry after a link failure.
    RetryConnect,
    /// Reconnect after a user disconnect.
    Reconnect,
    /// Emergency unlock. Requires `acknowledged` to be true to take effect.
    EmergencyUnlock {
        /// Whether the user confirmed the unlock.
        acknowledged: bool,
    },
    /// Query the current state.
    Status,
    /// Import a landing file (type only in M1; the service does not read files here).
    ImportExit,
    /// Refresh the accelerator subscription (type only in M1).
    UpdateSubscription,
    /// Request an egress check (type only in M1).
    CheckEgress,
    /// Open the log folder (type only in M1).
    OpenLogFolder,
}

/// Placeholder payload for an egress check event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressCheck {
    /// Whether the check was considered successful, if known.
    pub ok: Option<bool>,
    /// Optional detail. Must not include secrets.
    pub detail: Option<String>,
}

/// Server events and replies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data")]
pub enum ServerEvent {
    /// The protection state changed (or is being reported).
    StateChanged {
        /// Current application state.
        state: AppState,
    },
    /// A command was rejected.
    Rejected {
        /// Reason identifier or message. Must not include secrets.
        reason: String,
    },
    /// Egress check placeholder.
    EgressCheck(EgressCheck),
}

/// A versioned envelope on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload")]
pub enum IpcMessage {
    /// A client request.
    Request(ClientRequest),
    /// A server event or reply.
    Event(ServerEvent),
}

impl IpcMessage {
    /// Wraps a request and tags it with the current protocol version via [`Envelope`].
    pub fn request(request: ClientRequest) -> Envelope {
        Envelope {
            protocol_version: PROTOCOL_VERSION,
            message: Self::Request(request),
        }
    }

    /// Wraps an event and tags it with the current protocol version via [`Envelope`].
    pub fn event(event: ServerEvent) -> Envelope {
        Envelope {
            protocol_version: PROTOCOL_VERSION,
            message: Self::Event(event),
        }
    }
}

/// Versioned wire envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    /// Protocol version. Currently [`PROTOCOL_VERSION`].
    pub protocol_version: u16,
    /// The message body.
    pub message: IpcMessage,
}

/// Codec errors.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum IpcError {
    /// The frame was shorter than 4 bytes, or shorter than the declared length.
    #[error("truncated ipc frame")]
    Truncated,
    /// The declared length exceeded what this codec will accept.
    #[error("ipc frame too large")]
    TooLarge,
    /// The JSON body was not valid UTF-8.
    #[error("ipc body is not valid utf-8")]
    InvalidUtf8,
    /// The JSON body could not be decoded.
    #[error("invalid ipc json: {0}")]
    InvalidJson(String),
    /// The JSON body could not be encoded.
    #[error("ipc encode failed: {0}")]
    Encode(String),
}

const MAX_FRAME: u32 = 16 * 1024 * 1024;

/// Encodes an envelope as `u32` LE length + UTF-8 JSON.
pub fn encode(envelope: &Envelope) -> Result<Vec<u8>, IpcError> {
    let json = serde_json::to_vec(envelope).map_err(|e| IpcError::Encode(e.to_string()))?;
    let len = u32::try_from(json.len()).map_err(|_| IpcError::TooLarge)?;
    if len > MAX_FRAME {
        return Err(IpcError::TooLarge);
    }
    let mut out = Vec::with_capacity(4 + json.len());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&json);
    Ok(out)
}

/// Decodes a single complete frame (`u32` LE length + UTF-8 JSON).
///
/// Extra trailing bytes after the frame are ignored; the declared length
/// must not exceed the remaining input.
pub fn decode(bytes: &[u8]) -> Result<Envelope, IpcError> {
    if bytes.len() < 4 {
        return Err(IpcError::Truncated);
    }
    let len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if len > MAX_FRAME {
        return Err(IpcError::TooLarge);
    }
    let len = len as usize;
    let end = 4usize.checked_add(len).ok_or(IpcError::TooLarge)?;
    if bytes.len() < end {
        return Err(IpcError::Truncated);
    }
    let body = std::str::from_utf8(&bytes[4..end]).map_err(|_| IpcError::InvalidUtf8)?;
    serde_json::from_str(body).map_err(|e| IpcError::InvalidJson(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nextfo_core::{AppState, BlockReason};

    #[test]
    fn roundtrip_enable_protect_and_connect() {
        let envelope = IpcMessage::request(ClientRequest::EnableProtectAndConnect);
        let encoded = encode(&envelope).unwrap();
        assert_eq!(
            u32::from_le_bytes([encoded[0], encoded[1], encoded[2], encoded[3]]) as usize,
            encoded.len() - 4
        );
        let decoded = decode(&encoded).unwrap();
        assert_eq!(decoded, envelope);
        assert_eq!(decoded.protocol_version, PROTOCOL_VERSION);
    }

    #[test]
    fn roundtrip_state_changed_blocked() {
        let envelope = IpcMessage::event(ServerEvent::StateChanged {
            state: AppState::Blocked {
                reason: BlockReason::LinkFailed,
            },
        });
        let encoded = encode(&envelope).unwrap();
        let decoded = decode(&encoded).unwrap();
        assert_eq!(decoded, envelope);
        match decoded.message {
            IpcMessage::Event(ServerEvent::StateChanged { state }) => {
                assert_eq!(
                    state,
                    AppState::Blocked {
                        reason: BlockReason::LinkFailed
                    }
                );
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn emergency_unlock_and_egress_placeholder_roundtrip() {
        let unlock = IpcMessage::request(ClientRequest::EmergencyUnlock { acknowledged: true });
        assert_eq!(decode(&encode(&unlock).unwrap()).unwrap(), unlock);

        let check = IpcMessage::event(ServerEvent::EgressCheck(EgressCheck {
            ok: None,
            detail: None,
        }));
        assert_eq!(decode(&encode(&check).unwrap()).unwrap(), check);
    }

    #[test]
    fn decode_rejects_truncated_frame() {
        assert_eq!(decode(&[]).unwrap_err(), IpcError::Truncated);
        let mut frame = encode(&IpcMessage::request(ClientRequest::Status)).unwrap();
        frame.pop();
        assert_eq!(decode(&frame).unwrap_err(), IpcError::Truncated);
    }
}
