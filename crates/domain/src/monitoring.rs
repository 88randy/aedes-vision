//! The quality of the monitoring network itself: how many traps there are, how much of the ground they cover,
//! how often they are actually read, and how much work is behind each week's figures.
//!
//! Every number is arithmetic over what was saved. The app never says what density a programme should have,
//! nor how often it should read: the intended frequency of each phase belongs to the organization.

use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

/// Weeks a monitoring report can look back at.
pub const MAX_WEEKS: i64 = 520;
const M2_PER_KM2: f64 = 1_000_000.0;
/// How much later than intended a reading interval may run before it counts as drifting.
pub const DRIFT: f64 = 1.5;

/// Where an area is in the programme. Published programmes read their traps more often while releasing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Nothing released yet: the weeks that become the baseline.
    Before,
    Releasing,
    /// Releases finished, Wolbachia not yet called established.
    After,
    Established,
}

impl Phase {
    pub const ALL: [Phase; 4] = [Phase::Before, Phase::Releasing, Phase::After, Phase::Established];

    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Before => "before",
            Phase::Releasing => "releasing",
            Phase::After => "after",
            Phase::Established => "established",
        }
    }

    pub fn parse(text: &str) -> Option<Phase> {
        Phase::ALL.into_iter().find(|phase| phase.as_str() == text)
    }
}

/// How often each phase means to read its traps, in days. The organization sets these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frequency {
    pub before_days: i32,
    pub releasing_days: i32,
    pub after_days: i32,
    pub established_days: i32,
}

impl Frequency {
    pub const RANGE: std::ops::RangeInclusive<i32> = 1..=365;

    pub fn is_valid(&self) -> bool {
        Phase::ALL.into_iter().all(|phase| Frequency::RANGE.contains(&self.every_days(phase)))
    }

    pub fn every_days(&self, phase: Phase) -> i32 {
        match phase {
            Phase::Before => self.before_days,
            Phase::Releasing => self.releasing_days,
            Phase::After => self.after_days,
            Phase::Established => self.established_days,
        }
    }
}

/// What an admin sets on an area: the phase its monitoring is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewPhase {
    pub phase: Phase,
}

/// One quadrant, with the network it holds and how it is being read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AreaMonitoring {
    pub id: Uuid,
    pub code: String,
    pub area_m2: f64,
    pub phase: Phase,
    /// Sampling points that are active today, and every one ever placed.
    pub points: i32,
    pub all_points: i32,
    /// Active points that have not been read for longer than the phase intends.
    pub stale_points: i32,
    pub last_read_on: Option<Date>,
    /// The middle of the days between readings of its points.
    pub median_interval_days: Option<i32>,
}

impl AreaMonitoring {
    pub fn area_km2(&self) -> f64 {
        self.area_m2 / M2_PER_KM2
    }

    /// Active sampling points for each square kilometre. `None` where there is no ground to divide by.
    pub fn points_per_km2(&self) -> Option<f64> {
        let km2 = self.area_km2();
        (km2 > 0.0).then(|| f64::from(self.points) / km2)
    }

    /// Whole weeks since the last reading, counted from the day given.
    pub fn weeks_since_read(&self, today: Date) -> Option<i64> {
        self.last_read_on.map(|day| (today - day).whole_days().max(0) / 7)
    }

    /// Whether the real interval runs materially longer than the phase intends. `None` without two readings.
    pub fn drifts(&self, frequency: &Frequency) -> Option<bool> {
        let intended = f64::from(frequency.every_days(self.phase));
        self.median_interval_days.map(|real| f64::from(real) > intended * DRIFT)
    }
}

/// One week of monitoring: what could be read, what was read, and the work behind it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Week {
    pub week_start: Date,
    pub epi_year: i16,
    pub epi_week: i16,
    /// Sampling points that were active in that week, and how many of them were read at least once.
    pub points: i32,
    pub read: i32,
    /// The work behind the week: visits made, paddles collected, samples and mosquitoes screened.
    pub visits: i32,
    pub collected: i32,
    pub samples: i32,
    pub mosquitoes: i64,
}

