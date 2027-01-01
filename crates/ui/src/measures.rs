//! Quantities in the units of the organization. They are stored in metric units and hundredths of the currency.

use aedes_domain::region::{
    AreaUnit, KM_PER_MILE, M2_PER_ACRE, M2_PER_MILE2, METERS_PER_FOOT, ML_PER_GALLON, MM_PER_INCH,
};

use crate::region::{self, is_imperial, written};
use crate::words::t;

/// With separators: `1,250`, `−3`.
pub fn whole(value: impl Into<i64>) -> String {
    let value = value.into();
    let digits = value.unsigned_abs().to_string();
    let between = written().thousands;
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push_str(&between);
        }
        text.push(digit);
    }
    if value < 0 { format!("−{text}") } else { text }
}

pub fn number(value: usize) -> String {
    whole(i64::try_from(value).unwrap_or(i64::MAX))
}

/// `1 punto`, `1,250 puntos`
pub fn count(value: usize, one: &str, many: &str) -> String {
    format!("{} {}", number(value), if value == 1 { one } else { many })
}

/// With these decimals or fewer: `12.5`, `40`.
pub fn decimals(value: f64, most: usize) -> String {
    let text = format!("{:.most$}", value.abs());
    let (units, part) = text.split_once('.').unwrap_or((&text, ""));
    let part = part.trim_end_matches('0');
    let units = whole(units.parse::<i64>().unwrap_or(i64::MAX));
    let sign = if value < 0.0 && (units != "0" || !part.is_empty()) { "−" } else { "" };
    if part.is_empty() { format!("{sign}{units}") } else { format!("{sign}{units}{}{part}", written().decimal) }
}

/// With one decimal at most.
pub fn short(value: f64) -> String {
    decimals(value, 1)
}

/// `$1,250.50`
pub fn money(cents: i64) -> String {
    let marks = written();
    let amount = if marks.money_decimals == 0 {
        whole((cents + 50).div_euclid(100))
    } else {
        format!("{}{}{:02}", whole(cents / 100), marks.decimal, cents.rem_euclid(100))
    };
    format!("{}{amount}{}", marks.before_money, marks.after_money)
}

/// `320 m`, `1.4 km`, `1,050 ft`, `0.9 mi`
pub fn distance(meters: f64) -> String {
    if is_imperial() {
        let feet = meters / METERS_PER_FOOT;
        // As road signs do, miles begin at a quarter.
        if feet < 1320.0 {
            format!("{} ft", whole(feet.round() as i64))
        } else {
            format!("{} mi", short(meters / 1000.0 / KM_PER_MILE))
        }
    } else if meters < 999.5 {
        format!("{} m", whole(meters.round() as i64))
    } else {
        format!("{} km", short(meters / 1000.0))
    }
}

/// `850 m²`, `12.24 ha`, `1,200 ft²`, `3.5 ac`
pub fn surface(m2: f64) -> String {
    let (small, unit, large, large_unit) =
        if is_imperial() { (METERS_PER_FOOT.powi(2), "ft²", M2_PER_ACRE, "ac") } else { (1.0, "m²", 10_000.0, "ha") };
    if m2 < large {
        format!("{} {unit}", whole((m2 / small).round() as i64))
    } else {
        format!("{} {large_unit}", decimals(m2 / large, 2))
    }
}

/// `ha`, `km²`, `ac`, `mi²`: how surfaces are written in this organization's reports.
pub fn area_unit() -> &'static str {
    match (region::area_unit(), is_imperial()) {
        (AreaUnit::Hectare, false) => "ha",
        (AreaUnit::Hectare, true) => "ac",
        (AreaUnit::SquareKilometer, false) => "km²",
        (AreaUnit::SquareKilometer, true) => "mi²",
    }
}

/// Square metres in the unit reports are written in.
fn area_size() -> f64 {
    match (region::area_unit(), is_imperial()) {
        (AreaUnit::Hectare, false) => 10_000.0,
        (AreaUnit::Hectare, true) => M2_PER_ACRE,
        (AreaUnit::SquareKilometer, false) => 1_000_000.0,
        (AreaUnit::SquareKilometer, true) => M2_PER_MILE2,
    }
}

/// Something counted over a square kilometre, written in the unit of the reports. Small numbers keep
/// the decimals they need: 2 traps per km² are 0.02 per hectare.
pub fn per_surface(per_km2: f64) -> String {
    let value = per_area(per_km2);
    if value != 0.0 && value.abs() < 1.0 { decimals(value, 3) } else { short(value) }
}

/// Something counted over a square kilometre, in the unit of the reports.
pub fn per_area(per_km2: f64) -> f64 {
    per_km2 * area_size() / 1_000_000.0
}

/// Without a precision that a moving person does not have.
pub fn about(meters: f64) -> String {
    let step = if is_imperial() { 50.0 * METERS_PER_FOOT } else { 10.0 };
    distance((meters / step).round() * step)
}

/// The size of a file.
pub fn megabytes(bytes: i64) -> String {
    format!("{} MB", whole((bytes / 1_000_000).max(1)))
}

/// `metros` or `pies`, to write a short distance in a form.
pub fn length_unit() -> &'static str {
    if is_imperial() { t!("pies") } else { t!("metros") }
}

/// To the closest ten in feet, so what was written is what is read later.
pub fn length_written(meters: i32) -> i32 {
    if is_imperial() { (f64::from(meters) / METERS_PER_FOOT / 10.0).round() as i32 * 10 } else { meters }
}

