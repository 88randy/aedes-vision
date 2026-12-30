//! What each person took, and closing their day.

use aedes_domain::{
    inventory::{CarriedLot, Carrier, Closing, ClosingLine, Saved},
    signatures::Paper,
};
use leptos::prelude::*;
use leptos_router::{components::A, hooks::use_navigate};
use uuid::Uuid;

use super::{amount, load, read_number, unit_name, warehouses::WarehouseChoice};
use crate::picker::{Choice, Picker};
use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, Search},
    measures::{count, number},
    parts::{CenterChoice, Form, Nothing, Panel, Remote, Sending, TextField, matches, remote, work},
    signatures::ToSign,
};

#[component]
pub fn Carried() -> impl IntoView {
    let work = work();
    let carriers: Remote<Vec<Carrier>> =
        remote(work.state, move || work.center().map(|id| format!("/api/inventory/carried?center_id={id}")));
    let [text, supply, state] = ["text", "supply", "state"].map(Filter::new);
    let filters = Filters::new([text, supply, state]);
    let supplies = Signal::derive(move || {
        let lots = carriers.value().unwrap_or_default().into_iter().flat_map(|carrier| carrier.lots);
        let mut names: Vec<_> = lots.map(|carried| carried.lot.supply_name).collect();
        names.sort_unstable();
        names.dedup();
        names.into_iter().map(|name| Choice::new(&name, name.clone())).collect::<Vec<_>>()
    });
    let closing = RwSignal::new(None::<Carrier>);
    let close = Callback::new(move |()| closing.set(None));
    view! {
        <header class="title">
            <h1>{t!("Entregas")}</h1>
            <div class="actions">
                <CenterChoice />
                <A href="/existencias/registrar/entrega" attr:class="primary">{t!("Entregar insumos")}</A>
            </div>
        </header>
        <ToSign papers=&[Paper::Voucher] />
        {carriers.show(move |carriers| {
            if carriers.is_empty() {
                return view! {
                        <Nothing text=t!("Nadie tiene insumos pendientes. Cuando entregues algo, aquí verás quién lo tiene hasta cerrar su día.") />
                }
                .into_any();
            }
            let carriers = StoredValue::new(carriers);
            let people = move || {
                let (search, supply, state) = (text.get(), supply.get(), state.get());
                let takes = |carrier: &&Carrier| {
                    let is_late = carrier.lots.iter().any(|l| dates::day_of(l.since) < dates::today());
                    matches(&search, &carrier.person_name, "")
                        && (supply.is_empty() || carrier.lots.iter().any(|l| l.lot.supply_name == supply))
                        && (state.is_empty() || is_late == (state == "late"))
                };
                let shown: Vec<_> = carriers.with_value(|all| all.iter().filter(takes).cloned().collect());
                if shown.is_empty() {
                    return view! { <Nothing text=t!("Ninguna persona coincide.") /> }.into_any();
                }
                shown
                .into_iter()
                .map(|carrier| {
                    let since = carrier.lots.iter().map(|l| l.since).min().map(dates::day_of);
                    let late = since.filter(|since| *since < dates::today());
                    let lots = carrier
                        .lots
                        .iter()
                        .map(|CarriedLot { lot, quantity, since, .. }| {
                            view! {
                                <li class="row">
                                    <span class="two">
                                        <span>{lot.supply_name.clone()}</span>
                                        <span class="soft">
                                            <a class="code" href=format!("/existencias/{}", lot.code)>{lot.code.clone()}</a>
                                            {format!(", {}", dates::moment(*since))}
                                        </span>
                                    </span>
                                    <strong class="end">{amount(*quantity, lot.unit)}</strong>
                                </li>
                            }
                        })
                        .collect_view();
                    let chosen = carrier.clone();
                    view! {
                        <section class="card carrier">
                            <header>
                                <h2><a href=format!("/personas/{}", carrier.person_id)>{carrier.person_name.clone()}</a></h2>
                                {late.map(|since| view! { <span class="badge warn">{t!("Sin cerrar desde el {}", dates::day(since))}</span> })}
                                <button class="secondary" on:click=move |_| closing.set(Some(chosen.clone()))>{t!("Cerrar su día")}</button>
                            </header>
                            <ul>{lots}</ul>
                        </section>
                    }
                })
                .collect_view()
                .into_any()
            };
            view! {
                <FilterBar filters>
                    <Search filter=text label=t!("Buscar persona") placeholder=t!("Nombre de la persona") />
                    <Picker label=t!("Insumo") choices=supplies value=supply.value() pick=Callback::new(move |name: String| supply.set(name)) empty=t!("Todos") clears=true />
                    <Few label=t!("Estado") filter=state any=t!("Todas") options=[("late", t!("De días anteriores")), ("today", t!("De hoy"))] />
                </FilterBar>
                <div class="stack">{people}</div>
            }
                .into_any()
        })}
        {move || closing.get().map(|carrier| view! { <CloseDay carrier close /> })}
    }
}

#[derive(Clone, Copy)]
struct Answers {
    lot: Uuid,
    had: i64,
    /// What the visits said when this opened.
    reported: i64,
    returned: RwSignal<String>,
    used: RwSignal<String>,
    lost: RwSignal<String>,
}

