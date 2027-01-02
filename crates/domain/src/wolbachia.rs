//! Mosquitoes tested with PCR for Wolbachia, one by one, and for dengue, the whole sample. And what that says about
//! each quadrant.

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

pub const MAX_IN_SAMPLE: i32 = 1000;
/// Results saved, or samples sent, at once.
pub const MAX_SAMPLES: usize = 500;
/// Files kept with a shipment.
pub const MAX_PAPERS: usize = 20;
/// Periods that can be asked for, in weeks.
pub const PERIODS: [u8; 3] = [4, 12, 52];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Larva,
    Adult,
}

impl Stage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Larva => "larva",
            Self::Adult => "adult",
        }
    }
}

/// What the PCR said about dengue in a sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dengue {
    Negative,
    /// Without knowing the serotype.
    Positive,
    Denv1,
    Denv2,
    Denv3,
    Denv4,
    /// It has to be tested again.
    Invalid,
}

impl Dengue {
    pub const ALL: [Self; 7] =
        [Self::Negative, Self::Positive, Self::Denv1, Self::Denv2, Self::Denv3, Self::Denv4, Self::Invalid];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Negative => "negative",
            Self::Positive => "positive",
            Self::Denv1 => "denv1",
            Self::Denv2 => "denv2",
            Self::Denv3 => "denv3",
            Self::Denv4 => "denv4",
            Self::Invalid => "invalid",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|one| one.as_str() == text)
    }

    pub fn is_positive(self) -> bool {
        !matches!(self, Self::Negative | Self::Invalid)
    }
}

/// Where the mosquitoes came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Raised from the eggs of this bag. Its point says the quadrant.
    Bag(String),
    Quadrant(Uuid),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewSample {
    pub center_id: Uuid,
    pub source: Source,
    pub stage: Stage,
    pub collected_on: Date,
    pub quantity: i32,
    /// Where they were taken. Without it, the bag and the stage say it.
    #[serde(default)]
    pub method: Option<Method>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    pub id: Uuid,
    pub code: String,
    pub quadrant_code: String,
    pub bag_code: Option<String>,
    pub stage: Stage,
    pub method: Method,
    pub collected_on: Date,
    pub quantity: i32,
    pub tested: Tested,
    /// How many times it was tested. More than one means that some were invalid.
    pub attempts: i32,
    /// The last thing that was known about dengue.
    pub dengue: Option<Dengue>,
    /// The shipment it is in while the laboratory has not answered.
    pub shipment: Option<(Uuid, String)>,
}

impl Sample {
    /// Mosquitoes without a valid result.
    pub fn pending(&self) -> i32 {
        self.quantity - i32::try_from(self.tested.total()).unwrap_or(0)
    }

    pub fn knows_dengue(&self) -> bool {
        self.dengue.is_some_and(|dengue| dengue != Dengue::Invalid)
    }

    /// Whether there is something left to look for.
    pub fn can_test(&self) -> bool {
        self.pending() > 0 || !self.knows_dengue()
    }

    pub fn state(&self) -> SampleState {
        match (self.pending(), &self.shipment) {
            // One that is done can travel again for dengue.
            (_, Some(_)) => SampleState::Sent,
            (0, _) => SampleState::Done,
            _ if self.attempts > 0 => SampleState::Repeat,
            _ => SampleState::New,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleState {
    New,
    Sent,
    /// Some were invalid and have to be tested again.
    Repeat,
    Done,
}

/// What the forms offer to choose from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampleChoices {
    pub quadrants: Vec<(Uuid, String)>,
    /// Laboratories used before.
    pub laboratories: Vec<String>,
}

/// The highest Ct, in hundredths as all of them.
pub const MAX_CT: i32 = 6000;

/// What the PCR found. Without mosquitoes, it only looked for dengue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    /// Mosquitoes with Wolbachia, without it, and without a valid result.
    pub positive: i32,
    pub negative: i32,
    pub invalid: i32,
    /// The lowest one of the positives.
    pub ct: Option<i32>,
    pub dengue: Option<Dengue>,
    pub dengue_ct: Option<i32>,
}

impl Found {
    pub fn mosquitoes(self) -> i32 {
        self.positive + self.negative + self.invalid
    }

