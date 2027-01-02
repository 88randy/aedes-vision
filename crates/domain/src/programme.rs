//! The whole programme on one page: every quadrant of a center with the indicators the other screens show.
//!
//! Nothing here is new arithmetic. Each figure is the one its own screen already computes, put side by side so
//! that a health authority can read coverage, establishment, the mosquitoes and dengue without opening five
//! screens. Where a figure is missing it stays missing: a quadrant with no measurement is not a quadrant at zero.

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{coverage::People, monitoring::Phase, wolbachia::Standing, wolbachia::Tested};

/// Weeks a programme report can look back at.
pub const MAX_WEEKS: i64 = 260;
const M2_PER_KM2: f64 = 1_000_000.0;

/// One quadrant over the period asked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuadrantLine {
    pub id: Uuid,
    pub code: String,
    pub area_m2: f64,
    pub people: Option<People>,
    /// True for a quadrant kept as comparison, which receives no releases.
    pub is_control: bool,

    /// Coverage: release points active today, blocks drawn, and blocks that hold one.
    pub release_points: i32,
    pub blocks: i32,
    pub blocks_with_release: i32,
    /// Releases planned and made inside the period.
    pub planned: i32,
    pub released: i32,
    pub last_release_on: Option<Date>,

    /// Wolbachia: mosquitoes tested in the period, where the quadrant stands, and when it was last measured.
    pub tested: Tested,
    pub pending: i64,
    pub standing: Standing,
    pub last_measured: Option<Date>,

    /// Ovitraps read in the period, how many held eggs, and the eggs counted in them.
    pub traps_read: i64,
    pub traps_positive: i64,
    pub eggs: i64,

    /// Monitoring: the phase of the quadrant, its active sampling points and those read late.
    pub phase: Phase,
    pub sampling_points: i32,
    pub stale_points: i32,
    pub points_read: i32,

    /// Dengue cases of the period, where the organization captures them for this quadrant.
    pub dengue_cases: Option<i32>,
}

impl QuadrantLine {
    pub fn area_km2(&self) -> f64 {
        self.area_m2 / M2_PER_KM2
    }

    /// Release points for each square kilometre. `None` where there is no ground to divide by.
    pub fn points_per_km2(&self) -> Option<f64> {
        self.per_km2(f64::from(self.release_points))
    }

    /// Sampling points for each square kilometre, which is how trap density is published.
    pub fn traps_per_km2(&self) -> Option<f64> {
        self.per_km2(f64::from(self.sampling_points))
    }

    /// The share of blocks that hold an active release point, from 0 to 1. `None` without blocks.
    pub fn blocks_reached(&self) -> Option<f64> {
        (self.blocks > 0).then(|| f64::from(self.blocks_with_release) / f64::from(self.blocks))
    }

    /// The share of the plan that was carried out in the period. `None` where nothing was planned.
    pub fn adherence(&self) -> Option<f64> {
        (self.planned > 0).then(|| f64::from(self.released) / f64::from(self.planned))
    }

    /// The share of active points that were read at least once in the period.
    pub fn read_coverage(&self) -> Option<f64> {
        (self.sampling_points > 0).then(|| f64::from(self.points_read) / f64::from(self.sampling_points))
    }

    /// Ovitrap positivity: the share of read traps that held eggs, from 0 to 1.
    pub fn positivity(&self) -> Option<f64> {
        (self.traps_read > 0).then(|| self.traps_positive as f64 / self.traps_read as f64)
    }

    /// Eggs for each positive trap, as the ovitrap guides report it.
    pub fn eggs_per_positive_trap(&self) -> Option<f64> {
        (self.traps_positive > 0).then(|| self.eggs as f64 / self.traps_positive as f64)
    }

    /// Dengue cases for each 100,000 residents of the quadrant, where both are known.
    pub fn dengue_rate(&self) -> Option<f64> {
        let residents = self.people.as_ref()?.residents.filter(|people| *people > 0)?;
        Some(f64::from(self.dengue_cases?) * 100_000.0 / f64::from(residents))
    }

