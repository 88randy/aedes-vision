//! Which ovitrap is at each point, its paddles, and what they have found.

use aedes_domain::traps::{EmptyPoint, End, PaddleRow, Stay, Trace, TracedPoint, TrapNote, TrapRow, Traps, Yield};
use leptos::prelude::*;
use uuid::Uuid;

use crate::parts::Nothing;
use crate::words::{language, t};
use crate::{
    api, dates,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, InCenter, Pages, Period, PersonFilter, QuadrantFilter, Search},
    inventory::amount,
    measures::{count, number, short, whole},
    parts::{CenterChoice, Form, Panel, Remote, Sending, Shape, TextField, matches, remote, work},
    points::{Cut, SHOWN},
};

/// Bars that fit without becoming lines.
const BARS: usize = 24;

fn end_name(end: End) -> &'static str {
    match end {
        End::Collected => t!("Recogida"),
        End::Damaged => t!("Dañada"),
        End::Lost => t!("Perdida"),
        End::Removed => t!("Retirada"),
        End::Replaced => t!("Cambiada por otra"),
        End::Moved => t!("Movida a otro punto"),
    }
}

fn history(code: &str) -> String {
    format!("/historial/{}", String::from(js_sys::encode_uri_component(code)))
}

#[derive(Clone, Copy, PartialEq)]
enum Shown {
    There,
    Empty,
    Gone,
}

#[component]
pub fn TrapsPage() -> impl IntoView {
    let work = work();
    let traps: Remote<Traps> = remote(work.state, move || work.center().map(|id| format!("/api/traps?center_id={id}")));
    let part = Filter::new("show");
    let filter = Memo::new(move |_| match part.get().as_str() {
        "empty" => Shown::Empty,
        "gone" => Shown::Gone,
        _ => Shown::There,
    });
    let [text, quadrant, eggs, end] = ["text", "quadrant", "eggs", "end"].map(Filter::new);
    let filters = Filters::new([text, quadrant, eggs, end]);
    let of = InCenter::new(&[quadrant]);
    let placing = RwSignal::new(None::<EmptyPoint>);
    view! {
        <header class="title">
            <h1>{t!("Ovitrampas")}</h1>
            <div class="actions"><CenterChoice /><a class="button" href="/etiquetas">{t!("Imprimir etiquetas")}</a></div>
        </header>
        <FilterBar filters>
            <Search filter=text label=t!("Buscar ovitrampa") placeholder=t!("Ovitrampa o punto") />
            <QuadrantFilter of filter=quadrant />
            <Show when=move || filter.get() != Shown::Empty>
                <Few label=t!("Huevos") filter=eggs any=t!("Cualquiera") options=[("some", t!("Con huevos")), ("none", t!("Sin huevos")), ("unknown", t!("Sin conteo"))] />
            </Show>
            <Show when=move || filter.get() == Shown::Gone>
                <Few label=t!("Motivo") filter=end options=End::OF_TRAPS.map(|end| (end.as_str(), end_name(end))) />
            </Show>
        </FilterBar>
        {traps.show_after(Shape::Figures, move |Traps { traps, empty }| {
            let search = move |code: &str, point: &str, name: &str| {
                let text = text.get();
                matches(&text, code, "") || matches(&text, point, name)
            };
            // The numbers are of what is looked for too.
            let found = Memo::new(move |_| {
                let takes = |t: &&TrapRow| {
                    let eggs = match eggs.get().as_str() {
                        "some" => t.found.positive > 0,
                        "none" => t.found.counted > 0 && t.found.positive == 0,
                        "unknown" => t.found.counted == 0,
                        _ => true,
                    };
                    eggs && quadrant.takes(t.quadrant_id) && search(&t.stay.trap_code, &t.stay.point_code, &t.stay.point_name)
                };
                let (there, gone): (Vec<_>, Vec<_>) =
                    traps.iter().filter(takes).cloned().partition(|t| t.stay.until.is_none());
                let empty: Vec<_> =
                    empty.iter().filter(|p| quadrant.takes(p.quadrant_id) && search("", &p.code, &p.name)).cloned().collect();
                (there, empty, gone)
            });
            let tile = |value: Shown, text: &'static str| {
                let total = move || found.with(|(there, empty, gone)| match value {
                    Shown::There => there.len(),
                    Shown::Empty => empty.len(),
                    Shown::Gone => gone.len(),
                });
                view! {
                    <button class="tile" class:warn=move || { value == Shown::Empty && total() > 0 } aria-pressed=move || (filter.get() == value).to_string() on:click=move |_| part.set(match value {
                        Shown::There => "",
                        Shown::Empty => "empty",
                        Shown::Gone => "gone",
                    })>
                        <strong>{move || number(total())}</strong>
                        <span>{text}</span>
                    </button>
                }
            };
            let tiles = view! {
                {tile(Shown::There, t!("En su punto"))}
                {tile(Shown::Empty, t!("Puntos sin ovitrampa registrada"))}
                {tile(Shown::Gone, t!("Fuera de uso"))}
            };
            let list = move || {
                let (there, empty, mut gone) = found.get();
                match filter.get() {
                    Shown::There => view! { <TrapTable rows=there is_gone=false /> }.into_any(),
                    Shown::Gone => {
                        let end = end.get();
                        gone.retain(|t| end.is_empty() || t.stay.ended_by.is_some_and(|by| by.as_str() == end));
                        view! { <TrapTable rows=gone is_gone=true /> }.into_any()
                    }
                    Shown::Empty if empty.is_empty() && filters.any() => view! { <Nothing text=t!("Ningún punto coincide.") /> }.into_any(),
                    Shown::Empty => view! { <EmptyTable rows=empty placing /> }.into_any(),
                }
            };
            view! {
                <div class="tiles" role="group" aria-label=t!("Mostrar")>{tiles}</div>
                {list}
            }
        })}
        {move || {
            placing
                .get()
                .map(|point| {
                    let done = Callback::new(move |()| traps.reload());
                    view! { <Place point_id=point.id name=point.name close=Callback::new(move |()| placing.set(None)) done /> }
                })
        }}
    }
}

