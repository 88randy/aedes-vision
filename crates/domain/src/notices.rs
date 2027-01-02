//! What the web tells each person, and what the development team writes to everyone.

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

/// Something that happened and that this person should know.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// It arrived after the last time the person looked.
    pub is_new: bool,
    pub what: News,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum News {
    /// From the development team.
    Announced {
        body: String,
    },
    Incident {
        code: String,
        person: String,
        text: String,
        step: IncidentNews,
    },
    /// A heat spell was seen in the weather of a center. It says what happened, never what it caused.
    Heat {
        center: String,
        /// The hottest reading of the spell, in degrees Celsius.
        highest: f64,
        started_on: Date,
        ended_on: Date,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncidentNews {
    Reported,
    /// To this person.
    Assigned,
    Commented,
    Closed,
    Reopened,
}

/// Until when the person looked. The time of the newest notice on screen, so one that arrives meanwhile stays new.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Looked {
    #[serde(with = "time::serde::rfc3339")]
    pub until: OffsetDateTime,
}

/// Its id comes from who sends it, so trying again after losing the connection does not send it twice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewAnnouncement {
    pub id: Uuid,
    /// Everyone when it is missing.
    pub client_id: Option<Uuid>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Announcement {
    pub id: Uuid,
    pub client_name: Option<String>,
    pub body: String,
    pub sent_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub voided_at: Option<OffsetDateTime>,
    pub people: i64,
    pub seen: i64,
}
