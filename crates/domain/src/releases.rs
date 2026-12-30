//! Capsules with mosquito eggs: they arrive in lots, are planned for a point and a day, and released.

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

pub const MAX_LOT: i32 = 10_000_000;
pub const MAX_RELEASE: i32 = 1_000_000;
pub const MAX_EGGS: i32 = 1_000_000;

/// Why nothing was released.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skip {
    NoAccess,
    Weather,
    /// The capsules arrived broken or wet.
    Damaged,
    Unsafe,
}

impl Skip {
    pub const ALL: [Self; 4] = [Self::NoAccess, Self::Weather, Self::Damaged, Self::Unsafe];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoAccess => "no_access",
            Self::Weather => "weather",
            Self::Damaged => "damaged",
            Self::Unsafe => "unsafe",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|skip| skip.as_str() == value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum ReleaseOutcome {
    Released { lot_id: Uuid, quantity: i32 },
    Skipped { reason: Skip },
}

impl ReleaseOutcome {
    pub fn check(&self) -> Result<(), &'static str> {
        match self {
            Self::Released { quantity, .. } if !(1..=MAX_RELEASE).contains(quantity) => Err("invalid_release_quantity"),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapsuleLot {
    pub id: Uuid,
    pub code: String,
    pub strain: Option<String>,
    pub made_on: Date,
    /// Unknown until the maker says it.
    pub eggs_per_capsule: Option<i32>,
    pub quantity: i64,
    pub released: i64,
    pub closed: Option<Closed>,
}

impl CapsuleLot {
    /// Below zero when more were released than were registered.
    pub fn left(&self) -> i64 {
        self.quantity - self.released
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Closed {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub person_name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewCapsuleLot {
    pub center_id: Uuid,
    pub strain: String,
    pub made_on: Date,
    pub eggs_per_capsule: Option<i32>,
    pub quantity: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EggsPerCapsule {
    pub eggs_per_capsule: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewReleasePlans {
    pub center_id: Uuid,
    pub point_ids: Vec<Uuid>,
    pub person_id: Uuid,
    pub due_on: Date,
    pub weeks: u8,
    /// For each point.
    pub quantity: i32,
}

/// Where capsules are released.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleasePlace {
    pub id: Uuid,
    pub code: String,
    pub quadrant_code: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseState {
    /// Its day has not passed.
    Planned,
    /// Its day passed and nobody sent anything.
    Missed,
    Released {
        quantity: i32,
        lot_code: String,
        /// In those capsules, when the lot says how many each one has.
        eggs: Option<i64>,
    },
    Skipped {
        reason: Skip,
    },
}

/// A release, or the plan of one that nobody made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseRow {
    /// Of the release, or of the plan while there is no release.
    pub id: Uuid,
    pub point_id: Uuid,
    pub person_id: Uuid,
    pub person_name: String,
    pub on: Date,
    /// Nothing while it is only a plan.
    #[serde(with = "time::serde::rfc3339::option")]
    pub at: Option<OffsetDateTime>,
    /// How many were planned. Nothing when it was not in the plan.
    pub planned: Option<i32>,
    pub state: ReleaseState,
    /// Between the point and where it was released.
    pub meters: Option<f64>,
    /// Why it does not count.
    pub void_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseWeek {
    pub places: Vec<ReleasePlace>,
    pub rows: Vec<ReleaseRow>,
    /// The last weeks, oldest first, up to the one on screen.
    pub trend: Vec<(Date, i64)>,
    /// Farther than this from the point, someone should look at it.
    pub max_distance_m: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseTotals {
    pub capsules: i64,
    /// Only when every release knows its own. A partial total would look complete.
    pub eggs: Option<i64>,
    pub made: usize,
    pub waiting: usize,
    pub missed: usize,
    pub skipped: usize,
}

impl ReleaseTotals {
    pub fn of(rows: &[ReleaseRow]) -> Self {
        let mut totals = Self { capsules: 0, eggs: Some(0), made: 0, waiting: 0, missed: 0, skipped: 0 };
        for row in rows.iter().filter(|row| row.void_reason.is_none()) {
            match &row.state {
                ReleaseState::Planned => totals.waiting += 1,
                ReleaseState::Missed => totals.missed += 1,
                ReleaseState::Skipped { .. } => totals.skipped += 1,
                ReleaseState::Released { quantity, eggs, .. } => {
                    totals.made += 1;
                    totals.capsules += i64::from(*quantity);
                    totals.eggs = totals.eggs.zip(*eggs).map(|(all, more)| all + more);
                }
            }
        }
        totals
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn voided_releases_do_not_count() {
        let row = |state, void: bool| ReleaseRow {
            id: Uuid::nil(),
            point_id: Uuid::nil(),
            person_id: Uuid::nil(),
            person_name: String::new(),
            on: date!(2027 - 01 - 05),
            at: None,
            planned: None,
            state,
            meters: None,
            void_reason: void.then(|| "error".into()),
        };
        let released = |quantity, eggs| ReleaseState::Released { quantity, lot_code: "M-000001".into(), eggs };
        let mut rows = vec![
            row(released(20, Some(400)), false),
            row(released(90, None), true),
            row(ReleaseState::Skipped { reason: Skip::Weather }, false),
            row(ReleaseState::Missed, false),
        ];
        let expected = ReleaseTotals { capsules: 20, eggs: Some(400), made: 1, waiting: 0, missed: 1, skipped: 1 };
        assert_eq!(ReleaseTotals::of(&rows), expected);
        // One lot without the number makes the total unknown.
        rows.push(row(released(5, None), false));
        assert_eq!((ReleaseTotals::of(&rows).capsules, ReleaseTotals::of(&rows).eggs), (25, None));
    }
}
