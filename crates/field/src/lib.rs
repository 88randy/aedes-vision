//! The field app without its screens: what a phone knows, saves and sends.

mod app;
mod remote;
mod store;

use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use aedes_domain::{
    field::{
        FieldLot, FieldPaddle, FieldPoint, FieldSupply, LONGEST_WORKDAY, LeftPaddle, Location, LocationMode, Outcome,
        Pairing, ReleaseRecord, Snapshot, VisitRecord, WorkdayRecord, clean_used,
    },
    incidents::{IncidentRecord, OwnIncident, OwnState, note},
    messages::{FieldMessage, SeenRecord},
    motorcycles::FuelRecord,
    phone::{
        Done, OwnFuel, Phone, ReleaseDone, ReleaseStop, Route, SaveFuel, SaveIncident, SaveRelease, SaveVisit,
        SignPaper, Stop, Today, Usual,
    },
    push::{News, PushApp, PushId},
    releases::ReleaseOutcome,
    signatures::{FieldPaper, SignatureRecord},
    text,
};
use serde::Deserialize;
use serde_json::Value;
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

pub use remote::{Http, Remote, RemoteError};
pub use store::StoreError;
use store::{Session, Store};

/// Without records for this long the person is probably not working, so the route pauses.
const ROUTE_WITHOUT_RECORDS: Duration = Duration::hours(4);

const LARGEST_MAP_PART: u64 = 16 * 1024 * 1024;

/// The code of a problem, which the screen explains.
pub type Result<T> = std::result::Result<T, String>;

pub struct Field<R> {
    store: Mutex<Store>,
    remote: R,
    /// The street map, next to the storage. It is public, so it is not encrypted.
    map: PathBuf,
    downloading: Mutex<()>,
    /// One sending at a time.
    sending: Mutex<()>,
    /// Whether something new waits to be sent.
    news: (Mutex<bool>, Condvar),
    /// Whether the phone is really recording the route.
    recording: AtomicBool,
    /// The last plan was written for a newer app.
    outdated: AtomicBool,
    /// What waited for the person the last time someone asked for the news.
    waiting: Mutex<HashSet<String>>,
}

impl From<StoreError> for Problem {
    fn from(_: StoreError) -> Self {
        Self("storage")
    }
}

