//! Points, import and assignment.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::{Center, Me},
    people::{NewLink, People},
    points::{Assignment, AssignmentsSaved, FieldPerson, ImportReport, Point},
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, blocked};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Date, Duration};
use uuid::Uuid;

struct Setup {
    boss: Client,
    planner: Client,
    center: Uuid,
    other_center: Uuid,
    person: Uuid,
    today: Date,
}

async fn center(boss: &mut Client, code: &str) -> Uuid {
    boss.post("/api/centers", json!({ "code": code, "name": code })).await.read::<Center>().id
}

async fn member(pool: &PgPool, boss: &mut Client, email: &str, role: &str, centers: &[Uuid]) -> Client {
    let body = json!({ "email": email, "display_name": email, "role": role, "center_ids": centers });
    let link: NewLink = boss.post("/api/people/invitations", body).await.read();
    let mut client = Client::new(pool).await;
    client.post("/api/links/accept", json!({ "token": link.token, "password": PASSWORD })).await.read::<Me>();
    client
}

async fn setup(pool: &PgPool) -> Setup {
    let (mut boss, organization) = admin(pool, "Norte", "jefa@example.test").await;
    let center_id = center(&mut boss, "N1").await;
    let other_center = center(&mut boss, "N2").await;
    let mut planner = member(pool, &mut boss, "ana@example.test", "supervisor", &[center_id]).await;
    member(pool, &mut boss, "leo@example.test", "field", &[center_id]).await;
    let people: Vec<FieldPerson> = planner.get(&format!("/api/centers/{center_id}/field-people")).await.read();
    assert_eq!(people.len(), 1);
    let today =
        sqlx::query_scalar("select (now() at time zone time_zone)::date from organization where organization_id = $1")
            .bind(organization)
            .fetch_one(pool)
            .await
            .unwrap();
    Setup { boss, planner, center: center_id, other_center, person: people[0].id, today }
}

fn row(code: &str) -> Value {
    json!({ "code": code, "name": "Casa", "latitude": "19.43", "longitude": "-99.13" })
}

impl Setup {
    async fn import(&mut self, rows: Vec<Value>, save: bool) -> ImportReport {
        let body = json!({ "center_id": self.center, "rows": rows, "save": save });
        self.boss.post("/api/points/import", body).await.read()
    }

    async fn points(&mut self) -> Vec<Point> {
        self.boss.get(&format!("/api/points?center_id={}", self.center)).await.read()
    }

    fn plan(&self, points: &[Uuid], days: i64, weeks: u8) -> Value {
        json!({ "center_id": self.center, "point_ids": points, "person_id": self.person,
                "due_on": self.today + Duration::days(days), "weeks": weeks })
    }