    /// Whether anything at all was saved about this quadrant in the period.
    pub fn has_work(&self) -> bool {
        self.released > 0 || self.tested.total() > 0 || self.traps_read > 0 || self.points_read > 0
    }

    fn per_km2(&self, count: f64) -> Option<f64> {
        let km2 = self.area_km2();
        (km2 > 0.0).then(|| count / km2)
    }
}

/// One area and one week, which is the grain of the export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AreaWeek {
    pub area_id: Uuid,
    pub code: String,
    pub week_start: Date,
    pub epi_year: i16,
    pub epi_week: i16,
    pub planned: i32,
    pub released: i32,
    pub capsules: i64,
    pub points_read: i32,
    pub traps_read: i64,
    pub traps_positive: i64,
    pub eggs: i64,
    pub tested: Tested,
    pub dengue_cases: Option<i32>,
}

/// The programme of a center between two days.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Programme {
    pub center_name: String,
    pub from: Date,
    pub to: Date,
    /// Every quadrant of the center, those with no work included.
    pub lines: Vec<QuadrantLine>,
    /// The moment the figures were read, which is what a printed report is answerable for.
    pub cut_off: OffsetDateTime,
    /// What the organization asks before saying a quadrant is established, to explain the column.
    pub threshold: i32,
    pub periods: i32,
    pub sample_size: i32,
}

impl Programme {
    /// The ground of the center: the quadrants are what it is made of.
    pub fn total_km2(&self) -> f64 {
        self.lines.iter().map(QuadrantLine::area_km2).sum()
    }

    pub fn residents(&self) -> Option<i32> {
        let counted: Vec<i32> = self.lines.iter().filter_map(|line| line.people.as_ref()?.residents).collect();
        (!counted.is_empty()).then(|| counted.iter().sum())
    }

    /// Mosquitoes of the whole center, which is the only honest way to add prevalence up.
    pub fn tested(&self) -> Tested {
        self.lines.iter().fold(Tested::default(), |sum, line| sum + line.tested)
    }

    pub fn established(&self) -> usize {
        self.lines.iter().filter(|line| line.standing == Standing::Ready).count()
    }

    /// Quadrants with nothing saved in the period, which a report must show rather than hide.
    pub fn quiet(&self) -> usize {
        self.lines.iter().filter(|line| !line.has_work()).count()
    }

    pub fn released(&self) -> i32 {
        self.lines.iter().map(|line| line.released).sum()
    }

    pub fn planned(&self) -> i32 {
        self.lines.iter().map(|line| line.planned).sum()
    }

    /// The share of the whole plan that was carried out in the period.
    pub fn adherence(&self) -> Option<f64> {
        let planned = self.planned();
        (planned > 0).then(|| f64::from(self.released()) / f64::from(planned))
    }

    /// Ovitrap positivity over every trap read in the center.
    pub fn positivity(&self) -> Option<f64> {
        let read: i64 = self.lines.iter().map(|line| line.traps_read).sum();
        let positive: i64 = self.lines.iter().map(|line| line.traps_positive).sum();
        (read > 0).then(|| positive as f64 / read as f64)
    }

