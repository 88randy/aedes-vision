//! Types shared by the server and the interface for signing in.

use serde::{Deserialize, Serialize};

use crate::suppression::Strategy;
use uuid::Uuid;

use crate::region::{Language, Region};

/// Shortest password accepted, in characters.
pub const MIN_PASSWORD: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Field,
    Lab,
    Supervisor,
    Admin,
}

impl Role {
    /// Admins work with every center; everyone else only with the assigned ones.
    pub fn covers_every_center(self) -> bool {
        self == Role::Admin
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Field => "field",
            Role::Lab => "lab",
            Role::Supervisor => "supervisor",
            Role::Admin => "admin",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "field" => Some(Role::Field),
            "lab" => Some(Role::Lab),
            "supervisor" => Some(Role::Supervisor),
            "admin" => Some(Role::Admin),
            _ => None,
        }
    }
}

/// What is left to do for the second factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondFactor {
    Done,
    Enroll,
    Verify,
}

impl SecondFactor {
    pub fn pending(is_required: bool, enrolled: bool, verified: bool) -> Self {
        match (enrolled, verified, is_required) {
            (true, true, _) | (false, _, false) => SecondFactor::Done,
            (true, false, _) => SecondFactor::Verify,
            (false, _, true) => SecondFactor::Enroll,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

/// Whether the server can write to people. Without it, an admin gives the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recovery {
    pub by_email: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryRequest {
    pub email: String,
    pub language: Language,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeRequest {
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Enrollment {
    pub secret: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectOrganization {
    pub organization_id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrganizationAccess {
    pub id: Uuid,
    pub name: String,
    pub role: Role,
    pub region: Region,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub second_factor: SecondFactor,
    /// Empty until the second factor is done.
    pub organizations: Vec<OrganizationAccess>,
    pub active_organization: Option<Uuid>,
    /// The names of the ones that nobody can enter for now.
    pub suspended_organizations: Vec<String>,
    /// Part of the development team, which creates organizations.
    pub is_developer: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Center {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub is_active: bool,
    #[serde(flatten)]
    pub place: CenterPlace,
}

/// What a center has different from its organization. Empty means the same.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CenterPlace {
    pub time_zone: Option<String>,
    /// From Sunday, which is 0.
    pub work_days: Option<Vec<i16>>,
    /// Where the map opens while there is nothing to show.
    pub home: Option<Home>,
    /// The municipality of the national statistics, so its dengue cases can be read: five digits in Mexico.
    pub municipality: Option<String>,
    /// What the center releases, which decides the indicators it is read by.
    #[serde(default)]
    pub strategy: Strategy,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Home {
    pub latitude: f64,
    pub longitude: f64,
    pub zoom: f64,
}

/// A city that a search found, to go there on the map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct City {
    pub name: String,
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl CenterPlace {
    pub fn is_valid(&self) -> bool {
        self.work_days.as_deref().is_none_or(are_work_days)
            && self.home.is_none_or(|home| {
                home.latitude.abs() <= 85.0 && home.longitude.abs() <= 180.0 && (1.0..=20.0).contains(&home.zoom)
            })
            && self
                .municipality
                .as_ref()
                .is_none_or(|key| key.len() == 5 && key.chars().all(|digit| digit.is_ascii_digit()))
    }
}

pub fn are_work_days(days: &[i16]) -> bool {
    (1..=7).contains(&days.len()) && days.iter().all(|day| (0..7).contains(day))
}

/// The server sends codes; the interface owns the words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admins_need_a_second_factor() {
        assert_eq!(SecondFactor::pending(true, false, false), SecondFactor::Enroll);
        assert_eq!(SecondFactor::pending(true, true, false), SecondFactor::Verify);
        assert_eq!(SecondFactor::pending(true, true, true), SecondFactor::Done);
    }

    #[test]
    fn others_verify_only_when_enrolled() {
        assert_eq!(SecondFactor::pending(false, false, false), SecondFactor::Done);
        assert_eq!(SecondFactor::pending(false, true, false), SecondFactor::Verify);
    }
}
