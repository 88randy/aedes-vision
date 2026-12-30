//! Sends by email the notices that nobody saw on the web, together in one letter for each person.

use std::time::Duration;

use aedes_domain::region::Language;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    App, db,
    mail::{self, About, Letter, Outcome},
    notices,
};

const REST: Duration = Duration::from_secs(60);
/// After a failure of the mail service.
const LONG_REST: Duration = Duration::from_secs(10 * 60);
/// So many failures in a row are of the mail service, not of the addresses.
const PATIENCE: usize = 3;

/// A failure waits for the next turn.
pub async fn keep_writing(app: App) {
    if !app.writes_letters() {
        return;
    }
    loop {
        let rest = match write(&app).await {
            Ok(true) => REST,
            Ok(false) => LONG_REST,
            Err(error) => {
                tracing::error!(%error, "notices were not sent by email");
                REST
            }
        };
        tokio::time::sleep(rest).await;
    }
}

#[derive(sqlx::FromRow)]
struct Reader {
    id: Uuid,
    email: String,
    display_name: String,
    since: OffsetDateTime,
}

/// Whether every letter went out. The order changes every time, so nobody waits behind a bad address.
pub async fn write(app: &App) -> sqlx::Result<bool> {
    let organizations: Vec<Uuid> =
        sqlx::query_scalar("select id from organization_ids() id order by random()").fetch_all(&app.pool).await?;
    let (mut all, mut in_a_row) = (true, 0);
    // A wrong password looks like a wrong address, until a letter for someone else goes out.
    let mut unsure = Vec::new();
    for organization in organizations {
        let mut tx = db::begin(&app.pool, Uuid::nil(), Some(organization)).await?;
        let readers = waiting(&mut tx).await?;
        let (name, language) = mail::heading(&mut tx).await?;
        tx.commit().await?;
        for reader in readers {
            let (id, outcome) = (reader.id, write_one(app, organization, &name, language, reader).await?);
            let Some((newest, outcome)) = outcome else { continue };
            if outcome == Outcome::Sent {
                in_a_row = 0;
                unsure.push((organization, id, newest));
                for (organization, reader, newest) in unsure.drain(..) {
                    done(app, organization, reader, newest).await?;
                }
                continue;
            }
            all = false;
            in_a_row += 1;
            if in_a_row == PATIENCE {
                return Ok(false);
            }
            if outcome == Outcome::Refused {
                unsure.push((organization, id, newest));
            }
        }
    }
    Ok(all)
}

/// Who has something urgent, or something that has been there for ten minutes, that they have not seen. The field
/// staff hears on the phone. Notices older than a day stay on the web, for when the mail service comes back.
async fn waiting(conn: &mut PgConnection) -> sqlx::Result<Vec<Reader>> {
    sqlx::query_as(
        "select m.id, u.email, u.display_name, s.since
         from membership m
         join app_user u on u.id = m.user_id
         join organization o on o.organization_id = m.organization_id
         cross join lateral (
             select greatest(m.notices_seen_at, m.notices_emailed_at, now() - interval '1 day') as since) s
         where m.wants_email and m.is_active and u.is_active and m.role <> 'field' and o.suspended_at is null
           and exists (select 1 from notices_of(m.id, s.since) n
                       where n.is_urgent or n.at < now() - interval '10 minutes')
         order by random()",
    )
    .fetch_all(conn)
    .await
}

async fn write_one(
    app: &App,
    organization: Uuid,
    name: &str,
    language: Language,
    reader: Reader,
) -> sqlx::Result<Option<(OffsetDateTime, Outcome)>> {
    let mut tx = db::begin(&app.pool, Uuid::nil(), Some(organization)).await?;
    let rows = notices::of(&mut tx, reader.id, reader.since).await?;
    tx.commit().await?;
    let Some(newest) = rows.first().map(|row| row.at) else { return Ok(None) };
    let news = rows.into_iter().map(|row| row.read().2).collect();
    let about = About::News { organization: name.to_owned(), news };
    let letter = Letter { email: reader.email, name: reader.display_name, language, about };
    Ok(Some((newest, app.post(letter).await)))
}

/// These notices do not go by email again.
async fn done(app: &App, organization: Uuid, reader: Uuid, newest: OffsetDateTime) -> sqlx::Result<()> {
    let mut tx = db::begin(&app.pool, Uuid::nil(), Some(organization)).await?;
    sqlx::query("update membership set notices_emailed_at = greatest(notices_emailed_at, $2) where id = $1")
        .bind(reader)
        .bind(newest)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}
