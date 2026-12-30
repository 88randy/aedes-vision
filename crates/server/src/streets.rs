//! Downloads the streets around the centers by itself, in any country, when someone saves a new place.
//!
//! There is one file for everyone: the world from far away, and the streets near each center.

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

use aedes_domain::{access::Role, streets::Streets as State};
use axum::{Json, Router, extract, routing::get};
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::{OffsetDateTime, macros::format_description};
use tokio::{process::Command, sync::Notify};
use uuid::Uuid;

use crate::{App, auth::Member, db, error::Result};

/// Squares of a tenth of a degree, about 11 km.
const PER_DEGREE: i32 = 10;
/// How many squares to each side of a place.
const AROUND: i32 = 2;
/// A center larger than this has a point in the wrong place.
const MOST_IN_CENTER: usize = 200;
/// About eighty cities, 3 GB.
const MOST: usize = 2000;
/// Changes made by another program are noticed this often, and a failure is tried again.
const TURN: Duration = Duration::from_secs(60);
/// After several failures.
const LONGEST_REST: Duration = Duration::from_secs(60 * 60);
const OLD: Duration = Duration::from_secs(90 * 24 * 60 * 60);
const LONGEST: Duration = Duration::from_secs(30 * 60);
const WORLD_ZOOM: u8 = 5;
/// Protomaps publishes the whole world each day, and keeps only the last days.
pub const SOURCE: &str = "https://build.protomaps.com/{day}.pmtiles";

type Squares = BTreeSet<(i32, i32)>;

pub struct Streets {
    /// The `pmtiles` program, which takes a part of a remote file.
    tool: PathBuf,
    source: String,
    directory: PathBuf,
    covered: Mutex<Squares>,
    has_failed: AtomicBool,
    changed: Notify,
}

impl Streets {
    pub fn new(tool: PathBuf, source: String, directory: PathBuf) -> Self {
        let has_map = directory.join("map.pmtiles").exists();
        let covered = has_map.then(|| std::fs::read(directory.join("areas.json")).ok()).flatten();
        let covered = covered.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        Self {
            tool,
            source,
            directory,
            covered: Mutex::new(covered),
            has_failed: AtomicBool::new(false),
            changed: Notify::new(),
        }
    }

    fn covered(&self) -> MutexGuard<'_, Squares> {
        self.covered.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Something moved, or a person asks to try again.
    pub fn look(&self) {
        self.has_failed.store(false, Ordering::Relaxed);
        self.changed.notify_one();
    }

    fn is_current(&self, needed: &Squares) -> bool {
        let age = std::fs::metadata(self.directory.join("map.pmtiles")).and_then(|file| file.modified());
        let is_recent = age.is_ok_and(|at| SystemTime::now().duration_since(at).unwrap_or_default() < OLD);
        is_recent && *self.covered() == *needed && self.directory.join("areas.json").exists()
    }

    async fn download(&self, needed: Squares) -> io::Result<()> {
        let areas = self.directory.join("areas.geojson");
        tokio::fs::write(&areas, shape(&needed).to_string()).await?;
        // The one of today can be missing.
        let mut result = Ok(());
        for ago in 1..=3 {
            let day = OffsetDateTime::now_utc() - time::Duration::days(ago);
            let day = day.format(format_description!("[year][month][day]")).map_err(io::Error::other)?;
            result = self.bring(&self.source.replace("{day}", &day), &areas, !needed.is_empty()).await;
            if result.is_ok() {
                break;
            }
        }
        result?;
        tokio::fs::write(self.directory.join("areas.json"), serde_json::to_vec(&needed)?).await?;
        *self.covered() = needed;
        Ok(())
    }

