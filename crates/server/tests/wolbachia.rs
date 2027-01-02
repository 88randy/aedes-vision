//! Samples of mosquitoes, their results and the prevalence they give.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    filters::Page,
    report::Report,
    results::Settings,
    results::{VisitHistory, What},
    wolbachia::{
        Dengue, DengueSamples, Method, Prevalence, Sample, SampleChoices, SampleDetail, SampleState, SampleStep,
        Shipment, ShipmentDetail, ShipmentState, Standing, Tested,
    },
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, Seed, admin, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Date, Duration};
use uuid::Uuid;

struct Setup {
    boss: Client,
    organization: Uuid,
    center: Uuid,
    quadrant: Uuid,
    today: Date,
}

/// A quadrant with a block that holds the point of bag B-1. The point of B-2 is outside.
async fn setup(pool: &PgPool, name: &str) -> Setup {
    let (mut boss, organization) = admin(pool, name, &format!("jefa@{name}.test")).await;
    let center = boss.post("/api/centers", json!({ "code": "C1", "name": "N" })).await.read::<Center>().id;
    for (point, bag) in [("P-1", "B-1"), ("P-2", "B-2")] {
        Seed { point, bag: Some(bag), ..Seed::default() }.save(pool, organization).await;
    }
    let (quadrant, block) = (Uuid::now_v7(), Uuid::now_v7());
    for (id, kind, parent, code) in [(quadrant, "quadrant", None, "C-1"), (block, "block", Some(quadrant), "M-1")] {
        sqlx::query(
            "insert into area (id, organization_id, center_id, kind, quadrant_id, code)
             values ($1, $2, $3, $4::area_kind, $5, $6)",
        )
        .bind(id)
        .bind(organization)
        .bind(center)
        .bind(kind)
        .bind(parent)
        .bind(code)
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "insert into area_version (organization_id, area_id, revision, shape, area_m2, perimeter_m, created_by)
         select $1, a.id, 1, '[]', 1, 1, m.id from area a, membership m
         where a.organization_id = $1 and m.organization_id = $1",
    )
    .bind(organization)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("update sampling_point set block_id = $1 where code = 'P-1' and organization_id = $2")
        .bind(block)
        .bind(organization)
        .execute(pool)
        .await
        .unwrap();
    let today = sqlx::query_scalar("select (now() at time zone time_zone)::date from organization limit 1");
    Setup { boss, organization, center, quadrant, today: today.fetch_one(pool).await.unwrap() }
}

impl Setup {
    fn sample(&self, source: Value, quantity: i32) -> Value {
        json!({ "center_id": self.center, "source": source, "stage": "adult", "collected_on": self.today, "quantity": quantity })
    }

    async fn samples(&mut self, filters: &str) -> Vec<Sample> {
        let path = format!("/api/pcr/samples?center_id={}{filters}", self.center);
        self.boss.get(&path).await.read::<Page<Sample>>().rows
    }

    async fn shipments(&mut self, filters: &str) -> Vec<Shipment> {
        let path = format!("/api/pcr/shipments?center_id={}{filters}", self.center);
        self.boss.get(&path).await.read::<Page<Shipment>>().rows
    }

    async fn ship(&mut self, samples: &[Uuid]) -> Uuid {
        let shipment = self.shipment(samples);
        self.boss.post("/api/pcr/shipments", shipment).await.read::<(Uuid, String)>().0
    }

    async fn detail(&mut self, shipment: Uuid) -> ShipmentDetail {
        self.boss.get(&format!("/api/pcr/shipments/{shipment}")).await.read()
    }

    async fn prevalence(&mut self) -> Prevalence {
        self.boss.get(&format!("/api/prevalence?center_id={}&on={}&weeks=12", self.center, self.today)).await.read()
    }

