//! Areas drawn on the map. Small enough to treat degrees as a plane, except when measuring.

use geo::{
    Area as _, BooleanOps, BoundingRect, Centroid, Coord, Distance, Euclidean, InteriorPoint, LineString, MultiPolygon,
    Point, Polygon, Rect, Relate, Validation, coord,
};
use serde::{Deserialize, Serialize};

/// Longitude and latitude, in the order of GeoJSON.
pub type Position = [f64; 2];

/// Corners in one area, holes included.
pub const MAX_CORNERS: usize = 2_000;
const EARTH_RADIUS_M: f64 = 6_371_008.8;
/// About a meter. People click on an edge, not exactly over it.
const EDGE: f64 = 0.000_01;
/// How much of an area may cross an edge before it counts, for the same reason.
const SLACK: f64 = 0.001;

/// The outline, then the holes. Every ring ends where it starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Shape(pub Vec<Vec<Position>>);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub area_m2: f64,
    pub perimeter_m: f64,
}

/// About ten centimeters, which is more than a map can show.
pub fn round(position: Position) -> Position {
    position.map(|degrees| (degrees * 1e6).round() / 1e6)
}

pub fn is_position([longitude, latitude]: Position) -> bool {
    longitude.is_finite() && latitude.is_finite() && longitude.abs() <= 180.0 && latitude.abs() <= 90.0
}

pub fn distance_m([lon1, lat1]: Position, [lon2, lat2]: Position) -> f64 {
    let half = |a: f64, b: f64| ((b - a).to_radians() / 2.0).sin().powi(2);
    let h = half(lat1, lat2) + lat1.to_radians().cos() * lat2.to_radians().cos() * half(lon1, lon2);
    2.0 * EARTH_RADIUS_M * h.min(1.0).sqrt().asin()
}

/// Whether two bounds share any place.
pub fn touch([a, b]: &[Position; 2], [c, d]: &[Position; 2]) -> bool {
    a[0] <= d[0] && c[0] <= b[0] && a[1] <= d[1] && c[1] <= b[1]
}