struct Problem(&'static str);

impl From<Problem> for String {
    fn from(problem: Problem) -> Self {
        problem.0.to_owned()
    }
}

#[derive(Deserialize)]
struct Day {
    today: Date,
}

#[derive(Deserialize)]
struct Scan {
    today: Date,
    code: String,
}

#[derive(Deserialize)]
struct Save {
    today: Date,
    visit: SaveVisit,
}

#[derive(Deserialize)]
struct Free {
    today: Date,
    release: SaveRelease,
}

#[derive(Deserialize)]
struct Report {
    today: Date,
    incident: SaveIncident,
}

#[derive(Deserialize)]
struct Refuel {
    today: Date,
    load: SaveFuel,
}

#[derive(Deserialize)]
struct Sign {
    today: Date,
    signature: SignPaper,
}

#[derive(Deserialize)]
struct See {
    today: Date,
    message: Uuid,
}

impl<R: Remote> Field<R> {
    pub fn open(path: &Path, key: &[u8; 32], remote: R) -> std::result::Result<Self, StoreError> {
        Ok(Self {
            store: Mutex::new(Store::open(path, key)?),
            remote,
            map: path.with_file_name("map.pmtiles"),
            downloading: Mutex::new(()),
            sending: Mutex::new(()),
            news: Default::default(),
            recording: AtomicBool::new(false),
            outdated: AtomicBool::new(false),
            waiting: Mutex::default(),
        })
    }

    /// Like `call`, with JSON texts.
    pub fn call_text(&self, name: &str, args: &str) -> Result<String> {
        let args = serde_json::from_str(args).map_err(|_| "invalid_record")?;
        let answer = self.call(name, args)?;
        if !matches!(name, "phone" | "find_point" | "has_map" | "download_map" | "download_app") {
            self.wake();
        }
        Ok(answer.to_string())
    }

    /// Ends the rest between two sendings.
    pub fn wake(&self) {
        *self.news.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.news.1.notify_all();
    }

    /// Rests between two sendings, until there is something new or the time passes.
    pub fn wait(&self, limit: std::time::Duration) {
        let news = self.news.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut news, _) =
            self.news.1.wait_timeout_while(news, limit, |news| !*news).unwrap_or_else(PoisonError::into_inner);
        *news = false;
    }

    /// The only door for the screens. `today` is the local day of the phone.
    pub fn call(&self, name: &str, args: Value) -> Result<Value> {
        fn read<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
            serde_json::from_value(args).map_err(|_| "invalid_record".to_owned())
        }
        let now = OffsetDateTime::now_utc();
        let answer = match name {
            "phone" => serde_json::to_value(self.phone(read::<Day>(args)?.today, now)?),
            "connect" => serde_json::to_value(self.connect(&read::<String>(args)?)?),
            "start_workday" => serde_json::to_value(self.start_workday(read::<Day>(args)?.today, now)?),
            "end_workday" => serde_json::to_value(self.end_workday(now)?),
            "find_point" => {
                let Scan { today, code } = read(args)?;
                serde_json::to_value(self.find_point(&code, today)?)
            }
            "save_visit" => {
                let Save { today, visit } = read(args)?;
                serde_json::to_value(self.save_visit(visit, today, now)?)
            }
            "save_release" => {
                let Free { today, release } = read(args)?;
                serde_json::to_value(self.save_release(release, today, now)?)
            }
            "report" => {
                let Report { today, incident } = read(args)?;
                serde_json::to_value(self.report(incident, today, now)?)
            }
            "save_fuel" => {
                let Refuel { today, load } = read(args)?;
                serde_json::to_value(self.save_fuel(load, today, now)?)
            }
            "sign" => {
                let Sign { today, signature } = read(args)?;
                serde_json::to_value(self.sign(signature, today, now)?)
            }
            "see_message" => {
                let See { today, message } = read(args)?;
                serde_json::to_value(self.see_message(message, today, now)?)
            }
            "has_map" => serde_json::to_value(self.map.is_file()),
            "download_map" => serde_json::to_value(self.download_map()?),
            "download_app" => serde_json::to_value(self.download_app(true)?),
            _ => return Err("not_found".to_owned()),
        };
        answer.map_err(|_| "storage".to_owned())
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn download_map(&self) -> Result<()> {
        let _turn = self.downloading.lock().unwrap_or_else(PoisonError::into_inner);
        let session = self.store().session().map_err(Problem::from)?.ok_or("disconnected")?;
        self.remote.map(&session, &self.map).map_err(code)
    }

    /// A part of the street map, shorter at the end of the file.
    pub fn map_bytes(&self, offset: u64, length: u64) -> Result<Vec<u8>> {
        let read = || {
            let mut file = File::open(&self.map)?;
            file.seek(SeekFrom::Start(offset))?;
            let mut bytes = Vec::new();
            file.take(length.min(LARGEST_MAP_PART)).read_to_end(&mut bytes)?;
            Ok::<_, std::io::Error>(bytes)
        };
        read().map_err(|_| "no_map".to_owned())
    }

    pub fn connect(&self, scanned: &str) -> Result<()> {
        let pairing = Pairing::parse(scanned).ok_or("not_a_pairing_code")?;
        let connected = self.remote.connect(&pairing.server, &pairing.code).map_err(code)?;
        let session = Session { server: pairing.server, token: connected.token, owner: connected.person_id };
        self.store().connect(&session).map_err(Problem::from)?;
        Ok(())
    }

    pub fn phone(&self, today: Date, now: OffsetDateTime) -> Result<Phone> {
        let store = self.store();
        let Some(session) = store.session().map_err(Problem::from)? else {
            return Ok(Phone::Disconnected { waiting: store.unsent().map_err(Problem::from)? });
        };
        let Some(snapshot) = store.snapshot().map_err(Problem::from)? else {
            return Ok(if self.outdated.load(Ordering::SeqCst) { Phone::Outdated } else { Phone::Empty });
        };
        let workday = open_workday(&store, session.owner, now)?;
        let route = route_workday(&store, now)?.map(|_| match self.recording.load(Ordering::SeqCst) {
            true => Route::Recording,
            false => Route::Blocked,
        });
        Ok(Phone::Ready(Box::new(Today {
            stops: stops(&store, session.owner, &snapshot, today)?,
            releases: releases(&store, session.owner, &snapshot, today)?,
            lots: lots(&store, session.owner, &snapshot)?,
            supplies: supplies(&store, session.owner, &snapshot)?,
            usual: usual(&store, session.owner)?,
            incidents: incidents(&store, session.owner, &snapshot)?,
            fuel: fuel(&store, session.owner)?,
            papers: papers(&store, session.owner, &snapshot)?,
            messages: messages(&store, session.owner, &snapshot)?,
            motorcycles: snapshot.motorcycles.clone(),
            waiting: store.count(session.owner, "waiting").map_err(Problem::from)?,
            rejected: store.count(session.owner, "rejected").map_err(Problem::from)?,
            route,
            update: self.next_app(&store)?,
            is_outdated: self.outdated.load(Ordering::SeqCst),
            workday_started_at: workday.map(|w| w.started_at),
            organization: snapshot.organization,
            region: snapshot.region,
            person_name: snapshot.person_name,
            location_mode: snapshot.location_mode,
        })))
    }

    pub fn start_workday(&self, today: Date, now: OffsetDateTime) -> Result<()> {
        let store = self.store();
        let owner = owner(&store)?;
        if open_workday(&store, owner, now)?.is_some() {
            return Ok(());
        }
        let workday = WorkdayRecord { id: Uuid::now_v7(), started_at: now, ended_at: None };
        Ok(store.save_workday(owner, today, &workday).map_err(Problem::from)?)
    }

    pub fn end_workday(&self, now: OffsetDateTime) -> Result<()> {
        let store = self.store();
        let owner = owner(&store)?;
        match open_workday(&store, owner, now)? {
            Some(workday) => end(&store, owner, workday, now),
            None => Ok(()),
        }
    }

    /// The visit of a scanned point: the one of today, or a new one.
    pub fn find_point(&self, scanned: &str, today: Date) -> Result<Stop> {
        let code = text::code(scanned).map_err(|_| "not_a_point")?;
        let store = self.store();
        let owner = owner(&store)?;
        let snapshot = store.snapshot().map_err(Problem::from)?.ok_or("disconnected")?;
        let points = points(&store, owner, &snapshot)?;
        // The code of the point, or the one of the ovitrap that is there.
        let is_here = |p: &&FieldPoint| p.code == code || p.trap.as_ref() == Some(&code);
        let point = points.iter().find(|p| p.code == code).or_else(|| points.iter().find(is_here));
        let point = point.ok_or("not_a_point")?.clone();
        if let Some(stop) = stops(&store, owner, &snapshot, today)?.into_iter().find(|s| s.point.id == point.id) {
            return Ok(stop);
        }
        Ok(Stop { point, late_since: None, done: None })
    }

    pub fn save_visit(&self, new: SaveVisit, today: Date, now: OffsetDateTime) -> Result<()> {
        let store = self.store();
        let owner = owner(&store)?;
        let snapshot = store.snapshot().map_err(Problem::from)?.ok_or("disconnected")?;
        let outcome = new.outcome.clean()?;
        let left = new.left.clean(&outcome)?;
        let supplies = clean_used(new.supplies)?;
        let is_point = |code: &str| snapshot.points.iter().any(|p| p.code == code && p.id != new.point_id);
        if left.trap_code.as_deref().is_some_and(is_point) {
            return Err("not_a_trap".to_owned());
        }
        let paddle = left.new_paddle().1.map(str::to_owned);
        if paddle.as_deref().is_some_and(is_point) {
            return Err("not_a_paddle".to_owned());
        }
        let saved = store.visits(owner).map_err(Problem::from)?;
        if let Outcome::Collected { bag_code, .. } = &outcome {
            if snapshot.points.iter().any(|p| p.code == *bag_code) {
                return Err("not_a_bag".to_owned());
            }
            let same = |o: &Outcome| matches!(o, Outcome::Collected { bag_code: other, .. } if other == bag_code);
            if saved.iter().any(|s| Some(s.record.id) != new.corrects && s.problem.is_none() && same(&s.record.outcome))
            {
                return Err("bag_used".to_owned());
            }
        }
        let is_repeated = |s: &store::Saved<VisitRecord>| {
            Some(s.record.id) != new.corrects
                && s.problem.is_none()
                && s.record.left.new_paddle().1 == paddle.as_deref()
        };
        if paddle.is_some() && saved.iter().any(is_repeated) {
            return Err("paddle_used".to_owned());
        }
        if let Some(id) = new.corrects {
            let old = saved.into_iter().find(|s| s.record.id == id && s.problem.is_some()).ok_or("not_found")?;
            // When and where it happened does not change.
            let visit = VisitRecord { outcome, left, supplies, ..old.record };
            return Ok(store.save_visit(owner, &old.day, &old.point, &visit).map_err(Problem::from)?);
        }
        let day = today.to_string();
        let point = snapshot.points.iter().find(|p| p.id == new.point_id).ok_or("unknown_point")?;
        let before = || saved.iter().filter(|s| s.record.point_id == new.point_id);
        if before().any(|s| s.problem.is_some()) {
            return Err("correct_first".to_owned());
        }
        // Only a closed house is worth another visit on the same day.
        if before().any(|s| s.day == day && s.record.outcome != Outcome::Closed) {
            return Err("already_visited".to_owned());
        }
        let workday = open_workday(&store, owner, now)?.ok_or("no_workday")?;
        let planned = snapshot.visits.iter().filter(|v| v.point_id == new.point_id && v.due_on <= today);
        let visit = VisitRecord {
            id: Uuid::now_v7(),
            workday_id: workday.id,
            point_id: new.point_id,
            assignment_id: planned.max_by_key(|v| v.due_on).map(|v| v.id),
            outcome,
            left,
            supplies,
            location: new.location,
            device_time: now,
        };
        Ok(store.save_visit(owner, &day, point, &visit).map_err(Problem::from)?)
    }

    pub fn save_release(&self, new: SaveRelease, today: Date, now: OffsetDateTime) -> Result<()> {
        let store = self.store();
        let owner = owner(&store)?;
        let snapshot = store.snapshot().map_err(Problem::from)?.ok_or("disconnected")?;
        new.outcome.check()?;
        let saved = store.releases(owner).map_err(Problem::from)?;
        if let Some(id) = new.corrects {
            let old = saved.into_iter().find(|s| s.record.id == id && s.problem.is_some()).ok_or("not_found")?;
            // When and where it happened does not change.
            let release = ReleaseRecord { outcome: new.outcome, ..old.record };
            return Ok(store.save_release(owner, &old.day, &old.point, &release).map_err(Problem::from)?);
        }
        let plan = snapshot.releases.iter().find(|r| r.id == new.plan_id).ok_or("not_found")?;
        if plan.is_done || saved.iter().any(|s| s.record.plan_id == Some(plan.id)) {
            return Err("already_released".to_owned());
        }
        let workday = open_workday(&store, owner, now)?.ok_or("no_workday")?;
        let release = ReleaseRecord {
            id: Uuid::now_v7(),
            workday_id: workday.id,
            point_id: plan.point.id,
            plan_id: Some(plan.id),
            outcome: new.outcome,
            location: new.location,
            device_time: now,
        };
        Ok(store.save_release(owner, &today.to_string(), &plan.point, &release).map_err(Problem::from)?)
    }

    /// Problems do not wait for a workday.
    pub fn report(&self, new: SaveIncident, today: Date, now: OffsetDateTime) -> Result<()> {
        let store = self.store();
        let owner = owner(&store)?;
        let incident = IncidentRecord {
            id: Uuid::now_v7(),
            kind: new.kind,
            description: note(&new.description)?,
            is_urgent: new.is_urgent,
            location: new.location,
            device_time: now,
        };
        Ok(store.save_incident(owner, &today.to_string(), &incident).map_err(Problem::from)?)
    }

    /// Fuel does not wait for a workday either.
    pub fn save_fuel(&self, new: SaveFuel, today: Date, now: OffsetDateTime) -> Result<()> {
        new.fuel.check()?;
        let store = self.store();
        let owner = owner(&store)?;
        let load =
            FuelRecord { id: Uuid::now_v7(), motorcycle_id: new.motorcycle_id, fuel: new.fuel, device_time: now };
        Ok(store.save_fuel(owner, &today.to_string(), &load).map_err(Problem::from)?)
    }

    /// Signing does not wait for a workday or for signal.
    pub fn sign(&self, new: SignPaper, today: Date, now: OffsetDateTime) -> Result<()> {
        new.drawing.check()?;
        let store = self.store();
        let owner = owner(&store)?;
        let snapshot = store.snapshot().map_err(Problem::from)?.ok_or("disconnected")?;
        let mut waiting = papers(&store, owner, &snapshot)?.into_iter();
        if !waiting.any(|p| (p.paper(), p.folio) == (new.paper, new.folio)) {
            return Err("already_signed".to_owned());
        }
        let signature = SignatureRecord {
            id: Uuid::now_v7(),
            paper: new.paper,
            folio: new.folio,
            drawing: new.drawing,
            device_time: now,
        };
        Ok(store.save_signature(owner, &today.to_string(), &signature).map_err(Problem::from)?)
    }

    /// Saying it again changes nothing.
    pub fn see_message(&self, message: Uuid, today: Date, now: OffsetDateTime) -> Result<()> {
        let store = self.store();
        let owner = owner(&store)?;
        let snapshot = store.snapshot().map_err(Problem::from)?.ok_or("disconnected")?;
        if messages(&store, owner, &snapshot)?.iter().any(|m| m.id == message && !m.is_seen) {
            let seen = SeenRecord { id: Uuid::now_v7(), message_id: message, device_time: now };
            store.save_seen(owner, &today.to_string(), &seen).map_err(Problem::from)?;
        }
        Ok(())
    }

    /// What arrived for the person since the last time this was asked. A paper needs them more than a message.
    pub fn news(&self) -> Result<Option<News>> {
        let (papers, messages) = {
            let store = self.store();
            let session = store.session().map_err(Problem::from)?;
            let snapshot = store.snapshot().map_err(Problem::from)?;
            let Some((session, snapshot)) = session.zip(snapshot) else { return Ok(None) };
            (papers(&store, session.owner, &snapshot)?, messages(&store, session.owner, &snapshot)?)
        };
        let papers: Vec<String> = papers.iter().map(|p| format!("{} {}", p.paper().as_str(), p.folio)).collect();
        let messages = messages.iter().filter(|m| !m.is_seen).map(|m| m.id.to_string()).collect::<Vec<_>>();
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let is_new = |all: &[String]| all.iter().any(|one| !waiting.contains(one));
        let news = if is_new(&papers) { Some(News::Paper) } else { is_new(&messages).then_some(News::Message) };
        *waiting = papers.into_iter().chain(messages).collect();
        Ok(news)
    }

    /// Tells the server where Firebase finds this phone, and hears which project it uses.
    pub fn register_push(&self, id: Option<String>) -> Result<Option<PushApp>> {
        let Some(session) = self.store().session().map_err(Problem::from)? else { return Ok(None) };
        self.remote.push(&session, &PushId { id }).map_err(code)
    }

    /// Whether the route has to be recorded now.
    pub fn records_route(&self, now: OffsetDateTime) -> Result<bool> {
        Ok(route_workday(&self.store(), now)?.is_some())
    }

    /// The shell of the phone tells whether it could start recording.
    pub fn set_recording(&self, recording: bool) {
        self.recording.store(recording, Ordering::SeqCst);
    }

    /// Keeps a position of the route. Outside a workday it is thrown away.
    pub fn save_position(&self, location: Location, at: OffsetDateTime) -> Result<()> {
        let store = self.store();
        let Some((owner, workday)) = route_workday(&store, at)? else { return Ok(()) };
        if !location.is_valid() {
            return Ok(());
        }
        Ok(store.save_position(owner, workday.id, location, at).map_err(Problem::from)?)
    }

    /// Sends what is waiting and downloads the plan. Safe to call at any time.
    pub fn sync(&self) -> Result<()> {
        let _turn = self.sending.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(session) = self.store().session().map_err(Problem::from)? else { return Ok(()) };
        // The store stays free while waiting for the network, so the screens never do.
        loop {
            let outgoing = self.store().outgoing(session.owner, OffsetDateTime::now_utc()).map_err(Problem::from)?;
            if outgoing.is_empty() {
                break;
            }
            let report = self.remote.sync(&session, &outgoing.batch).map_err(|e| self.failed(&session, e))?;
            self.store().answered(&outgoing, &report.rejected).map_err(Problem::from)?;
        }
        let known = self.store().plan_hash().map_err(Problem::from)?;
        let text = self.remote.snapshot(&session, known.as_deref()).map_err(|e| self.failed(&session, e))?;
        let new: Option<(Snapshot, &str)> = match &text {
            Some(text) => {
                let new = serde_json::from_str(text);
                self.outdated.store(new.is_err(), Ordering::SeqCst);
                Some((new.map_err(|_| "outdated")?, text))
            }
            None => {
                self.outdated.store(false, Ordering::SeqCst);
                None
            }
        };
        let store = self.store();
        if store.session().map_err(Problem::from)?.as_ref() == Some(&session) {
            if let Some((snapshot, text)) = &new {
                store.save_snapshot(text).map_err(Problem::from)?;
                store.forget_voided(&snapshot.voided).map_err(Problem::from)?;
            }
            let Some(snapshot) = store.snapshot().map_err(Problem::from)? else { return Ok(()) };
            if let Some(workday) = &snapshot.open_workday
                && open_workday(&store, session.owner, OffsetDateTime::now_utc())?.is_none()
            {
                store.adopt_workday(session.owner, workday).map_err(Problem::from)?;
            }
            store.prune(OffsetDateTime::now_utc().date()).map_err(Problem::from)?;
        }
        Ok(())
    }

    fn failed(&self, session: &Session, error: RemoteError) -> String {
        if error == RemoteError::Code("unauthenticated".to_owned()) {
            let mut store = self.store();
            // A new code may have connected the phone while waiting for this answer.
            if store.session().ok().flatten().as_ref() == Some(session) {
                let _ = store.forget_session();
            }
        }
        code(error)
    }
}