#[component]
fn TrapTable(rows: Vec<TrapRow>, is_gone: bool) -> impl IntoView {
    if rows.is_empty() {
        return view! { <Nothing text=t!("Ninguna ovitrampa.") /> }.into_any();
    }
    let none = || "–".to_owned();
    let when = if is_gone { t!("Hasta") } else { t!("Desde") };
    let total = rows.len();
    let rows = rows
        .into_iter()
        .take(SHOWN)
        .map(|TrapRow { stay, found, .. }| {
            let state = stay.ended_by.map(|end| view! { <span class="badge warn">{end_name(end)}</span> });
            view! {
                <tr>
                    <td><a class="open code" href=history(&stay.trap_code)>{stay.trap_code.clone()}</a></td>
                    <td>
                        <span class="two"><span>{stay.point_name}</span><span class="code soft">{stay.point_code}</span></span>
                    </td>
                    <td data-label=when>{dates::moment(stay.until.unwrap_or(stay.since))} " " {state}</td>
                    <td data-label=t!("Visitas") class="figures">{whole(found.visits)}</td>
                    <td data-label=t!("Con huevos") class="figures">{found.positivity().map_or_else(none, |v| format!("{} %", short(v)))}</td>
                    <td data-label=t!("Huevos por papeleta") class="figures">{found.average().map_or_else(none, short)}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        <th scope="col">{t!("Ovitrampa")}</th>
                        <th scope="col">{t!("Punto")}</th>
                        <th scope="col">{when}</th>
                        <th scope="col" class="figures">{t!("Visitas")}</th>
                        <th scope="col" class="figures">{t!("Con huevos")}</th>
                        <th scope="col" class="figures">{t!("Huevos por papeleta")}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <Cut total />
    }
    .into_any()
}

#[component]
fn EmptyTable(rows: Vec<EmptyPoint>, placing: RwSignal<Option<EmptyPoint>>) -> impl IntoView {
    if rows.is_empty() {
        return view! { <p class="soft">{t!("Todos los puntos tienen su ovitrampa registrada.")}</p> }.into_any();
    }
    let total = rows.len();
    let rows = rows
        .into_iter()
        .take(SHOWN)
        .map(|point| {
            let chosen = point.clone();
            view! {
                <tr>
                    <td><a class="code" href=history(&point.code)>{point.code.clone()}</a></td>
                    <td>{point.name}</td>
                    <td data-label=t!("Última visita")>{point.last_visit.map_or(t!("Sin visitas").to_owned(), dates::full)}</td>
                    <td class="act">
                        <button class="quiet" on:click=move |_| placing.set(Some(chosen.clone()))>{t!("Registrar ovitrampa")}</button>
                    </td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <p class="hint">{t!("El teléfono la registra al escanear su etiqueta en la visita. También puedes hacerlo aquí.")}</p>
        <div class="table-box">
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">{t!("Punto")}</th>
                        <th scope="col">{t!("Nombre")}</th>
                        <th scope="col">{t!("Última visita")}</th>
                        <th scope="col"><span class="hidden">{t!("Acciones")}</span></th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <Cut total />
    }
    .into_any()
}

#[component]
fn Place(point_id: Uuid, name: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let code = RwSignal::new(String::new());
    let submit = move || {
        let body = TrapNote::Placed { point_id, trap_code: code.get_untracked() };
        sending.run(async move { api::post::<()>("/api/traps/notes", &body).await }, move |()| {
            done.run(());
            close.run(());
            tell(t!("Ovitrampa registrada"));
        });
    };
    view! {
        <Panel title=t!("Ovitrampa de {name}") close>
            <Form sending action=t!("Registrar ovitrampa") submit>
                <p>{t!("Si estaba en otro punto, quedará movida a este.")}</p>
                <TextField label=t!("Código de la ovitrampa") value=code />
            </Form>
        </Panel>
    }
}

#[component]
fn TakeAway(point_id: Uuid, trap: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let by = RwSignal::new(End::Removed);
    let choices = [(End::Removed, t!("Se retiró")), (End::Damaged, t!("Se dañó")), (End::Lost, t!("Se perdió"))].map(|(end, text)| {
        view! {
            <label class="check">
                <input type="radio" name="end" prop:checked=move || by.get() == end on:change=move |_| by.set(end) />
                <span>{text}</span>
            </label>
        }
    });
    let submit = move || {
        let body = TrapNote::Ended { point_id, by: by.get_untracked() };
        sending.run(async move { api::post::<()>("/api/traps/notes", &body).await }, move |()| {
            done.run(());
            close.run(());
            tell(t!("Ovitrampa dada de baja del punto"));
        });
    };
    view! {
        <Panel title=t!("La ovitrampa {trap} ya no está") close>
            <Form sending action=t!("Guardar") submit>
                <fieldset class="stack"><legend>{t!("¿Qué pasó?")}</legend>{choices}</fieldset>
                <p class="hint">{t!("Su historial se conserva. Si la usas en otro punto, vuelve a registrarla ahí.")}</p>
            </Form>
        </Panel>
    }
}

#[component]
pub fn PaddlesPage() -> impl IntoView {
    let work = work();
    let [text, from, to, state, days, eggs, quadrant, person] =
        ["text", "from", "to", "state", "days", "eggs", "quadrant", "person"].map(Filter::new);
    let filters = Filters::new([text, from, to, state, days, eggs, quadrant, person]);
    let of = InCenter::new(&[quadrant, person]);
    let query = move || work.center().map(|id| format!("?center_id={id}{}", filters.query()));
    let paddles: Pages<PaddleRow> = Pages::new(work, move || query().map(|query| format!("/api/paddles{query}")));
    view! {
        <header class="title">
            <h1>{t!("Papeletas")}</h1>
            <div class="actions">
                <CenterChoice />
                {move || {
                    query()
                        .map(|query| {
                            view! {
                                <a class="button" rel="external" download=t!("papeletas.csv") href=format!("/api/paddles/export{query}&language={}", language().as_str())>
                                    {t!("Descargar para Excel")}
                                </a>
                            }
                        })
                }}
            </div>
        </header>
        <FilterBar filters>
            <Search filter=text label=t!("Buscar papeleta") placeholder=t!("Papeleta, ovitrampa, punto o bolsa") />
            <Period from to />
            <Few
                label=t!("Estado")
                filter=state
                any=t!("Todas")
                options=[("there", t!("En campo")), ("collected", t!("Recogidas")), ("missed", t!("Sin recoger"))]
            />
            <Few
                label=t!("Tiempo en campo")
                filter=days
                any=t!("Cualquiera")
                options=[("7", t!("7 días o más")), ("14", t!("14 días o más")), ("30", t!("30 días o más"))]
            />
            <Few
                label=t!("Huevos")
                filter=eggs
                any=t!("Cualquiera")
                options=[("0", t!("Sin huevos")), ("1", t!("Con huevos")), ("50", t!("50 o más")), ("100", t!("100 o más"))]
            />
            <QuadrantFilter of filter=quadrant />
            <PersonFilter of filter=person label=t!("Quién la puso") />
        </FilterBar>
        {paddles
            .show(move |rows| {
                if rows.is_empty() {
                    let text = if filters.any() { t!("Ninguna papeleta coincide.") } else { t!("Aquí aparecerán las papeletas que se pongan en campo.") };
                    return view! { <Nothing text /> }.into_any();
                }
                view! { <PaddleTable rows /> }.into_any()
            })}
    }
}

#[component]
fn PaddleTable(rows: Vec<PaddleRow>) -> impl IntoView {
    let now = dates::now();
    let day = dates::moment;
    let rows = rows
        .into_iter()
        .map(|row| {
            let days = row.days(now);
            let state = match (row.until, row.ended_by) {
                (Some(at), Some(End::Collected)) => day(at).into_any(),
                (Some(at), end) => {
                    let end = end.map(|end| view! { <span class="badge warn">{end_name(end)}</span> });
                    view! { {day(at)} " " {end} }.into_any()
                }
                (None, _) => view! { <span class="badge good">{t!("En campo")}</span> }.into_any(),
            };
            let name = row.code.clone().unwrap_or_else(|| t!("Sin código").to_owned());
            let link = history(row.code.as_ref().unwrap_or(&row.point_code));
            let eggs = row.eggs.map_or("–".to_owned(), whole);
            view! {
                <tr>
                    <td><a class="open code" href=link>{name}</a></td>
                    <td>
                        <span class="two">
                            <span>{row.point_name}</span>
                            <span class="code soft">
                                {match row.trap_code {
                                    Some(trap) => format!("{}, {trap}", row.point_code),
                                    None => row.point_code,
                                }}
                            </span>
                        </span>
                    </td>
                    <td data-label=t!("Puesta")><span class="two"><span>{day(row.since)}</span><span class="soft">{row.person_name}</span></span></td>
                    <td data-label=t!("Recogida")>{state}</td>
                    <td data-label=t!("Días") class="figures">{whole(days)}</td>
                    <td data-label=t!("Bolsa") class="code">{row.bag_code.unwrap_or_else(|| "–".to_owned())}</td>
                    <td data-label=t!("Huevos") class="figures">{eggs}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        <th scope="col">{t!("Papeleta")}</th>
                        <th scope="col">{t!("Punto y ovitrampa")}</th>
                        <th scope="col">{t!("Puesta")}</th>
                        <th scope="col">{t!("Recogida")}</th>
                        <th scope="col" class="figures">{t!("Días")}</th>
                        <th scope="col">{t!("Bolsa")}</th>
                        <th scope="col" class="figures">{t!("Huevos")}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

/// Everything known of a point or an ovitrap, above its visits.
#[component]
pub fn Card(trace: Trace, changed: Callback<()>) -> impl IntoView {
    let Trace { point, stays, paddle, found, counts, supplies } = trace;
    let placing = RwSignal::new(false);
    let taking = RwSignal::new(false);
    let current = stays.first().filter(|s| s.until.is_none()).map(|s| s.trap_code.clone());
    let actions = point.as_ref().filter(|p| p.is_active).map(|_| {
        view! {
            <div class="actions">
                <button class="secondary" on:click=move |_| placing.set(true)>
                    {if current.is_some() { t!("Cambiar ovitrampa") } else { t!("Registrar ovitrampa") }}
                </button>
                {current.is_some().then(|| view! { <button class="quiet" on:click=move |_| taking.set(true)>{t!("Ya no está")}</button> })}
            </div>
        }
    });
    let header = match (&point, stays.first()) {
        (Some(TracedPoint { code, name, is_active, .. }), _) => view! {
            <div class="two">
                <h2>{name.clone()}</h2>
                <span class="chips">
                    <span class="code soft">{code.clone()}</span>
                    {(!is_active).then(|| view! { <span class="badge">{t!("Retirado")}</span> })}
                </span>
            </div>
        }
        .into_any(),
        (None, Some(stay)) => view! { <h2>{t!("Ovitrampa {}", stay.trap_code)}</h2> }.into_any(),
        (None, None) => ().into_any(),
    };
    let of_point = point.is_some();
    let paddle = paddle.map(|paddle| {
        let name = paddle.code.unwrap_or_else(|| t!("Sin código").to_owned());
        t!("{name}, desde el {}", dates::moment(paddle.since))
    });
    let trap = current.clone();
    let dialogs = point.map(|TracedPoint { id, name, .. }| {
        move || {
            let name = name.clone();
            let trap = current.clone().unwrap_or_default();
            view! {
                {placing.get().then(|| view! { <Place point_id=id name done=changed close=Callback::new(move |()| placing.set(false)) /> })}
                {taking.get().then(|| view! { <TakeAway point_id=id trap done=changed close=Callback::new(move |()| taking.set(false)) /> })}
            }
        }
    });
    let supplies = (!supplies.is_empty()).then(|| {
        let rows = supplies
            .into_iter()
            .map(|used| {
                view! {
                    <li class="row">
                        <span class="two">
                            <span>{used.supply_name}</span>
                            <a class="code soft" href=format!("/existencias/{}", used.lot_code)>{used.lot_code.clone()}</a>
                        </span>
                        <strong class="end">{amount(used.quantity, used.unit)}</strong>
                    </li>
                }
            })
            .collect_view();
        view! { <section class="stack"><h3>{t!("Insumos usados")}</h3><ul class="rows">{rows}</ul></section> }
    });
    view! {
        <section class="stack traced">
            <header class="title">{header}{actions}</header>
            <dl class="facts plain">
                {of_point
                    .then(|| view! {
                        <dt>{t!("Ovitrampa")}</dt>
                        <dd>
                            {match trap {
                                Some(code) => view! { <a class="code" href=history(&code)>{code.clone()}</a> }.into_any(),
                                None => t!("Sin registrar").into_any(),
                            }}
                        </dd>
                    })}
                <dt>{t!("Papeleta en el punto")}</dt>
                <dd>{paddle.unwrap_or_else(|| t!("Ninguna registrada").to_owned())}</dd>
            </dl>
            <Figures found />
            {(counts.len() > 1)
                .then(|| {
                    let skipped = counts.len().saturating_sub(BARS);
                    let top = counts.iter().map(|c| c.eggs).max().unwrap_or(0).max(1);
                    let bars = counts[skipped..]
                        .iter()
                        .map(|c| {
                            let day = dates::full(c.on);
                            let height = f64::from(c.eggs) * 100.0 / f64::from(top);
                            let eggs = whole(c.eggs);
                            view! {
                                <div class="bar-slot" role="listitem" aria-label=format!("{day}: {}", count(c.eggs.unsigned_abs() as usize, t!("huevo"), t!("huevos"))) title=day>
                                    <span class="value">{eggs}</span>
                                    <span class="bar-area"><span class="bar-fill" style:height=format!("{height}%")></span></span>
                                    <span class="soft">{format!("{}/{}", c.on.day(), u8::from(c.on.month()))}</span>
                                </div>
                            }
                        })
                        .collect_view();
                    view! {
                        <figure class="chart">
                            <figcaption>{t!("Huevos")}<span class="soft">{t!(" por papeleta contada")}</span></figcaption>
                            <div class="bars all" role="list">{bars}</div>
                        </figure>
                    }
                })}
            {(!stays.is_empty()).then(|| view! { <Stays stays of_point /> })}
            {supplies}
        </section>
        {dialogs}
    }
}

#[component]
fn Figures(found: Yield) -> impl IntoView {
    let none = || t!("Sin datos").to_owned();
    let figures = [
        (t!("Visitas"), whole(found.visits), String::new()),
        (
            t!("Con huevos"),
            found.positivity().map_or_else(none, |v| format!("{} %", short(v))),
            t!("{} de {} contadas", whole(found.positive), whole(found.counted)),
        ),
        (t!("Huevos por papeleta"), found.average().map_or_else(none, short), t!("{} en total", whole(found.eggs))),
        (t!("Días por papeleta"), found.days.map_or_else(none, short), t!("En promedio").to_owned()),
    ]
    .map(|(label, value, detail)| {
        view! {
            <div class="figure"><dt>{label}</dt><dd><strong>{value}</strong></dd><dd class="soft">{detail}</dd></div>
        }
    });
    view! { <dl class="figures">{figures}</dl> }
}

#[component]
fn Stays(stays: Vec<Stay>, of_point: bool) -> impl IntoView {
    let rows = stays
        .into_iter()
        .map(|stay| {
            let (name, code) = if of_point { (None, stay.trap_code) } else { (Some(stay.point_name), stay.point_code) };
            let day = dates::moment;
            let time = match stay.until {
                Some(until) => t!("Del {} al {}", day(stay.since), day(until)),
                None => t!("Desde el {}", day(stay.since)),
            };
            view! {
                <li class="row">
                    <span class="two">
                        <a href=history(&code)>
                            {name.map(|name| format!("{name} "))} <span class="code">{code.clone()}</span>
                        </a>
                        <span class="soft">{time}</span>
                    </span>
                    {match stay.ended_by {
                        Some(end) => view! { <span class="badge">{end_name(end)}</span> },
                        None => view! { <span class="badge good">{t!("Aquí está")}</span> },
                    }}
                </li>
            }
        })
        .collect_view();
    view! {
        <section class="stack">
            <h3>{if of_point { t!("Ovitrampas de este punto") } else { t!("Dónde ha estado") }}</h3>
            <ul class="rows">{rows}</ul>
        </section>
    }
}