impl Shape {
    /// The code of what is wrong with it.
    pub fn check(&self) -> Result<(), &'static str> {
        let corners: usize = self.0.iter().map(Vec::len).sum();
        if corners > MAX_CORNERS {
            return Err("too_many_corners");
        }
        let closed = |ring: &Vec<Position>| ring.len() >= 4 && ring.first() == ring.last();
        if self.0.is_empty() || !self.0.iter().all(closed) || !self.0.iter().flatten().all(|p| is_position(*p)) {
            return Err("invalid_shape");
        }
        let polygon = self.polygon();
        if polygon.bounding_rect().is_none_or(|area| area.width() > 180.0) {
            return Err("invalid_shape");
        }
        if !polygon.is_valid() || polygon.unsigned_area() <= 0.0 { Err("crossing_lines") } else { Ok(()) }
    }

    #[must_use]
    pub fn rounded(&self) -> Self {
        Self(self.0.iter().map(|ring| ring.iter().map(|p| round(*p)).collect()).collect())
    }

    pub fn size(&self) -> Size {
        let ring_area = |ring: &Vec<Position>| {
            let sum: f64 = ring
                .windows(2)
                .map(|side| {
                    let ([lon1, lat1], [lon2, lat2]) = (side[0], side[1]);
                    (lon2 - lon1).to_radians() * (2.0 + lat1.to_radians().sin() + lat2.to_radians().sin())
                })
                .sum();
            (sum * EARTH_RADIUS_M.powi(2) / 2.0).abs()
        };
        let mut rings = self.0.iter().map(ring_area);
        let outline = rings.next().unwrap_or_default();
        let sides = self.0.iter().flat_map(|ring| ring.windows(2));
        Size {
            area_m2: (outline - rings.sum::<f64>()).max(0.0),
            perimeter_m: sides.map(|side| distance_m(side[0], side[1])).sum(),
        }
    }

    /// The edge is inside.
    pub fn holds(&self, position: Position) -> bool {
        let near = [position.map(|n| n - EDGE), position.map(|n| n + EDGE)];
        touch(&self.bounds(), &near) && Euclidean.distance(&Point::from(position), &self.polygon()) <= EDGE
    }

    pub fn covers(&self, other: &Self) -> bool {
        if !touch(&self.bounds(), &other.bounds()) {
            return false;
        }
        let (outer, inner) = (self.polygon(), other.polygon());
        outer.relate(&inner).is_covers() || inner.difference(&outer).unsigned_area() <= inner.unsigned_area() * SLACK
    }

    /// Sharing an edge is not an overlap.
    pub fn overlaps(&self, other: &Self) -> bool {
        if !touch(&self.bounds(), &other.bounds()) {
            return false;
        }
        let (one, two) = (self.polygon(), other.polygon());
        let smallest = one.unsigned_area().min(two.unsigned_area());
        one.intersection(&two).unsigned_area() > smallest * SLACK
    }

    /// The lowest and highest corner.
    pub fn bounds(&self) -> [Position; 2] {
        let start = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
        self.0
            .iter()
            .flatten()
            .fold(start, |[low, high], [x, y]| [[low[0].min(*x), low[1].min(*y)], [high[0].max(*x), high[1].max(*y)]])
    }

    /// Where its name goes.
    pub fn middle(&self) -> Position {
        let polygon = self.polygon();
        let middle = polygon.centroid().filter(|p| self.holds((*p).into())).or_else(|| polygon.interior_point());
        middle.map_or([0.0, 0.0], Into::into)
    }

    /// The parts that no other area takes. Slivers between areas are not worth drawing.
    pub fn free(&self, taken: &[Self]) -> Vec<Self> {
        let whole = self.polygon();
        let rest = taken.iter().fold(MultiPolygon::new(vec![whole.clone()]), |rest, area| {
            rest.difference(&MultiPolygon::new(vec![area.polygon()]))
        });
        let parts = rest.into_iter().filter(|part| part.unsigned_area() > whole.unsigned_area() * 0.01);
        parts.map(|part| Self::from(&part).rounded()).filter(|part| part.check().is_ok()).collect()
    }

    /// Four places spread inside, for someone to review.
    pub fn four_points(&self) -> Vec<Position> {
        let mut pieces = vec![self.polygon()];
        while pieces.len() < 4 {
            pieces.sort_by(|a, b| b.unsigned_area().total_cmp(&a.unsigned_area()));
            let halves = halves(&pieces.remove(0));
            if halves.len() < 2 {
                return vec![];
            }
            pieces.extend(halves);
        }
        pieces.sort_by(|a, b| b.unsigned_area().total_cmp(&a.unsigned_area()));
        let mut points: Vec<Position> =
            pieces.iter().take(4).filter_map(InteriorPoint::interior_point).map(|p| round(p.into())).collect();
        // From top to bottom, the way they are read.
        points.sort_by(|a, b| b[1].total_cmp(&a[1]).then(a[0].total_cmp(&b[0])));
        points
    }

    fn polygon(&self) -> Polygon {
        let ring = |ring: &Vec<Position>| LineString::from(ring.clone());
        let outline = self.0.first().map_or_else(|| LineString::new(vec![]), ring);
        Polygon::new(outline, self.0.iter().skip(1).map(ring).collect())
    }
}

impl From<&Polygon> for Shape {
    fn from(polygon: &Polygon) -> Self {
        let ring = |ring: &LineString| ring.coords().map(|Coord { x, y }| [*x, *y]).collect();
        Self(std::iter::once(polygon.exterior()).chain(polygon.interiors()).map(ring).collect())
    }
}

