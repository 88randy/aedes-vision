//! What changes from one country to another. Everything is stored in metric units and hundredths of the currency.

use serde::{Deserialize, Serialize};

use crate::week::WeekStart;

/// A PNG for the screen and for printed pages.
pub const MAX_LOGO_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    Es,
    En,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::Es, Self::En];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Es => "es",
            Self::En => "en",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|language| language.as_str() == value)
    }

    /// The words for this language, for the few texts the server writes.
    pub fn pick(self, es: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Es => es,
            Self::En => en,
        }
    }

    /// What a paper of responsibility says until the organization writes its own words.
    pub fn loan_terms(self) -> &'static str {
        self.pick(
            "Recibo esta moto para mi trabajo. Me comprometo a cuidarla, a usarla solo para el trabajo, a avisar de cualquier daño o falla y a devolverla cuando se me pida.",
            "I receive this motorcycle for my work. I will take care of it, use it only for work, report any damage or failure, and return it when asked.",
        )
    }

    /// From a tag such as `en-US`, as devices say it.
    pub fn of_tag(tag: &str) -> Option<Self> {
        Self::parse(&tag.split(['-', '_']).next()?.to_lowercase())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Units {
    Metric,
    /// Miles, US gallons, inches and Fahrenheit.
    Imperial,
}

impl Units {
    pub const ALL: [Self; 2] = [Self::Metric, Self::Imperial];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Metric => "metric",
            Self::Imperial => "imperial",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|units| units.as_str() == value)
    }
}

/// How a surface is written in reports. A block is about a hectare and a quadrant about a square
/// kilometre, so programmes that work block by block read hectares and larger ones read square
/// kilometres. In imperial units they become acres and square miles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AreaUnit {
    Hectare,
    #[default]
    SquareKilometer,
}

impl AreaUnit {
    pub const ALL: [Self; 2] = [Self::Hectare, Self::SquareKilometer];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hectare => "hectare",
            Self::SquareKilometer => "square_kilometer",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|unit| unit.as_str() == value)
    }

    /// Square metres in one of these.
    pub fn square_meters(self) -> f64 {
        match self {
            Self::Hectare => 10_000.0,
            Self::SquareKilometer => 1_000_000.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Region {
    /// Two letters, ISO 3166.
    pub country: String,
    /// As in the IANA database, for example `America/Bogota`.
    pub time_zone: String,
    pub language: Language,
    pub units: Units,
    /// Older phones and saved copies do not carry it.
    #[serde(default)]
    pub area_unit: AreaUnit,
    /// Three letters, ISO 4217.
    pub currency: String,
    pub week_start: WeekStart,
}

impl Region {
    /// The database has the last word about the time zone.
    pub fn is_valid(&self) -> bool {
        let capitals = |text: &str, length| text.len() == length && text.bytes().all(|b| b.is_ascii_uppercase());
        capitals(&self.country, 2) && capitals(&self.currency, 3) && (1..=64).contains(&self.time_zone.len())
    }
}

/// The current name of a time zone. Browsers still say some of the old ones, which not every database knows.
pub fn time_zone(name: &str) -> &str {
    match name.trim() {
        "Africa/Asmera" => "Africa/Asmara",
        "America/Buenos_Aires" => "America/Argentina/Buenos_Aires",
        "America/Catamarca" => "America/Argentina/Catamarca",
        "America/Coral_Harbour" => "America/Atikokan",
        "America/Cordoba" => "America/Argentina/Cordoba",
        "America/Godthab" => "America/Nuuk",
        "America/Indianapolis" => "America/Indiana/Indianapolis",
        "America/Jujuy" => "America/Argentina/Jujuy",
        "America/Louisville" => "America/Kentucky/Louisville",
        "America/Mendoza" => "America/Argentina/Mendoza",
        "Asia/Calcutta" => "Asia/Kolkata",
        "Asia/Katmandu" => "Asia/Kathmandu",
        "Asia/Rangoon" => "Asia/Yangon",
        "Asia/Saigon" => "Asia/Ho_Chi_Minh",
        "Atlantic/Faeroe" => "Atlantic/Faroe",
        "Pacific/Ponape" => "Pacific/Pohnpei",
        "Pacific/Truk" => "Pacific/Chuuk",
        name => name,
    }
}

impl Default for Region {
    fn default() -> Self {
        Self {
            country: "MX".to_owned(),
            time_zone: "America/Mexico_City".to_owned(),
            language: Language::Es,
            units: Units::Metric,
            area_unit: AreaUnit::SquareKilometer,
            currency: "MXN".to_owned(),
            week_start: WeekStart::Sunday,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Organization {
    pub name: String,
    pub region: Region,
    pub has_logo: bool,
}

/// Also what a new organization starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrganizationChange {
    pub name: String,
    pub region: Region,
}

/// What an organization already has, to say what comes next.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub centers: i64,
    pub quadrants: i64,
    pub points: i64,
    pub field_people: i64,
    pub phones: i64,
    pub supplies: i64,
    pub plans: i64,
}

/// Where a country is and what it uses, only to fill in the form. Anything can be changed there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Country {
    pub code: &'static str,
    pub currency: &'static str,
    pub latitude: f64,
    pub longitude: f64,
    pub zoom: f64,
}

impl Country {
    pub fn find(code: &str) -> Option<&'static Self> {
        COUNTRIES.iter().find(|country| country.code == code)
    }

    pub fn units(&self) -> Units {
        if matches!(self.code, "US" | "PR" | "LR") { Units::Imperial } else { Units::Metric }
    }

    /// Where most people live, in the countries with several time zones.
    pub fn main_zone(&self) -> Option<&'static str> {
        Some(match self.code {
            "AR" => "America/Argentina/Buenos_Aires",
            "AU" => "Australia/Sydney",
            "BR" => "America/Sao_Paulo",
            "CA" => "America/Toronto",
            "CL" => "America/Santiago",
            "CN" => "Asia/Shanghai",
            "EC" => "America/Guayaquil",
            "ES" => "Europe/Madrid",
            "ID" => "Asia/Jakarta",
            "KI" => "Pacific/Tarawa",
            "MX" => "America/Mexico_City",
            "MY" => "Asia/Kuala_Lumpur",
            "PF" => "Pacific/Tahiti",
            "PG" => "Pacific/Port_Moresby",
            "PT" => "Europe/Lisbon",
            "US" => "America/New_York",
            _ => return None,
        })
    }

    /// Health ministries of the Americas count from Sunday, like PAHO. The others start from the ISO week.
    pub fn week_start(&self) -> WeekStart {
        if self.longitude < -30.0 { WeekStart::Sunday } else { WeekStart::Monday }
    }

    pub fn language(&self) -> Language {
        const SPANISH: &str = "AR BO CL CO CR CU DO EC ES GQ GT HN MX NI PA PE PR PY SV UY VE";
        if SPANISH.split(' ').any(|code| code == self.code) { Language::Es } else { Language::En }
    }
}

