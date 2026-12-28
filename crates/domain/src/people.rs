//! Centers and the people who work in them.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::access::Role;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewCenter {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CenterChange {
    pub name: String,
    pub is_active: bool,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Invitation,
    Recovery,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkDetails {
    pub kind: LinkKind,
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
}