    /// Every mosquito without a result has to be in the answer, or none when it only speaks of dengue.
    pub fn fits(self, pending: i32) -> bool {
        let parts = [self.positive, self.negative, self.invalid];
        let is_ct = |ct: Option<i32>, is_positive| ct.is_none_or(|ct| is_positive && (1..=MAX_CT).contains(&ct));
        parts.iter().all(|n| (0..=MAX_IN_SAMPLE).contains(n))
            && if self.mosquitoes() == 0 { self.dengue.is_some() } else { self.mosquitoes() == pending }
            && is_ct(self.ct, self.positive > 0)
            && is_ct(self.dengue_ct, self.dengue.is_some_and(Dengue::is_positive))
    }
}

/// What a laboratory, or this one, said of a sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    #[serde(flatten)]
    pub found: Found,
    pub tested_on: Date,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleStep {
    Added,
    Sent {
        shipment_id: Uuid,
        code: String,
        laboratory: String,
    },
    /// Of a shipment that was voided later.
    NotSent {
        shipment_id: Uuid,
        code: String,
        reason: String,
    },
    Tested(Answer),
    /// A result that was undone.
    Undone {
        reason: String,
    },
    Voided {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampleMoment {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub person_name: String,
    pub step: SampleStep,
}

/// A sample with everything that happened to it, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampleDetail {
    pub sample: Sample,
    pub is_void: bool,
    /// The last result can be undone, unless what was left already travelled again.
    pub can_undo: bool,
    pub story: Vec<SampleMoment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipmentState {
    OnTheWay,
    /// The laboratory has it.
    Received,
    /// Every sample has an answer.
    Done,
    Voided,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shipment {
    pub id: Uuid,
    pub code: String,
    pub laboratory: String,
    pub tracking: Option<String>,
    pub sent_on: Date,
    pub received_on: Option<Date>,
    pub samples: i64,
    pub answered: i64,
    /// It was also sent to look for dengue.
    pub asks_dengue: bool,
    pub is_void: bool,
}

impl Shipment {
    pub fn state(&self) -> ShipmentState {
        if self.is_void {
            ShipmentState::Voided
        } else if self.answered == self.samples {
            ShipmentState::Done
        } else if self.received_on.is_some() || self.answered > 0 {
            ShipmentState::Received
        } else {
            ShipmentState::OnTheWay
        }
    }
}

/// A sample inside a shipment, with what was answered for it there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub sample: Sample,
    pub answer: Option<Answer>,
}

impl Sent {
    /// How many mosquitoes travelled.
    pub fn mosquitoes(&self) -> i32 {
        let tested = self.answer.map_or_else(|| self.sample.pending(), |answer| answer.found.mosquitoes());
        // Dengue is looked for in all of them.
        if tested > 0 { tested } else { self.sample.quantity }
    }
}

/// The receipt of the courier, or what the laboratory signed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paper {
    pub id: Uuid,
    pub name: String,
    pub is_pdf: bool,
    pub added_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub added_at: OffsetDateTime,
}

/// Who did something, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct By {
    pub name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipmentDetail {
    pub shipment: Shipment,
    pub center_name: String,
    pub made: By,
    pub received: Option<By>,
    /// With its reason.
    pub voided: Option<(By, String)>,
    pub samples: Vec<Sent>,
    pub papers: Vec<Paper>,
}

/// The day it reached the laboratory, or nothing when that was a mistake.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Arrival {
    pub received_on: Option<Date>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewShipment {
    pub center_id: Uuid,
    pub sample_ids: Vec<Uuid>,
    pub laboratory: String,
    pub tracking: String,
    pub sent_on: Date,
    #[serde(default)]
    pub asks_dengue: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTest {
    pub sample_id: Uuid,
    #[serde(flatten)]
    pub found: Found,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewTests {
    pub tests: Vec<NewTest>,
    pub tested_on: Date,
}

/// Mosquitoes with a valid result.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tested {
    pub positive: i64,
    pub negative: i64,
}

impl Tested {
    pub fn total(self) -> i64 {
        self.positive + self.negative
    }

    /// Percentage with Wolbachia. Nothing without results, which is not the same as zero.
    pub fn prevalence(self) -> Option<f64> {
        (self.total() > 0).then(|| self.positive as f64 * 100.0 / self.total() as f64)
    }

    /// Where the real percentage probably is, by the method of Wilson at 95 %.
    pub fn interval(self) -> Option<(f64, f64)> {
        const Z: f64 = 1.959_964;
        let (n, share) = (self.total() as f64, self.prevalence()? / 100.0);
        let scale = 1.0 + Z * Z / n;
        let middle = (share + Z * Z / (2.0 * n)) / scale;
        let half = Z / scale * (share * (1.0 - share) / n + Z * Z / (4.0 * n * n)).sqrt();
        Some(((middle - half).max(0.0) * 100.0, (middle + half).min(1.0) * 100.0))
    }
}

impl std::ops::Add for Tested {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self { positive: self.positive + other.positive, negative: self.negative + other.negative }
    }
}

/// Samples where dengue was looked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DengueSamples {
    pub positive: i64,
    pub tested: i64,
}

impl std::ops::Add for DengueSamples {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self { positive: self.positive + other.positive, tested: self.tested + other.tested }
    }
}

