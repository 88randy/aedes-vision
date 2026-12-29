//! Dates the way people here write them.

use time::{Date, Duration, Month, OffsetDateTime};

use crate::region::{self, here};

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

/// The day of a moment, in the time zone of the center on screen.
pub fn day_of(at: OffsetDateTime) -> Date {
    here(at).date()
}

/// `Semana 53, 28 dic 2025 al 3 ene 2026`
pub fn week(start: Date) -> String {
    format!("Semana {}, {}", region::week_start().week(start).number, days(start))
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

/// `mar 29 dic, 14:05`
pub fn moment(at: OffsetDateTime) -> String {
    format!("{}, {}", day(here(at).date()), hour(at))
}

/// `14:05`, or `2:05 PM` where people say it like that.
pub fn hour(at: OffsetDateTime) -> String {
    let at = here(at);
    if region::written().has_12_hours {
        let half = if at.hour() < 12 { "AM" } else { "PM" };
        format!("{}:{:02} {half}", (at.hour() + 11) % 12 + 1, at.minute())
    } else {
        format!("{}:{:02}", at.hour(), at.minute())
    }
}

/// Reads the value of a date input.
pub fn parse(value: &str) -> Option<Date> {
    let mut parts = value.split('-');
    let (year, month, day) =
        (parts.next()?.parse().ok()?, parts.next()?.parse::<u8>().ok()?, parts.next()?.parse().ok()?);
    Date::from_calendar_date(year, Month::try_from(month).ok()?, day).ok()
}

pub fn today() -> Date {
    let now = js_sys::Date::now() as i64 / 1000;
    OffsetDateTime::from_unix_timestamp(now).map_or(Date::MIN, |now| here(now).date())
}

/// The first day of a week.
pub fn week_of(date: Date) -> Date {
    region::week_start().of(date)
}

pub fn this_week() -> Date {
    week_of(today())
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