impl Week {
    /// The share of the points that were read, from 0 to 1. `None` where there was nothing to read.
    pub fn coverage(&self) -> Option<f64> {
        (self.points > 0).then(|| f64::from(self.read) / f64::from(self.points))
    }

    /// Active points nobody went to that week.
    pub fn unread(&self) -> i32 {
        (self.points - self.read).max(0)
    }
}

/// An active point that has gone unread, longest first in a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StalePoint {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    /// The quadrant it sits in, where its block says so.
    pub area_code: Option<String>,
    pub last_read_on: Option<Date>,
}

impl StalePoint {
    /// Whole weeks since it was last read. `None` when it was never read.
    pub fn weeks_unread(&self, today: Date) -> Option<i64> {
        self.last_read_on.map(|day| (today - day).whole_days().max(0) / 7)
    }
}

/// The monitoring report of a center: its areas, its weeks and the points left behind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub areas: Vec<AreaMonitoring>,
    /// Oldest week first, with no gaps: a week nobody read is a week of zeros.
    pub weeks: Vec<Week>,
    /// Active points not read for longer than their phase intends, longest first.
    pub stale: Vec<StalePoint>,
    /// Active points that sit in no block, so no quadrant counts them. They are read and listed all the same.
    pub loose_points: i32,
    pub frequency: Frequency,
    /// The area the report is about, or the whole center when none was asked for.
    pub area_id: Option<Uuid>,
    pub today: Date,
}

impl Report {
    /// Every active sampling point of the center, those that belong to no quadrant included.
    pub fn points(&self) -> i32 {
        self.placed_points() + self.loose_points
    }

    /// Active points that a quadrant counts, which are the ones a density can be computed from.
    pub fn placed_points(&self) -> i32 {
        self.areas.iter().map(|area| area.points).sum()
    }

    pub fn total_km2(&self) -> f64 {
        self.areas.iter().map(|area| area.area_m2).sum::<f64>() / M2_PER_KM2
    }

    /// Sampling points for each square kilometre of the center, counting only the ones a quadrant holds:
    /// a point in no block stands nowhere in particular. `None` without ground.
    pub fn points_per_km2(&self) -> Option<f64> {
        let km2 = self.total_km2();
        (km2 > 0.0).then(|| f64::from(self.placed_points()) / km2)
    }

    /// The share of the readings that were made over the weeks shown, from 0 to 1.
    pub fn coverage(&self) -> Option<f64> {
        let could: i64 = self.weeks.iter().map(|week| i64::from(week.points)).sum();
        let read: i64 = self.weeks.iter().map(|week| i64::from(week.read)).sum();
        (could > 0).then(|| read as f64 / could as f64)
    }

    pub fn visits(&self) -> i64 {
        self.weeks.iter().map(|week| i64::from(week.visits)).sum()
    }

    pub fn collected(&self) -> i64 {
        self.weeks.iter().map(|week| i64::from(week.collected)).sum()
    }

    pub fn samples(&self) -> i64 {
        self.weeks.iter().map(|week| i64::from(week.samples)).sum()
    }

    pub fn mosquitoes(&self) -> i64 {
        self.weeks.iter().map(|week| week.mosquitoes).sum()
    }

    /// Areas whose real reading interval runs materially longer than their phase intends.
    pub fn drifting(&self) -> impl Iterator<Item = &AreaMonitoring> {
        self.areas.iter().filter(|area| area.drifts(&self.frequency) == Some(true))
    }

    /// Areas with active points but no reading at all: a network that exists only on the map.
    pub fn never_read(&self) -> impl Iterator<Item = &AreaMonitoring> {
        self.areas.iter().filter(|area| area.points > 0 && area.last_read_on.is_none())
    }
}

