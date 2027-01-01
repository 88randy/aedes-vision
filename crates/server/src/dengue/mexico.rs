//! The national open data of dengue in Mexico, and the municipalities it counts by.
//!
//! `mexico.txt` is the official catalogue of municipalities that comes with the data dictionary of the health
//! ministry: the five digits of the key, the name, and the state.
//!
//! The file itself has one row per case, with the municipality of residence and the day the symptoms began.
//! The finest geography it has is the municipality: it gives a baseline and the context around a zone, never a
//! measurement of a quadrant.

use std::{
    collections::{BTreeMap, HashSet},
    io::{Cursor, Read},
    sync::LazyLock,
};

use aedes_domain::{
    dengue::{CaseKind, Imported, MunicipalityName, NewWeek, Place},
    text::plain,
    week::WeekStart,
};
use axum::{Json, Router, extract::Query, routing::get};
use serde::Deserialize;
use time::Date;

use crate::{
    App,
    auth::Member,
    error::{ApiError, Result},
};

/// The whole national file, zipped or not. It was 8 MB of text, 1 MB zipped, at the end of 2026.
pub const MAX_FILE: usize = 64 * 1024 * 1024;
/// Rows of one file. Above this the file is not what it says it is.
const MAX_ROWS: usize = 2_000_000;
const SHOWN: usize = 8;

struct Known {
    key: &'static str,
    name: &'static str,
    state: &'static str,
    /// The name and the state as they are searched.
    searched: String,
}

static MUNICIPALITIES: LazyLock<Vec<Known>> =
    LazyLock::new(|| include_str!("../mexico.txt").lines().filter_map(read_known).collect());

fn read_known(line: &'static str) -> Option<Known> {
    let mut parts = line.split('\t');
    let (key, name, state) = (parts.next()?, parts.next()?, parts.next()?);
    Some(Known { key, name, state, searched: plain(&format!("{name} {state}")) })
}

/// The name of a municipality, for the screen. Nothing if the key is not one.
pub fn name_of(key: &str) -> Option<&'static str> {
    MUNICIPALITIES.iter().find(|known| known.key == key).map(|known| known.name)
}

pub fn routes() -> Router<App> {
    Router::new().route("/municipalities", get(find))
}

#[derive(Deserialize)]
struct Search {
    q: String,
}

/// The municipalities whose name or state matches what is being typed.
async fn find(_member: Member, Query(Search { q }): Query<Search>) -> Result<Json<Vec<MunicipalityName>>> {
    let wanted = plain(&q);
    if wanted.is_empty() {
        return Ok(Json(Vec::new()));
    }
    let found = MUNICIPALITIES
        .iter()
        .filter(|known| known.key == wanted || known.searched.contains(&wanted))
        .take(SHOWN)
        .map(|known| MunicipalityName {
            key: known.key.to_owned(),
            name: known.name.to_owned(),
            state: known.state.to_owned(),
        })
        .collect();
    Ok(Json(found))
}

/// What one file left behind, before it is saved.
pub struct Reading {
    pub weeks: Vec<NewWeek>,
    pub as_of: Date,
    pub rows_read: i64,
    pub rows_elsewhere: i64,
    pub municipalities: Vec<String>,
}

impl Reading {
    pub fn summary(&self) -> Imported {
        Imported {
            as_of: self.as_of,
            rows_read: self.rows_read,
            rows_elsewhere: self.rows_elsewhere,
            weeks_saved: self.weeks.len() as i64,
            municipalities: self.municipalities.clone(),
            first_week: self.weeks.iter().map(|week| week.day).min(),
            last_week: self.weeks.iter().map(|week| week.day).max(),
        }
    }
}

/// What is counted for one municipality and one week.
#[derive(Default)]
struct Count {
    cases: i32,
    hospitalised: i32,
    deaths: i32,
}

