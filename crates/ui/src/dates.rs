//! Dates the way people here write them.

use time::{Date, Duration, Month, OffsetDateTime, UtcOffset};

const MONTHS: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
const DAYS: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];

fn month(date: Date) -> &'static str {
    MONTHS[usize::from(u8::from(date.month())) - 1]
}

/// `mar 29 dic`
pub fn day(date: Date) -> String {
    format!("{} {} {}", DAYS[usize::from(date.weekday().number_days_from_monday())], date.day(), month(date))
}

/// `28 dic 2026 al 3 ene 2027`, without repeating what both dates share.
pub fn week(monday: Date) -> String {
    let sunday = monday + Duration::days(6);
    let end = format!("{} {} {}", sunday.day(), month(sunday), sunday.year());
    if monday.year() != sunday.year() {
        format!("{} {} {} al {end}", monday.day(), month(monday), monday.year())
    } else if monday.month() != sunday.month() {
        format!("{} {} al {end}", monday.day(), month(monday))
    } else {
        format!("{} al {end}", monday.day())
    }
}

pub fn monday(date: Date) -> Date {
    date - Duration::days(i64::from(date.weekday().number_days_from_monday()))
}

/// `mar 29 dic, 14:05`, in the time zone of this device.
pub fn moment(at: OffsetDateTime) -> String {
    let behind = js_sys::Date::new_0().get_timezone_offset() as i32;
    let at = at.to_offset(UtcOffset::from_whole_seconds(-behind * 60).unwrap_or(UtcOffset::UTC));
    format!("{}, {}:{:02}", day(at.date()), at.hour(), at.minute())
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
    fn weeks_start_on_monday_and_read_naturally() {
        assert_eq!(monday(date!(2027 - 01 - 03)), date!(2026 - 12 - 28));
        assert_eq!(week(date!(2026 - 12 - 28)), "28 dic 2026 al 3 ene 2027");
        assert_eq!(week(date!(2027 - 01 - 25)), "25 al 31 ene 2027");
        assert_eq!(week(date!(2027 - 03 - 29)), "29 mar al 4 abr 2027");
        assert_eq!(day(date!(2026 - 12 - 30)), "mié 30 dic");
    }

    #[test]
    fn date_inputs_are_read() {
        assert_eq!(parse("2027-01-04"), Some(date!(2027 - 01 - 04)));
        assert_eq!(parse("2027-02-30"), None);
        assert_eq!(parse(""), None);
    }
}
