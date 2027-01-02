//! Suppression programmes: male releases that stop wild eggs from hatching.
//!
//! They read nothing like a replacement programme. What matters is how many of the eggs laid in the
//! treated zone hatch, how many adult females a trap still catches, and how both compare with a
//! control zone that receives no releases.

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

/// Weeks a comparison can look at.
pub const MAX_WEEKS: i64 = 520;
/// The longest a trap can reasonably stand before it is collected.
pub const MAX_TRAP_HOURS: f64 = 336.0;

/// What a center does with the mosquitoes it releases.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    /// Capsules of eggs, so that Wolbachia spreads and stays.
    #[default]
    Replacement,
    /// Males only, so that wild eggs do not hatch.
    Suppression,
    Both,
}

impl Strategy {
    pub const ALL: [Self; 3] = [Self::Replacement, Self::Suppression, Self::Both];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Replacement => "replacement",
            Self::Suppression => "suppression",
            Self::Both => "both",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|strategy| strategy.as_str() == value)
    }

    /// Shows prevalence of Wolbachia, establishment and release adherence.
    pub fn has_replacement(self) -> bool {
        matches!(self, Self::Replacement | Self::Both)
    }

    /// Shows hatch rate, adult collections and the treated-to-control ratio.
    pub fn has_suppression(self) -> bool {
        matches!(self, Self::Suppression | Self::Both)
    }
}

/// What was caught. A programme that does not tell species apart says `unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Species {
    AedesAegypti,
    AedesAlbopictus,
    Other,
    Unknown,
}

impl Species {
    pub const ALL: [Self; 4] = [Self::AedesAegypti, Self::AedesAlbopictus, Self::Other, Self::Unknown];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::AedesAegypti => "aedes_aegypti",
            Self::AedesAlbopictus => "aedes_albopictus",
            Self::Other => "other",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|species| species.as_str() == value)
    }
}

/// A trap that catches adult mosquitoes, such as a BG-Sentinel. It is not an ovitrap: it has no
/// paddle and no eggs, and it is read by the hours it ran.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdultTrap {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub area_id: Option<Uuid>,
    pub area_code: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    pub is_active: bool,
    /// The last collection it had, to see which traps are waiting.
    pub last_collected_on: Option<Date>,
}

/// What to save for one collection of one trap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewCatch {
    pub trap_id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub set_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub collected_at: OffsetDateTime,
    pub species: Species,
    pub females: i32,
    pub males: i32,
    #[serde(default)]
    pub note: Option<String>,
}

impl NewCatch {
    /// The hours the trap ran, which is what a catch is read over.
    pub fn hours(&self) -> f64 {
        (self.collected_at - self.set_at).as_seconds_f64() / 3600.0
    }

    /// A trap ran for a while and caught a number of mosquitoes that is not negative.
    pub fn is_valid(&self, now: OffsetDateTime) -> bool {
        let hours = self.hours();
        (0.5..=MAX_TRAP_HOURS).contains(&hours)
            && self.females >= 0
            && self.males >= 0
            && self.females <= 1_000_000
            && self.males <= 1_000_000
            && self.collected_at <= now
            && self.note.as_ref().is_none_or(|note| (1..=500).contains(&note.trim().chars().count()))
    }
}

/// A saved collection, as the screen lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catch {
    pub id: Uuid,
    pub trap_code: String,
    pub area_code: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub set_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub collected_at: OffsetDateTime,
    pub species: Species,
    pub females: i32,
    pub males: i32,
    pub recorded_by: String,
    pub note: Option<String>,
    /// Why it no longer counts. Nothing is deleted.
    pub void_reason: Option<String>,
}

impl Catch {
    pub fn hours(&self) -> f64 {
        (self.collected_at - self.set_at).as_seconds_f64() / 3600.0
    }
}

/// One week of one zone: what its eggs did, what its adult traps caught and what was released.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ZoneWeek {
    pub week_start: Date,
    pub epi_year: i16,
    pub epi_week: i16,
    /// Eggs of the counts where the lab recorded hatching. Counts without that step are left out.
    pub eggs_watched: i64,
    pub hatched: i64,
    pub traps: i64,
    /// Hours every trap of the zone ran that week, added up.
    pub trap_hours: f64,
    pub females: i64,
    pub males: i64,
    pub released_males: i64,
}