const fn at(code: &'static str, currency: &'static str, latitude: f64, longitude: f64, zoom: f64) -> Country {
    Country { code, currency, latitude, longitude, zoom }
}

/// The Americas, and the countries of other regions where Aedes lives.
pub const COUNTRIES: &[Country] = &[
    at("AR", "ARS", -38.4, -63.6, 3.5),
    at("AU", "AUD", -25.3, 133.8, 3.5),
    at("BB", "BBD", 13.2, -59.5, 10.0),
    at("BD", "BDT", 23.7, 90.4, 6.0),
    at("BF", "XOF", 12.2, -1.6, 6.0),
    at("BO", "BOB", -16.3, -63.6, 5.0),
    at("BR", "BRL", -14.2, -51.9, 3.5),
    at("BS", "BSD", 24.7, -77.8, 6.0),
    at("BZ", "BZD", 17.2, -88.5, 7.5),
    at("CA", "CAD", 56.1, -106.3, 3.0),
    at("CI", "XOF", 7.5, -5.5, 6.0),
    at("CL", "CLP", -35.7, -71.5, 4.0),
    at("CM", "XAF", 7.4, 12.4, 5.5),
    at("CN", "CNY", 35.9, 104.2, 3.5),
    at("CO", "COP", 4.6, -74.3, 5.0),
    at("CR", "CRC", 9.7, -83.8, 7.0),
    at("CU", "CUP", 21.5, -77.8, 6.0),
    at("DM", "XCD", 15.4, -61.4, 10.0),
    at("DO", "DOP", 18.7, -70.2, 7.0),
    at("EC", "USD", -1.8, -78.2, 6.0),
    at("EG", "EGP", 26.8, 30.8, 5.0),
    at("ES", "EUR", 40.5, -3.7, 5.0),
    at("ET", "ETB", 9.1, 40.5, 5.0),
    at("FJ", "FJD", -17.7, 178.1, 7.0),
    at("FR", "EUR", 46.2, 2.2, 5.0),
    at("GH", "GHS", 7.9, -1.0, 6.0),
    at("GQ", "XAF", 1.7, 10.3, 7.5),
    at("GT", "GTQ", 15.8, -90.2, 6.5),
    at("GY", "GYD", 4.9, -58.9, 6.0),
    at("HN", "HNL", 15.2, -86.2, 6.5),
    at("HT", "HTG", 19.0, -72.3, 7.5),
    at("ID", "IDR", -0.8, 113.9, 4.0),
    at("IN", "INR", 20.6, 79.0, 4.0),
    at("IT", "EUR", 41.9, 12.6, 5.0),
    at("JM", "JMD", 18.1, -77.3, 8.5),
    at("KE", "KES", 0.0, 37.9, 5.5),
    at("KH", "KHR", 12.6, 105.0, 6.5),
    at("KI", "AUD", 1.4, 173.0, 9.0),
    at("LA", "LAK", 19.9, 102.5, 5.5),
    at("LC", "XCD", 13.9, -61.0, 10.0),
    at("LK", "LKR", 7.9, 80.8, 7.0),
    at("LR", "LRD", 6.4, -9.4, 7.0),
    at("MG", "MGA", -18.8, 46.9, 5.0),
    at("MM", "MMK", 21.9, 96.0, 5.0),
    at("MU", "MUR", -20.3, 57.6, 9.5),
    at("MX", "MXN", 23.6, -102.0, 4.0),
    at("MY", "MYR", 4.2, 108.0, 5.0),
    at("MZ", "MZN", -18.7, 35.5, 5.0),
    at("NC", "XPF", -21.3, 165.5, 7.0),
    at("NG", "NGN", 9.1, 8.7, 5.5),
    at("NI", "NIO", 12.9, -85.2, 6.5),
    at("NP", "NPR", 28.4, 84.1, 6.0),
    at("PA", "PAB", 8.5, -80.8, 7.0),
    at("PE", "PEN", -9.2, -75.0, 5.0),
    at("PF", "XPF", -17.7, -149.4, 9.0),
    at("PG", "PGK", -6.3, 144.0, 5.5),
    at("PH", "PHP", 12.9, 121.8, 5.0),
    at("PK", "PKR", 30.4, 69.3, 5.0),
    at("PR", "USD", 18.2, -66.6, 8.5),
    at("PT", "EUR", 39.4, -8.2, 6.0),
    at("PY", "PYG", -23.4, -58.4, 5.5),
    at("SA", "SAR", 23.9, 45.1, 4.5),
    at("SD", "SDG", 12.9, 30.2, 4.5),
    at("SG", "SGD", 1.35, 103.8, 10.5),
    at("SN", "XOF", 14.5, -14.5, 6.5),
    at("SR", "SRD", 3.9, -56.0, 6.5),
    at("SV", "USD", 13.8, -88.9, 8.0),
    at("TH", "THB", 15.9, 101.0, 5.0),
    at("TL", "USD", -8.9, 125.7, 8.0),
    at("TT", "TTD", 10.7, -61.2, 8.5),
    at("TW", "TWD", 23.7, 121.0, 7.0),
    at("TZ", "TZS", -6.4, 34.9, 5.5),
    at("UG", "UGX", 1.4, 32.3, 6.5),
    at("US", "USD", 37.1, -95.7, 3.5),
    at("UY", "UYU", -32.5, -55.8, 6.0),
    at("VC", "XCD", 13.2, -61.2, 10.0),
    at("VE", "VES", 6.4, -66.6, 5.0),
    at("VN", "VND", 14.1, 108.3, 5.0),
    at("VU", "VUV", -15.4, 166.9, 6.5),
    at("YE", "YER", 15.6, 48.5, 5.5),
];

