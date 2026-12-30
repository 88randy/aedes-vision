//! Motorcycles: who has each one, the paper they sign, services and fuel.

use aedes_domain::{
    motorcycles::{
        Doubt, Due, DueState, Fuel, FuelLoad, FuelMonth, GiveBack, Lend, Loan, Motorcycle, MotorcycleChange,
        MotorcyclePage, NewMotorcycle, NewService, Service, ServiceKind, average, decimal, rate,
    },
    signatures::Paper,
};
use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_params_map};
use time::{Date, Duration};
use uuid::Uuid;

use crate::document::{Document, PrintButton};
use crate::picker::{Choice, Picker};
use crate::trail::name_page;
use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, InCenter, PersonFilter, Search},
    incidents::LongText,
    measures::{count, economy, fuel, fuel_amount, fuel_read, fuel_unit, money, road, road_read, road_written},
    parts::{
        CenterChoice, Check, Form, Nothing, Panel, Remote, Sending, Shape, Stepper, TextField, WithReason, matches,
        remote, work,
    },
    region::is_imperial,
    results::Bars,
    signatures::{Signers, ToSign},
};

/// What is closest to happen, by distance or by date.
fn due_text(due: Due) -> String {
    let part = |left: i64, what: String| if left < 0 { t!("hace {what}") } else { t!("en {what}") };
    let days = |d: i64| count(usize::try_from(d.unsigned_abs()).unwrap_or(0), t!("día"), t!("días"));
    let by_km = due.km.map(|left| part(left.into(), road(left.abs())));
    let by_days = due.days.map(|left| if left == 0 { t!("hoy").to_owned() } else { part(left, days(left)) });
    match (by_km, by_days) {
        (Some(km), Some(_)) if due.km < Some(0) && due.days >= Some(0) => km,
        (Some(_), Some(days)) if due.days < Some(0) && due.km >= Some(0) => days,
        (Some(km), Some(days)) => t!("{km} o {days}"),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => String::new(),
    }
}

#[component]
fn DueCell(due: Option<Due>) -> impl IntoView {
    due.map(|due| {
        let badge = match due.state() {
            DueState::Late => Some(view! { <span class="badge bad">{t!("Vencido")}</span> }),
            DueState::Soon => Some(view! { <span class="badge warn">{t!("Ya casi toca")}</span> }),
            DueState::Later => None,
        };
        view! { <span class="two"><span>{due_text(due)}</span>{badge}</span> }
    })
}

#[component]
pub fn Motorcycles() -> impl IntoView {
    let work = work();
    let list: Remote<Vec<Motorcycle>> =
        remote(work.state, move || work.center().map(|id| format!("/api/motorcycles?center_id={id}")));
    let adding = RwSignal::new(false);
    let [text, state, service] = ["text", "state", "service"].map(Filter::new);
    let filters = Filters::new([text, state, service]);
    view! {
        <header class="title">
            <h1>{t!("Motos")}</h1>
            <div class="actions">
                <CenterChoice />
                <button class="primary" on:click=move |_| adding.set(true)>{t!("Agregar moto")}</button>
            </div>
        </header>
        <ToSign papers=&[Paper::Loan, Paper::Return] />
        {list.show_after(Shape::Table, move |list| {
            if list.is_empty() {
                return view! { <Nothing text=t!("Agrega la primera moto para entregarla, llevar sus servicios y su gasolina.") /> }.into_any();
            }
            let list = StoredValue::new(list);
            let rows = move || {
                let (search, state, service) = (text.get(), state.get(), service.get());
                let has = |m: &Motorcycle| {
                    let is_there = match state.as_str() {
                        "lent" => m.holder.is_some(),
                        "free" => m.holder.is_none() && m.retired.is_none(),
                        "retired" => m.retired.is_some(),
                        _ => true,
                    };
                    let is_due = match service.as_str() {
                        "late" => m.due.is_some_and(|due| due.state() == DueState::Late),
                        "soon" => m.due.is_some_and(|due| due.state() == DueState::Soon),
                        _ => true,
                    };
                    let holder = m.holder.as_deref().unwrap_or_default();
                    is_there && is_due && (matches(&search, &m.plate, &m.name) || matches(&search, holder, ""))
                };
                list.with_value(|list| list.iter().filter(|m| has(m)).cloned().collect::<Vec<_>>())
            };
            let table = move || {
                let rows = rows();
                if rows.is_empty() {
                    return view! { <Nothing text=t!("Ninguna moto coincide.") /> }.into_any();
                }
                let rows = rows.into_iter().map(|motorcycle| view! { <Row motorcycle /> }).collect_view();
                view! {
                <div class="table-box">
                    <table class="ledger opens">
                        <thead>
                            <tr>
                                <th scope="col">{t!("Moto")}</th>
                                <th scope="col">{t!("La tiene")}</th>
                                <th scope="col">{t!("Próximo servicio")}</th>
                                <th scope="col" class="figures">{odometer_label(false)}</th>
                                <th scope="col" class="figures">{t!("Rendimiento")}</th>
                            </tr>
                        </thead>
                        <tbody>{rows}</tbody>
                    </table>
                </div>
                }
                    .into_any()
            };
            view! {
                <FilterBar filters>
                    <Search filter=text label=t!("Buscar moto") placeholder=t!("Buscar por placa, moto o persona") />
                    <Few label=t!("Estado") filter=state any=t!("Todas") options=[("free", t!("Disponible")), ("lent", t!("Entregada")), ("retired", t!("Dada de baja"))] />
                    <Few label=t!("Servicio") filter=service any=t!("Cualquiera") options=[("late", t!("Vencido")), ("soon", t!("Ya casi toca"))] />
                </FilterBar>
                {table}
            }
                .into_any()
        })}
        <Show when=move || adding.get()>
            <NewOne close=Callback::new(move |()| adding.set(false)) />
        </Show>
    }
}