impl Answers {
    /// What nobody has explained yet. Negative when the answers add up to more than the person had.
    fn missing(self) -> i64 {
        let read = |value: RwSignal<String>| value.get().trim().parse::<i64>().unwrap_or(0);
        self.had - read(self.returned) - read(self.used) - read(self.lost)
    }
}

#[component]
fn CloseDay(carrier: Carrier, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let id = Uuid::now_v7();
    let navigate = use_navigate();
    let person_id = carrier.person_id;
    let reason = RwSignal::new(String::new());
    let stock = load();
    let warehouse = RwSignal::new(None::<Uuid>);
    let lots: Vec<_> = carrier
        .lots
        .into_iter()
        .map(|CarriedLot { lot, quantity, reported, .. }| {
            let empty = || RwSignal::new(String::new());
            // The phone already said it, at each visit.
            let used = if reported > 0 { reported.to_string() } else { String::new() };
            (
                Answers {
                    lot: lot.id,
                    had: quantity,
                    reported,
                    returned: empty(),
                    used: RwSignal::new(used),
                    lost: empty(),
                },
                lot,
                reported,
            )
        })
        .collect();
    let answers = StoredValue::new(lots.iter().map(|(answers, ..)| *answers).collect::<Vec<_>>());
    let submit = move || {
        let Some(center_id) = work.center() else { return };
        let lines = answers
            .get_value()
            .into_iter()
            .map(|a| ClosingLine {
                lot_id: a.lot,
                returned: read_number(a.returned),
                used: read_number(a.used),
                lost: read_number(a.lost),
                reported: Some(a.reported),
            })
            .collect();
        let body = Closing {
            id,
            center_id,
            warehouse_id: warehouse.get_untracked(),
            person_id,
            lines,
            reason: Some(reason.get_untracked()),
        };
        let navigate = navigate.clone();
        // The person is still there, so signing comes next.
        sending.run(async move { api::post::<Saved>("/api/inventory/closings", &body).await }, move |saved| {
            let after = saved.folio.map_or("/movimientos".to_owned(), |folio| format!("/movimientos/{folio}"));
            navigate(&after, Default::default());
            tell(t!("Día cerrado"));
        });
    };
    let any = move |field: fn(&Answers) -> RwSignal<String>| {
        answers.get_value().iter().any(|a| !matches!(field(a).get().trim(), "" | "0"))
    };
    let lost = move || any(|a| a.lost);
    let returned = move || any(|a| a.returned);
    let rows = lots
        .into_iter()
        .map(|(answers, lot, reported)| {
            let unit = lot.unit;
            let field = |text: &'static str, value: RwSignal<String>| {
                let id = format!("{text}-{}", lot.code);
                view! {
                    <div class="field">
                        <label for=id.clone()>{text}</label>
                        <input id=id type="number" min="0" max=answers.had.to_string() placeholder="0" bind:value=value />
                    </div>
                }
            };
            let balance = move || match answers.missing() {
                0 => view! { <span class="badge good">{t!("Cuadra")}</span> }.into_any(),
                missing if missing > 0 => {
                    let text = t!("{} {} sin explicar", if missing == 1 { t!("Falta") } else { t!("Faltan") }, amount(missing, unit));
                    view! { <span class="badge warn">{text}</span> }.into_any()
                }
                extra => {
                    let text = t!("Sobran {}. Revisa las cantidades", amount(-extra, unit));
                    view! { <span class="badge bad">{text}</span> }.into_any()
                }
            };
            view! {
                <fieldset class="closing">
                    <legend>
                        <strong>{lot.supply_name.clone()}</strong>
                        <span class="soft">
                            <span class="code">{lot.code.clone()}</span>
                            {t!(", se llevó {} {}", number(answers.had as usize), unit_name(unit, answers.had != 1))}
                        </span>
                    </legend>
                    <div class="three">{field(t!("Usó"), answers.used)}{field(t!("Regresó"), answers.returned)}{field(t!("Perdió"), answers.lost)}</div>
                    {(reported > 0)
                        .then(|| view! { <p class="hint">{t!("Sus visitas registraron {} en el teléfono.", amount(reported, unit))}</p> })}
                    <p aria-live="polite">{balance}</p>
                </fieldset>
            }
        })
        .collect_view();
    let pending = move || answers.get_value().iter().filter(|a| a.missing() > 0).count();
    view! {
        <Panel title=t!("Cerrar el día de {}", carrier.person_name) close>
            <Form sending action=t!("Cerrar día") submit>
                {rows}
                <Show when=returned><WarehouseChoice stock chosen=warehouse label=t!("¿Dónde se guarda lo que regresó?") /></Show>
                <Show when=lost><TextField label=t!("¿Qué pasó con lo perdido?") value=reason /></Show>
                <Show when=move || { pending() > 0 }>
                    <p class="hint">
                        {move || t!("Lo que no expliques en {} seguirá a su nombre.", count(pending(), t!("insumo"), t!("insumos")))}
                    </p>
                </Show>
            </Form>
        </Panel>
    }
}
