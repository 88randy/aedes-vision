//! The development team: it creates organizations and helps their admins, without seeing the work inside.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    people::{Invitation, NewLink, Person},
    region::OrganizationChange,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Client {
    pub id: Uuid,
    pub name: String,
    pub created_at: OffsetDateTime,
    /// Nobody enters while it is suspended, and nothing is lost.
    pub suspended_at: Option<OffsetDateTime>,
    pub admins: i64,
    pub people: i64,
    pub phones: i64,
    /// The last time any of its phones was heard.
    pub last_seen_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientDetail {
    #[serde(flatten)]
    pub client: Client,
    /// Also the ones without access now.
    pub admin_list: Vec<Person>,
    pub invitations: Vec<Invitation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Contact {
    pub email: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewClient {
    pub organization: OrganizationChange,
    pub admin: Contact,
}

/// The link is shown once, to send it to the admin.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatedClient {
    pub id: Uuid,
    pub link: NewLink,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Developer {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    pub people: Vec<Developer>,
    pub invitations: Vec<Developer>,
}

/// Without a link when the account already existed, because it joined at once.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Joining {
    pub link: Option<NewLink>,
}
