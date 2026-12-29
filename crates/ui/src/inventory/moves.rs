//! The ledger: everything that moved, day by day. Mistakes are undone here, never erased.

use aedes_domain::{
    inventory::{Movement, MovementKind},
    results::Reason,
};
use leptos::prelude::*;
use uuid::Uuid;

use super::{kind_name, load, table::MovementTable};
use crate::words::{language, t};
use crate::{
    api,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, InCenter, Pages, Period, PersonFilter, Search},
    parts::{CenterChoice, Form, Nothing, Panel, Sending, TextField, work},
    picker::{Choice, Picker},
};

#[component]
pub fn Movements() -> impl IntoView {
    view! {
        <header class="title">
            <h1>{t!("Movimientos")}</h1>
            <div class="actions"><CenterChoice /></div>
        </header>
        <Ledger />
    }
}

/// What moved in the center, of every supply or of one.
#[component]
pub fn Ledger(
    #[prop(optional_no_strip)] supply: Option<Uuid>,
    #[prop(optional)] changed: Option<Callback<()>>,
) -> impl IntoView {
    let work = work();
    let [text, from, to, kind, warehouse, person] =
        ["text", "from", "to", "kind", "warehouse_id", "person"].map(Filter::new);
    let filters = Filters::new([text, from, to, kind, warehouse, person]);
    let of = InCenter::new(&[warehouse, person]);
    let undoing = RwSignal::new(None::<Uuid>);
    let stock = load();
    let left = move || if warehouse.get().is_empty() { t!("Queda en el centro") } else { t!("Queda en el almacén") };
    let query = move || {
        let supply = supply.map(|id| format!("&supply_id={id}")).unwrap_or_default();
        work.center().map(|id| format!("?center_id={id}{supply}{}", filters.query()))
    };
    let found: Pages<Movement> =
        Pages::new(work, move || query().map(|query| format!("/api/inventory/movements{query}")));
    let kinds = MovementKind::ALL.map(|kind| (kind.as_str(), kind_name(kind)));
    let places = Signal::derive(move || {
        let places = stock.value().map(|stock| stock.warehouses).unwrap_or_default();
        places.into_iter().map(|w| Choice::new(w.id, w.name)).collect::<Vec<_>>()
    });
    view! {
        <FilterBar filters>
            <Search filter=text label=t!("Buscar movimiento") placeholder=t!("Folio, insumo, lote o persona") />
            <Period from to />
            <Few label=t!("Tipo") filter=kind options=kinds />
            <Show when=move || places.with(|places| places.len() > 1)>
                <Picker label=t!("Almacén") choices=places value=warehouse.value() pick=Callback::new(move |id: String| warehouse.set(id)) empty=t!("Todos") clears=true />
            </Show>
            <PersonFilter of filter=person />
            {move || {
                query()
                    .map(|query| {
                        view! {
                            <a class="button" rel="external" download=t!("movimientos.csv") href=format!("/api/inventory/movements.csv{query}&language={}", language().as_str())>
                                {t!("Descargar para Excel")}
                            </a>
                        }
                    })
            }}
        </FilterBar>
        {found
            .show(move |movements| {
                if movements.is_empty() && filters.any() {
                    return view! { <Nothing text=t!("Ningún movimiento coincide.") /> }.into_any();
                }
                view! { <MovementTable movements shelf=true place=left() undo=Callback::new(move |id| undoing.set(Some(id))) /> }.into_any()
            })}
        {move || {
            undoing
                .get()
                .map(|id| {
                    view! {
                        <Undo id done=Callback::new(move |()| {
                            found.reload();
                            if let Some(changed) = changed {
                                changed.run(());
                            }
                        }) close=Callback::new(move |()| undoing.set(None)) />
                    }
                })
        }}
    }
}

#[component]
pub fn Undo(id: Uuid, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let reason = RwSignal::new(String::new());
    let submit = move || {
        let body = Reason { reason: reason.get_untracked() };
        let request = async move { api::post::<()>(&format!("/api/inventory/movements/{id}/reverse"), &body).await };
        sending.run(request, move |()| {
            done.run(());
            close.run(());
            tell(t!("Movimiento deshecho"));
        });
    };
    view! {
        <Panel title=t!("Deshacer movimiento") close>
            <Form sending action=t!("Deshacer movimiento") submit>
                <p>{t!("La cantidad regresa a donde estaba. El movimiento y su corrección se quedan en la lista.")}</p>
                <TextField label=t!("Motivo") value=reason />
            </Form>
        </Panel>
    }
}
