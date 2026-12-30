//! Every query that touches organization data runs in a transaction opened here.

use aedes_domain::{deeds::Deed, week::WeekStart};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

pub type Tx = Transaction<'static, Postgres>;

/// Sets the person, and optionally the organization, for this transaction only.
pub async fn begin(pool: &PgPool, user: Uuid, organization: Option<Uuid>) -> sqlx::Result<Tx> {
    let mut tx = pool.begin().await?;
    identify(&mut tx, user, organization).await?;
    Ok(tx)
}

pub async fn identify(conn: &mut PgConnection, user: Uuid, organization: Option<Uuid>) -> sqlx::Result<()> {
    sqlx::query("select set_config('app.user_id', $1, true), set_config('app.organization_id', $2, true)")
        .bind(user.to_string())
        .bind(organization.map(|id| id.to_string()).unwrap_or_default())
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn week_start(conn: &mut PgConnection) -> sqlx::Result<WeekStart> {
    let query = "select week_start from organization where organization_id = app_organization_id()";
    Ok(WeekStart::from_number(sqlx::query_scalar(query).fetch_one(conn).await?))
}

/// Changes to the people of an organization happen one at a time. Taken before any other lock.
pub async fn lock_people(conn: &mut PgConnection, organization: Uuid) -> sqlx::Result<()> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(organization.to_string())
        .execute(conn)
        .await?;
    Ok(())
}

/// The map of an organization changes one save at a time, because each one is checked against the rest.
pub async fn lock_territory(conn: &mut PgConnection, organization: Uuid) -> sqlx::Result<()> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 1))")
        .bind(organization.to_string())
        .execute(conn)
        .await?;
    Ok(())
}

/// The people and the points stay as they are until the end, for whoever plans with them. Several can plan at once.
pub async fn hold_people_and_points(conn: &mut PgConnection, organization: Uuid) -> sqlx::Result<()> {
    for which in [0_i64, 1] {
        sqlx::query("select pg_advisory_xact_lock_shared(hashtextextended($1, $2))")
            .bind(organization.to_string())
            .bind(which)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Goods of an organization move one operation at a time, so nobody takes what someone else just took.
pub async fn lock_inventory(conn: &mut PgConnection, organization: Uuid) -> sqlx::Result<()> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 2))")
        .bind(organization.to_string())
        .execute(conn)
        .await?;
    Ok(())
}

/// The records of a person are saved one request at a time, so a retry finds what the first one saved.
pub async fn lock_records(conn: &mut PgConnection, person: Uuid) -> sqlx::Result<()> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 3))").bind(person.to_string()).execute(conn).await?;
    Ok(())
}

/// What someone did in an organization, and to what: its code or its name as it is now.
pub async fn audit(
    conn: &mut PgConnection,
    organization: Uuid,
    actor: Uuid,
    deed: Deed,
    about: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query(
        "insert into audit_event (id, organization_id, actor_id, action, detail)
         values ($1, $2, $3, $4, jsonb_strip_nulls(jsonb_build_object('about', $5::text)))",
    )
    .bind(Uuid::now_v7())
    .bind(organization)
    .bind(actor)
    .bind(deed.as_str())
    .bind(about)
    .execute(conn)
    .await?;
    Ok(())
}

/// What someone did with their own account, which belongs to no organization.
pub async fn audit_account(conn: &mut PgConnection, actor: Uuid, action: &str) -> sqlx::Result<()> {
    sqlx::query("insert into audit_event (id, actor_id, action) values ($1, $2, $3)")
        .bind(Uuid::now_v7())
        .bind(actor)
        .bind(action)
        .execute(conn)
        .await?;
    Ok(())
}

/// Refuses to start with a role that could ignore the isolation policies.
pub async fn check_role(pool: &PgPool) -> Result<(), String> {
    let (role, unsafe_role): (String, bool) = sqlx::query_as(
        "select session_user::text,
                exists (select 1 from pg_roles r
                        where pg_has_role(session_user, r.oid, 'MEMBER')
                          and (rolsuper or rolbypassrls
                               or exists (select 1 from pg_class where relowner = r.oid
                                          and relnamespace = 'public'::regnamespace)))",
    )
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    if unsafe_role {
        return Err(format!("database role {role} can bypass organization isolation; connect as aedes_app"));
    }
    Ok(())
}