    /// The file changes at once, so nobody sees half a map.
    async fn bring(&self, source: &str, areas: &Path, has_areas: bool) -> io::Result<()> {
        let [world, near, whole] =
            ["world", "near", "whole"].map(|name| self.directory.join(name).with_extension("part"));
        let text = |path: &Path| path.display().to_string();
        let maxzoom = format!("--maxzoom={WORLD_ZOOM}");
        self.run(&["extract", source, &text(&world), &maxzoom]).await?;
        let ready = if has_areas {
            let (region, minzoom) = (format!("--region={}", text(areas)), format!("--minzoom={}", WORLD_ZOOM + 1));
            self.run(&["extract", source, &text(&near), &region, &minzoom, "--maxzoom=15"]).await?;
            self.run(&["merge", &text(&world), &text(&near), &text(&whole)]).await?;
            &whole
        } else {
            &world
        };
        tokio::fs::rename(ready, self.directory.join("map.pmtiles")).await?;
        for part in [&world, &near] {
            // Without the merge, one was renamed and the other never existed.
            let _ = tokio::fs::remove_file(part).await;
        }
        Ok(())
    }

    async fn run(&self, arguments: &[&str]) -> io::Result<()> {
        let mut command = Command::new(&self.tool);
        command.args(arguments).stdin(Stdio::null()).kill_on_drop(true);
        let output = tokio::time::timeout(LONGEST, command.output()).await.map_err(io::Error::other)??;
        if output.status.success() {
            return Ok(());
        }
        // It says why in the last line, after its progress.
        let said = [output.stdout, output.stderr].concat();
        let said = String::from_utf8_lossy(&said);
        let why = said.split(['\n', '\r']).rfind(|line| !line.trim().is_empty()).unwrap_or("without a reason");
        Err(io::Error::other(why.to_owned()))
    }
}

/// Without the program there is nothing to do.
pub async fn keep_current(app: App) {
    let Some(streets) = &app.streets else { return };
    let mut rest = TURN;
    loop {
        rest = match update(&app).await {
            Ok(()) => TURN,
            Err(error) => {
                tracing::error!(%error, "the streets were not brought");
                streets.has_failed.store(true, Ordering::Relaxed);
                // Each try can download tens of megabytes. A person can ask for one at any time.
                (rest * 2).min(LONGEST_REST)
            }
        };
        let _ = tokio::time::timeout(rest, streets.changed.notified()).await;
    }
}

pub async fn update(app: &App) -> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let Some(streets) = &app.streets else { return Ok(()) };
    let organizations: Vec<Uuid> = sqlx::query_scalar("select organization_ids()").fetch_all(&app.pool).await?;
    let (mut needed, mut result) = (Squares::new(), Ok(()));
    for organization in organizations {
        let mut tx = db::begin(&app.pool, Uuid::nil(), Some(organization)).await?;
        let mut more = squares_of(&mut tx).await?;
        if needed.len() + more.len() > MOST {
            // One organization does not leave the others without streets.
            result = Err(format!("the streets of {organization} do not fit").into());
        } else {
            needed.append(&mut more);
        }
    }
    if !streets.is_current(&needed) {
        let squares = needed.len();
        streets.download(needed).await?;
        tracing::info!(squares, "streets brought");
    }
    streets.has_failed.store(false, Ordering::Relaxed);
    result
}

/// Around the points of each center that works, and where its map opens.
async fn squares_of(conn: &mut PgConnection) -> sqlx::Result<Squares> {
    let places: Vec<(Uuid, bool, f64, f64)> = sqlx::query_as(
        "select c.id, x.is_home, x.longitude, x.latitude
         from center c
         cross join lateral (
             select true as is_home, c.home_longitude as longitude, c.home_latitude as latitude
                 where c.home_latitude is not null
             union all select false, longitude, latitude from sampling_point where center_id = c.id and is_active
             union all select false, longitude, latitude from release_point where center_id = c.id and is_active) x
         where c.organization_id = app_organization_id() and c.is_active",
    )
    .fetch_all(conn)
    .await?;
    let mut centers = BTreeMap::<Uuid, (Squares, Squares)>::new();
    for (center, is_home, longitude, latitude) in places {
        let (home, all) = centers.entry(center).or_default();
        let mut near = around(longitude, latitude);
        if is_home {
            home.extend(&near);
        }
        all.append(&mut near);
    }
    let mut squares = Squares::new();
    for (center, (mut home, mut all)) in centers {
        if all.len() > MOST_IN_CENTER {
            tracing::warn!(%center, squares = all.len(), "the points are too far apart, they have no streets");
            squares.append(&mut home);
        } else {
            squares.append(&mut all);
        }
    }
    Ok(squares)
}

