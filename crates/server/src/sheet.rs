//! Files for people: they open in any spreadsheet, with the words and the hours of who reads them.

use axum::{
    http::header,
    response::{IntoResponse, Response},
};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::{ApiError, Result};

/// More would be cut in silence, so it is refused.
const MAX_ROWS: usize = 50_000;
/// What to ask the database for, to know whether there was more.
pub const ENOUGH: usize = MAX_ROWS + 1;

/// Every row as text. The mark at the start tells Excel that accents are UTF-8.
pub fn sheet(name: &str, titles: &[&str], rows: impl ExactSizeIterator<Item = Vec<String>>) -> Result<Response> {
    if rows.len() > MAX_ROWS {
        return Err(ApiError::Invalid("file_too_long"));
    }
    let failed = |_| ApiError::Internal("csv");
    let mut file = csv::Writer::from_writer("\u{feff}".as_bytes().to_vec());
    file.write_record(titles).map_err(failed)?;
    for row in rows {
        file.write_record(row).map_err(failed)?;
    }
    let file = file.into_inner().map_err(|_| ApiError::Internal("csv"))?;
    let name = format!("attachment; filename=\"{name}.csv\"");
    Ok(([(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()), (header::CONTENT_DISPOSITION, name)], file)
        .into_response())
}

/// Spreadsheets run text that starts like a formula.
pub fn plain(text: String) -> String {
    if text.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{text}") } else { text }
}

/// Each moment as the clock of the center showed it. Empty when there is none.
pub async fn hours(conn: &mut PgConnection, center: Uuid, times: Vec<Option<OffsetDateTime>>) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "select coalesce(to_char(t.at at time zone c.time_zone, 'YYYY-MM-DD HH24:MI'), '')
         from unnest($1::timestamptz[]) with ordinality as t (at, place) cross join center_calendar c
         where c.center_id = $2 order by t.place",
    )
    .bind(times)
    .bind(center)
    .fetch_all(conn)
    .await?)
}
