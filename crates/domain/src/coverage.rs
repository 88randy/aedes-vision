//! How much ground a programme covers, and how closely it keeps to its own plan.
//!
//! Every number here is arithmetic over what was saved: the square kilometres come from the shape of each area,
//! the density from the releases that were registered, and the adherence from the plan that was written before.
//! The app never says what density or what interval a programme should have.

use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::releases::Skip;

/// Weeks a coverage report can look back at.
pub const MAX_WEEKS: i64 = 520;
/// What a rate over people is counted on, as published programmes report it.
pub const PER_PEOPLE: f64 = 100_000.0;
const M2_PER_KM2: f64 = 1_000_000.0;

/// Where a population figure comes from. Without it the figure is not usable, so both are saved together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct People {
    /// How many people live in the area.
    pub residents: Option<i32>,
    /// How many homes it has, which is what household coverage is reported on.
    pub households: Option<i32>,
    /// Who says so: a census, a municipal estimate, a count of the programme itself.
    pub source: String,
    pub year: i16,
}

impl People {
    pub const MAX_PEOPLE: i32 = 100_000_000;

    pub fn is_valid(&self) -> bool {
        let fits = |count: Option<i32>| count.is_none_or(|count| (0..=Self::MAX_PEOPLE).contains(&count));
        let said = self.source.trim().chars().count();
        (self.residents.is_some() || self.households.is_some())
            && fits(self.residents)
            && fits(self.households)
            && (1..=200).contains(&said)
            && !self.source.contains('\0')
            && (1900..=2200).contains(&self.year)
    }
}

/// What an admin sets on an area: its people, or nothing at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewPeople {
    pub people: Option<People>,
}

impl NewPeople {
    pub fn is_valid(&self) -> bool {
        self.people.as_ref().is_none_or(People::is_valid)
    }
}

/// One area of a center, with what is known about its ground and its people.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AreaCoverage {
    pub id: Uuid,
    pub code: String,
    /// The quadrant it belongs to, for a block.
    pub quadrant_id: Option<Uuid>,
    pub area_m2: f64,
    pub people: Option<People>,
    /// Release points that are active today, and every one ever made.
    pub release_points: i32,
    pub active_release_points: i32,
    /// Sampling points of the quadrant, the same way.
    pub sampling_points: i32,
    pub active_sampling_points: i32,
    /// Blocks drawn inside it, and how many of those hold an active release or sampling point.
    pub blocks: i32,
    pub blocks_with_release: i32,
    pub blocks_with_sampling: i32,
    /// The last day something was released in it, and the days between the rounds that were made.
    pub last_release_on: Option<Date>,
    pub median_interval_days: Option<i32>,
}

impl AreaCoverage {
    pub fn area_km2(&self) -> f64 {
        self.area_m2 / M2_PER_KM2
    }

    /// Release points for each square kilometre. `None` where there is no ground to divide by.
    pub fn points_per_km2(&self) -> Option<f64> {
        self.per_km2(f64::from(self.active_release_points))
    }

    /// The share of blocks that hold an active release point, from 0 to 1. `None` without blocks.
    pub fn blocks_reached(&self) -> Option<f64> {
        (self.blocks > 0).then(|| f64::from(self.blocks_with_release) / f64::from(self.blocks))
    }

    pub fn blocks_sampled(&self) -> Option<f64> {
        (self.blocks > 0).then(|| f64::from(self.blocks_with_sampling) / f64::from(self.blocks))
    }

    /// Whole weeks since the last release, counted from the day given.
    pub fn weeks_since_release(&self, today: Date) -> Option<i64> {
        self.last_release_on.map(|day| (today - day).whole_days().max(0) / 7)
    }

    fn per_km2(&self, count: f64) -> Option<f64> {
        let km2 = self.area_km2();
        (km2 > 0.0).then(|| count / km2)
    }
}

/// One week of a place: what was planned, what was done, and what was skipped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Week {
    pub week_start: Date,
    pub epi_year: i16,
    pub epi_week: i16,
    /// Releases written in the plan for this week, cancellations aside.
    pub planned: i32,
    /// Releases that were made, and the points they reached.
    pub released: i32,
    pub points_reached: i32,
    pub capsules: i64,
    /// Eggs, where the lot says how many each capsule holds.
    pub eggs: i64,
    /// Capsules whose lot does not say how many eggs it holds, so `eggs` is short by their count.
    pub capsules_without_eggs: i64,
    pub skipped: i32,
    /// Why the skipped ones were skipped, biggest first.
    pub skips: Vec<(Skip, i32)>,
}