#[component]
fn Row(motorcycle: Motorcycle) -> impl IntoView {
    let is_retired = motorcycle.retired.is_some();
    view! {
        <tr class:undone=is_retired>
            <td data-label=t!("Moto")>
                <span class="two">
                    <a class="code open" href=format!("/motos/{}", motorcycle.id)>{motorcycle.plate}</a>
                    <span class="soft">{motorcycle.name}</span>
                </span>
            </td>
            <td data-label=t!("La tiene")>
                {match motorcycle.holder {
                    Some(name) => name.into_any(),
                    None if is_retired => view! { <span class="badge">{t!("Dada de baja")}</span> }.into_any(),
                    None => view! { <span class="soft">{t!("Disponible")}</span> }.into_any(),
                }}
            </td>
            <td data-label=t!("Próximo servicio")><DueCell due=motorcycle.due /></td>
            <td data-label=odometer_label(false) class="figures">{road(motorcycle.odometer)}</td>
            <td data-label=t!("Rendimiento") class="figures">
                {match motorcycle.rate {
                    Some(_) => motorcycle.rate.map_or(t!("Sin datos").to_owned(), economy).into_any(),
                    None => view! { <span class="soft">{t!("Sin datos")}</span> }.into_any(),
                }}
            </td>
        </tr>
    }
}

/// Nothing when empty. What is not a number becomes one the server refuses.
fn optional(value: RwSignal<String>) -> Option<i32> {
    let value = value.get_untracked();
    let value = value.trim();
    (!value.is_empty()).then(|| value.parse().unwrap_or(-1))
}

/// Written in kilometers or miles.
fn optional_road(value: RwSignal<String>) -> Option<i32> {
    optional(value).map(road_read)
}

fn required_road(value: RwSignal<String>) -> i32 {
    optional_road(value).unwrap_or(-1)
}

fn written(value: Option<i32>) -> RwSignal<String> {
    RwSignal::new(value.map(|v| v.to_string()).unwrap_or_default())
}

#[component]
fn NewOne(close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let (plate, name, odometer) =
        (RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(String::new()));
    let (service_km, service_days) = (written(None), written(None));
    let navigate = use_navigate();
    let submit = move || {
        let Some(center_id) = work.center() else { return };
        let body = NewMotorcycle {
            center_id,
            plate: plate.get_untracked(),
            name: name.get_untracked(),
            odometer: required_road(odometer),
            service_km: optional_road(service_km),
            service_days: optional(service_days),
        };
        let navigate = navigate.clone();
        sending.run(async move { api::post::<Uuid>("/api/motorcycles", &body).await }, move |id| {
            navigate(&format!("/motos/{id}"), Default::default());
            tell(t!("Moto agregada"));
        });
    };
    view! {
        <Panel title=t!("Agregar moto") close>
            <Form sending action=t!("Agregar moto") submit>
                <TextField label=t!("Placa") value=plate />
                <TextField label=t!("Marca y modelo") value=name />
                <TextField label=odometer_label(true) value=odometer kind="number" />
                <Plan service_km service_days />
            </Form>
        </Panel>
    }
}

