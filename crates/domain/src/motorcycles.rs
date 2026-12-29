//! Motorcycles: who has each one, when it needs a service, and how much fuel it uses.

use serde::{Deserialize, Serialize};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

pub const MAX_ODOMETER: i32 = 999_999;
pub const MAX_MILLILITERS: i32 = 100_000;
pub const MAX_FUEL_CENTS: i32 = 1_000_000_000;
pub const MAX_SERVICE_CENTS: i32 = 2_000_000_000;

/// Outside of these kilometers per liter, a number was probably written wrong. Nothing is refused for it.
const USUAL_RATE: std::ops::RangeInclusive<f64> = 15.0..=60.0;

/// How soon before a service it is announced.
const SOON_KM: i32 = 300;
const SOON_DAYS: i64 = 7;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Motorcycle {
    pub id: Uuid,
    pub plate: String,
    pub name: String,
    pub odometer: i32,
    pub service_km: Option<i32>,
    pub service_days: Option<i32>,
    pub due: Option<Due>,
    /// Who has it now.
    pub holder: Option<String>,
    pub loan_folio: Option<i32>,
    /// Kilometers per liter in the last 90 days.
    pub rate: Option<f64>,
    pub retired: Option<String>,
}

/// What is left until the next service. Below zero it is late.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Due {
    pub km: Option<i32>,
    pub days: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueState {
    Later,
    Soon,
    Late,
}

impl Due {
    /// Counted from the last maintenance, or from when the motorcycle was registered.
    pub fn of(
        last: (i32, Date),
        every_km: Option<i32>,
        every_days: Option<i32>,
        odometer: i32,
        today: Date,
    ) -> Option<Self> {
        let km = every_km.map(|every| last.0 + every - odometer);
        let days = every_days.map(|every| (last.1 + Duration::days(every.into()) - today).whole_days());
        (km.is_some() || days.is_some()).then_some(Self { km, days })
    }

