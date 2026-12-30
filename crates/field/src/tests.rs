#![allow(clippy::unwrap_used)]

use std::{path::PathBuf, sync::Arc};

use aedes_domain::{
    app::{AppReport, AppUpdate},
    field::{
        Batch, BatchReport, Connected, FieldPoint, FieldSupply, Left, LeftPaddle, PlannedRelease, PlannedVisit,
        Rejected, Used,
    },
    incidents::IncidentKind,
    inventory::Unit,
    messages::FieldMessage,
    motorcycles::{FieldMotorcycle, Fuel},
    region::Region,
    releases::Skip,
    signatures::{Drawing, Paper, PaperContent, Side},
};
use sha2::{Digest, Sha256};
use time::macros::{date, datetime};

use super::*;

const TODAY: Date = date!(2027 - 01 - 05);
const NOW: OffsetDateTime = datetime!(2027-01-05 15:00 UTC);

/// A server that answers what the test says.
#[derive(Default)]
struct Fake {
    incidents: Mutex<Vec<OwnIncident>>,
    motorcycles: Vec<FieldMotorcycle>,
    papers: Mutex<Vec<FieldPaper>>,
    messages: Mutex<Vec<FieldMessage>>,
    supplies: Vec<FieldSupply>,
    person: Mutex<Uuid>,
    offline: Mutex<bool>,
    revoked: Mutex<bool>,
    mode_full: Mutex<bool>,
    reject: Mutex<Vec<Rejected>>,
    received: Mutex<Vec<Batch>>,
    points: Vec<FieldPoint>,
    visits: Vec<PlannedVisit>,
    open_workday: Mutex<Option<WorkdayRecord>>,
    releases: Mutex<Vec<PlannedRelease>>,
    lots: Mutex<Vec<FieldLot>>,
    next_app: Mutex<Option<AppUpdate>>,
    reports: Mutex<Vec<AppReport>>,
    voided: Mutex<Vec<Uuid>>,
    /// One that this version of the app does not know.
    new_language: Mutex<Option<Value>>,
    /// Whether each plan was sent whole.
    answered: Mutex<Vec<bool>>,
    /// Runs while the batch travels.
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Fake {
    fn answer<T>(&self, value: T) -> std::result::Result<T, RemoteError> {
        if *self.offline.lock().unwrap() {
            Err(RemoteError::Offline)
        } else if *self.revoked.lock().unwrap() {
            Err(RemoteError::Code("unauthenticated".into()))
        } else {
            Ok(value)
        }
    }
}

impl Remote for Arc<Fake> {
    fn connect(&self, _: &str, _: &str) -> std::result::Result<Connected, RemoteError> {
        self.answer(Connected { token: "t".into(), person_id: *self.person.lock().unwrap() })
    }

    fn snapshot(&self, _: &Session, known: Option<&str>) -> std::result::Result<Option<String>, RemoteError> {
        let plan = Snapshot {
            voided: self.voided.lock().unwrap().clone(),
            organization: "Norte".into(),
            region: Region::default(),
            person_name: "Leo".into(),
            location_mode: if *self.mode_full.lock().unwrap() { LocationMode::Full } else { LocationMode::Visits },
            points: self.points.clone(),
            visits: self.visits.clone(),
            open_workday: self.open_workday.lock().unwrap().clone(),
            releases: self.releases.lock().unwrap().clone(),
            lots: self.lots.lock().unwrap().clone(),
            incidents: self.incidents.lock().unwrap().clone(),
            motorcycles: self.motorcycles.clone(),
            papers: self.papers.lock().unwrap().clone(),
            messages: self.messages.lock().unwrap().clone(),
            supplies: self.supplies.clone(),
        };
        let mut plan = serde_json::to_value(plan).unwrap();
        if let Some(language) = self.new_language.lock().unwrap().as_ref() {
            plan["region"]["language"] = language.clone();
        }
        let text = plan.to_string();
        let is_known = known == Some(remote::hex(&Sha256::digest(&text)).as_str());
        self.answered.lock().unwrap().push(!is_known);
        self.answer((!is_known).then_some(text))
    }

    fn sync(&self, _: &Session, batch: &Batch) -> std::result::Result<BatchReport, RemoteError> {
        if let Some(run) = self.meanwhile.lock().unwrap().take() {
            run();
        }
        self.answer(())?;
        self.received.lock().unwrap().push(batch.clone());
        Ok(BatchReport { rejected: self.reject.lock().unwrap().clone() })
    }

    fn map(&self, _: &Session, _: &Path) -> std::result::Result<(), RemoteError> {
        self.answer(())
    }

    fn next_app(&self, _: &Session, has: &AppReport) -> std::result::Result<Option<AppUpdate>, RemoteError> {
        self.reports.lock().unwrap().push(has.clone());
        self.answer(self.next_app.lock().unwrap().clone())
    }

    fn app(&self, _: &Session, _: &AppUpdate, to: &Path) -> std::result::Result<(), RemoteError> {
        std::fs::write(to, "app").unwrap();
        self.answer(())
    }