/// Reads the file, zipped or plain, and adds up the cases of the municipalities that are followed.
pub fn read(file: &[u8], followed: &[String], start: WeekStart) -> Result<Reading> {
    let text = unzip(file)?;
    let wanted: HashSet<&str> = followed.iter().map(String::as_str).collect();
    let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(text.as_slice());
    let headers = reader.headers().map_err(|_| ApiError::Invalid("not_the_national_file"))?.clone();
    let at = |name: &str| headers.iter().position(|column| column.trim() == name);
    let (state, town, day, status) = (
        at("ENTIDAD_RES").ok_or(ApiError::Invalid("not_the_national_file"))?,
        at("MUNICIPIO_RES").ok_or(ApiError::Invalid("not_the_national_file"))?,
        at("FECHA_SIGN_SINTOMAS").ok_or(ApiError::Invalid("not_the_national_file"))?,
        at("ESTATUS_CASO").ok_or(ApiError::Invalid("not_the_national_file"))?,
    );
    let (updated, patient, death) = (at("FECHA_ACTUALIZACION"), at("TIPO_PACIENTE"), at("DEFUNCION"));
    let mut counts: BTreeMap<(String, Date), Count> = BTreeMap::new();
    let mut as_of: Option<Date> = None;
    let (mut rows_read, mut rows_elsewhere) = (0_i64, 0_i64);
    let mut towns: HashSet<String> = HashSet::new();
    for row in reader.records() {
        let row = row.map_err(|_| ApiError::Invalid("not_the_national_file"))?;
        rows_read += 1;
        if rows_read as usize > MAX_ROWS {
            return Err(ApiError::Invalid("file_too_large"));
        }
        if let Some(column) = updated.and_then(|at| row.get(at))
            && let Some(cut) = date_of(column)
        {
            as_of = Some(as_of.map_or(cut, |known: Date| known.max(cut)));
        }
        let key = match (row.get(state), row.get(town)) {
            (Some(state), Some(town)) => format!("{}{}", state.trim(), town.trim()),
            _ => continue,
        };
        if !wanted.contains(key.as_str()) {
            rows_elsewhere += 1;
            continue;
        }
        // 1 is probable, 2 confirmed, 3 discarded. A discarded case is not a case.
        if row.get(status).map(str::trim) == Some("3") {
            continue;
        }
        let Some(day) = row.get(day).and_then(date_of) else { continue };
        towns.insert(key.clone());
        let count = counts.entry((key, start.of(day))).or_default();
        count.cases += 1;
        if patient.and_then(|at| row.get(at)).map(str::trim) == Some("2") {
            count.hospitalised += 1;
        }
        if death.and_then(|at| row.get(at)).map(str::trim) == Some("1") {
            count.deaths += 1;
        }
    }
    let as_of = as_of.ok_or(ApiError::Invalid("not_the_national_file"))?;
    let weeks = counts
        .into_iter()
        .map(|((key, first), count)| NewWeek {
            place: Place::Municipality(key),
            day: first,
            cases: count.cases,
            local_cases: None,
            imported_cases: None,
            hospitalised: Some(count.hospitalised),
            deaths: Some(count.deaths),
            fogging: None,
            residents: None,
            case_kind: CaseKind::ProbableOrConfirmed,
            as_of,
            note: None,
        })
        .collect();
    let mut municipalities: Vec<String> =
        towns.into_iter().map(|key| name_of(&key).unwrap_or("").to_owned()).filter(|name| !name.is_empty()).collect();
    municipalities.sort();
    Ok(Reading { weeks, as_of, rows_read, rows_elsewhere, municipalities })
}

