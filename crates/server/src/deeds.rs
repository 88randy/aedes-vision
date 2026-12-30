//! Who did what in the organization, for its admins.

use aedes_domain::{
    access::Role,
    deeds::{Area, Deed, Done},
    filters::Page,
};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use serde::Deserialize;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{App, auth::Member, error::Result, filters::OrNone};

pub fn routes() -> Router<App> {
    Router::new().route("/deeds", get(list)).route("/deeds/people", get(people))
}

#[derive(Deserialize)]
struct Search {
    text: Option<String>,
    from: Option<Date>,
    to: Option<Date>,
    area: Option<Area>,
    person: Option<OrNone>,
    after: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct DoneRow {
    id: Uuid,
    created_at: OffsetDateTime,
    person: Option<String>,
    action: String,
    about: Option<String>,
}

impl DoneRow {
    fn read(self) -> Option<Done> {
        let Self { id, created_at: at, person, action, about } = self;
        Some(Done { id, at, person, deed: Deed::parse(&action)?, about })
    }
}

async fn list(State(app): State<App>, member: Member, Query(search): Query<Search>) -> Result<Json<Page<Done>>> {
    member.require(&[Role::Admin])?;
    let wanted = Deed::ALL.iter().filter(|deed| search.area.is_none_or(|area| deed.area() == area));
    let person = search.person.unwrap_or_default();
    let mut tx = member.begin(&app).await?;
    let rows: Vec<DoneRow> = sqlx::query_as(
        "select a.id, a.created_at, u.display_name as person, a.action, d.about
         from audit_event a
         join organization o on o.organization_id = a.organization_id
         -- Only members can be seen from inside.
         left join app_user u on u.id = a.actor_id
         -- Before it was for everything, it was only for people.
         cross join lateral (select coalesce(a.detail->>'about', a.detail->>'person') as about) d
         where a.organization_id = $1 and a.action = any($2)
           and is_found($3, u.display_name, d.about)
           and ($4::date is null or a.created_at >= $4::date::timestamp at time zone o.time_zone)
           and ($5::date is null or a.created_at < ($5::date + 1)::timestamp at time zone o.time_zone)
           and ($6::uuid is null or a.actor_id = $6) and (not $7 or u.id is null)
           and ($8::uuid is null or (a.created_at, a.id) < (select l.created_at, l.id from audit_event l where l.id = $8))
         order by a.created_at desc, a.id desc limit $9",
    )
    .bind(member.organization)
    .bind(wanted.map(|deed| deed.as_str()).collect::<Vec<_>>())
    .bind(search.text)
    .bind(search.from)
    .bind(search.to)
    .bind(person.id)
    .bind(person.none)
    .bind(search.after)
    .bind(Page::<Done>::SIZE as i64 + 1)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(Page::of(rows.into_iter().filter_map(DoneRow::read).collect(), |done| done.id)))
}

/// Everyone who has been in the organization, by name.
async fn people(State(app): State<App>, member: Member) -> Result<Json<Vec<(Uuid, String)>>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let people = sqlx::query_as(
        "select u.id, u.display_name from membership m join app_user u on u.id = m.user_id
         where m.organization_id = $1 order by lower(u.display_name), u.id",
    )
    .bind(member.organization)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(people))
}
