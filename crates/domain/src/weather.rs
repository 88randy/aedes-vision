//! Temperature, rain and wind around the points, and whether eggs and releases change with them.

use std::{collections::BTreeSet, f64::consts::PI};

use serde::{Deserialize, Serialize};
use time::{Date, Duration};

use crate::{results::Counted, wolbachia::Tested};

/// Corners of the grid in a degree.
pub const CORNERS: f64 = 20.0;
/// With fewer weeks, any two things seem related.
pub const MIN_WEEKS: usize = 8;
pub const MAX_LAG: usize = 4;

/// The corners of the squares of the grid that hold these positions, in twentieths of a degree.
pub fn corners(positions: impl IntoIterator<Item = (f64, f64)>) -> BTreeSet<(i16, i16)> {
    let mut found = BTreeSet::new();
    for (latitude, longitude) in positions {
        let (south, west) = ((latitude * CORNERS).floor() as i16, (longitude * CORNERS).floor() as i16);
        found.extend([(south, west), (south, west + 1), (south + 1, west), (south + 1, west + 1)]);
    }
    found
}

/// More places would make the service slow.
const MAX_REGION: i32 = 200;

/// What the map shows around a center: a full rectangle, wide enough for a computer and tall enough for a phone.
/// Its corners are this many twentieths of a degree apart, and a larger center has them farther apart.
pub fn region(near: &BTreeSet<(i16, i16)>) -> (i16, BTreeSet<(i16, i16)>) {
    let range = |read: fn(&(i16, i16)) -> i16| {
        let values = near.iter().map(|place| f64::from(read(place)));
        (values.clone().fold(f64::INFINITY, f64::min), values.fold(f64::NEG_INFINITY, f64::max))
    };
    let ((south, north), (west, east)) = (range(|p| p.0), range(|p| p.1));
    if south > north {
        return (1, BTreeSet::new());
    }
    // A degree of longitude is shorter far from the equator.
    let squeeze = ((south + north) / 2.0 / CORNERS).to_radians().cos().max(0.2);
    let (tall, wide) = (north - south + 2.0, (east - west + 2.0) * squeeze);
    let (tall, wide) = (tall.max(wide * 1.3) / 2.0, wide.max(tall * 2.6) / 2.0 / squeeze);
    let ends = |low: f64, high: f64, half: f64, limit: f64, step: i32| {
        let (middle, step) = ((low + high) / 2.0, f64::from(step));
        let end = |value: f64| value.clamp(-limit, limit) as i32;
        (end(((middle - half) / step).floor() * step), end(((middle + half) / step).ceil() * step))
    };
    let mut step = 1;
    loop {
        // The poles and the change of date are left out.
        let (bottom, top) = ends(south, north, tall, 80.0 * CORNERS, step);
        let (left, right) = ends(west, east, wide, 180.0 * CORNERS, step);
        if ((top - bottom) / step + 1) * ((right - left) / step + 1) <= MAX_REGION {
            let rows = (bottom..=top).filter(|row| row % step == 0);
            let columns = |row: i32| (left..=right).filter(|c| c % step == 0).map(move |c| (row as i16, c as i16));
            return (step as i16, rows.flat_map(columns).collect());
        }
        step *= 2;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Conditions {
    /// The mean of the day, in Celsius.
    pub temperature: f64,
    pub lowest: f64,
    pub highest: f64,
    pub rain_mm: f64,
    /// The strongest of the day.
    pub wind_kmh: f64,
    /// Degrees from the north of where it comes from.
    pub wind_from: f64,
}

impl Conditions {
    /// The same day in several places.
    pub fn across(places: &[Self]) -> Option<Self> {
        let all = Self::joined(places)?;
        Some(Self { rain_mm: all.rain_mm / places.len() as f64, ..all })
    }

    /// Several days in a place: rain is added and the rest is averaged.
    pub fn along(days: &[Self]) -> Option<Self> {
        Self::joined(days)
    }

    fn joined(parts: &[Self]) -> Option<Self> {
        let first = parts.first()?;
        let mean = |read: fn(&Self) -> f64| parts.iter().map(read).sum::<f64>() / parts.len() as f64;
        // Directions are added as arrows: between 350 and 10 degrees is the north, not the south.
        let east = mean(|c| c.wind_kmh * (c.wind_from * PI / 180.0).sin());
        let north = mean(|c| c.wind_kmh * (c.wind_from * PI / 180.0).cos());
        let is_calm = east.hypot(north) < 1e-9;
        Some(Self {
            temperature: mean(|c| c.temperature),
            lowest: parts.iter().map(|c| c.lowest).fold(first.lowest, f64::min),
            highest: parts.iter().map(|c| c.highest).fold(first.highest, f64::max),
            rain_mm: parts.iter().map(|c| c.rain_mm).sum(),
            wind_kmh: mean(|c| c.wind_kmh),
            wind_from: if is_calm { first.wind_from } else { east.atan2(north).to_degrees().rem_euclid(360.0) },
        })
    }
}

/// A corner of the grid on a day.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub latitude: f64,
    pub longitude: f64,
    pub on: Date,
    pub is_forecast: bool,
    /// Around some point. The others are only for the map.
    pub is_near: bool,
    pub conditions: Conditions,
}

/// An ovitrap, and its eggs if it was counted that week.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trap {
    pub code: String,
    pub latitude: f64,
    pub longitude: f64,
    pub eggs: Option<i64>,
}

