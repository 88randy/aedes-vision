//! What the phone and the server tell each other.

use serde::{Deserialize, Serialize};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    incidents::{IncidentRecord, OwnIncident},
    inventory::Unit,
    messages::{FieldMessage, SeenRecord},
    motorcycles::{FieldMotorcycle, FuelRecord},
    region::Region,
    releases::ReleaseOutcome,
    signatures::{FieldPaper, SignatureRecord},
    text,
    traps::LabelKind,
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
    /// The version of the app, once the phone tells it.
    pub app_name: Option<String>,
    /// It could not install the next one.
    pub has_app_problem: bool,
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
    #[serde(default)]
    pub kind: LabelKind,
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
    /// The ones of the last days, newest first.
    #[serde(default)]
    pub messages: Vec<FieldMessage>,
    /// What this person carries to use in the visits.
    #[serde(default)]
    pub supplies: Vec<FieldSupply>,
    #[serde(default)]
    pub region: Region,
    /// Recent visits, releases and fuel of this person that no longer count.
    #[serde(default)]
    pub voided: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldSupply {
    pub lot_id: Uuid,
    pub name: String,
    pub lot_code: String,
    pub unit: Unit,
    pub left: i64,
}

/// The name of the point is its quadrant, in Spanish, for phones that do not know the field below.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedRelease {
    pub id: Uuid,
    pub point: FieldPoint,
    #[serde(default)]
    pub quadrant: Option<String>,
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
    /// The ovitrap that is there, when someone recorded it.
    #[serde(default)]
    pub trap: Option<String>,
    #[serde(default)]
    pub paddle: Option<FieldPaddle>,
}

/// The paddle that is waiting at a point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldPaddle {
    pub code: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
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
    Collected {
        has_eggs: bool,
        bag_code: String,
    },
    Closed,
    Damaged,
    Lost,
    /// The first ovitrap of the point, or one after it was without any.
    Installed,
    /// It was taken away on purpose.
    Removed,
}

impl Outcome {
    pub fn clean(self) -> Result<Self, &'static str> {
        Ok(match self {
            Self::Collected { has_eggs, bag_code } => {
                Self::Collected { has_eggs, bag_code: label(LabelKind::Bag, &bag_code)? }
            }
            other => other,
        })
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Collected { .. } => "collected",
            Self::Closed => "closed",
            Self::Damaged => "damaged",
            Self::Lost => "lost",
            Self::Installed => "installed",
            Self::Removed => "removed",
        }
    }

    /// As it was saved.
    pub fn read(result: &str, has_eggs: Option<bool>, bag_code: Option<String>) -> Self {
        match (has_eggs.zip(bag_code), result) {
            (Some((has_eggs, bag_code)), _) => Self::Collected { has_eggs, bag_code },
            (None, "closed") => Self::Closed,
            (None, "lost") => Self::Lost,
            (None, "installed") => Self::Installed,
            (None, "removed") => Self::Removed,
            _ => Self::Damaged,
        }
    }

    /// Whether something can stay at the point after this.
    pub fn can_leave(&self) -> bool {
        !matches!(self, Self::Closed | Self::Removed)
    }
}

fn label(kind: LabelKind, code: &str) -> Result<String, &'static str> {
    let code = text::code(code)?;
    if kind.accepts(&code) {
        return Ok(code);
    }
    Err(match kind {
        LabelKind::Bag => "not_a_bag",
        LabelKind::Trap => "not_a_trap",
        LabelKind::Paddle => "not_a_paddle",
    })
}

/// What a visit leaves at the point.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    /// Only when it was not already there, or nobody had recorded it.
    #[serde(default)]
    pub trap_code: Option<String>,
    /// Missing when the version of the phone did not ask.
    #[serde(default)]
    pub paddle: Option<LeftPaddle>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftPaddle {
    None,
    /// The label is optional, because its point already says which one it is.
    New(Option<String>),
}

