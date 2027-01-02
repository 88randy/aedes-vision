//! Heat spells of a center, read from the weather already stored, and the measurements that follow them.
//!
//! wMel is damaged by heat: after a 43.6 °C day in Cairns, Wolbachia frequency fell to 83 % in field larvae and
//! recovered months later (Ross 2020). There is no published alert value, so the threshold is the organization's
//! own: with none set, nothing here is computed. Nothing in this module says that the heat caused a fall; it says
//! only that a measurement came after one, which is a coincidence in time.

use serde::{Deserialize, Serialize};
use time::Date;

/// What the organization calls heat, and for how long afterwards a measurement is read with that in mind.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeatRule {
    /// Daily maximum, in degrees Celsius, from which a day counts as heat. None: the organization has not set one.
    pub above_c: Option<f64>,
    /// Weeks after a spell during which a measurement carries the mark.
    pub weeks_after: i32,
}

impl HeatRule {
    pub fn is_valid(&self) -> bool {
        self.above_c.is_none_or(|above| (20.0..=60.0).contains(&above)) && (1..=52).contains(&self.weeks_after)
    }
}

/// The hottest reading of one day anywhere in the center.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeatDay {
    pub day: Date,
    pub highest: f64,
}

/// Days in a row whose maximum passed the threshold.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeatSpell {
    pub started_on: Date,
    pub ended_on: Date,
    /// The highest reading of the spell.
    pub highest: f64,
}

impl HeatSpell {
    pub fn days(&self) -> i32 {
        i32::try_from((self.ended_on - self.started_on).whole_days() + 1).unwrap_or(i32::MAX)
    }

    /// The last day a measurement is still read in the light of this spell.
    pub fn watched_until(&self, rule: HeatRule) -> Date {
        self.ended_on + time::Duration::weeks(i64::from(rule.weeks_after))
    }

    /// Whether a measurement of that day comes after the spell and inside the window.
    pub fn watches(&self, day: Date, rule: HeatRule) -> bool {
        day >= self.started_on && day <= self.watched_until(rule)
    }
}

/// The spells of a center, oldest first. `days` may arrive in any order and may have gaps.
pub fn spells(days: &[HeatDay], rule: HeatRule) -> Vec<HeatSpell> {
    let Some(above_c) = rule.above_c else { return Vec::new() };
    let mut hot: Vec<&HeatDay> = days.iter().filter(|day| day.highest >= above_c).collect();
    hot.sort_by_key(|day| day.day);
    let mut found: Vec<HeatSpell> = Vec::new();
    for day in hot {
        match found.last_mut() {
            // A day without heat, or a day the weather never brought, ends the spell.
            Some(spell) if day.day == spell.ended_on + time::Duration::DAY => {
                spell.ended_on = day.day;
                spell.highest = spell.highest.max(day.highest);
            }
            Some(spell) if day.day == spell.ended_on => spell.highest = spell.highest.max(day.highest),
            _ => found.push(HeatSpell { started_on: day.day, ended_on: day.day, highest: day.highest }),
        }
    }
    found
}

/// The spell a measurement of that day is read against: the latest one whose window covers it.
pub fn watching(spells: &[HeatSpell], day: Date, rule: HeatRule) -> Option<HeatSpell> {
    spells.iter().rfind(|spell| spell.watches(day, rule)).copied()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use time::Month;

    fn day(day: u8, highest: f64) -> HeatDay {
        HeatDay { day: Date::from_calendar_date(2026, Month::May, day).unwrap(), highest }
    }

    fn on(n: u8) -> Date {
        Date::from_calendar_date(2026, Month::May, n).unwrap()
    }

    const RULE: HeatRule = HeatRule { above_c: Some(38.0), weeks_after: 12 };

    #[test]
    fn without_a_threshold_nothing_is_a_spell() {
        let days = [day(1, 44.0), day(2, 45.0)];
        assert_eq!(spells(&days, HeatRule { above_c: None, weeks_after: 12 }), Vec::new());
    }

    #[test]
    fn days_in_a_row_are_one_spell_with_its_highest_reading() {
        let days = [day(1, 30.0), day(2, 38.0), day(3, 43.6), day(4, 39.0), day(5, 31.0)];
        let found = spells(&days, RULE);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0], HeatSpell { started_on: on(2), ended_on: on(4), highest: 43.6 });
        assert_eq!(found[0].days(), 3);
    }

    #[test]
    fn a_cooler_day_or_a_missing_one_splits_the_spell() {
        let cooled = [day(1, 39.0), day(2, 20.0), day(3, 40.0)];
        assert_eq!(spells(&cooled, RULE).len(), 2, "a day below the threshold ends it");
        // The 2nd was never brought from the weather service: a gap is not heat either.
        let missing = [day(1, 39.0), day(3, 40.0)];
        assert_eq!(spells(&missing, RULE).len(), 2, "a day nobody measured ends it");
    }

    #[test]
    fn the_day_of_the_center_is_its_hottest_corner() {
        // Two corners of the same day arrive as two readings; the hotter one decides the spell.
        let days = [day(1, 37.0), day(1, 38.5)];
        let found = spells(&days, RULE);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].highest, 38.5);
    }

    #[test]
    fn a_measurement_is_watched_from_the_spell_until_the_window_ends() {
        let spell = HeatSpell { started_on: on(2), ended_on: on(4), highest: 43.6 };
        let rule = HeatRule { above_c: Some(38.0), weeks_after: 2 };
        assert!(spell.watches(on(2), rule), "the day it began");
        assert!(spell.watches(on(18), rule), "two weeks after it ended");
        assert!(!spell.watches(on(19), rule), "a day past the window");
        assert!(!spell.watches(on(1), rule), "before it began");
    }

    #[test]
    fn the_latest_spell_is_the_one_a_measurement_is_read_against() {
        let first = HeatSpell { started_on: on(1), ended_on: on(1), highest: 40.0 };
        let second = HeatSpell { started_on: on(10), ended_on: on(11), highest: 41.0 };
        let rule = HeatRule { above_c: Some(38.0), weeks_after: 4 };
        assert_eq!(watching(&[first, second], on(12), rule), Some(second));
        assert_eq!(watching(&[first, second], on(9), rule), Some(first));
        assert_eq!(watching(&[first, second], on(1), rule), Some(first));
    }

    #[test]
    fn a_rule_outside_what_a_thermometer_reads_is_refused() {
        assert!(HeatRule { above_c: None, weeks_after: 12 }.is_valid(), "no threshold is a valid state");
        assert!(HeatRule { above_c: Some(38.0), weeks_after: 1 }.is_valid());
        assert!(!HeatRule { above_c: Some(19.0), weeks_after: 12 }.is_valid());
        assert!(!HeatRule { above_c: Some(61.0), weeks_after: 12 }.is_valid());
        assert!(!HeatRule { above_c: Some(38.0), weeks_after: 0 }.is_valid());
        assert!(!HeatRule { above_c: Some(38.0), weeks_after: 53 }.is_valid());
    }
}