fn halves(polygon: &Polygon) -> Vec<Polygon> {
    let Some(area) = polygon.bounding_rect() else { return vec![] };
    let (low, high, middle) = (area.min(), area.max(), area.center());
    let sides = if area.width() >= area.height() {
        [Rect::new(low, coord! { x: middle.x, y: high.y }), Rect::new(coord! { x: middle.x, y: low.y }, high)]
    } else {
        [Rect::new(low, coord! { x: high.x, y: middle.y }), Rect::new(coord! { x: low.x, y: middle.y }, high)]
    };
    sides
        .iter()
        .flat_map(|side| polygon.intersection(&side.to_polygon()))
        .filter(|piece| piece.unsigned_area() > 0.0)
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A rectangle in units of about a hundred meters.
    pub(crate) fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Shape {
        let at = |dx: f64, dy: f64| round([-99.1 + (x + dx) / 1000.0, 19.4 + (y + dy) / 1000.0]);
        Shape(vec![vec![at(0.0, 0.0), at(width, 0.0), at(width, height), at(0.0, height), at(0.0, 0.0)]])
    }

    #[test]
    fn a_shape_is_closed_simple_and_on_earth() {
        let good = rectangle(0.0, 0.0, 10.0, 10.0);
        assert_eq!(good.check(), Ok(()));
        let mut open = good.clone();
        open.0[0].pop();
        let mut crossed = good.clone();
        crossed.0[0].swap(1, 2);
        let mut far = good.clone();
        far.0[0][1] = [f64::NAN, 19.0];
        let flat = Shape(vec![vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [0.0, 0.0]]]);
        let wide = Shape(vec![vec![[-179.0, 0.0], [179.0, 0.0], [179.0, 1.0], [-179.0, 0.0]]]);
        let heavy = Shape(vec![vec![[0.0, 0.0]; MAX_CORNERS + 1]]);
        for (shape, code) in [
            (open, "invalid_shape"),
            (crossed, "crossing_lines"),
            (far, "invalid_shape"),
            (flat, "crossing_lines"),
            (wide, "invalid_shape"),
            (heavy, "too_many_corners"),
            (Shape(vec![]), "invalid_shape"),
        ] {
            assert_eq!(shape.check(), Err(code));
        }
    }

    #[test]
    fn sizes_are_those_of_the_ground() {
        // One degree of latitude is 111.195 km on this sphere.
        assert!((distance_m([0.0, 0.0], [0.0, 1.0]) - 111_195.0).abs() < 1.0);
        let Size { area_m2, perimeter_m } =
            Shape(vec![vec![[0.0, 0.0], [0.01, 0.0], [0.01, 0.01], [0.0, 0.01], [0.0, 0.0]]]).size();
        assert!((area_m2 - 1_236_431.0).abs() < 100.0, "{area_m2}");
        assert!((perimeter_m - 4_447.8).abs() < 0.5, "{perimeter_m}");
        let mut ring = rectangle(0.0, 0.0, 10.0, 10.0);
        let whole = ring.size().area_m2;
        ring.0.push(rectangle(2.0, 2.0, 5.0, 5.0).0.remove(0));
        assert!((ring.size().area_m2 / whole - 0.75).abs() < 0.001);
    }

    #[test]
    fn edges_are_inside_and_touching_is_not_overlapping() {
        let quadrant = rectangle(0.0, 0.0, 10.0, 10.0);
        assert!(quadrant.covers(&rectangle(0.0, 0.0, 5.0, 10.0)));
        assert!(!quadrant.covers(&rectangle(6.0, 0.0, 5.0, 5.0)));
        assert!(quadrant.holds(quadrant.0[0][0]) && !quadrant.holds([-99.1001, 19.405]));
        assert!(!quadrant.overlaps(&rectangle(10.0, 0.0, 10.0, 10.0)));
        assert!(quadrant.overlaps(&rectangle(9.0, 9.0, 10.0, 10.0)));
        assert!(!quadrant.overlaps(&rectangle(50.0, 0.0, 10.0, 10.0)));
        // A corner clicked a few centimeters beyond the edge.
        let mut near = rectangle(0.0, 0.0, 5.0, 5.0);
        near.0[0][3][0] -= 0.000_001;
        assert!(quadrant.covers(&near));
        let mut holed = quadrant.clone();
        holed.0.push(rectangle(2.0, 2.0, 5.0, 5.0).0.remove(0));
        assert!(!holed.holds([-99.1 + 0.004, 19.404]) && !holed.covers(&rectangle(3.0, 3.0, 2.0, 2.0)));
        assert!(holed.holds(holed.middle()));
    }

    #[test]
    fn proposals_stay_inside_what_is_free() {
        let quadrant = rectangle(0.0, 0.0, 10.0, 10.0);
        let block = rectangle(0.0, 0.0, 4.0, 10.0);
        let free = quadrant.free(std::slice::from_ref(&block));
        assert_eq!(free.len(), 1);
        assert!(quadrant.covers(&free[0]) && !free[0].overlaps(&block));
        assert!(quadrant.free(std::slice::from_ref(&quadrant)).is_empty());
        let points = block.four_points();
        assert_eq!(points.len(), 4);
        assert!(points.iter().all(|p| block.holds(*p)));
        assert!(points.iter().enumerate().all(|(i, a)| points[..i].iter().all(|b| distance_m(*a, *b) > 50.0)));
    }
}