pub fn length_read(value: i32) -> i32 {
    if is_imperial() { (f64::from(value) * METERS_PER_FOOT).round() as i32 } else { value }
}

/// `km` or `mi`
pub fn road_unit() -> &'static str {
    if is_imperial() { "mi" } else { "km" }
}

/// Kilometers fit whole in miles, so what was written is what is read later.
pub fn road_written(km: i32) -> i32 {
    if is_imperial() { (f64::from(km) / KM_PER_MILE).round() as i32 } else { km }
}

pub fn road_read(value: i32) -> i32 {
    if is_imperial() { (f64::from(value) * KM_PER_MILE).round() as i32 } else { value }
}

/// `1,250 km`
pub fn road(km: i32) -> String {
    format!("{} {}", whole(road_written(km)), road_unit())
}

/// `Litros` or `Galones`
pub fn fuel_unit() -> &'static str {
    if is_imperial() { t!("Galones") } else { t!("Litros") }
}

/// In liters or gallons.
pub fn fuel_amount(milliliters: i64) -> f64 {
    milliliters as f64 / if is_imperial() { ML_PER_GALLON } else { 1000.0 }
}

pub fn fuel_read(thousandths: i32) -> i32 {
    if is_imperial() { (f64::from(thousandths) * ML_PER_GALLON / 1000.0).round() as i32 } else { thousandths }
}

/// `5.25 L`, `1.387 gal`
pub fn fuel(milliliters: i64) -> String {
    format!("{} {}", decimals(fuel_amount(milliliters), 3), if is_imperial() { "gal" } else { "L" })
}

/// `38.5 km/L`, `90.6 mpg`
pub fn economy(km_per_liter: f64) -> String {
    if is_imperial() {
        format!("{} mpg", short(km_per_liter / KM_PER_MILE * ML_PER_GALLON / 1000.0))
    } else {
        format!("{} km/L", short(km_per_liter))
    }
}

pub fn degrees(celsius: f64) -> f64 {
    if is_imperial() { celsius * 1.8 + 32.0 } else { celsius }
}

pub fn degrees_unit() -> &'static str {
    if is_imperial() { "°F" } else { "°C" }
}

pub fn rain(millimeters: f64) -> f64 {
    if is_imperial() { millimeters / MM_PER_INCH } else { millimeters }
}

pub fn rain_unit() -> &'static str {
    if is_imperial() { "in" } else { "mm" }
}

/// Inches are large, so they need one more decimal.
pub fn rain_written(millimeters: f64) -> String {
    decimals(rain(millimeters), if is_imperial() { 2 } else { 1 })
}

pub fn wind(kmh: f64) -> f64 {
    if is_imperial() { kmh / KM_PER_MILE } else { kmh }
}

pub fn wind_unit() -> &'static str {
    if is_imperial() { "mph" } else { "km/h" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::{Marks, pretend};
    use aedes_domain::region::Units;

    fn marks(thousands: &str, decimal: &str, before: &str, after: &str, money_decimals: usize) -> Marks {
        Marks {
            thousands: thousands.into(),
            decimal: decimal.into(),
            before_money: before.into(),
            after_money: after.into(),
            money_decimals,
            has_12_hours: false,
        }
    }

    #[test]
    fn numbers_are_written_like_people_do() {
        assert_eq!(["0", "999", "1,250", "1,000,000"].map(str::to_owned), [0, 999, 1_250, 1_000_000].map(number));
        assert_eq!((count(1, "punto", "puntos"), whole(-1_200)), ("1 punto".into(), "−1,200".into()));
        assert_eq!([12.5, 40.0, 0.04, -0.04, -1.25, 1250.0].map(short), ["12.5", "40", "0", "0", "−1.2", "1,250"]);
        assert_eq!([125_050, 7].map(money), ["$1,250.50", "$0.07"]);
        assert_eq!([5250, 12_000].map(fuel), ["5.25 L", "12 L"]);
        assert_eq!([318.0, 999.4, 999.9, 1440.0].map(distance), ["318 m", "999 m", "1 km", "1.4 km"]);
        assert_eq!([849.6, 122_400.0].map(surface), ["850 m²", "12.24 ha"]);
        assert_eq!([318.0, 1440.0].map(about), ["320 m", "1.4 km"]);
    }

    #[test]
    fn each_country_has_its_marks() {
        pretend(Units::Metric, marks(".", ",", "$ ", "", 0));
        assert_eq!((money(1_250_050).as_str(), short(1250.5).as_str()), ("$ 12.501", "1.250,5"));
        pretend(Units::Metric, marks(".", ",", "", " €", 2));
        assert_eq!(money(125_050), "1.250,50 €");
    }

    #[test]
    fn other_units_come_back_as_they_were_written() {
        pretend(Units::Imperial, marks(",", ".", "$", "", 2));
        for value in [0, 1, 999, 12_345, 621_370] {
            assert_eq!(road_written(road_read(value)), value);
        }
        for value in [40, 300, 1000, 16_400] {
            assert_eq!(length_written(length_read(value)), value);
        }
        assert_eq!((fuel(3785), fuel_read(1000)), ("1 gal".into(), 3785));
        assert_eq!([100.0, 8093.713].map(surface), ["1,076 ft²", "2 ac"]);
        assert_eq!([100.0, 1609.344].map(distance), ["328 ft", "1 mi"]);
        assert_eq!((degrees(30.0), economy(40.0).as_str(), rain_written(12.7).as_str()), (86.0, "94.1 mpg", "0.5"));
    }
}