    /// A sample of a past week, already tested, to build the weeks of a quadrant.
    async fn measure(&mut self, weeks_ago: i64, positive: i32, negative: i32) {
        let day = self.today - Duration::weeks(weeks_ago);
        let sample = json!({ "center_id": self.center, "source": { "quadrant": self.quadrant }, "stage": "adult",
            "collected_on": day, "quantity": positive + negative });
        self.boss.post("/api/pcr/samples", sample).await.read::<String>();
        let id = self.samples("").await[0].id;
        let tests = json!({ "tests": [{ "sample_id": id, "positive": positive, "negative": negative, "invalid": 0 }],
            "tested_on": self.today });
        self.boss.post("/api/pcr/tests", tests).await.read::<Value>();
    }

    async fn rule(&mut self, threshold: i32, periods: i32, sample_size: i32) {
        let mut settings: Settings = self.boss.get("/api/settings").await.read();
        settings.wolbachia.threshold = threshold;
        settings.wolbachia.periods = periods;
        settings.wolbachia.sample_size = sample_size;
        self.boss.put("/api/settings", serde_json::to_value(settings).unwrap()).await.read::<()>();
    }

    fn shipment(&self, samples: &[Uuid]) -> Value {
        json!({ "center_id": self.center, "sample_ids": samples, "laboratory": "Lab Central", "tracking": "", "sent_on": self.today })
    }