fn code(error: RemoteError) -> String {
    match error {
        RemoteError::Offline => "offline".to_owned(),
        RemoteError::Code(code) => code,
    }
}

fn owner(store: &Store) -> Result<Uuid> {
    Ok(store.session().map_err(Problem::from)?.ok_or("disconnected")?.owner)
}

/// The workday whose route has to be recorded, without changing anything.
fn route_workday(store: &Store, now: OffsetDateTime) -> Result<Option<(Uuid, WorkdayRecord)>> {
    let Some(session) = store.session().map_err(Problem::from)? else { return Ok(None) };
    if store.snapshot().map_err(Problem::from)?.is_none_or(|s| s.location_mode != LocationMode::Full) {
        return Ok(None);
    }
    let last = store.last_workday(session.owner).map_err(Problem::from)?;
    let Some((_, workday)) = last.filter(|(_, w)| w.ended_at.is_none()) else { return Ok(None) };
    let worked_at = last_record(store, session.owner, &workday)?.unwrap_or(workday.started_at);
    Ok((now - worked_at <= ROUTE_WITHOUT_RECORDS).then_some((session.owner, workday)))
}

fn last_record(store: &Store, owner: Uuid, workday: &WorkdayRecord) -> Result<Option<OffsetDateTime>> {
    let visits = store.visits(owner).map_err(Problem::from)?;
    let releases = store.releases(owner).map_err(Problem::from)?;
    let visits = visits.iter().map(|s| (s.record.workday_id, s.record.device_time));
    let releases = releases.iter().map(|s| (s.record.workday_id, s.record.device_time));
    Ok(visits.chain(releases).filter(|(id, _)| *id == workday.id).map(|(_, at)| at).max())
}