impl Left {
    pub fn clean(self, outcome: &Outcome) -> Result<Self, &'static str> {
        if !outcome.can_leave() {
            return Ok(Self::default());
        }
        let written = |code: Option<String>| code.filter(|code| !code.trim().is_empty());
        let trap_code = written(self.trap_code).map(|code| label(LabelKind::Trap, &code)).transpose()?;
        if trap_code.is_none() && *outcome == Outcome::Installed {
            return Err("missing_trap");
        }
        let paddle = match self.paddle {
            // Without an ovitrap there is nowhere to leave a paddle.
            Some(_) if trap_code.is_none() && !matches!(outcome, Outcome::Collected { .. }) => None,
            Some(LeftPaddle::New(code)) => {
                let code = written(code).map(|code| label(LabelKind::Paddle, &code)).transpose()?;
                Some(LeftPaddle::New(code))
            }
            other => other,
        };
        let bag = match outcome {
            Outcome::Collected { bag_code, .. } => Some(bag_code),
            _ => None,
        };
        let paddle_code = match &paddle {
            Some(LeftPaddle::New(code)) => code.as_ref(),
            _ => None,
        };
        let same = |a: Option<&String>, b: Option<&String>| a.is_some() && a == b;
        if same(bag, paddle_code) || same(bag, trap_code.as_ref()) || same(paddle_code, trap_code.as_ref()) {
            return Err("same_label");
        }
        Ok(Self { trap_code, paddle })
    }

    /// Whether a new paddle stayed, and its label.
    pub fn new_paddle(&self) -> (Option<bool>, Option<&str>) {
        match &self.paddle {
            None => (None, None),
            Some(LeftPaddle::None) => (Some(false), None),
            Some(LeftPaddle::New(code)) => (Some(true), code.as_deref()),
        }
    }
}

/// Supplies used in one visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Used {
    pub lot_id: Uuid,
    pub quantity: i32,
}

/// Kinds of supplies in one visit.
pub const MAX_USED: usize = 20;

/// Without repeated lots or quantities that mean nothing.
pub fn clean_used(used: Vec<Used>) -> Result<Vec<Used>, &'static str> {
    let used: Vec<Used> = used.into_iter().filter(|u| u.quantity != 0).collect();
    let is_repeated = used.iter().enumerate().any(|(i, u)| used[..i].iter().any(|other| other.lot_id == u.lot_id));
    let is_valid = used.len() <= MAX_USED && used.iter().all(|u| (1..=100_000).contains(&u.quantity));
    if is_valid && !is_repeated { Ok(used) } else { Err("invalid_quantity") }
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
    /// Missing in what an older version saved.
    #[serde(default)]
    pub left: Left,
    #[serde(default)]
    pub supplies: Vec<Used>,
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
    #[serde(default)]
    pub seen: Vec<SeenRecord>,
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
            + self.seen.len()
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
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_code_survives_the_camera() {
        let pairing = Pairing { server: "https://aedes.example.test".into(), code: "ab".repeat(32) };
        assert_eq!(Pairing::parse(&pairing.to_text()), Some(pairing));
    }

    #[test]
    fn what_stays_depends_on_what_happened() {
        let new = |trap: Option<&str>, paddle: &str| Left {
            trap_code: trap.map(Into::into),
            paddle: Some(LeftPaddle::New(Some(paddle.into()))),
        };
        let collected = Outcome::Collected { has_eggs: true, bag_code: "B-1".into() };
        assert_eq!(new(None, " pa-9 ").clean(&collected), Ok(new(None, "PA-9")));
        assert_eq!(new(Some("T-1"), "").clean(&collected).unwrap().new_paddle(), (Some(true), None));
        // Without an ovitrap a paddle has no place, and in a closed house nothing changes.
        assert_eq!(new(None, "PA-9").clean(&Outcome::Lost), Ok(Left::default()));
        assert_eq!(new(Some("T-1"), "PA-9").clean(&Outcome::Closed), Ok(Left::default()));
        assert_eq!(new(None, "PA-9").clean(&Outcome::Installed), Err("missing_trap"));
        assert_eq!(new(Some("PA-000001"), "").clean(&Outcome::Installed), Err("not_a_trap"));
        assert_eq!(new(None, "B-000001").clean(&collected), Err("not_a_paddle"));
        assert_eq!(new(None, "B-1").clean(&collected), Err("same_label"));
    }

    #[test]
    fn a_visit_of_an_older_phone_is_still_read() {
        let id = Uuid::nil();
        let old = format!(
            r#"{{"id":"{id}","workday_id":"{id}","point_id":"{id}","assignment_id":null,"result":"damaged",
                "location":null,"device_time":"2027-01-05T15:00:00Z"}}"#
        );
        let visit: VisitRecord = serde_json::from_str(&old).unwrap();
        assert_eq!((visit.left, visit.supplies), (Left::default(), Vec::new()));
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
