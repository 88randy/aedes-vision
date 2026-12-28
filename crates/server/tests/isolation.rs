//! Proves that data never crosses organizations, using the role the server runs with.
#![allow(clippy::unwrap_used)]

use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use uuid::Uuid;

const APP_ROLE: &str = "aedes_app";

struct Org {
    id: Uuid,
    center: Uuid,
    membership: Uuid,
    user: Uuid,
}

async fn set(conn: &mut PgConnection, key: &str, value: &str) {
    sqlx::query("select set_config($1, $2, true)").bind(key).bind(value).execute(conn).await.unwrap();
}

async fn seed(pool: &PgPool, name: &str) -> Org {
    let org = Org { id: Uuid::now_v7(), center: Uuid::now_v7(), membership: Uuid::now_v7(), user: Uuid::now_v7() };
    let mut tx = pool.begin().await.unwrap();
    set(&mut tx, "app.organization_id", &org.id.to_string()).await;
    sqlx::query("insert into organization (organization_id, name) values ($1, $2)")
        .bind(org.id)
        .bind(name)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("insert into app_user (id, email, display_name) values ($1, $2, $3)")
        .bind(org.user)
        .bind(format!("{name}@example.test"))
        .bind(name)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("insert into center (id, organization_id, code, name) values ($1, $2, 'C1', $3)")
        .bind(org.center)
        .bind(org.id)
        .bind(name)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("insert into membership (id, organization_id, user_id, role) values ($1, $2, $3, 'supervisor')")
        .bind(org.membership)
        .bind(org.id)
        .bind(org.user)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("insert into membership_center (organization_id, membership_id, center_id) values ($1, $2, $3)")
        .bind(org.id)
        .bind(org.membership)
        .bind(org.center)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("insert into audit_event (id, organization_id, actor_id, action) values ($1, $2, $3, 'test')")
        .bind(Uuid::now_v7())
        .bind(org.id)
        .bind(org.user)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "insert into access_link (id, organization_id, kind, token_hash, email, display_name, role, created_by, expires_at)
         values ($1, $2, 'invitation', sha256($3), 'x@example.test', 'X', 'lab', $4, now() + interval '1 day')",
    )
    .bind(Uuid::now_v7()).bind(org.id).bind(name.as_bytes()).bind(org.user).execute(&mut *tx).await.unwrap();
    let point = Uuid::now_v7();
    sqlx::query(
        "insert into sampling_point (id, organization_id, center_id, code, name, latitude, longitude)
         values ($1, $2, $3, 'P1', 'P', 19, -99)",
    )
    .bind(point)
    .bind(org.id)
    .bind(org.center)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "insert into assignment (id, organization_id, center_id, point_id, membership_id, due_on, created_by)
         values ($1, $2, $3, $4, $5, '2030-01-01', $6)",
    )
    .bind(Uuid::now_v7())
    .bind(org.id)
    .bind(org.center)
    .bind(point)
    .bind(org.membership)
    .bind(org.user)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    org
}

/// A connection acting as the application role.
async fn app(pool: &PgPool) -> PgConnection {
    let mut conn = pool.acquire().await.unwrap().detach();
    sqlx::query(AssertSqlSafe(format!("set role {APP_ROLE}"))).execute(&mut conn).await.unwrap();
    conn
}

