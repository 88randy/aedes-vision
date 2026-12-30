//! The phone's own database. Everything is written here before anything is sent.

use std::path::Path;

use aedes_domain::{
    app::{AppReport, AppUpdate},
    field::{
        Batch, FieldPoint, Location, MAX_BATCH, Rejected, ReleaseRecord, Snapshot, TrackRecord, VisitRecord,
        WorkdayRecord,
    },
    incidents::IncidentRecord,
    messages::SeenRecord,
    motorcycles::FuelRecord,
    signatures::SignatureRecord,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use sha2::{Digest, Sha256};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::remote::hex;

/// Records are listed as they were written, by `rowid`. Their ids carry the clock, which may be moved back.
const SCHEMA: &str = "
create table setting (key text primary key, value text not null) strict;
create table record (
    id text primary key,
    owner text not null,
    kind text not null,
    -- The local day, to list what was done today.
    day text not null,
    body text not null,
    -- The point, which may leave the plan while its record still needs a correction.
    point text,
    status text not null default 'waiting' check (status in ('waiting', 'sent', 'rejected')),
    problem text,
    -- Grows with each change, so an answer about an older version is ignored.
    version integer not null default 1
) strict;
create index record_waiting on record (owner, status);
create table track (
    owner text not null,
    workday_id text not null,
    recorded_at text not null,
    body text not null,
    primary key (workday_id, recorded_at)
) strict;
pragma user_version = 2;
";

/// The first version only knew workdays and visits.
const FROM_1: &str = "
alter table record rename to old_record;
drop index record_waiting;
create table record (
    id text primary key,
    owner text not null,
    kind text not null,
    day text not null,
    body text not null,
    point text,
    status text not null default 'waiting' check (status in ('waiting', 'sent', 'rejected')),
    problem text,
    version integer not null default 1
) strict;
insert into record select id, owner, kind, day, body, point, status, problem, version from old_record order by rowid;
drop table old_record;
create index record_waiting on record (owner, status);
pragma user_version = 2;
";

/// Sent records stay two weeks, to show what was done.
const KEPT_DAYS: i64 = 14;
const WORKDAYS: u32 = 50;
const VISITS: u32 = 150;
const RELEASES: u32 = 50;
const INCIDENTS: u32 = 50;
const FUEL: u32 = 50;
/// The heaviest ones.
const SIGNATURES: u32 = 20;
const SEEN: u32 = 30;
const TRACK: u32 = 100;
const _: () =
    assert!((WORKDAYS + VISITS + RELEASES + INCIDENTS + FUEL + SIGNATURES + SEEN + TRACK) as usize <= MAX_BATCH);

#[derive(Debug)]
pub enum StoreError {
    Database(rusqlite::Error),
    Format(serde_json::Error),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "{error}"),
            Self::Format(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> Self {
        Self::Format(error)
    }
}

/// The last workday may still be open, so it is never deleted.
const NOT_LAST_WORKDAY: &str = "rowid not in (select max(rowid) from record where kind = 'workday' group by owner)";

type Result<T> = std::result::Result<T, StoreError>;

/// Where this phone sends its records, and for whom.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Session {
    pub server: String,
    pub token: String,
    pub owner: Uuid,
}

/// The version of the app in this phone and the one that comes next.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Versions {
    pub has: AppReport,
    pub next: Option<AppUpdate>,
}

/// A record of a point, with the day it was made and why the server did not accept it.
pub struct Saved<T> {
    pub record: T,
    pub point: FieldPoint,
    pub day: String,
    pub problem: Option<String>,
}

/// A batch and the version of each record in it.
pub struct Outgoing {
    pub batch: Batch,
    versions: Vec<(Uuid, i64)>,
}

impl Outgoing {
    pub fn is_empty(&self) -> bool {
        self.versions.is_empty() && self.batch.track.is_empty()
    }
}

pub struct Store {
    db: Connection,
}

impl Store {
    /// The key comes from the Android Keystore.
    pub fn open(path: &Path, key: &[u8; 32]) -> Result<Self> {
        let db = Connection::open(path)?;
        db.pragma_update(None, "key", format!("x'{}'", hex(key)))?;
        // A visit confirmed on screen has to survive the battery running out.
        db.pragma_update(None, "journal_mode", "wal")?;
        db.pragma_update(None, "synchronous", "full")?;
        let version: i64 = db.query_row("pragma user_version", [], |row| row.get(0))?;
        match version {
            0 => db.execute_batch(&format!("begin; {SCHEMA} commit;"))?,
            1 => db.execute_batch(&format!("begin; {FROM_1} commit;"))?,
            _ => {}
        }
        Ok(Self { db })
    }

