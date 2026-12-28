//! Dates the way people here write them.

use aedes_domain::week::Week;
use time::{Date, Duration, Month, OffsetDateTime, UtcOffset};

const MONTHS: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
const DAYS: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];

pub fn month(date: Date) -> &'static str {
    MONTHS[usize::from(u8::from(date.month())) - 1]
}

/// `dic 2026`
pub fn whole_month(date: Date) -> String {
    format!("{} {}", month(date), date.year())
}

/// `mar 29 dic`
pub fn day(date: Date) -> String {
    format!("{} {} {}", DAYS[usize::from(date.weekday().number_days_from_monday())], date.day(), month(date))
}

/// `29 dic 2026`
pub fn full(date: Date) -> String {
    format!("{} {} {}", date.day(), month(date), date.year())
}

/// The day of a moment, in the time zone of this device.
pub fn day_of(at: OffsetDateTime) -> Date {
    here(at).date()
}

/// `Semana 53, 28 dic 2025 al 3 ene 2026`
pub fn week(start: Date) -> String {
    format!("Semana {}, {}", Week::of(start).number, days(start))
}

/// `28 dic 2025 al 3 ene 2026`, without repeating what both dates share.
fn days(start: Date) -> String {
    let last = start + Duration::days(6);
    let end = format!("{} {} {}", last.day(), month(last), last.year());
    if start.year() != last.year() {
        format!("{} {} {} al {end}", start.day(), month(start), start.year())
    } else if start.month() != last.month() {
        format!("{} {} al {end}", start.day(), month(start))
    } else {
        format!("{} al {end}", start.day())
    }
}

/// In the time zone of this device.
fn here(at: OffsetDateTime) -> OffsetDateTime {
    // Asked for that moment, because the clocks may have changed since.
    let moment = js_sys::Date::new(&(at.unix_timestamp() as f64 * 1000.0).into());
    let behind = moment.get_timezone_offset() as i32;
    at.to_offset(UtcOffset::from_whole_seconds(-behind * 60).unwrap_or(UtcOffset::UTC))
}

/// `mar 29 dic, 14:05`
pub fn moment(at: OffsetDateTime) -> String {
    format!("{}, {}", day(here(at).date()), hour(at))
}

/// `14:05`
pub fn hour(at: OffsetDateTime) -> String {
    let at = here(at);
    format!("{}:{:02}", at.hour(), at.minute())
}

/// Reads the value of a date input.
pub fn parse(value: &str) -> Option<Date> {
    let mut parts = value.split('-');
    let (year, month, day) =
        (parts.next()?.parse().ok()?, parts.next()?.parse::<u8>().ok()?, parts.next()?.parse().ok()?);
    Date::from_calendar_date(year, Month::try_from(month).ok()?, day).ok()
}

pub fn today() -> Date {
    let now = js_sys::Date::new_0();
    let month = Month::try_from(now.get_month() as u8 + 1).unwrap_or(Month::January);
    Date::from_calendar_date(now.get_full_year() as i32, month, now.get_date() as u8).unwrap_or(Date::MIN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn weeks_read_naturally() {
        assert_eq!(week(date!(2025 - 12 - 28)), "Semana 53, 28 dic 2025 al 3 ene 2026");
        assert_eq!(week(date!(2027 - 01 - 24)), "Semana 4, 24 al 30 ene 2027");
        assert_eq!(week(date!(2027 - 03 - 28)), "Semana 13, 28 mar al 3 abr 2027");
        assert_eq!(day(date!(2026 - 12 - 30)), "mié 30 dic");
    }

    #[test]
    fn date_inputs_are_read() {
        assert_eq!(parse("2027-01-04"), Some(date!(2027 - 01 - 04)));
        assert_eq!(parse("2027-02-30"), None);
        assert_eq!(parse(""), None);
    }
}