impl Week {
    /// The share of the plan that was carried out, from 0 to 1. `None` where nothing was planned.
    pub fn adherence(&self) -> Option<f64> {
        (self.planned > 0).then(|| f64::from(self.released) / f64::from(self.planned))
    }

    /// Planned releases that were neither made nor skipped: nobody said anything about them.
    pub fn unanswered(&self) -> i32 {
        (self.planned - self.released - self.skipped).max(0)
    }
}

/// The whole report: the areas of a center and its weeks, with the interval the organization intends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub areas: Vec<AreaCoverage>,
    /// Oldest week first, with no gaps: a week with no releases is a week of zeros.
    pub weeks: Vec<Week>,
    pub release_every_days: i32,
    /// The area the report is about, or the whole center when none was asked for.
    pub area_id: Option<Uuid>,
    pub today: Date,
}

impl Report {
    /// The ground of the quadrants, which is the ground of the center: blocks lie inside them.
    pub fn quadrants(&self) -> impl Iterator<Item = &AreaCoverage> {
        self.areas.iter().filter(|area| area.quadrant_id.is_none())
    }

    pub fn total_m2(&self) -> f64 {
        self.quadrants().map(|area| area.area_m2).sum()
    }

    pub fn total_km2(&self) -> f64 {
        self.total_m2() / M2_PER_KM2
    }

    /// People of the quadrants that have a figure. `None` when not one does.
    pub fn total_residents(&self) -> Option<i64> {
        let counted: Vec<i64> =
            self.quadrants().filter_map(|area| area.people.as_ref()?.residents.map(i64::from)).collect();
        (!counted.is_empty()).then(|| counted.iter().sum())
    }

    pub fn total_households(&self) -> Option<i64> {
        let counted: Vec<i64> =
            self.quadrants().filter_map(|area| area.people.as_ref()?.households.map(i64::from)).collect();
        (!counted.is_empty()).then(|| counted.iter().sum())
    }

    /// Quadrants whose people are not known, which is what a total leaves out.
    pub fn without_people(&self) -> usize {
        self.quadrants().filter(|area| area.people.as_ref().is_none_or(|people| people.residents.is_none())).count()
    }

    pub fn capsules(&self) -> i64 {
        self.weeks.iter().map(|week| week.capsules).sum()
    }

    pub fn eggs(&self) -> i64 {
        self.weeks.iter().map(|week| week.eggs).sum()
    }

    /// Capsules for each square kilometre over the weeks shown. `None` without ground.
    pub fn capsules_per_km2(&self) -> Option<f64> {
        let km2 = self.total_km2();
        (km2 > 0.0).then(|| self.capsules() as f64 / km2)
    }

    pub fn eggs_per_km2(&self) -> Option<f64> {
        let km2 = self.total_km2();
        (km2 > 0.0).then(|| self.eggs() as f64 / km2)
    }

    /// Capsules for each person who lives there. `None` where no population is known.
    pub fn capsules_per_person(&self) -> Option<f64> {
        self.total_residents().filter(|people| *people > 0).map(|people| self.capsules() as f64 / people as f64)
    }

    pub fn planned(&self) -> i32 {
        self.weeks.iter().map(|week| week.planned).sum()
    }

    pub fn released(&self) -> i32 {
        self.weeks.iter().map(|week| week.released).sum()
    }

    pub fn skipped(&self) -> i32 {
        self.weeks.iter().map(|week| week.skipped).sum()
    }

    /// The share of the whole plan that was carried out. `None` where nothing was planned.
    pub fn adherence(&self) -> Option<f64> {
        let planned = self.planned();
        (planned > 0).then(|| f64::from(self.released()) / f64::from(planned))
    }

