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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    pub id: Uuid,
    pub code: String,
    pub quadrant_code: String,
    pub bag_code: Option<String>,
    pub stage: Stage,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prevalence {
    pub quadrants: Vec<QuadrantPrevalence>,
    /// The last twelve weeks, oldest first.
    pub trend: Vec<(Date, Tested)>,
}

#[cfg(test)]
mod tests {
    use super::*;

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