/// Ends a forgotten workday at its last record, so its hours stay honest.
fn open_workday(store: &Store, owner: Uuid, now: OffsetDateTime) -> Result<Option<WorkdayRecord>> {
    let Some((_, workday)) = store.last_workday(owner).map_err(Problem::from)? else { return Ok(None) };
    if workday.ended_at.is_some() {
        return Ok(None);
    }
    if now - workday.started_at <= LONGEST_WORKDAY {
        return Ok(Some(workday));
    }
    let ended_at = last_record(store, owner, &workday)?.unwrap_or(workday.started_at);
    end(store, owner, workday, ended_at)?;
    Ok(None)
}

fn end(store: &Store, owner: Uuid, workday: WorkdayRecord, at: OffsetDateTime) -> Result<()> {
    // The clock may have been moved back during the day.
    let at = at.max(workday.started_at);
    let ended_at = Some(at);
    store.delete_positions_after(workday.id, at).map_err(Problem::from)?;
    let day = workday.started_at.date();
    Ok(store.save_workday(owner, day, &WorkdayRecord { ended_at, ..workday }).map_err(Problem::from)?)
}

/// What is planned until today and what was done today. Pending first.
fn stops(store: &Store, owner: Uuid, snapshot: &Snapshot, today: Date) -> Result<Vec<Stop>> {
    let saved = store.visits(owner).map_err(Problem::from)?;
    let day = today.to_string();
    let points = points(store, owner, snapshot)?;
    let point = |id: Uuid| points.iter().find(|p| p.id == id).cloned();
    let mut stops: Vec<Stop> = Vec::new();
    for planned in snapshot.visits.iter().filter(|v| v.due_on <= today) {
        let own = saved.iter().rev().find(|s| s.record.assignment_id == Some(planned.id));
        let done = own.map(done).or(planned.is_done.then(Done::default));
        let is_late = planned.due_on < today;
        // Yesterday's visits matter only while something is missing.
        if is_late && done.as_ref().is_some_and(|d| d.problem.is_none()) && own.is_none_or(|s| s.day != day) {
            continue;
        }
        let Some(point) = point(planned.point_id) else { continue };
        if stops.iter().any(|s| s.point.id == point.id) {
            continue;
        }
        stops.push(Stop { point, late_since: is_late.then_some(planned.due_on), done });
    }
    // Later visits replace earlier ones of the same point, except one that needs a correction.
    let today = saved.iter().filter(|s| s.day == day && s.problem.is_none());
    for visit in today.chain(saved.iter().filter(|s| s.problem.is_some())) {
        match stops.iter_mut().find(|s| s.point.id == visit.point.id) {
            Some(stop) => stop.done = Some(done(visit)),
            None => stops.push(Stop {
                point: point(visit.point.id).unwrap_or_else(|| visit.point.clone()),
                late_since: None,
                done: Some(done(visit)),
            }),
        }
    }
    stops.sort_by_key(|s| s.done.as_ref().is_some_and(|d| d.problem.is_none()));
    Ok(stops)
}