impl ZoneWeek {
    pub fn none(week_start: Date, epi_year: i16, epi_week: i16) -> Self {
        Self {
            week_start,
            epi_year,
            epi_week,
            eggs_watched: 0,
            hatched: 0,
            traps: 0,
            trap_hours: 0.0,
            females: 0,
            males: 0,
            released_males: 0,
        }
    }

    /// Of the eggs the lab watched, the part that hatched. The central suppression indicator.
    pub fn hatch_rate(&self) -> Option<f64> {
        (self.eggs_watched > 0).then(|| self.hatched as f64 / self.eggs_watched as f64)
    }

    /// Nights of trapping, which is what a catch is read over.
    pub fn trap_nights(&self) -> f64 {
        self.trap_hours / 24.0
    }

    pub fn females_per_trap_night(&self) -> Option<f64> {
        (self.trap_nights() > 0.0).then(|| self.females as f64 / self.trap_nights())
    }

    pub fn males_per_trap_night(&self) -> Option<f64> {
        (self.trap_nights() > 0.0).then(|| self.males as f64 / self.trap_nights())
    }

    /// Males released over the ground of the zone, in a week. Over several weeks added up, divide by the
    /// weeks that had a release: what a programme publishes is males per surface and week, never a total.
    pub fn released_per_km2(&self, area_km2: f64, weeks: i64) -> Option<f64> {
        (area_km2 > 0.0 && self.released_males > 0 && weeks > 0)
            .then(|| self.released_males as f64 / area_km2 / weeks as f64)
    }

    /// Weeks of this period in which males were released.
    pub fn had_releases(&self) -> bool {
        self.released_males > 0
    }

    pub fn was_watched(&self) -> bool {
        self.eggs_watched > 0 || self.trap_hours > 0.0 || self.released_males > 0
    }
}

/// A quadrant of the center, to choose where males were released or where a trap stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quadrant {
    pub id: Uuid,
    pub code: String,
    pub is_control: bool,
}

/// The weeks of the treated zone and of its control, side by side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub center_name: String,
    pub strategy: Strategy,
    pub zone: Vec<ZoneWeek>,
    pub control: Vec<ZoneWeek>,
    /// Ground of the quadrants that receive releases, for males per surface.
    pub zone_km2: f64,
    pub control_km2: f64,
    /// Quadrants marked as control, so the screen can say when there is none.
    pub control_areas: i64,
    pub areas: Vec<Quadrant>,
    pub traps: Vec<AdultTrap>,
    /// The newest collections, to read and to correct.
    pub catches: Vec<Catch>,
    /// Egg counts of the center where the lab did not record hatching, this week.
    pub counts_without_hatching: i64,
}

impl Report {
    pub fn zone_total(&self) -> ZoneWeek {
        add_up(&self.zone)
    }

    pub fn control_total(&self) -> ZoneWeek {
        add_up(&self.control)
    }

    pub fn has_control(&self) -> bool {
        self.control_areas > 0
    }
}

/// Everything of a stretch of weeks, on the week of the last one.
pub fn add_up(weeks: &[ZoneWeek]) -> ZoneWeek {
    let last = weeks.last();
    let mut all = ZoneWeek::none(
        last.map(|week| week.week_start).unwrap_or(Date::MIN),
        last.map_or(0, |week| week.epi_year),
        last.map_or(0, |week| week.epi_week),
    );
    for week in weeks {
        all.eggs_watched += week.eggs_watched;
        all.hatched += week.hatched;
        all.traps = all.traps.max(week.traps);
        all.trap_hours += week.trap_hours;
        all.females += week.females;
        all.males += week.males;
        all.released_males += week.released_males;
    }
    all
}

