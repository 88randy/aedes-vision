//! Proves that data never crosses organizations, using the role the server runs with.
#![allow(clippy::unwrap_used)]

use aedes_server::db;
use sqlx::postgres::PgPoolOptions;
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

async fn set_for_session(conn: &mut PgConnection, key: &str, value: &str) {
    sqlx::query("select set_config($1, $2, false)").bind(key).bind(value).execute(conn).await.unwrap();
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
    sqlx::query("insert into organization_logo (organization_id, png) values ($1, $2)")
        .bind(org.id)
        .bind(name.as_bytes())
        .execute(&mut *tx)
        .await
        .unwrap();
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
    for statement in [
        "insert into device (id, organization_id, membership_id, name, location_mode, code_hash, code_expires_at, created_by)
         values ($1, $1, $2, 'T', 'full', sha256($3::text::bytea), now(), $3)",
        "insert into workday (id, organization_id, device_id, membership_id, started_at)
         values ($1, $1, $1, $2, now()) returning $3",
        "insert into track_point (organization_id, workday_id, recorded_at, latitude, longitude)
         values ($1, $1, now(), 19, -99) returning $2, $3",
        "insert into visit (id, organization_id, center_id, point_id, workday_id, device_id, membership_id, result,
                            device_time, clock_offset_s)
         select $1, $1, center_id, id, $1, $1, $2, 'closed', now(), 0 from sampling_point
         where organization_id = $1 returning $3",
        "insert into bag_receipt (visit_id, organization_id, received_by) values ($1, $1, $2) returning $3",
        "insert into photo (id, organization_id, visit_id, width, height, created_by)
         values ($1, $1, $1, 9, 9, $2) returning $3",
        "insert into egg_count (id, organization_id, visit_id, photo_id, mark_x, mark_y, counted_by)
         values ($1, $1, $1, $1, '{1}', '{1}', $2) returning $3",
        "insert into area (id, organization_id, center_id, kind, code)
         select $1, $1, id, 'quadrant', 'C-1' from center where organization_id = $1 returning $2, $3",
        "insert into area_version (area_id, organization_id, revision, shape, area_m2, perimeter_m, created_by)
         values ($1, $1, 1, '[]', 1, 1, $2) returning $3",
        "insert into release_point (id, organization_id, center_id, quadrant_id, code, latitude, longitude)
         select $1, $1, id, $1, 'R1', 19, -99 from center where organization_id = $1 returning $2, $3",
        "insert into spot_change (id, organization_id, release_point_id, event, latitude, longitude, created_by)
         values ($1, $1, $1, 'created', 19, -99, $2) returning $3",
        "insert into capsule_lot (id, organization_id, center_id, code, made_on, quantity, created_by)
         select $1, $1, id, 'M-000001', now(), 9, $2 from center where organization_id = $1 returning $3",
        "insert into release_plan (id, organization_id, center_id, point_id, membership_id, due_on, quantity, created_by)
         select $1, $1, id, $1, $2, '2030-01-01', 9, $2 from center where organization_id = $1 returning $3",
        "insert into release (id, organization_id, center_id, point_id, plan_id, workday_id, device_id, membership_id,
                              lot_id, quantity, device_time, clock_offset_s)
         select $1, $1, id, $1, $1, $1, $1, $2, $1, 9, now(), 0 from center where organization_id = $1 returning $3",
        "insert into pcr_sample (id, organization_id, center_id, quadrant_id, code, stage, collected_on, quantity, created_by, method)
         select $1, $1, id, $1, 'W-000001', 'adult', now(), 9, $2, 'trapped_adults'
         from center where organization_id = $1 returning $3",
        "insert into pcr_shipment (id, organization_id, center_id, code, laboratory, sent_on, created_by)
         select $1, $1, id, 'E-000001', 'L', now(), $2 from center where organization_id = $1 returning $3",
        "insert into pcr_shipment_sample (shipment_id, sample_id, organization_id) values ($1, $1, $1) returning $2, $3",
        "insert into pcr_test (sample_id, attempt, organization_id, positive, negative, invalid, tested_on, recorded_by)
         values ($1, 1, $1, 9, 0, 0, now(), $2) returning $3",
        "insert into pcr_file (id, organization_id, shipment_id, name, is_pdf, created_by)
         values ($1, $1, $1, 'Informe', true, $2) returning $3",
        "insert into dengue_week (id, organization_id, municipality, week_start, epi_year, epi_week, cases,
                                  source, case_kind, as_of, created_by)
         values ($1, $1, '09015', now(), 2026, 1, 1, 'health_authority', 'confirmed', now(), $2) returning $3",
        "insert into incident (id, organization_id, center_id, code, kind, description, happened_at, reported_by, is_urgent)
         select $1, $1, id, 'I-000001', 'other', 'Algo', now(), $2, false from center where organization_id = $1 returning $3",
        "insert into incident_event (id, organization_id, incident_id, step, created_by)
         values ($1, $1, $1, 'raised', $2) returning $3",
        "insert into motorcycle (id, organization_id, center_id, plate, name, first_odometer, registered_on, created_by)
         select $1, $1, id, 'A-1', 'Moto', 0, now(), $2 from center where organization_id = $1 returning $3",
        "insert into motorcycle_loan (id, organization_id, motorcycle_id, folio, membership_id, given_by, given_odometer)
         values ($1, $1, $1, 1, $2, $2, 0) returning $3",
        "insert into motorcycle_service (id, organization_id, motorcycle_id, kind, done_on, odometer, note, created_by)
         values ($1, $1, $1, 'repair', now(), 0, 'Algo', $2) returning $3",
        "insert into fuel_load (id, organization_id, motorcycle_id, membership_id, milliliters, cost_cents, odometer,
                                is_full, happened_at)
         values ($1, $1, $1, $2, 1, 1, 1, true, now()) returning $3",
        "insert into signature (id, organization_id, paper, folio, side, membership_id, drawing, signed_at, captured_by)
         values ($1, $1, 'loan', 1, 'receives', $2, '[]', now(), $2) returning $3",
        "insert into weather_day (organization_id, center_id, latitude, longitude, day, temperature, lowest, highest,
                                  rain_mm, wind_kmh, wind_from, is_forecast)
         select $1, id, 1, 1, now(), 9, 9, 9, 0, 0, 0, false from center where organization_id = $1
         returning $2, $3",
        "insert into heat_spell (id, organization_id, center_id, started_on, ended_on, highest, above_c)
         select $1, $1, id, now(), now(), 40, 38 from center where organization_id = $1 returning $2, $3",
        "insert into accepted_problem (visit_id, kind, amount, organization_id, accepted_by)
         values ($1, 'far', 0, $1, $2) returning $3",
        "insert into supply (id, organization_id, name, unit, expires) values ($1, $1, 'Bolsas', 'piece', false)
         returning $2, $3",
        "insert into supply_lot (id, organization_id, supply_id, code) values ($1, $1, $1, 'L-000001')
         returning $2, $3",
        "insert into stock_movement (id, organization_id, operation_id, folio, kind, lot_id, quantity, to_center_id, to_warehouse_id, created_by)
         select $1, $1, $1, 1, 'entry', $1, 1, center_id, id, $2 from warehouse where organization_id = $1 returning $3",
        "insert into visit_supply (visit_id, lot_id, organization_id, quantity) values ($1, $1, $1, 1) returning $2, $3",
        "insert into trap_note (id, organization_id, center_id, point_id, trap_code, created_by)
         select $1, $1, center_id, id, 'T-1', $2 from sampling_point where organization_id = $1 returning $3",
        "insert into plan_change (id, organization_id, center_id, kind, made_by)
         select $1, $1, id, 'moved', $2 from center where organization_id = $1 returning $3",
        "insert into absence (id, organization_id, membership_id, kind, from_on, to_on, created_by)
         values ($1, $1, $2, 'rest', now(), now(), $2) returning $3",
        "insert into message (id, organization_id, body, created_by) values ($1, $1, 'Hola', $2) returning $3",
        "insert into message_recipient (message_id, organization_id, membership_id) values ($1, $1, $2) returning $3",
        "insert into announcement (id, organization_id, body, created_by) values ($1, $1, 'Hola', $3) returning $2",
        "insert into announcement_seen (announcement_id, organization_id, membership_id, seen_at)
         values ($1, $1, $2, now()) returning $3",
        "insert into adult_trap (id, organization_id, center_id, code, name, latitude, longitude, created_by)
         select $1, $1, id, 'BG-1', 'Parque', 19, -99, $2 from center where organization_id = $1 returning $3",
        "insert into adult_catch (id, organization_id, trap_id, set_at, collected_at, week_start, epi_year,
                                  epi_week, species, females, males, created_by)
         values ($1, $1, $1, now() - interval '1 day', now(), current_date, 2026, 1, 'aedes_aegypti', 1, 1, $2)
         returning $3",
        "insert into male_release (id, organization_id, center_id, area_id, released_on, week_start, epi_year,
                                   epi_week, males, created_by)
         select $1, $1, id, $1, current_date, current_date, 2026, 1, 9, $2
         from center where organization_id = $1 returning $3",
    ] {
        sqlx::query(statement)
            .bind(org.id)
            .bind(org.membership)
            .bind(org.user)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    org
}

