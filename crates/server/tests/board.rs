//! The week as a board: moving, sharing, copying and undoing, with phones that were without signal.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::{Center, Me},
    board::{Board, Change, ChangeKind, CopiedWeek, Moved, Slot, Source, Work},
    field::{BatchReport, Snapshot},
    filters::Page,
    people::NewLink,
    points::FieldPerson,
    territory::SaveReport,
    week::WeekStart,
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, blocked, connect, field_person, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Date, Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

struct Setup {
    boss: Client,
    phone: Client,
    leo: Uuid,
    ana: Uuid,
    center: Uuid,
    quadrant: Uuid,
    points: Vec<Uuid>,
    today: Date,
    /// The Sunday of the next week, so every day of the board is still to come.
    next: Date,
    day: Uuid,
}

fn now() -> String {
    OffsetDateTime::now_utc().format(&Rfc3339).unwrap()
}

/// One quadrant with three sampling points and two release points, and two people.
async fn setup(pool: &PgPool) -> Setup {
    let (mut boss, _) = admin(pool, "norte", "jefa@norte.test").await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let corners = json!([[-99.0, 19.0], [-98.99, 19.0], [-98.99, 19.01], [-99.0, 19.01], [-99.0, 19.0]]);
    let item = |kind: &str, code: &str, center: Option<Uuid>, place: Value| json!({ "id": Uuid::now_v7(), "kind": kind, "code": code, "center_id": center, "place": place, "before": null });
    let spot =
        |kind: &str, code: &str, n: f64| item(kind, code, None, json!({ "spot": [-98.995, 19.002 + n / 1000.0] }));
    let items = [
        item("quadrant", "C-1", Some(center), json!({ "area": [corners] })),
        item("block", "M-1", None, json!({ "area": [corners] })),
        spot("sampling", "P-1", 0.0),
        spot("sampling", "P-2", 1.0),
        spot("sampling", "P-3", 2.0),
        spot("release", "R-1", 3.0),
        spot("release", "R-2", 4.0),
    ];
    let id = |i: usize| -> Uuid { items[i]["id"].as_str().unwrap().parse().unwrap() };
    let (quadrant, points) = (id(0), (2..5).map(id).collect());
    boss.post("/api/territory/save", json!({ "items": items, "decisions": {}, "reason": "" }))
        .await
        .read::<SaveReport>();
    let leo = field_person(pool, &mut boss, "norte", center).await;
    let body = json!({ "email": "ana@norte.test", "display_name": "Ana", "role": "field", "center_ids": [center] });
    let link: NewLink = boss.post("/api/people/invitations", body).await.read();
    let accept = json!({ "token": link.token, "password": PASSWORD });
    Client::new(pool).await.post("/api/links/accept", accept).await.read::<Me>();
    let people: Vec<FieldPerson> = boss.get(&format!("/api/centers/{center}/field-people")).await.read();
    let ana = people.iter().find(|p| p.display_name == "Ana").unwrap().id;
    let (phone, _) = connect(pool, &mut boss, leo, "visits").await;
    let today = sqlx::query_scalar("select (now() at time zone time_zone)::date from organization limit 1");
    let today: Date = today.fetch_one(pool).await.unwrap();
    let next = WeekStart::Sunday.of(today) + Duration::weeks(1);
    let mut s = Setup { boss, phone, leo, ana, center, quadrant, points, today, next, day: Uuid::now_v7() };
    let day = json!({ "id": s.day, "started_at": now(), "ended_at": null });
    s.send(json!({ "workdays": [day], "visits": [] })).await;
    s
}

impl Setup {
    async fn send(&mut self, mut body: Value) {
        body["sent_at"] = json!(now());
        body["track"] = json!([]);
        let report: BatchReport = self.phone.post("/api/field/sync", body).await.read();
        assert!(report.rejected.is_empty(), "{:?}", report.rejected);
    }

    async fn visit(&mut self, point: Uuid, assignment: Uuid) {
        let visit = json!({ "id": Uuid::now_v7(), "workday_id": self.day, "point_id": point, "result": "closed",
            "assignment_id": assignment, "location": null, "device_time": now() });
        self.send(json!({ "workdays": [], "visits": [visit] })).await;
    }

    async fn board(&mut self, on: Date) -> Board {
        self.boss.get(&format!("/api/board?center_id={}&on={on}", self.center)).await.read()
    }

