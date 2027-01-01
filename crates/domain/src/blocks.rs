//! Ovitrap indicators counted by block, the unit a Mexican programme reports on.
//!
//! CENAPRECE's *Guía metodológica para la vigilancia entomológica con ovitrampas* (2nd ed., 2020) counts four
//! ovitraps in each inhabited block, reads them every seven days, and reports the index of positivity and the
//! eggs per ovitrap, per reviewed block and per positive block. The formulas here are the guide's, denominators
//! included; the app supplies the arithmetic and never the cut-offs, which the guide ties to case data this app
//! does not hold.
//!
//! A block nobody reviewed in a week is absent from that week, never a zero: an unvisited block would otherwise
//! drag every average down and make a week of no work look like a week of no eggs.

use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

/// Weeks a report can look back at.
pub const MAX_WEEKS: i64 = 520;
/// Ovitraps the guide installs in each inhabited block.
pub const TRAPS_PER_BLOCK: i64 = 4;

/// What one block left in one week.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockWeek {
    pub id: Uuid,
    pub code: String,
    /// The quadrant that holds the block, when it has one.
    pub quadrant_code: Option<String>,
    /// Ovitraps of the block that somebody reviewed this week. An ovitrap counts once, however many visits it had.
    pub reviewed: i64,
    /// Of those, the ones that came back with eggs.
    pub positive: i64,
    /// Eggs counted in the laboratory from this block's ovitraps this week.
    pub eggs: i64,
    /// Ovitraps the block holds today, whether or not they were read.
    pub traps: i64,
}

impl BlockWeek {
    /// A block is reviewed when at least one of its ovitraps was read, and positive when at least one had eggs.
    pub fn is_positive(&self) -> bool {
        self.positive > 0
    }

    /// Index of positivity of this block alone, from 0 to 1.
    pub fn positivity(&self) -> Option<f64> {
        (self.reviewed > 0).then(|| self.positive as f64 / self.reviewed as f64)
    }

    /// Eggs for each ovitrap of the block that came back positive, the guide's PHO read block by block.
    pub fn eggs_per_positive_trap(&self) -> Option<f64> {
        (self.positive > 0).then(|| self.eggs as f64 / self.positive as f64)
    }

    /// How many of the four ovitraps the guide asks for are missing, as a figure the screen can show.
    pub fn traps_short(&self) -> i64 {
        (TRAPS_PER_BLOCK - self.traps).max(0)
    }
}

/// The indicators of one week, over every block that was reviewed in it.
///
/// The figures of a week are the guide's: `positivity` is IPO, `eggs_per_positive_trap` is PHO,
/// `eggs_per_reviewed_block` is PHMR, `eggs_per_positive_block` is PHMP, and `positive_blocks` is the share
/// of reviewed blocks that had eggs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Indicators {
    pub week_start: Date,
    pub epi_year: i16,
    pub epi_week: i16,
    pub traps_reviewed: i64,
    pub traps_positive: i64,
    pub eggs: i64,
    pub blocks_reviewed: i64,
    pub blocks_positive: i64,
}

impl Indicators {
    /// An empty week of the given start: nothing reviewed, which is not the same as nothing found.
    pub fn none(week_start: Date, epi_year: i16, epi_week: i16) -> Self {
        Self {
            week_start,
            epi_year,
            epi_week,
            traps_reviewed: 0,
            traps_positive: 0,
            eggs: 0,
            blocks_reviewed: 0,
            blocks_positive: 0,
        }
    }

    /// IPO: ovitraps with eggs over ovitraps reviewed, from 0 to 1.
    pub fn positivity(&self) -> Option<f64> {
        (self.traps_reviewed > 0).then(|| self.traps_positive as f64 / self.traps_reviewed as f64)
    }

    /// PHO: eggs for each positive ovitrap. The denominator is the positive ovitraps, not every one reviewed.
    pub fn eggs_per_positive_trap(&self) -> Option<f64> {
        (self.traps_positive > 0).then(|| self.eggs as f64 / self.traps_positive as f64)
    }

    /// PHMR: eggs for each block that was reviewed, whether or not it had eggs.
    pub fn eggs_per_reviewed_block(&self) -> Option<f64> {
        (self.blocks_reviewed > 0).then(|| self.eggs as f64 / self.blocks_reviewed as f64)
    }

    /// PHMP: eggs for each block that came back with eggs.
    pub fn eggs_per_positive_block(&self) -> Option<f64> {
        (self.blocks_positive > 0).then(|| self.eggs as f64 / self.blocks_positive as f64)
    }

    /// The share of reviewed blocks that had eggs, from 0 to 1.
    pub fn positive_blocks(&self) -> Option<f64> {
        (self.blocks_reviewed > 0).then(|| self.blocks_positive as f64 / self.blocks_reviewed as f64)
    }

