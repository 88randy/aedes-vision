//! The lab: scan a bag, mark each egg on its photo, save, scan the next one.

mod counting;
mod desk;
mod help;
mod marks;
mod upload;

use aedes_domain::lab::{Bag, BagsLeft, PendingBag};
use leptos::prelude::*;

use crate::parts::Nothing;
use crate::words::t;
use crate::{
    api, dates,
    filters::{Few, Filter, FilterBar, Filters, InCenter, Pages, Period, PersonFilter, QuadrantFilter, Search},
    measures::number,
    parts::{CenterChoice, Remote, Sending, remote, work},
    scan::Scan,
};
use counting::Counting;

#[component]
pub fn Lab() -> impl IntoView {
    let open = RwSignal::new(None::<Bag>);
    let notice = RwSignal::new(String::new());
    let done = Callback::new(move |text: String| {
        notice.set(text);
        open.set(None);
    });
    move || match open.get() {
        Some(bag) => view! { <Counting bag done /> }.into_any(),
        None => view! { <Bags open notice /> }.into_any(),
    }
}

#[component]
fn Bags(open: RwSignal<Option<Bag>>, notice: RwSignal<String>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let code = RwSignal::new(String::new());
    let receive = move |code: String| {
        notice.set(String::new());
        let path = format!("/api/lab/bags/{}/receive", js_sys::encode_uri_component(code.trim()));
        sending.run(async move { api::post::<Bag>(&path, &()).await }, move |bag| open.set(Some(bag)));
    };
    let found = Callback::new(move |typed: String| {
        receive(typed);
        code.set(String::new());
    });
    let left: Remote<BagsLeft> =
        remote(work.state, move || work.center().map(|id| format!("/api/lab/bags/count?center_id={id}")));
    let on_the_way = Filter::new("on_the_way");
    let [text, from, to, eggs, quadrant, person] =
        ["text", "from", "to", "eggs", "quadrant", "person"].map(Filter::new);
    let filters = Filters::new([text, from, to, eggs, quadrant, person]);
    let of = InCenter::new(&[quadrant, person]);
    let is_coming = move || !on_the_way.get().is_empty();
    let bags: Pages<PendingBag> = Pages::new(work, move || {
        let state = if is_coming() { "&on_the_way=true" } else { "" };
        work.center().map(|id| format!("/api/lab/bags?center_id={id}{state}{}", filters.query()))
    });
    let tab = move |coming: bool, name: &'static str, read: fn(BagsLeft) -> i64| {
        view! {
            <button class="chip" aria-pressed=move || (is_coming() == coming).to_string() on:click=move |_| on_the_way.set(if coming { "true" } else { "" })>
                {name} {move || left.value().map(|left| format!(": {}", number(read(left).unsigned_abs() as usize)))}
            </button>
        }
    };
    view! {
        <header class="title"><h1>{t!("Laboratorio")}</h1><div class="actions"><CenterChoice /></div></header>
        <Scan
            label=t!("Escanea la bolsa o escribe su código")
            action=t!("Abrir")
            value=code
            found
            message=sending.message
            busy=sending.busy
            focus=true
        />
        <p role="status">{notice}</p>
        <div class="chips" role="group" aria-label=t!("Mostrar")>
            {tab(false, t!("Por contar"), |left| left.to_count)}
            {tab(true, t!("Por llegar al laboratorio"), |left| left.on_the_way)}
        </div>
        <FilterBar filters>
            <Search filter=text label=t!("Buscar bolsa") placeholder=t!("Bolsa, punto o persona") />
            <Period from to />
            <Few label=t!("En campo vieron") filter=eggs any=t!("Cualquiera") options=[("true", t!("Con huevos")), ("false", t!("Sin huevos"))] />
            <QuadrantFilter of filter=quadrant />
            <PersonFilter of filter=person label=t!("Quién la recolectó") />
        </FilterBar>
        {bags.show(move |bags| {
            if bags.is_empty() {
                let text = match (filters.any(), is_coming()) {
                    (true, _) => t!("Ninguna bolsa coincide."),
                    (false, true) => t!("No hay bolsas en camino."),
                    (false, false) => t!("No hay bolsas por contar."),
                };
                return view! { <Nothing text /> }.into_any();
            }
            // Bags still on their way cannot be opened here: only scanning them proves that they arrived.
            let open = (!is_coming()).then(|| Callback::new(receive));
            let rows = bags.into_iter().map(|bag| view! { <BagRow bag open /> }).collect_view();
            view! { <ul class="rows">{rows}</ul> }.into_any()
        })}
    }
}

#[component]
fn BagRow(bag: PendingBag, open: Option<Callback<String>>) -> impl IntoView {
    let code = bag.code.clone();
    let about = view! {
        <span class="two">
            <span class="code">{bag.code}</span>
            <span class="soft">{bag.point_name} ", " <span class="code">{bag.point_code}</span></span>
        </span>
        <span class="two end-text">
            <span>{t!("Recolectada {}", dates::moment(bag.collected_at))}</span>
            <span class="soft">
                {bag.collected_by} ", " {if bag.has_eggs { t!("vio huevos") } else { t!("no vio huevos") }}
            </span>
        </span>
    };
    match open {
        Some(open) => {
            view! { <li><button class="row" on:click=move |_| open.run(code.clone())>{about}</button></li> }.into_any()
        }
        None => view! { <li class="row">{about}</li> }.into_any(),
    }
}
