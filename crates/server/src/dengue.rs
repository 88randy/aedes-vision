//! Dengue in people: what a health authority shares for a zone, and what the national open data says about the
//! municipality around it. Counts only, never a patient.

mod mexico;

use aedes_domain::{
    access::Role,
    deeds::Deed,
    dengue::{CaseKind, Effort, Imported, NewWeek, Place, Report, Series, Source, Study, StudyArea, WeekCases},
    week::WeekStart,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    routing::{get, post, put},
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result},
};

pub use mexico::name_of;

const READERS: &[Role] = &[Role::Supervisor, Role::Admin];
const WRITERS: &[Role] = &[Role::Admin];
/// Weeks a screen asks for at once.
const SHOWN_WEEKS: i64 = 104;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/dengue", get(report))
        .route("/dengue/weeks", post(save_week))
        .route("/dengue/areas/{id}", put(set_study))
        .merge(mexico::routes())
}

/// Apart, because a national file is larger than any other request.
pub fn import_route() -> Router<App> {
    Router::new().route("/dengue/import", post(import))
}

#[derive(Deserialize)]
struct Asked {
    center_id: Uuid,
    /// The quadrant that receives the releases.
    #[serde(default)]
    area_id: Option<Uuid>,
    /// The quadrant it is compared with.
    #[serde(default)]
    control_id: Option<Uuid>,
}

async fn report(
    State(app): State<App>,
    member: Member,
    Query(Asked { center_id, area_id, control_id }): Query<Asked>,
) -> Result<Json<Report>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let places: Vec<StudyArea> = sqlx::query_as::<_, AreaRow>(
        "select a.id, a.code, a.is_control, a.releases_start_on, a.residents,
                (select count(*) from dengue_week w where w.area_id = a.id) as weeks_with_cases
         from area_now a where a.center_id = $1 and a.kind = 'quadrant' and a.is_active
         order by length(a.code), a.code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(AreaRow::study)
    .collect();
    let municipality: Option<String> =
        sqlx::query_scalar("select municipality from center where id = $1").bind(center_id).fetch_one(&mut *tx).await?;
    // Without a choice, the screen opens on the first zone that has cases, and on the control of that center.
    let zone = area_id
        .or_else(|| places.iter().find(|area| !area.is_control && area.weeks_with_cases > 0).map(|area| area.id));
    let control = control_id.or_else(|| places.iter().find(|area| area.is_control).map(|area| area.id));
    let control = control.filter(|id| zone != Some(*id));
    let effort = effort_of(&mut tx, &app, member.organization, zone, control).await?;
    let zone = match zone {
        Some(id) => series_of_area(&mut tx, &places, id).await?,
        None => None,
    };
    let control = match control {
        Some(id) => series_of_area(&mut tx, &places, id).await?,
        None => None,
    };
    let around = match &municipality {
        Some(key) => series_of_municipality(&mut tx, key).await?,
        None => None,
    };
    tx.commit().await?;
    let municipality_name = municipality.as_deref().and_then(name_of).map(ToOwned::to_owned);
    Ok(Json(Report { zone, control, municipality: around, places, municipality_name, effort }))
}

/// How densely each of the two compared zones is monitored, and what counts as too far apart.
async fn effort_of(
    conn: &mut PgConnection,
    _app: &App,
    organization: Uuid,
    zone: Option<Uuid>,
    control: Option<Uuid>,
) -> Result<Effort> {
    let gap_percent: i32 =
        sqlx::query_scalar("select density_gap_percent from organization where organization_id = $1")
            .bind(organization)
            .fetch_one(&mut *conn)
            .await?;
    let rows: Vec<(Uuid, f64, i32)> = sqlx::query_as(
        "select a.id, a.area_m2, count(p.id) filter (where p.is_active)::int
         from area_now a
         left join area b on b.quadrant_id = a.id
         left join sampling_point p on p.block_id = b.id
         where a.id = any($1) group by a.id, a.area_m2",
    )
    .bind([zone, control].into_iter().flatten().collect::<Vec<Uuid>>())
    .fetch_all(&mut *conn)
    .await?;
    let density = |of: Option<Uuid>| {
        let (_, area_m2, points) = rows.iter().find(|(id, _, _)| Some(*id) == of)?;
        let km2 = area_m2 / 1_000_000.0;
        (km2 > 0.0).then(|| f64::from(*points) / km2)
    };
    Ok(Effort { zone_per_km2: density(zone), control_per_km2: density(control), gap_percent })
}

