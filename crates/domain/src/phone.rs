//! What the phone keeps for its own screens. None of this travels to the server.

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{
    field::{FieldLot, FieldPoint, FieldSupply, Left, Location, LocationMode, Outcome, Used},
    incidents::{IncidentKind, OwnIncident},
    messages::FieldMessage,
    motorcycles::{FieldMotorcycle, Fuel},
    region::Region,
    releases::ReleaseOutcome,
    signatures::{Drawing, FieldPaper, Paper},
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Phone {
    /// Never connected, or disconnected by an admin. Unsent records stay on the phone.
    Disconnected {
        waiting: u32,
    },
    /// Connected, and still without its first download.
    Empty,
    /// Its first download was written for a newer version of the app.
    Outdated,
    Ready(Box<Today>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Today {
    pub organization: String,
    pub region: Region,
    pub person_name: String,
    pub location_mode: LocationMode,
    #[serde(with = "time::serde::rfc3339::option")]
    pub workday_started_at: Option<OffsetDateTime>,
    pub stops: Vec<Stop>,
    pub releases: Vec<ReleaseStop>,
    /// The one used last comes first.
    pub lots: Vec<FieldLot>,
    pub supplies: Vec<FieldSupply>,
    pub usual: Usual,
    /// Reported by this person, newest first.
    pub incidents: Vec<OwnIncident>,
    /// The ones this person signed for.
    pub motorcycles: Vec<FieldMotorcycle>,
    pub fuel: Vec<OwnFuel>,
    /// What this person still has to sign, newest first.
    pub papers: Vec<FieldPaper>,
    /// Newest first, with the ones that were already read.
    pub messages: Vec<FieldMessage>,
    /// Records that have not reached the server.
    pub waiting: u32,
    /// Records the server did not accept.
    pub rejected: u32,
    /// Only while the route has to be recorded.
    pub route: Option<Route>,
    pub update: Option<NextApp>,
    /// The server sends a plan that this version does not understand, so the one on screen is old.
    #[serde(default)]
    pub is_outdated: bool,
}

/// A newer version of the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextApp {
    pub name: String,
    pub notes: String,
    pub size: i64,
    /// Before the next workday, once it is downloaded.
    pub is_required: bool,
    /// Downloaded, so only installing it is left.
    pub is_ready: bool,
    pub has_problem: bool,
}

/// What the last visit of each kind used, because the next one almost always uses the same.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usual {
    pub collecting: Vec<Used>,
    pub installing: Vec<Used>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    Recording,
    /// The phone does not allow it, or its location is off.
    Blocked,
}

/// A point to visit today, or visited today without a plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    pub point: FieldPoint,
    /// Only when it should have been visited on an earlier day.
    pub late_since: Option<Date>,
    pub done: Option<Done>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    /// Missing when the visit was made with another phone.
    pub visit: Option<Uuid>,
    pub outcome: Option<Outcome>,
    pub left: Left,
    pub supplies: Vec<Used>,
    /// Why the server did not accept it.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveVisit {
    pub point_id: Uuid,
    /// The visit being corrected, after the server did not accept it.
    pub corrects: Option<Uuid>,
    pub outcome: Outcome,
    #[serde(default)]
    pub left: Left,
    #[serde(default)]
    pub supplies: Vec<Used>,
    pub location: Option<Location>,
}

/// A point where mosquitoes have to be released today, or already were.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseStop {
    pub plan_id: Uuid,
    pub point: FieldPoint,
    /// Missing when the server is older, or the plan is gone.
    pub quadrant: Option<String>,
    pub late_since: Option<Date>,
    pub quantity: i32,
    pub done: Option<ReleaseDone>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseDone {
    /// Missing when it was made with another phone.
    pub release: Option<Uuid>,
    pub outcome: Option<ReleaseOutcome>,
    /// Why the server did not accept it.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveRelease {
    pub plan_id: Uuid,
    /// The release being corrected, after the server did not accept it.
    pub corrects: Option<Uuid>,
    pub outcome: ReleaseOutcome,
    pub location: Option<Location>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveIncident {
    pub kind: IncidentKind,
    pub description: String,
    pub is_urgent: bool,
    pub location: Option<Location>,
}

/// What was loaded lately with this phone, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnFuel {
    pub id: Uuid,
    pub fuel: Fuel,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// Why the server did not accept it.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveFuel {
    pub motorcycle_id: Uuid,
    pub fuel: Fuel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignPaper {
    pub paper: Paper,
    pub folio: i32,
    pub drawing: Drawing,
}