/// How far apart two trap densities are, as a share of the larger one, from 0 to 1.
///
/// A trial whose treated and untreated arms are monitored with different effort measures the effort, not the
/// mosquitoes: AWED had to throw away its first nine weeks for exactly this.
pub fn density_gap(one: f64, other: f64) -> Option<f64> {
    let largest = one.max(other);
    (largest > 0.0 && one >= 0.0 && other >= 0.0).then(|| (one - other).abs() / largest)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use time::macros::date;

    use super::*;

    const EVERY: Frequency = Frequency { before_days: 7, releasing_days: 7, after_days: 14, established_days: 28 };

    fn area(code: &str, m2: f64, points: i32) -> AreaMonitoring {
        AreaMonitoring {
            id: Uuid::nil(),
            code: code.to_owned(),
            area_m2: m2,
            phase: Phase::Releasing,
            points,
            all_points: points,
            stale_points: 0,
            last_read_on: Some(date!(2026 - 03 - 01)),
            median_interval_days: Some(7),
        }
    }

    fn week(start: Date, points: i32, read: i32) -> Week {
        Week {
            week_start: start,
            epi_year: 2026,
            epi_week: 9,
            points,
            read,
            visits: read,
            collected: read,
            samples: 0,
            mosquitoes: 0,
        }
    }

    fn report(areas: Vec<AreaMonitoring>, weeks: Vec<Week>) -> Report {
        Report {
            areas,
            weeks,
            stale: Vec::new(),
            loose_points: 0,
            frequency: EVERY,
            area_id: None,
            today: date!(2026 - 03 - 02),
        }
    }

    #[test]
    fn density_is_the_active_points_over_the_ground_that_was_drawn() {
        let one = area("C-1", 1_000_000.0, 16);
        assert!((one.points_per_km2().unwrap() - 16.0).abs() < 1e-9);
        // Published programmes state a density because the trap count alone means nothing.
        let half = area("C-2", 500_000.0, 16);
        assert!((half.points_per_km2().unwrap() - 32.0).abs() < 1e-9);
        let mut nowhere = area("C-3", 0.0, 4);
        nowhere.area_m2 = 0.0;
        assert_eq!(nowhere.points_per_km2(), None);
    }

    #[test]
    fn a_center_adds_up_the_network_of_its_areas() {
        let mut whole = report(vec![area("C-1", 1_000_000.0, 12), area("C-2", 1_000_000.0, 4)], Vec::new());
        assert_eq!(whole.points(), 16);
        // A point in no block is still a point of the center, but it stands nowhere, so no density counts it.
        whole.loose_points = 4;
        assert_eq!(whole.points(), 20);
        assert_eq!(whole.placed_points(), 16);
        assert!((whole.total_km2() - 2.0).abs() < 1e-9);
        assert!((whole.points_per_km2().unwrap() - 8.0).abs() < 1e-9);
    }

    #[test]
    fn a_week_nobody_read_is_zero_coverage_and_not_a_hole() {
        let weeks = vec![
            week(date!(2026 - 02 - 16), 10, 10),
            week(date!(2026 - 02 - 23), 10, 0),
            week(date!(2026 - 03 - 02), 10, 5),
        ];
        assert_eq!(weeks[1].coverage(), Some(0.0), "a week without readings counts as zero");
        assert_eq!(weeks[1].unread(), 10);
        let whole = report(vec![area("C-1", 1_000_000.0, 10)], weeks);
        assert!((whole.coverage().unwrap() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn coverage_needs_something_to_read() {
        assert_eq!(week(date!(2026 - 03 - 02), 0, 0).coverage(), None);
        assert_eq!(report(Vec::new(), Vec::new()).coverage(), None);
    }

    #[test]
    fn each_phase_has_its_own_intended_frequency() {
        assert_eq!(EVERY.every_days(Phase::Releasing), 7, "weekly while releasing");
        assert_eq!(EVERY.every_days(Phase::After), 14);
        assert_eq!(EVERY.every_days(Phase::Established), 28);
        assert!(EVERY.is_valid());
        assert!(!Frequency { before_days: 0, ..EVERY }.is_valid());
        assert!(!Frequency { established_days: 366, ..EVERY }.is_valid());
    }

    #[test]
    fn drifting_is_reading_much_later_than_the_phase_intends() {
        let mut one = area("C-1", 1_000_000.0, 10);
        one.median_interval_days = Some(10);
        assert_eq!(one.drifts(&EVERY), Some(false), "10 days against 7 is not yet material");
        one.median_interval_days = Some(11);
        assert_eq!(one.drifts(&EVERY), Some(true));
        // The same interval is fine once the phase reads fortnightly.
        one.phase = Phase::After;
        assert_eq!(one.drifts(&EVERY), Some(false));
        one.median_interval_days = None;
        assert_eq!(one.drifts(&EVERY), None, "one reading says nothing about an interval");
    }

    #[test]
    fn a_report_names_the_areas_that_drift_and_those_never_read() {
        let mut late = area("C-1", 1_000_000.0, 10);
        late.median_interval_days = Some(30);
        let mut never = area("C-2", 1_000_000.0, 6);
        never.last_read_on = None;
        never.median_interval_days = None;
        let empty = AreaMonitoring { points: 0, last_read_on: None, ..area("C-3", 1_000_000.0, 0) };
        let whole = report(vec![late, never, empty, area("C-4", 1_000_000.0, 8)], Vec::new());
        assert_eq!(whole.drifting().map(|area| area.code.as_str()).collect::<Vec<_>>(), ["C-1"]);
        assert_eq!(whole.never_read().map(|area| area.code.as_str()).collect::<Vec<_>>(), ["C-2"]);
    }

    #[test]
    fn a_stale_point_says_how_long_it_has_gone_unread() {
        let today = date!(2026 - 03 - 02);
        let mut one = StalePoint {
            id: Uuid::max(),
            code: "P-1".to_owned(),
            name: "Escuela".to_owned(),
            area_code: Some("C-1".to_owned()),
            last_read_on: Some(date!(2026 - 02 - 02)),
        };
        assert_eq!(one.weeks_unread(today), Some(4));
        one.last_read_on = None;
        assert_eq!(one.weeks_unread(today), None, "never read is not a number of weeks");
    }

    #[test]
    fn effort_is_counted_so_a_weekly_figure_can_show_what_is_behind_it() {
        let mut one = week(date!(2026 - 03 - 02), 10, 8);
        one.samples = 3;
        one.mosquitoes = 60;
        let mut other = week(date!(2026 - 02 - 23), 10, 4);
        other.samples = 1;
        other.mosquitoes = 20;
        let whole = report(vec![area("C-1", 1_000_000.0, 10)], vec![other, one]);
        assert_eq!(whole.visits(), 12);
        assert_eq!(whole.collected(), 12);
        assert_eq!(whole.samples(), 4);
        assert_eq!(whole.mosquitoes(), 80);
    }

    #[test]
    fn two_arms_monitored_differently_are_not_comparable() {
        assert_eq!(density_gap(16.0, 16.0), Some(0.0));
        assert!((density_gap(16.0, 8.0).unwrap() - 0.5).abs() < 1e-9);
        assert!((density_gap(8.0, 16.0).unwrap() - 0.5).abs() < 1e-9, "the gap does not care which is bigger");
        assert_eq!(density_gap(0.0, 0.0), None, "no traps on either side is not a gap");
        assert_eq!(density_gap(0.0, 16.0), Some(1.0));
    }

    #[test]
    fn a_phase_is_written_and_read_back_by_the_same_name() {
        for phase in Phase::ALL {
            assert_eq!(Phase::parse(phase.as_str()), Some(phase));
        }
        assert_eq!(Phase::parse("later"), None);
    }
}
