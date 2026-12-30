//! Messages from who plans to the phones of the field staff.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::incidents::note;

/// A phone shows the messages of this many days, so what was said can be read again.
pub const MESSAGE_DAYS: i32 = 30;

pub fn body(value: &str) -> Result<String, &'static str> {
    note(value).map_err(|_| "invalid_message")
}

/// Who a message is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "to", rename_all = "snake_case")]
pub enum Audience<T> {
    Person {
        who: T,
    },
    Center {
        which: T,
    },
    /// Everyone the author is in charge of.
    Everyone,
}

/// Its id comes from who sends it, so trying again after losing the connection does not send it twice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewMessage {
    pub id: Uuid,
    pub audience: Audience<Uuid>,
    pub body: String,
}

/// Someone who can receive messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reachable {
    pub id: Uuid,
    pub name: String,
    pub center_ids: Vec<Uuid>,
    /// Without one, the message waits until a phone is connected.
    pub has_phone: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: Uuid,
    pub audience: Audience<String>,
    pub body: String,
    pub sent_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub recipients: i64,
    pub seen: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub voided_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipient {
    pub person_id: Uuid,
    pub name: String,
    /// When a phone downloaded it.
    #[serde(with = "time::serde::rfc3339::option")]
    pub received_at: Option<OffsetDateTime>,
    /// When the person said that they read it.
    #[serde(with = "time::serde::rfc3339::option")]
    pub seen_at: Option<OffsetDateTime>,
    pub has_phone: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagePage {
    pub message: Message,
    /// The ones who have not read it come first.
    pub people: Vec<Recipient>,
}

/// A message as the phone shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldMessage {
    pub id: Uuid,
    pub body: String,
    /// Nobody when it comes from the development team.
    pub sent_by: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub is_seen: bool,
}

/// The person read a message, maybe without signal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenRecord {
    pub id: Uuid,
    pub message_id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub device_time: OffsetDateTime,
}