/// How much smaller the treated figure is than the control's, as published programmes report it:
/// a reduction of 0.97 means "97% fewer". Without a control figure there is no reduction.
pub fn reduction(treated: Option<f64>, control: Option<f64>) -> Option<f64> {
    match (treated, control) {
        (Some(treated), Some(control)) if control > 0.0 => Some(1.0 - treated / control),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use time::{Duration, Month};

    fn day(n: i32) -> Date {
        Date::from_calendar_date(2027, Month::January, 4).unwrap() + Duration::days(i64::from(n))
    }

    fn made(eggs: i64, hatched: i64, hours: f64, females: i64, males: i64) -> ZoneWeek {
        ZoneWeek {
            eggs_watched: eggs,
            hatched,
            traps: 5,
            trap_hours: hours,
            females,
            males,
            ..ZoneWeek::none(day(0), 2027, 1)
        }
    }

    #[test]
    fn a_strategy_says_which_indicators_belong_to_a_center() {
        assert!(Strategy::Replacement.has_replacement() && !Strategy::Replacement.has_suppression());
        assert!(!Strategy::Suppression.has_replacement() && Strategy::Suppression.has_suppression());
        assert!(Strategy::Both.has_replacement() && Strategy::Both.has_suppression());
        assert_eq!(Strategy::parse("suppression"), Some(Strategy::Suppression));
        assert_eq!(Strategy::parse("whatever"), None);
    }

    #[test]
    fn the_hatch_rate_is_of_the_eggs_the_lab_watched() {
        assert_eq!(made(200, 46, 0.0, 0, 0).hatch_rate(), Some(0.23));
        // An egg count where nobody recorded hatching is not a zero: it is not in the figure at all.
        assert_eq!(made(0, 0, 0.0, 0, 0).hatch_rate(), None);
    }

    #[test]
    fn adult_catches_are_read_per_trap_per_night() {
        // Five traps that ran a day each: 120 hours, 5 nights.
        let week = made(0, 0, 120.0, 10, 4);
        assert_eq!(week.trap_nights(), 5.0);
        assert_eq!(week.females_per_trap_night(), Some(2.0));
        assert_eq!(week.males_per_trap_night(), Some(0.8));
        assert_eq!(made(0, 0, 0.0, 0, 0).females_per_trap_night(), None);
    }

    #[test]
    fn released_males_are_read_by_surface_and_by_week() {
        let mut week = made(0, 0, 120.0, 10, 20);
        week.released_males = 200;
        assert_eq!(week.released_per_km2(0.5, 1), Some(400.0));
        // Four weeks of releases added up are read as the week they average, not as the total.
        assert_eq!(week.released_per_km2(0.5, 4), Some(100.0));
        assert_eq!(week.released_per_km2(0.0, 1), None);
        assert!(week.had_releases());
    }

    #[test]
    fn a_reduction_is_against_the_control_and_needs_both_figures() {
        assert_eq!(reduction(Some(0.1), Some(1.0)), Some(0.9));
        assert_eq!(reduction(Some(2.0), Some(1.0)), Some(-1.0));
        assert_eq!(reduction(Some(0.1), None), None);
        assert_eq!(reduction(None, Some(1.0)), None);
        assert_eq!(reduction(Some(0.1), Some(0.0)), None);
    }

    #[test]
    fn the_total_of_a_stretch_adds_its_weeks_and_keeps_the_most_traps() {
        let mut one = made(100, 10, 48.0, 4, 2);
        one.traps = 3;
        let mut other = ZoneWeek { week_start: day(7), epi_week: 2, ..made(100, 30, 72.0, 8, 6) };
        other.traps = 5;
        let all = add_up(&[one, other]);
        assert_eq!((all.eggs_watched, all.hatched), (200, 40));
        assert_eq!(all.hatch_rate(), Some(0.2));
        assert_eq!((all.traps, all.trap_hours, all.females), (5, 120.0, 12));
        assert_eq!(all.week_start, day(7), "the stretch is named after its last week");
    }

    #[test]
    fn a_week_nobody_worked_has_nothing_to_show() {
        let empty = ZoneWeek::none(day(0), 2027, 1);
        assert!(!empty.was_watched());
        assert_eq!(empty.hatch_rate(), None);
        assert_eq!(empty.released_per_km2(1.0, 1), None);
        assert!(!empty.had_releases());
        assert!(made(1, 0, 0.0, 0, 0).was_watched());
    }

    #[test]
    fn a_catch_runs_for_a_while_and_counts_no_negative_mosquitoes() {
        let now = day(3).with_hms(12, 0, 0).unwrap().assume_utc();
        let made = |hours: f64, females: i32| NewCatch {
            trap_id: Uuid::nil(),
            set_at: now - Duration::seconds_f64(hours * 3600.0),
            collected_at: now,
            species: Species::AedesAegypti,
            females,
            males: 1,
            note: None,
        };
        assert!(made(24.0, 10).is_valid(now));
        assert_eq!(made(24.0, 10).hours(), 24.0);
        assert!(!made(0.1, 10).is_valid(now), "a trap that barely stood says nothing");
        assert!(!made(400.0, 10).is_valid(now));
        assert!(!made(24.0, -1).is_valid(now));
        assert!(!made(24.0, 10).is_valid(now - Duration::hours(1)), "a catch is never from the future");
    }
}