pub const KM_PER_MILE: f64 = 1.609_344;
pub const ML_PER_GALLON: f64 = 3_785.411_784;
pub const METERS_PER_FOOT: f64 = 0.3048;
pub const M2_PER_ACRE: f64 = 4_046.856_422_4;

/// Square metres in a square mile.
pub const M2_PER_MILE2: f64 = 2_589_988.110_336;
pub const MM_PER_INCH: f64 = 25.4;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_country_fills_in_a_valid_form() {
        assert!(COUNTRIES.is_sorted_by(|a, b| a.code < b.code), "each one once, in order");
        for country in COUNTRIES {
            let region =
                Region { country: country.code.to_owned(), currency: country.currency.to_owned(), ..Region::default() };
            assert!(region.is_valid(), "{}", country.code);
            assert!(country.latitude.abs() < 85.0 && country.longitude.abs() <= 180.0, "{}", country.code);
        }
        let usual = |code| Country::find(code).map(|c| (c.units(), c.week_start(), c.language()));
        assert_eq!(usual("MX"), Some((Units::Metric, WeekStart::Sunday, Language::Es)));
        assert_eq!(usual("US"), Some((Units::Imperial, WeekStart::Sunday, Language::En)));
        assert_eq!(usual("VN"), Some((Units::Metric, WeekStart::Monday, Language::En)));
        assert_eq!(usual("PF").map(|u| u.1), Some(WeekStart::Sunday));
    }

    #[test]
    fn languages_are_read_from_devices() {
        assert_eq!(Language::of_tag("en-US"), Some(Language::En));
        assert_eq!(Language::of_tag("es_419"), Some(Language::Es));
        assert_eq!(Language::of_tag("fr"), None);
    }
}
