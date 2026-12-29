//! The cities of the world, to say where a center is without looking for it on the map.
//!
//! `cities.txt` has the ones with 5,000 people or more, the largest first: latitude, longitude,
//! country and names. It comes from GeoNames (CC BY 4.0), and the names in Spanish from Natural Earth.

use std::sync::LazyLock;

use aedes_domain::{access::City, text::plain};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use serde::Deserialize;

use crate::{App, auth::Member, error::Result};

const SHOWN: usize = 6;

struct Known {
    latitude: f64,
    longitude: f64,
    country: &'static str,
    /// Each name as it is written, and as it is searched.
    names: Vec<(&'static str, String)>,
}

static CITIES: LazyLock<Vec<Known>> = LazyLock::new(|| include_str!("cities.txt").lines().filter_map(read).collect());

fn read(line: &'static str) -> Option<Known> {
    let mut parts = line.split('\t');
    let (latitude, longitude) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    let country = parts.next()?;
    Some(Known { latitude, longitude, country, names: parts.map(|name| (name, plain(name))).collect() })
}

pub fn routes() -> Router<App> {
    Router::new().route("/cities", get(find))
}

#[derive(Deserialize)]
struct Search {
    name: String,
}

async fn find(State(app): State<App>, member: Member, Query(search): Query<Search>) -> Result<Json<Vec<City>>> {
    let mut tx = member.begin(&app).await?;
    let country: String =
        sqlx::query_scalar("select country from organization where organization_id = app_organization_id()")
            .fetch_one(&mut *tx)
            .await?;
    Ok(Json(named(&search.name, &country)))
}

/// The ones of the country of the organization go first, and then the largest.
fn named(search: &str, own: &str) -> Vec<City> {
    let search = plain(search);
    if search.chars().count() < 2 {
        return Vec::new();
    }
    let mut found: Vec<_> = CITIES
        .iter()
        .filter_map(|city| {
            let (name, _) = city.names.iter().find(|(_, name)| name.starts_with(&search))?;
            Some((city, *name))
        })
        .collect();
    found.sort_by_key(|(city, name)| (plain(name) != search, city.country != own));
    let city = |(city, name): (&Known, &str)| City {
        name: name.to_owned(),
        country: city.country.to_owned(),
        latitude: city.latitude,
        longitude: city.longitude,
    };
    found.into_iter().take(SHOWN).map(city).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(search: &str, own: &str) -> Option<(String, String)> {
        named(search, own).into_iter().next().map(|city| (city.name, city.country))
    }

    #[test]
    fn every_line_is_a_city() {
        assert_eq!(CITIES.len(), include_str!("cities.txt").lines().count());
        assert!(CITIES.iter().all(|c| c.latitude.abs() <= 85.0 && c.longitude.abs() <= 180.0 && !c.names.is_empty()));
    }

    #[test]
    fn a_city_is_found_as_people_write_it() {
        let is = |name: &str, country: &str| Some((name.to_owned(), country.to_owned()));
        assert_eq!(first("bogota", "MX"), is("Bogotá", "CO"));
        assert_eq!(first(" Ciudad de mex", "CO"), is("Ciudad de México", "MX"));
        assert_eq!(first("mexico city", "CO"), is("Mexico City", "MX"));
        assert_eq!(first("cdmx", "CO"), is("CDMX", "MX"));
    }

    #[test]
    fn the_own_country_goes_first() {
        assert_eq!(first("guadalajara", "MX").map(|c| c.1).as_deref(), Some("MX"));
        assert_eq!(first("guadalajara", "ES").map(|c| c.1).as_deref(), Some("ES"));
        assert!(named("a", "MX").is_empty());
        assert_eq!(named("san", "MX").len(), SHOWN);
    }
}
