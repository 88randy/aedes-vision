//! Supplies, the lots they arrive in, and every movement between centers and people.

use serde::{Deserialize, Serialize};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

pub const MAX_QUANTITY: i32 = 1_000_000;
/// Lots in one operation.
pub const MAX_ITEMS: usize = 200;
/// Movements in one answer. A shorter period shows the rest.
pub const MAX_MOVEMENTS: usize = 1000;
/// A lot is about to expire from this many days before.
pub const SOON_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Piece,
    Box,
    Package,
    Liter,
    Milliliter,
    Kilogram,
    Gram,
}

impl Unit {
    pub const ALL: [Self; 7] =
        [Self::Piece, Self::Box, Self::Package, Self::Liter, Self::Milliliter, Self::Kilogram, Self::Gram];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Piece => "piece",
            Self::Box => "box",
            Self::Package => "package",
            Self::Liter => "liter",
            Self::Milliliter => "milliliter",
            Self::Kilogram => "kilogram",
            Self::Gram => "gram",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|unit| unit.as_str() == value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supply {
    pub id: Uuid,
    pub name: String,
    pub unit: Unit,
    /// Each center is warned below this quantity.
    pub min_stock: Option<i32>,
    pub expires: bool,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewSupply {
    pub name: String,
    pub unit: Unit,
    pub min_stock: Option<i32>,
    pub expires: bool,
}

/// The unit and whether it expires stay, because they give meaning to what was already recorded.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupplyChange {
    pub name: String,
    pub min_stock: Option<i32>,
    pub is_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lot {
    pub id: Uuid,
    /// Printed as the QR code of its boxes.
    pub code: String,
    pub supply_id: Uuid,
    pub supply_name: String,
    pub unit: Unit,
    pub maker_code: Option<String>,
    pub expires_on: Option<Date>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Expiry {
    Expired,
    Soon,
    Fine,
}

/// The last day still counts.
pub fn expiry(expires_on: Option<Date>, today: Date) -> Expiry {
    match expires_on {
        Some(date) if date < today => Expiry::Expired,
        Some(date) if date - today <= Duration::days(SOON_DAYS) => Expiry::Soon,
        _ => Expiry::Fine,
    }
}

/// A place inside a center where supplies are kept. Every center has at least one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warehouse {
    pub id: Uuid,
    pub name: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewWarehouse {
    pub center_id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WarehouseChange {
    pub name: String,
    pub is_active: bool,
}

/// A lot of which the center has something, on its shelves or with its people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockLot {
    pub lot: Lot,
    /// In every warehouse of the center.
    pub here: i64,
    pub carried: i64,
    /// The warehouses that have some, and how much.
    pub shelves: Vec<(Uuid, i64)>,
}

impl StockLot {
    /// How much one warehouse has, or all of them.
    pub fn at(&self, warehouse: Option<Uuid>) -> i64 {
        warehouse.map_or(self.here, |id| self.shelves.iter().filter(|(w, _)| *w == id).map(|(_, n)| n).sum())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Destination {
    pub id: Uuid,
    pub name: String,
    /// The active ones.
    pub warehouses: Vec<Warehouse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stock {
    /// In the time zone of the organization.
    pub today: Date,
    pub supplies: Vec<Supply>,
    /// What expires first comes first.
    pub lots: Vec<StockLot>,
    pub warehouses: Vec<Warehouse>,
    /// The other centers of the organization.
    pub destinations: Vec<Destination>,
}

/// What can still be used. What expired only waits to be thrown away.
pub fn usable<'a>(lots: impl IntoIterator<Item = &'a StockLot>, today: Date) -> i64 {
    lots.into_iter().filter(|l| expiry(l.lot.expires_on, today) != Expiry::Expired).map(|l| l.here).sum()
}

/// Whether the center has less than it should.
pub fn is_low(supply: &Supply, usable: i64) -> bool {
    supply.is_active && supply.min_stock.is_some_and(|min| usable < i64::from(min))
}

/// Goods that arrive for the first time. They become a lot with its own code.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewEntry {
    /// Chosen by who sends it, so sending it twice changes nothing.
    pub id: Uuid,
    pub center_id: Uuid,
    /// Needed when the center has several.
    #[serde(default)]
    pub warehouse_id: Option<Uuid>,
    pub supply_id: Uuid,
    pub quantity: i32,
    pub maker_code: Option<String>,
    pub expires_on: Option<Date>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub lot_id: Uuid,
    pub quantity: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Action {
    /// More of a lot that already has a code.
    Add,
    /// To another center, or to another warehouse of the same one.
    Transfer {
        to_center_id: Uuid,
        #[serde(default)]
        to_warehouse_id: Option<Uuid>,
    },
    HandOut {
        person_id: Uuid,
    },
    Use,
    Lose {
        reason: String,
    },
    /// The quantity is what someone counted on the shelf.
    Count {
        reason: String,
    },
}

/// The same thing done to several lots. All of it is saved, or nothing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Operation {
    pub id: Uuid,
    pub center_id: Uuid,
    /// Needed when the center has several.
    #[serde(default)]
    pub warehouse_id: Option<Uuid>,
    pub action: Action,
    pub items: Vec<Item>,
}

/// What happened to the goods a person carried. What is not explained stays with the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosingLine {
    pub lot_id: Uuid,
    pub returned: i32,
    pub used: i32,
    pub lost: i32,
    /// What the visits said when the page was open. If it is another number now, nothing is closed.
    #[serde(default)]
    pub reported: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Closing {
    pub id: Uuid,
    pub center_id: Uuid,
    /// Where what comes back is kept. Needed when the center has several.
    #[serde(default)]
    pub warehouse_id: Option<Uuid>,
    pub person_id: Uuid,
    pub lines: Vec<ClosingLine>,
    /// Needed when something was lost.
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CarriedLot {
    pub lot: Lot,
    pub quantity: i64,
    /// Used in visits, as the phone said, and not in any closing yet.
    pub reported: i64,
    /// When the person last received some.
    pub since: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Carrier {
    pub person_id: Uuid,
    pub person_name: String,
    pub lots: Vec<CarriedLot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MovementKind {
    Entry,
    Transfer,
    HandOut,
    GiveBack,
    Use,
    Loss,
    Count,
    Reversal,
}

impl MovementKind {
    pub const ALL: [Self; 8] = [
        Self::Entry,
        Self::Transfer,
        Self::HandOut,
        Self::GiveBack,
        Self::Use,
        Self::Loss,
        Self::Count,
        Self::Reversal,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Entry => "entry",
            Self::Transfer => "transfer",
            Self::HandOut => "hand_out",
            Self::GiveBack => "give_back",
            Self::Use => "use",
            Self::Loss => "loss",
            Self::Count => "count",
            Self::Reversal => "reversal",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

/// A warehouse of a center, or a person who carries goods of that center.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub center_name: String,
    pub person_name: Option<String>,
    /// Only when the center has several.
    pub warehouse_name: Option<String>,
}

impl Holder {
    /// `Luis Mora`, `Centro Norte` or `Centro Norte, Bodega 2`.
    pub fn name(self) -> String {
        match (self.person_name, self.warehouse_name) {
            (Some(person), _) => person,
            (None, Some(warehouse)) => format!("{}, {warehouse}", self.center_name),
            (None, None) => self.center_name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Movement {
    pub id: Uuid,
    /// Shared by everything done in the same operation.
    pub folio: i32,
    pub at: OffsetDateTime,
    pub kind: MovementKind,
    pub lot_code: String,
    pub supply_name: String,
    pub unit: Unit,
    pub quantity: i32,
    pub from: Option<Holder>,
    pub to: Option<Holder>,
    pub made_by: String,
    pub reason: Option<String>,
    pub is_reversed: bool,
    /// What it did to the shelves on screen: one center or one warehouse. Absent when several centers are on screen.
    pub shelf: Option<ShelfChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfChange {
    /// Zero when a person who carried the goods used or lost them.
    pub change: i64,
    /// What was left of the supply on the shelf, counting every lot.
    pub balance: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Movements {
    /// Newest first.
    pub movements: Vec<Movement>,
    /// The period has more than what fits in one answer.
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub center_id: Uuid,
    pub holder: Holder,
    pub quantity: i64,
}

/// The answer to an operation. Counting what was already right moves nothing, so there is no folio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub folio: Option<i32>,
}

/// Everything known about the code on a box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LotDetail {
    pub lot: Lot,
    pub today: Date,
    pub held: Vec<Held>,
    /// Newest first.
    pub movements: Vec<Movement>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn the_last_day_can_still_be_used() {
        let today = date!(2027 - 01 - 31);
        for (expires_on, expected) in [
            (None, Expiry::Fine),
            (Some(date!(2027 - 01 - 30)), Expiry::Expired),
            (Some(date!(2027 - 01 - 31)), Expiry::Soon),
            (Some(date!(2027 - 03 - 02)), Expiry::Soon),
            (Some(date!(2027 - 03 - 03)), Expiry::Fine),
        ] {
            assert_eq!(expiry(expires_on, today), expected, "{expires_on:?}");
        }
    }

    #[test]
    fn what_expired_does_not_count_as_stock() {
        let supply = Supply {
            id: Uuid::nil(),
            name: "Larvicida".into(),
            unit: Unit::Gram,
            min_stock: Some(10),
            expires: true,
            is_active: true,
        };
        let lot = |here, expires_on| StockLot {
            lot: Lot {
                id: Uuid::nil(),
                code: "L-000001".into(),
                supply_id: Uuid::nil(),
                supply_name: String::new(),
                unit: Unit::Gram,
                maker_code: None,
                expires_on: Some(expires_on),
            },
            here,
            carried: 5,
            shelves: Vec::new(),
        };
        let today = date!(2027 - 01 - 31);
        let lots = [lot(9, date!(2028 - 01 - 01)), lot(50, date!(2027 - 01 - 01))];
        assert_eq!(usable(&lots, today), 9);
        assert!(is_low(&supply, 9) && !is_low(&supply, 10));
        assert!(!is_low(&Supply { min_stock: None, ..supply.clone() }, 0));
        assert!(!is_low(&Supply { is_active: false, ..supply }, 0));
    }

    #[test]
    fn names_of_the_database_and_of_the_api_are_the_same() {
        for unit in Unit::ALL {
            assert_eq!(serde_json::to_value(unit).ok(), Some(unit.as_str().into()));
        }
        for kind in MovementKind::ALL {
            assert_eq!(serde_json::to_value(kind).ok(), Some(kind.as_str().into()));
        }
    }
}