    fn push(&self, _: &Session, _: &PushId) -> std::result::Result<Option<PushApp>, RemoteError> {
        self.answer(None)
    }
}

struct Setup {
    path: PathBuf,
    server: Arc<Fake>,
    field: Arc<Field<Arc<Fake>>>,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.path.parent().unwrap());
    }
}

fn pairing() -> String {
    Pairing { server: "https://example.test".into(), code: "ab".repeat(32) }.to_text()
}

fn paddles() -> FieldSupply {
    FieldSupply {
        lot_id: Uuid::from_u128(1),
        name: "Papeletas".into(),
        lot_code: "L-000001".into(),
        unit: Unit::Piece,
        left: 5,
    }
}

fn setup() -> Setup {
    let point = |code: &str| FieldPoint {
        id: Uuid::now_v7(),
        code: code.into(),
        name: code.into(),
        latitude: 19.0,
        longitude: -99.0,
        trap: (code == "P-2").then(|| "T-000002".into()),
        paddle: None,
    };
    let points = vec![point("P-1"), point("P-2"), point("P-3")];
    let plan = |i: usize, due_on| PlannedVisit { id: Uuid::now_v7(), point_id: points[i].id, due_on, is_done: false };
    let visits = vec![plan(0, TODAY), plan(1, date!(2027 - 01 - 04)), plan(2, date!(2027 - 01 - 06))];
    let server = Arc::new(Fake {
        points,
        visits,
        supplies: vec![paddles()],
        person: Mutex::new(Uuid::now_v7()),
        ..Fake::default()
    });
    let folder = std::env::temp_dir().join(format!("aedes-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("field.db");
    let field = Arc::new(Field::open(&path, &[7; 32], server.clone()).unwrap());
    field.connect(&pairing()).unwrap();
    field.sync().unwrap();
    Setup { path, server, field }
}

impl Setup {
    fn collected(&self, point: usize, bag: &str) -> SaveVisit {
        SaveVisit {
            point_id: self.server.points[point].id,
            corrects: None,
            outcome: Outcome::Collected { has_eggs: true, bag_code: bag.into() },
            left: Left::default(),
            supplies: Vec::new(),
            location: None,
        }
    }

    fn today(&self) -> Today {
        match self.field.phone(TODAY, NOW).unwrap() {
            Phone::Ready(today) => *today,
            other => panic!("{other:?}"),
        }
    }

    fn sent(&self) -> Batch {
        self.server.received.lock().unwrap().last().unwrap().clone()
    }
}

#[test]
fn a_day_without_signal_arrives_later_and_survives_a_restart() {
    let mut s = setup();
    assert_eq!(s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW), Err("no_workday".into()));
    *s.server.offline.lock().unwrap() = true;
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.save_visit(s.collected(0, "b-1"), TODAY, NOW).unwrap();
    assert_eq!(s.field.sync(), Err("offline".into()));

    s.field = Arc::new(Field::open(&s.path, &[7; 32], s.server.clone()).unwrap());
    let today = s.today();
    assert_eq!((today.waiting, today.workday_started_at), (2, Some(NOW)));
    // Late ones appear, future ones do not, and what is done goes last.
    let order: Vec<_> = today.stops.iter().map(|s| (s.point.code.as_str(), s.late_since, s.done.is_some())).collect();
    assert_eq!(order, [("P-2", Some(date!(2027 - 01 - 04)), false), ("P-1", None, true)]);

    *s.server.offline.lock().unwrap() = false;
    s.field.sync().unwrap();
    assert_eq!(s.today().waiting, 0);
    let batch = s.sent();
    assert_eq!((batch.workdays.len(), batch.visits.len()), (1, 1));
    assert_eq!(batch.visits[0].assignment_id, Some(s.server.visits[0].id));
    assert_eq!(batch.visits[0].outcome, Outcome::Collected { has_eggs: true, bag_code: "B-1".into() });
}

#[test]
fn the_database_cannot_be_read_without_its_key() {
    let s = setup();
    assert!(Field::open(&s.path, &[8; 32], s.server.clone()).is_err());
    let bytes = std::fs::read(&s.path).unwrap();
    assert!(!bytes.starts_with(b"SQLite format 3"));
}

#[test]
fn a_change_while_sending_is_sent_again() {
    let s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    let field = s.field.clone();
    *s.server.meanwhile.lock().unwrap() = Some(Box::new(move || field.end_workday(NOW + Duration::HOUR).unwrap()));
    s.field.sync().unwrap();
    assert_eq!(s.server.received.lock().unwrap().len(), 2);
    assert_eq!(s.sent().workdays[0].ended_at, Some(NOW + Duration::HOUR));
}

#[test]
fn a_rejected_visit_is_corrected_in_place() {
    let s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW).unwrap();
    let id = s.today().stops.iter().find_map(|s| s.done.as_ref()).unwrap().visit.unwrap();
    *s.server.reject.lock().unwrap() = vec![Rejected { id, code: "bag_used".into() }];
    s.field.sync().unwrap();
    let today = s.today();
    let done = today.stops.iter().find_map(|s| s.done.as_ref()).unwrap();
    assert_eq!((done.problem.as_deref(), today.waiting), (Some("bag_used"), 0));

    s.server.reject.lock().unwrap().clear();
    s.field.end_workday(NOW).unwrap();
    let fixed = SaveVisit { corrects: Some(id), ..s.collected(0, "B-2") };
    s.field.save_visit(fixed.clone(), TODAY, NOW + Duration::HOUR).unwrap();
    s.field.sync().unwrap();
    let sent = &s.sent().visits[0];
    assert_eq!((sent.id, sent.device_time), (id, NOW));
    // Once accepted it is final.
    assert_eq!(s.field.save_visit(fixed, TODAY, NOW), Err("not_found".into()));
}

