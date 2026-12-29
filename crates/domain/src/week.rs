//! Epidemiological weeks. Some countries start them on Sunday and others on Monday, like ISO 8601.
//! In both, week 1 is the first with four days or more in its year.

use serde::{Deserialize, Serialize};
use time::{Date, Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeekStart {
    Sunday,
    Monday,
}

impl WeekStart {
    /// Days after Sunday.
    pub fn number(self) -> i16 {
        match self {
            Self::Sunday => 0,
            Self::Monday => 1,
        }
    }

    pub fn from_number(number: i16) -> Self {
        if number == 1 { Self::Monday } else { Self::Sunday }
    }

    /// The first day of the week of a date.
    pub fn of(self, date: Date) -> Date {
        let day = match self {
            Self::Sunday => date.weekday().number_days_from_sunday(),
            Self::Monday => date.weekday().number_days_from_monday(),
        };
        date - Duration::days(i64::from(day))
    }

    pub fn week(self, date: Date) -> Week {
        // The year of the fourth day has most of the week.
        let middle = self.of(date) + Duration::days(3);
        Week { year: middle.year(), number: (middle.ordinal() - 1) / 7 + 1 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Week {
    pub year: i32,
    pub number: u16,
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn weeks_match_the_official_calendar() {
        let from = WeekStart::Sunday;
        // Boletín Epidemiológico, Secretaría de Salud: week 53 of 2025 goes from December 28 to January 3.
        for day in [date!(2025 - 12 - 28), date!(2026 - 01 - 03)] {
            assert_eq!(from.week(day), Week { year: 2025, number: 53 });
        }
        assert_eq!(from.week(date!(2026 - 01 - 04)), Week { year: 2026, number: 1 });
        assert_eq!(from.week(date!(2027 - 01 - 02)), Week { year: 2026, number: 52 });
        assert_eq!(from.of(date!(2026 - 01 - 03)), date!(2025 - 12 - 28));
    }

    #[test]
    fn weeks_from_monday_match_iso() {
        let mut day = date!(2020 - 01 - 01);
        while day.year() < 2033 {
            let (year, number, _) = day.to_iso_week_date();
            assert_eq!(WeekStart::Monday.week(day), Week { year, number: number.into() }, "{day}");
            day += Duration::days(1);
        }
    }
}
