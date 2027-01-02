//! What a week of visits says. The numbers come from the same rows that people see.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{
    access,
    field::{Left, Outcome},
    traps::UsedTotal,
    wolbachia::Found,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    /// Its day has not passed.
    Planned,
    /// Its day passed and nobody went that week.
    Missed,
    Closed,
    Damaged,
    Lost,
    Installed,
    Removed,
    /// Collected, without a count yet.
    Uncounted,
    Counted {
        eggs: i32,
    },
}

/// A visit, or the plan of one that nobody made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultRow {
    pub point_id: Uuid,
    pub point_code: String,
    pub point_name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub person_name: String,
    pub on: Date,
    /// Nothing while it is only a plan.
    #[serde(with = "time::serde::rfc3339::option")]
    pub at: Option<OffsetDateTime>,
    pub bag_code: Option<String>,
    pub reading: Reading,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeekResults {
    pub rows: Vec<ResultRow>,
    /// The last weeks, oldest first, up to the one on screen.
    pub trend: Vec<TrendWeek>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrendWeek {
    pub start: Date,
    pub totals: Counted,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counted {
    pub traps: i64,
    pub positive: i64,
    pub eggs: i64,
}

impl Counted {
    /// An ovitrap counts once, however many visits it had.
    pub fn of(rows: &[ResultRow]) -> Self {
        let mut ovitraps = HashMap::<Uuid, i64>::new();
        for row in rows {
            if let Reading::Counted { eggs } = row.reading {
                *ovitraps.entry(row.point_id).or_default() += i64::from(eggs);
            }
        }
        Self {
            traps: ovitraps.len() as i64,
            positive: ovitraps.values().filter(|eggs| **eggs > 0).count() as i64,
            eggs: ovitraps.values().sum(),
        }
    }

    /// Ovitraps with eggs of every hundred counted. Without counts there is no value, which is not zero.
    pub fn positivity(self) -> Option<f64> {
        (self.traps > 0).then_some(self.positive as f64 * 100.0 / self.traps as f64)
    }

    /// Eggs per ovitrap with eggs.
    pub fn density(self) -> Option<f64> {
        (self.positive > 0).then_some(self.eggs as f64 / self.positive as f64)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    Far,
    /// Without a position, or with a vague one.
    Nowhere,
    Clock,
    Eggs,
    Late,
}

impl ProblemKind {
    pub const ALL: [Self; 5] = [Self::Far, Self::Nowhere, Self::Clock, Self::Eggs, Self::Late];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Far => "far",
            Self::Nowhere => "nowhere",
            Self::Clock => "clock",
            Self::Eggs => "eggs",
            Self::Late => "late",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

/// A visit that someone should look at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub visit_id: Uuid,
    pub kind: ProblemKind,
    /// Meters, minutes, eggs or hours.
    pub amount: f64,
    pub point_code: String,
    pub point_name: String,
    pub person_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub bag_code: Option<String>,
}

/// One visit with everything that helps to decide whether it is right.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub visit: VisitHistory,
    /// Empty when someone already answered.
    pub problems: Vec<Problem>,
    /// Latitude and longitude.
    pub point: (f64, f64),
    /// Where the phone was.
    pub saved: Option<(f64, f64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptProblem {
    pub visit_id: Uuid,
    /// The ones that the person saw.
    pub kinds: Vec<ProblemKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reason {
    pub reason: String,
}

/// When a visit needs attention, how much fits in a day, how long routes are kept, and what is signed for a
/// motorcycle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub max_distance_m: i32,
    pub max_clock_min: i32,
    pub max_bag_hours: i32,
    pub route_days: i32,
    /// How often the organization means to come back to a release point.
    pub release_every_days: i32,
    /// How often each monitoring phase means to read its traps.
    pub reading: crate::monitoring::Frequency,
    /// How far two trap densities may differ before comparing the two areas is called unfair, as a percentage.
    pub density_gap_percent: i32,
    /// From Sunday, which is 0.
    pub work_days: Vec<i16>,
    pub loan_terms: String,
    /// What it asks before saying that Wolbachia took hold in a quadrant.
    pub wolbachia: crate::wolbachia::Rule,
    /// What it calls a heat spell, and for how long afterwards a measurement is read in its light.
    pub heat: crate::heat::HeatRule,
}

impl Settings {
    pub fn is_valid(&self) -> bool {
        (10..=5000).contains(&self.max_distance_m)
            && (1..=1440).contains(&self.max_clock_min)
            && (1..=720).contains(&self.max_bag_hours)
            && (1..=3650).contains(&self.route_days)
            && (1..=365).contains(&self.release_every_days)
            && self.reading.is_valid()
            && (1..=100).contains(&self.density_gap_percent)
            && access::are_work_days(&self.work_days)
            && (10..=5000).contains(&self.loan_terms.trim().chars().count())
            && !self.loan_terms.contains('\0')
            && self.wolbachia.is_valid()
            && self.heat.is_valid()
    }
}

/// Everything that happened in each visit, newest visit first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisitHistory {
    pub visit_id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub person_name: String,
    pub point_code: String,
    pub point_name: String,
    pub bag_code: Option<String>,
    pub photo_id: Option<Uuid>,
    /// The paddle that was collected, when it was labelled, and whole days it waited.
    pub paddle_code: Option<String>,
    pub days: Option<i64>,
    /// What stayed at the point.
    pub left: Left,
    pub supplies: Vec<UsedTotal>,
    pub is_void: bool,
    pub steps: Vec<Step>,
}

/// A visit in the list of all of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisitLine {
    pub visit_id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub point_code: String,
    pub point_name: String,
    pub quadrant_code: Option<String>,
    pub person_name: String,
    pub outcome: Outcome,
    pub eggs: Option<i32>,
    pub is_void: bool,
}

/// What to look for among visits by what they found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Finding {
    WithEggs,
    WithoutEggs,
    Closed,
    Damaged,
    Lost,
    Installed,
    Removed,
}

impl Finding {
    pub const ALL: [Self; 7] =
        [Self::WithEggs, Self::WithoutEggs, Self::Closed, Self::Damaged, Self::Lost, Self::Installed, Self::Removed];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::WithEggs => "with_eggs",
            Self::WithoutEggs => "without_eggs",
            Self::Closed => "closed",
            Self::Damaged => "damaged",
            Self::Lost => "lost",
            Self::Installed => "installed",
            Self::Removed => "removed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub person_name: String,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Assigned {
        to: String,
        due_on: Date,
    },
    Collected {
        has_eggs: bool,
        meters: Option<f64>,
    },
    Closed {
        meters: Option<f64>,
    },
    Damaged {
        meters: Option<f64>,
    },
    Lost {
        meters: Option<f64>,
    },
    Installed {
        meters: Option<f64>,
    },
    Removed {
        meters: Option<f64>,
    },
    Received,
    Counted {
        eggs: i32,
    },
    Corrected {
        eggs: i32,
        reason: String,
    },
    Accepted {
        kind: ProblemKind,
    },
    /// Mosquitoes of this bag were taken to know if they carry Wolbachia.
    Sampled {
        code: String,
        quantity: i32,
    },
    Tested {
        code: String,
        found: Found,
    },
    Voided {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkdaySummary {
    pub id: Uuid,
    pub person_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub ended_at: Option<OffsetDateTime>,
    /// Started recently and has not ended.
    pub is_open: bool,
    pub visits: i64,
    /// Points assigned to the person for this day, and those still without a visit.
    pub planned: i64,
    pub pending: i64,
    /// The newest place that the reader can see.
    pub last: Option<Seen>,
    /// When the phone last spoke with the server, while the workday is open.
    #[serde(with = "time::serde::rfc3339::option")]
    pub connected_at: Option<OffsetDateTime>,
}

/// A place, as latitude and longitude, and when someone was there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub place: (f64, f64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkdayRoute {
    /// False when the person also worked in a center that the reader cannot see. Then there is no track.
    pub is_whole: bool,
    /// In order. Empty when the phone only records visits.
    pub track: Vec<Seen>,
    pub stops: Vec<Stop>,
    /// Points assigned for this day that have no visit yet.
    pub pending: Vec<PendingStop>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    pub visit_id: Uuid,
    pub point_code: String,
    pub point_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub outcome: Outcome,
    pub place: Option<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingStop {
    pub assignment_id: Uuid,
    pub point_code: String,
    pub point_name: String,
    pub place: (f64, f64),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_counts_is_not_zero() {
        assert_eq!((Counted::default().positivity(), Counted::default().density()), (None, None));
        let clean = Counted { traps: 4, positive: 0, eggs: 0 };
        assert_eq!((clean.positivity(), clean.density()), (Some(0.0), None));
    }
}
