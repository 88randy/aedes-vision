//! Dengue in people, week by week. The app puts the treated zone beside its control and says how each one changed.
//! It never says that Wolbachia caused the change: that needs a study, not a screen.

use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

/// Weeks that a comparison can look at, on each side of the first release.
pub const MAX_WEEKS: i64 = 520;
/// What a rate is counted over, as every published programme reports it.
pub const PER_PEOPLE: f64 = 100_000.0;

/// Who counted the cases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The national open data of the country, by municipality.
    NationalOpenData,
    /// Aggregates that a health authority shared for a zone.
    HealthAuthority,
}

impl Source {
    pub const ALL: [Self; 2] = [Self::NationalOpenData, Self::HealthAuthority];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::NationalOpenData => "national_open_data",
            Self::HealthAuthority => "health_authority",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|source| source.as_str() == value)
    }
}

/// What the source counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseKind {
    Probable,
    Confirmed,
    ProbableOrConfirmed,
}

impl CaseKind {
    pub const ALL: [Self; 3] = [Self::Probable, Self::Confirmed, Self::ProbableOrConfirmed];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Probable => "probable",
            Self::Confirmed => "confirmed",
            Self::ProbableOrConfirmed => "probable_or_confirmed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

/// Where a count belongs: a quadrant of the organization, or a municipality of the country.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Area(Uuid),
    /// Five digits: two of state and three of municipality.
    Municipality(String),
}

/// One week of cases, as it is saved and as it is read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekCases {
    pub week_start: Date,
    pub epi_year: i16,
    pub epi_week: i16,
    pub cases: i32,
    pub local_cases: Option<i32>,
    pub imported_cases: Option<i32>,
    pub hospitalised: Option<i32>,
    pub deaths: Option<i32>,
    /// Insecticide applications that week, where they are counted.
    pub fogging: Option<i32>,
    /// The people the count covers. Without it there is no rate, only a count.
    pub residents: Option<i32>,
}

impl WeekCases {
    /// Cases per 100,000 people that week.
    pub fn rate(&self) -> Option<f64> {
        let residents = self.residents.filter(|people| *people > 0)?;
        Some(f64::from(self.cases) * PER_PEOPLE / f64::from(residents))
    }
}

/// What to save for one week of one place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewWeek {
    pub place: Place,
    /// Any day of the week; the organization's epi week decides which week it is.
    pub day: Date,
    pub cases: i32,
    #[serde(default)]
    pub local_cases: Option<i32>,
    #[serde(default)]
    pub imported_cases: Option<i32>,
    #[serde(default)]
    pub hospitalised: Option<i32>,
    #[serde(default)]
    pub deaths: Option<i32>,
    #[serde(default)]
    pub fogging: Option<i32>,
    #[serde(default)]
    pub residents: Option<i32>,
    pub case_kind: CaseKind,
    pub as_of: Date,
    #[serde(default)]
    pub note: Option<String>,
}

impl NewWeek {
    /// Nothing is negative, the parts are not more than the whole, and a count is not from the future.
    pub fn is_valid(&self, today: Date) -> bool {
        let parts = [self.local_cases, self.imported_cases, self.hospitalised, self.deaths, self.fogging];
        let split = self.local_cases.unwrap_or(0) + self.imported_cases.unwrap_or(0);
        let most = self.hospitalised.unwrap_or(0).max(self.deaths.unwrap_or(0));
        self.cases >= 0
            && parts.iter().flatten().all(|part| *part >= 0)
            && split <= self.cases
            && most <= self.cases
            && self.residents.is_none_or(|people| (1..=100_000_000).contains(&people))
            && self.note.as_ref().is_none_or(|note| (1..=500).contains(&note.trim().chars().count()))
            && self.day <= today
            && self.as_of <= today
    }
}

/// The cases of one place over the weeks that are being looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Series {
    pub place: Place,
    /// What to call it on the screen: the code of the quadrant, or the name of the municipality.
    pub name: String,
    /// True for the control, which receives no releases.
    pub is_control: bool,
    /// When releases began, for the zone that receives them.
    pub releases_start_on: Option<Date>,
    pub source: Source,
    pub case_kind: CaseKind,
    /// The day the source was cut off.
    pub as_of: Date,
    pub weeks: Vec<WeekCases>,
}

impl Series {
    /// Cases before and after the day releases began, over the same number of weeks on each side.
    pub fn around(&self, start: Date) -> Option<Change> {
        let (before, after): (Vec<&WeekCases>, Vec<&WeekCases>) =
            self.weeks.iter().partition(|week| week.week_start < start);
        let weeks = before.len().min(after.len());
        if weeks == 0 {
            return None;
        }
        let of = |part: &[&WeekCases]| Period {
            weeks: i32::try_from(weeks).unwrap_or(i32::MAX),
            cases: part.iter().map(|week| week.cases).sum(),
            people_weeks: part.iter().filter_map(|week| week.residents).map(i64::from).sum(),
        };
        Some(Change { before: of(&before[before.len() - weeks..]), after: of(&after[..weeks]) })
    }

