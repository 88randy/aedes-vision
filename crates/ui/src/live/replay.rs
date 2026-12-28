//! Where a person was at each moment of a workday. Knows nothing about the screen.

use aedes_domain::{results::Seen, shapes::distance_m};
use time::{Duration, OffsetDateTime};

type Place = (f64, f64);

/// The phone says nothing while the person stands still, so only silence with distance is a gap.
const SILENCE: Duration = Duration::minutes(5);
const FAR_M: f64 = 300.0;

pub fn meters(a: Place, b: Place) -> f64 {
    distance_m([a.1, a.0], [b.1, b.0])
}

fn is_gap(a: &Seen, b: &Seen) -> bool {
    b.at - a.at > SILENCE && meters(a.place, b.place) > FAR_M
}

/// What was recorded, and the straight lines over what was not.
#[derive(Debug, Default, PartialEq)]
pub struct Lines {
    pub known: Vec<Vec<Place>>,
    pub gaps: Vec<[Place; 2]>,
}

pub fn lines(track: &[Seen]) -> Lines {
    let mut lines = Lines::default();
    for (i, seen) in track.iter().enumerate() {
        match i.checked_sub(1).map(|before| &track[before]) {
            Some(before) if is_gap(before, seen) => {
                lines.gaps.push([before.place, seen.place]);
                lines.known.push(vec![seen.place]);
            }
            Some(_) => {
                if let Some(line) = lines.known.last_mut() {
                    line.push(seen.place);
                }
            }
            None => lines.known.push(vec![seen.place]),
        }
    }
    lines.known.retain(|line| line.len() > 1);
    lines
}

/// The track until a moment, with the place in between two positions.
pub fn until(track: &[Seen], at: OffsetDateTime) -> Vec<Seen> {
    let next = track.partition_point(|seen| seen.at <= at);
    let mut passed = track[..next].to_vec();
    if let (Some(before), Some(after)) = (passed.last().copied(), track.get(next)) {
        // Over a gap nobody knows, so the person waits where the phone last saw them.
        if !is_gap(&before, after) {
            let part = (at - before.at).as_seconds_f64() / (after.at - before.at).as_seconds_f64();
            let between = |a: f64, b: f64| a + (b - a) * part;
            let place = (between(before.place.0, after.place.0), between(before.place.1, after.place.1));
            passed.push(Seen { at, place });
        }
    }
    passed
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use super::*;

    fn seen(minute: i64, lon: f64) -> Seen {
        Seen { at: datetime!(2026-12-28 15:00 UTC) + Duration::minutes(minute), place: (19.0, lon) }
    }

    #[test]
    fn silence_is_a_gap_only_when_the_person_moved() {
        // Ten minutes standing, and then ten minutes without signal over one kilometer.
        let track = [seen(0, -99.0), seen(1, -99.001), seen(11, -99.0011), seen(21, -99.012), seen(22, -99.013)];
        let lines = lines(&track);
        assert_eq!(lines.known.iter().map(Vec::len).collect::<Vec<_>>(), [3, 2]);
        assert_eq!(lines.gaps, [[(19.0, -99.0011), (19.0, -99.012)]]);
        assert_eq!(super::lines(&[seen(0, -99.0)]), Lines::default());
    }

    #[test]
    fn a_moment_is_between_two_positions() {
        let track = [seen(0, -99.0), seen(2, -99.002), seen(20, -99.02)];
        let half = until(&track, seen(1, 0.0).at);
        assert!(half.len() == 2 && (half[1].place.1 + 99.001).abs() < 1e-9);
        assert_eq!(until(&track, seen(10, 0.0).at).last(), Some(&track[1]));
        assert_eq!(until(&track, seen(30, 0.0).at).len(), 3);
        assert!(until(&track, seen(-1, 0.0).at).is_empty());
    }
}