    fn tests(&self, tests: &[(Uuid, i32, i32, i32)]) -> Value {
        let tests: Vec<Value> = tests
            .iter()
            .map(|(id, p, n, i)| json!({ "sample_id": id, "positive": p, "negative": n, "invalid": i }))
            .collect();
        json!({ "tests": tests, "tested_on": self.today })
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn invalid_mosquitoes_are_tested_again_without_counting_twice(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    let from_bag = s.sample(json!({ "bag": "b-1" }), 10);
    let from_quadrant = s.sample(json!({ "quadrant": s.quadrant }), 5);
    assert_eq!(s.boss.post("/api/pcr/samples", from_bag).await.read::<String>(), "W-000001");
    assert_eq!(s.boss.post("/api/pcr/samples", from_quadrant).await.read::<String>(), "W-000002");
    let samples = s.samples("").await;
    let (second, first) = (samples[0].id, samples[1].id);
    assert_eq!((samples[1].quadrant_code.as_str(), samples[1].bag_code.as_deref()), ("C-1", Some("B-1")));

    let shipment = s.shipment(&[first]);
    assert_eq!(s.boss.post("/api/pcr/shipments", shipment.clone()).await.read::<(Uuid, String)>().1, "E-000001");
    s.boss.post("/api/pcr/shipments", shipment.clone()).await.fails(StatusCode::CONFLICT, "samples_changed");
    let samples = s.samples("").await;
    assert_eq!((samples[1].state(), samples[0].state()), (SampleState::Sent, SampleState::New));
    let choices = s.boss.get(&format!("/api/pcr/choices?center_id={}", s.center)).await.read::<SampleChoices>();
    assert_eq!((choices.laboratories, choices.quadrants.len()), (vec!["Lab Central".to_owned()], 1));

    // One wrong answer stops all of them.
    let wrong = s.tests(&[(first, 7, 1, 2), (second, 5, 1, 0)]);
    s.boss.post("/api/pcr/tests", wrong).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "result_mismatch");
    let right = s.tests(&[(first, 7, 1, 2)]);
    s.boss.post("/api/pcr/tests", right).await.read::<()>();
    assert_eq!(s.samples("").await.iter().find(|x| x.id == first).unwrap().state(), SampleState::Repeat);
    let report = s.prevalence().await;
    assert_eq!((report.quadrants[0].tested, report.quadrants[0].pending), (Tested { positive: 7, negative: 1 }, 7));

    // What was invalid can travel again, and only those are answered.
    s.ship(&[first]).await;
    let repeated = s.tests(&[(first, 1, 1, 0)]);
    s.boss.post("/api/pcr/tests", repeated.clone()).await.read::<()>();
    s.boss.post("/api/pcr/tests", repeated).await.fails(StatusCode::CONFLICT, "samples_changed");
    let report = s.prevalence().await;
    assert_eq!((report.quadrants[0].tested, report.quadrants[0].pending), (Tested { positive: 8, negative: 2 }, 5));
    assert_eq!((report.trend.len(), report.trend[11].1), (12, Tested { positive: 8, negative: 2 }));

    let history = s.boss.get("/api/history/B-1").await.read::<Page<VisitHistory>>().rows;
    let tested = history[0].steps.iter().filter(|step| matches!(step.what, What::Tested { .. })).count();
    assert!(tested == 2 && history[0].steps.iter().any(|x| matches!(x.what, What::Sampled { quantity: 10, .. })));

    let void = format!("/api/pcr/samples/{first}/void");
    s.boss.post(&void, json!({ "reason": "Tubo equivocado" })).await.read::<()>();
    s.boss.post(&void, json!({ "reason": "Otra vez" })).await.fails(StatusCode::CONFLICT, "already_resolved");
    assert_eq!(s.prevalence().await.quadrants[0].tested, Tested::default());
    assert_eq!(s.samples("").await.len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn samples_are_checked_and_private(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    let mut other = setup(&pool, "sur").await;
    let quadrant = json!({ "quadrant": s.quadrant });
    let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
    for (sample, code) in [
        (s.sample(quadrant.clone(), 0), "invalid_sample_quantity"),
        (s.sample(json!({ "bag": "B-9" }), 5), "unknown_bag"),
        (s.sample(json!({ "bag": "B-2" }), 5), "bag_without_quadrant"),
        (s.sample(json!({ "quadrant": other.quadrant }), 5), "unknown_quadrant"),
    ] {
        s.boss.post("/api/pcr/samples", sample).await.fails(unprocessable, code);
    }
    let mut future = s.sample(quadrant.clone(), 5);
    future["collected_on"] = json!(s.today + Duration::days(1));
    s.boss.post("/api/pcr/samples", future).await.fails(unprocessable, "invalid_past_date");

    s.boss.post("/api/pcr/samples", s.sample(quadrant, 5)).await.read::<String>();
    let id = s.samples("").await[0].id;
    let theirs = other.tests(&[(id, 5, 0, 0)]);
    other.boss.post("/api/pcr/tests", theirs).await.fails(StatusCode::CONFLICT, "samples_changed");
    let theirs = other.shipment(&[id]);
    other.boss.post("/api/pcr/shipments", theirs).await.fails(StatusCode::CONFLICT, "samples_changed");
    let void = format!("/api/pcr/samples/{id}/void");
    other.boss.post(&void, json!({ "reason": "Ajena" })).await.fails(StatusCode::NOT_FOUND, "not_found");

    // Supervisors read the prevalence. The lab writes the results.
    join(&pool, s.organization, "sup@norte.test", "supervisor").await;
    let mut supervisor = Client::new(&pool).await;
    supervisor.login("sup@norte.test", PASSWORD).await;
    let samples = format!("/api/pcr/samples?center_id={}", s.center);
    assert_eq!(supervisor.get(&samples).await.read::<Page<Sample>>().rows.len(), 1);
    let theirs = s.shipment(&[id]);
    supervisor.post("/api/pcr/shipments", theirs).await.fails(StatusCode::FORBIDDEN, "forbidden");
    let report = format!("/api/prevalence?center_id={}&on={}&weeks=4", s.center, s.today);
    assert_eq!(supervisor.get(&report).await.read::<Prevalence>().quadrants[0].pending, 5);
    let strange = report.replace("weeks=4", "weeks=5");
    supervisor.get(&strange).await.fails(unprocessable, "invalid_period");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_shipment_is_followed_and_mistakes_are_undone(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    let mut other = setup(&pool, "sur").await;
    for quantity in [10, 5] {
        let sample = s.sample(json!({ "quadrant": s.quadrant }), quantity);
        s.boss.post("/api/pcr/samples", sample).await.read::<String>();
    }
    let ids: Vec<Uuid> = s.samples("").await.iter().rev().map(|x| x.id).collect();
    let (first, second) = (ids[0], ids[1]);

    // Voiding one that never left lets its samples travel again.
    let wrong = s.ship(&ids).await;
    let reason = json!({ "reason": "Era otro laboratorio" });
    s.boss.post(&format!("/api/pcr/shipments/{wrong}/void"), reason.clone()).await.read::<()>();
    s.boss
        .post(&format!("/api/pcr/shipments/{wrong}/void"), reason.clone())
        .await
        .fails(StatusCode::CONFLICT, "already_resolved");
    let sent = s.ship(&ids).await;
    assert_eq!(s.detail(wrong).await.shipment.state(), ShipmentState::Voided);
    assert_eq!(s.detail(sent).await.shipment.state(), ShipmentState::OnTheWay);

    let arrival = format!("/api/pcr/shipments/{sent}/arrival");
    let early = json!({ "received_on": s.today - Duration::days(1) });
    s.boss.post(&arrival, early).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "received_before_sent");
    s.boss.post(&arrival, json!({ "received_on": s.today })).await.read::<()>();
    let received = s.detail(sent).await;
    assert!(received.shipment.state() == ShipmentState::Received && received.received.is_some());
    s.boss.post(&arrival, json!({ "received_on": null })).await.read::<()>();
    assert_eq!(s.detail(sent).await.shipment.state(), ShipmentState::OnTheWay);

    let template = s.boss.get(&format!("/api/pcr/shipments/{sent}/template?language=es")).await;
    let template = template.text();
    assert!(template.contains("W-000001,C-1,10,,,") && template.contains("W-000002,C-1,5,,,"), "{template}");

    // An answer belongs to its shipment, and one that is undone goes back to wait there.
    let tests = s.tests(&[(first, 7, 1, 2)]);
    s.boss.post("/api/pcr/tests", tests).await.read::<()>();
    let detail = s.detail(sent).await;
    assert_eq!((detail.shipment.answered, detail.samples[0].mosquitoes(), detail.samples[1].answer), (1, 10, None));
    s.boss
        .post(&format!("/api/pcr/shipments/{sent}/void"), reason.clone())
        .await
        .fails(StatusCode::CONFLICT, "shipment_has_results");
    let again = s.ship(&[first]).await;
    let undo = format!("/api/pcr/samples/{first}/undo");
    s.boss.post(&undo, reason.clone()).await.fails(StatusCode::CONFLICT, "sample_sent_again");
    s.boss.post(&format!("/api/pcr/shipments/{again}/void"), reason.clone()).await.read::<()>();
    other.boss.post(&undo, reason.clone()).await.fails(StatusCode::NOT_FOUND, "not_found");
    s.boss.post(&undo, reason.clone()).await.read::<()>();
    assert_eq!(s.prevalence().await.quadrants[0].tested, Tested::default());
    assert_eq!(s.samples("&state=sent").await.len(), 2);

    let tests = s.tests(&[(first, 8, 2, 0), (second, 5, 0, 0)]);
    s.boss.post("/api/pcr/tests", tests).await.read::<()>();
    assert_eq!(s.detail(sent).await.shipment.state(), ShipmentState::Done);
    let story = s.boss.get(&format!("/api/pcr/samples/{first}")).await.read::<SampleDetail>();
    assert!(story.can_undo && !story.is_void);
    let undone = story.story.iter().filter(|m| matches!(m.step, SampleStep::Undone { .. })).count();
    let sent_times = story.story.iter().filter(|m| matches!(m.step, SampleStep::Sent { .. })).count();
    assert_eq!((undone, sent_times, story.story.len()), (1, 3, 9));

    // Each search, alone.
    for (filters, expected) in [
        ("&state=done", 2),
        ("&state=new", 0),
        ("&stage=larva", 0),
        ("&text=w-000002", 1),
        (&format!("&quadrant={}", s.quadrant), 2),
        (&format!("&from={}", s.today + Duration::days(1)), 0),
        (&format!("&after={second}"), 1),
    ] {
        assert_eq!(s.samples(filters).await.len(), expected, "{filters}");
    }
    for (filters, expected) in [
        ("&state=done", 1),
        ("&state=voided", 2),
        ("&state=on_the_way", 0),
        ("&text=w-000002", 2),
        ("&laboratory=Otro", 0),
        (&format!("&to={}", s.today), 3),
        (&format!("&after={sent}"), 1),
    ] {
        assert_eq!(s.shipments(filters).await.len(), expected, "{filters}");
    }
    other.boss.get(&format!("/api/pcr/shipments/{sent}")).await.fails(StatusCode::NOT_FOUND, "not_found");
    other.boss.get(&format!("/api/pcr/samples/{first}")).await.fails(StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = "../../migrations")]
async fn dengue_and_ct_come_with_wolbachia_or_later(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    for _ in 0..2 {
        let sample = s.sample(json!({ "bag": "B-1" }), 10);
        s.boss.post("/api/pcr/samples", sample).await.read::<String>();
    }
    let ids: Vec<Uuid> = s.samples("").await.iter().rev().map(|x| x.id).collect();
    let (first, second) = (ids[0], ids[1]);
    let today = s.today;
    let test = |id: Uuid, found: Value| {
        let mut test = found;
        test["sample_id"] = json!(id);
        json!({ "tests": [test], "tested_on": today })
    };
    for wrong in [
        json!({ "negative": 10, "ct": 2450 }),
        json!({ "dengue": "negative", "dengue_ct": 3010 }),
        json!({ "positive": 10, "ct": 6001 }),
        json!({}),
    ] {
        let failed = s.boss.post("/api/pcr/tests", test(first, wrong)).await;
        failed.fails(StatusCode::UNPROCESSABLE_ENTITY, "result_mismatch");
    }
    let all = json!({ "positive": 8, "negative": 2, "ct": 2450, "dengue": "denv2", "dengue_ct": 3010 });
    s.boss.post("/api/pcr/tests", test(first, all.clone())).await.read::<()>();
    s.boss.post("/api/pcr/tests", test(first, all)).await.fails(StatusCode::CONFLICT, "samples_changed");
    let shipment = s.shipment(&[first]);
    s.boss.post("/api/pcr/shipments", shipment).await.fails(StatusCode::CONFLICT, "samples_changed");

    // Another one is done for Wolbachia and travels again, only for dengue.
    s.boss.post("/api/pcr/tests", s.tests(&[(second, 5, 5, 0)])).await.read::<()>();
    let mut shipment = s.shipment(&[second]);
    shipment["asks_dengue"] = json!(true);
    let sent = s.boss.post("/api/pcr/shipments", shipment).await.read::<(Uuid, String)>().0;
    assert_eq!((s.samples("&state=sent").await.len(), s.samples("&state=done").await.len()), (1, 1));
    let again = test(second, json!({ "positive": 5, "negative": 5 }));
    s.boss.post("/api/pcr/tests", again).await.fails(StatusCode::CONFLICT, "samples_changed");
    s.boss.post("/api/pcr/tests", test(second, json!({ "dengue": "invalid" }))).await.read::<()>();
    let detail = s.detail(sent).await;
    assert!(detail.shipment.asks_dengue && detail.shipment.state() == ShipmentState::Done);
    assert_eq!((detail.samples[0].mosquitoes(), detail.samples[0].sample.attempts), (10, 1));
    assert_eq!((s.samples("&dengue=unknown").await.len(), s.samples("&dengue=positive").await[0].id), (1, first));
    let known = |positive, tested| DengueSamples { positive, tested };
    assert_eq!(s.prevalence().await.quadrants[0].dengue, known(1, 1));
    s.boss.post("/api/pcr/tests", test(second, json!({ "dengue": "negative" }))).await.read::<()>();
    assert_eq!(s.samples("&dengue=negative").await[0].dengue, Some(Dengue::Negative));
    let report = s.prevalence().await;
    assert_eq!(report.quadrants[0].dengue, known(1, 2));
    assert_eq!(report.quadrants[0].tested, Tested { positive: 13, negative: 7 });
    let path = format!("/api/report?center_id={}&on={}&by=week", s.center, s.today);
    assert_eq!(s.boss.get(&path).await.read::<Report>().now.dengue, known(1, 2));

    let story = s.boss.get(&format!("/api/pcr/samples/{first}")).await.read::<SampleDetail>().story;
    let SampleStep::Tested(answer) = &story[1].step else { panic!("{story:?}") };
    assert_eq!((answer.found.ct, answer.found.dengue), (Some(2450), Some(Dengue::Denv2)));
    let history = s.boss.get("/api/history/B-1").await.read::<Page<VisitHistory>>().rows;
    let is_told = |what: &What| matches!(what, What::Tested { found, .. } if found.dengue_ct == Some(3010));
    assert!(history[0].steps.iter().any(|step| is_told(&step.what)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn papers_stay_with_their_shipment(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    let mut other = setup(&pool, "sur").await;
    let sample = s.sample(json!({ "quadrant": s.quadrant }), 5);
    s.boss.post("/api/pcr/samples", sample).await.read::<String>();
    let id = s.samples("").await[0].id;
    let sent = s.ship(&[id]).await;
    let path = format!("/api/pcr/shipments/{sent}/papers?name=Informe%20firmado");
    s.boss.upload(&path, b"<html>").await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_paper");
    other.boss.upload(&path, b"%PDF-1.7 x").await.fails(StatusCode::NOT_FOUND, "not_found");
    s.boss.upload(&path, b"%PDF-1.7 x").await.read::<()>();
    let papers = s.detail(sent).await.papers;
    assert_eq!((papers.len(), papers[0].name.as_str(), papers[0].is_pdf), (1, "Informe firmado", true));
    let paper = format!("/api/pcr/papers/{}", papers[0].id);
    assert_eq!(s.boss.get(&paper).await.text(), "%PDF-1.7 x");
    other.boss.get(&paper).await.fails(StatusCode::NOT_FOUND, "not_found");
    other.boss.post(&format!("{paper}/void"), json!({})).await.fails(StatusCode::NOT_FOUND, "not_found");
    s.boss.post(&format!("{paper}/void"), json!({})).await.read::<()>();
    assert!(s.detail(sent).await.papers.is_empty());
    s.boss.get(&paper).await.fails(StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_quadrant_above_the_threshold_week_after_week_is_ready_to_stop(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    s.rule(60, 2, 10).await;
    // Four mosquitoes are not a measurement, whatever they say.
    s.measure(2, 4, 0).await;
    let first = s.prevalence().await;
    assert_eq!(first.rule.threshold, 60);
    assert_eq!(first.quadrants[0].establishment.standing, Standing::TooFew);
    // The weeks are named by the day they start on, which the organization chooses.
    let week_of =
        |day: Date| move |start: Option<Date>| start.is_some_and(|s| (s..s + Duration::days(7)).contains(&day));
    assert!(week_of(s.today - Duration::weeks(2))(first.quadrants[0].establishment.last_measured));

    s.measure(1, 8, 2).await;
    let climbing = s.prevalence().await;
    assert_eq!(climbing.quadrants[0].establishment.standing, Standing::Above);
    assert_eq!(climbing.quadrants[0].establishment.weeks_above, 1);

    s.measure(0, 9, 1).await;
    let ready = s.prevalence().await.quadrants.remove(0);
    assert_eq!((ready.establishment.standing, ready.establishment.weeks_above), (Standing::Ready, 2));
    assert!(week_of(s.today - Duration::weeks(1))(ready.establishment.started_on));
    // Mosquitoes caught in a trap, not raised from the eggs of an ovitrap.
    assert_eq!(ready.methods, vec![(Method::TrappedAdults, 24)]);
    assert!(!ready.only_reared_eggs());

    // The supervisor can ask for more weeks before calling it established.
    s.rule(60, 4, 10).await;
    let stricter = s.prevalence().await.quadrants.remove(0);
    assert_eq!(stricter.establishment.standing, Standing::Above);
}

#[sqlx::test(migrations = "../../migrations")]
async fn eggs_raised_from_a_bag_are_the_weakest_measurement(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    let from_bag = s.sample(json!({ "bag": "b-1" }), 10);
    s.boss.post("/api/pcr/samples", from_bag).await.read::<String>();
    let id = s.samples("").await[0].id;
    assert_eq!(s.samples("").await[0].method, Method::RearedEggs);
    let tests = json!({ "tests": [{ "sample_id": id, "positive": 10, "negative": 0, "invalid": 0 }],
        "tested_on": s.today });
    s.boss.post("/api/pcr/tests", tests).await.read::<Value>();
    let quadrant = s.prevalence().await.quadrants.remove(0);
    assert_eq!(quadrant.methods, vec![(Method::RearedEggs, 10)]);
    assert!(quadrant.only_reared_eggs());

    // A bag is always eggs that were raised, and eggs that were raised always come in a bag.
    let mut wrong = s.sample(json!({ "bag": "b-1" }), 3);
    wrong["method"] = json!("trapped_adults");
    s.boss.post("/api/pcr/samples", wrong).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "bag_is_reared_eggs");
    let mut orphan = s.sample(json!({ "quadrant": s.quadrant }), 3);
    orphan["method"] = json!("reared_eggs");
    s.boss.post("/api/pcr/samples", orphan).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "reared_eggs_need_a_bag");
    // Larvae taken from the water where they were born say so by themselves.
    let mut larvae = s.sample(json!({ "quadrant": s.quadrant }), 3);
    larvae["stage"] = json!("larva");
    s.boss.post("/api/pcr/samples", larvae).await.read::<String>();
    assert_eq!(s.samples("").await[0].method, Method::HabitatLarvae);
}

/// Heat spells are seen in the weather already stored, and the measurements that follow carry their mark.
#[sqlx::test(migrations = "../../migrations")]
async fn a_heat_spell_is_seen_in_the_weather_and_watches_the_weeks_after_it(pool: PgPool) {
    let mut s = setup(&pool, "calor").await;
    // Three hot days in a row, one cooler day, then another hot one.
    let weather = |day: Date, highest: f64| {
        sqlx::query(
            "insert into weather_day (organization_id, center_id, latitude, longitude, day, temperature, lowest,
                                      highest, rain_mm, wind_kmh, wind_from, is_forecast)
             values ($1, $2, 388, -1982, $3, 30, 22, $4, 0, 5, 90, false)",
        )
        .bind(s.organization)
        .bind(s.center)
        .bind(day)
        .bind(highest as f32)
    };
    let started = s.today - Duration::days(20);
    for (days, highest) in [(0, 39.0), (1, 43.6), (2, 38.5), (3, 26.0), (4, 41.0)] {
        weather(started + Duration::days(days), highest).execute(&pool).await.unwrap();
    }

    // With no threshold set, the weather is just weather.
    assert!(s.prevalence().await.heat.is_empty(), "nothing is heat until the organization says what heat is");
    let mut settings: Settings = s.boss.get("/api/settings").await.read();
    settings.heat.above_c = Some(38.0);
    settings.heat.weeks_after = 4;
    s.boss.put("/api/settings", serde_json::to_value(&settings).unwrap()).await.read::<()>();

    // The spells are written down when the weather is brought, once.
    for _ in 0..2 {
        aedes_server::heat::note(&pool, s.organization, s.center).await.unwrap();
    }
    let spells = s.prevalence().await.heat;
    assert_eq!(spells.len(), 2, "the cool day splits them, and nothing is written twice");
    assert_eq!(spells[0].started_on, started);
    assert_eq!(spells[0].ended_on, started + Duration::days(2));
    assert_eq!(spells[0].highest, f64::from(43.6_f32), "the hottest reading of the spell");
    assert_eq!(spells[0].days(), 3);

    // A measurement taken inside the window is watched; one before the spell is not.
    let rule = s.prevalence().await.heat_rule;
    assert!(spells[0].watches(s.today, rule));
    assert!(!spells[0].watches(started - Duration::days(1), rule));

    // A threshold no thermometer would read is refused, and nothing is changed.
    let mut wrong: Settings = s.boss.get("/api/settings").await.read();
    wrong.heat.above_c = Some(99.0);
    s.boss
        .put("/api/settings", serde_json::to_value(&wrong).unwrap())
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_settings");
    assert_eq!(s.prevalence().await.heat_rule.above_c, Some(38.0));
}