/// Where the mosquitoes of a sample were taken, which says how much its percentage is worth. Eggs raised from an
/// ovitrap bag are the weakest of the three: the mosquitoes are siblings, so they resemble each other more than a
/// handful caught apart would.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Raised from the eggs of an ovitrap bag.
    RearedEggs,
    /// Caught already grown, in a trap.
    TrappedAdults,
    /// Taken as larvae from the water where they were born.
    HabitatLarvae,
}

impl Method {
    pub const ALL: [Self; 3] = [Self::RearedEggs, Self::TrappedAdults, Self::HabitatLarvae];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::RearedEggs => "reared_eggs",
            Self::TrappedAdults => "trapped_adults",
            Self::HabitatLarvae => "habitat_larvae",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|one| one.as_str() == text)
    }
}

/// What an organization asks of a quadrant before saying that Wolbachia took hold there. Every number is its own
/// choice: these are only the values that published programmes used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// Percentage of mosquitoes with Wolbachia from which the quadrant counts as above.
    pub threshold: i32,
    /// Measurements in a row above it before releases can stop.
    pub periods: i32,
    /// Mosquitoes a week needs before its percentage says anything.
    pub sample_size: i32,
    /// Weeks after which the last measurement of a quadrant is old.
    pub stale_weeks: i32,
}

impl Default for Rule {
    fn default() -> Self {
        Self { threshold: 60, periods: 3, sample_size: 22, stale_weeks: 8 }
    }
}

impl Rule {
    pub fn is_valid(self) -> bool {
        (1..=100).contains(&self.threshold)
            && (1..=12).contains(&self.periods)
            && (1..=1000).contains(&self.sample_size)
            && (1..=52).contains(&self.stale_weeks)
    }
}

/// Where a quadrant stands against the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// No mosquito of this quadrant was tested in the period.
    NotMeasured,
    /// Tested, but never enough of them in one week to say a percentage.
    TooFew,
    Below,
    /// Above the threshold, but not yet for as many weeks as the rule asks.
    Above,
    /// Above for the weeks the rule asks: the supervisor can decide to stop releasing.
    Ready,
    /// It reached the rule before and its last measurement is below the threshold again.
    Fallen,
}