/// Like the visits: what is planned until today, what was done today, and what needs a correction.
fn releases(store: &Store, owner: Uuid, snapshot: &Snapshot, today: Date) -> Result<Vec<ReleaseStop>> {
    let saved = store.releases(owner).map_err(Problem::from)?;
    let day = today.to_string();
    let done = |s: &store::Saved<ReleaseRecord>| ReleaseDone {
        release: Some(s.record.id),
        outcome: Some(s.record.outcome.clone()),
        problem: s.problem.clone(),
    };
    let mut stops: Vec<ReleaseStop> = Vec::new();
    for plan in snapshot.releases.iter().filter(|r| r.due_on <= today) {
        let own = saved.iter().find(|s| s.record.plan_id == Some(plan.id));
        let done =
            own.map(done).or(plan.is_done.then_some(ReleaseDone { release: None, outcome: None, problem: None }));
        let is_late = plan.due_on < today;
        if is_late && done.as_ref().is_some_and(|d| d.problem.is_none()) && own.is_none_or(|s| s.day != day) {
            continue;
        }
        stops.push(ReleaseStop {
            plan_id: plan.id,
            point: plan.point.clone(),
            quadrant: plan.quadrant.clone(),
            late_since: is_late.then_some(plan.due_on),
            quantity: plan.quantity,
            done,
        });
    }
    // The plan may be gone, and the correction is still needed.
    for lost in saved.iter().filter(|s| s.problem.is_some()) {
        let Some(plan_id) = lost.record.plan_id else { continue };
        if stops.iter().all(|s| s.plan_id != plan_id) {
            let quantity = match lost.record.outcome {
                ReleaseOutcome::Released { quantity, .. } => quantity,
                ReleaseOutcome::Skipped { .. } => 0,
            };
            stops.push(ReleaseStop {
                plan_id,
                point: lost.point.clone(),
                quadrant: None,
                late_since: None,
                quantity,
                done: Some(done(lost)),
            });
        }
    }
    stops.sort_by_key(|s| s.done.as_ref().is_some_and(|d| d.problem.is_none()));
    Ok(stops)
}