#[test]
fn codes_that_do_not_belong_are_noticed_at_once() {
    let s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW).unwrap();
    assert_eq!(s.field.save_visit(s.collected(1, "B-1"), TODAY, NOW), Err("bag_used".into()));
    assert_eq!(s.field.save_visit(s.collected(1, "P-2"), TODAY, NOW), Err("not_a_bag".into()));
    assert_eq!(s.field.find_point(" p-2 ", TODAY).unwrap().point.code, "P-2");
    assert_eq!(s.field.find_point("B-9", TODAY), Err("not_a_point".into()));
    assert_eq!(s.field.connect("P-1"), Err("not_a_pairing_code".into()));
}

#[test]
fn a_disconnected_phone_forgets_everything_but_unsent_work() {
    let s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW).unwrap();
    *s.server.revoked.lock().unwrap() = true;
    assert_eq!(s.field.sync(), Err("unauthenticated".into()));
    assert_eq!(s.field.phone(TODAY, NOW).unwrap(), Phone::Disconnected { waiting: 2 });
    assert!(s.field.find_point("P-1", TODAY).is_err());

    // Another person never sends it as their own.
    *s.server.revoked.lock().unwrap() = false;
    let first = std::mem::replace(&mut *s.server.person.lock().unwrap(), Uuid::now_v7());
    s.field.connect(&pairing()).unwrap();
    s.field.sync().unwrap();
    assert!(s.server.received.lock().unwrap().is_empty());
    assert_eq!(s.today().waiting, 0);

    *s.server.person.lock().unwrap() = first;
    s.field.connect(&pairing()).unwrap();
    s.field.sync().unwrap();
    assert_eq!(s.sent().visits.len(), 1);
}

#[test]
fn the_route_is_recorded_only_when_allowed_and_during_the_workday() {
    let s = setup();
    let here = Location { latitude: 19.0, longitude: -99.0, accuracy_m: None };
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.save_position(here, NOW).unwrap();
    s.field.sync().unwrap();
    assert!(s.sent().track.is_empty(), "this phone only shares visits");

    *s.server.mode_full.lock().unwrap() = true;
    s.field.sync().unwrap();
    assert!(s.field.records_route(NOW).unwrap());
    s.field.save_position(here, NOW).unwrap();
    s.field.sync().unwrap();
    assert_eq!(s.sent().track.len(), 1);

    s.field.end_workday(NOW + Duration::HOUR).unwrap();
    s.field.save_position(here, NOW + Duration::HOUR * 2).unwrap();
    s.field.sync().unwrap();
    assert!(s.sent().track.is_empty());
    assert!(!s.field.records_route(NOW + Duration::HOUR * 2).unwrap());
}

#[test]
fn a_forgotten_workday_ends_at_its_last_visit() {
    let s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW + Duration::HOUR).unwrap();
    let Phone::Ready(tomorrow) = s.field.phone(date!(2027 - 01 - 06), NOW + Duration::hours(20)).unwrap() else {
        panic!("not ready")
    };
    assert_eq!(tomorrow.workday_started_at, None);
    s.field.sync().unwrap();
    assert_eq!(s.sent().workdays[0].ended_at, Some(NOW + Duration::HOUR));
}

const HERE: Location = Location { latitude: 19.0, longitude: -99.0, accuracy_m: None };

#[test]
fn a_scan_opens_what_was_already_saved() {
    let s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.save_visit(SaveVisit { outcome: Outcome::Closed, ..s.collected(0, "") }, TODAY, NOW).unwrap();
    s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW).unwrap();
    assert_eq!(s.field.save_visit(s.collected(0, "B-2"), TODAY, NOW), Err("already_visited".into()));

    let id = s.field.find_point("P-1", TODAY).unwrap().done.unwrap().visit.unwrap();
    *s.server.reject.lock().unwrap() = vec![Rejected { id, code: "bag_used".into() }];
    s.field.sync().unwrap();
    assert_eq!(s.field.save_visit(s.collected(0, "B-2"), TODAY, NOW), Err("correct_first".into()));
    let found = s.field.find_point("P-1", TODAY).unwrap().done.unwrap();
    assert_eq!((found.visit, found.problem.as_deref()), (Some(id), Some("bag_used")));
    assert_eq!((s.today().waiting, s.today().rejected), (0, 1));
}

