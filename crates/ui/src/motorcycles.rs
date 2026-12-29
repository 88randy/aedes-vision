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

use crate::{
    State, api, dates,
    feedback::tell,
    incidents::LongText,
    parts::{
        CenterChoice, Check, Form, Panel, Remote, Sending, Shape, TextField, WithReason, count, matches, number,
        remote, work,
    },
    results::{Bars, short},
    signatures::{Signers, ToSign},
};

fn whole(value: impl Into<i64>) -> String {
    let value = value.into();
    let text = number(usize::try_from(value.unsigned_abs()).unwrap_or(0));
    if value < 0 { format!("−{text}") } else { text }
}

pub fn km(value: i32) -> String {
    format!("{} km", whole(value))
}

/// `$1,250.50`
pub fn money(cents: i64) -> String {
    format!("${}.{:02}", whole(cents / 100), cents % 100)
}

/// `5.25 L`
pub fn liters(milliliters: i64) -> String {
    let part = format!("{:03}", milliliters % 1000);
    let part = part.trim_end_matches('0');
    let whole = whole(milliliters / 1000);
    if part.is_empty() { format!("{whole} L") } else { format!("{whole}.{part} L") }
}

fn per_liter(value: Option<f64>) -> String {
    value.map_or("Sin datos".to_owned(), |v| format!("{} km/L", short(v)))
}

/// What is closest to happen, by distance or by date.
fn due_text(due: Due) -> String {
    let part = |left: i64, what: String| if left < 0 { format!("hace {what}") } else { format!("en {what}") };
    let days = |d: i64| count(usize::try_from(d.unsigned_abs()).unwrap_or(0), "día", "días");
    let by_km = due.km.map(|left| part(left.into(), km(left.abs())));
    let by_days = due.days.map(|left| if left == 0 { "hoy".to_owned() } else { part(left, days(left)) });
    match (by_km, by_days) {
        (Some(km), Some(_)) if due.km < Some(0) && due.days >= Some(0) => km,
        (Some(_), Some(days)) if due.days < Some(0) && due.km >= Some(0) => days,
        (Some(km), Some(days)) => format!("{km} o {days}"),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => String::new(),
    }
}