/// Without what this phone released and has not sent yet. The one used last comes first.
fn lots(store: &Store, owner: Uuid, snapshot: &Snapshot) -> Result<Vec<FieldLot>> {
    let saved = store.releases(owner).map_err(Problem::from)?;
    let used = |s: &store::Saved<ReleaseRecord>| match s.record.outcome {
        ReleaseOutcome::Released { lot_id, quantity } => Some((lot_id, quantity)),
        ReleaseOutcome::Skipped { .. } => None,
    };
    let last = saved.iter().rev().find_map(used).map(|(lot, _)| lot);
    let waiting = store.waiting(owner).map_err(Problem::from)?;
    let mut lots = snapshot.lots.clone();
    for lot in &mut lots {
        let unsent = saved.iter().filter(|s| waiting.contains(&s.record.id)).filter_map(used);
        lot.left -= unsent.filter(|(id, _)| *id == lot.id).map(|(_, quantity)| i64::from(quantity)).sum::<i64>();
    }
    lots.sort_by_key(|lot| Some(lot.id) != last);
    Ok(lots)
}

/// What the server knows, after what it has not seen yet.
fn incidents(store: &Store, owner: Uuid, snapshot: &Snapshot) -> Result<Vec<OwnIncident>> {
    let saved = store.incidents(owner).map_err(Problem::from)?;
    let known = |id: Uuid| snapshot.incidents.iter().any(|i| i.id == id);
    let unknown =
        saved.into_iter().rev().filter(|(i, ..)| !known(i.id)).map(|(incident, is_sent, problem)| OwnIncident {
            id: incident.id,
            kind: incident.kind,
            description: incident.description,
            at: incident.device_time,
            state: match problem {
                Some(problem) => OwnState::Rejected(problem),
                None if is_sent => OwnState::Open { assignee: None },
                None => OwnState::Waiting,
            },
        });
    Ok(unknown.chain(snapshot.incidents.iter().cloned()).collect())
}

