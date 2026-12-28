//! The field app without its screens: what a phone knows, saves and sends.

mod remote;
mod store;

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use aedes_domain::{
    field::{LONGEST_WORKDAY, Location, LocationMode, Outcome, Pairing, Snapshot, VisitRecord, WorkdayRecord},
    phone::{Done, Phone, Route, SaveVisit, Stop, Today},
    text,
};
use serde::Deserialize;
use serde_json::Value;
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

pub use remote::{Http, Remote, RemoteError};
pub use store::StoreError;
use store::{Session, Store};

/// Without visits for this long the person is probably not working, so the route pauses.
const ROUTE_WITHOUT_VISITS: Duration = Duration::hours(4);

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
        })
    }

    /// Like `call`, with JSON texts.
    pub fn call_text(&self, name: &str, args: &str) -> Result<String> {
        let args = serde_json::from_str(args).map_err(|_| "invalid_record")?;
        let answer = self.call(name, args)?;
        if !matches!(name, "phone" | "find_point" | "has_map" | "download_map") {
            *self.news.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
            self.news.1.notify_all();
        }
        Ok(answer.to_string())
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
            "has_map" => serde_json::to_value(self.map.is_file()),
            "download_map" => serde_json::to_value(self.download_map()?),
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
        let Some(snapshot) = store.snapshot().map_err(Problem::from)? else { return Ok(Phone::Empty) };
        let workday = open_workday(&store, session.owner, now)?;
        let route = route_workday(&store, now)?.map(|_| match self.recording.load(Ordering::SeqCst) {
            true => Route::Recording,
            false => Route::Blocked,
        });
        Ok(Phone::Ready(Box::new(Today {
            stops: stops(&store, session.owner, &snapshot, today)?,
            waiting: store.count(session.owner, "waiting").map_err(Problem::from)?,
            rejected: store.count(session.owner, "rejected").map_err(Problem::from)?,
            route,
            workday_started_at: workday.map(|w| w.started_at),
            organization: snapshot.organization,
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
        if let Some(stop) = stops(&store, owner, &snapshot, today)?.into_iter().find(|s| s.point.code == code) {
            return Ok(stop);
        }
        let point = snapshot.points.into_iter().find(|p| p.code == code).ok_or("not_a_point")?;
        Ok(Stop { point, late_since: None, done: None })
    }

    pub fn save_visit(&self, new: SaveVisit, today: Date, now: OffsetDateTime) -> Result<()> {
        let store = self.store();
        let owner = owner(&store)?;
        let snapshot = store.snapshot().map_err(Problem::from)?.ok_or("disconnected")?;
        let outcome = new.outcome.clean()?;
        let saved = store.visits(owner).map_err(Problem::from)?;
        if let Outcome::Collected { bag_code, .. } = &outcome {
            if snapshot.points.iter().any(|p| p.code == *bag_code) {
                return Err("not_a_bag".to_owned());
            }
            let same = |o: &Outcome| matches!(o, Outcome::Collected { bag_code: other, .. } if other == bag_code);
            if saved.iter().any(|s| Some(s.visit.id) != new.corrects && s.problem.is_none() && same(&s.visit.outcome)) {
                return Err("bag_used".to_owned());
            }
        }
        if let Some(id) = new.corrects {
            let old = saved.into_iter().find(|s| s.visit.id == id && s.problem.is_some()).ok_or("not_found")?;
            // When and where it happened does not change.
            let visit = VisitRecord { outcome, ..old.visit };
            return Ok(store.save_visit(owner, &old.day, &old.point, &visit).map_err(Problem::from)?);
        }
        let day = today.to_string();
        let point = snapshot.points.iter().find(|p| p.id == new.point_id).ok_or("unknown_point")?;
        let before = || saved.iter().filter(|s| s.visit.point_id == new.point_id);
        if before().any(|s| s.problem.is_some()) {
            return Err("correct_first".to_owned());
        }
        // Only a closed house is worth another visit on the same day.
        if before().any(|s| s.day == day && s.visit.outcome != Outcome::Closed) {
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
            location: new.location,
            device_time: now,
        };
        Ok(store.save_visit(owner, &day, point, &visit).map_err(Problem::from)?)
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
        let snapshot = self.remote.snapshot(&session).map_err(|e| self.failed(&session, e))?;
        let store = self.store();
        if store.session().map_err(Problem::from)?.as_ref() == Some(&session) {
            store.save_snapshot(&snapshot).map_err(Problem::from)?;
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
    let worked_at = last_visit(store, session.owner, &workday)?.unwrap_or(workday.started_at);
    Ok((now - worked_at <= ROUTE_WITHOUT_VISITS).then_some((session.owner, workday)))
}

fn last_visit(store: &Store, owner: Uuid, workday: &WorkdayRecord) -> Result<Option<OffsetDateTime>> {
    let visits = store.visits(owner).map_err(Problem::from)?;
    Ok(visits.iter().filter(|v| v.visit.workday_id == workday.id).map(|v| v.visit.device_time).max())
}

/// Ends a forgotten workday at its last visit, so its hours stay honest.
fn open_workday(store: &Store, owner: Uuid, now: OffsetDateTime) -> Result<Option<WorkdayRecord>> {
    let Some((_, workday)) = store.last_workday(owner).map_err(Problem::from)? else { return Ok(None) };
    if workday.ended_at.is_some() {
        return Ok(None);
    }
    if now - workday.started_at <= LONGEST_WORKDAY {
        return Ok(Some(workday));
    }
    let ended_at = last_visit(store, owner, &workday)?.unwrap_or(workday.started_at);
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
    let point = |id: Uuid| snapshot.points.iter().find(|p| p.id == id).cloned();
    let mut stops: Vec<Stop> = Vec::new();
    for planned in snapshot.visits.iter().filter(|v| v.due_on <= today) {
        let own = saved.iter().rev().find(|s| s.visit.assignment_id == Some(planned.id));
        let done = own.map(done).or(planned.is_done.then_some(Done { visit: None, outcome: None, problem: None }));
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
            None => stops.push(Stop { point: visit.point.clone(), late_since: None, done: Some(done(visit)) }),
        }
    }
    stops.sort_by_key(|s| s.done.as_ref().is_some_and(|d| d.problem.is_none()));
    Ok(stops)
}

fn done(saved: &store::SavedVisit) -> Done {
    Done { visit: Some(saved.visit.id), outcome: Some(saved.visit.outcome.clone()), problem: saved.problem.clone() }
}

#[cfg(test)]
mod tests;
