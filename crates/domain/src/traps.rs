//! Where each ovitrap and each paddle has been, and what it found there.

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::inventory::Unit;

/// Labels made here, so the wrong one is noticed as soon as it is scanned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelKind {
    #[default]
    Bag,
    Trap,
    Paddle,
}

impl LabelKind {
    pub const ALL: [Self; 3] = [Self::Bag, Self::Trap, Self::Paddle];

    pub fn prefix(self) -> &'static str {
        match self {
            Self::Bag => "B-",
            Self::Trap => "T-",
            Self::Paddle => "PA-",
        }
    }

    pub fn code(self, number: i32) -> String {
        format!("{}{number:06}", self.prefix())
    }

    /// Only for codes made here. Other labels say nothing about what they are for.
    pub fn of(code: &str) -> Option<Self> {
        let is_number = |rest: &str| rest.len() >= 6 && rest.bytes().all(|b| b.is_ascii_digit());
        Self::ALL.into_iter().find(|kind| code.strip_prefix(kind.prefix()).is_some_and(is_number))
    }

    /// Whether this code can be used as this kind of label.
    pub fn accepts(self, code: &str) -> bool {
        Self::of(code).is_none_or(|kind| kind == self)
    }
}

/// Why something is no longer at a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// Only paddles.
    Collected,
    Damaged,
    Lost,
    Removed,
    Replaced,
    /// It was seen at another point.
    Moved,
}

impl End {
    /// Those of an ovitrap. A paddle that was collected leaves it there.
    pub const OF_TRAPS: [Self; 5] = [Self::Damaged, Self::Lost, Self::Removed, Self::Replaced, Self::Moved];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Collected => "collected",
            Self::Damaged => "damaged",
            Self::Lost => "lost",
            Self::Removed => "removed",
            Self::Replaced => "replaced",
            Self::Moved => "moved",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "collected" => Self::Collected,
            "damaged" => Self::Damaged,
            "lost" => Self::Lost,
            "removed" => Self::Removed,
            "replaced" | "installed" => Self::Replaced,
            "moved" => Self::Moved,
            _ => return None,
        })
    }
}

/// An ovitrap at a point, for as long as it was there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stay {
    pub trap_code: String,
    pub point_code: String,
    pub point_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub until: Option<OffsetDateTime>,
    pub ended_by: Option<End>,
}

/// What the counted paddles say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Yield {
    pub visits: i64,
    pub counted: i64,
    pub positive: i64,
    pub eggs: i64,
    /// Of the paddles whose first day is known.
    pub days: Option<f64>,
}

impl Yield {
    /// Paddles with eggs of every hundred counted. Without counts there is no value, which is not zero.
    pub fn positivity(self) -> Option<f64> {
        (self.counted > 0).then_some(self.positive as f64 * 100.0 / self.counted as f64)
    }

    pub fn average(self) -> Option<f64> {
        (self.counted > 0).then_some(self.eggs as f64 / self.counted as f64)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrapRow {
    /// The last place it was seen at.
    pub stay: Stay,
    /// Everywhere it has been.
    pub found: Yield,
    /// Of that place.
    pub quadrant_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaddleRow {
    pub id: Uuid,
    pub code: Option<String>,
    pub point_code: String,
    pub point_name: String,
    pub trap_code: Option<String>,
    pub person_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub until: Option<OffsetDateTime>,
    pub ended_by: Option<End>,
    pub bag_code: Option<String>,
    pub eggs: Option<i32>,
}

impl PaddleRow {
    /// Whole days at the point, until now when it is still there.
    pub fn days(&self, now: OffsetDateTime) -> i64 {
        (self.until.unwrap_or(now) - self.since).whole_days().max(0)
    }
}

/// An active point where nobody has said which ovitrap there is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmptyPoint {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub last_visit: Option<Date>,
    pub quadrant_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Traps {
    pub traps: Vec<TrapRow>,
    pub empty: Vec<EmptyPoint>,
}

/// What a supervisor writes when nobody recorded it with a phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum TrapNote {
    Placed { point_id: Uuid, trap_code: String },
    Ended { point_id: Uuid, by: End },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsedTotal {
    pub supply_name: String,
    pub lot_code: String,
    pub unit: Unit,
    pub quantity: i64,
}

/// One paddle that was counted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Counting {
    pub on: Date,
    pub eggs: i32,
}

/// The card of a point or of an ovitrap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    /// Missing in the card of an ovitrap.
    pub point: Option<TracedPoint>,
    /// Newest first. Without `until`, it is still there.
    pub stays: Vec<Stay>,
    pub paddle: Option<PaddleRow>,
    pub found: Yield,
    /// Oldest first.
    pub counts: Vec<Counting>,
    pub supplies: Vec<UsedTotal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TracedPoint {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub is_active: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_only_for_what_it_was_made() {
        assert_eq!(LabelKind::Trap.code(12), "T-000012");
        assert_eq!(LabelKind::of("PA-000001"), Some(LabelKind::Paddle));
        assert!(!LabelKind::Bag.accepts("T-000012") && LabelKind::Bag.accepts("B-1234567"));
        // What people made before keeps working.
        for own in ["T-12", "OVI-7", "P-000001", "PA-00000X"] {
            assert!(LabelKind::ALL.iter().all(|kind| kind.accepts(own)), "{own}");
        }
    }

    #[test]
    fn nothing_counted_is_not_zero() {
        assert_eq!((Yield::default().positivity(), Yield::default().average()), (None, None));
        let some = Yield { counted: 4, positive: 1, eggs: 10, ..Yield::default() };
        assert_eq!((some.positivity(), some.average()), (Some(25.0), Some(2.5)));
    }
}