    /// Dengue cases of the period, or nothing where no quadrant has them.
    pub fn dengue_cases(&self) -> Option<i32> {
        let counted: Vec<i32> = self.lines.iter().filter_map(|line| line.dengue_cases).collect();
        (!counted.is_empty()).then(|| counted.iter().sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::{date, datetime};

    fn line(code: &str) -> QuadrantLine {
        QuadrantLine {
            id: Uuid::nil(),
            code: code.to_owned(),
            area_m2: 2_000_000.0,
            people: None,
            is_control: false,
            release_points: 40,
            blocks: 20,
            blocks_with_release: 15,
            planned: 10,
            released: 8,
            last_release_on: Some(date!(2026 - 11 - 02)),
            tested: Tested { positive: 30, negative: 10 },
            pending: 0,
            standing: Standing::Above,
            last_measured: Some(date!(2026 - 11 - 02)),
            traps_read: 50,
            traps_positive: 20,
            eggs: 400,
            phase: Phase::Releasing,
            sampling_points: 60,
            stale_points: 4,
            points_read: 45,
            dengue_cases: None,
        }
    }

    fn programme(lines: Vec<QuadrantLine>) -> Programme {
        Programme {
            center_name: "Centro Norte".to_owned(),
            from: date!(2026 - 09 - 01),
            to: date!(2026 - 11 - 30),
            lines,
            cut_off: datetime!(2026-12-01 10:00 UTC),
            threshold: 60,
            periods: 3,
            sample_size: 22,
        }
    }

    #[test]
    fn each_figure_is_divided_by_what_it_belongs_to() {
        let one = line("C-1");
        assert_eq!(one.area_km2(), 2.0);
        assert_eq!(one.points_per_km2(), Some(20.0));
        assert_eq!(one.traps_per_km2(), Some(30.0));
        assert_eq!(one.blocks_reached(), Some(0.75));
        assert_eq!(one.adherence(), Some(0.8));
        assert_eq!(one.read_coverage(), Some(0.75));
        assert_eq!(one.positivity(), Some(0.4));
        assert_eq!(one.eggs_per_positive_trap(), Some(20.0));
    }

    #[test]
    fn nothing_is_divided_by_nothing() {
        let mut empty = line("C-2");
        (empty.area_m2, empty.blocks, empty.planned, empty.sampling_points, empty.traps_read, empty.traps_positive) =
            (0.0, 0, 0, 0, 0, 0);
        assert_eq!(empty.points_per_km2(), None);
        assert_eq!(empty.traps_per_km2(), None);
        assert_eq!(empty.blocks_reached(), None);
        assert_eq!(empty.adherence(), None);
        assert_eq!(empty.read_coverage(), None);
        assert_eq!(empty.positivity(), None);
        assert_eq!(empty.eggs_per_positive_trap(), None);
        assert_eq!(empty.dengue_rate(), None);
    }

    #[test]
    fn a_quadrant_with_nothing_saved_is_named_as_such() {
        let mut quiet = line("C-3");
        (quiet.released, quiet.traps_read, quiet.points_read) = (0, 0, 0);
        quiet.tested = Tested::default();
        assert!(!quiet.has_work());
        assert!(line("C-1").has_work());
        assert_eq!(programme(vec![line("C-1"), quiet]).quiet(), 1);
    }

    #[test]
    fn the_rate_of_dengue_needs_both_the_cases_and_the_people() {
        let mut one = line("C-1");
        one.dengue_cases = Some(7);
        assert_eq!(one.dengue_rate(), None, "without residents there is a count, not a rate");
        one.people = Some(People { residents: Some(14_000), households: None, source: "Censo".to_owned(), year: 2020 });
        assert_eq!(one.dengue_rate(), Some(50.0));
        one.dengue_cases = None;
        assert_eq!(one.dengue_rate(), None);
    }

    #[test]
    fn the_center_adds_up_what_can_be_added_up() {
        let (mut one, mut two) = (line("C-1"), line("C-2"));
        one.dengue_cases = Some(4);
        two.tested = Tested { positive: 10, negative: 30 };
        two.standing = Standing::Ready;
        two.dengue_cases = None;
        let all = programme(vec![one, two]);
        assert_eq!(all.total_km2(), 4.0);
        assert_eq!(all.tested(), Tested { positive: 40, negative: 40 });
        assert_eq!(all.tested().prevalence(), Some(50.0));
        assert_eq!(all.established(), 1);
        assert_eq!(all.adherence(), Some(0.8));
        assert_eq!(all.positivity(), Some(0.4));
        assert_eq!(all.dengue_cases(), Some(4), "the quadrants that have cases, not zero for the ones that do not");
        assert_eq!(all.residents(), None);
    }
}