async fn organization_tables(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "select c.relname::text from pg_class c
         join pg_attribute a on a.attrelid = c.oid and a.attname = 'organization_id' and not a.attisdropped
         where c.relkind in ('r', 'p') and c.relnamespace = 'public'::regnamespace
         order by 1",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_table_is_protected_or_known_to_be_global(pool: PgPool) {
    // Adding a table without organization_id has to be a decision, so it is listed here.
    let global = ["_sqlx_migrations", "app_user", "login_attempt", "session", "user_credential"];
    let unprotected: Vec<String> = sqlx::query_scalar(
        "select relname::text from pg_class c
         where relkind in ('r', 'p') and relnamespace = 'public'::regnamespace
           and not (relrowsecurity and relforcerowsecurity
                    and exists (select 1 from pg_policy p where p.polrelid = c.oid)
                    and exists (select 1 from pg_attribute a where a.attrelid = c.oid
                                and a.attname = 'organization_id' and not a.attisdropped))
         order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(unprotected, global);
}

#[sqlx::test(migrations = "../../migrations")]
async fn app_role_cannot_bypass_policies(pool: PgPool) {
    let (superuser, bypass, owned): (bool, bool, i64) = sqlx::query_as(
        "select rolsuper, rolbypassrls,
                (select count(*) from pg_class where relowner = r.oid)
         from pg_roles r where rolname = $1",
    )
    .bind(APP_ROLE)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!superuser && !bypass);
    assert_eq!(owned, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn another_organization_is_invisible(pool: PgPool) {
    let mine = seed(&pool, "mine").await;
    let other = seed(&pool, "other").await;
    let mut conn = app(&pool).await;

    for table in organization_tables(&pool).await {
        let mut tx = conn.begin().await.unwrap();
        set(&mut tx, "app.organization_id", &mine.id.to_string()).await;
        let (own, foreign): (i64, i64) = sqlx::query_as(AssertSqlSafe(format!(
            "select count(*) filter (where organization_id = $1),
                    count(*) filter (where organization_id = $2) from {table}"
        )))
        .bind(mine.id)
        .bind(other.id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert!(own > 0, "{table} needs a seeded row for this test to mean anything");
        assert_eq!(foreign, 0, "{table} leaks rows");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn no_organization_means_no_rows(pool: PgPool) {
    seed(&pool, "mine").await;
    let mut conn = app(&pool).await;
    for table in organization_tables(&pool).await {
        let count: i64 = sqlx::query_scalar(AssertSqlSafe(format!("select count(*) from {table}")))
            .fetch_one(&mut conn)
            .await
            .unwrap();
        assert_eq!(count, 0, "{table} shows rows without an organization");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn another_organization_cannot_be_changed(pool: PgPool) {
    let mine = seed(&pool, "mine").await;
    let other = seed(&pool, "other").await;
    let mut conn = app(&pool).await;

    for table in organization_tables(&pool).await {
        for statement in [
            format!("update {table} set organization_id = organization_id where organization_id = $1"),
            format!("delete from {table} where organization_id = $1"),
        ] {
            let mut tx = conn.begin().await.unwrap();
            set(&mut tx, "app.organization_id", &mine.id.to_string()).await;
            // Either the role lacks the privilege or the policy hides every row.
            match sqlx::query(AssertSqlSafe(statement.clone())).bind(other.id).execute(&mut *tx).await {
                Ok(done) => assert_eq!(done.rows_affected(), 0, "{statement}"),
                Err(sqlx::Error::Database(e)) => assert_eq!(e.code().as_deref(), Some("42501"), "{statement}"),
                Err(e) => panic!("{statement}: {e}"),
            }
        }
    }

    for (statement, id) in [
        ("insert into center (id, organization_id, code, name) values (gen_random_uuid(), $1, 'X', 'X')", other.id),
        ("insert into audit_event (id, organization_id, action) values (gen_random_uuid(), $1, 'x')", other.id),
        ("insert into organization (organization_id, name) values ($1, 'x')", Uuid::now_v7()),
    ] {
        let mut tx = conn.begin().await.unwrap();
        set(&mut tx, "app.organization_id", &mine.id.to_string()).await;
        let error = sqlx::query(statement).bind(id).execute(&mut *tx).await.unwrap_err();
        assert_eq!(error.as_database_error().unwrap().code().as_deref(), Some("42501"), "{statement}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn records_cannot_reference_another_organization(pool: PgPool) {
    let mine = seed(&pool, "mine").await;
    let other = seed(&pool, "other").await;
    let mut conn = app(&pool).await;
    let mut tx = conn.begin().await.unwrap();
    set(&mut tx, "app.organization_id", &mine.id.to_string()).await;
    let error =
        sqlx::query("insert into membership_center (organization_id, membership_id, center_id) values ($1, $2, $3)")
            .bind(mine.id)
            .bind(mine.membership)
            .bind(other.center)
            .execute(&mut *tx)
            .await
            .unwrap_err();
    assert!(error.as_database_error().unwrap().is_foreign_key_violation());
}

#[sqlx::test(migrations = "../../migrations")]
async fn people_outside_the_organization_are_invisible(pool: PgPool) {
    let mine = seed(&pool, "mine").await;
    seed(&pool, "other").await;
    let mut conn = app(&pool).await;
    let mut tx = conn.begin().await.unwrap();
    set(&mut tx, "app.organization_id", &mine.id.to_string()).await;
    let people: Vec<Uuid> = sqlx::query_scalar("select id from app_user").fetch_all(&mut *tx).await.unwrap();
    assert_eq!(people, [mine.user]);
}
