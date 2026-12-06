//! Wire protocol between the window and the core.
//!
//! Newline-delimited JSON. A line with `ok` is a response. A line with `seq` and no
//! `ok` is an event. Versioned by `PROTOCOL` (FR-EVT-006).

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTOCOL: u32 = 1;
pub const EVENT_SCHEMA: u16 = 1;

#[derive(Debug, Deserialize)]
pub struct Request {
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

impl Response {
    pub fn ok(id: u64, result: Value) -> Self {
        Self {
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: u64, code: &str, message: impl Into<String>) -> Self {
        Self {
            id,
            ok: false,
            result: None,
            error: Some(ErrorBody {
                code: code.to_string(),
                message: message.into(),
            }),
        }
    }
}

/// §4.5 event envelope as written on the wire.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub schema: u16,
    pub id: String,
    pub seq: u64,
    pub ts: i64,
    pub session: String,
    pub project: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub causation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idem: Option<String>,
    #[serde(rename = "type")]
    pub event_type: String,
    pub payload: Value,
}

impl EventEnvelope {
    pub fn from_value(v: Value) -> Option<Self> {
        serde_json::from_value(v).ok()
    }
}
