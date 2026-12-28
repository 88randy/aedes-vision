//! Problems of the field: what happened, who solves it, and what was done.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::field::Location;

const LONGEST_TEXT: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncidentKind {
    Ovitrap,
    /// The people of a house or of the neighborhood.
    Community,
    Safety,
    Accident,
    Motorcycle,
    Phone,
    Supplies,
    Other,
}

impl IncidentKind {
    pub const ALL: [Self; 8] = [
        Self::Ovitrap,
        Self::Community,
        Self::Safety,
        Self::Accident,
        Self::Motorcycle,
        Self::Phone,
        Self::Supplies,
        Self::Other,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ovitrap => "ovitrap",
            Self::Community => "community",
            Self::Safety => "safety",
            Self::Accident => "accident",
            Self::Motorcycle => "motorcycle",
            Self::Phone => "phone",
            Self::Supplies => "supplies",
            Self::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

/// A description, a comment or a reason.
pub fn note(value: &str) -> Result<String, &'static str> {
    let value = value.trim();
    let is_text = value.chars().all(|c| c == '\n' || !c.is_control());
    if is_text && (3..=LONGEST_TEXT).contains(&value.chars().count()) {
        Ok(value.to_owned())
    } else {
        Err("invalid_note")
    }
}

/// Made without signal and sent later.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IncidentRecord {
    pub id: Uuid,
    pub kind: IncidentKind,
    pub description: String,
    pub is_urgent: bool,
    pub location: Option<Location>,
    #[serde(with = "time::serde::rfc3339")]
    pub device_time: OffsetDateTime,
}

/// What the person who reported it sees on the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnIncident {
    pub id: Uuid,
    pub kind: IncidentKind,
    pub description: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub state: OwnState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnState {
    /// Still on the phone.
    Waiting,
    /// The server did not accept it, for this reason.
    Rejected(String),
    Open {
        assignee: Option<String>,
    },
    /// What was done.
    Closed {
        reason: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewIncident {
    pub center_id: Uuid,
    pub kind: IncidentKind,
    pub description: String,
    pub is_urgent: bool,
    pub assignee_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Incident {
    pub id: Uuid,
    pub code: String,
    pub kind: IncidentKind,
    pub description: String,
    pub is_urgent: bool,
    pub location: Option<Location>,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub reported_by: String,
    pub assignee: Option<(Uuid, String)>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub closed_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Incidents {
    /// Urgent ones first, then the newest.
    pub incidents: Vec<Incident>,
    /// Who can solve them.
    pub people: Vec<(Uuid, String)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IncidentPage {
    pub incident: Incident,
    /// Oldest first.
    pub events: Vec<IncidentEvent>,
    pub people: Vec<(Uuid, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncidentEvent {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub person_name: String,
    pub what: Happened,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Happened {
    Assigned { to: String },
    Commented { note: String },
    Raised,
    Lowered,
    Closed { note: String },
    Reopened { note: String },
}

/// What someone does with an incident.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncidentStep {
    Assign(Uuid),
    Comment(String),
    /// Whether it cannot wait.
    Urgent(bool),
    Close(String),
    Reopen(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_says_something() {
        assert_eq!(note("  Se cayó\nla barda "), Ok("Se cayó\nla barda".to_owned()));
        assert!(note(" no ").is_err() && note(&"a".repeat(1001)).is_err() && note("mal\0o").is_err());
    }
}