/// What the weeks of one quadrant say, with the dates behind the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Establishment {
    pub standing: Standing,
    /// The last week with mosquitoes tested, however few.
    pub last_measured: Option<Date>,
    /// The first week of the weeks in a row that are above now.
    pub started_on: Option<Date>,
    /// The week where it first met the whole rule.
    pub established_on: Option<Date>,
    /// Weeks in a row above the threshold, counting back from the last one with enough mosquitoes.
    pub weeks_above: i32,
    /// What was tested on the last week that has mosquitoes, so the situation can be read on its own.
    pub last: Tested,
}

impl Establishment {
    /// `weeks` are the weeks of one quadrant, oldest first, each with what was tested that week.
    pub fn of(weeks: &[(Date, Tested)], rule: Rule) -> Self {
        let mut found = Self {
            standing: Standing::NotMeasured,
            last_measured: weeks.iter().filter(|(_, t)| t.total() > 0).map(|(week, _)| *week).next_back(),
            started_on: None,
            established_on: None,
            weeks_above: 0,
            last: weeks.iter().rev().map(|(_, tested)| *tested).find(|tested| tested.total() > 0).unwrap_or_default(),
        };
        let enough: Vec<(Date, bool)> = weeks
            .iter()
            .filter(|(_, tested)| tested.total() >= i64::from(rule.sample_size))
            .map(|(week, tested)| (*week, tested.prevalence().is_some_and(|share| share >= f64::from(rule.threshold))))
            .collect();
        // The week where a run of the length the rule asks was first complete.
        let mut run = 0;
        for (week, above) in &enough {
            run = if *above { run + 1 } else { 0 };
            if run == rule.periods && found.established_on.is_none() {
                found.established_on = Some(*week);
            }
        }
        let last_above: Vec<&(Date, bool)> = enough.iter().rev().take_while(|(_, above)| *above).collect();
        found.weeks_above = i32::try_from(last_above.len()).unwrap_or(i32::MAX);
        found.started_on = last_above.last().map(|(week, _)| *week);
        found.standing = if found.last_measured.is_none() {
            Standing::NotMeasured
        } else if enough.is_empty() {
            Standing::TooFew
        } else if found.weeks_above >= rule.periods {
            Standing::Ready
        } else if found.established_on.is_some() && found.weeks_above == 0 {
            Standing::Fallen
        } else if found.weeks_above > 0 {
            Standing::Above
        } else {
            Standing::Below
        };
        found
    }

    /// Weeks since the last measurement, counting from the last week on screen.
    pub fn weeks_since(&self, last_week: Date) -> Option<i32> {
        let measured = self.last_measured?;
        Some(i32::try_from((last_week - measured).whole_days() / 7).unwrap_or(0).max(0))
    }