#[test]
fn a_rejected_visit_stays_when_its_point_leaves_the_plan() {
    let mut s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW).unwrap();
    let id = s.field.find_point("P-1", TODAY).unwrap().done.unwrap().visit.unwrap();
    *s.server.reject.lock().unwrap() = vec![Rejected { id, code: "bag_used".into() }];
    s.field.sync().unwrap();
    let empty = Arc::new(Fake { person: Mutex::new(*s.server.person.lock().unwrap()), ..Fake::default() });
    s.field = Arc::new(Field::open(&s.path, &[7; 32], empty).unwrap());
    s.field.sync().unwrap();
    assert_eq!(s.today().stops[0].point.code, "P-1");
}

#[test]
fn the_route_pauses_without_visits_and_never_passes_the_end() {
    let s = setup();
    *s.server.mode_full.lock().unwrap() = true;
    s.field.sync().unwrap();
    s.field.start_workday(TODAY, NOW).unwrap();
    assert_eq!(s.today().route, Some(Route::Blocked));
    s.field.set_recording(true);
    assert_eq!(s.today().route, Some(Route::Recording));
    let hour = |n: i64| NOW + Duration::hours(n);
    s.field.save_visit(s.collected(0, "B-1"), TODAY, hour(1)).unwrap();
    for n in [1, 3, 6] {
        s.field.save_position(HERE, hour(n)).unwrap();
    }
    // A clock far ahead does not end the workday by itself.
    s.field.save_position(HERE, hour(40)).unwrap();
    assert!(s.today().workday_started_at.is_some());
    assert!(!s.field.records_route(hour(6)).unwrap());

    s.field.phone(TODAY, hour(20)).unwrap();
    s.field.sync().unwrap();
    let batch = s.sent();
    assert_eq!(batch.workdays[0].ended_at, Some(hour(1)));
    assert_eq!(batch.track.iter().map(|t| t.recorded_at).collect::<Vec<_>>(), [hour(1)]);
}

#[test]
fn an_open_workday_can_be_ended_after_connecting_again() {
    let s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.sync().unwrap();
    *s.server.revoked.lock().unwrap() = true;
    assert!(s.field.sync().is_err());
    *s.server.revoked.lock().unwrap() = false;
    s.field.connect(&pairing()).unwrap();
    s.field.sync().unwrap();
    s.field.end_workday(NOW + Duration::HOUR).unwrap();
    s.field.sync().unwrap();
    assert_eq!(s.sent().workdays[0].ended_at, Some(NOW + Duration::HOUR));
}

#[test]
fn a_replacement_phone_continues_the_workday() {
    let s = setup();
    let now = OffsetDateTime::now_utc();
    let open = WorkdayRecord { id: Uuid::now_v7(), started_at: now - Duration::HOUR, ended_at: None };
    *s.server.open_workday.lock().unwrap() = Some(open.clone());
    s.field.sync().unwrap();
    assert!(s.server.received.lock().unwrap().is_empty(), "the server already has it");
    s.field.end_workday(now).unwrap();
    // The server may not know yet that it ended.
    s.field.sync().unwrap();
    s.field.sync().unwrap();
    assert_eq!(s.sent().workdays, [WorkdayRecord { ended_at: Some(now), ..open }]);
    assert_eq!(s.today().workday_started_at, None);
}

