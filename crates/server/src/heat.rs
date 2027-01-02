//! Heat spells seen in the weather of each center, and the rule that decides what counts as heat.

use aedes_domain::heat::{HeatDay, HeatRule, HeatSpell, spells};
use sqlx::{PgConnection, PgPool};
use time::Date;
use uuid::Uuid;

use crate::{db, error::Result};

/// Days looked at when a new spell is searched for: the weather service brings about this much back.
const PAST_DAYS: i32 = 92;

/// What this organization calls heat.
pub async fn read_rule(tx: &mut PgConnection) -> Result<HeatRule> {
    let (above_c, weeks_after): (Option<f64>, i32) =
        sqlx::query_as("select heat_above_c::float8, heat_weeks_after from organization").fetch_one(&mut *tx).await?;
    Ok(HeatRule { above_c, weeks_after })
}

/// The hottest reading of each day of a center, over a period. A day is as hot as its hottest corner.
pub async fn days(tx: &mut PgConnection, center: Uuid, from: Date, to: Date) -> Result<Vec<HeatDay>> {
    let rows: Vec<(Date, f32)> = sqlx::query_as(
        "select day, max(highest) from weather_day
         where center_id = $1 and day between $2 and $3 and not is_forecast group by 1 order by 1",
    )
    .bind(center)
    .bind(from)
    .bind(to)
    .fetch_all(&mut *tx)
    .await?;
    Ok(rows.into_iter().map(|(day, highest)| HeatDay { day, highest: f64::from(highest) }).collect())
}

/// The spells already on record for a center, oldest first.
pub async fn seen(tx: &mut PgConnection, center: Uuid) -> Result<Vec<HeatSpell>> {
    let rows: Vec<(Date, Date, f32)> =
        sqlx::query_as("select started_on, ended_on, highest from heat_spell where center_id = $1 order by started_on")
            .bind(center)
            .fetch_all(&mut *tx)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(started_on, ended_on, highest)| HeatSpell { started_on, ended_on, highest: f64::from(highest) })
        .collect())
}

/// Writes down the spells of the days just brought, so the supervisors hear about them once.
///
/// A spell that is still going on grows with the days that follow it; one that is already on record and has not
/// changed is left alone, and its notice is not sent again.
pub async fn note(pool: &PgPool, organization: Uuid, center: Uuid) -> std::result::Result<(), String> {
    let text = |e: sqlx::Error| e.to_string();
    let mut tx = db::begin(pool, Uuid::nil(), Some(organization)).await.map_err(text)?;
    let rule = read_rule(&mut tx).await.map_err(|e| e.to_string())?;
    let Some(above_c) = rule.above_c else { return tx.commit().await.map_err(text) };
    let today: Date =
        sqlx::query_scalar("select app_today($1)").bind(center).fetch_one(&mut *tx).await.map_err(text)?;
    let days = days(&mut tx, center, today - time::Duration::days(i64::from(PAST_DAYS)), today)
        .await
        .map_err(|e| e.to_string())?;
    for spell in spells(&days, rule) {
        sqlx::query(
            "insert into heat_spell (organization_id, center_id, started_on, ended_on, highest, above_c)
             values ($1, $2, $3, $4, $5, $6)
             on conflict (organization_id, center_id, started_on) do update
                set ended_on = greatest(heat_spell.ended_on, excluded.ended_on),
                    highest = greatest(heat_spell.highest, excluded.highest)
              where heat_spell.ended_on < excluded.ended_on or heat_spell.highest < excluded.highest",
        )
        .bind(organization)
        .bind(center)
        .bind(spell.started_on)
        .bind(spell.ended_on)
        .bind(spell.highest as f32)
        .bind(above_c as f32)
        .execute(&mut *tx)
        .await
        .map_err(text)?;
    }
    tx.commit().await.map_err(text)
}