/// What was planned to be released on a day that already passed, or was done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Released {
    pub planned: i64,
    pub done: i64,
    /// Not done, and the person said it was because of the weather.
    pub stopped: i64,
}

impl std::ops::Add for Released {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            planned: self.planned + other.planned,
            done: self.done + other.done,
            stopped: self.stopped + other.stopped,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeekFacts {
    pub start: Date,
    /// Only when the seven days are known and none is a forecast.
    pub weather: Option<Conditions>,
    pub counted: Counted,
    pub released: Released,
    pub tested: Tested,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherReport {
    /// Twentieths of a degree between the corners of the map.
    pub step: i16,
    /// Whether this server has a weather service.
    pub is_on: bool,
    /// Whether the center has points, which say where to look.
    pub has_points: bool,
    pub spots: Vec<Spot>,
    pub traps: Vec<Trap>,
    /// The days of the week with releases.
    pub releases: Vec<(Date, Released)>,
    /// Oldest first, up to the week on screen.
    pub weeks: Vec<WeekFacts>,
}

impl WeatherReport {
    /// The center as a whole on a day, and whether it is a forecast.
    pub fn day(&self, on: Date) -> Option<(Conditions, bool)> {
        let spots: Vec<_> = self.spots.iter().filter(|s| s.is_near && s.on == on).collect();
        let conditions: Vec<_> = spots.iter().map(|s| s.conditions).collect();
        Some((Conditions::across(&conditions)?, spots.iter().any(|s| s.is_forecast)))
    }

    /// Each corner on a day, or in the whole week.
    pub fn corners(&self, on: Option<Date>) -> Vec<(f64, f64, Conditions)> {
        let mut corners: Vec<(f64, f64, Vec<Conditions>)> = Vec::new();
        for spot in self.spots.iter().filter(|s| on.is_none_or(|on| s.on == on)) {
            match corners.iter_mut().find(|c| (c.0, c.1) == (spot.latitude, spot.longitude)) {
                Some(corner) => corner.2.push(spot.conditions),
                None => corners.push((spot.latitude, spot.longitude, vec![spot.conditions])),
            }
        }
        corners.into_iter().filter_map(|(lat, lon, days)| Some((lat, lon, Conditions::along(&days)?))).collect()
    }
}

/// Weeks as they were, from the days of the center.
pub fn whole_week(start: Date, days: &[(Date, Conditions)]) -> Option<Conditions> {
    let week: Vec<_> =
        days.iter().filter(|(day, _)| (start..start + Duration::days(7)).contains(day)).map(|(_, c)| *c).collect();
    if week.len() == 7 { Conditions::along(&week) } else { None }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Factor {
    Temperature,
    Rain,
    Wind,
}

impl Factor {
    pub const ALL: [Self; 3] = [Self::Temperature, Self::Rain, Self::Wind];

    pub fn of(self, conditions: &Conditions) -> f64 {
        match self {
            Self::Temperature => conditions.temperature,
            Self::Rain => conditions.rain_mm,
            Self::Wind => conditions.wind_kmh,
        }
    }
}

/// What could change with the weather.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Eggs for each ovitrap counted, with those that had none.
    Eggs,
    /// Releases done of every hundred planned.
    Releases,
    /// Mosquitoes with Wolbachia of every hundred tested.
    Wolbachia,
}

impl Outcome {
    pub const ALL: [Self; 3] = [Self::Eggs, Self::Releases, Self::Wolbachia];

    /// A week without data has no value, which is not zero.
    pub fn of(self, week: &WeekFacts) -> Option<f64> {
        let share = |part: i64, all: i64| (all > 0).then(|| part as f64 / all as f64);
        match self {
            Self::Eggs => share(week.counted.eggs, week.counted.traps),
            Self::Releases => share(week.released.done * 100, week.released.planned),
            Self::Wolbachia => week.tested.prevalence(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    More,
    Less,
    Unclear,
}

/// The weeks with more of something against the weeks with less.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Comparison {
    pub weeks: usize,
    /// High weeks are above this.
    pub limit: f64,
    pub high: f64,
    pub low: f64,
    pub relation: Relation,
}

/// The weather of each week with what happened `lag` weeks later.
pub fn pairs(weeks: &[WeekFacts], factor: Factor, outcome: Outcome, lag: usize) -> Vec<(f64, f64)> {
    weeks
        .iter()
        .zip(weeks.iter().skip(lag))
        .filter_map(|(before, after)| Some((factor.of(before.weather.as_ref()?), outcome.of(after)?)))
        .collect()
}

/// Nothing with few weeks, or when all of them had the same weather.
pub fn compare(pairs: &[(f64, f64)]) -> Option<Comparison> {
    if pairs.len() < MIN_WEEKS {
        return None;
    }
    let mut sorted: Vec<f64> = pairs.iter().map(|p| p.0).collect();
    sorted.sort_by(f64::total_cmp);
    let limit = f64::midpoint(sorted[(sorted.len() - 1) / 2], sorted[sorted.len() / 2]);
    let mean = |is_high: bool| {
        let side: Vec<f64> = pairs.iter().filter(|p| (p.0 > limit) == is_high).map(|p| p.1).collect();
        (!side.is_empty()).then(|| side.iter().sum::<f64>() / side.len() as f64)
    };
    let (high, low) = (mean(true)?, mean(false)?);
    // By chance alone, about one of every twenty comparisons goes over this.
    let least = 2.0 / (pairs.len() as f64).sqrt();
    let relation = match correlation(pairs) {
        Some(r) if r >= least => Relation::More,
        Some(r) if r <= -least => Relation::Less,
        _ => Relation::Unclear,
    };
    Some(Comparison { weeks: pairs.len(), limit, high, low, relation })
}

/// Spearman: whether both go up together, whatever the shape. One strange week does not decide it.
fn correlation(pairs: &[(f64, f64)]) -> Option<f64> {
    let (x, y) = (ranks(pairs.iter().map(|p| p.0).collect()), ranks(pairs.iter().map(|p| p.1).collect()));
    let middle = (pairs.len() as f64 + 1.0) / 2.0;
    let sum = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| (a - middle) * (b - middle)).sum::<f64>();
    let spread = (sum(&x, &x) * sum(&y, &y)).sqrt();
    (spread > 0.0).then(|| sum(&x, &y) / spread)
}

/// The place of each value, and the middle place for those that are equal.
fn ranks(values: Vec<f64>) -> Vec<f64> {
    values
        .iter()
        .map(|value| {
            let below = values.iter().filter(|other| *other < value).count() as f64;
            let equal = values.iter().filter(|other| *other == value).count() as f64;
            below + (equal + 1.0) / 2.0
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use time::macros::date;

    fn windy(kmh: f64, from: f64) -> Conditions {
        Conditions {
            temperature: kmh,
            lowest: kmh - 5.0,
            highest: kmh + 5.0,
            rain_mm: 2.0,
            wind_kmh: kmh,
            wind_from: from,
        }
    }

    #[test]
    fn a_position_needs_the_four_corners_around_it() {
        let one = corners([(19.43, -99.13)]);
        assert_eq!(one.into_iter().collect::<Vec<_>>(), [(388, -1983), (388, -1982), (389, -1983), (389, -1982)]);
        assert_eq!(corners([(19.43, -99.13), (19.44, -99.12), (19.43, -99.08)]).len(), 6);
    }

    #[test]
    fn the_map_fills_a_computer_and_a_phone() {
        let shape = |positions: &[(f64, f64)]| {
            let near = corners(positions.iter().copied());
            let (step, region) = region(&near);
            assert!(region.len() <= MAX_REGION as usize);
            let count = |read: fn(&(i16, i16)) -> i16| region.iter().map(read).collect::<BTreeSet<_>>().len();
            let (rows, columns) = (count(|p| p.0), count(|p| p.1));
            assert_eq!(rows * columns, region.len(), "without holes");
            assert!(step > 1 || near.is_subset(&region));
            let size = |lines: usize| (lines - 1) as f64 * f64::from(step);
            (step, size(rows), size(columns))
        };
        let (step, tall, wide) = shape(&[(19.43, -99.13)]);
        assert!(step == 1 && wide >= tall * 1.8, "{tall} {wide}");
        let (_, tall, wide) = shape(&[(19.4, -99.5), (19.4, -99.1)]);
        assert!(tall >= wide, "{tall} {wide}");
        // Points of two states, by mistake or not, do not ask for thousands of places.
        assert!(shape(&[(19.4, -99.1), (20.9, -89.6)]).0 > 1);
        assert_eq!(region(&BTreeSet::new()).1.len(), 0);
    }

    #[test]
    fn days_and_places_are_joined() {
        let parts = [windy(10.0, 350.0), windy(20.0, 10.0)];
        let week = Conditions::along(&parts).unwrap();
        assert_eq!((week.temperature, week.lowest, week.highest, week.rain_mm), (15.0, 5.0, 25.0, 4.0));
        assert!((0.0..10.0).contains(&week.wind_from), "{}", week.wind_from);
        assert_eq!(Conditions::across(&parts).unwrap().rain_mm, 2.0);
        assert_eq!(Conditions::along(&[]), None);
    }

    #[test]
    fn a_week_without_a_day_is_not_known() {
        let start = date!(2026 - 12 - 20);
        let days: Vec<_> = (0..7).map(|n| (start + Duration::days(n), windy(1.0, 0.0))).collect();
        assert_eq!(whole_week(start, &days).unwrap().rain_mm, 14.0);
        assert_eq!(whole_week(start, &days[1..]), None);
    }

    #[test]
    fn relations_need_weeks_and_strength() {
        let rising: Vec<_> = (0..8).map(|n| (20.0 + f64::from(n), 10.0 * f64::from(n * n))).collect();
        assert_eq!(compare(&rising[1..]), None);
        let found = compare(&rising).unwrap();
        assert_eq!((found.limit, found.relation, found.weeks), (23.5, Relation::More, 8));
        assert_eq!((found.low, found.high), (35.0, 315.0));
        let falling: Vec<_> = rising.iter().map(|(x, y)| (*x, -y)).collect();
        assert_eq!(compare(&falling).unwrap().relation, Relation::Less);
        let noise = [(0.0, 3.0), (1.0, 9.0), (2.0, 1.0), (3.0, 7.0), (4.0, 8.0), (5.0, 2.0), (6.0, 6.0), (7.0, 4.0)];
        assert_eq!(compare(&noise).unwrap().relation, Relation::Unclear);
        // The same weather every week says nothing.
        assert_eq!(compare(&[(1.0, 2.0); 9]), None);
    }

    #[test]
    fn the_weather_comes_before_what_it_changes() {
        let week = |n: i64, rain: Option<f64>, eggs: i64| WeekFacts {
            start: date!(2026 - 01 - 04) + Duration::weeks(n),
            weather: rain.map(|rain_mm| Conditions { rain_mm, ..windy(1.0, 0.0) }),
            counted: Counted { traps: 2, positive: 1, eggs },
            released: Released::default(),
            tested: Tested::default(),
        };
        let weeks = [week(0, Some(5.0), 0), week(1, None, 40), week(2, Some(7.0), 60)];
        assert_eq!(pairs(&weeks, Factor::Rain, Outcome::Eggs, 1), [(5.0, 20.0)]);
        assert_eq!(pairs(&weeks, Factor::Rain, Outcome::Eggs, 0), [(5.0, 0.0), (7.0, 30.0)]);
        assert!(pairs(&weeks, Factor::Rain, Outcome::Releases, 0).is_empty());
    }
}
