//! Telling a phone that something is new, also with the app closed. What it says never leaves the server this way.

use serde::{Deserialize, Serialize};

/// The project of Firebase, as the phone needs it. None of it is secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushApp {
    pub project_id: String,
    pub app_id: String,
    pub api_key: String,
    pub sender_id: String,
}

/// Where Firebase finds this phone, once it knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushId {
    pub id: Option<String>,
}

impl PushId {
    pub const LONGEST: usize = 512;

    pub fn is_valid(&self) -> bool {
        self.id
            .as_ref()
            .is_none_or(|id| (1..=Self::LONGEST).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_graphic()))
    }
}

/// What the notice of the phone is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum News {
    Message,
    /// One that waits for a signature.
    Paper,
}

impl News {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Paper => "paper",
        }
    }
}
