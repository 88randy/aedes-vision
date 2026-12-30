//! What a center did in a week or a month, ready to print.

use serde::{Deserialize, Serialize};
use time::{Date, Duration};

use crate::{
    inventory::Unit,
    results::{Counted, Reading, ResultRow},
    weather::Conditions,
    week::WeekStart,
    wolbachia::{DengueSamples, Tested},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Span {
    Week,
    Month,
}

impl Span {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    /// The first and the last day of the one that has this day.
    pub fn around(self, on: Date, first: WeekStart) -> (Date, Date) {
        match self {
            Self::Week => (first.of(on), first.of(on) + Duration::days(6)),
            Self::Month => {
                let first = on - Duration::days(i64::from(on.day()) - 1);
                (first, first + Duration::days(i64::from(on.month().length(on.year())) - 1))
            }
        }
    }

    pub fn before(self, on: Date, first: WeekStart) -> (Date, Date) {
        self.around(self.around(on, first).0 - Duration::days(1), first)
    }

    pub fn after(self, on: Date, first: WeekStart) -> (Date, Date) {
        self.around(self.around(on, first).1 + Duration::days(1), first)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Visits {
    pub made: i64,
    pub missed: i64,
    /// Their day has not passed.
    pub waiting: i64,
    pub closed: i64,
    /// Or lost.
    pub damaged: i64,
    pub installed: i64,
    pub removed: i64,
    pub uncounted: i64,
}

impl Visits {
    pub fn of(rows: &[ResultRow]) -> Self {
        let how_many = |reading| rows.iter().filter(|row| row.reading == reading).count() as i64;
        let (missed, waiting) = (how_many(Reading::Missed), how_many(Reading::Planned));
        Self {
            made: rows.len() as i64 - missed - waiting,
            missed,
            waiting,
            closed: how_many(Reading::Closed),
            damaged: how_many(Reading::Damaged) + how_many(Reading::Lost),
            installed: how_many(Reading::Installed),
            removed: how_many(Reading::Removed),
            uncounted: how_many(Reading::Uncounted),
        }
    }
}

/// An ovitrap counts once in each week, so a month reads like its weeks and not better or worse.
pub fn by_week<'a>(rows: impl IntoIterator<Item = &'a ResultRow>, first: WeekStart) -> Counted {
    let mut weeks: Vec<(Date, Vec<ResultRow>)> = Vec::new();
    for row in rows {
        let start = first.of(row.on);
        match weeks.iter_mut().find(|week| week.0 == start) {
            Some(week) => week.1.push(row.clone()),
            None => weeks.push((start, vec![row.clone()])),
        }
    }
    weeks.iter().map(|(_, rows)| Counted::of(rows)).fold(Counted::default(), |all, week| Counted {
        traps: all.traps + week.traps,
        positive: all.positive + week.positive,
        eggs: all.eggs + week.eggs,
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Totals {
    pub visits: Visits,
    pub counted: Counted,
    pub capsules: i64,
    /// Only when every release knows its own.
    pub released_eggs: Option<i64>,
    pub releases_made: i64,
    pub releases_missed: i64,
    pub tested: Tested,
    pub dengue: DengueSamples,
    pub incidents: i64,
    /// Of those incidents, the ones without a solution today.
    pub open_incidents: i64,
    pub fuel_milliliters: i64,
    pub fuel_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuadrantLine {
    /// Nothing for the points outside any quadrant.
    pub code: Option<String>,
    pub counted: Counted,
    pub capsules: i64,
    pub tested: Tested,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonLine {
    pub name: String,
    pub days: i64,
    pub visits: i64,
    pub releases: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupplyLine {
    pub name: String,
    pub unit: Unit,
    pub received: i64,
    pub used: i64,
    pub lost: i64,
    /// To other centers.
    pub sent: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub center_name: String,
    pub from: Date,
    pub to: Date,
    pub is_over: bool,
    pub now: Totals,
    pub before: Totals,
    /// The weather of the days that are known, and how many they are.
    pub weather: Option<(Conditions, i64)>,
    pub quadrants: Vec<QuadrantLine>,
    pub people: Vec<PersonLine>,
    pub supplies: Vec<SupplyLine>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;
    use uuid::Uuid;

    const FIRST: WeekStart = WeekStart::Sunday;

    #[test]
    fn periods_touch_and_do_not_overlap() {
        let leap = date!(2028 - 02 - 10);
        assert_eq!(Span::Month.around(leap, FIRST), (date!(2028 - 02 - 01), date!(2028 - 02 - 29)));
        assert_eq!(Span::Month.before(leap, FIRST), (date!(2028 - 01 - 01), date!(2028 - 01 - 31)));
        assert_eq!(Span::Month.after(date!(2026 - 12 - 31), FIRST), (date!(2027 - 01 - 01), date!(2027 - 01 - 31)));
        assert_eq!(Span::Week.around(date!(2026 - 01 - 01), FIRST), (date!(2025 - 12 - 28), date!(2026 - 01 - 03)));
        assert_eq!(Span::Week.before(date!(2026 - 01 - 01), FIRST).1, date!(2025 - 12 - 27));
    }

    #[test]
    fn an_ovitrap_counts_once_a_week() {
        let row = |point: u128, on, reading| ResultRow {
            point_id: Uuid::from_u128(point),
            point_code: String::new(),
            point_name: String::new(),
            latitude: 0.0,
            longitude: 0.0,
            person_name: String::new(),
            on,
            at: None,
            bag_code: None,
            reading,
        };
        let rows = [
            row(1, date!(2026 - 03 - 02), Reading::Counted { eggs: 5 }),
            row(1, date!(2026 - 03 - 04), Reading::Counted { eggs: 5 }),
            row(1, date!(2026 - 03 - 09), Reading::Counted { eggs: 0 }),
            row(2, date!(2026 - 03 - 09), Reading::Uncounted),
            row(2, date!(2026 - 03 - 10), Reading::Missed),
            row(2, date!(2026 - 03 - 11), Reading::Closed),
        ];
        assert_eq!(by_week(&rows, FIRST), Counted { traps: 2, positive: 1, eggs: 10 });
        let visits =
            Visits { made: 5, missed: 1, waiting: 0, closed: 1, damaged: 0, installed: 0, removed: 0, uncounted: 1 };
        assert_eq!(Visits::of(&rows), visits);
    }
}