/// What the server waits for, without what was already signed here.
fn papers(store: &Store, owner: Uuid, snapshot: &Snapshot) -> Result<Vec<FieldPaper>> {
    let signed = store.signatures(owner).map_err(Problem::from)?;
    let is_signed =
        |paper: &FieldPaper| signed.iter().any(|(s, ..)| (s.paper, s.folio) == (paper.paper(), paper.folio));
    Ok(snapshot.papers.iter().filter(|paper| !is_signed(paper)).cloned().collect())
}

/// With what was read here and the server does not know yet.
fn messages(store: &Store, owner: Uuid, snapshot: &Snapshot) -> Result<Vec<FieldMessage>> {
    let seen = store.seen(owner).map_err(Problem::from)?;
    let mut messages = snapshot.messages.clone();
    for message in &mut messages {
        message.is_seen |= seen.iter().any(|(s, ..)| s.message_id == message.id);
    }
    Ok(messages)
}

/// The last ones made with this phone, newest first.
fn fuel(store: &Store, owner: Uuid) -> Result<Vec<OwnFuel>> {
    let saved = store.fuel(owner).map_err(Problem::from)?.into_iter().rev().take(10);
    Ok(saved
        .map(|(load, _, problem)| OwnFuel { id: load.id, fuel: load.fuel, at: load.device_time, problem })
        .collect())
}

