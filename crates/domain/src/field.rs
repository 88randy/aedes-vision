//! What the phone and the server tell each other.

use serde::{Deserialize, Serialize};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    incidents::{IncidentRecord, OwnIncident},
    motorcycles::{FieldMotorcycle, FuelRecord},
    releases::ReleaseOutcome,
    signatures::{FieldPaper, SignatureRecord},
    text,
};

/// Records in one batch. The phone sends the rest in the next one.
pub const MAX_BATCH: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocationMode {
    /// Location only when saving a visit.
    Visits,
    /// Also the route, while the workday is open.
    Full,
}

impl LocationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Visits => "visits",
            Self::Full => "full",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Visits, Self::Full].into_iter().find(|mode| mode.as_str() == value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: Uuid,
    pub name: String,
    pub person_name: String,
    pub location_mode: LocationMode,
    pub is_connected: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_seen_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewDevice {
    pub person_id: Uuid,
    pub name: String,
    pub location_mode: LocationMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceChange {
    pub location_mode: LocationMode,
}

/// The text inside the QR code that connects a phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pairing {
    pub server: String,
    pub code: String,
}

impl Pairing {
    const PREFIX: &str = "aedes:1:";

    pub fn to_text(&self) -> String {
        format!("{}{}#{}", Self::PREFIX, self.server, self.code)
    }

    /// Only HTTPS, except on the same machine, where development happens.
    pub fn parse(text: &str) -> Option<Self> {
        let (server, code) = text.trim().strip_prefix(Self::PREFIX)?.split_once('#')?;
        let local = |rest: &&str| matches!(rest.split(':').next(), Some("127.0.0.1" | "localhost"));
        let rest = server.strip_prefix("https://").or_else(|| server.strip_prefix("http://").filter(local))?;
        let host_only = !rest.is_empty() && !rest.contains(['/', '@', '?', ' ']);
        let valid = host_only && code.len() == 64 && code.bytes().all(|b| b.is_ascii_hexdigit());
        valid.then(|| Self { server: server.to_owned(), code: code.to_owned() })
    }
}

/// Nobody works longer. Past this, the person forgot to end the workday.
pub const LONGEST_WORKDAY: Duration = Duration::hours(16);

/// Labels created at once.
pub const MAX_LABELS: u16 = 500;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewLabels {
    pub count: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewDeviceCode {
    pub id: Uuid,
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Connect {
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Connected {
    pub token: String,
    /// Whose records this phone keeps from now on.
    pub person_id: Uuid,
}

/// Everything needed to work without signal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub organization: String,
    pub person_name: String,
    pub location_mode: LocationMode,
    pub points: Vec<FieldPoint>,
    pub visits: Vec<PlannedVisit>,
    /// Started with another phone, so this one can end it.
    pub open_workday: Option<WorkdayRecord>,
    /// Missing in what an older version saved.
    #[serde(default)]
    pub releases: Vec<PlannedRelease>,
    #[serde(default)]
    pub lots: Vec<FieldLot>,
    /// Reported by this person, newest first.
    #[serde(default)]
    pub incidents: Vec<OwnIncident>,
    #[serde(default)]
    pub motorcycles: Vec<FieldMotorcycle>,
    /// What this person has to sign, newest first.
    #[serde(default)]
    pub papers: Vec<FieldPaper>,
}

/// The name of the point is its quadrant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedRelease {
    pub id: Uuid,
    pub point: FieldPoint,
    pub due_on: Date,
    pub quantity: i32,
    /// Already made, for a phone that was connected again.
    pub is_done: bool,
}

/// Capsules that can be released.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldLot {
    pub id: Uuid,
    pub code: String,
    pub left: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldPoint {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedVisit {
    pub id: Uuid,
    pub point_id: Uuid,
    pub due_on: Date,
    /// Already visited, for a phone that was connected again.
    pub is_done: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy_m: Option<f32>,
}

impl Location {
    pub fn is_valid(&self) -> bool {
        self.latitude.abs() <= 90.0 && self.longitude.abs() <= 180.0 && self.accuracy_m.is_none_or(|m| m >= 0.0)
    }
}

/// A house can be closed and a trap can be gone. Eggs and bag only exist when the paddle was collected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Outcome {
    Collected { has_eggs: bool, bag_code: String },
    Closed,
    Damaged,
}

impl Outcome {
    pub fn clean(self) -> Result<Self, &'static str> {
        Ok(match self {
            Self::Collected { has_eggs, bag_code } => Self::Collected { has_eggs, bag_code: text::code(&bag_code)? },
            other => other,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkdayRecord {
    pub id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub ended_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisitRecord {
    pub id: Uuid,
    pub workday_id: Uuid,
    pub point_id: Uuid,
    pub assignment_id: Option<Uuid>,
    #[serde(flatten)]
    pub outcome: Outcome,
    pub location: Option<Location>,
    #[serde(with = "time::serde::rfc3339")]
    pub device_time: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseRecord {
    pub id: Uuid,
    pub workday_id: Uuid,
    pub point_id: Uuid,
    pub plan_id: Option<Uuid>,
    #[serde(flatten)]
    pub outcome: ReleaseOutcome,
    pub location: Option<Location>,
    #[serde(with = "time::serde::rfc3339")]
    pub device_time: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackRecord {
    pub workday_id: Uuid,
    pub location: Location,
    #[serde(with = "time::serde::rfc3339")]
    pub recorded_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Batch {
    /// The phone clock when sending.
    #[serde(with = "time::serde::rfc3339")]
    pub sent_at: OffsetDateTime,
    pub workdays: Vec<WorkdayRecord>,
    pub visits: Vec<VisitRecord>,
    pub track: Vec<TrackRecord>,
    #[serde(default)]
    pub releases: Vec<ReleaseRecord>,
    #[serde(default)]
    pub incidents: Vec<IncidentRecord>,
    #[serde(default)]
    pub fuel: Vec<FuelRecord>,
    #[serde(default)]
    pub signatures: Vec<SignatureRecord>,
}

impl Batch {
    pub fn len(&self) -> usize {
        self.workdays.len()
            + self.visits.len()
            + self.track.len()
            + self.releases.len()
            + self.incidents.len()
            + self.fuel.len()
            + self.signatures.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Records not listed were saved. Route positions are saved or ignored as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchReport {
    pub rejected: Vec<Rejected>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rejected {
    pub id: Uuid,
    pub code: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_code_survives_the_camera() {
        let pairing = Pairing { server: "https://aedes.example.test".into(), code: "ab".repeat(32) };
        assert_eq!(Pairing::parse(&pairing.to_text()), Some(pairing));
    }

    #[test]
    fn other_codes_do_not_connect_the_phone() {
        let code = "ab".repeat(32);
        for text in [
            String::new(),
            "P-001".into(),
            "https://example.test".into(),
            format!("aedes:1:http://example.test#{code}"),
            format!("aedes:1:http://127.0.0.1.example.test#{code}"),
            format!("aedes:1:http://127.0.0.1@example.test#{code}"),
            format!("aedes:1:https://example.test/path#{code}"),
            "aedes:1:https://example.test#short".into(),
        ] {
            assert_eq!(Pairing::parse(&text), None, "{text}");
        }
        assert!(Pairing::parse(&format!("aedes:1:http://127.0.0.1:8080#{code}")).is_some());
    }
}
