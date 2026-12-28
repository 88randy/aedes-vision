//! Epidemiological weeks: from Sunday to Saturday. Week 1 is the first with four days or more in its year.

use time::{Date, Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Week {
    pub year: i32,
    pub number: u16,
}

/// The Sunday that starts the week.
pub fn start(date: Date) -> Date {
    date - Duration::days(i64::from(date.weekday().number_days_from_sunday()))
}

impl Week {
    pub fn of(date: Date) -> Self {
        // The year of the fourth day has most of the week.
        let middle = start(date) + Duration::days(3);
        Self { year: middle.year(), number: (middle.ordinal() - 1) / 7 + 1 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn weeks_match_the_official_calendar() {
        // Boletín Epidemiológico, Secretaría de Salud: week 53 of 2025 goes from December 28 to January 3.
        for day in [date!(2025 - 12 - 28), date!(2026 - 01 - 03)] {
            assert_eq!(Week::of(day), Week { year: 2025, number: 53 });
        }
        assert_eq!(Week::of(date!(2026 - 01 - 04)), Week { year: 2026, number: 1 });
        assert_eq!(Week::of(date!(2027 - 01 - 02)), Week { year: 2026, number: 52 });
        assert_eq!(start(date!(2026 - 01 - 03)), date!(2025 - 12 - 28));
    }
}