    /// Whether anybody read an ovitrap this week. A week with none is shown as not reviewed, never as zero.
    pub fn was_reviewed(&self) -> bool {
        self.traps_reviewed > 0
    }
}

/// A block in the ranking of the week, with where it stood the week before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ranked {
    pub block: BlockWeek,
    /// Its place this week, counting from 1. Blocks with the same eggs share a place.
    pub place: i64,
    /// Its place in the week before, when it was reviewed then.
    pub place_before: Option<i64>,
}

impl Ranked {
    /// How many places it climbed (negative) or fell (positive) since the week before.
    pub fn moved(&self) -> Option<i64> {
        self.place_before.map(|before| self.place - before)
    }
}

/// Everything the block screen and the weekly sheet need.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// The week on screen, and the weeks before it for the trend.
    pub week: Indicators,
    pub weeks: Vec<Indicators>,
    /// Every block reviewed this week, most eggs first.
    pub ranking: Vec<Ranked>,
    /// Blocks of the center that nobody reviewed this week, so the sheet can say which are missing.
    pub unreviewed: Vec<BlockWeek>,
    /// Ovitraps read this week that belong to no block, so they count in no block indicator.
    pub loose_traps: i64,
    /// The center's name, for the printed sheet.
    pub center_name: String,
    /// Whether to name the indicators as CENAPRECE's guide does, which is a question of the country.
    pub guide_names: bool,
}

impl Report {
    /// Blocks that hold fewer ovitraps than the guide asks for.
    pub fn blocks_short_of_traps(&self) -> usize {
        self.ranking
            .iter()
            .map(|one| &one.block)
            .chain(self.unreviewed.iter())
            .filter(|block| block.traps_short() > 0)
            .count()
    }

    /// Blocks of the center, reviewed or not.
    pub fn blocks(&self) -> usize {
        self.ranking.len() + self.unreviewed.len()
    }
}

/// Whether a country reports these indicators under the names of CENAPRECE's guide.
pub fn uses_guide_names(country: &str) -> bool {
    country.eq_ignore_ascii_case("MX")
}