    fn source(&self, work: Work, slot: Option<Slot>) -> Source {
        Source { work, quadrant_id: Some(self.quadrant), slot }
    }

    fn slot(&self, person_id: Uuid, day: i64) -> Slot {
        Slot { person_id, due_on: self.next + Duration::days(day) }
    }

    fn body(&self, moves: Value) -> Value {
        json!({ "id": Uuid::now_v7(), "center_id": self.center, "week": self.next, "moves": moves })
    }

    async fn go(&mut self, source: Source, to: Option<Slot>) -> Moved {
        let body = self.body(json!([{ "source": source, "to": to, "limit": null, "quantity": null }]));
        self.boss.post("/api/board/moves", body).await.read()
    }

    async fn changes(&mut self) -> Vec<Change> {
        self.found("").await
    }

    async fn found(&mut self, filter: &str) -> Vec<Change> {
        let path = format!("/api/board/changes?center_id={}{filter}", self.center);
        self.boss.get(&path).await.read::<Page<Change>>().rows
    }

    /// Points by person and day.
    async fn cards(&mut self) -> Vec<(Uuid, i64, i32)> {
        let board = self.board(self.next).await;
        let cards = board.groups.iter().map(|g| (g.source.slot.unwrap(), g.points));
        cards.map(|(slot, points)| (slot.person_id, (slot.due_on - self.next).whole_days(), points)).collect()
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_quadrant_is_handed_out_moved_and_put_back(pool: PgPool) {
    let mut s = setup(&pool).await;
    let board = s.board(s.next).await;
    let free: Vec<_> = board.free.iter().map(|f| (f.work, f.code.as_deref(), f.points, f.last)).collect();
    assert_eq!(free, [(Work::Visit, Some("C-1"), 3, None), (Work::Release, Some("C-1"), 2, None)]);
    assert_eq!((board.people.len(), board.previous), (2, None));

    // Two of the three, by code, and then the third to the same place.
    let free = s.source(Work::Visit, None);
    let monday = s.slot(s.leo, 1);
    let some = s.body(json!([{ "source": free, "to": monday, "limit": 2, "quantity": null }]));
    let moved: Moved = s.boss.post("/api/board/moves", some.clone()).await.read();
    assert_eq!(moved, Moved { moved: 2, skipped: 0 });
    // A retry does nothing more.
    assert_eq!(s.boss.post("/api/board/moves", some).await.read::<Moved>().moved, 0);
    s.go(free, Some(monday)).await;
    assert_eq!(s.cards().await, [(s.leo, 1, 3)]);
    // Nothing is left to hand out, and whoever has an old page knows it.
    let late = s.body(json!([{ "source": free, "to": monday, "limit": null, "quantity": null }]));
    s.boss.post("/api/board/moves", late).await.fails(StatusCode::CONFLICT, "plan_changed");

    let taken = s.source(Work::Visit, Some(monday));
    assert_eq!(s.go(taken, Some(s.slot(s.ana, 3))).await.moved, 3);
    assert_eq!(s.cards().await, [(s.ana, 3, 3)]);
    let changes = s.changes().await;
    let line = &changes[0].lines[0];
    assert_eq!((changes[0].kind, line.points), (ChangeKind::Moved, 3));
    assert_eq!(line.from.as_ref().unwrap().0, "Leo");
    assert_eq!(line.to.as_ref().unwrap(), &("Ana".to_owned(), s.slot(s.ana, 3).due_on));

    let quadrant = s.quadrant;
    for (filter, expected) in [
        (format!("&kind=moved&quadrant={quadrant}"), 1),
        ("&kind=copied".to_owned(), 0),
        ("&quadrant=none".to_owned(), 0),
        (format!("&person={}", Uuid::nil()), 0),
        ("&to=2020-01-01".to_owned(), 0),
    ] {
        assert_eq!(s.found(&filter).await.len(), expected, "{filter}");
    }
    let undo = format!("/api/board/changes/{}/undo", changes[0].id);
    s.boss.post(&undo, json!({})).await.read::<()>();
    assert_eq!(s.cards().await, [(s.leo, 1, 3)]);
    s.boss.post(&undo, json!({})).await.fails(StatusCode::CONFLICT, "already_undone");
    // The history still says what the change did.
    let changes = s.changes().await;
    assert_eq!((changes[0].is_undone, changes[0].lines.len()), (true, 1));

    // Out of the week, and back.
    s.go(taken, None).await;
    let board = s.board(s.next).await;
    assert!(board.groups.is_empty());
    assert_eq!(board.free[0].points, 3);
    let removed = s.changes().await.swap_remove(0);
    assert_eq!((removed.kind, removed.lines[0].points, &removed.lines[0].to), (ChangeKind::Removed, 3, &None));
    s.boss.post(&format!("/api/board/changes/{}/undo", removed.id), json!({})).await.read::<()>();
    assert_eq!(s.cards().await, [(s.leo, 1, 3)]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_visit_made_without_signal_counts_after_the_move(pool: PgPool) {
    let mut s = setup(&pool).await;
    let to = Slot { person_id: s.leo, due_on: s.today };
    let new =
        json!({ "center_id": s.center, "point_ids": s.points, "person_id": s.leo, "due_on": s.today, "weeks": 1 });
    s.boss.post("/api/assignments", new).await.read::<Value>();
    let snapshot: Snapshot = s.phone.get("/api/field/snapshot").await.read();
    let had: Vec<(Uuid, Uuid)> = snapshot.visits.iter().map(|v| (v.point_id, v.id)).collect();
    assert_eq!(had.len(), 3);

    let source = s.source(Work::Visit, Some(to));
    let ana = Slot { person_id: s.ana, due_on: s.today };
    let mut body = s.body(json!([{ "source": source, "to": ana, "limit": null, "quantity": null }]));
    body["week"] = json!(s.today);
    s.boss.post("/api/board/moves", body).await.read::<Moved>();
    // The phone of Leo still had the old plan.
    s.visit(had[0].0, had[0].1).await;
    let board = s.board(s.today).await;
    assert_eq!((board.groups[0].source.slot, board.groups[0].points, board.groups[0].done), (Some(ana), 3, 1));

    // What was visited stays, and the change can no longer be taken back.
    let change = s.changes().await[0].id;
    s.boss
        .post(&format!("/api/board/changes/{change}/undo"), json!({}))
        .await
        .fails(StatusCode::CONFLICT, "cannot_undo");
    let back = s.source(Work::Visit, Some(ana));
    let mut body = s.body(json!([{ "source": back, "to": to, "limit": null, "quantity": null }]));
    body["week"] = json!(s.today);
    assert_eq!(s.boss.post("/api/board/moves", body).await.read::<Moved>().moved, 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn nobody_gets_work_while_away(pool: PgPool) {
    let mut s = setup(&pool).await;
    let rest = json!({ "person_id": s.ana, "kind": "vacation", "from": s.slot(s.ana, 2).due_on, "to": s.slot(s.ana, 4).due_on });
    let id: Uuid = s.boss.post("/api/absences", rest).await.read();
    let backwards = json!({ "person_id": s.ana, "kind": "rest", "from": s.slot(s.ana, 2).due_on, "to": s.today });
    s.boss.post("/api/absences", backwards).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_absence");
    let board = s.board(s.next).await;
    assert!(board.absence(s.slot(s.ana, 3)).is_some() && board.absence(s.slot(s.ana, 5)).is_none());

    let free = s.source(Work::Visit, None);
    let body = s.body(json!([{ "source": free, "to": s.slot(s.ana, 3), "limit": null, "quantity": null }]));
    s.boss.post("/api/board/moves", body.clone()).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "person_away");
    // Also from the lists, even when only a later week falls in those days.
    let weekly = json!({ "center_id": s.center, "point_ids": s.points, "person_id": s.ana,
        "due_on": s.slot(s.ana, 3).due_on - Duration::weeks(if s.today <= s.slot(s.ana, 3).due_on - Duration::weeks(1) { 1 } else { 0 }), "weeks": 2 });
    s.boss.post("/api/assignments", weekly).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "person_away");
    s.boss.post(&format!("/api/absences/{id}/cancel"), json!({})).await.read::<()>();
    assert_eq!(s.boss.post("/api/board/moves", body).await.read::<Moved>().moved, 3);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_release_remembers_its_capsules_and_the_week_is_repeated(pool: PgPool) {
    let mut s = setup(&pool).await;
    let free = s.source(Work::Release, None);
    let tuesday = s.slot(s.leo, 2);
    let blank = s.body(json!([{ "source": free, "to": tuesday, "limit": null, "quantity": null }]));
    s.boss.post("/api/board/moves", blank).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_release_quantity");
    let said = s.body(json!([{ "source": free, "to": tuesday, "limit": null, "quantity": 150 }]));
    s.boss.post("/api/board/moves", said).await.read::<Moved>();
    let source = s.source(Work::Release, Some(tuesday));
    s.go(source, Some(s.slot(s.ana, 2))).await;
    s.go(s.source(Work::Visit, None), Some(s.slot(s.leo, 1))).await;
    let board = s.board(s.next).await;
    assert_eq!(board.groups.iter().find(|g| g.source.work == Work::Release).unwrap().quantity, Some(150));

    let later = s.next + Duration::weeks(1);
    let board = s.board(later).await;
    let release = board.free.iter().find(|f| f.work == Work::Release).unwrap();
    assert_eq!((release.last, release.quantity, release.missed), (Some(s.slot(s.ana, 2)), Some(150), 0));
    assert_eq!(board.previous, Some(s.next));

    // Ana rests in the second of the two weeks.
    let off = s.slot(s.ana, 16).due_on;
    s.boss
        .post("/api/absences", json!({ "person_id": s.ana, "kind": "rest", "from": off, "to": off }))
        .await
        .read::<Uuid>();
    let mut copy =
        json!({ "id": Uuid::now_v7(), "center_id": s.center, "from": s.next, "to": later, "weeks": 2, "save": false });
    let asked: CopiedWeek = s.boss.post("/api/board/copy", copy.clone()).await.read();
    assert_eq!(asked, CopiedWeek { people: vec![("Ana".into(), 2), ("Leo".into(), 6)], skipped: 2 });
    assert!(s.board(later).await.groups.is_empty());
    copy["save"] = json!(true);
    assert_eq!(s.boss.post("/api/board/copy", copy.clone()).await.read::<CopiedWeek>(), asked);
    let board = s.board(later).await;
    assert_eq!((board.groups.len(), board.free.len()), (2, 0));
    // Again, there is nothing left to copy.
    copy["id"] = json!(Uuid::now_v7());
    let again: CopiedWeek = s.boss.post("/api/board/copy", copy).await.read();
    assert_eq!((again.people.len(), s.changes().await[0].kind), (0, ChangeKind::Copied));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_supervisor_only_touches_their_own_centers(pool: PgPool) {
    let mut s = setup(&pool).await;
    let organization: Uuid = sqlx::query_scalar("select organization_id from center where id = $1")
        .bind(s.center)
        .fetch_one(&pool)
        .await
        .unwrap();
    join(&pool, organization, "otra@norte.test", "supervisor").await;
    let mut other = Client::new(&pool).await;
    other.login("otra@norte.test", PASSWORD).await.read::<Me>();
    s.go(s.source(Work::Visit, None), Some(s.slot(s.leo, 1))).await;
    let change = s.changes().await[0].id;
    let center = s.center;
    for path in
        [format!("/api/board?center_id={center}&on={}", s.next), format!("/api/board/changes?center_id={center}")]
    {
        other.get(&path).await.fails(StatusCode::NOT_FOUND, "not_found");
    }
    let step =
        json!([{ "source": s.source(Work::Visit, None), "to": s.slot(s.leo, 1), "limit": null, "quantity": null }]);
    let copy = json!({ "id": Uuid::now_v7(), "center_id": center, "from": s.next, "to": s.next + Duration::weeks(1), "weeks": 1, "save": true });
    let rest = json!({ "person_id": s.leo, "kind": "rest", "from": s.next, "to": s.next });
    let requests = [
        ("/api/board/moves".to_owned(), s.body(step)),
        ("/api/board/copy".to_owned(), copy),
        (format!("/api/board/changes/{change}/undo"), json!({})),
        ("/api/absences".to_owned(), rest.clone()),
    ];
    for (path, body) in requests {
        other.post(&path, body).await.fails(StatusCode::NOT_FOUND, "not_found");
    }
    let id: Uuid = s.boss.post("/api/absences", rest).await.read();
    other.post(&format!("/api/absences/{id}/cancel"), json!({})).await.fails(StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_days_that_passed_count_as_missed(pool: PgPool) {
    let mut s = setup(&pool).await;
    s.go(s.source(Work::Visit, None), Some(s.slot(s.leo, 1))).await;
    let missed = |board: &Board| board.free.iter().find(|f| f.work == Work::Visit).map(|f| f.missed);
    assert_eq!(missed(&s.board(s.next + Duration::weeks(1)).await), Some(0));
    let last_week = s.next - Duration::weeks(2);
    sqlx::query("update assignment set due_on = $1").bind(last_week).execute(&pool).await.unwrap();
    assert_eq!(missed(&s.board(s.next - Duration::weeks(1)).await), Some(3));
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_was_done_today_stays_when_the_rest_is_freed(pool: PgPool) {
    let mut s = setup(&pool).await;
    let body =
        json!({ "center_id": s.center, "point_ids": s.points, "person_id": s.leo, "due_on": s.today, "weeks": 1 });
    s.boss.post("/api/assignments", body).await.read::<Value>();
    let ids: Vec<Uuid> =
        sqlx::query_scalar("select a.id from assignment a join sampling_point p on p.id = a.point_id order by p.code")
            .fetch_all(&pool)
            .await
            .unwrap();
    s.visit(s.points[0], ids[0]).await;
    let cancel = |id: Uuid| format!("/api/assignments/{id}/cancel");
    s.boss.post(&cancel(ids[0]), json!({})).await.fails(StatusCode::CONFLICT, "plan_changed");
    s.boss.post(&cancel(ids[1]), json!({})).await.read::<()>();

    let left = async || -> Vec<Uuid> {
        sqlx::query_scalar("select id from assignment where cancelled_at is null").fetch_all(&pool).await.unwrap()
    };
    let suspend = json!({ "role": "field", "is_active": false, "center_ids": [s.center] });
    s.boss.put(&format!("/api/people/{}", s.leo), suspend).await.read::<Value>();
    assert_eq!(left().await, [ids[0]]);
    let retire = json!({ "is_active": false, "reason": "Se mudaron" });
    s.boss.put(&format!("/api/spots/{}/state", s.points[0]), retire).await.read::<()>();
    let close = json!({ "name": "N", "is_active": false, "place": {} });
    s.boss.put(&format!("/api/centers/{}", s.center), close).await.read::<Value>();
    assert_eq!(left().await, [ids[0]]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn undoing_does_not_plan_what_nobody_can_do(pool: PgPool) {
    let mut s = setup(&pool).await;
    let monday = s.slot(s.leo, 1);
    s.go(s.source(Work::Visit, None), Some(monday)).await;
    s.go(s.source(Work::Visit, Some(monday)), None).await;
    let undo = format!("/api/board/changes/{}/undo", s.changes().await[0].id);

    let rest = json!({ "person_id": s.leo, "kind": "rest", "from": monday.due_on, "to": monday.due_on });
    let rest: Uuid = s.boss.post("/api/absences", rest).await.read();
    s.boss.post(&undo, json!({})).await.fails(StatusCode::CONFLICT, "cannot_undo");
    s.boss.post(&format!("/api/absences/{rest}/cancel"), json!({})).await.read::<()>();

    let point = format!("/api/spots/{}/state", s.points[0]);
    s.boss.put(&point, json!({ "is_active": false, "reason": "Se mudaron" })).await.read::<()>();
    s.boss.post(&undo, json!({})).await.fails(StatusCode::CONFLICT, "cannot_undo");
    s.boss.put(&point, json!({ "is_active": true, "reason": "Volvieron" })).await.read::<()>();
    s.boss.post(&undo, json!({})).await.read::<()>();
    assert_eq!(s.cards().await, [(s.leo, 1, 3)]);
}

/// The board looks at the points and the people after whoever is changing them, not before.
#[sqlx::test(migrations = "../../migrations")]
async fn nobody_plans_with_what_is_being_retired(pool: PgPool) {
    let mut s = setup(&pool).await;
    let body = s.body(json!([{ "source": s.source(Work::Visit, None), "to": s.slot(s.leo, 1), "limit": null,
                               "quantity": null }]));
    let organization = "select organization_id::text from center limit 1";
    let organization: String = sqlx::query_scalar(organization).fetch_one(&pool).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 1))")
        .bind(organization)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("update sampling_point set is_active = false where id = $1")
        .bind(s.points[0])
        .execute(&mut *tx)
        .await
        .unwrap();
    let moving = s.boss.post("/api/board/moves", body);
    let retiring = async {
        blocked(&pool, 1).await;
        tx.commit().await.unwrap();
    };
    let (moved, ()) = tokio::join!(moving, retiring);
    assert_eq!(moved.read::<Moved>().moved, 2);
}