#[test]
fn the_street_map_continues_where_it_stopped() {
    let folder = std::env::temp_dir().join(format!("aedes-map-{}", Uuid::now_v7()));
    let served = folder.join("files");
    std::fs::create_dir_all(&served).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let files = tower_http::services::ServeDir::new(&folder);
    runtime.spawn(async move { axum::serve(listener, axum::Router::new().fallback_service(files)).await });

    let session = Session { server, token: String::new(), owner: Uuid::nil() };
    let (remote, to) = (Http::default(), folder.join("map.pmtiles"));
    let (part, version) = (to.with_extension("part"), to.with_extension("version"));
    let whole = [b"PMTiles".to_vec(), (0..200_000).map(|n| n as u8).collect()].concat();
    let source = served.join("map.pmtiles");

    // A page of a public network is not a map.
    std::fs::write(&source, "<html>").unwrap();
    assert_eq!(remote.map(&session, &to), Err(RemoteError::Offline));
    assert!(!to.exists());

    std::fs::write(&source, &whole).unwrap();
    remote.map(&session, &to).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), whole);

    // Marked, to see that the start is not downloaded again.
    let mut half = whole[..100_000].to_vec();
    half[50] = !half[50];
    std::fs::write(&part, &half).unwrap();
    remote.map(&session, &to).unwrap();
    let joined = std::fs::read(&to).unwrap();
    assert_eq!((joined[50], &joined[51..]), (half[50], &whole[51..]));

    // The server has another map now.
    std::fs::write(&part, &half).unwrap();
    std::fs::write(&version, "Fri, 09 Aug 1996 14:21:40 GMT").unwrap();
    remote.map(&session, &to).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), whole);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_release_is_made_once_and_its_lot_goes_down() {
    let s = setup();
    let lot = |code: &str| FieldLot { id: Uuid::now_v7(), code: code.into(), left: 1000 };
    let lots = vec![lot("M-000001"), lot("M-000002")];
    let plan = |due_on| PlannedRelease {
        id: Uuid::now_v7(),
        point: s.server.points[0].clone(),
        quadrant: Some("C-1".into()),
        due_on,
        quantity: 200,
        is_done: false,
    };
    let plans = vec![plan(TODAY), plan(date!(2027 - 01 - 04)), plan(date!(2027 - 01 - 06))];
    *s.server.lots.lock().unwrap() = lots.clone();
    *s.server.releases.lock().unwrap() = plans.clone();
    s.field.sync().unwrap();
    assert_eq!(s.today().releases.iter().map(|r| r.late_since.is_some()).collect::<Vec<_>>(), [false, true]);

    let release =
        |plan: &PlannedRelease, outcome| SaveRelease { plan_id: plan.id, corrects: None, outcome, location: None };
    let free = |quantity| ReleaseOutcome::Released { lot_id: lots[1].id, quantity };
    assert_eq!(s.field.save_release(release(&plans[0], free(150)), TODAY, NOW).unwrap_err(), "no_workday");
    s.field.start_workday(TODAY, NOW).unwrap();
    assert_eq!(s.field.save_release(release(&plans[0], free(0)), TODAY, NOW).unwrap_err(), "invalid_release_quantity");
    s.field.save_release(release(&plans[0], free(150)), TODAY, NOW).unwrap();
    assert_eq!(s.field.save_release(release(&plans[0], free(150)), TODAY, NOW).unwrap_err(), "already_released");
    let skipped = ReleaseOutcome::Skipped { reason: Skip::Weather };
    s.field.save_release(release(&plans[1], skipped), TODAY, NOW).unwrap();

    // The lot used last is offered first, without what is already out.
    let today = s.today();
    assert_eq!((today.lots[0].code.as_str(), today.lots[0].left), ("M-000002", 850));
    assert!(today.releases.iter().all(|r| r.done.is_some()));

    let sent = s.server.releases.lock().unwrap().clone();
    let first = today.releases.iter().find(|r| r.plan_id == sent[0].id).unwrap().done.clone().unwrap();
    *s.server.reject.lock().unwrap() = vec![Rejected { id: first.release.unwrap(), code: "unknown_lot".into() }];
    s.field.sync().unwrap();
    assert_eq!(s.sent().releases.len(), 2);
    let again = SaveRelease {
        corrects: first.release,
        outcome: ReleaseOutcome::Released { lot_id: lots[0].id, quantity: 150 },
        ..release(&plans[0], free(1))
    };
    s.server.reject.lock().unwrap().clear();
    s.field.save_release(again, TODAY, NOW).unwrap();
    s.field.sync().unwrap();
    assert_eq!(s.sent().releases[0].outcome, ReleaseOutcome::Released { lot_id: lots[0].id, quantity: 150 });
    assert_eq!(s.today().rejected, 0);
}

#[test]
fn a_phone_of_the_first_version_keeps_what_it_had() {
    let s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW).unwrap();
    let path = s.path.clone();
    let key = format!("x'{}'", "07".repeat(32));
    let db = rusqlite::Connection::open(&path).unwrap();
    db.pragma_update(None, "key", key).unwrap();
    // The table as the first version made it.
    db.execute_batch(
        "alter table record rename to newer; drop index record_waiting;
         create table record (id text primary key, owner text not null,
             kind text not null check (kind in ('workday', 'visit')), day text not null, body text not null, point text,
             status text not null default 'waiting' check (status in ('waiting', 'sent', 'rejected')), problem text,
             version integer not null default 1) strict;
         insert into record select * from newer; drop table newer;
         create index record_waiting on record (owner, status); pragma user_version = 1;",
    )
    .unwrap();
    drop(db);
    let field = Field::open(&path, &[7; 32], s.server.clone()).unwrap();
    field.sync().unwrap();
    assert_eq!((s.sent().workdays.len(), s.sent().visits.len()), (1, 1));
}

#[test]
fn a_problem_is_reported_without_signal_nor_workday_and_its_answer_comes_back() {
    let s = setup();
    *s.server.offline.lock().unwrap() = true;
    let new = |description: &str| SaveIncident {
        kind: IncidentKind::Safety,
        description: description.into(),
        is_urgent: true,
        location: None,
    };
    assert_eq!(s.field.report(new(" "), TODAY, NOW), Err("invalid_note".into()));
    s.field.report(new(" Perro suelto "), TODAY, NOW).unwrap();
    assert!(s.field.sync().is_err());
    let own = s.today().incidents;
    assert_eq!((own.len(), &own[0].state, own[0].description.as_str()), (1, &OwnState::Waiting, "Perro suelto"));

    *s.server.offline.lock().unwrap() = false;
    let closed = OwnState::Closed { reason: "Se cambió el punto".into() };
    *s.server.incidents.lock().unwrap() = vec![OwnIncident { state: closed.clone(), ..own[0].clone() }];
    s.field.sync().unwrap();
    assert_eq!((s.sent().incidents.len(), s.sent().incidents[0].device_time), (1, NOW));
    let own = s.today().incidents;
    assert_eq!((own.len(), &own[0].state), (1, &closed));
}