fn odometer_label(is_current: bool) -> &'static str {
    match (is_imperial(), is_current) {
        (false, false) => t!("Kilometraje"),
        (false, true) => t!("Kilometraje actual"),
        (true, false) => t!("Millaje"),
        (true, true) => t!("Millaje actual"),
    }
}

/// Every how many kilometers or days a service is due.
#[component]
fn Plan(service_km: RwSignal<String>, service_days: RwSignal<String>) -> impl IntoView {
    view! {
        <p class="soft">{t!("Servicio de mantenimiento, lo que ocurra primero:")}</p>
        <div class="pair">
            <TextField label=if is_imperial() { t!("Cada cuántas millas") } else { t!("Cada cuántos km") } value=service_km kind="number" optional=true />
            <TextField label=t!("Cada cuántos días") value=service_days kind="number" optional=true />
        </div>
    }
}

/// The panel that is open over the page of one motorcycle.
#[derive(Clone, PartialEq)]
enum Open {
    Change,
    Retire,
    Lend,
    Return,
    Service,
    Fuel,
    /// The path and what is voided.
    Void(String, &'static str),
}

#[component]
pub fn MotorcycleDetail() -> impl IntoView {
    let params = use_params_map();
    let id = Memo::new(move |_| params.read().get("id").and_then(|id| id.parse::<Uuid>().ok()).unwrap_or_default());
    let page: Remote<MotorcyclePage> = remote(work().state, move || Some(format!("/api/motorcycles/{}", id.get())));
    let open = RwSignal::new(None::<Open>);
    let done = Callback::new(move |()| page.reload());
    let close = Callback::new(move |()| open.set(None));
    view! {
        {page.show_after(Shape::Text, move |page| view! { <Detail page open /> })}
        {move || {
            let asked = open.get()?;
            let page = page.for_form()?;
            let motorcycle = page.motorcycle;
            let path = format!("/api/motorcycles/{}", motorcycle.id);
            Some(match asked {
                Open::Change => view! { <Change motorcycle path done close /> }.into_any(),
                Open::Retire => view! {
                    <WithReason
                        title=t!("Dar de baja")
                        told=t!("Moto dada de baja")
                        text=t!("Ya no se podrá entregar. Su historial se conserva.")
                        path=format!("{path}/retire")
                        done
                        close
                    />
                }
                .into_any(),
                Open::Lend => view! { <LendForm motorcycle people=page.people path close /> }.into_any(),
                Open::Return => view! { <ReturnForm motorcycle path close /> }.into_any(),
                Open::Service => view! { <ServiceForm motorcycle path done close /> }.into_any(),
                Open::Fuel => view! { <FuelForm motorcycle path done close /> }.into_any(),
                Open::Void(path, title) => view! {
                    <WithReason title told=t!("Registro anulado") text=t!("Deja de contar y se conserva tachado.") path done close />
                }
                .into_any(),
            })
        }}
    }
}

#[component]
fn Detail(page: MotorcyclePage, open: RwSignal<Option<Open>>) -> impl IntoView {
    let MotorcyclePage { motorcycle, loans, services, fuel, .. } = page;
    let is_used = motorcycle.retired.is_none();
    let is_lent = motorcycle.holder.is_some();
    let ask = move |what: Open| move |_| open.set(Some(what.clone()));
    let holder = match (&motorcycle.holder, motorcycle.loan_folio) {
        (Some(name), Some(folio)) => {
            view! { <span class="two"><strong>{name.clone()}</strong><a href=format!("/motos/carta/{folio}")>{t!("Ver carta responsiva")}</a></span> }
                .into_any()
        }
        _ if is_used => view! { <strong>{t!("Disponible")}</strong> }.into_any(),
        _ => view! { <strong>{t!("Dada de baja")}</strong> }.into_any(),
    };
    name_page(motorcycle.name.clone());
    let actions = is_used.then(|| {
        view! {
            <div class="actions">
                {(!is_lent)
                    .then(|| view! { <button class="quiet" on:click=ask(Open::Retire)>{t!("Dar de baja")}</button> })}
                <button class="quiet" on:click=ask(Open::Change)>{t!("Editar")}</button>
                {if is_lent {
                    view! { <button class="primary" on:click=ask(Open::Return)>{t!("Recibir de vuelta")}</button> }.into_any()
                } else {
                    view! { <button class="primary" on:click=ask(Open::Lend)>{t!("Entregar moto")}</button> }.into_any()
                }}
            </div>
        }
    });
    view! {
        <header class="title">
            <div class="two">
                <h1>{motorcycle.name}</h1>
                <span class="chips">
                    <span class="code soft">{motorcycle.plate}</span>
                    {motorcycle.retired.map(|why| view! { <span class="soft">{t!("Dada de baja: {why}")}</span> })}
                </span>
            </div>
            {actions}
        </header>
        <dl class="figures">
            <div class="figure"><dt>{t!("La tiene")}</dt><dd>{holder}</dd></div>
            <div class="figure"><dt>{odometer_label(false)}</dt><dd><strong>{road(motorcycle.odometer)}</strong></dd></div>
            <div class="figure">
                <dt>{t!("Próximo servicio")}</dt>
                <dd>
                    {match motorcycle.due {
                        Some(due) => view! { <DueCell due=Some(due) /> }.into_any(),
                        None => view! { <span class="soft">{t!("Sin programar")}</span> }.into_any(),
                    }}
                </dd>
            </div>
            <div class="figure"><dt>{t!("Rendimiento, 90 días")}</dt><dd><strong>{motorcycle.rate.map_or(t!("Sin datos").to_owned(), economy)}</strong></dd></div>
        </dl>
        <section class="stack">
            <header class="title">
                <h2>{t!("Servicios")}</h2>
                {is_used.then(|| view! { <button class="secondary" on:click=ask(Open::Service)>{t!("Registrar servicio")}</button> })}
            </header>
            <Services services open />
        </section>
        <section class="stack">
            <header class="title">
                <h2>{t!("Gasolina")}</h2>
                {is_used.then(|| view! { <button class="secondary" on:click=ask(Open::Fuel)>{t!("Registrar gasolina")}</button> })}
            </header>
            {if fuel.is_empty() {
                view! { <p class="soft">{t!("Quien tenga la moto registra sus cargas desde el teléfono.")}</p> }.into_any()
            } else {
                view! { <FuelTable loads=fuel open with_plate=false /> }.into_any()
            }}
        </section>
        <section class="stack">
            <h2>{t!("Entregas")}</h2>
            <Loans loans />
        </section>
    }
}

#[component]
fn Services(services: Vec<Service>, open: RwSignal<Option<Open>>) -> impl IntoView {
    if services.is_empty() {
        return view! { <Nothing text=t!("Todavía no hay servicios.") /> }.into_any();
    }
    let rows = services
        .into_iter()
        .map(|service| {
            let is_void = service.void_reason.is_some();
            let path = format!("/api/motorcycle-services/{}/void", service.id);
            let kind = match service.kind {
                ServiceKind::Maintenance => t!("Mantenimiento"),
                ServiceKind::Repair => t!("Reparación"),
            };
            view! {
                <tr class:undone=is_void>
                    <td data-label=t!("Día")>{dates::full(service.done_on)}</td>
                    <td data-label=t!("Servicio")>
                        <span class="two"><strong>{kind}</strong><span class="said">{service.note}</span></span>
                    </td>
                    <td data-label=t!("Registró")>
                        <span class="two">
                            <span>{service.person_name}</span>
                            {service.void_reason.map(|why| view! { <span class="soft">{t!("Anulado: {why}")}</span> })}
                        </span>
                    </td>
                    <td data-label=odometer_label(false) class="figures">{road(service.odometer)}</td>
                    <td data-label=t!("Costo") class="figures what">
                        {service.cost_cents.map_or("–".to_owned(), |cents| money(cents.into()))}
                    </td>
                    <td>
                        {(!is_void)
                            .then(|| {
                                view! {
                                    <button
                                        class="quiet"
                                        on:click=move |_| open.set(Some(Open::Void(path.clone(), t!("Anular servicio"))))
                                    >
                                        {t!("Anular")}
                                    </button>
                                }
                            })}
                    </td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">{t!("Día")}</th>
                        <th scope="col">{t!("Servicio")}</th>
                        <th scope="col">{t!("Registró")}</th>
                        <th scope="col" class="figures">{odometer_label(false)}</th>
                        <th scope="col" class="figures">{t!("Costo")}</th>
                        <th scope="col"><span class="hidden">{t!("Acciones")}</span></th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
    .into_any()
}

#[component]
fn FuelTable(loads: Vec<FuelLoad>, open: RwSignal<Option<Open>>, with_plate: bool) -> impl IntoView {
    let rows = loads
        .into_iter()
        .map(|load| {
            let is_void = load.void_reason.is_some();
            let path = format!("/api/fuel/{}/void", load.id);
            let doubt = load.doubt.map(|doubt| match doubt {
                Doubt::Odometer => t!("Kilometraje menor al anterior"),
                Doubt::Rate => t!("Rendimiento poco común"),
            });
            view! {
                <tr class:undone=is_void>
                    <td data-label=t!("Día")>{dates::moment(load.at)}</td>
                    {with_plate
                        .then(|| {
                            view! {
                                <td data-label=t!("Moto")>
                                    <a class="code" href=format!("/motos/{}", load.motorcycle_id)>{load.plate}</a>
                                </td>
                            }
                        })}
                    <td data-label=t!("Registró")>
                        <span class="two">
                            <span>{load.person_name}</span>
                            {load.void_reason.map(|why| view! { <span class="soft">{t!("Anulada: {why}")}</span> })}
                        </span>
                    </td>
                    <td data-label=odometer_label(false) class="figures">{road(load.fuel.odometer)}</td>
                    <td data-label=fuel_unit() class="figures what">
                        <span class="two">
                            <span>{fuel(load.fuel.milliliters.into())}</span>
                            {(!load.fuel.is_full).then(|| view! { <span class="soft">{t!("Tanque sin llenar")}</span> })}
                        </span>
                    </td>
                    <td data-label=t!("Importe") class="figures what">{money(load.fuel.cost_cents.into())}</td>
                    <td data-label=t!("Rendimiento") class="figures">
                        <span class="two">
                            <span>{load.trip.map_or("–".to_owned(), |trip| economy(rate(trip)))}</span>
                            {doubt.map(|text| view! { <span class="badge warn">{text}</span> })}
                        </span>
                    </td>
                    <td>
                        {(!is_void)
                            .then(|| {
                                view! {
                                    <button
                                        class="quiet"
                                        on:click=move |_| open.set(Some(Open::Void(path.clone(), t!("Anular carga"))))
                                    >
                                        {t!("Anular")}
                                    </button>
                                }
                            })}
                    </td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">{t!("Día")}</th>
                        {with_plate.then(|| view! { <th scope="col">{t!("Moto")}</th> })}
                        <th scope="col">{t!("Registró")}</th>
                        <th scope="col" class="figures">{odometer_label(false)}</th>
                        <th scope="col" class="figures">{fuel_unit()}</th>
                        <th scope="col" class="figures">{t!("Importe")}</th>
                        <th scope="col" class="figures">{t!("Rendimiento")}</th>
                        <th scope="col"><span class="hidden">{t!("Acciones")}</span></th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

#[component]
fn Loans(loans: Vec<Loan>) -> impl IntoView {
    if loans.is_empty() {
        return view! { <Nothing text=t!("Todavía no se ha entregado.") /> }.into_any();
    }
    let rows = loans
        .into_iter()
        .map(|loan| {
            let used = loan.returned.as_ref().map(|r| road(r.odometer - loan.given_odometer));
            view! {
                <tr>
                    <td data-label=t!("Carta")><a class="code" href=format!("/motos/carta/{}", loan.folio)>{folio(loan.folio)}</a></td>
                    <td data-label=t!("Persona")>{loan.person_name}</td>
                    <td data-label=t!("Entrega")>{dates::moment(loan.given_at)}</td>
                    <td data-label=t!("Devolución")>
                        {loan.returned.map_or(t!("La tiene").to_owned(), |r| dates::moment(r.at))}
                    </td>
                    <td data-label=t!("Recorrió") class="figures">{used.unwrap_or("–".to_owned())}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">{t!("Carta")}</th>
                        <th scope="col">{t!("Persona")}</th>
                        <th scope="col">{t!("Entrega")}</th>
                        <th scope="col">{t!("Devolución")}</th>
                        <th scope="col" class="figures">{t!("Recorrió")}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
    .into_any()
}

fn folio(number: i32) -> String {
    format!("R-{number:06}")
}

/// Sends a form of the motorcycle, and then shows the page again.
fn send<T: serde::Serialize + 'static>(
    sending: Sending,
    path: String,
    body: T,
    done: Callback<()>,
    close: Callback<()>,
    told: &'static str,
) {
    sending.run(async move { api::post::<()>(&path, &body).await }, move |()| {
        done.run(());
        close.run(());
        tell(told);
    });
}

#[component]
fn Change(motorcycle: Motorcycle, path: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let (plate, name) = (RwSignal::new(motorcycle.plate), RwSignal::new(motorcycle.name));
    let (service_km, service_days) =
        (written(motorcycle.service_km.map(road_written)), written(motorcycle.service_days));
    let submit = move || {
        let body = MotorcycleChange {
            plate: plate.get_untracked(),
            name: name.get_untracked(),
            service_km: optional_road(service_km),
            service_days: optional(service_days),
        };
        send(sending, path.clone(), body, done, close, t!("Cambios guardados"));
    };
    view! {
        <Panel title=t!("Editar moto") close>
            <Form sending action=t!("Guardar") submit>
                <TextField label=t!("Placa") value=plate />
                <TextField label=t!("Marca y modelo") value=name />
                <Plan service_km service_days />
            </Form>
        </Panel>
    }
}

#[component]
fn LendForm(motorcycle: Motorcycle, people: Vec<(Uuid, String)>, path: String, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let person = RwSignal::new(String::new());
    let odometer = written(Some(road_written(motorcycle.odometer)));
    let note = RwSignal::new(String::new());
    let navigate = use_navigate();
    let submit = move || {
        let Ok(person_id) = person.get_untracked().parse::<Uuid>() else { return };
        let body = Lend { person_id, odometer: required_road(odometer), note: note.get_untracked() };
        let (path, navigate) = (format!("{path}/loan"), navigate.clone());
        // Straight to the paper, which is what comes next.
        sending.run(async move { api::post::<i32>(&path, &body).await }, move |folio| {
            navigate(&format!("/motos/carta/{folio}"), Default::default());
            tell(t!("Moto entregada"));
        });
    };
    let choices: Vec<_> = people.into_iter().map(|(id, name)| Choice::new(id, name)).collect();
    view! {
        <Panel title=t!("Entregar moto") close>
            <Form sending action=t!("Entregar moto") submit>
                <Picker
                    label=t!("A quién")
                    choices
                    value=person
                    pick=Callback::new(move |id| person.set(id))
                    empty=t!("Elige a la persona")
                    required=true
                />
                <TextField label=odometer_label(false) value=odometer kind="number" />
                <LongText label=t!("Cómo se entrega (opcional)") value=note optional=true />
            </Form>
        </Panel>
    }
}

#[component]
fn ReturnForm(motorcycle: Motorcycle, path: String, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let odometer = written(Some(road_written(motorcycle.odometer)));
    let note = RwSignal::new(String::new());
    let navigate = use_navigate();
    let folio = motorcycle.loan_folio;
    let submit = move || {
        let body = GiveBack { odometer: required_road(odometer), note: note.get_untracked() };
        let (path, navigate) = (format!("{path}/return"), navigate.clone());
        // The person is still there, so signing comes next.
        sending.run(async move { api::post::<()>(&path, &body).await }, move |()| {
            navigate(&folio.map_or("/motos".to_owned(), |folio| format!("/motos/carta/{folio}")), Default::default());
            tell(t!("Moto recibida"));
        });
    };
    view! {
        <Panel title=t!("Recibir de vuelta") close>
            <Form sending action=t!("Recibir de vuelta") submit>
                <p>{t!("La devuelve {}.", motorcycle.holder.unwrap_or_default())}</p>
                <TextField label=odometer_label(false) value=odometer kind="number" />
                <LongText label=t!("Cómo se recibe (opcional)") value=note optional=true />
            </Form>
        </Panel>
    }
}

#[component]
fn ServiceForm(motorcycle: Motorcycle, path: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let kind = RwSignal::new(ServiceKind::Maintenance);
    let day = RwSignal::new(dates::today().to_string());
    let odometer = written(Some(road_written(motorcycle.odometer)));
    let cost = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let submit = move || {
        let Some(done_on) = dates::parse(&day.get_untracked()) else { return };
        let cost = cost.get_untracked();
        let body = NewService {
            kind: kind.get_untracked(),
            done_on,
            odometer: required_road(odometer),
            cost_cents: (!cost.trim().is_empty()).then(|| decimal(&cost, 2).unwrap_or(-1)),
            note: note.get_untracked(),
        };
        send(sending, format!("{path}/services"), body, done, close, t!("Servicio registrado"));
    };
    view! {
        <Panel title=t!("Registrar servicio") close>
            <Form sending action=t!("Registrar servicio") submit>
                <div class="field">
                    <label for="service-kind">{t!("Tipo")}</label>
                    <select
                        id="service-kind"
                        on:change=move |e| {
                            kind.set(if event_target_value(&e) == "repair" { ServiceKind::Repair } else { ServiceKind::Maintenance });
                        }
                    >
                        <option value="maintenance">{t!("Mantenimiento, cuenta para el próximo")}</option>
                        <option value="repair">{t!("Reparación")}</option>
                    </select>
                </div>
                <TextField label=t!("Día") value=day kind="date" />
                <TextField label=odometer_label(false) value=odometer kind="number" />
                <TextField label=t!("Costo (opcional)") value=cost kind="number" step="0.01" optional=true />
                <LongText label=t!("Qué se hizo") value=note />
            </Form>
        </Panel>
    }
}

/// The same four things on the web and on the phone.
#[derive(Clone, Copy)]
pub struct FuelFields {
    liters: RwSignal<String>,
    cost: RwSignal<String>,
    odometer: RwSignal<String>,
    is_full: RwSignal<bool>,
}

impl FuelFields {
    pub fn new() -> Self {
        let empty = || RwSignal::new(String::new());
        Self { liters: empty(), cost: empty(), odometer: empty(), is_full: RwSignal::new(true) }
    }

    /// What cannot be read becomes something the check refuses.
    pub fn read(self) -> Fuel {
        Fuel {
            milliliters: fuel_read(decimal(&self.liters.get_untracked(), 3).unwrap_or(0)),
            cost_cents: decimal(&self.cost.get_untracked(), 2).unwrap_or(-1),
            odometer: required_road(self.odometer),
            is_full: self.is_full.get_untracked(),
        }
    }

    pub fn is_ready(self) -> bool {
        [self.liters, self.cost, self.odometer].iter().all(|field| !field.get().trim().is_empty())
    }

    pub fn show(self, last_odometer: impl Fn() -> i32 + Send + 'static) -> impl IntoView {
        let is_full = self.is_full;
        view! {
            <div class="pair">
                <TextField label=fuel_unit() value=self.liters kind="number" step="0.001" />
                <TextField label=t!("Importe") value=self.cost kind="number" step="0.01" />
            </div>
            <div class="stack">
                <TextField label=odometer_label(false) value=self.odometer kind="number" />
                <span class="soft">{move || t!("El último fue {}", road(last_odometer()))}</span>
            </div>
            <Check label=t!("Llené el tanque") checked=is_full change=Callback::new(move |v| is_full.set(v)) />
        }
    }
}

#[component]
fn FuelForm(motorcycle: Motorcycle, path: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let fields = FuelFields::new();
    let submit = move || send(sending, format!("{path}/fuel"), fields.read(), done, close, t!("Gasolina registrada"));
    view! {
        <Panel title=t!("Registrar gasolina") close>
            <Form sending action=t!("Registrar gasolina") submit>{fields.show(move || motorcycle.odometer)}</Form>
        </Panel>
    }
}

fn first_of_month(date: Date) -> Date {
    date.replace_day(1).unwrap_or(date)
}

/// What the whole center loaded, month by month.
#[component]
pub fn FuelReport() -> impl IntoView {
    let work = work();
    let start = RwSignal::new(first_of_month(dates::today()));
    let [motorcycle, person, doubts] = ["motorcycle", "person", "doubts"].map(Filter::new);
    let part = Filters::new([motorcycle, person]);
    let of = InCenter::new(&[motorcycle, person]);
    let month: Remote<FuelMonth> = remote(work.state, move || {
        work.center().map(|id| format!("/api/fuel?center_id={id}&on={}{}", start.get(), part.query()))
    });
    let known: Remote<Vec<Motorcycle>> =
        remote(work.state, move || work.center().map(|id| format!("/api/motorcycles?center_id={id}")));
    let motorcycles = Signal::derive(move || {
        let known = known.value().unwrap_or_default();
        known.into_iter().map(|m| Choice { detail: m.name, ..Choice::new(m.id, m.plate) }).collect::<Vec<_>>()
    });
    let open = RwSignal::new(None::<Open>);
    let shift = move |days| start.update(|date| *date = first_of_month(*date + Duration::days(days)));
    view! {
        <header class="title">
            <h1>{t!("Gasolina")}</h1>
            <div class="actions">
                <CenterChoice />
                <Stepper
                    labels=(t!("Mes anterior"), t!("Mes siguiente"))
                    text=Signal::derive(move || dates::whole_month(start.get()))
                    step=move |is_next| shift(if is_next { 31 } else { -1 })
                />
            </div>
        </header>
        <FilterBar filters=Filters::new([motorcycle, person, doubts])>
            <Picker label=t!("Moto") choices=motorcycles value=motorcycle.value() pick=Callback::new(move |id: String| motorcycle.set(id)) empty=t!("Todas") clears=true />
            <PersonFilter of filter=person />
            <Few label=t!("Números") filter=doubts options=[("true", t!("Por comprobar"))] />
        </FilterBar>
        {month.show_after(Shape::Figures, move |month| view! { <Month month start open doubts part /> })}
        {move || {
            let Open::Void(path, title) = open.get()? else { return None };
            Some(
                view! {
                    <WithReason
                        title
                        told=t!("Registro anulado")
                        text=t!("Deja de contar y se conserva tachado.")
                        path
                        done=Callback::new(move |()| month.reload())
                        close=Callback::new(move |()| open.set(None))
                    />
                },
            )
        }}
    }
}

#[component]
fn Month(
    month: FuelMonth,
    start: RwSignal<Date>,
    open: RwSignal<Option<Open>>,
    doubts: Filter,
    part: Filters,
) -> impl IntoView {
    let valid: Vec<&FuelLoad> = month.loads.iter().filter(|l| l.void_reason.is_none()).collect();
    let used: i64 = valid.iter().map(|l| i64::from(l.fuel.milliliters)).sum();
    let spent: i64 = valid.iter().map(|l| i64::from(l.fuel.cost_cents)).sum();
    let figure = |label: &'static str, value: String| {
        view! { <div class="figure"><dt>{label}</dt><dd><strong>{value}</strong></dd></div> }
    };
    let figures = view! {
        <dl class="figures">
            {figure(fuel_unit(), fuel(used))} {figure(t!("Gasto"), money(spent))}
            {figure(t!("Rendimiento"), average(&month.loads).map_or(t!("Sin datos").to_owned(), economy))}
        </dl>
    };
    let has_history = month.trend.iter().any(|(_, used)| *used > 0);
    let has_loads = !month.loads.is_empty();
    let values = month.trend.iter().map(|(first, used)| (*first, Some(fuel_amount(*used)))).collect();
    view! {
        {has_loads.then_some(figures)}
        {has_history.then(|| view! { <Bars title=fuel_unit() unit="" top=None values start by_month=true /> })}
        {if has_loads {
            let loads = StoredValue::new(month.loads);
            (move || {
                let mut loads = loads.get_value();
                loads.retain(|load| doubts.get().is_empty() || load.doubt.is_some());
                if loads.is_empty() {
                    return view! { <Nothing text=t!("Ninguna carga coincide.") /> }.into_any();
                }
                view! { <FuelTable loads open with_plate=true /> }.into_any()
            })
                .into_any()
        } else if part.any() {
            view! { <Nothing text=t!("Ninguna carga coincide.") /> }.into_any()
        } else {
            view! { <Nothing text=t!("No se cargó gasolina este mes.") /> }.into_any()
        }}
    }
}

/// The paper to print and sign.
#[component]
pub fn LoanPaper() -> impl IntoView {
    let work = work();
    let params = use_params_map();
    let loan: Remote<Loan> = remote(work.state, move || {
        let folio: i32 = params.with(|p| p.get("folio"))?.parse().ok()?;
        Some(format!("/api/motorcycle-loans/{folio}"))
    });
    loan.show_after(Shape::Text, move |loan| {
        let day = dates::moment;
        name_page(folio(loan.folio));
        let returned = loan.returned.map(|r| {
            let note = r.note.map(|note| view! { <p class="said">{t!("Cómo se recibió: {note}")}</p> });
            view! {
                <section class="stack">
                    <h2>{t!("Devolución")}</h2>
                    <p>{t!("{} la recibió el {} con {}.", r.by, day(r.at), road(r.odometer))}</p>
                    {note}
                    <Signers paper=Paper::Return folio=loan.folio />
                </section>
            }
        });
        view! {
            <div class="print-bar no-print"><PrintButton text=t!("Imprimir carta") /></div>
            <Document
                title=t!("Carta responsiva de moto")
                folio=folio(loan.folio)
                facts=vec![
                    (t!("Fecha"), day(loan.given_at)),
                    (t!("Moto"), loan.motorcycle_name),
                    (t!("Placa"), loan.plate),
                    (odometer_label(false), road(loan.given_odometer)),
                    (t!("Entregó"), loan.given_by),
                    (t!("Responsable"), loan.person_name),
                ]
            >
                {loan.given_note.map(|note| view! { <p class="said">{t!("Cómo se entregó: {note}")}</p> })}
                <p class="terms">{loan.terms}</p>
                <Signers paper=Paper::Loan folio=loan.folio />
                {returned}
            </Document>
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_service_says_only_what_is_late() {
        let text = |km, days| due_text(Due { km, days });
        assert_eq!(text(Some(500), Some(20)), "en 500 km o en 20 días");
        assert_eq!(text(Some(-120), Some(20)), "hace 120 km");
        assert_eq!(text(Some(500), Some(-1)), "hace 1 día");
        assert_eq!(text(None, Some(0)), "hoy");
    }
}