    /// Why releases were skipped over all the weeks, biggest first.
    pub fn skips(&self) -> Vec<(Skip, i32)> {
        let mut counted: Vec<(Skip, i32)> = Skip::ALL
            .into_iter()
            .map(|skip| {
                let count =
                    self.weeks.iter().flat_map(|week| &week.skips).filter(|(one, _)| *one == skip).map(|(_, n)| n);
                (skip, count.sum())
            })
            .filter(|(_, count)| *count > 0)
            .collect();
        counted.sort_by_key(|(_, count)| -count);
        counted
    }

    /// The interval between rounds that the areas actually kept, as the middle of what each one did.
    pub fn median_interval_days(&self) -> Option<i32> {
        let mut days: Vec<i32> = self.areas.iter().filter_map(|area| area.median_interval_days).collect();
        days.sort_unstable();
        days.get(days.len() / 2).copied()
    }

    /// Quadrants with no active release point at all: ground that the programme does not touch.
    pub fn untouched(&self) -> usize {
        self.quadrants().filter(|area| area.active_release_points == 0).count()
    }
}

/// The middle of a list of days, which says more than an average when one round was very late.
pub fn median(mut days: Vec<i32>) -> Option<i32> {
    days.sort_unstable();
    days.get(days.len() / 2).copied()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use time::macros::date;

    use super::*;

    fn area(code: &str, m2: f64, points: i32) -> AreaCoverage {
        AreaCoverage {
            id: Uuid::nil(),
            code: code.to_owned(),
            quadrant_id: None,
            area_m2: m2,
            people: None,
            release_points: points,
            active_release_points: points,
            sampling_points: 0,
            active_sampling_points: 0,
            blocks: 0,
            blocks_with_release: 0,
            blocks_with_sampling: 0,
            last_release_on: None,
            median_interval_days: None,
        }
    }

    fn week(start: Date, planned: i32, released: i32, capsules: i64) -> Week {
        Week {
            week_start: start,
            epi_year: 2026,
            epi_week: 1,
            planned,
            released,
            points_reached: released,
            capsules,
            eggs: capsules * 10,
            capsules_without_eggs: 0,
            skipped: 0,
            skips: Vec::new(),
        }
    }

    fn report(areas: Vec<AreaCoverage>, weeks: Vec<Week>) -> Report {
        Report { areas, weeks, release_every_days: 7, area_id: None, today: date!(2026 - 03 - 02) }
    }

    #[test]
    fn square_kilometres_come_from_the_shape_that_was_saved() {
        let one = area("C-1", 1_500_000.0, 30);
        assert!((one.area_km2() - 1.5).abs() < 1e-9);
        assert!((one.points_per_km2().unwrap() - 20.0).abs() < 1e-9);
        // An area without ground divides by nothing.
        assert_eq!(area("C-2", 0.0, 5).points_per_km2(), None);
    }

    #[test]
    fn a_center_adds_up_its_quadrants_and_not_its_blocks() {
        let mut block = area("C-1-M1", 400_000.0, 4);
        block.quadrant_id = Some(Uuid::max());
        let whole = report(vec![area("C-1", 1_000_000.0, 10), area("C-2", 1_000_000.0, 0), block], Vec::new());
        assert!((whole.total_km2() - 2.0).abs() < 1e-9);
        assert_eq!(whole.quadrants().count(), 2);
        assert_eq!(whole.untouched(), 1, "C-2 has no release point");
    }

    #[test]
    fn people_are_added_only_where_somebody_wrote_them_down() {
        let said =
            |residents| People { residents: Some(residents), households: None, source: "Censo".into(), year: 2020 };
        let (mut one, mut two) = (area("C-1", 1_000_000.0, 10), area("C-2", 1_000_000.0, 10));
        one.people = Some(said(8000));
        let mut whole = report(vec![one.clone(), two.clone()], vec![week(date!(2026 - 02 - 23), 10, 10, 2000)]);
        assert_eq!(whole.total_residents(), Some(8000));
        assert_eq!(whole.without_people(), 1, "C-2 says nothing, and the total says so");
        assert!((whole.capsules_per_person().unwrap() - 0.25).abs() < 1e-9);
        // With nobody counted there is no rate at all, not a zero.
        two.people = None;
        whole.areas = vec![area("C-1", 1_000_000.0, 10), two];
        assert_eq!(whole.total_residents(), None);
        assert_eq!(whole.capsules_per_person(), None);
    }

    #[test]
    fn households_are_counted_apart_from_people() {
        let mut one = area("C-1", 1_000_000.0, 10);
        one.people =
            Some(People { residents: Some(8000), households: Some(2400), source: "Censo 2020".into(), year: 2020 });
        let whole = report(vec![one], Vec::new());
        assert_eq!(whole.total_households(), Some(2400));
    }

    #[test]
    fn adherence_is_what_was_done_over_what_was_planned() {
        let mut short = week(date!(2026 - 02 - 16), 20, 15, 3000);
        short.skipped = 3;
        short.skips = vec![(Skip::NoAccess, 2), (Skip::Weather, 1)];
        let quiet = week(date!(2026 - 02 - 23), 0, 0, 0);
        let whole = report(vec![area("C-1", 2_000_000.0, 20)], vec![short.clone(), quiet.clone()]);
        assert!((short.adherence().unwrap() - 0.75).abs() < 1e-9);
        assert_eq!(short.unanswered(), 2, "twenty planned, fifteen done, three skipped");
        assert_eq!(quiet.adherence(), None, "a week with no plan is not a failed week");
        assert!((whole.adherence().unwrap() - 0.75).abs() < 1e-9);
        assert_eq!(whole.skipped(), 3);
        assert_eq!(whole.skips(), vec![(Skip::NoAccess, 2), (Skip::Weather, 1)]);
    }

    #[test]
    fn density_is_over_the_whole_ground_of_the_weeks_shown() {
        let weeks = vec![week(date!(2026 - 02 - 16), 10, 10, 1000), week(date!(2026 - 02 - 23), 10, 8, 500)];
        let whole = report(vec![area("C-1", 1_500_000.0, 30)], weeks);
        assert_eq!(whole.capsules(), 1500);
        assert_eq!(whole.eggs(), 15_000);
        assert!((whole.capsules_per_km2().unwrap() - 1000.0).abs() < 1e-9);
        assert!((whole.eggs_per_km2().unwrap() - 10_000.0).abs() < 1e-9);
    }

    #[test]
    fn the_interval_kept_is_the_middle_of_what_the_areas_did() {
        let mut ones = vec![area("C-1", 1.0, 1), area("C-2", 1.0, 1), area("C-3", 1.0, 1)];
        ones[0].median_interval_days = Some(7);
        ones[1].median_interval_days = Some(21);
        ones[2].median_interval_days = Some(14);
        let whole = report(ones, Vec::new());
        assert_eq!(whole.median_interval_days(), Some(14));
        assert_eq!(median(Vec::new()), None);
    }

    #[test]
    fn weeks_since_the_last_release_are_whole_weeks_and_never_negative() {
        let mut one = area("C-1", 1.0, 1);
        let today = date!(2026 - 03 - 02);
        assert_eq!(one.weeks_since_release(today), None);
        one.last_release_on = Some(date!(2026 - 02 - 09));
        assert_eq!(one.weeks_since_release(today), Some(3));
        one.last_release_on = Some(date!(2026 - 03 - 05));
        assert_eq!(one.weeks_since_release(today), Some(0), "a release saved ahead of today is not a negative wait");
    }

    #[test]
    fn blocks_reached_is_a_share_and_needs_blocks() {
        let mut one = area("C-1", 1.0, 1);
        assert_eq!(one.blocks_reached(), None);
        (one.blocks, one.blocks_with_release, one.blocks_with_sampling) = (8, 6, 2);
        assert!((one.blocks_reached().unwrap() - 0.75).abs() < 1e-9);
        assert!((one.blocks_sampled().unwrap() - 0.25).abs() < 1e-9);
    }

    #[test]
    fn people_need_a_source_and_a_year() {
        let good = People { residents: Some(8000), households: None, source: "Censo".into(), year: 2020 };
        assert!(good.is_valid());
        assert!(!People { source: " ".into(), ..good.clone() }.is_valid());
        assert!(!People { year: 1800, ..good.clone() }.is_valid());
        assert!(!People { residents: None, households: None, ..good.clone() }.is_valid(), "a figure of nothing");
        assert!(!People { residents: Some(-1), ..good.clone() }.is_valid());
        assert!(NewPeople { people: None }.is_valid(), "an area may say nothing about its people");
        assert!(!NewPeople { people: Some(People { year: 3000, ..good }) }.is_valid());
    }
}