    pub fn total(&self) -> i32 {
        self.weeks.iter().map(|week| week.cases).sum()
    }
}

/// The cases of one stretch of weeks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Period {
    pub weeks: i32,
    pub cases: i32,
    /// People counted once for each week they were counted, so a rate can be taken over the whole stretch.
    pub people_weeks: i64,
}

impl Period {
    /// Cases per 100,000 people per week.
    pub fn rate(self) -> Option<f64> {
        (self.people_weeks > 0).then(|| f64::from(self.cases) * PER_PEOPLE / self.people_weeks as f64)
    }
}

/// The same number of weeks before and after the first release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub before: Period,
    pub after: Period,
}

impl Change {
    /// How much the rate moved, in percent. Negative is fewer cases. It needs people on both sides.
    pub fn percent(self) -> Option<f64> {
        let (before, after) = (self.before.rate()?, self.after.rate()?);
        (before > 0.0).then(|| (after - before) / before * 100.0)
    }

    /// Without people, the counts can still be compared, as long as the weeks match.
    pub fn percent_of_cases(self) -> Option<f64> {
        let before = f64::from(self.before.cases);
        (before > 0.0).then(|| (f64::from(self.after.cases) - before) / before * 100.0)
    }
}

/// Everything one screen needs: the treated zone, its control, and the municipality around them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub zone: Option<Series>,
    pub control: Option<Series>,
    pub municipality: Option<Series>,
    /// Quadrants that can be chosen, with their role in the study.
    pub places: Vec<StudyArea>,
    /// The municipality of the center, when it is set.
    pub municipality_name: Option<String>,
    /// The monitoring effort behind each side of the comparison.
    pub effort: Effort,
}

/// How densely the two compared zones are monitored.
///
/// A trial whose arms carry different numbers of traps measures the traps as much as the mosquitoes: AWED had to
/// drop its first nine weeks because its two arms were not monitored alike. The app says so; it does not correct
/// the figures, because that is a decision for whoever reads them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Effort {
    /// Active sampling points for each square kilometre, on each side. `None` where there is no ground or no zone.
    pub zone_per_km2: Option<f64>,
    pub control_per_km2: Option<f64>,
    /// How far apart the two may be, as a percentage, before the comparison is called unfair.
    pub gap_percent: i32,
}

impl Effort {
    /// How far apart the two densities are, from 0 to 1. `None` where one side is missing.
    pub fn gap(&self) -> Option<f64> {
        crate::monitoring::density_gap(self.zone_per_km2?, self.control_per_km2?)
    }

    /// The gap, when it is wide enough that comparing the two zones misleads.
    pub fn unfair_gap(&self) -> Option<f64> {
        self.gap().filter(|gap| *gap * 100.0 >= f64::from(self.gap_percent))
    }
}

/// A quadrant and what it is in the study.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyArea {
    pub id: Uuid,
    pub code: String,
    pub is_control: bool,
    pub releases_start_on: Option<Date>,
    pub residents: Option<i32>,
    pub weeks_with_cases: i64,
}

/// What an admin sets on a quadrant before the releases begin. The people of the zone are not here: they are
/// set on the coverage screen, where their source and year are written down with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Study {
    pub is_control: bool,
    pub releases_start_on: Option<Date>,
}

impl Study {
    pub fn is_valid(&self) -> bool {
        !(self.is_control && self.releases_start_on.is_some())
    }
}

/// A municipality of the national statistics, as the screen shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MunicipalityName {
    pub key: String,
    pub name: String,
    pub state: String,
}

