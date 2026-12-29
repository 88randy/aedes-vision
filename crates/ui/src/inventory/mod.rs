//! Supplies: what there is, who has it, and everything that moved.

mod carried;
mod codes;
mod lot;
mod moves;
mod moving;
mod stock;
mod supplies;
mod supply;
mod table;
mod voucher;
mod warehouses;

use aedes_domain::inventory::{Expiry, Holder, Lot, MovementKind, Stock, Unit, expiry};
use leptos::prelude::*;
use time::Date;

use crate::words::t;
use crate::{
    dates,
    measures::number,
    parts::{Remote, remote, work},
};

pub use carried::Carried;
pub use codes::QrCodes;
pub use lot::LotPage;
pub use moves::Movements;
pub use moving::Move;
pub use stock::StockPage;
pub use supplies::Supplies;
pub use supply::SupplyPage;
pub use voucher::VoucherPage;
pub use warehouses::Warehouses;

fn load() -> Remote<Stock> {
    let work = work();
    remote(work.state, move || work.center().map(|id| format!("/api/inventory/stock?center_id={id}")))
}

fn unit_name(unit: Unit, many: bool) -> &'static str {
    let (one, several) = match unit {
        Unit::Piece => (t!("pieza"), t!("piezas")),
        Unit::Box => (t!("caja"), t!("cajas")),
        Unit::Package => (t!("paquete"), t!("paquetes")),
        Unit::Liter => (t!("litro"), t!("litros")),
        Unit::Milliliter => (t!("mililitro"), t!("mililitros")),
        Unit::Kilogram => (t!("kilo"), t!("kilos")),
        Unit::Gram => (t!("gramo"), t!("gramos")),
    };
    if many { several } else { one }
}

/// `20 piezas`
pub fn amount(quantity: i64, unit: Unit) -> String {
    format!("{} {}", number(usize::try_from(quantity).unwrap_or(0)), unit_name(unit, quantity != 1))
}

/// `+20 piezas`, with a real minus sign when it leaves.
fn signed(change: i64, unit: Unit) -> String {
    format!("{}{}", if change < 0 { '\u{2212}' } else { '+' }, amount(change.abs(), unit))
}

/// `F-000012`
fn folio(number: i32) -> String {
    format!("F-{number:06}")
}

pub fn kind_name(kind: MovementKind) -> &'static str {
    match kind {
        MovementKind::Entry => t!("Entrada"),
        MovementKind::Transfer => t!("Traslado"),
        MovementKind::HandOut => t!("Entrega"),
        MovementKind::GiveBack => t!("Devolución"),
        MovementKind::Use => t!("Uso"),
        MovementKind::Loss => t!("Pérdida"),
        MovementKind::Count => t!("Ajuste por conteo"),
        MovementKind::Reversal => t!("Corrección"),
    }
}

fn holder_name(holder: Holder) -> String {
    holder.name()
}

/// When a lot expires, with a color only when someone has to do something.
#[component]
fn Expires(on: Option<Date>, today: Date) -> impl IntoView {
    let date = on?;
    Some(match expiry(on, today) {
        Expiry::Expired => view! { <span class="badge bad">{t!("Venció el {}", dates::full(date))}</span> }.into_any(),
        Expiry::Soon => {
            let text = match (date - today).whole_days() {
                0 => t!("Vence hoy").to_owned(),
                1 => t!("Vence mañana").to_owned(),
                days => t!("Vence en {days} días"),
            };
            view! { <span class="badge warn">{text}</span> }.into_any()
        }
        Expiry::Fine => view! { <span class="soft">{t!("Vence el {}", dates::full(date))}</span> }.into_any(),
    })
}

/// `L-000001, lote A-77 del fabricante`
fn lot_name(lot: &Lot) -> String {
    match &lot.maker_code {
        Some(maker) => t!("Lote {maker} del fabricante"),
        None => String::new(),
    }
}

fn read_number(value: RwSignal<String>) -> i32 {
    value.get_untracked().trim().parse().unwrap_or(0)
}