#[test]
fn fuel_is_written_without_signal_and_sent_later() {
    let s = setup();
    *s.server.offline.lock().unwrap() = true;
    let motorcycle_id = Uuid::now_v7();
    let load = |milliliters| SaveFuel {
        motorcycle_id,
        fuel: Fuel { milliliters, cost_cents: 12_000, odometer: 1500, is_full: true },
    };
    assert_eq!(s.field.save_fuel(load(0), TODAY, NOW), Err("invalid_liters".into()));
    s.field.save_fuel(load(5250), TODAY, NOW).unwrap();
    assert_eq!((s.today().fuel[0].fuel.milliliters, s.today().waiting), (5250, 1));

    *s.server.offline.lock().unwrap() = false;
    s.field.sync().unwrap();
    let sent = &s.sent().fuel[0];
    assert_eq!((sent.motorcycle_id, sent.device_time, s.today().waiting), (motorcycle_id, NOW, 0));
}

#[test]
fn a_paper_is_signed_once_without_signal() {
    let s = setup();
    let content = PaperContent::Return { motorcycle: "Moto, AB-12".into(), odometer: 900, note: None };
    let paper = FieldPaper { folio: 7, at: NOW, side: Side::Gives, other_name: "Ana".into(), content };
    *s.server.papers.lock().unwrap() = vec![paper.clone()];
    s.field.sync().unwrap();
    assert_eq!(s.today().papers, [paper]);

    *s.server.offline.lock().unwrap() = true;
    let sign = |x| SignPaper { paper: Paper::Return, folio: 7, drawing: Drawing(vec![vec![(0, 0), (x, 90)]]) };
    assert_eq!(s.field.sign(sign(5), TODAY, NOW), Err("invalid_signature".into()));
    s.field.sign(sign(400), TODAY, NOW).unwrap();
    assert_eq!(s.field.sign(sign(400), TODAY, NOW), Err("already_signed".into()));
    assert_eq!((s.today().papers.len(), s.today().waiting), (0, 1));

    *s.server.offline.lock().unwrap() = false;
    s.field.sync().unwrap();
    let sent = &s.sent().signatures[0];
    assert_eq!((sent.folio, sent.device_time, s.today().waiting), (7, NOW, 0));
}

#[test]
fn a_message_is_read_once_without_signal() {
    let s = setup();
    let message = |body: &str, is_seen| FieldMessage {
        id: Uuid::now_v7(),
        body: body.into(),
        sent_by: Some("Ana".into()),
        at: NOW,
        is_seen,
    };
    *s.server.messages.lock().unwrap() = vec![message("Hoy llueve", false), message("Ayer", true)];
    s.field.sync().unwrap();
    let seen = || s.today().messages.iter().map(|m| m.is_seen).collect::<Vec<_>>();
    assert_eq!(seen(), [false, true]);

    *s.server.offline.lock().unwrap() = true;
    for message in s.today().messages {
        s.field.see_message(message.id, TODAY, NOW).unwrap();
        s.field.see_message(message.id, TODAY, NOW).unwrap();
    }
    s.field.see_message(Uuid::now_v7(), TODAY, NOW).unwrap();
    assert_eq!((seen(), s.today().waiting), (vec![true, true], 1));

    *s.server.offline.lock().unwrap() = false;
    s.field.sync().unwrap();
    let sent = s.sent().seen;
    assert_eq!((sent.len(), sent[0].message_id, sent[0].device_time), (1, s.today().messages[0].id, NOW));
    assert_eq!(s.today().waiting, 0);
}

#[test]
fn each_thing_that_arrives_is_news_once() {
    let s = setup();
    assert_eq!(s.field.news(), Ok(None));
    let message = |is_seen| FieldMessage { id: Uuid::now_v7(), body: "Hoy".into(), sent_by: None, at: NOW, is_seen };
    let arrive = |messages: Vec<FieldMessage>| {
        s.server.messages.lock().unwrap().extend(messages);
        s.field.sync().unwrap();
        s.field.news().unwrap()
    };
    assert_eq!(arrive(vec![message(true)]), None);
    assert_eq!(arrive(vec![message(false)]), Some(News::Message));
    assert_eq!(arrive(vec![]), None);
    assert_eq!(arrive(vec![message(false)]), Some(News::Message));

    let content = PaperContent::Voucher { lines: Vec::new() };
    let paper = FieldPaper { folio: 7, at: NOW, side: Side::Receives, other_name: "Ana".into(), content };
    *s.server.papers.lock().unwrap() = vec![paper];
    assert_eq!(arrive(vec![message(false)]), Some(News::Paper));
    assert_eq!(arrive(vec![]), None);
    // Signing and reading bring no news.
    let sign = SignPaper { paper: Paper::Voucher, folio: 7, drawing: Drawing(vec![vec![(0, 0), (400, 90)]]) };
    s.field.sign(sign, TODAY, NOW).unwrap();
    s.field.see_message(s.today().messages[1].id, TODAY, NOW).unwrap();
    assert_eq!(s.field.news(), Ok(None));
}