/// What an import of a national file left behind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    /// The day the file says it was cut off.
    pub as_of: Date,
    pub rows_read: i64,
    /// Rows of municipalities this organization does not follow.
    pub rows_elsewhere: i64,
    pub weeks_saved: i64,
    pub municipalities: Vec<String>,
    pub first_week: Option<Date>,
    pub last_week: Option<Date>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use time::Duration;

    use super::*;

    fn week(start: Date, cases: i32, residents: Option<i32>) -> WeekCases {
        WeekCases {
            week_start: start,
            epi_year: start.year() as i16,
            epi_week: 1,
            cases,
            local_cases: None,
            imported_cases: None,
            hospitalised: None,
            deaths: None,
            fogging: None,
            residents,
        }
    }

    fn series(cases: &[i32], residents: Option<i32>) -> (Series, Date) {
        let first = Date::from_calendar_date(2026, time::Month::January, 4).unwrap();
        let weeks = cases
            .iter()
            .enumerate()
            .map(|(i, count)| week(first + Duration::weeks(i as i64), *count, residents))
            .collect();
        let series = Series {
            place: Place::Area(Uuid::nil()),
            name: "C-1".to_owned(),
            is_control: false,
            releases_start_on: None,
            source: Source::HealthAuthority,
            case_kind: CaseKind::ProbableOrConfirmed,
            as_of: first,
            weeks,
        };
        (series, first)
    }

    #[test]
    fn cases_without_people_are_a_count_and_not_a_rate() {
        assert_eq!(week(Date::MIN, 5, None).rate(), None);
        assert_eq!(week(Date::MIN, 5, Some(0)).rate(), None);
        assert_eq!(week(Date::MIN, 5, Some(10_000)).rate(), Some(50.0));
    }

    #[test]
    fn before_and_after_cover_the_same_number_of_weeks() {
        // Six weeks of cases; releases begin on the fifth, so only two weeks can be compared with two.
        let (series, first) = series(&[10, 10, 10, 10, 2, 2], Some(10_000));
        let change = series.around(first + Duration::weeks(4)).unwrap();
        assert_eq!(change.before.weeks, 2);
        assert_eq!(change.before.cases, 20);
        assert_eq!(change.after.cases, 4);
        assert_eq!(change.percent().unwrap().round(), -80.0);
    }

    #[test]
    fn a_zone_nobody_counted_before_the_releases_has_nothing_to_compare() {
        let (series, first) = series(&[3, 4], Some(1_000));
        assert_eq!(series.around(first), None);
    }

    #[test]
    fn a_rate_needs_the_people_of_every_week_it_covers() {
        let (series, first) = series(&[10, 10, 5, 5], None);
        let change = series.around(first + Duration::weeks(2)).unwrap();
        assert_eq!(change.percent(), None);
        assert_eq!(change.percent_of_cases().unwrap().round(), -50.0);
    }

    #[test]
    fn more_cases_after_the_releases_is_said_as_it_is() {
        let (series, first) = series(&[5, 5, 9, 11], Some(50_000));
        let change = series.around(first + Duration::weeks(2)).unwrap();
        assert_eq!(change.percent().unwrap().round(), 100.0);
    }

    #[test]
    fn a_week_of_cases_adds_up_before_it_is_saved() {
        let today = Date::from_calendar_date(2026, time::Month::June, 1).unwrap();
        let base = NewWeek {
            place: Place::Municipality("09015".to_owned()),
            day: today - Duration::days(7),
            cases: 10,
            local_cases: Some(8),
            imported_cases: Some(2),
            hospitalised: Some(3),
            deaths: Some(0),
            fogging: Some(1),
            residents: Some(20_000),
            case_kind: CaseKind::Confirmed,
            as_of: today,
            note: None,
        };
        assert!(base.is_valid(today));
        assert!(!NewWeek { local_cases: Some(9), ..base.clone() }.is_valid(today), "the parts pass the whole");
        assert!(!NewWeek { hospitalised: Some(11), ..base.clone() }.is_valid(today), "more in hospital than cases");
        assert!(!NewWeek { cases: -1, ..base.clone() }.is_valid(today));
        assert!(!NewWeek { day: today + Duration::days(1), ..base.clone() }.is_valid(today), "next week");
        assert!(!NewWeek { residents: Some(0), ..base.clone() }.is_valid(today));
        assert!(NewWeek { local_cases: None, imported_cases: None, ..base }.is_valid(today));
    }

    #[test]
    fn a_control_receives_no_releases() {
        let day = Date::from_calendar_date(2026, time::Month::June, 1).unwrap();
        assert!(Study { is_control: true, releases_start_on: None }.is_valid());
        assert!(!Study { is_control: true, releases_start_on: Some(day) }.is_valid());
        assert!(Study { is_control: false, releases_start_on: Some(day) }.is_valid());
    }

    #[test]
    fn two_zones_monitored_differently_are_flagged_and_not_corrected() {
        let even = Effort { zone_per_km2: Some(16.0), control_per_km2: Some(15.0), gap_percent: 30 };
        assert!(even.gap().unwrap() < 0.1);
        assert_eq!(even.unfair_gap(), None, "a small difference is not worth a warning");
        let uneven = Effort { zone_per_km2: Some(16.0), control_per_km2: Some(4.0), gap_percent: 30 };
        assert!((uneven.unfair_gap().unwrap() - 0.75).abs() < 1e-9);
        // Where one side has no traps at all, the comparison is as unfair as it gets.
        let empty = Effort { zone_per_km2: Some(16.0), control_per_km2: Some(0.0), gap_percent: 30 };
        assert_eq!(empty.unfair_gap(), Some(1.0));
        // Without a second zone there is nothing to compare.
        let alone = Effort { zone_per_km2: Some(16.0), control_per_km2: None, gap_percent: 30 };
        assert_eq!(alone.gap(), None);
        assert_eq!(alone.unfair_gap(), None);
    }
}