    pub fn state(self) -> DueState {
        let (km, days) = (self.km.unwrap_or(i32::MAX), self.days.unwrap_or(i64::MAX));
        if km < 0 || days < 0 {
            DueState::Late
        } else if km <= SOON_KM || days <= SOON_DAYS {
            DueState::Soon
        } else {
            DueState::Later
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewMotorcycle {
    pub center_id: Uuid,
    pub plate: String,
    pub name: String,
    pub odometer: i32,
    pub service_km: Option<i32>,
    pub service_days: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotorcycleChange {
    pub plate: String,
    pub name: String,
    pub service_km: Option<i32>,
    pub service_days: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotorcyclePage {
    pub motorcycle: Motorcycle,
    /// Newest first, like the others.
    pub loans: Vec<Loan>,
    pub services: Vec<Service>,
    pub fuel: Vec<FuelLoad>,
    /// Who can sign for it.
    pub people: Vec<(Uuid, String)>,
}

/// What the motorcycles of a center loaded in one month.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FuelMonth {
    /// Newest first.
    pub loads: Vec<FuelLoad>,
    /// Milliliters of each of the last twelve months, oldest first, with the first day of the month.
    pub trend: Vec<(Date, i64)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Loan {
    pub folio: i32,
    pub plate: String,
    pub motorcycle_name: String,
    pub person_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub given_at: OffsetDateTime,
    pub given_by: String,
    pub given_odometer: i32,
    pub given_note: Option<String>,
    pub terms: String,
    pub returned: Option<Returned>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Returned {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub by: String,
    pub odometer: i32,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Lend {
    pub person_id: Uuid,
    pub odometer: i32,
    /// How it is handed over.
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GiveBack {
    pub odometer: i32,
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    /// Starts the count to the next one.
    Maintenance,
    Repair,
}

impl ServiceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Maintenance => "maintenance",
            Self::Repair => "repair",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Service {
    pub id: Uuid,
    pub kind: ServiceKind,
    pub done_on: Date,
    pub odometer: i32,
    pub cost_cents: Option<i32>,
    pub note: String,
    pub person_name: String,
    pub void_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewService {
    pub kind: ServiceKind,
    pub done_on: Date,
    pub odometer: i32,
    pub cost_cents: Option<i32>,
    pub note: String,
}

/// What someone writes at the gas station.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fuel {
    pub milliliters: i32,
    pub cost_cents: i32,
    pub odometer: i32,
    pub is_full: bool,
}

impl Fuel {
    pub fn check(&self) -> Result<(), &'static str> {
        if !(1..=MAX_MILLILITERS).contains(&self.milliliters) {
            Err("invalid_liters")
        } else if !(0..=MAX_FUEL_CENTS).contains(&self.cost_cents) {
            Err("invalid_amount")
        } else {
            check_odometer(self.odometer)
        }
    }
}

pub fn check_odometer(value: i32) -> Result<(), &'static str> {
    if (0..=MAX_ODOMETER).contains(&value) { Ok(()) } else { Err("invalid_odometer") }
}

/// Reads `12.5` as 12500 thousandths or 1250 hundredths, without rounding what the person wrote.
/// Some keyboards only have a comma for it.
pub fn decimal(text: &str, digits: usize) -> Option<i32> {
    let text = text.trim();
    let (whole, part) = text.split_once(['.', ',']).unwrap_or((text, ""));
    let is_number = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || part.len() > digits || !is_number(whole) || !is_number(part) {
        return None;
    }
    format!("{whole}{part:0<digits$}").parse().ok()
}

/// Made without signal and sent later.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FuelRecord {
    pub id: Uuid,
    pub motorcycle_id: Uuid,
    #[serde(flatten)]
    pub fuel: Fuel,
    #[serde(with = "time::serde::rfc3339")]
    pub device_time: OffsetDateTime,
}

/// The motorcycle this person signed for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldMotorcycle {
    pub id: Uuid,
    pub plate: String,
    pub name: String,
    pub odometer: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FuelLoad {
    pub id: Uuid,
    pub motorcycle_id: Uuid,
    pub plate: String,
    pub person_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    #[serde(flatten)]
    pub fuel: Fuel,
    pub void_reason: Option<String>,
    /// Kilometers since the last full tank, and the milliliters they took. Only known when this tank is full too.
    pub trip: Option<(i32, i32)>,
    pub doubt: Option<Doubt>,
}

/// A number that was probably written wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Doubt {
    /// Lower than the one before.
    Odometer,
    /// Too many or too few kilometers for that fuel.
    Rate,
}

pub fn rate((km, milliliters): (i32, i32)) -> f64 {
    f64::from(km) * 1000.0 / f64::from(milliliters.max(1))
}

/// Finds the trips of one motorcycle. The loads come oldest first.
pub fn find_trips(loads: &mut [FuelLoad]) {
    let mut last_odometer = None::<i32>;
    // The odometer of the last full tank, and what was loaded after it.
    let mut since = None::<(i32, i32)>;
    for load in loads.iter_mut().filter(|load| load.void_reason.is_none()) {
        let Fuel { milliliters, odometer, is_full, .. } = load.fuel;
        if last_odometer.is_some_and(|last| odometer <= last) {
            load.doubt = Some(Doubt::Odometer);
            since = None;
        }
        last_odometer = Some(odometer);
        since = since.map(|(from, used)| (from, used.saturating_add(milliliters)));
        if is_full {
            load.trip = since.map(|(from, used)| (odometer - from, used));
            if load.trip.is_some_and(|trip| !USUAL_RATE.contains(&rate(trip))) {
                load.doubt = Some(Doubt::Rate);
            }
            since = Some((odometer, 0));
        }
    }
}

/// Of the trips that look right.
pub fn average<'a>(loads: impl IntoIterator<Item = &'a FuelLoad>) -> Option<f64> {
    let trips = loads.into_iter().filter(|l| l.doubt.is_none() && l.void_reason.is_none()).filter_map(|l| l.trip);
    let (km, milliliters) = trips.fold((0, 0), |(a, b), (km, ml)| (a + i64::from(km), b + i64::from(ml)));
    (milliliters > 0).then(|| km as f64 * 1000.0 / milliliters as f64)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use time::macros::date;

    fn loads(list: &[(i32, i32, bool)]) -> Vec<FuelLoad> {
        list.iter()
            .map(|(odometer, milliliters, is_full)| FuelLoad {
                id: Uuid::nil(),
                motorcycle_id: Uuid::nil(),
                plate: String::new(),
                person_name: String::new(),
                at: OffsetDateTime::UNIX_EPOCH,
                fuel: Fuel { milliliters: *milliliters, cost_cents: 0, odometer: *odometer, is_full: *is_full },
                void_reason: None,
                trip: None,
                doubt: None,
            })
            .collect()
    }

    #[test]
    fn a_trip_goes_from_full_tank_to_full_tank() {
        let mut list = loads(&[(1000, 5000, true), (1100, 2000, false), (1200, 3000, true), (1210, 5000, true)]);
        find_trips(&mut list);
        let trips: Vec<_> = list.iter().map(|l| l.trip).collect();
        assert_eq!(trips, [None, None, Some((200, 5000)), Some((10, 5000))]);
        assert_eq!((list[2].doubt, list[3].doubt), (None, Some(Doubt::Rate)));
        // The strange one does not spoil the average.
        assert_eq!(average(&list), Some(40.0));
    }

    #[test]
    fn a_wrong_odometer_starts_again() {
        let mut list = loads(&[(1000, 5000, true), (900, 5000, true), (1100, 5000, true)]);
        list.push(FuelLoad { void_reason: Some("error".into()), ..list[0].clone() });
        find_trips(&mut list);
        assert_eq!((list[1].trip, list[1].doubt), (None, Some(Doubt::Odometer)));
        assert_eq!((list[2].trip, list[3].trip), (Some((200, 5000)), None));
    }

    #[test]
    fn a_service_is_due_by_distance_or_by_date() {
        let due = |odometer, today| Due::of((1000, date!(2027 - 01 - 01)), Some(3000), Some(90), odometer, today);
        let start = due(1000, date!(2027 - 01 - 01)).unwrap();
        assert_eq!((start.km, start.days, start.state()), (Some(3000), Some(90), DueState::Later));
        assert_eq!(due(3700, date!(2027 - 01 - 02)).unwrap().state(), DueState::Soon);
        assert_eq!(due(4001, date!(2027 - 01 - 02)).unwrap().state(), DueState::Late);
        assert_eq!(due(1000, date!(2027 - 04 - 02)).unwrap().state(), DueState::Late);
        assert_eq!(Due::of((0, date!(2027 - 01 - 01)), None, None, 5, date!(2028 - 01 - 01)), None);
    }

    #[test]
    fn decimals_keep_what_was_written() {
        assert_eq!((decimal("12,5", 3), decimal("1,250", 2)), (Some(12_500), None));
        assert_eq!(
            (decimal(" 12.5 ", 3), decimal("200", 2), decimal("0.07", 2)),
            (Some(12_500), Some(20_000), Some(7))
        );
        for bad in ["", ".", ".5", "1.2345", "-1", "1,5,2", "1e3", "99999999999"] {
            assert_eq!(decimal(bad, 3), None, "{bad}");
        }
    }
}
