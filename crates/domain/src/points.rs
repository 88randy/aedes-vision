//! Sampling points and the visits assigned to them.

use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::text;

/// Rows accepted in one import. Larger files are split by center.
pub const MAX_IMPORT_ROWS: usize = 5_000;
/// Weeks an assignment can repeat.
pub const MAX_WEEKS: u8 = 26;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub is_active: bool,
    pub quadrant_id: Option<Uuid>,
}

/// A point as typed or as read from a spreadsheet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawPoint {
    pub code: String,
    pub name: String,
    pub latitude: String,
    pub longitude: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CleanPoint {
    pub code: String,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl RawPoint {
    pub fn clean(&self) -> Result<CleanPoint, &'static str> {
        let point = CleanPoint {
            code: text::code(&self.code)?,
            name: text::name(&self.name)?,
            latitude: degrees(&self.latitude, 90.0).ok_or("invalid_latitude")?,
            longitude: degrees(&self.longitude, 180.0).ok_or("invalid_longitude")?,
        };
        // What spreadsheets contain when the location is missing.
        if point.latitude == 0.0 && point.longitude == 0.0 { Err("missing_location") } else { Ok(point) }
    }
}

/// Accepts a decimal comma, common in spreadsheets written in Spanish.
fn degrees(value: &str, limit: f64) -> Option<f64> {
    let value: f64 = value.trim().replacen(',', ".", 1).parse().ok()?;
    (value.is_finite() && value.abs() <= limit).then_some(value)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewPoint {
    pub center_id: Uuid,
    #[serde(flatten)]
    pub point: RawPoint,
}

/// The code stays, because it is already printed on the ovitrap.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PointChange {
    pub name: String,
    pub latitude: String,
    pub longitude: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportRequest {
    pub center_id: Uuid,
    pub rows: Vec<RawPoint>,
    /// Without it, the rows are only checked.
    pub save: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowProblem {
    /// Position in the request, from zero.
    pub index: usize,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportReport {
    pub problems: Vec<RowProblem>,
    pub saved: bool,
}

/// Someone who can visit points of a center.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldPerson {
    pub id: Uuid,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub id: Uuid,
    pub point_id: Uuid,
    pub person_id: Uuid,
    pub person_name: String,
    pub due_on: Date,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewAssignments {
    pub center_id: Uuid,
    pub point_ids: Vec<Uuid>,
    pub person_id: Uuid,
    pub due_on: Date,
    /// 1 means only that day.
    pub weeks: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssignmentsSaved {
    pub created: usize,
    /// Days on which a point already had a visit. They stay as they were.
    pub skipped: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(latitude: &str, longitude: &str) -> RawPoint {
        RawPoint {
            code: "p-1".into(),
            name: "Casa azul".into(),
            latitude: latitude.into(),
            longitude: longitude.into(),
        }
    }

    #[test]
    fn coordinates_accept_comma_and_reject_nonsense() {
        let point = raw(" 19,4326", "-99.1332 ").clean().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((point.code.as_str(), point.latitude, point.longitude), ("P-1", 19.4326, -99.1332));
        for (latitude, longitude, code) in [
            ("-99.1", "19.4", "invalid_latitude"),
            ("", "19.4", "invalid_latitude"),
            ("NaN", "19.4", "invalid_latitude"),
            ("19.4", "181", "invalid_longitude"),
            ("1,234,5", "1", "invalid_latitude"),
            ("0", "0", "missing_location"),
        ] {
            assert_eq!(raw(latitude, longitude).clean(), Err(code), "{latitude} {longitude}");
        }
    }
}