    async fn assignments(&mut self) -> Vec<Assignment> {
        let (from, to) = (self.today, self.today + Duration::days(30));
        self.planner.get(&format!("/api/assignments?center_id={}&from={from}&to={to}", self.center)).await.read()
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_import_saves_every_row_or_none(pool: PgPool) {
    let mut s = setup(&pool).await;
    let mut bad = row("P-3");
    bad["latitude"] = "norte".into();
    let report = s.import(vec![row("P-1"), row("p-1 "), bad, row("P 4")], true).await;
    let codes: Vec<_> = report.problems.iter().map(|p| (p.index, p.code.as_str())).collect();
    assert_eq!(codes, [(1, "repeated_code"), (2, "invalid_latitude"), (3, "invalid_code_format")]);
    assert!(!report.saved && s.points().await.is_empty());

    let checked = s.import(vec![row("P-1")], false).await;
    assert!(checked.problems.is_empty() && !checked.saved && s.points().await.is_empty());

    // As many rows as allowed fit in the size limit.
    let rows: Vec<_> = (0..5_000).map(|i| row(&format!("P-{i}"))).collect();
    assert!(s.import(rows, true).await.saved);
    assert_eq!(s.points().await.len(), 5_000);
    assert_eq!(s.import(vec![row("P-9")], true).await.problems[0].code, "code_taken");
}

#[sqlx::test(migrations = "../../migrations")]
async fn points_are_created_and_corrected(pool: PgPool) {
    let mut s = setup(&pool).await;
    let mut body = row("P-1");
    body["center_id"] = json!(s.center);
    s.boss.post("/api/points", body.clone()).await.read::<Uuid>();
    s.boss.post("/api/points", body).await.fails(StatusCode::CONFLICT, "code_taken");
    let point = s.points().await.remove(0);
    let change = json!({ "name": "Escuela", "latitude": "20", "longitude": "-100", "is_active": true });
    s.boss.put(&format!("/api/points/{}", point.id), change.clone()).await.read::<Value>();
    assert_eq!(s.points().await[0].name, "Escuela");
    s.planner.put(&format!("/api/points/{}", point.id), change).await.fails(StatusCode::FORBIDDEN, "forbidden");
}

#[sqlx::test(migrations = "../../migrations")]
async fn visits_repeat_weekly_and_never_twice_on_a_day(pool: PgPool) {
    let mut s = setup(&pool).await;
    s.import(vec![row("P-1"), row("P-2")], true).await;
    let ids: Vec<Uuid> = s.points().await.iter().map(|p| p.id).collect();
    let saved: AssignmentsSaved = s.planner.post("/api/assignments", s.plan(&ids[..1], 1, 1)).await.read();
    assert_eq!(saved, AssignmentsSaved { created: 1, skipped: 0 });
    let saved: AssignmentsSaved = s.planner.post("/api/assignments", s.plan(&ids, 1, 3)).await.read();
    assert_eq!(saved, AssignmentsSaved { created: 5, skipped: 1 });

    let visits = s.assignments().await;
    assert_eq!(visits.len(), 6);
    s.planner.post(&format!("/api/assignments/{}/cancel", visits[0].id), json!({})).await.read::<Value>();
    assert_eq!(s.assignments().await.len(), 5);
    // The largest plan reaches the server.
    let many: Vec<Uuid> = (0..5_000).map(|_| Uuid::now_v7()).collect();
    s.planner
        .post("/api/assignments", s.plan(&many, 1, 1))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "unknown_point");
    let saved: AssignmentsSaved = s.planner.post("/api/assignments", s.plan(&ids, 1, 1)).await.read();
    assert_eq!(saved.created, 1, "a cancelled day can be assigned again");
}

#[sqlx::test(migrations = "../../migrations")]
async fn impossible_plans_are_refused(pool: PgPool) {
    let mut s = setup(&pool).await;
    s.import(vec![row("P-1")], true).await;
    let ids = [s.points().await[0].id];
    let supervisor = s
        .boss
        .get("/api/people")
        .await
        .read::<People>()
        .members
        .into_iter()
        .find(|p| p.email == "ana@example.test")
        .unwrap()
        .id;
    let mut not_field = s.plan(&ids, 0, 1);
    not_field["person_id"] = json!(supervisor);
    for (plan, code) in [
        (s.plan(&ids, -1, 1), "invalid_date"),
        (s.plan(&ids, 0, 0), "invalid_weeks"),
        (s.plan(&ids, 0, 27), "invalid_weeks"),
        (s.plan(&[], 0, 1), "no_points"),
        (s.plan(&[Uuid::now_v7()], 0, 1), "unknown_point"),
        (not_field, "unknown_person"),
    ] {
        s.planner.post("/api/assignments", plan).await.fails(StatusCode::UNPROCESSABLE_ENTITY, code);
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn supervisors_only_reach_their_centers(pool: PgPool) {
    let mut s = setup(&pool).await;
    let other = s.other_center;
    let mut plan = s.plan(&[Uuid::now_v7()], 0, 1);
    plan["center_id"] = json!(other);
    s.planner.post("/api/assignments", plan).await.fails(StatusCode::NOT_FOUND, "not_found");
    s.planner.get(&format!("/api/points?center_id={other}")).await.fails(StatusCode::NOT_FOUND, "not_found");
    s.planner.get(&format!("/api/centers/{other}/field-people")).await.fails(StatusCode::NOT_FOUND, "not_found");

    // A visit of another center cannot be cancelled either.
    member(&pool, &mut s.boss, "eva@example.test", "field", &[other]).await;
    let people: Vec<FieldPerson> = s.boss.get(&format!("/api/centers/{other}/field-people")).await.read();
    let mut body = row("Q-1");
    body["center_id"] = json!(other);
    let point: Uuid = s.boss.post("/api/points", body).await.read();
    let plan =
        json!({ "center_id": other, "point_ids": [point], "person_id": people[0].id, "due_on": s.today, "weeks": 1 });
    s.boss.post("/api/assignments", plan).await.read::<AssignmentsSaved>();
    let id: Uuid = sqlx::query_scalar("select id from assignment").fetch_one(&pool).await.unwrap();
    s.planner.post(&format!("/api/assignments/{id}/cancel"), json!({})).await.fails(StatusCode::NOT_FOUND, "not_found");

    let (mut stranger, _) = admin(&pool, "Sur", "jefe@example.test").await;
    stranger.post(&format!("/api/assignments/{id}/cancel"), json!({})).await.fails(StatusCode::NOT_FOUND, "not_found");
    stranger.get(&format!("/api/points?center_id={other}")).await.fails(StatusCode::NOT_FOUND, "not_found");
    let body = json!({ "center_id": other, "rows": [row("Z-1")], "save": true });
    stranger.post("/api/points/import", body).await.fails(StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = "../../migrations")]
async fn visits_are_freed_when_the_person_or_point_leaves(pool: PgPool) {
    let mut s = setup(&pool).await;
    s.import(vec![row("P-1"), row("P-2")], true).await;
    let points = s.points().await;
    let ids: Vec<Uuid> = points.iter().map(|p| p.id).collect();
    s.planner.post("/api/assignments", s.plan(&ids, 1, 1)).await.read::<AssignmentsSaved>();

    let change = json!({ "name": "Casa", "latitude": "19", "longitude": "-99", "is_active": false });
    s.boss.put(&format!("/api/points/{}", ids[0]), change).await.read::<Value>();
    assert_eq!(s.assignments().await.len(), 1);

    let change = json!({ "role": "field", "center_ids": [s.other_center], "is_active": true });
    s.boss.put(&format!("/api/people/{}", s.person), change).await.read::<Value>();
    assert!(s.assignments().await.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn closing_a_center_cancels_its_visits(pool: PgPool) {
    let mut s = setup(&pool).await;
    s.import(vec![row("P-1")], true).await;
    let ids = [s.points().await[0].id];
    s.boss.post("/api/assignments", s.plan(&ids, 1, 1)).await.read::<AssignmentsSaved>();
    let close = json!({ "name": "N", "is_active": false, "place": {} });
    s.boss.put(&format!("/api/centers/{}", s.center), close).await.read::<Value>();
    let left: i64 = sqlx::query_scalar("select count(*) from assignment where cancelled_at is null")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let plan = s.plan(&ids, 1, 1);
    s.boss.post("/api/assignments", plan).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "unknown_center");
}

#[sqlx::test(migrations = "../../migrations")]
async fn nobody_is_assigned_while_leaving_the_center(pool: PgPool) {
    let mut s = setup(&pool).await;
    s.import(vec![row("P-1")], true).await;
    let point = s.points().await[0].id;
    let plan = s.plan(&[point], 1, 1);
    let mut leaving = pool.begin().await.unwrap();
    sqlx::query("update membership set role = role where id = $1").bind(s.person).execute(&mut *leaving).await.unwrap();
    sqlx::query("delete from membership_center where membership_id = $1")
        .bind(s.person)
        .execute(&mut *leaving)
        .await
        .unwrap();
    let leave = async {
        blocked(&pool, 1).await;
        leaving.commit().await.unwrap();
    };
    let (reply, ()) = tokio::join!(s.planner.post("/api/assignments", plan), leave);
    reply.fails(StatusCode::UNPROCESSABLE_ENTITY, "unknown_person");
}
