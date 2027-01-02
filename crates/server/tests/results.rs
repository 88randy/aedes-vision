//! Results, visits that need attention and history.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    field::Outcome,
    filters::{Choices, Page},
    results::{
        Counted, Problem, ProblemKind, Reading, Review, VisitHistory, VisitLine, WeekResults, What, WorkdayRoute,
        WorkdaySummary,
    },
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, Seed, admin, counted, join};
use serde_json::json;
use sqlx::{PgPool, postgres::PgPoolOptions};
use time::macros::date;
use uuid::Uuid;

/// Someone who supervises C1 only, and that center.
async fn setup(pool: &PgPool, name: &str) -> (Client, Uuid, Uuid) {
    let (_, organization) = admin(pool, name, &format!("jefa@{name}.test")).await;
    let email = format!("sup@{name}.test");
    join(pool, organization, &email, "supervisor").await;
    let mut client = Client::new(pool).await;
    client.login(&email, PASSWORD).await;
    let center = client.get("/api/centers").await.read::<Vec<Center>>()[0].id;
    (client, organization, center)
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_week_matches_what_was_calculated_by_hand(pool: PgPool) {
    let (mut client, organization, center) = setup(&pool, "norte").await;
    // Week 53 of 2025, from December 28 to January 3. In Mexico City it ends at 06:00 UTC of January 4.
    let visit = |point, bag, at| Seed { point, bag, at, ..Seed::default() };
    for (point, bag, at, eggs) in [
        ("P-1", "B-1", "timestamptz '2025-12-28 06:00Z'", 30),
        ("P-2", "B-2", "timestamptz '2025-12-31 18:00Z'", 0),
        ("P-3", "B-3", "timestamptz '2026-01-04 05:59Z'", 10),
        ("P-4", "B-4", "timestamptz '2026-01-01 18:00Z'", 0),
        // One minute before and one after.
        ("P-5", "B-5", "timestamptz '2025-12-28 05:59Z'", 7),
        ("P-6", "B-6", "timestamptz '2026-01-04 06:00Z'", 7),
    ] {
        counted(&pool, visit(point, Some(bag), at).save(&pool, organization).await, eggs).await;
    }
    visit("P-7", Some("B-7"), "timestamptz '2026-01-02 18:00Z'").save(&pool, organization).await;
    visit("P-8", None, "timestamptz '2026-01-02 18:00Z'").save(&pool, organization).await;
    let voided = visit("P-9", Some("B-9"), "timestamptz '2026-01-02 18:00Z'").save(&pool, organization).await;
    counted(&pool, voided, 99).await;
    client.post(&format!("/api/visits/{voided}/void"), json!({ "reason": "Otra casa" })).await.read::<()>();
    let elsewhere = Seed { center: "C2", point: "P-10", bag: Some("B-10"), ..visit("", None, "'2026-01-02 18:00Z'") };
    counted(&pool, elsewhere.save(&pool, organization).await, 99).await;
    sqlx::query(
        "insert into assignment (id, organization_id, center_id, point_id, membership_id, due_on, created_by)
         select gen_random_uuid(), $1, $2, p.id, m.id, '2026-01-03', m.user_id
         from sampling_point p, membership m where p.code = 'P-1' and m.organization_id = $1 limit 1",
    )
    .bind(organization)
    .bind(center)
    .execute(&pool)
    .await
    .unwrap();

    let path = format!("/api/results?center_id={center}&on=2026-01-01");
    let week: WeekResults = client.get(&path).await.read();
    let readings: Vec<_> = week.rows.iter().map(|r| (r.point_code.as_str(), r.reading)).collect();
    assert_eq!(
        readings,
        [
            ("P-1", Reading::Counted { eggs: 30 }),
            ("P-2", Reading::Counted { eggs: 0 }),
            ("P-4", Reading::Counted { eggs: 0 }),
            ("P-7", Reading::Uncounted),
            ("P-8", Reading::Closed),
            ("P-3", Reading::Counted { eggs: 10 }),
        ]
    );
    // Two of four with eggs; forty eggs between two.
    let totals = Counted::of(&week.rows);
    assert_eq!((totals.positivity(), totals.density()), (Some(50.0), Some(20.0)));
    // The trend is calculated by the database and says the same.
    let last: Vec<_> = week.trend.iter().rev().take(3).map(|w| (w.start, w.totals.traps, w.totals.eggs)).collect();
    assert_eq!(last, [(date!(2025 - 12 - 28), 4, 40), (date!(2025 - 12 - 21), 1, 7), (date!(2025 - 12 - 14), 0, 0)]);
    assert_eq!((week.trend.len(), week.trend[11].totals), (12, totals));

    let history = client.get("/api/history/b-9").await.read::<Page<VisitHistory>>().rows;
    assert!(history[0].is_void);
    assert!(matches!(&history[0].steps.last().unwrap().what, What::Voided { reason } if reason == "Otra casa"));
    assert!(client.get("/api/history/B-10").await.read::<Page<VisitHistory>>().rows.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn problems_appear_and_are_resolved_once(pool: PgPool) {
    let (mut client, organization, center) = setup(&pool, "norte").await;
    // A thousandth of a degree is 111 meters; the limits are 100 meters, 10 minutes and 48 hours.
    let far = Seed { point: "P-1", latitude: 19.001, ..Seed::default() }.save(&pool, organization).await;
    Seed { point: "P-2", latitude: 19.0008, clock_offset_s: 600, ..Seed::default() }.save(&pool, organization).await;
    Seed { point: "P-3", clock_offset_s: -601, ..Seed::default() }.save(&pool, organization).await;
    let late = Seed { point: "P-4", bag: Some("B-4"), at: "now() - interval '49 hours'", ..Seed::default() };
    let late = late.save(&pool, organization).await;
    let eggs = Seed { point: "P-5", bag: Some("B-5"), ..Seed::default() }.save(&pool, organization).await;
    counted(&pool, eggs, 0).await;

    let list = format!("/api/problems?center_id={center}");
    let problems = client.get(&list).await.read::<Page<Vec<Problem>>>().rows.concat();
    let found: Vec<_> = problems.iter().map(|p| (p.point_code.as_str(), p.kind, p.amount.round())).collect();
    assert_eq!(found[3], ("P-4", ProblemKind::Late, 49.0), "the oldest is last");
    for expected in
        [("P-1", ProblemKind::Far, 111.0), ("P-3", ProblemKind::Clock, -10.0), ("P-5", ProblemKind::Eggs, 0.0)]
    {
        assert!(found.contains(&expected), "{expected:?} in {found:?}");
    }
    assert_eq!(found.len(), 4);
    let who: Uuid = sqlx::query_scalar("select membership_id from visit limit 1").fetch_one(&pool).await.unwrap();
    for (filter, expected) in [
        ("kind=far".to_owned(), 1),
        ("text=p-3".to_owned(), 1),
        ("text=%20B-4".to_owned(), 1),
        ("text=nada".to_owned(), 0),
        ("quadrant=none".to_owned(), 4),
        (format!("quadrant={who}"), 0),
        (format!("person={who}"), 4),
        ("to=2020-01-01".to_owned(), 0),
        (format!("after={late}"), 0),
    ] {
        let page: Page<Vec<Problem>> = client.get(&format!("{list}&{filter}")).await.read();
        assert_eq!(page.rows.len(), expected, "{filter}");
    }

    // The person sees the visit with its place before answering.
    let review: Review = client.get(&format!("/api/problems/{far}")).await.read();
    assert_eq!((review.visit.visit_id, review.problems[0].kind, review.problems.len()), (far, ProblemKind::Far, 1));
    assert!(review.saved.is_some_and(|(latitude, _)| (latitude - review.point.0 - 0.001).abs() < 1e-9));
    client.get(&format!("/api/problems/{center}")).await.fails(StatusCode::NOT_FOUND, "not_found");

    let accept = json!({ "visit_id": far, "kinds": ["far"] });
    let mut other = Client::new(&pool).await;
    other.login("sup@norte.test", PASSWORD).await;
    let (first, second) = tokio::join!(
        client.post("/api/problems/accept", accept.clone()),
        other.post("/api/problems/accept", accept.clone())
    );
    let mut statuses = [first.status, second.status];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    // Only a problem that exists can be accepted.
    let healthy = json!({ "visit_id": far, "kinds": ["eggs"] });
    client.post("/api/problems/accept", healthy).await.fails(StatusCode::CONFLICT, "already_resolved");

    counted(&pool, late, 3).await;
    let path = format!("/api/visits/{eggs}/void");
    client.post(&path, json!({ "reason": " " })).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_reason");
    client.post(&path, json!({ "reason": "Bolsa rota" })).await.read::<()>();
    client.post(&path, json!({ "reason": "Bolsa rota" })).await.fails(StatusCode::CONFLICT, "already_resolved");
    let left = client.get(&list).await.read::<Page<Vec<Problem>>>().rows.concat();
    assert_eq!(left.iter().map(|p| p.point_code.as_str()).collect::<Vec<_>>(), ["P-3"]);

    let (mut boss, _) = (Client::new(&pool).await, ());
    boss.login("root-x@norte.test", PASSWORD).await;
    let history = client.get("/api/history/P-1").await.read::<Page<VisitHistory>>().rows;
    assert_eq!(history[0].steps.last().unwrap().what, What::Accepted { kind: ProblemKind::Far });
}

#[sqlx::test(migrations = "../../migrations")]
async fn limits_belong_to_each_organization(pool: PgPool) {
    let (mut north, id) = admin(&pool, "Norte", "jefa@norte.test").await;
    let (mut south, _) = admin(&pool, "Sur", "jefa@sur.test").await;
    join(&pool, id, "campo@norte.test", "field").await;
    Seed { clock_offset_s: 120, ..Seed::default() }.save(&pool, id).await;
    let center = north.get("/api/centers").await.read::<Vec<Center>>()[0].id;
    let list = format!("/api/problems/count?center_id={center}");
    assert!(north.get(&list).await.read::<i64>() == 0);
    let strict = json!({ "max_distance_m": 50, "max_clock_min": 1, "max_bag_hours": 24, "route_days": 30, "release_every_days": 7, "density_gap_percent": 30,
        "reading": { "before_days": 7, "releasing_days": 7, "after_days": 14, "established_days": 28 },
        "work_days": [1], "loan_terms": "Cuido la moto.\n\nLa devuelvo.",
        "wolbachia": { "threshold": 50, "periods": 2, "sample_size": 30, "stale_weeks": 4 },
        "heat": { "above_c": null, "weeks_after": 12 } });
    north.put("/api/settings", strict.clone()).await.read::<()>();
    assert_eq!(north.get("/api/settings").await.body, strict);
    assert_eq!(south.get("/api/settings").await.body["max_clock_min"], 10);
    assert_eq!(north.get(&list).await.read::<i64>(), 1);
    let wrong = json!({ "max_distance_m": 0, "max_clock_min": 1, "max_bag_hours": 24, "route_days": 30, "release_every_days": 7, "density_gap_percent": 30,
        "reading": { "before_days": 7, "releasing_days": 7, "after_days": 14, "established_days": 28 },
        "work_days": [1], "loan_terms": "Cuido la moto.\n\nLa devuelvo.",
        "wolbachia": { "threshold": 60, "periods": 3, "sample_size": 22, "stale_weeks": 8 },
        "heat": { "above_c": null, "weeks_after": 12 } });
    north.put("/api/settings", wrong).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_settings");
    // A target of 120 % is nobody's target.
    let impossible = json!({ "max_distance_m": 50, "max_clock_min": 1, "max_bag_hours": 24, "route_days": 30, "release_every_days": 7, "density_gap_percent": 30,
        "reading": { "before_days": 7, "releasing_days": 7, "after_days": 14, "established_days": 28 },
        "work_days": [1], "loan_terms": "Cuido la moto.\n\nLa devuelvo.",
        "wolbachia": { "threshold": 120, "periods": 3, "sample_size": 22, "stale_weeks": 8 },
        "heat": { "above_c": null, "weeks_after": 12 } });
    north.put("/api/settings", impossible).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_settings");
}

#[sqlx::test(migrations = "../../migrations")]
async fn nothing_crosses_centers_or_organizations(pool: PgPool) {
    let (mut north, id, center) = setup(&pool, "norte").await;
    let (mut south, _, _) = setup(&pool, "sur").await;
    let near = Seed { bag: Some("B-1"), ..Seed::default() }.save(&pool, id).await;
    let far = Seed { center: "C2", point: "P-2", bag: Some("B-2"), ..Seed::default() }.save(&pool, id).await;
    // The person who made the visits works in C1.
    sqlx::query(
        "insert into membership_center (organization_id, membership_id, center_id)
         select v.organization_id, v.membership_id, $2 from visit v where v.id = $1",
    )
    .bind(near)
    .bind(center)
    .execute(&pool)
    .await
    .unwrap();
    let today: String = sqlx::query_scalar("select ((now() at time zone 'America/Mexico_City')::date)::text")
        .fetch_one(&pool)
        .await
        .unwrap();
    let days: Vec<WorkdaySummary> = north.get(&format!("/api/workdays?center_id={center}&on={today}")).await.read();
    assert!(days.iter().all(|d| d.is_open && d.visits == 1));
    let route = format!("/api/workdays/{}", days[0].id);
    assert_eq!(north.get(&route).await.read::<WorkdayRoute>().stops.len(), 1);
    south.get(&route).await.fails(StatusCode::NOT_FOUND, "not_found");
    for path in ["results", "problems", "workdays"] {
        let path = format!("/api/{path}?center_id={center}&on={today}");
        south.get(&path).await.fails(StatusCode::NOT_FOUND, "not_found");
    }
    let file = format!("/api/results.csv?center_id={center}&from={today}&to={today}");
    south.get(&file).await.fails(StatusCode::NOT_FOUND, "not_found");
    assert_eq!(north.get(&file).await.status, StatusCode::OK);
    assert!(south.get("/api/history/B-1").await.read::<Page<VisitHistory>>().rows.is_empty());
    let void = json!({ "reason": "Prueba" });
    south.post(&format!("/api/visits/{near}/void"), void.clone()).await.fails(StatusCode::NOT_FOUND, "not_found");
    north.post(&format!("/api/visits/{far}/void"), void).await.fails(StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_ovitrap_counts_once_and_its_visit_fulfills_the_plan(pool: PgPool) {
    let (mut client, organization, center) = setup(&pool, "norte").await;
    let visit = |point, bag, at| Seed { point, bag, at, ..Seed::default() };
    // The week from January 4 to 10 of 2026.
    for (point, bag, at, eggs) in [
        ("P-1", "B-1", "timestamptz '2026-01-05 18:00Z'", 5),
        ("P-1", "B-2", "timestamptz '2026-01-07 18:00Z'", 0),
        ("P-2", "B-3", "timestamptz '2026-01-07 18:00Z'", 0),
    ] {
        counted(&pool, visit(point, Some(bag), at).save(&pool, organization).await, eggs).await;
    }
    // Its clock was a day ahead, so it really happened on Saturday 10.
    let ahead = Seed { clock_offset_s: 86_400, ..visit("P-3", Some("B-4"), "timestamptz '2026-01-11 18:00Z'") };
    counted(&pool, ahead.save(&pool, organization).await, 3).await;
    visit("P-4", None, "timestamptz '2026-01-05 18:00Z'").save(&pool, organization).await;
    // P-2 was visited before its day, and P-4 was closed.
    for (code, day) in [("P-2", "2026-01-08"), ("P-4", "2026-01-09")] {
        sqlx::query(
            "insert into assignment (id, organization_id, center_id, point_id, membership_id, due_on, created_by)
             select gen_random_uuid(), $1, $2, p.id, m.id, $4::date, m.user_id
             from sampling_point p, membership m where p.code = $3 and m.organization_id = $1 limit 1",
        )
        .bind(organization)
        .bind(center)
        .bind(code)
        .bind(day)
        .execute(&pool)
        .await
        .unwrap();
    }
    let week: WeekResults = client.get(&format!("/api/results?center_id={center}&on=2026-01-07")).await.read();
    let totals = Counted::of(&week.rows);
    assert_eq!(totals, Counted { traps: 3, positive: 2, eggs: 8 });
    assert_eq!(week.trend[11].totals, totals);
    let missed: Vec<_> =
        week.rows.iter().filter(|r| r.reading == Reading::Missed).map(|r| r.point_code.as_str()).collect();
    assert_eq!(missed, ["P-4"]);
    assert!(week.rows.iter().any(|r| r.point_code == "P-3" && r.on == date!(2026 - 01 - 10)));

    // A quadrant, or a person, changes the rows, the totals and the weeks before in the same way.
    let quadrant: Uuid = sqlx::query_scalar(
        "with quadrant as (insert into area (id, organization_id, center_id, kind, code)
                           values (gen_random_uuid(), $1, $2, 'quadrant', 'C-1') returning id),
              block as (insert into area (id, organization_id, center_id, kind, code, quadrant_id)
                        select gen_random_uuid(), $1, $2, 'block', 'M-1', id from quadrant returning id)
         select id from quadrant",
    )
    .bind(organization)
    .bind(center)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("update sampling_point set block_id = (select id from area where code = 'M-1') where code = 'P-4'")
        .execute(&pool)
        .await
        .unwrap();
    let mut read = async |filter: String| {
        let path = format!("/api/results?center_id={center}&on=2026-01-07&{filter}");
        let week: WeekResults = client.get(&path).await.read();
        assert_eq!(week.trend[11].totals, Counted::of(&week.rows));
        week.rows.len()
    };
    let all = week.rows.len();
    let inside = week.rows.iter().filter(|r| r.point_code == "P-4").count();
    assert!(inside > 0);
    assert_eq!(read(format!("quadrant={quadrant}")).await, inside);
    assert_eq!(read("quadrant=none".into()).await, all - inside);
    assert_eq!(read(format!("person={}", Uuid::nil())).await, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn accepted_problems_return_only_when_the_visit_says_something_else(pool: PgPool) {
    let (mut client, organization, center) = setup(&pool, "norte").await;
    let near = Seed { bag: Some("B-1"), has_eggs: false, ..Seed::default() }.save(&pool, organization).await;
    counted(&pool, near, 3).await;
    let list = format!("/api/problems?center_id={center}");
    let count = format!("/api/problems/count?center_id={center}");
    // Moving the point does not question old visits.
    sqlx::query("update sampling_point set latitude = 20").execute(&pool).await.unwrap();
    assert_eq!(client.get(&count).await.read::<i64>(), 1);
    let accept = json!({ "visit_id": near, "kinds": ["eggs"] });
    client.post("/api/problems/accept", accept).await.read::<()>();
    assert_eq!(client.get(&count).await.read::<i64>(), 0);
    sqlx::raw_sql(
        "update egg_count set voided_at = now(), voided_by = counted_by, void_reason = 'Otra foto';
         insert into egg_count (id, organization_id, visit_id, photo_id, mark_x, mark_y, counted_by)
         select gen_random_uuid(), organization_id, visit_id, photo_id, array_fill(1, array[300]),
                array_fill(1, array[300]), counted_by from egg_count",
    )
    .execute(&pool)
    .await
    .unwrap();
    let again = client.get(&list).await.read::<Page<Vec<Problem>>>().rows.concat();
    assert_eq!((again.len(), again[0].amount), (1, 300.0));

    // A visit without a position, and one that can be anywhere within 3 km.
    for (point, place) in [("P-2", "null, null, null"), ("P-3", "19, -99, 3000")] {
        let visit = Seed { point, ..Seed::default() }.save(&pool, organization).await;
        let sql = format!(
            "insert into visit (id, organization_id, center_id, point_id, workday_id, device_id, membership_id, result,
                                device_time, clock_offset_s, latitude, longitude, accuracy_m)
             select gen_random_uuid(), organization_id, center_id, point_id, workday_id, device_id, membership_id,
                    'closed', now(), 0, {place} from visit where id = '{visit}'"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&pool).await.unwrap();
    }
    let found = client.get(&list).await.read::<Page<Vec<Problem>>>().rows.concat();
    let vague: Vec<f64> = found.iter().filter(|p| p.kind == ProblemKind::Nowhere).map(|p| p.amount).collect();
    assert_eq!((vague.len(), vague.iter().sum::<f64>()), (2, 3000.0));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_route_through_two_centers_shows_only_the_own_visits(pool: PgPool) {
    let (mut client, organization, center) = setup(&pool, "norte").await;
    let own = Seed::default().save(&pool, organization).await;
    let other = Seed { center: "C2", point: "P-2", ..Seed::default() }.save(&pool, organization).await;
    let day: Uuid = sqlx::query_scalar(
        "update visit set workday_id = (select workday_id from visit where id = $1) where id = $2 returning workday_id",
    )
    .bind(own)
    .bind(other)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::raw_sql(
        "insert into track_point (organization_id, workday_id, recorded_at, latitude, longitude)
         select organization_id, workday_id, now(), 19.5, -99.5 from visit limit 1;
         -- Leaving the center does not erase the past.
         delete from membership_center mc using visit v where mc.membership_id = v.membership_id;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let today: String = sqlx::query_scalar("select ((now() at time zone 'America/Mexico_City')::date)::text")
        .fetch_one(&pool)
        .await
        .unwrap();
    // The person of the visits may be the one who asks, whose centers were just deleted.
    join(&pool, organization, "sup2@norte.test", "supervisor").await;
    client.login("sup2@norte.test", PASSWORD).await.read::<serde_json::Value>();
    let days: Vec<WorkdaySummary> = client.get(&format!("/api/workdays?center_id={center}&on={today}")).await.read();
    assert_eq!(days.iter().map(|d| (d.id, d.visits)).collect::<Vec<_>>(), [(day, 1)]);
    assert_ne!(days[0].last.map(|seen| seen.place), Some((19.5, -99.5)), "the track is of both centers");
    let route: WorkdayRoute = client.get(&format!("/api/workdays/{day}")).await.read();
    assert_eq!((route.is_whole, route.track.len(), route.stops.len()), (false, 0, 1));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_live_route_says_what_is_left(pool: PgPool) {
    let (mut client, organization, center) = setup(&pool, "norte").await;
    let visit = Seed { bag: Some("B-1"), ..Seed::default() }.save(&pool, organization).await;
    let extra = Seed { point: "P-2", at: "now() - interval '3 days'", ..Seed::default() };
    extra.save(&pool, organization).await;
    let assign = "with plan as (
            insert into assignment (id, organization_id, center_id, point_id, membership_id, due_on, created_by)
            select gen_random_uuid(), v.organization_id, v.center_id, p.id, v.membership_id,
                   (now() at time zone 'America/Mexico_City')::date, m.user_id
            from visit v join sampling_point p on p.center_id = v.center_id join membership m on m.id = v.membership_id
            where v.id = $1 returning id, point_id)
         update visit v set assignment_id = plan.id from plan where v.id = $1 and v.point_id = plan.point_id";
    sqlx::query(assign).bind(visit).execute(&pool).await.unwrap();
    let day: Uuid = sqlx::query_scalar(
        "insert into track_point (organization_id, workday_id, recorded_at, latitude, longitude)
         select organization_id, workday_id, now() + n * interval '1 minute', 19.5, -99.5 - n
         from visit, generate_series(1, 2) n where id = $1 returning workday_id",
    )
    .bind(visit)
    .fetch_all(&pool)
    .await
    .unwrap()[0];
    let today: String = sqlx::query_scalar("select ((now() at time zone 'America/Mexico_City')::date)::text")
        .fetch_one(&pool)
        .await
        .unwrap();

    let days: Vec<WorkdaySummary> = client.get(&format!("/api/workdays?center_id={center}&on={today}")).await.read();
    let found = days.iter().find(|d| d.id == day).unwrap();
    assert_eq!((found.planned, found.pending, found.last.unwrap().place), (2, 1, (19.5, -101.5)));
    let route: WorkdayRoute = client.get(&format!("/api/workdays/{day}")).await.read();
    assert!(route.is_whole && route.track.len() == 2 && route.track[0].at < route.track[1].at);
    assert!(matches!(&route.stops[0].outcome, Outcome::Collected { bag_code, .. } if bag_code == "B-1"));
    assert_eq!(route.pending.iter().map(|p| p.point_code.as_str()).collect::<Vec<_>>(), ["P-2"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn old_routes_are_deleted_after_the_days_of_each_organization(pool: PgPool) {
    let (_, north_id, _) = setup(&pool, "norte").await;
    let (_, south_id, _) = setup(&pool, "sur").await;
    for organization in [north_id, south_id] {
        Seed { at: "now() - interval '40 days'", ..Seed::default() }.save(&pool, organization).await;
        Seed { point: "P-2", ..Seed::default() }.save(&pool, organization).await;
    }
    sqlx::query(
        "insert into track_point (organization_id, workday_id, recorded_at, latitude, longitude)
         select organization_id, id, started_at, 19, -99 from workday",
    )
    .execute(&pool)
    .await
    .unwrap();
    let change = "update organization set route_days = 30 where organization_id = $1";
    sqlx::query(change).bind(north_id).execute(&pool).await.unwrap();

    // The server cleans with the role that cannot bypass the policies.
    let server = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move { sqlx::query("set role aedes_app").execute(conn).await.map(|_| ()) })
        })
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    aedes_server::cleaning::clean(&server).await.unwrap();

    let left = |organization: Uuid| {
        sqlx::query_scalar::<_, i64>("select count(*) from track_point where organization_id = $1")
            .bind(organization)
            .fetch_one(&pool)
    };
    assert_eq!((left(north_id).await.unwrap(), left(south_id).await.unwrap()), (1, 2));
}

#[sqlx::test(migrations = "../../migrations")]
async fn visits_are_searched_by_several_things_at_once(pool: PgPool) {
    let (mut client, organization, center) = setup(&pool, "norte").await;
    let visit = |point, bag, at| Seed { point, bag, at, ..Seed::default() };
    let eggs = visit("P-1", Some("B-1"), "timestamptz '2026-01-02 18:00Z'").save(&pool, organization).await;
    counted(&pool, eggs, 12).await;
    let empty = Seed { has_eggs: false, ..visit("P-2", Some("B-2"), "timestamptz '2026-01-03 18:00Z'") };
    let empty = empty.save(&pool, organization).await;
    // In Mexico City it is still January 3.
    let closed = visit("P-3", None, "timestamptz '2026-01-04 05:59Z'").save(&pool, organization).await;
    let voided = visit("P-1", None, "timestamptz '2026-01-05 18:00Z'").save(&pool, organization).await;
    client.post(&format!("/api/visits/{voided}/void"), json!({ "reason": "Otra casa" })).await.read::<()>();
    let elsewhere = Seed { center: "C2", ..visit("P-9", None, "timestamptz '2026-01-03 18:00Z'") };
    elsewhere.save(&pool, organization).await;
    let quadrant: Uuid = sqlx::query_scalar(
        "with q as (insert into area (id, organization_id, center_id, kind, code)
                    values (gen_random_uuid(), $1, $2, 'quadrant', 'Q-1') returning id)
         insert into area (id, organization_id, center_id, kind, code, quadrant_id)
         select gen_random_uuid(), $1, $2, 'block', 'M-1', id from q returning quadrant_id",
    )
    .bind(organization)
    .bind(center)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("update sampling_point set block_id = (select id from area where code = 'M-1') where code = 'P-1'")
        .execute(&pool)
        .await
        .unwrap();
    let choices: Choices = client.get(&format!("/api/choices?center_id={center}")).await.read();
    assert_eq!(choices.quadrants, [(quadrant, "Q-1".to_owned())]);
    let person: Uuid =
        sqlx::query_scalar("select membership_id from visit where id = $1").bind(eggs).fetch_one(&pool).await.unwrap();
    assert!(choices.people.iter().any(|(id, _)| *id == person));

    let nobody = Uuid::now_v7();
    for (filters, expected) in [
        (String::new(), vec![closed, empty, eggs]),
        ("&from=2026-01-03&to=2026-01-03".to_owned(), vec![closed, empty]),
        ("&finding=with_eggs".to_owned(), vec![eggs]),
        ("&finding=without_eggs".to_owned(), vec![empty]),
        ("&finding=closed".to_owned(), vec![closed]),
        (format!("&quadrant={quadrant}"), vec![eggs]),
        ("&quadrant=none".to_owned(), vec![closed, empty]),
        ("&quadrant=none&finding=closed".to_owned(), vec![closed]),
        (format!("&person={person}"), vec![closed, empty, eggs]),
        (format!("&person={nobody}"), vec![]),
        ("&void=only".to_owned(), vec![voided]),
        ("&void=also".to_owned(), vec![voided, closed, empty, eggs]),
        (format!("&after={empty}"), vec![eggs]),
    ] {
        let page: Page<VisitLine> = client.get(&format!("/api/visits?center_id={center}{filters}")).await.read();
        let found: Vec<_> = page.rows.iter().map(|line| line.visit_id).collect();
        assert_eq!(found, expected, "{filters}");
        assert_eq!(page.next, None);
    }
    let page: Page<VisitLine> = client.get(&format!("/api/visits?center_id={center}&person={person}")).await.read();
    assert_eq!((page.rows[2].eggs, page.rows[2].quadrant_code.as_deref()), (Some(12), Some("Q-1")));

    // The center of others, also by its number.
    let other: Uuid = sqlx::query_scalar("select id from center where organization_id = $1 and code = 'C2'")
        .bind(organization)
        .fetch_one(&pool)
        .await
        .unwrap();
    for path in ["visits", "choices", "choices/map"] {
        assert_eq!(client.get(&format!("/api/{path}?center_id={other}")).await.status, StatusCode::NOT_FOUND);
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_long_list_of_visits_comes_in_pages(pool: PgPool) {
    let (mut client, organization, center) = setup(&pool, "norte").await;
    Seed::default().save(&pool, organization).await;
    // All of them at the same moment, which is when a page could skip or repeat one.
    sqlx::query(
        "insert into visit (id, organization_id, center_id, point_id, workday_id, device_id, membership_id, result,
                            device_time, clock_offset_s)
         select gen_random_uuid(), organization_id, center_id, point_id, workday_id, device_id, membership_id, result,
                device_time, clock_offset_s from visit, generate_series(1, 149)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let path = format!("/api/visits?center_id={center}");
    let first: Page<VisitLine> = client.get(&path).await.read();
    let second: Page<VisitLine> = client.get(&format!("{path}&after={}", first.next.unwrap())).await.read();
    assert_eq!((first.rows.len(), second.rows.len(), second.next), (100, 50, None));
    let all: std::collections::HashSet<_> = first.rows.iter().chain(&second.rows).map(|line| line.visit_id).collect();
    assert_eq!(all.len(), 150);
}