/// The first center that works and has neither a place nor points.
async fn unplaced(conn: &mut PgConnection) -> sqlx::Result<Option<(Uuid, String)>> {
    sqlx::query_as(
        "select c.id, c.name from center c
         where c.organization_id = app_organization_id() and c.is_active and c.home_latitude is null
             and not exists (select from sampling_point where center_id = c.id and is_active)
             and not exists (select from release_point where center_id = c.id and is_active)
         order by c.name limit 1",
    )
    .fetch_optional(conn)
    .await
}

fn around(longitude: f64, latitude: f64) -> Squares {
    #[expect(clippy::cast_possible_truncation, reason = "a circle has few degrees")]
    let square = |degrees: f64| (degrees * f64::from(PER_DEGREE)).floor() as i32;
    let near = |at: f64| square(at) - AROUND..=square(at) + AROUND;
    let is_on_earth = |x: &i32| (-180 * PER_DEGREE..180 * PER_DEGREE).contains(x);
    near(longitude).filter(is_on_earth).flat_map(|x| near(latitude).map(move |y| (x, y))).collect()
}

/// As GeoJSON. The squares do not overlap.
fn shape(squares: &Squares) -> Value {
    let degrees = |square: i32| f64::from(square) / f64::from(PER_DEGREE);
    let polygon = |&(x, y): &(i32, i32)| {
        let (west, south, east, north) = (degrees(x), degrees(y), degrees(x + 1), degrees(y + 1));
        json!([[[west, south], [east, south], [east, north], [west, north], [west, south]]])
    };
    json!({ "type": "MultiPolygon", "coordinates": squares.iter().map(polygon).collect::<Vec<_>>() })
}

pub fn routes() -> Router<App> {
    Router::new().route("/streets", get(read).post(retry))
}

async fn read(extract::State(app): extract::State<App>, member: Member) -> Result<Json<State>> {
    let Some(streets) = &app.streets else { return Ok(Json(State::Ready)) };
    let mut tx = member.begin(&app).await?;
    let needed = squares_of(&mut tx).await?;
    let is_covered = needed.is_subset(&streets.covered());
    if is_covered && let Some((id, name)) = unplaced(&mut tx).await? {
        return Ok(Json(State::Unplaced { id, name }));
    }
    Ok(Json(match streets.has_failed.load(Ordering::Relaxed) {
        _ if is_covered => State::Ready,
        true => State::Failed,
        false => State::Coming,
    }))
}

async fn retry(extract::State(app): extract::State<App>, member: Member) -> Result<Json<State>> {
    member.require(&[Role::Admin])?;
    app.look_at_streets();
    read(extract::State(app), member).await
}

#[cfg(test)]
mod tests {
    use super::{around, shape};

    #[test]
    fn close_places_share_their_squares() {
        let (mexico, bogota) = (around(-99.17, 19.41), around(-74.08, 4.65));
        assert_eq!(mexico.len(), 25);
        assert_eq!(mexico, around(-99.171, 19.412));
        assert!(mexico.is_disjoint(&bogota));
        // Next to the line where the date changes.
        assert_eq!(around(179.95, -17.05).len(), 15);
    }

    #[test]
    fn the_first_corner_is_southwest_of_the_place() {
        assert_eq!(shape(&around(-74.08, 4.65))["coordinates"][0][0][0], serde_json::json!([-74.3, 4.4]));
    }
}