/// What the server sets in every request.
async fn act_as(conn: &mut PgConnection, org: &Org) {
    set(conn, "app.user_id", &org.user.to_string()).await;
    set(conn, "app.organization_id", &org.id.to_string()).await;
}

/// A connection acting as the application role.
async fn app(pool: &PgPool) -> PgConnection {
    let mut conn = pool.acquire().await.unwrap().detach();
    sqlx::query(AssertSqlSafe(format!("set role {APP_ROLE}"))).execute(&mut conn).await.unwrap();
    conn
}

/// Makes the person of one organization a member of another too.
async fn join(pool: &PgPool, person: &Org, organization: &Org) {
    sqlx::query("insert into membership (id, organization_id, user_id, role) values ($1, $2, $3, 'admin')")
        .bind(Uuid::now_v7())
        .bind(organization.id)
        .bind(person.user)
        .execute(pool)
        .await
        .unwrap();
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
    let global = [
        "_sqlx_migrations",
        "app_user",
        "app_version",
        "app_version_target",
        "developer_invitation",
        "login_attempt",
        "password_reset",
        "session",
        "user_credential",
    ];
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

/// Read for each row, the organization costs more than the query itself.
#[sqlx::test(migrations = "../../migrations")]
async fn every_policy_reads_the_organization_once(pool: PgPool) {
    let slow: Vec<String> = sqlx::query_scalar(
        "select tablename || '.' || policyname from pg_policies
         where schemaname = 'public' and qual = '(organization_id = app_organization_id())'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(slow.is_empty(), "write (select app_organization_id()) in {slow:?}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn nobody_enters_the_development_team_by_writing_tables(pool: PgPool) {
    let open: Vec<String> = sqlx::query_scalar(
        "select oid::regprocedure::text from pg_proc
         where prosecdef and pronamespace = 'public'::regnamespace
           and not coalesce(array_to_string(proconfig, ' ') like '%, pg_temp', false)",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(open.is_empty(), "a temporary table can fool {open:?}");

    let mut conn = app(&pool).await;
    let user = Uuid::now_v7();
    set_for_session(&mut conn, "app.user_id", &user.to_string()).await;
    let team =
        "insert into app_user (id, email, display_name, can_create_organizations) values ($1, 'x@x.test', 'X', true)";
    let refused = sqlx::query(team).bind(user).execute(&mut conn).await.unwrap_err();
    assert_eq!(refused.as_database_error().unwrap().code().as_deref(), Some("42501"));
    let person = "insert into app_user (id, email, display_name) values ($1, 'x@x.test', 'X')";
    sqlx::query(person).bind(user).execute(&mut conn).await.unwrap();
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
    // Even someone who belongs to both sees one at a time.
    join(&pool, &mine, &other).await;
    let mut conn = app(&pool).await;

    for table in organization_tables(&pool).await {
        let mut tx = conn.begin().await.unwrap();
        act_as(&mut tx, &mine).await;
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
            act_as(&mut tx, &mine).await;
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
        act_as(&mut tx, &mine).await;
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
    act_as(&mut tx, &mine).await;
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
    act_as(&mut tx, &mine).await;
    let people: Vec<Uuid> = sqlx::query_scalar("select id from app_user").fetch_all(&mut *tx).await.unwrap();
    assert_eq!(people, [mine.user]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn credentials_and_sessions_belong_to_one_person(pool: PgPool) {
    let mine = seed(&pool, "mine").await;
    let other = seed(&pool, "other").await;
    for user in [mine.user, other.user] {
        sqlx::query("insert into user_credential (user_id, password_hash) values ($1, 'x')")
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "insert into session (token_hash, user_id, expires_at) values (sha256($1), $2, now() + interval '1 day')",
        )
        .bind(user.as_bytes().as_slice())
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    }
    let mut conn = app(&pool).await;
    for (table, column) in [("user_credential", "password_hash"), ("session", "expires_at")] {
        let mut tx = conn.begin().await.unwrap();
        act_as(&mut tx, &mine).await;
        let seen: Vec<Uuid> = sqlx::query_scalar(AssertSqlSafe(format!("select user_id from {table}")))
            .fetch_all(&mut *tx)
            .await
            .unwrap();
        assert_eq!(seen, [mine.user], "{table}");
        let changed = sqlx::query(AssertSqlSafe(format!("update {table} set {column} = {column}")))
            .execute(&mut *tx)
            .await
            .unwrap();
        assert_eq!(changed.rows_affected(), 1, "{table}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_belongs_to_no_organization_is_out_of_reach(pool: PgPool) {
    let mut conn = app(&pool).await;
    for statement in [
        "select 1 from login_attempt",
        "update login_attempt set outcome = 'succeeded'",
        "select 1 from developer_invitation",
        "select 1 from app_version",
        "select 1 from app_version_target",
        "update app_user set can_create_organizations = true",
    ] {
        let error = sqlx::query(statement).execute(&mut conn).await.unwrap_err();
        assert_eq!(error.as_database_error().unwrap().code().as_deref(), Some("42501"), "{statement}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_server_refuses_roles_that_could_see_everything(pool: PgPool) {
    assert!(db::check_role(&pool).await.is_err(), "the owner");
    let suffix = Uuid::now_v7().simple().to_string();
    let (owner, safe, heir) = (format!("owner_{suffix}"), format!("safe_{suffix}"), format!("heir_{suffix}"));
    for statement in [
        format!("create role {owner} nologin"),
        format!("create table owned (organization_id uuid); alter table owned owner to {owner}"),
        format!("create role {safe} login password 'x' in role {APP_ROLE}"),
        format!("create role {heir} login password 'x' in role {APP_ROLE}, {owner}"),
    ] {
        sqlx::raw_sql(AssertSqlSafe(statement)).execute(&pool).await.unwrap();
    }
    for (role, accepted) in [(&safe, true), (&heir, false)] {
        let options = (*pool.connect_options()).clone().username(role).password("x");
        let login = PgPoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
        assert_eq!(db::check_role(&login).await.is_ok(), accepted, "{role}");
        login.close().await;
    }
    for statement in ["drop table owned".to_owned(), format!("drop role {heir}, {safe}, {owner}")] {
        sqlx::raw_sql(AssertSqlSafe(statement)).execute(&pool).await.unwrap();
    }
}
