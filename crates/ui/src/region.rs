//! The country, the time and the units of what is on screen.

use std::cell::RefCell;

use aedes_domain::{
    access::Home,
    region::{Country, Language, Region, Units},
    week::WeekStart,
};
use time::{OffsetDateTime, UtcOffset};
use wasm_bindgen::prelude::wasm_bindgen;

use crate::words;

#[wasm_bindgen(module = "/src/region.js")]
extern "C" {
    fn ahead(zone: &str, milliseconds: f64) -> f64;
    fn marks(locale: &str, currency: &str) -> Vec<String>;
    fn mark(language: &str, units: &str, home: &str);
    fn names(language: &str, kind: &str, codes: Vec<String>) -> Vec<String>;
    pub fn zones() -> Vec<String>;
    #[wasm_bindgen(js_name = zonesOf)]
    pub fn zones_of(country: &str) -> Vec<String>;
    #[wasm_bindgen(js_name = deviceZone)]
    pub fn device_zone() -> String;
}

/// How numbers are written.
#[derive(Clone)]
pub struct Marks {
    pub thousands: String,
    pub decimal: String,
    pub before_money: String,
    pub after_money: String,
    pub money_decimals: usize,
    pub has_12_hours: bool,
}

#[derive(Clone)]
struct Local {
    region: Region,
    /// Empty for the one of the device.
    zone: String,
    marks: Marks,
}

thread_local! {
    static LOCAL: RefCell<Local> = RefCell::new(Local {
        region: Region::default(),
        zone: String::new(),
        marks: Marks {
            thousands: ",".to_owned(),
            decimal: ".".to_owned(),
            before_money: "$".to_owned(),
            after_money: String::new(),
            money_decimals: 2,
            has_12_hours: false,
        },
    });
}

fn read<T>(what: impl FnOnce(&Local) -> T) -> T {
    LOCAL.with_borrow(what)
}

/// `es-CO`
fn locale(region: &Region) -> String {
    format!("{}-{}", region.language.as_str(), region.country)
}

/// From now on everything is written for this region. Without a time zone, the one of the device.
pub fn enter(region: &Region, zone: Option<&str>, home: Option<Home>) {
    words::speak(region.language);
    place(region, home);
    let known = marks(&locale(region), &region.currency);
    let [thousands, decimal, before_money, after_money, decimals, hours] = known.as_slice() else { return };
    let marks = Marks {
        thousands: thousands.clone(),
        decimal: decimal.clone(),
        before_money: before_money.clone(),
        after_money: after_money.clone(),
        money_decimals: decimals.parse().unwrap_or(2),
        // In Spanish the hours of the application go up to 24 in every country.
        has_12_hours: region.language == Language::En && hours == "12",
    };
    let zone = zone.unwrap_or_default().to_owned();
    LOCAL.set(Local { region: region.clone(), zone, marks });
}

/// Where maps open while they have nothing to show.
fn place(region: &Region, home: Option<Home>) {
    let country = Country::find(&region.country);
    let (latitude, longitude, zoom) = match (home, country) {
        (Some(home), _) => (home.latitude, home.longitude, home.zoom),
        (None, Some(country)) => (country.latitude, country.longitude, country.zoom),
        (None, None) => (0.0, 0.0, 1.0),
    };
    mark(&locale(region), region.units.as_str(), &format!("{longitude},{latitude},{zoom}"));
}

pub fn units() -> Units {
    read(|local| local.region.units)
}

pub fn is_imperial() -> bool {
    units() == Units::Imperial
}

pub fn week_start() -> WeekStart {
    read(|local| local.region.week_start)
}

pub fn written() -> Marks {
    read(|local| local.marks.clone())
}

#[cfg(test)]
pub fn pretend(units: Units, marks: Marks) {
    let region = Region { units, ..Region::default() };
    LOCAL.set(Local { region, zone: String::new(), marks });
}

/// A moment with the clock of the center on screen.
pub fn here(at: OffsetDateTime) -> OffsetDateTime {
    // Asked for that moment, because the clocks may have changed since.
    let seconds = read(|local| ahead(&local.zone, at.unix_timestamp() as f64 * 1000.0));
    at.to_offset(UtcOffset::from_whole_seconds(seconds as i32).unwrap_or(UtcOffset::UTC))
}

/// Codes with the name each one has in the language on screen, in order.
fn named(kind: &str, codes: Vec<String>) -> Vec<(String, String)> {
    let known = names(read(|local| local.region.language).as_str(), kind, codes.clone());
    let mut named: Vec<_> = codes.into_iter().zip(known).collect();
    named.sort_by_key(|(_, name)| plain(name));
    named
}

/// Without accents, so É goes with E.
fn plain(text: &str) -> String {
    let letter = |c| match c {
        'á' | 'â' | 'ã' | 'à' => 'a',
        'é' | 'ê' | 'è' => 'e',
        'í' | 'î' => 'i',
        'ó' | 'ô' => 'o',
        'ú' | 'ü' => 'u',
        c => c,
    };
    text.to_lowercase().chars().map(letter).collect()
}

pub fn countries() -> Vec<(String, String)> {
    named("region", aedes_domain::region::COUNTRIES.iter().map(|c| c.code.to_owned()).collect())
}

/// `peso mexicano (MXN)`
pub fn currencies() -> Vec<(String, String)> {
    let mut codes: Vec<_> = aedes_domain::region::COUNTRIES.iter().map(|c| c.currency.to_owned()).collect();
    codes.sort_unstable();
    codes.dedup();
    named("currency", codes).into_iter().map(|(code, name)| (code.clone(), format!("{name} ({code})"))).collect()
}

/// `Mexico City, UTC−6`
pub fn zone_name(zone: &str) -> String {
    let now = js_sys::Date::now();
    named_zone(zone, (ahead(zone, now) / 60.0).round() as i32)
}

/// The database only has the names in English, without accents.
fn named_zone(zone: &str, minutes: i32) -> String {
    let (_, city) = zone.split_once('/').unwrap_or(("", zone));
    let city: Vec<_> = city.rsplit('/').map(|part| part.replace('_', " ")).collect();
    let (hours, rest) = (minutes.abs() / 60, minutes.abs() % 60);
    let sign = if minutes < 0 { "−" } else { "+" };
    let rest = if rest == 0 { String::new() } else { format!(":{rest:02}") };
    format!("{}, UTC{sign}{hours}{rest}", city.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_zones_read_naturally() {
        assert_eq!(named_zone("America/Mexico_City", -360), "Mexico City, UTC−6");
        assert_eq!(named_zone("America/Argentina/Salta", -180), "Salta, Argentina, UTC−3");
        assert_eq!(named_zone("Asia/Kolkata", 330), "Kolkata, UTC+5:30");
        assert_eq!(plain("Éire"), "eire");
    }
}
