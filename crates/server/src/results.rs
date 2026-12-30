//! Readings of a center: on screen by week, and as a file.

use std::collections::HashMap;

use aedes_domain::{
    access::Role,
    deeds::Deed,
    region::Language,
    results::{Counted, Reading, ResultRow, TrendWeek, WeekResults},
};
use axum::{
    Json, Router,
    extract::{Query, State},
    response::Response,
    routing::get,
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result},
    filters::{OrNone, Part},
    sheet::{plain, sheet},
};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin];
const TREND_WEEKS: i64 = 12;

pub fn routes() -> Router<App> {
    Router::new().route("/results", get(week_results)).route("/results.csv", get(download))
}

#[derive(Deserialize)]
struct InWeek {
    center_id: Uuid,
    /// Any day of the week.
    on: Date,
    quadrant: Option<OrNone>,
    person: Option<Uuid>,
}

async fn week_results(
    State(app): State<App>,
    member: Member,
    Query(InWeek { center_id, on, quadrant, person }): Query<InWeek>,
) -> Result<Json<WeekResults>> {
    member.require(READERS)?;
    if !(2000..2200).contains(&on.year()) {
        return Err(ApiError::Invalid("invalid_period"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let part = Part { quadrant: quadrant.unwrap_or_default(), person };
    let start = db::week_start(&mut tx).await?.of(on);
    let rows = read(&mut tx, center_id, start, start + Duration::days(6), part).await?;
    let first = start - Duration::weeks(TREND_WEEKS - 1);
    let past = counted(&mut tx, center_id, first, start, part).await?;
    let trend = (0..TREND_WEEKS)
        .map(|n| first + Duration::weeks(n))
        .map(|start| TrendWeek { start, totals: past.get(&start).copied().unwrap_or_default() })
        .collect();
    Ok(Json(WeekResults { rows, trend }))
}

/// Ovitraps counted in each week, from the one that starts on `first` to the one that starts on `last`.
/// An ovitrap counts once a week, however many visits it had.
pub(crate) async fn counted(
    conn: &mut PgConnection,
    center: Uuid,
    first: Date,
    last: Date,
    part: Part,
) -> Result<HashMap<Date, Counted>> {
    let weeks: Vec<(Date, i64, i64, i64)> = sqlx::query_as(
        "select week, count(*), count(*) filter (where eggs > 0), sum(eggs)::bigint
         from (select day - (extract(dow from day)::integer - week_start + 7) % 7 as week, point_id, sum(eggs) as eggs
               from (select (v.happened_at at time zone o.time_zone)::date as day, o.week_start, v.point_id, c.eggs
                     from center_calendar o
                     join visit v on v.center_id = o.center_id
                      and v.happened_at >= $2::date::timestamp at time zone o.time_zone
                      and v.happened_at < ($3::date + 7)::timestamp at time zone o.time_zone
                     join egg_count c on c.visit_id = v.id and c.voided_at is null
                     join sampling_point p on p.id = v.point_id
                     left join area b on b.id = p.block_id
                     where o.center_id = $1 and v.voided_at is null
                       and ($4::uuid is null or b.quadrant_id = $4) and (not $5 or b.quadrant_id is null)
                       and ($6::uuid is null or v.membership_id = $6)) readings
               group by 1, 2) ovitraps
         group by 1",
    )
    .bind(center)
    .bind(first)
    .bind(last)
    .bind(part.quadrant.id)
    .bind(part.quadrant.none)
    .bind(part.person)
    .fetch_all(conn)
    .await?;
    Ok(weeks.into_iter().map(|(start, traps, positive, eggs)| (start, Counted { traps, positive, eggs })).collect())
}

/// Each visit belongs to the day it was made. The plan belongs to the day it was due, and is missing only
/// when nobody reached the point that week, whoever went and whatever the plan said.
pub(crate) async fn read(
    conn: &mut PgConnection,
    center: Uuid,
    from: Date,
    to: Date,
    part: Part,
) -> Result<Vec<ResultRow>> {
    let rows: Vec<Row> = sqlx::query_as(
        "select p.id as point_id, p.code, p.name, p.latitude, p.longitude, u.display_name, v.day, v.at,
                v.result, v.bag_code, v.eggs
         from (select v.point_id, v.membership_id, (v.happened_at at time zone o.time_zone)::date as day, v.happened_at as at,
                      v.result::text, v.bag_code, c.eggs
               from center_calendar o
               join visit v on v.center_id = o.center_id
                and v.happened_at >= $2::date::timestamp at time zone o.time_zone
                and v.happened_at < ($3::date + 1)::timestamp at time zone o.time_zone
               left join egg_count c on c.visit_id = v.id and c.voided_at is null
               where o.center_id = $1 and v.voided_at is null
               union all
               select a.point_id, a.membership_id, a.due_on, null,
                      case when a.due_on < app_today($1) then 'missed' else 'planned' end, null, null
               from assignment a join center_calendar o on o.center_id = a.center_id
               cross join lateral (select a.due_on - (extract(dow from a.due_on)::integer - o.week_start + 7) % 7 as start) week
               where a.center_id = $1 and a.cancelled_at is null and a.due_on between $2 and $3
                 and not exists (select 1 from visit v where v.assignment_id = a.id and v.voided_at is null)
                 and not exists (select 1 from visit v
                                 where v.point_id = a.point_id and v.voided_at is null and v.result <> 'closed'
                                   and v.happened_at >= week.start::timestamp at time zone o.time_zone
                                   and v.happened_at < (week.start + 7)::timestamp at time zone o.time_zone)) v
         join sampling_point p on p.id = v.point_id
         join membership m on m.id = v.membership_id
         join app_user u on u.id = m.user_id
         left join area b on b.id = p.block_id
         where ($4::uuid is null or b.quadrant_id = $4) and (not $5 or b.quadrant_id is null)
           and ($6::uuid is null or v.membership_id = $6)
         order by v.day, p.code",
    )
    .bind(center)
    .bind(from)
    .bind(to)
    .bind(part.quadrant.id)
    .bind(part.quadrant.none)
    .bind(part.person)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(Row::into_result).collect())
}

#[derive(sqlx::FromRow)]
struct Row {
    point_id: Uuid,
    code: String,
    name: String,
    latitude: f64,
    longitude: f64,
    display_name: String,
    day: Date,
    at: Option<OffsetDateTime>,
    result: String,
    bag_code: Option<String>,
    eggs: Option<i32>,
}

impl Row {
    fn into_result(self) -> ResultRow {
        let reading = match (self.result.as_str(), self.eggs) {
            ("planned", _) => Reading::Planned,
            ("missed", _) => Reading::Missed,
            ("closed", _) => Reading::Closed,
            ("damaged", _) => Reading::Damaged,
            ("lost", _) => Reading::Lost,
            ("installed", _) => Reading::Installed,
            ("removed", _) => Reading::Removed,
            (_, None) => Reading::Uncounted,
            (_, Some(eggs)) => Reading::Counted { eggs },
        };
        ResultRow {
            point_id: self.point_id,
            point_code: self.code,
            point_name: self.name,
            latitude: self.latitude,
            longitude: self.longitude,
            person_name: self.display_name,
            on: self.day,
            at: self.at,
            bag_code: self.bag_code,
            reading,
        }
    }
}

#[derive(Deserialize)]
struct Period {
    center_id: Uuid,
    from: Date,
    to: Date,
    quadrant: Option<OrNone>,
    person: Option<Uuid>,
    /// Of the words in the file.
    #[serde(default)]
    language: Language,
}

/// A file for people, so its words are in the language on screen.
async fn download(State(app): State<App>, member: Member, Query(period): Query<Period>) -> Result<Response> {
    let say = |es, en| period.language.pick(es, en);
    member.require(READERS)?;
    let valid = (2000..2200).contains(&period.from.year()) && (2000..2200).contains(&period.to.year());
    if !valid || period.to < period.from || period.to - period.from > Duration::days(366) {
        return Err(ApiError::Invalid("invalid_period"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, period.center_id).await?;
    let part = Part { quadrant: period.quadrant.unwrap_or_default(), person: period.person };
    let rows = read(&mut tx, period.center_id, period.from, period.to, part).await?;
    let first_day = db::week_start(&mut tx).await?;
    member.did_with(&mut tx, Deed::ResultsExported, "select name from center where id = $1", period.center_id).await?;
    tx.commit().await?;
    let header = [
        say("Semana", "Week"),
        say("Año", "Year"),
        say("Fecha", "Date"),
        say("Código", "Code"),
        say("Punto", "Point"),
        say("Latitud", "Latitude"),
        say("Longitud", "Longitude"),
        say("Persona", "Person"),
        say("Bolsa", "Bag"),
        say("Resultado", "Result"),
        say("Huevos", "Eggs"),
    ];
    let rows = rows.into_iter().map(|row| {
        let week = first_day.week(row.on);
        let (reading, eggs) = match row.reading {
            Reading::Planned => (say("Por visitar", "To visit"), None),
            Reading::Missed => (say("Sin visitar", "Not visited"), None),
            Reading::Closed => (say("Casa cerrada", "House closed"), None),
            Reading::Damaged => (say("Ovitrampa dañada", "Ovitrap damaged"), None),
            Reading::Lost => (say("Ovitrampa perdida", "Ovitrap missing"), None),
            Reading::Installed => (say("Ovitrampa instalada", "Ovitrap installed"), None),
            Reading::Removed => (say("Ovitrampa retirada", "Ovitrap removed"), None),
            Reading::Uncounted => (say("Sin contar", "Not counted"), None),
            Reading::Counted { eggs } => {
                (if eggs > 0 { say("Con huevos", "With eggs") } else { say("Sin huevos", "No eggs") }, Some(eggs))
            }
        };
        vec![
            week.number.to_string(),
            week.year.to_string(),
            row.on.to_string(),
            plain(row.point_code),
            plain(row.point_name),
            row.latitude.to_string(),
            row.longitude.to_string(),
            plain(row.person_name),
            plain(row.bag_code.unwrap_or_default()),
            reading.to_owned(),
            eggs.map(|n| n.to_string()).unwrap_or_default(),
        ]
    });
    sheet(say("resultados", "results"), &header, rows)
}
