//! Centers and the people who work in them.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    access::{CenterPlace, Role},
    inventory::CarriedLot,
    region::Language,
    signatures::{Paper, Side},
};

/// The work of a person is counted over this many days.
pub const RECORD_DAYS: i32 = 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewCenter {
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub place: CenterPlace,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CenterChange {
    pub name: String,
    pub is_active: bool,
    pub place: CenterPlace,
}

/// A member of the organization. The id is the membership, not the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub role: Role,
    pub is_active: bool,
    pub center_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub role: Role,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct People {
    pub members: Vec<Person>,
    pub invitations: Vec<Invitation>,
}

/// What someone did lately, what they answer for and what they signed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonRecord {
    pub person: Person,
    pub centers: Vec<String>,
    pub joined_at: OffsetDateTime,
    /// These four, in the last `RECORD_DAYS`.
    pub days_worked: i64,
    pub visits: i64,
    pub releases: i64,
    pub counts: i64,
    /// Visits planned from today on.
    pub planned: i64,
    pub last_visits: Vec<PersonVisit>,
    pub goods: Vec<CarriedLot>,
    pub motorcycles: Vec<HeldMotorcycle>,
    pub phones: Vec<PersonPhone>,
    /// Newest first.
    pub papers: Vec<PersonPaper>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonVisit {
    pub point_code: String,
    pub point_name: String,
    pub at: OffsetDateTime,
    /// Missing when the paddle could not be collected.
    pub bag_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldMotorcycle {
    pub id: Uuid,
    pub plate: String,
    pub name: String,
    pub since: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonPhone {
    pub name: String,
    pub last_seen_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonPaper {
    pub paper: Paper,
    pub folio: i32,
    pub side: Side,
    pub at: OffsetDateTime,
    pub signed_at: Option<OffsetDateTime>,
    /// It still has to be signed.
    pub is_awaited: bool,
}

/// How the account of who asks is protected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub has_second_factor: bool,
    /// Where it is open, apart from here.
    pub other_sessions: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasswordChange {
    pub current: String,
    pub new: String,
    /// To write that it changed.
    #[serde(default)]
    pub language: Language,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewInvitation {
    pub email: String,
    pub display_name: String,
    pub role: Role,
    pub center_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersonChange {
    pub role: Role,
    pub center_ids: Vec<Uuid>,
    pub is_active: bool,
}

/// Shown once to the admin, who sends it to the person.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewLink {
    pub token: String,
    /// It already left for the email of the person.
    #[serde(default)]
    pub is_emailed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Invitation,
    Recovery,
    /// The person asked for it, and it changes only the password.
    Password,
    /// Joining the development team, which is no organization.
    Developer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkDetails {
    pub kind: LinkKind,
    /// Empty when it is of no organization.
    pub organization: String,
    pub email: String,
    pub display_name: String,
    /// The person has to sign in instead of choosing a password.
    pub has_account: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkRequest {
    pub token: String,
    #[serde(default)]
    pub password: Option<String>,
    /// To write that the password changed.
    #[serde(default)]
    pub language: Language,
}