fn done(saved: &store::Saved<VisitRecord>) -> Done {
    Done {
        visit: Some(saved.record.id),
        outcome: Some(saved.record.outcome.clone()),
        left: saved.record.left.clone(),
        supplies: saved.record.supplies.clone(),
        problem: saved.problem.clone(),
    }
}

/// What the server knows of each point, after the visits it has not seen yet.
fn points(store: &Store, owner: Uuid, snapshot: &Snapshot) -> Result<Vec<FieldPoint>> {
    let waiting = store.waiting(owner).map_err(Problem::from)?;
    let mut points = snapshot.points.clone();
    for visit in store.visits(owner).map_err(Problem::from)?.iter().filter(|s| waiting.contains(&s.record.id)) {
        let VisitRecord { outcome, left, device_time, .. } = &visit.record;
        if *outcome == Outcome::Closed {
            continue;
        }
        if left.trap_code.is_some() {
            // It cannot be in two places.
            points.iter_mut().filter(|p| p.trap == left.trap_code).for_each(|p| p.trap = None);
        }
        let Some(point) = points.iter_mut().find(|p| p.id == visit.record.point_id) else { continue };
        if left.trap_code.is_some() || !matches!(outcome, Outcome::Collected { .. }) {
            point.trap.clone_from(&left.trap_code);
        }
        point.paddle = match &left.paddle {
            Some(LeftPaddle::New(code)) => Some(FieldPaddle { code: code.clone(), since: *device_time }),
            _ => None,
        };
    }
    Ok(points)
}

/// Without what the visits of this phone used and the server has not seen yet.
fn supplies(store: &Store, owner: Uuid, snapshot: &Snapshot) -> Result<Vec<FieldSupply>> {
    let waiting = store.waiting(owner).map_err(Problem::from)?;
    let saved = store.visits(owner).map_err(Problem::from)?;
    let mut supplies = snapshot.supplies.clone();
    for used in saved.iter().filter(|s| waiting.contains(&s.record.id)).flat_map(|s| &s.record.supplies) {
        if let Some(supply) = supplies.iter_mut().find(|s| s.lot_id == used.lot_id) {
            supply.left -= i64::from(used.quantity);
        }
    }
    Ok(supplies)
}

fn usual(store: &Store, owner: Uuid) -> Result<Usual> {
    let saved = store.visits(owner).map_err(Problem::from)?;
    let last = |is_kind: fn(&Outcome) -> bool| {
        saved.iter().rev().find(|s| is_kind(&s.record.outcome)).map(|s| s.record.supplies.clone()).unwrap_or_default()
    };
    Ok(Usual {
        collecting: last(|o| matches!(o, Outcome::Collected { .. })),
        installing: last(|o| *o == Outcome::Installed),
    })
}

#[cfg(test)]
mod tests;