#[test]
fn what_was_left_is_known_before_the_server_answers() {
    let s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    *s.server.offline.lock().unwrap() = true;
    let left = |trap: Option<&str>, paddle: &str| Left {
        trap_code: trap.map(Into::into),
        paddle: Some(LeftPaddle::New(Some(paddle.into()))),
    };
    let used = |quantity| vec![Used { lot_id: paddles().lot_id, quantity }];
    // The ovitrap of the second point is moved to the first one.
    let first = SaveVisit {
        outcome: Outcome::Installed,
        left: left(Some("t-000002"), "pa-000001"),
        supplies: used(2),
        ..s.collected(0, "")
    };
    s.field.save_visit(first, TODAY, NOW).unwrap();
    let stop = s.field.find_point("T-000002", TODAY).unwrap();
    assert_eq!((stop.point.code.as_str(), stop.point.trap.as_deref()), ("P-1", Some("T-000002")));
    assert_eq!(stop.point.paddle.unwrap().code.as_deref(), Some("PA-000001"));
    assert_eq!(s.field.find_point("P-2", TODAY).unwrap().point.trap, None);
    let today = s.today();
    assert_eq!((today.supplies[0].left, today.usual.installing, today.usual.collecting), (3, used(2), vec![]));

    let again = |left| SaveVisit { left, ..s.collected(1, "B-9") };
    let save = |visit| s.field.save_visit(visit, TODAY, NOW).unwrap_err();
    assert_eq!(save(again(left(None, "PA-000001"))), "paddle_used");
    assert_eq!(save(again(left(Some("P-3"), "PA-000002"))), "not_a_trap");
    assert_eq!(save(again(left(None, "P-3"))), "not_a_paddle");
}

fn version(code: i64) -> AppUpdate {
    AppUpdate {
        id: Uuid::now_v7(),
        name: "1.1.0".into(),
        code,
        notes: "Más rápida".into(),
        size: 3,
        sha256: "ab".repeat(32),
        is_required: false,
    }
}

#[test]
fn a_new_version_waits_for_the_end_of_the_day_and_for_everything_to_be_sent() {
    let s = setup();
    assert_eq!(s.today().update, None);
    *s.server.next_app.lock().unwrap() = Some(version(2));
    s.field.check_app("1.0.0", 1).unwrap();
    // Nobody pays for the data without asking for it.
    s.field.download_app(false).unwrap();
    assert!(!s.today().update.unwrap().is_ready);
    s.field.download_app(true).unwrap();
    assert!(s.today().update.unwrap().is_ready);

    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW).unwrap();
    assert_eq!(s.field.app_to_install(false, NOW).unwrap(), None, "in the middle of the work");
    s.field.end_workday(NOW).unwrap();
    assert_eq!(s.field.app_to_install(true, NOW).unwrap(), None, "with a visit to send");
    let file = s.field.app_to_install(false, NOW).unwrap().unwrap();
    s.field.sync().unwrap();
    assert_eq!(s.field.app_to_install(true, NOW).unwrap(), Some(file.clone()));

    // After a problem only the person tries again.
    s.field.app_failed("storage").unwrap();
    assert_eq!(s.field.app_to_install(true, NOW).unwrap(), None);
    assert_eq!(s.field.app_to_install(false, NOW).unwrap(), Some(file.clone()));
    s.field.check_app("1.0.0", 1).unwrap();
    assert!(s.today().update.unwrap().has_problem);
    let last = || s.server.reports.lock().unwrap().last().unwrap().clone();
    assert_eq!(last(), AppReport { name: "1.0.0".into(), code: 1, problem: Some("storage".into()) });

    // The next version starts clean, and the server knows it.
    *s.server.next_app.lock().unwrap() = Some(version(3));
    s.field.check_app("1.0.0", 1).unwrap();
    let update = s.today().update.unwrap();
    assert!(!update.has_problem && !update.is_ready && !file.exists());
    assert_eq!(last().problem, None);

    // Once installed there is nothing left of it.
    s.field.download_app(true).unwrap();
    let file = s.field.app_to_install(false, NOW).unwrap().unwrap();
    s.field.check_app("1.2.0", 3).unwrap();
    assert!(s.today().update.is_none() && !file.exists());
}

#[test]
fn a_stopped_version_is_forgotten_and_a_required_one_uses_any_network() {
    let s = setup();
    *s.server.next_app.lock().unwrap() = Some(AppUpdate { is_required: true, ..version(2) });
    s.field.check_app("1.0.0", 1).unwrap();
    s.field.download_app(false).unwrap();
    let file = s.field.app_to_install(true, NOW).unwrap().unwrap();
    *s.server.offline.lock().unwrap() = true;
    assert_eq!(s.field.check_app("1.0.0", 1), Err("offline".into()));
    assert!(s.today().update.unwrap().is_required);
    *s.server.offline.lock().unwrap() = false;
    *s.server.next_app.lock().unwrap() = None;
    s.field.check_app("1.0.0", 1).unwrap();
    assert!(s.today().update.is_none() && !file.exists());
}