/// Places the blocks of a week by their eggs, most first. Blocks with the same eggs share a place, and the
/// place after a tie skips, as a ranking does.
pub fn rank(mut blocks: Vec<BlockWeek>, before: &[BlockWeek]) -> Vec<Ranked> {
    blocks.sort_by(|one, other| other.eggs.cmp(&one.eggs).then_with(|| one.code.cmp(&other.code)));
    let places = |blocks: &[BlockWeek]| {
        let mut places = Vec::with_capacity(blocks.len());
        let (mut place, mut last) = (0, None);
        for (n, block) in blocks.iter().enumerate() {
            if last != Some(block.eggs) {
                (place, last) = (n as i64 + 1, Some(block.eggs));
            }
            places.push(place);
        }
        places
    };
    let mut older: Vec<BlockWeek> = before.to_vec();
    older.sort_by(|one, other| other.eggs.cmp(&one.eggs).then_with(|| one.code.cmp(&other.code)));
    let older_places = places(&older);
    let now = places(&blocks);
    blocks
        .into_iter()
        .zip(now)
        .map(|(block, place)| {
            let place_before = older.iter().position(|one| one.id == block.id).map(|at| older_places[at]);
            Ranked { block, place, place_before }
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn block(code: &str, reviewed: i64, positive: i64, eggs: i64) -> BlockWeek {
        BlockWeek {
            id: Uuid::now_v7(),
            code: code.to_owned(),
            quadrant_code: Some("C-1".to_owned()),
            reviewed,
            positive,
            eggs,
            traps: 4,
        }
    }

    fn week(blocks: &[BlockWeek]) -> Indicators {
        Indicators {
            week_start: Date::from_ordinal_date(2026, 1).unwrap(),
            epi_year: 2026,
            epi_week: 1,
            traps_reviewed: blocks.iter().map(|one| one.reviewed).sum(),
            traps_positive: blocks.iter().map(|one| one.positive).sum(),
            eggs: blocks.iter().map(|one| one.eggs).sum(),
            blocks_reviewed: blocks.len() as i64,
            blocks_positive: blocks.iter().filter(|one| one.is_positive()).count() as i64,
        }
    }

    #[test]
    fn the_index_of_positivity_is_the_positive_traps_over_the_reviewed_ones() {
        let one = week(&[block("M-1", 4, 1, 30), block("M-2", 4, 3, 120)]);
        assert_eq!(one.traps_reviewed, 8);
        assert_eq!(one.positivity(), Some(0.5));
        // An egg count is nothing to do with it: the index counts ovitraps, not eggs.
        assert_eq!(week(&[block("M-1", 4, 4, 1)]).positivity(), Some(1.0));
    }

    #[test]
    fn the_eggs_of_a_week_are_divided_by_each_denominator_the_guide_names() {
        // Two blocks reviewed, one of them positive, 150 eggs in 3 positive ovitraps.
        let one = week(&[block("M-1", 4, 0, 0), block("M-2", 4, 3, 150)]);
        assert_eq!(one.eggs_per_positive_trap(), Some(50.0), "PHO divides by the positive ovitraps");
        assert_eq!(one.eggs_per_reviewed_block(), Some(75.0), "PHMR divides by every reviewed block");
        assert_eq!(one.eggs_per_positive_block(), Some(150.0), "PHMP divides by the positive blocks only");
        assert_eq!(one.positive_blocks(), Some(0.5));
    }

    #[test]
    fn a_week_nobody_worked_has_no_figures_at_all() {
        let empty = Indicators::none(Date::from_ordinal_date(2026, 1).unwrap(), 2026, 1);
        assert!(!empty.was_reviewed());
        for figure in [
            empty.positivity(),
            empty.eggs_per_positive_trap(),
            empty.eggs_per_reviewed_block(),
            empty.eggs_per_positive_block(),
            empty.positive_blocks(),
        ] {
            assert_eq!(figure, None, "a week with no reading is not a zero");
        }
    }

    #[test]
    fn a_week_reviewed_without_a_single_egg_is_a_zero_and_not_a_blank() {
        let none = week(&[block("M-1", 4, 0, 0), block("M-2", 4, 0, 0)]);
        assert!(none.was_reviewed());
        assert_eq!(none.positivity(), Some(0.0));
        assert_eq!(none.eggs_per_reviewed_block(), Some(0.0));
        assert_eq!(none.positive_blocks(), Some(0.0));
        // With no positive ovitrap and no positive block there is nothing to divide by.
        assert_eq!(none.eggs_per_positive_trap(), None);
        assert_eq!(none.eggs_per_positive_block(), None);
    }

    #[test]
    fn a_block_carries_its_own_figures_too() {
        let one = block("M-1", 4, 2, 80);
        assert!(one.is_positive());
        assert_eq!(one.positivity(), Some(0.5));
        assert_eq!(one.eggs_per_positive_trap(), Some(40.0));
        assert_eq!(one.traps_short(), 0);
        let half = BlockWeek { traps: 2, ..block("M-2", 2, 0, 0) };
        assert!(!half.is_positive());
        assert_eq!(half.traps_short(), 2, "the guide asks for four ovitraps in each block");
        assert_eq!(BlockWeek { traps: 6, ..block("M-3", 4, 0, 0) }.traps_short(), 0);
    }

    #[test]
    fn the_ranking_puts_the_most_eggs_first_and_remembers_the_week_before() {
        let (one, other, third) = (block("M-1", 4, 2, 200), block("M-2", 4, 1, 50), block("M-3", 4, 4, 90));
        let before = vec![
            BlockWeek { eggs: 10, ..one.clone() },
            BlockWeek { eggs: 300, ..other.clone() },
            BlockWeek { eggs: 20, ..third.clone() },
        ];
        let ranked = rank(vec![one.clone(), other.clone(), third.clone()], &before);
        assert_eq!(
            ranked.iter().map(|one| one.block.code.as_str()).collect::<Vec<_>>(),
            ["M-1", "M-3", "M-2"],
            "the week's risk order is by eggs, most first"
        );
        assert_eq!(ranked[0].place, 1);
        assert_eq!(ranked[0].place_before, Some(3), "it was the quietest block last week");
        assert_eq!(ranked[0].moved(), Some(-2), "and it climbed two places");
        assert_eq!(ranked[2].moved(), Some(2));
    }

    #[test]
    fn blocks_with_the_same_eggs_share_a_place_and_a_new_block_has_none() {
        let (one, other, third) = (block("M-2", 4, 1, 40), block("M-1", 4, 1, 40), block("M-3", 4, 1, 10));
        let ranked = rank(vec![one, other, third], &[]);
        assert_eq!(ranked.iter().map(|one| one.place).collect::<Vec<_>>(), [1, 1, 3], "a tie skips the next place");
        assert_eq!(
            ranked.iter().map(|one| one.block.code.as_str()).collect::<Vec<_>>(),
            ["M-1", "M-2", "M-3"],
            "a tie is broken by the code, so the order never jumps about between loads"
        );
        assert!(ranked.iter().all(|one| one.place_before.is_none() && one.moved().is_none()));
    }

    #[test]
    fn the_names_of_the_guide_belong_to_the_country_that_publishes_it() {
        assert!(uses_guide_names("MX"));
        assert!(uses_guide_names("mx"));
        assert!(!uses_guide_names("CO"));
        assert!(!uses_guide_names(""));
    }
}