async fn weeks_of(conn: &mut PgConnection, of_area: Option<Uuid>, municipality: Option<&str>) -> Result<Vec<Row>> {
    let rows = sqlx::query_as::<_, Row>(
        "select week_start, epi_year, epi_week, cases, local_cases, imported_cases, hospitalised, deaths,
                fogging, residents, source::text, case_kind::text, as_of
         from dengue_week
         where ($1::uuid is null or area_id = $1) and ($2::text is null or municipality = $2)
         order by week_start desc limit $3",
    )
    .bind(of_area)
    .bind(municipality)
    .bind(SHOWN_WEEKS)
    .fetch_all(conn)
    .await?;
    Ok(rows)
}

/// A quadrant as the database has it.
#[derive(sqlx::FromRow)]
struct AreaRow {
    id: Uuid,
    code: String,
    is_control: bool,
    releases_start_on: Option<Date>,
    residents: Option<i32>,
    weeks_with_cases: i64,
}

impl AreaRow {
    fn study(self) -> StudyArea {
        let Self { id, code, is_control, releases_start_on, residents, weeks_with_cases } = self;
        StudyArea { id, code, is_control, releases_start_on, residents, weeks_with_cases }
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    week_start: Date,
    epi_year: i16,
    epi_week: i16,
    cases: i32,
    local_cases: Option<i32>,
    imported_cases: Option<i32>,
    hospitalised: Option<i32>,
    deaths: Option<i32>,
    fogging: Option<i32>,
    residents: Option<i32>,
    source: String,
    case_kind: String,
    as_of: Date,
}

impl Row {
    fn week(&self) -> WeekCases {
        WeekCases {
            week_start: self.week_start,
            epi_year: self.epi_year,
            epi_week: self.epi_week,
            cases: self.cases,
            local_cases: self.local_cases,
            imported_cases: self.imported_cases,
            hospitalised: self.hospitalised,
            deaths: self.deaths,
            fogging: self.fogging,
            residents: self.residents,
        }
    }
}

/// The newest week decides how the series is labelled, so a number never says more than its source does.
fn series(place: Place, name: String, rows: Vec<Row>) -> Option<Series> {
    let newest = rows.first()?;
    let (source, case_kind, as_of) =
        (Source::parse(&newest.source)?, CaseKind::parse(&newest.case_kind)?, rows.iter().map(|row| row.as_of).max()?);
    let mut weeks: Vec<WeekCases> = rows.iter().map(Row::week).collect();
    weeks.reverse();
    Some(Series { place, name, is_control: false, releases_start_on: None, source, case_kind, as_of, weeks })
}

async fn series_of_area(conn: &mut PgConnection, places: &[StudyArea], id: Uuid) -> Result<Option<Series>> {
    let Some(area) = places.iter().find(|area| area.id == id) else {
        return Err(ApiError::NotFound);
    };
    let rows = weeks_of(conn, Some(id), None).await?;
    Ok(series(Place::Area(id), area.code.clone(), rows).map(|found| Series {
        is_control: area.is_control,
        releases_start_on: area.releases_start_on,
        ..found
    }))
}

async fn series_of_municipality(conn: &mut PgConnection, key: &str) -> Result<Option<Series>> {
    let rows = weeks_of(conn, None, Some(key)).await?;
    let name = name_of(key).unwrap_or(key).to_owned();
    Ok(series(Place::Municipality(key.to_owned()), name, rows))
}

/// What an admin sets on a quadrant: whether it is the control, when its releases began, and how many people live
/// there.
async fn set_study(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(study): Json<Study>,
) -> Result<Json<()>> {
    member.require(WRITERS)?;
    if !study.is_valid() {
        return Err(ApiError::Invalid("invalid_study"));
    }
    let mut tx = member.begin(&app).await?;
    db::lock_territory(&mut tx, member.organization).await?;
    let done =
        sqlx::query("update area set is_control = $2, releases_start_on = $3 where id = $1 and kind = 'quadrant'")
            .bind(id)
            .bind(study.is_control)
            .bind(study.releases_start_on)
            .execute(&mut *tx)
            .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    member.did_with(&mut tx, Deed::StudyAreaSet, "select code from area where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn save_week(State(app): State<App>, member: Member, Json(week): Json<NewWeek>) -> Result<Json<()>> {
    member.require(WRITERS)?;
    let today = OffsetDateTime::now_utc().date();
    if !week.is_valid(today) {
        return Err(ApiError::Invalid("invalid_week"));
    }
    let note = week.note.as_deref().map(str::trim).filter(|note| !note.is_empty()).map(ToOwned::to_owned);
    let mut tx = member.begin(&app).await?;
    let start = db::week_start(&mut tx).await?;
    let (area, municipality) = match &week.place {
        Place::Area(id) => {
            let exists: bool =
                sqlx::query_scalar("select exists (select 1 from area where id = $1 and kind = 'quadrant')")
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?;
            if !exists {
                return Err(ApiError::NotFound);
            }
            (Some(*id), None)
        }
        Place::Municipality(key) => {
            if name_of(key).is_none() {
                return Err(ApiError::Invalid("unknown_municipality"));
            }
            (None, Some(key.clone()))
        }
    };
    // A zone count comes from whoever shares it; the national file has its own way in.
    save(
        &mut tx,
        member.membership,
        &week,
        start,
        area,
        municipality.as_deref(),
        Source::HealthAuthority,
        note.as_deref(),
    )
    .await?;
    member.did(&mut tx, Deed::DengueSaved).await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// One week of one place. Saving the same week again restates it, as the source itself does.
#[allow(clippy::too_many_arguments)]
async fn save(
    conn: &mut PgConnection,
    membership: Uuid,
    week: &NewWeek,
    start: WeekStart,
    area: Option<Uuid>,
    municipality: Option<&str>,
    source: Source,
    note: Option<&str>,
) -> Result<()> {
    let first = start.of(week.day);
    let epi = start.week(week.day);
    sqlx::query(
        "insert into dengue_week (id, organization_id, area_id, municipality, week_start, epi_year, epi_week,
                cases, local_cases, imported_cases, hospitalised, deaths, fogging, residents, source, case_kind,
                as_of, note, created_by)
         values ($1, app_organization_id(), $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14::dengue_source,
                $15::dengue_case_kind, $16, $17, $18)
         on conflict (organization_id, coalesce(area_id, '00000000-0000-0000-0000-000000000000'::uuid),
                      coalesce(municipality, ''), week_start, case_kind)
         do update set cases = excluded.cases, local_cases = excluded.local_cases,
                imported_cases = excluded.imported_cases, hospitalised = excluded.hospitalised,
                deaths = excluded.deaths, fogging = excluded.fogging, residents = excluded.residents,
                as_of = excluded.as_of, note = excluded.note, updated_at = now()",
    )
    .bind(Uuid::now_v7())
    .bind(area)
    .bind(municipality)
    .bind(first)
    .bind(epi.year as i16)
    .bind(epi.number as i16)
    .bind(week.cases)
    .bind(week.local_cases)
    .bind(week.imported_cases)
    .bind(week.hospitalised)
    .bind(week.deaths)
    .bind(week.fogging)
    .bind(week.residents)
    .bind(source.as_str())
    .bind(week.case_kind.as_str())
    .bind(week.as_of)
    .bind(note)
    .bind(membership)
    .execute(conn)
    .await?;
    Ok(())
}

/// The national open data of Mexico, as the health ministry publishes it: one row per case, by municipality of
/// residence. Only the municipalities this organization follows are kept.
async fn import(State(app): State<App>, member: Member, file: Body) -> Result<Json<Imported>> {
    member.require(WRITERS)?;
    let mut tx = member.begin(&app).await?;
    let followed: Vec<String> =
        sqlx::query_scalar("select distinct municipality from center where municipality is not null")
            .fetch_all(&mut *tx)
            .await?;
    if followed.is_empty() {
        return Err(ApiError::Invalid("no_municipality_yet"));
    }
    let start = db::week_start(&mut tx).await?;
    let bytes = axum::body::to_bytes(file, mexico::MAX_FILE).await.map_err(|_| ApiError::Invalid("file_too_large"))?;
    let read = mexico::read(&bytes, &followed, start)?;
    let today = OffsetDateTime::now_utc().date();
    for week in &read.weeks {
        if !week.is_valid(today) {
            return Err(ApiError::Invalid("invalid_week"));
        }
        let Place::Municipality(key) = &week.place else {
            return Err(ApiError::Invalid("invalid_week"));
        };
        save(&mut tx, member.membership, week, start, None, Some(key), Source::NationalOpenData, None).await?;
    }
    member.did(&mut tx, Deed::DengueImported).await?;
    tx.commit().await?;
    Ok(Json(read.summary()))
}
