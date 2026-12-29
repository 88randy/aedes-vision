//! Versions of the phone app: the development team sends them, and each phone installs its own.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

pub const MAX_APP_BYTES: usize = 150 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppVersion {
    pub id: Uuid,
    /// `1.2.0`
    pub name: String,
    /// What changed, for the people who use it.
    pub notes: String,
    pub size: i64,
    pub created_at: OffsetDateTime,
    pub is_for_everyone: bool,
    pub is_required: bool,
    pub stopped_at: Option<OffsetDateTime>,
    /// Phones it was sent to, and how many of them have it or a later one.
    pub sent: usize,
    pub updated: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppPhone {
    pub id: Uuid,
    pub client_id: Uuid,
    pub client_name: String,
    pub name: String,
    /// Unknown until the phone tells it.
    pub app_name: Option<String>,
    pub last_seen_at: Option<OffsetDateTime>,
    pub is_sent: bool,
    pub is_updated: bool,
    /// Why it could not install it.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppVersionDetail {
    pub version: AppVersion,
    /// Every connected phone, to choose one.
    pub phones: Vec<AppPhone>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppVersionChange {
    pub notes: String,
    pub is_required: bool,
    pub is_stopped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "to", content = "id", rename_all = "snake_case")]
pub enum Audience {
    Phone(Uuid),
    Client(Uuid),
    Everyone,
}

/// The one a phone has, and why it could not install the next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppReport {
    pub name: String,
    pub code: i64,
    pub problem: Option<String>,
}

/// The next one for a phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppUpdate {
    pub id: Uuid,
    pub name: String,
    pub code: i64,
    pub notes: String,
    pub size: i64,
    /// Of the file, in hexadecimal.
    pub sha256: String,
    pub is_required: bool,
}

/// The one that a new phone installs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstApp {
    pub name: String,
}