#[component]
fn DueCell(due: Option<Due>) -> impl IntoView {
    due.map(|due| {
        let badge = match due.state() {
            DueState::Late => Some(view! { <span class="badge bad">"Vencido"</span> }),
            DueState::Soon => Some(view! { <span class="badge warn">"Ya casi toca"</span> }),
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
    let search = RwSignal::new(String::new());
    view! {
        <header class="title">
            <h1>"Motos"</h1>
            <div class="actions">
                <CenterChoice />
                <button class="primary" on:click=move |_| adding.set(true)>"Agregar moto"</button>
            </div>
        </header>
        <ToSign papers=&[Paper::Loan, Paper::Return] />
        {list.show_after(Shape::Table, move |list| {
            if list.is_empty() {
                return view! { <p>"Agrega la primera moto para entregarla, llevar sus servicios y su gasolina."</p> }.into_any();
            }
            let list = StoredValue::new(list);
            let rows = move || {
                let search = search.get();
                let has = |m: &Motorcycle| {
                    matches(&search, &m.plate, &m.name) || matches(&search, m.holder.as_deref().unwrap_or_default(), "")
                };
                list.with_value(|list| {
                    list.iter().filter(|m| has(m)).cloned().map(|motorcycle| view! { <Row motorcycle /> }).collect_view()
                })
            };
            view! {
                <input type="search" aria-label="Buscar moto" placeholder="Buscar por placa, moto o persona" bind:value=search />
                <div class="table-box">
                    <table class="ledger opens">
                        <thead>
                            <tr>
                                <th scope="col">"Moto"</th>
                                <th scope="col">"La tiene"</th>
                                <th scope="col">"Próximo servicio"</th>
                                <th scope="col" class="figures">"Kilometraje"</th>
                                <th scope="col" class="figures">"Rendimiento"</th>
                            </tr>
                        </thead>
                        <tbody>{rows}</tbody>
                    </table>
                </div>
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
            <td data-label="Moto">
                <span class="two">
                    <a class="code open" href=format!("/motos/{}", motorcycle.id)>{motorcycle.plate}</a>
                    <span class="soft">{motorcycle.name}</span>
                </span>
            </td>
            <td data-label="La tiene">
                {match motorcycle.holder {
                    Some(name) => name.into_any(),
                    None if is_retired => view! { <span class="badge">"Dada de baja"</span> }.into_any(),
                    None => view! { <span class="soft">"Disponible"</span> }.into_any(),
                }}
            </td>
            <td data-label="Próximo servicio"><DueCell due=motorcycle.due /></td>
            <td data-label="Kilometraje" class="figures">{km(motorcycle.odometer)}</td>
            <td data-label="Rendimiento" class="figures">
                {match motorcycle.rate {
                    Some(_) => per_liter(motorcycle.rate).into_any(),
                    None => view! { <span class="soft">"Sin datos"</span> }.into_any(),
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

fn required(value: RwSignal<String>) -> i32 {
    optional(value).unwrap_or(-1)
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
            odometer: required(odometer),
            service_km: optional(service_km),
            service_days: optional(service_days),
        };
        let navigate = navigate.clone();
        sending.run(async move { api::post::<Uuid>("/api/motorcycles", &body).await }, move |id| {
            navigate(&format!("/motos/{id}"), Default::default());
            tell("Moto agregada");
        });
    };
    view! {
        <Panel title="Agregar moto" close>
            <Form sending action="Agregar moto" submit>
                <TextField label="Placa" value=plate />
                <TextField label="Marca y modelo" value=name />
                <TextField label="Kilometraje actual" value=odometer kind="number" />
                <Plan service_km service_days />
            </Form>
        </Panel>
    }
}

/// Every how many kilometers or days a service is due.
#[component]
fn Plan(service_km: RwSignal<String>, service_days: RwSignal<String>) -> impl IntoView {
    view! {
        <p class="soft">"Servicio de mantenimiento, lo que ocurra primero:"</p>
        <div class="pair">
            <TextField label="Cada cuántos km" value=service_km kind="number" optional=true />
            <TextField label="Cada cuántos días" value=service_days kind="number" optional=true />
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
            let page = page.value()?;
            let motorcycle = page.motorcycle;
            let path = format!("/api/motorcycles/{}", motorcycle.id);
            Some(match asked {
                Open::Change => view! { <Change motorcycle path done close /> }.into_any(),
                Open::Retire => view! {
                    <WithReason
                        title="Dar de baja"
                        told="Moto dada de baja"
                        text="Ya no se podrá entregar. Su historial se conserva."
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
                    <WithReason title told="Registro anulado" text="Deja de contar y se conserva tachado." path done close />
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
            view! { <span class="two"><strong>{name.clone()}</strong><a href=format!("/motos/carta/{folio}")>"Ver carta responsiva"</a></span> }
                .into_any()
        }
        _ if is_used => view! { <strong>"Disponible"</strong> }.into_any(),
        _ => view! { <strong>"Dada de baja"</strong> }.into_any(),
    };
    let actions = is_used.then(|| {
        view! {
            <div class="actions">
                {(!is_lent)
                    .then(|| view! { <button class="quiet" on:click=ask(Open::Retire)>"Dar de baja"</button> })}
                <button class="quiet" on:click=ask(Open::Change)>"Editar"</button>
                {if is_lent {
                    view! { <button class="primary" on:click=ask(Open::Return)>"Recibir de vuelta"</button> }.into_any()
                } else {
                    view! { <button class="primary" on:click=ask(Open::Lend)>"Entregar moto"</button> }.into_any()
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
                    {motorcycle.retired.map(|why| view! { <span class="soft">{format!("Dada de baja: {why}")}</span> })}
                </span>
            </div>
            {actions}
        </header>
        <dl class="figures">
            <div class="figure"><dt>"La tiene"</dt><dd>{holder}</dd></div>
            <div class="figure"><dt>"Kilometraje"</dt><dd><strong>{km(motorcycle.odometer)}</strong></dd></div>
            <div class="figure">
                <dt>"Próximo servicio"</dt>
                <dd>
                    {match motorcycle.due {
                        Some(due) => view! { <DueCell due=Some(due) /> }.into_any(),
                        None => view! { <span class="soft">"Sin programar"</span> }.into_any(),
                    }}
                </dd>
            </div>
            <div class="figure"><dt>"Rendimiento, 90 días"</dt><dd><strong>{per_liter(motorcycle.rate)}</strong></dd></div>
        </dl>
        <section class="stack">
            <header class="title">
                <h2>"Servicios"</h2>
                {is_used.then(|| view! { <button class="secondary" on:click=ask(Open::Service)>"Registrar servicio"</button> })}
            </header>
            <Services services open />
        </section>
        <section class="stack">
            <header class="title">
                <h2>"Gasolina"</h2>
                {is_used.then(|| view! { <button class="secondary" on:click=ask(Open::Fuel)>"Registrar gasolina"</button> })}
            </header>
            {if fuel.is_empty() {
                view! { <p class="soft">"Quien tenga la moto registra sus cargas desde el teléfono."</p> }.into_any()
            } else {
                view! { <FuelTable loads=fuel open with_plate=false /> }.into_any()
            }}
        </section>
        <section class="stack">
            <h2>"Entregas"</h2>
            <Loans loans />
        </section>
    }
}

#[component]
fn Services(services: Vec<Service>, open: RwSignal<Option<Open>>) -> impl IntoView {
    if services.is_empty() {
        return view! { <p class="soft">"Todavía no hay servicios."</p> }.into_any();
    }
    let rows = services
        .into_iter()
        .map(|service| {
            let is_void = service.void_reason.is_some();
            let path = format!("/api/motorcycle-services/{}/void", service.id);
            let kind = match service.kind {
                ServiceKind::Maintenance => "Mantenimiento",
                ServiceKind::Repair => "Reparación",
            };
            view! {
                <tr class:undone=is_void>
                    <td data-label="Día">{dates::full(service.done_on)}</td>
                    <td data-label="Servicio">
                        <span class="two"><strong>{kind}</strong><span class="said">{service.note}</span></span>
                    </td>
                    <td data-label="Registró">
                        <span class="two">
                            <span>{service.person_name}</span>
                            {service.void_reason.map(|why| view! { <span class="soft">{format!("Anulado: {why}")}</span> })}
                        </span>
                    </td>
                    <td data-label="Kilometraje" class="figures">{km(service.odometer)}</td>
                    <td data-label="Costo" class="figures what">
                        {service.cost_cents.map_or("–".to_owned(), |cents| money(cents.into()))}
                    </td>
                    <td>
                        {(!is_void)
                            .then(|| {
                                view! {
                                    <button
                                        class="quiet"
                                        on:click=move |_| open.set(Some(Open::Void(path.clone(), "Anular servicio")))
                                    >
                                        "Anular"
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
                        <th scope="col">"Día"</th>
                        <th scope="col">"Servicio"</th>
                        <th scope="col">"Registró"</th>
                        <th scope="col" class="figures">"Kilometraje"</th>
                        <th scope="col" class="figures">"Costo"</th>
                        <th scope="col"><span class="unseen">"Acciones"</span></th>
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
                Doubt::Odometer => "Kilometraje menor al anterior",
                Doubt::Rate => "Rendimiento poco común",
            });
            view! {
                <tr class:undone=is_void>
                    <td data-label="Día">{dates::moment(load.at)}</td>
                    {with_plate
                        .then(|| {
                            view! {
                                <td data-label="Moto">
                                    <a class="code" href=format!("/motos/{}", load.motorcycle_id)>{load.plate}</a>
                                </td>
                            }
                        })}
                    <td data-label="Registró">
                        <span class="two">
                            <span>{load.person_name}</span>
                            {load.void_reason.map(|why| view! { <span class="soft">{format!("Anulada: {why}")}</span> })}
                        </span>
                    </td>
                    <td data-label="Kilometraje" class="figures">{km(load.fuel.odometer)}</td>
                    <td data-label="Litros" class="figures what">
                        <span class="two">
                            <span>{liters(load.fuel.milliliters.into())}</span>
                            {(!load.fuel.is_full).then(|| view! { <span class="soft">"Tanque sin llenar"</span> })}
                        </span>
                    </td>
                    <td data-label="Importe" class="figures what">{money(load.fuel.cost_cents.into())}</td>
                    <td data-label="Rendimiento" class="figures">
                        <span class="two">
                            <span>{load.trip.map_or("–".to_owned(), |trip| per_liter(Some(rate(trip))))}</span>
                            {doubt.map(|text| view! { <span class="badge warn">{text}</span> })}
                        </span>
                    </td>
                    <td>
                        {(!is_void)
                            .then(|| {
                                view! {
                                    <button
                                        class="quiet"
                                        on:click=move |_| open.set(Some(Open::Void(path.clone(), "Anular carga")))
                                    >
                                        "Anular"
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
                        <th scope="col">"Día"</th>
                        {with_plate.then(|| view! { <th scope="col">"Moto"</th> })}
                        <th scope="col">"Registró"</th>
                        <th scope="col" class="figures">"Kilometraje"</th>
                        <th scope="col" class="figures">"Litros"</th>
                        <th scope="col" class="figures">"Importe"</th>
                        <th scope="col" class="figures">"Rendimiento"</th>
                        <th scope="col"><span class="unseen">"Acciones"</span></th>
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
        return view! { <p class="soft">"Todavía no se ha entregado."</p> }.into_any();
    }
    let rows = loans
        .into_iter()
        .map(|loan| {
            let used = loan.returned.as_ref().map(|r| km(r.odometer - loan.given_odometer));
            view! {
                <tr>
                    <td data-label="Carta"><a class="code" href=format!("/motos/carta/{}", loan.folio)>{folio(loan.folio)}</a></td>
                    <td data-label="Persona">{loan.person_name}</td>
                    <td data-label="Entrega">{dates::full(dates::day_of(loan.given_at))}</td>
                    <td data-label="Devolución">
                        {loan.returned.map_or("La tiene".to_owned(), |r| dates::full(dates::day_of(r.at)))}
                    </td>
                    <td data-label="Recorrió" class="figures">{used.unwrap_or("–".to_owned())}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">"Carta"</th>
                        <th scope="col">"Persona"</th>
                        <th scope="col">"Entrega"</th>
                        <th scope="col">"Devolución"</th>
                        <th scope="col" class="figures">"Recorrió"</th>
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
    let (service_km, service_days) = (written(motorcycle.service_km), written(motorcycle.service_days));
    let submit = move || {
        let body = MotorcycleChange {
            plate: plate.get_untracked(),
            name: name.get_untracked(),
            service_km: optional(service_km),
            service_days: optional(service_days),
        };
        send(sending, path.clone(), body, done, close, "Cambios guardados");
    };
    view! {
        <Panel title="Editar moto" close>
            <Form sending action="Guardar" submit>
                <TextField label="Placa" value=plate />
                <TextField label="Marca y modelo" value=name />
                <Plan service_km service_days />
            </Form>
        </Panel>
    }
}

#[component]
fn LendForm(motorcycle: Motorcycle, people: Vec<(Uuid, String)>, path: String, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let person = RwSignal::new(None::<Uuid>);
    let odometer = written(Some(motorcycle.odometer));
    let note = RwSignal::new(String::new());
    let navigate = use_navigate();
    let submit = move || {
        let Some(person_id) = person.get_untracked() else { return };
        let body = Lend { person_id, odometer: required(odometer), note: note.get_untracked() };
        let (path, navigate) = (format!("{path}/loan"), navigate.clone());
        // Straight to the paper, which is what comes next.
        sending.run(async move { api::post::<i32>(&path, &body).await }, move |folio| {
            navigate(&format!("/motos/carta/{folio}"), Default::default());
            tell("Moto entregada");
        });
    };
    let options =
        people.into_iter().map(|(id, name)| view! { <option value=id.to_string()>{name}</option> }).collect_view();
    view! {
        <Panel title="Entregar moto" close>
            <Form sending action="Entregar moto" submit>
                <div class="field">
                    <label for="rider">"A quién"</label>
                    <select id="rider" required on:change=move |e| person.set(event_target_value(&e).parse().ok())>
                        <option value="">"Elige a la persona"</option>
                        {options}
                    </select>
                </div>
                <TextField label="Kilometraje" value=odometer kind="number" />
                <LongText label="Cómo se entrega (opcional)" value=note optional=true />
            </Form>
        </Panel>
    }
}

#[component]
fn ReturnForm(motorcycle: Motorcycle, path: String, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let odometer = written(Some(motorcycle.odometer));
    let note = RwSignal::new(String::new());
    let navigate = use_navigate();
    let folio = motorcycle.loan_folio;
    let submit = move || {
        let body = GiveBack { odometer: required(odometer), note: note.get_untracked() };
        let (path, navigate) = (format!("{path}/return"), navigate.clone());
        // The person is still there, so signing comes next.
        sending.run(async move { api::post::<()>(&path, &body).await }, move |()| {
            navigate(&folio.map_or("/motos".to_owned(), |folio| format!("/motos/carta/{folio}")), Default::default());
            tell("Moto recibida");
        });
    };
    view! {
        <Panel title="Recibir de vuelta" close>
            <Form sending action="Recibir de vuelta" submit>
                <p>{format!("La devuelve {}.", motorcycle.holder.unwrap_or_default())}</p>
                <TextField label="Kilometraje" value=odometer kind="number" />
                <LongText label="Cómo se recibe (opcional)" value=note optional=true />
            </Form>
        </Panel>
    }
}

#[component]
fn ServiceForm(motorcycle: Motorcycle, path: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let kind = RwSignal::new(ServiceKind::Maintenance);
    let day = RwSignal::new(dates::today().to_string());
    let odometer = written(Some(motorcycle.odometer));
    let cost = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let submit = move || {
        let Some(done_on) = dates::parse(&day.get_untracked()) else { return };
        let cost = cost.get_untracked();
        let body = NewService {
            kind: kind.get_untracked(),
            done_on,
            odometer: required(odometer),
            cost_cents: (!cost.trim().is_empty()).then(|| decimal(&cost, 2).unwrap_or(-1)),
            note: note.get_untracked(),
        };
        send(sending, format!("{path}/services"), body, done, close, "Servicio registrado");
    };
    view! {
        <Panel title="Registrar servicio" close>
            <Form sending action="Registrar servicio" submit>
                <div class="field">
                    <label for="service-kind">"Tipo"</label>
                    <select
                        id="service-kind"
                        on:change=move |e| {
                            kind.set(if event_target_value(&e) == "repair" { ServiceKind::Repair } else { ServiceKind::Maintenance });
                        }
                    >
                        <option value="maintenance">"Mantenimiento, cuenta para el próximo"</option>
                        <option value="repair">"Reparación"</option>
                    </select>
                </div>
                <TextField label="Día" value=day kind="date" />
                <TextField label="Kilometraje" value=odometer kind="number" />
                <TextField label="Costo (opcional)" value=cost kind="number" step="0.01" optional=true />
                <LongText label="Qué se hizo" value=note />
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
            milliliters: decimal(&self.liters.get_untracked(), 3).unwrap_or(0),
            cost_cents: decimal(&self.cost.get_untracked(), 2).unwrap_or(-1),
            odometer: required(self.odometer),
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
                <TextField label="Litros" value=self.liters kind="number" step="0.001" />
                <TextField label="Importe" value=self.cost kind="number" step="0.01" />
            </div>
            <div class="stack">
                <TextField label="Kilometraje" value=self.odometer kind="number" />
                <span class="soft">{move || format!("El último fue {}", km(last_odometer()))}</span>
            </div>
            <Check label="Llené el tanque" checked=is_full change=Callback::new(move |v| is_full.set(v)) />
        }
    }
}

#[component]
fn FuelForm(motorcycle: Motorcycle, path: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let fields = FuelFields::new();
    let submit = move || send(sending, format!("{path}/fuel"), fields.read(), done, close, "Gasolina registrada");
    view! {
        <Panel title="Registrar gasolina" close>
            <Form sending action="Registrar gasolina" submit>{fields.show(move || motorcycle.odometer)}</Form>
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
    let month: Remote<FuelMonth> =
        remote(work.state, move || work.center().map(|id| format!("/api/fuel?center_id={id}&on={}", start.get())));
    let open = RwSignal::new(None::<Open>);
    let shift = move |days| move |_| start.update(|date| *date = first_of_month(*date + Duration::days(days)));
    view! {
        <header class="title">
            <h1>"Gasolina"</h1>
            <div class="actions">
                <CenterChoice />
                <div class="week">
                    <button class="quiet" aria-label="Mes anterior" on:click=shift(-1)>
                        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m15 5-7 7 7 7"></path></svg>
                    </button>
                    <span aria-live="polite">{move || dates::whole_month(start.get())}</span>
                    <button class="quiet" aria-label="Mes siguiente" on:click=shift(31)>
                        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m9 5 7 7-7 7"></path></svg>
                    </button>
                </div>
            </div>
        </header>
        {month.show_after(Shape::Figures, move |month| view! { <Month month start open /> })}
        {move || {
            let Open::Void(path, title) = open.get()? else { return None };
            Some(
                view! {
                    <WithReason
                        title
                        told="Registro anulado"
                        text="Deja de contar y se conserva tachado."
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
fn Month(month: FuelMonth, start: RwSignal<Date>, open: RwSignal<Option<Open>>) -> impl IntoView {
    let valid: Vec<&FuelLoad> = month.loads.iter().filter(|l| l.void_reason.is_none()).collect();
    let used: i64 = valid.iter().map(|l| i64::from(l.fuel.milliliters)).sum();
    let spent: i64 = valid.iter().map(|l| i64::from(l.fuel.cost_cents)).sum();
    let figure = |label: &'static str, value: String| {
        view! { <div class="figure"><dt>{label}</dt><dd><strong>{value}</strong></dd></div> }
    };
    let figures = view! {
        <dl class="figures">
            {figure("Litros", liters(used))} {figure("Gasto", money(spent))}
            {figure("Rendimiento", per_liter(average(&month.loads)))}
        </dl>
    };
    let has_history = month.trend.iter().any(|(_, used)| *used > 0);
    let has_loads = !month.loads.is_empty();
    let values = month.trend.iter().map(|(first, used)| (*first, Some(*used as f64 / 1000.0))).collect();
    view! {
        {has_loads.then_some(figures)}
        {has_history.then(|| view! { <Bars title="Litros" unit="" top=None values start by_month=true /> })}
        {if has_loads {
            view! { <FuelTable loads=month.loads open with_plate=true /> }.into_any()
        } else {
            view! { <p class="soft">"No se cargó gasolina este mes."</p> }.into_any()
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
    let organization = move || {
        work.state.with(|state| match state {
            State::In(me) => {
                me.organizations.iter().find(|o| Some(o.id) == me.active_organization).map(|o| o.name.clone())
            }
            _ => None,
        })
    };
    let print = move |_| {
        let _ = window().print();
    };
    loan.show_after(Shape::Text, move |loan| {
        let day = |at| format!("{}, {}", dates::full(dates::day_of(at)), dates::hour(at));
        let returned = loan.returned.map(|r| {
            let note = r.note.map(|note| view! { <p class="said">{format!("Cómo se recibió: {note}")}</p> });
            view! {
                <section class="stack">
                    <h2>"Devolución"</h2>
                    <p>{format!("{} la recibió el {} con {}.", r.by, day(r.at), km(r.odometer))}</p>
                    {note}
                    <Signers paper=Paper::Return folio=loan.folio />
                </section>
            }
        });
        view! {
            <article class="voucher">
                <header>
                    <div>
                        <p class="soft">{organization}</p>
                        <h1>"Carta responsiva de moto"</h1>
                    </div>
                    <dl>
                        <div><dt>"Folio"</dt><dd class="code">{folio(loan.folio)}</dd></div>
                        <div><dt>"Fecha"</dt><dd>{day(loan.given_at)}</dd></div>
                        <div><dt>"Entregó"</dt><dd>{loan.given_by.clone()}</dd></div>
                    </dl>
                </header>
                <dl>
                    <div><dt>"Moto"</dt><dd>{loan.motorcycle_name}</dd></div>
                    <div><dt>"Placa"</dt><dd class="code">{loan.plate}</dd></div>
                    <div><dt>"Kilometraje"</dt><dd>{km(loan.given_odometer)}</dd></div>
                    <div><dt>"Responsable"</dt><dd>{loan.person_name.clone()}</dd></div>
                </dl>
                {loan.given_note.map(|note| view! { <p class="said">{format!("Cómo se entregó: {note}")}</p> })}
                <p class="terms">{loan.terms}</p>
                <Signers paper=Paper::Loan folio=loan.folio />
                {returned}
            </article>
            <div class="no-print"><button class="secondary" on:click=print>"Imprimir carta"</button></div>
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_are_written_like_people_do() {
        assert_eq!((money(125_050).as_str(), money(7).as_str()), ("$1,250.50", "$0.07"));
        assert_eq!((liters(5250).as_str(), liters(12_000).as_str()), ("5.25 L", "12 L"));
    }

    #[test]
    fn a_late_service_says_only_what_is_late() {
        let text = |km, days| due_text(Due { km, days });
        assert_eq!(text(Some(500), Some(20)), "en 500 km o en 20 días");
        assert_eq!(text(Some(-120), Some(20)), "hace 120 km");
        assert_eq!(text(Some(500), Some(-1)), "hace 1 día");
        assert_eq!(text(None, Some(0)), "hoy");
    }
}