#[test]
fn only_the_announced_file_is_kept() {
    let folder = std::env::temp_dir().join(format!("aedes-app-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&folder).unwrap();
    let next = AppUpdate {
        // printf app | sha256sum
        sha256: "a172cedcae47474b615c54d510a5d84a8dea3032e958587430b413538be3f333".into(),
        ..version(2)
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let served = Arc::new(Mutex::new("<html>"));
    let answer = served.clone();
    let app = axum::Router::new().fallback(move |headers: axum::http::HeaderMap| async move {
        assert_eq!(headers["authorization"], "Bearer t");
        *answer.lock().unwrap()
    });
    runtime.spawn(async move { axum::serve(listener, app).await });
    let session = Session { server, token: "t".into(), owner: Uuid::nil() };
    let (remote, to) = (Http::default(), folder.join("app-2.apk"));
    assert_eq!(remote.app(&session, &next, &to), Err(RemoteError::Offline));
    assert!(!to.exists() && !to.with_extension("part").exists());
    *served.lock().unwrap() = "app";
    remote.app(&session, &next, &to).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), b"app");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_was_voided_on_the_web_can_be_done_again() {
    let s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW).unwrap();
    let id = s.today().stops.iter().find_map(|stop| stop.done.as_ref()?.visit).unwrap();
    *s.server.voided.lock().unwrap() = vec![id];
    *s.server.offline.lock().unwrap() = true;
    let _ = s.field.sync();
    assert_eq!(s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW), Err("bag_used".into()));
    *s.server.offline.lock().unwrap() = false;
    s.field.sync().unwrap();
    s.field.save_visit(s.collected(0, "B-1"), TODAY, NOW).unwrap();
}

#[test]
fn a_clock_moved_back_does_not_stop_the_next_workday() {
    let s = setup();
    // Ids carry the clock, so the earlier workday looks like the last one.
    let ahead = WorkdayRecord {
        id: Uuid::from_u128(u128::MAX),
        started_at: NOW - Duration::hours(20),
        ended_at: Some(NOW - Duration::hours(12)),
    };
    let owner = *s.server.person.lock().unwrap();
    s.field.store().save_workday(owner, TODAY, &ahead).unwrap();
    s.field.start_workday(TODAY, NOW).unwrap();
    assert_eq!(s.today().workday_started_at, Some(NOW));
    let again = Field::open(&s.path, &[7; 32], s.server.clone()).unwrap();
    let Phone::Ready(today) = again.phone(TODAY, NOW).unwrap() else { panic!("not ready") };
    assert_eq!(today.workday_started_at, Some(NOW), "also after opening the app again");
}

#[test]
fn a_plan_for_a_newer_app_is_told_and_the_old_one_stays() {
    let s = setup();
    let before = s.today();
    assert!(!before.is_outdated);
    *s.server.new_language.lock().unwrap() = Some("quechua".into());
    assert_eq!(s.field.sync(), Err("outdated".into()));
    let now = s.today();
    assert!(now.is_outdated);
    assert_eq!(now.stops, before.stops);
    *s.server.new_language.lock().unwrap() = None;
    s.field.sync().unwrap();
    assert!(!s.today().is_outdated);
}

#[test]
fn the_same_plan_is_downloaded_once() {
    let s = setup();
    s.server.answered.lock().unwrap().clear();
    s.field.sync().unwrap();
    s.field.sync().unwrap();
    assert_eq!(*s.server.answered.lock().unwrap(), [false, false]);
    s.server.voided.lock().unwrap().push(Uuid::now_v7());
    s.field.sync().unwrap();
    s.field.sync().unwrap();
    assert_eq!(*s.server.answered.lock().unwrap(), [false, false, true, false]);
}

#[test]
fn what_someone_else_left_unsent_does_not_stop_the_new_version() {
    let s = setup();
    s.field.start_workday(TODAY, NOW).unwrap();
    s.field.end_workday(NOW).unwrap();
    *s.server.person.lock().unwrap() = Uuid::now_v7();
    s.field.connect(&pairing()).unwrap();
    s.field.sync().unwrap();
    *s.server.next_app.lock().unwrap() = Some(version(2));
    s.field.check_app("1.0.0", 1).unwrap();
    s.field.download_app(true).unwrap();
    assert!(s.field.app_to_install(true, NOW).unwrap().is_some());
}

#[test]
fn the_plan_travels_with_its_hash() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let plan = r#"{"organization":"Norte"}"#;
    let tag = format!("\"{}\"", remote::hex(&Sha256::digest(plan)));
    let answer = move |headers: axum::http::HeaderMap| async move {
        match headers.get("if-none-match").is_some_and(|known| known.as_bytes() == tag.as_bytes()) {
            true => (axum::http::StatusCode::NOT_MODIFIED, ""),
            false => (axum::http::StatusCode::OK, plan),
        }
    };
    let app = axum::Router::new()
        .route("/api/field/snapshot", axum::routing::get(answer))
        .route("/wifi/api/field/snapshot", axum::routing::get(async || "<html>"));
    runtime.spawn(async move { axum::serve(listener, app).await });
    let (remote, session) = (Http::default(), Session { server, token: String::new(), owner: Uuid::nil() });
    let hash = remote::hex(&Sha256::digest(plan));
    assert_eq!(remote.snapshot(&session, None), Ok(Some(plan.to_owned())));
    assert_eq!(remote.snapshot(&session, Some(&hash)), Ok(None));
    let wifi = Session { server: format!("{}/wifi", session.server), ..session };
    assert_eq!(remote.snapshot(&wifi, None), Err(RemoteError::Offline), "a page of a public network is not a plan");
}