/// The file as it is published is a zip with one csv inside; a plain csv is taken as it comes.
fn unzip(file: &[u8]) -> Result<Vec<u8>> {
    if !file.starts_with(b"PK\x03\x04") {
        return Ok(file.to_vec());
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(file)).map_err(|_| ApiError::Invalid("unreadable_file"))?;
    let named: Vec<String> = archive.file_names().flatten().map(|name| name.into_owned()).collect();
    let csv = named
        .into_iter()
        .find(|name| name.to_lowercase().ends_with(".csv"))
        .ok_or(ApiError::Invalid("no_csv_in_the_file"))?;
    let mut text = Vec::new();
    archive
        .by_name(&csv)
        .map_err(|_| ApiError::Invalid("unreadable_file"))?
        .take(MAX_FILE as u64)
        .read_to_end(&mut text)
        .map_err(|_| ApiError::Invalid("unreadable_file"))?;
    Ok(text)
}

/// A day as the file writes it: 2026-12-11. Anything else is no day.
fn date_of(value: &str) -> Option<Date> {
    let value = value.trim();
    let mut parts = value.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    Date::from_calendar_date(
        year.parse().ok()?,
        time::Month::try_from(month.parse::<u8>().ok()?).ok()?,
        day.parse().ok()?,
    )
    .ok()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const FILE: &str = "FECHA_ACTUALIZACION,ENTIDAD_RES,MUNICIPIO_RES,FECHA_SIGN_SINTOMAS,TIPO_PACIENTE,DEFUNCION,ESTATUS_CASO\n\
         2026-12-14,09,015,2026-06-01,1,2,1\n\
         2026-12-14,09,015,2026-06-03,2,1,2\n\
         2026-12-14,09,015,2026-06-09,1,2,3\n\
         2026-12-14,23,005,2026-06-01,1,2,2\n";

    #[test]
    fn the_catalogue_has_the_municipalities_of_the_country() {
        assert_eq!(name_of("09015"), Some("Cuauhtémoc"));
        assert_eq!(name_of("23005"), Some("Benito Juárez"));
        assert_eq!(name_of("99999"), None);
        assert!(MUNICIPALITIES.len() > 2_000);
    }

    #[test]
    fn only_the_municipalities_that_are_followed_are_kept() {
        let followed = vec!["09015".to_owned()];
        let read = read(FILE.as_bytes(), &followed, WeekStart::Sunday).unwrap();
        assert_eq!(read.rows_read, 4);
        assert_eq!(read.rows_elsewhere, 1, "the case of the other municipality is counted and left out");
        assert_eq!(read.municipalities, vec!["Cuauhtémoc".to_owned()]);
        assert_eq!(read.as_of, Date::from_calendar_date(2026, time::Month::December, 14).unwrap());
        // Two cases in the same week, and the discarded one is not a case.
        assert_eq!(read.weeks.len(), 1);
        let week = &read.weeks[0];
        assert_eq!(week.place, Place::Municipality("09015".to_owned()));
        assert_eq!(week.cases, 2);
        assert_eq!(week.hospitalised, Some(1));
        assert_eq!(week.deaths, Some(1));
        assert_eq!(week.case_kind, CaseKind::ProbableOrConfirmed);
    }

    #[test]
    fn the_week_follows_the_calendar_of_the_organization() {
        let followed = vec!["09015".to_owned()];
        let sunday = read(FILE.as_bytes(), &followed, WeekStart::Sunday).unwrap();
        let monday = read(FILE.as_bytes(), &followed, WeekStart::Monday).unwrap();
        // The first of June 2026 is a Monday, so the two calendars put it in different weeks.
        assert_eq!(sunday.weeks[0].day, Date::from_calendar_date(2026, time::Month::May, 31).unwrap());
        assert_eq!(monday.weeks[0].day, Date::from_calendar_date(2026, time::Month::June, 1).unwrap());
    }

    #[test]
    fn a_file_that_is_not_the_national_one_is_refused() {
        let followed = vec!["09015".to_owned()];
        assert!(read(b"name,count\nsomething,2\n", &followed, WeekStart::Sunday).is_err());
        assert!(read(b"", &followed, WeekStart::Sunday).is_err());
    }
}