    fn setting<T: serde::de::DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let text: Option<String> =
            self.db.query_row("select value from setting where key = ?1", [key], |row| row.get(0)).optional()?;
        Ok(text.map(|text| serde_json::from_str(&text)).transpose()?)
    }

    fn set(&self, key: &str, value: &impl serde::Serialize) -> Result<()> {
        self.set_text(key, &serde_json::to_string(value)?)
    }

    fn set_text(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            "insert into setting values (?1, ?2) on conflict (key) do update set value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn session(&self) -> Result<Option<Session>> {
        self.setting("session")
    }

    pub fn connect(&mut self, session: &Session) -> Result<()> {
        self.forget_session()?;
        self.set("session", session)
    }

    /// Leaves what the server does not have yet, and the last workday, which may still be open.
    pub fn forget_session(&mut self) -> Result<()> {
        self.db.execute_batch(&format!(
            "begin; delete from setting; delete from record where status = 'sent' and {NOT_LAST_WORKDAY}; commit;"
        ))?;
        Ok(())
    }

    pub fn versions(&self) -> Result<Option<Versions>> {
        self.setting("versions")
    }

    pub fn save_versions(&self, versions: &Versions) -> Result<()> {
        self.set("versions", versions)
    }

    pub fn snapshot(&self) -> Result<Option<Snapshot>> {
        self.setting("snapshot")
    }

    /// As the server wrote it, so a newer app also finds what this one does not know.
    pub fn save_snapshot(&self, text: &str) -> Result<()> {
        self.set_text("snapshot", text)
    }

    /// The hash that tells the server which plan this phone already has.
    pub fn plan_hash(&self) -> Result<Option<String>> {
        let text: Option<String> =
            self.db.query_row("select value from setting where key = 'snapshot'", [], |row| row.get(0)).optional()?;
        Ok(text.map(|text| hex(&Sha256::digest(text))))
    }

    pub fn save_workday(&self, owner: Uuid, day: Date, workday: &WorkdayRecord) -> Result<()> {
        self.save(owner, workday.id, "workday", &day.to_string(), &serde_json::to_string(workday)?, None)
    }

    /// A workday the server already has, started with another phone.
    pub fn adopt_workday(&self, owner: Uuid, workday: &WorkdayRecord) -> Result<()> {
        self.db.execute(
            "insert or ignore into record (id, owner, kind, day, body, status) values (?1, ?2, 'workday', ?3, ?4, 'sent')",
            params![
                workday.id.to_string(),
                owner.to_string(),
                workday.started_at.date().to_string(),
                serde_json::to_string(workday)?
            ],
        )?;
        Ok(())
    }

    pub fn save_visit(&self, owner: Uuid, day: &str, point: &FieldPoint, visit: &VisitRecord) -> Result<()> {
        let point = serde_json::to_string(point)?;
        self.save(owner, visit.id, "visit", day, &serde_json::to_string(visit)?, Some(&point))
    }

    fn save(&self, owner: Uuid, id: Uuid, kind: &str, day: &str, body: &str, point: Option<&str>) -> Result<()> {
        self.db.execute(
            "insert into record (id, owner, kind, day, body, point) values (?1, ?2, ?3, ?4, ?5, ?6)
             on conflict (id) do update
             set body = excluded.body, status = 'waiting', problem = null, version = version + 1",
            params![id.to_string(), owner.to_string(), kind, day, body, point],
        )?;
        Ok(())
    }

    /// The last workday, open or not.
    pub fn last_workday(&self, owner: Uuid) -> Result<Option<(String, WorkdayRecord)>> {
        let found: Option<(String, String)> = self
            .db
            .query_row(
                "select day, body from record where owner = ?1 and kind = 'workday' order by rowid desc limit 1",
                [owner.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(found.map(|(day, body)| serde_json::from_str(&body).map(|workday| (day, workday))).transpose()?)
    }

    pub fn save_release(&self, owner: Uuid, day: &str, point: &FieldPoint, release: &ReleaseRecord) -> Result<()> {
        let point = serde_json::to_string(point)?;
        self.save(owner, release.id, "release", day, &serde_json::to_string(release)?, Some(&point))
    }

    pub fn save_incident(&self, owner: Uuid, day: &str, incident: &IncidentRecord) -> Result<()> {
        self.save(owner, incident.id, "incident", day, &serde_json::to_string(incident)?, None)
    }

    pub fn save_fuel(&self, owner: Uuid, day: &str, load: &FuelRecord) -> Result<()> {
        self.save(owner, load.id, "fuel", day, &serde_json::to_string(load)?, None)
    }

    pub fn save_signature(&self, owner: Uuid, day: &str, signature: &SignatureRecord) -> Result<()> {
        self.save(owner, signature.id, "signature", day, &serde_json::to_string(signature)?, None)
    }

    pub fn signatures(&self, owner: Uuid) -> Result<Vec<(SignatureRecord, bool, Option<String>)>> {
        self.of_kind(owner, "signature")
    }

    pub fn save_seen(&self, owner: Uuid, day: &str, seen: &SeenRecord) -> Result<()> {
        self.save(owner, seen.id, "seen", day, &serde_json::to_string(seen)?, None)
    }

    pub fn seen(&self, owner: Uuid) -> Result<Vec<(SeenRecord, bool, Option<String>)>> {
        self.of_kind(owner, "seen")
    }

    pub fn incidents(&self, owner: Uuid) -> Result<Vec<(IncidentRecord, bool, Option<String>)>> {
        self.of_kind(owner, "incident")
    }

    pub fn fuel(&self, owner: Uuid) -> Result<Vec<(FuelRecord, bool, Option<String>)>> {
        self.of_kind(owner, "fuel")
    }

    /// Oldest first, with whether the server has it, or why it did not accept it.
    fn of_kind<T: serde::de::DeserializeOwned>(
        &self,
        owner: Uuid,
        kind: &str,
    ) -> Result<Vec<(T, bool, Option<String>)>> {
        let mut statement = self.db.prepare_cached(
            "select body, status = 'sent', problem from record where owner = ?1 and kind = ?2 order by rowid",
        )?;
        let rows = statement
            .query_map([&owner.to_string(), kind], |row| Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(|(body, is_sent, problem)| Ok((serde_json::from_str(&body)?, is_sent, problem))).collect()
    }

    pub fn visits(&self, owner: Uuid) -> Result<Vec<Saved<VisitRecord>>> {
        self.of_points(owner, "visit")
    }

    pub fn releases(&self, owner: Uuid) -> Result<Vec<Saved<ReleaseRecord>>> {
        self.of_points(owner, "release")
    }

    /// Oldest first.
    fn of_points<T: serde::de::DeserializeOwned>(&self, owner: Uuid, kind: &str) -> Result<Vec<Saved<T>>> {
        let mut statement = self.db.prepare_cached(
            "select body, day, problem, point from record where owner = ?1 and kind = ?2 order by rowid",
        )?;
        let rows = statement
            .query_map([owner.to_string().as_str(), kind], |row| {
                Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?, row.get::<_, String>(3)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(body, day, problem, point)| {
                let (record, point) = (serde_json::from_str(&body)?, serde_json::from_str(&point)?);
                Ok(Saved { record, point, day, problem })
            })
            .collect()
    }

    pub fn save_position(&self, owner: Uuid, workday: Uuid, location: Location, at: OffsetDateTime) -> Result<()> {
        let record = TrackRecord { workday_id: workday, location, recorded_at: at };
        self.db.execute(
            "insert or ignore into track values (?1, ?2, ?3, ?4)",
            params![
                owner.to_string(),
                workday.to_string(),
                at.unix_timestamp_nanos().to_string(),
                serde_json::to_string(&record)?
            ],
        )?;
        Ok(())
    }

    /// The route never goes past the end of its workday.
    pub fn delete_positions_after(&self, workday: Uuid, at: OffsetDateTime) -> Result<()> {
        // Same number of digits for every current date, so the text sorts like the number.
        self.db.execute(
            "delete from track where workday_id = ?1 and recorded_at > ?2",
            params![workday.to_string(), at.unix_timestamp_nanos().to_string()],
        )?;
        Ok(())
    }

    /// What someone voided on the web no longer happened. What the server has not seen stays.
    pub fn forget_voided(&self, voided: &[Uuid]) -> Result<()> {
        let mut statement = self.db.prepare_cached("delete from record where id = ?1 and status = 'sent'")?;
        for id in voided {
            statement.execute([id.to_string()])?;
        }
        Ok(())
    }

    /// Everything the server does not have, of everyone who used this phone.
    pub fn unsent(&self) -> Result<u32> {
        Ok(self.db.query_row("select count(*) from record where status <> 'sent'", [], |row| row.get(0))?)
    }

    pub fn count(&self, owner: Uuid, status: &str) -> Result<u32> {
        let owner = owner.to_string();
        Ok(self.db.query_row(
            "select count(*) from record where owner = ?1 and status = ?2",
            [owner.as_str(), status],
            |row| row.get(0),
        )?)
    }

    /// Records the server has not seen.
    pub fn waiting(&self, owner: Uuid) -> Result<Vec<Uuid>> {
        let mut statement = self.db.prepare_cached("select id from record where owner = ?1 and status = 'waiting'")?;
        let ids = statement
            .query_map([owner.to_string()], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids.iter().filter_map(|id| id.parse().ok()).collect())
    }

    pub fn outgoing(&self, owner: Uuid, now: OffsetDateTime) -> Result<Outgoing> {
        let owner = owner.to_string();
        let mut versions = Vec::new();
        let mut take = |kind: &str, limit: u32| -> Result<Vec<String>> {
            let mut statement = self.db.prepare_cached(
                "select id, version, body from record
                 where owner = ?1 and status = 'waiting' and kind = ?2 order by rowid limit ?3",
            )?;
            let read = |row: &Row| Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?));
            let mut bodies = Vec::new();
            for row in statement.query_map(params![owner, kind, limit], read)? {
                let (id, version, body) = row?;
                if let Ok(id) = id.parse() {
                    versions.push((id, version));
                    bodies.push(body);
                }
            }
            Ok(bodies)
        };
        let workdays = parse(take("workday", WORKDAYS)?)?;
        let visits = parse(take("visit", VISITS)?)?;
        let releases = parse(take("release", RELEASES)?)?;
        let incidents = parse(take("incident", INCIDENTS)?)?;
        let fuel = parse(take("fuel", FUEL)?)?;
        let signatures = parse(take("signature", SIGNATURES)?)?;
        let seen = parse(take("seen", SEEN)?)?;
        let mut statement =
            self.db.prepare_cached("select body from track where owner = ?1 order by recorded_at limit ?2")?;
        let track =
            statement.query_map(params![owner, TRACK], |row| row.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        let batch =
            Batch { sent_at: now, workdays, visits, track: parse(track)?, releases, incidents, fuel, signatures, seen };
        Ok(Outgoing { batch, versions })
    }

    /// Records what the server answered about a batch.
    pub fn answered(&mut self, sent: &Outgoing, rejected: &[Rejected]) -> Result<()> {
        let tx = self.db.transaction()?;
        for (id, version) in &sent.versions {
            let problem = rejected.iter().find(|r| r.id == *id).map(|r| r.code.as_str());
            let status = if problem.is_some() { "rejected" } else { "sent" };
            tx.execute(
                "update record set status = ?3, problem = ?4 where id = ?1 and version = ?2",
                params![id.to_string(), version, status, problem],
            )?;
        }
        for position in &sent.batch.track {
            tx.execute(
                "delete from track where workday_id = ?1 and recorded_at = ?2",
                params![position.workday_id.to_string(), position.recorded_at.unix_timestamp_nanos().to_string()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Keeps the last workday, which may still be open.
    pub fn prune(&self, today: Date) -> Result<()> {
        let limit = today.saturating_sub(time::Duration::days(KEPT_DAYS)).to_string();
        self.db.execute(
            &format!("delete from record where status = 'sent' and day < ?1 and {NOT_LAST_WORKDAY}"),
            [limit],
        )?;
        Ok(())
    }
}

fn parse<T: serde::de::DeserializeOwned>(bodies: Vec<String>) -> Result<Vec<T>> {
    Ok(bodies.iter().map(|body| serde_json::from_str(body)).collect::<serde_json::Result<_>>()?)
}
