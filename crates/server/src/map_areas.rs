//! Where the map needs streets: around every center, in any country.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{db, error::Result};

/// Squares of a tenth of a degree, about 11 km.
const PER_DEGREE: i32 = 10;
/// How many squares to each side of a place.
const AROUND: i32 = 2;

/// The surroundings of the centers that work, as GeoJSON. Each one is around its points and where its map opens.
pub async fn read(pool: &PgPool) -> Result<Value> {
    let organizations: Vec<Uuid> =
        sqlx::query_scalar("select organization_id from organization").fetch_all(pool).await?;
    let mut places = Vec::new();
    for organization in organizations {
        let mut tx = db::begin(pool, Uuid::nil(), Some(organization)).await?;
        let found: Vec<(f64, f64)> = sqlx::query_as(
            "select x.longitude, x.latitude
             from center c
             cross join lateral (
                 select c.home_longitude as longitude, c.home_latitude as latitude where c.home_latitude is not null
                 union all select longitude, latitude from sampling_point where center_id = c.id
                 union all select longitude, latitude from release_point where center_id = c.id) x
             where c.organization_id = $1 and c.is_active",
        )
        .bind(organization)
        .fetch_all(&mut *tx)
        .await?;
        places.extend(found);
    }
    Ok(around(&places))
}

/// Squares that do not overlap, so places that are close share theirs.
fn around(places: &[(f64, f64)]) -> Value {
    #[expect(clippy::cast_possible_truncation, reason = "a circle has few degrees")]
    let square = |degrees: f64| (degrees * f64::from(PER_DEGREE)).floor() as i32;
    let mut squares = BTreeSet::new();
    for &(longitude, latitude) in places {
        for x in square(longitude) - AROUND..=square(longitude) + AROUND {
            for y in square(latitude) - AROUND..=square(latitude) + AROUND {
                if (-180 * PER_DEGREE..180 * PER_DEGREE).contains(&x) {
                    squares.insert((x, y));
                }
            }
        }
    }
    let degrees = |square: i32| f64::from(square) / f64::from(PER_DEGREE);
    let polygons: Vec<Value> = squares
        .into_iter()
        .map(|(x, y)| {
            let (west, south, east, north) = (degrees(x), degrees(y), degrees(x + 1), degrees(y + 1));
            json!([[[west, south], [east, south], [east, north], [west, north], [west, south]]])
        })
        .collect();
    json!({ "type": "MultiPolygon", "coordinates": polygons })
}

#[cfg(test)]
mod tests {
    use super::around;

    fn squares(places: &[(f64, f64)]) -> usize {
        around(places)["coordinates"].as_array().map_or(0, Vec::len)
    }

    #[test]
    fn each_city_has_its_squares_and_neighbors_share_them() {
        let (mexico, bogota) = ((-99.17, 19.41), (-74.08, 4.65));
        assert_eq!(squares(&[]), 0);
        assert_eq!(squares(&[mexico]), 25);
        assert_eq!(squares(&[mexico, (-99.171, 19.412)]), 25);
        assert_eq!(squares(&[mexico, bogota]), 50);
        // Next to the line where the date changes.
        assert_eq!(squares(&[(179.95, -17.05)]), 15);
    }

    #[test]
    fn the_first_corner_is_southwest_of_the_place() {
        let area = around(&[(-74.08, 4.65)]);
        assert_eq!(area["coordinates"][0][0][0], serde_json::json!([-74.3, 4.4]));
    }
}