    /// Whether nobody has measured this quadrant for longer than the rule allows.
    pub fn is_stale(&self, last_week: Date, rule: Rule) -> bool {
        self.weeks_since(last_week).is_some_and(|weeks| weeks > rule.stale_weeks)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuadrantPrevalence {
    pub id: Uuid,
    pub code: String,
    pub tested: Tested,
    pub dengue: DengueSamples,
    /// Mosquitoes sampled and still without a valid result.
    pub pending: i64,
    /// Mosquitoes released there in the same period.
    pub released: i64,
    /// Where it stands against the rule of the organization.
    pub establishment: Establishment,
    /// How the mosquitoes behind these numbers were taken, each with how many of them.
    pub methods: Vec<(Method, i64)>,
}

impl QuadrantPrevalence {
    /// Whether every mosquito behind the number was raised from the eggs of an ovitrap.
    pub fn only_reared_eggs(&self) -> bool {
        !self.methods.is_empty() && self.methods.iter().all(|(method, _)| *method == Method::RearedEggs)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prevalence {
    pub quadrants: Vec<QuadrantPrevalence>,
    /// The last twelve weeks, oldest first.
    pub trend: Vec<(Date, Tested)>,
    /// What this organization asks before calling a quadrant established.
    pub rule: Rule,
    /// What this organization calls a heat spell, and for how long a measurement is read in its light.
    pub heat_rule: crate::heat::HeatRule,
    /// The heat spells of this center that still watch a week on screen, oldest first.
    pub heat: Vec<crate::heat::HeatSpell>,
    /// The last week of the period on screen, to say how old each measurement is.
    pub last_week: Date,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Weeks of one quadrant, oldest first, each one as (mosquitoes, of them with Wolbachia).
    fn weeks(each: &[(i64, i64)]) -> Vec<(Date, Tested)> {
        let monday = time::Date::from_calendar_date(2026, time::Month::January, 5).unwrap();
        each.iter()
            .enumerate()
            .map(|(n, (total, positive))| {
                (monday + time::Duration::weeks(n as i64), Tested { positive: *positive, negative: total - positive })
            })
            .collect()
    }

    #[test]
    fn a_percentage_of_four_mosquitoes_is_not_a_percentage() {
        let rule = Rule::default();
        assert_eq!(Establishment::of(&[], rule).standing, Standing::NotMeasured);
        // Four mosquitoes, all of them with Wolbachia, is still not enough to say anything.
        let few = Establishment::of(&weeks(&[(4, 4), (3, 3)]), rule);
        assert_eq!((few.standing, few.weeks_above), (Standing::TooFew, 0));
        assert!(few.last_measured.is_some());
        // A week without a single mosquito does not count as a measurement.
        assert_eq!(Establishment::of(&weeks(&[(0, 0)]), rule).standing, Standing::NotMeasured);
    }

    #[test]
    fn three_weeks_in_a_row_above_the_threshold_are_ready_to_stop() {
        let rule = Rule::default();
        let below = Establishment::of(&weeks(&[(30, 10), (30, 12)]), rule);
        assert_eq!((below.standing, below.weeks_above), (Standing::Below, 0));
        let climbing = Establishment::of(&weeks(&[(30, 10), (30, 20), (30, 25)]), rule);
        assert_eq!((climbing.standing, climbing.weeks_above), (Standing::Above, 2));
        assert_eq!(climbing.started_on, Some(weeks(&[(0, 0); 2])[1].0));
        let ready = Establishment::of(&weeks(&[(30, 10), (30, 20), (30, 25), (30, 30)]), rule);
        assert_eq!((ready.standing, ready.weeks_above), (Standing::Ready, 3));
        assert_eq!((ready.started_on, ready.established_on), (Some(weeks(&[(0, 0); 2])[1].0), ready.last_measured));
        // Exactly at the threshold counts as above, and a week with few mosquitoes does not break the run.
        let exact = Establishment::of(&weeks(&[(10, 6), (50, 30), (50, 30), (50, 30)]), rule);
        assert_eq!((exact.standing, exact.weeks_above), (Standing::Ready, 3));
    }

    #[test]
    fn what_was_established_can_be_lost() {
        let rule = Rule::default();
        let fallen = Establishment::of(&weeks(&[(30, 20), (30, 20), (30, 20), (30, 3)]), rule);
        assert_eq!((fallen.standing, fallen.weeks_above), (Standing::Fallen, 0));
        assert_eq!(fallen.established_on, Some(weeks(&[(0, 0); 3])[2].0));
        assert_eq!(fallen.last_measured, Some(weeks(&[(0, 0); 4])[3].0));
        // Falling and climbing again is not a fall any more.
        let again = Establishment::of(&weeks(&[(30, 20), (30, 20), (30, 20), (30, 3), (30, 25)]), rule);
        assert_eq!((again.standing, again.weeks_above), (Standing::Above, 1));
    }

    #[test]
    fn each_organization_sets_its_own_rule() {
        let townsville = Rule { threshold: 50, periods: 1, sample_size: 10, ..Rule::default() };
        let half = Establishment::of(&weeks(&[(20, 10)]), townsville);
        assert_eq!((half.standing, half.weeks_above), (Standing::Ready, 1));
        assert_eq!(Establishment::of(&weeks(&[(20, 10)]), Rule::default()).standing, Standing::TooFew);
        assert!(Rule::default().is_valid());
        for wrong in [
            Rule { threshold: 0, ..Rule::default() },
            Rule { threshold: 101, ..Rule::default() },
            Rule { periods: 0, ..Rule::default() },
            Rule { sample_size: 0, ..Rule::default() },
            Rule { stale_weeks: 53, ..Rule::default() },
        ] {
            assert!(!wrong.is_valid(), "{wrong:?}");
        }
    }

    #[test]
    fn a_quadrant_nobody_measures_for_weeks_is_old_news() {
        let rule = Rule { stale_weeks: 4, ..Rule::default() };
        let found = Establishment::of(&weeks(&[(30, 20)]), rule);
        let first = found.last_measured.unwrap();
        assert_eq!(found.weeks_since(first + time::Duration::weeks(4)), Some(4));
        assert!(!found.is_stale(first + time::Duration::weeks(4), rule));
        assert!(found.is_stale(first + time::Duration::weeks(5), rule));
        assert!(!Establishment::of(&[], rule).is_stale(first, rule));
    }

    #[test]
    fn reared_eggs_alone_are_worth_a_warning() {
        let quadrant = |methods: Vec<(Method, i64)>| QuadrantPrevalence {
            id: Uuid::nil(),
            code: "C1".to_owned(),
            tested: Tested::default(),
            dengue: DengueSamples::default(),
            pending: 0,
            released: 0,
            establishment: Establishment::of(&[], Rule::default()),
            methods,
        };
        assert!(quadrant(vec![(Method::RearedEggs, 30)]).only_reared_eggs());
        assert!(!quadrant(vec![(Method::RearedEggs, 30), (Method::TrappedAdults, 2)]).only_reared_eggs());
        assert!(!quadrant(vec![]).only_reared_eggs());
        assert_eq!(Method::parse("trapped_adults"), Some(Method::TrappedAdults));
    }

    #[test]
    fn few_mosquitoes_say_little() {
        assert_eq!((Tested::default().prevalence(), Tested::default().interval()), (None, None));
        // Reference values of the Wilson interval: 8 of 10, and 0 of 10.
        let (low, high) = Tested { positive: 8, negative: 2 }.interval().unwrap_or_default();
        assert!((low - 49.02).abs() < 0.01 && (high - 94.33).abs() < 0.01, "{low} {high}");
        let (low, high) = Tested { positive: 0, negative: 10 }.interval().unwrap_or_default();
        assert!(low.abs() < 0.01 && (high - 27.75).abs() < 0.01, "{low} {high}");
    }

    #[test]
    fn a_result_covers_every_pending_mosquito() {
        let test = |positive, negative, invalid| Found { positive, negative, invalid, ..Found::default() };
        assert!(test(3, 1, 1).fits(5));
        assert!(!test(3, 1, 0).fits(5) && !test(6, -1, 0).fits(5) && !test(0, 0, 0).fits(0));
    }

    #[test]
    fn dengue_can_come_alone_and_only_positives_have_a_ct() {
        let dengue = |dengue, dengue_ct| Found { dengue: Some(dengue), dengue_ct, ..Found::default() };
        assert!(dengue(Dengue::Negative, None).fits(5) && dengue(Dengue::Denv2, Some(3010)).fits(0));
        assert!(!dengue(Dengue::Negative, Some(3010)).fits(5) && !dengue(Dengue::Invalid, Some(3010)).fits(5));
        assert!(!dengue(Dengue::Positive, Some(0)).fits(5) && !dengue(Dengue::Positive, Some(6001)).fits(5));
        let wolbachia = |positive, ct| Found { positive, negative: 5 - positive, ct, ..Found::default() };
        assert!(wolbachia(1, Some(2450)).fits(5) && !wolbachia(0, Some(2450)).fits(5));
        assert!(!wolbachia(1, None).fits(0));
        assert_eq!(Dengue::parse("denv3"), Some(Dengue::Denv3));
    }
}
