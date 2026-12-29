//! Which ovitrap is at each point, its paddles, and what they have found.

use aedes_domain::traps::{
    EmptyPoint, End, PaddleRow, Paddles, Stay, Trace, TracedPoint, TrapNote, TrapRow, Traps, Yield,
};
use leptos::prelude::*;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    api, dates,
    feedback::tell,
    inventory::amount,
    measures::{count, number, short},
    parts::{CenterChoice, Form, Panel, Remote, Sending, Shape, TextField, matches, remote, work},
};

/// Bars that fit without becoming lines.
const BARS: usize = 24;

fn whole(value: i64) -> String {
    number(usize::try_from(value).unwrap_or(0))
}

fn end_name(end: End) -> &'static str {
    match end {
        End::Collected => "Recogida",
        End::Damaged => "Dañada",
        End::Lost => "Perdida",
        End::Removed => "Retirada",
        End::Replaced => "Cambiada por otra",
        End::Moved => "Movida a otro punto",
    }
}

fn history(code: &str) -> String {
    format!("/historial/{}", String::from(js_sys::encode_uri_component(code)))
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    There,
    Empty,
    Gone,
}

#[component]
pub fn TrapsPage() -> impl IntoView {
    let work = work();
    let traps: Remote<Traps> = remote(work.state, move || work.center().map(|id| format!("/api/traps?center_id={id}")));
    let filter = RwSignal::new(Filter::There);
    let search = RwSignal::new(String::new());
    let placing = RwSignal::new(None::<EmptyPoint>);
    view! {
        <header class="title">
            <h1>"Ovitrampas"</h1>
            <div class="actions"><CenterChoice /><a class="button" href="/etiquetas">"Imprimir etiquetas"</a></div>
        </header>
        {traps.show_after(Shape::Figures, move |Traps { traps, empty }| {
            let (there, gone): (Vec<_>, Vec<_>) = traps.into_iter().partition(|t| t.stay.until.is_none());
            let tile = |value: Filter, total: usize, text: &'static str| {
                let tone = if value == Filter::Empty && total > 0 { "tile warn" } else { "tile" };
                view! {
                    <button class=tone aria-pressed=move || (filter.get() == value).to_string() on:click=move |_| filter.set(value)>
                        <strong>{number(total)}</strong>
                        <span>{text}</span>
                    </button>
                }
            };
            let tiles = view! {
                {tile(Filter::There, there.len(), "En su punto")}
                {tile(Filter::Empty, empty.len(), "Puntos sin ovitrampa registrada")}
                {tile(Filter::Gone, gone.len(), "Fuera de uso")}
            };
            let list = move || {
                let search = search.get();
                let of = |rows: &[TrapRow]| {
                    let finds = |t: &&TrapRow| {
                        matches(&search, &t.stay.trap_code, "") || matches(&search, &t.stay.point_code, &t.stay.point_name)
                    };
                    rows.iter().filter(finds).cloned().collect::<Vec<_>>()
                };
                match filter.get() {
                    Filter::There => view! { <TrapTable rows=of(&there) /> }.into_any(),
                    Filter::Gone => view! { <TrapTable rows=of(&gone) /> }.into_any(),
                    Filter::Empty => {
                        let rows = empty.iter().filter(|p| matches(&search, &p.code, &p.name)).cloned().collect();
                        view! { <EmptyTable rows placing /> }.into_any()
                    }
                }
            };
            view! {
                <div class="tiles" role="group" aria-label="Mostrar">{tiles}</div>
                <div class="finders">
                    <div class="field">
                        <label for="trap-search">"Buscar"</label>
                        <input id="trap-search" type="search" placeholder="Ovitrampa o punto" bind:value=search />
                    </div>
                </div>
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
fn TrapTable(rows: Vec<TrapRow>) -> impl IntoView {
    if rows.is_empty() {
        return view! { <p class="soft">"Ninguna ovitrampa."</p> }.into_any();
    }
    let none = || "–".to_owned();
    let rows = rows
        .into_iter()
        .map(|TrapRow { stay, found }| {
            let state = stay.ended_by.map(|end| view! { <span class="badge warn">{end_name(end)}</span> });
            view! {
                <tr>
                    <td><a class="open code" href=history(&stay.trap_code)>{stay.trap_code.clone()}</a></td>
                    <td>
                        <span class="two"><span>{stay.point_name}</span><span class="code soft">{stay.point_code}</span></span>
                    </td>
                    <td>{dates::full(dates::day_of(stay.until.unwrap_or(stay.since)))} " " {state}</td>
                    <td class="figures">{whole(found.visits)}</td>
                    <td class="figures">{found.positivity().map_or_else(none, |v| format!("{} %", short(v)))}</td>
                    <td class="figures">{found.average().map_or_else(none, short)}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        <th scope="col">"Ovitrampa"</th>
                        <th scope="col">"Punto"</th>
                        <th scope="col">"Desde"</th>
                        <th scope="col" class="figures">"Visitas"</th>
                        <th scope="col" class="figures">"Con huevos"</th>
                        <th scope="col" class="figures">"Huevos por papeleta"</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
    .into_any()
}

#[component]
fn EmptyTable(rows: Vec<EmptyPoint>, placing: RwSignal<Option<EmptyPoint>>) -> impl IntoView {
    if rows.is_empty() {
        return view! { <p class="soft">"Todos los puntos tienen su ovitrampa registrada."</p> }.into_any();
    }
    let rows = rows
        .into_iter()
        .map(|point| {
            let chosen = point.clone();
            view! {
                <tr>
                    <td><a class="code" href=history(&point.code)>{point.code.clone()}</a></td>
                    <td>{point.name}</td>
                    <td>{point.last_visit.map_or("Sin visitas".to_owned(), dates::full)}</td>
                    <td class="act">
                        <button class="quiet" on:click=move |_| placing.set(Some(chosen.clone()))>"Registrar ovitrampa"</button>
                    </td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <p class="hint">"El teléfono la registra al escanear su etiqueta en la visita. También puedes hacerlo aquí."</p>
        <div class="table-box">
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">"Punto"</th>
                        <th scope="col">"Nombre"</th>
                        <th scope="col">"Última visita"</th>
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
fn Place(point_id: Uuid, name: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let code = RwSignal::new(String::new());
    let submit = move || {
        let body = TrapNote::Placed { point_id, trap_code: code.get_untracked() };
        sending.run(async move { api::post::<()>("/api/traps/notes", &body).await }, move |()| {
            done.run(());
            close.run(());
            tell("Ovitrampa registrada");
        });
    };
    view! {
        <Panel title=format!("Ovitrampa de {name}") close>
            <Form sending action="Registrar ovitrampa" submit>
                <p>"Si estaba en otro punto, quedará movida a este."</p>
                <TextField label="Código de la ovitrampa" value=code />
            </Form>
        </Panel>
    }
}

#[component]
fn TakeAway(point_id: Uuid, trap: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let by = RwSignal::new(End::Removed);
    let choices = [(End::Removed, "Se retiró"), (End::Damaged, "Se dañó"), (End::Lost, "Se perdió")].map(|(end, text)| {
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
            tell("Ovitrampa dada de baja del punto");
        });
    };
    view! {
        <Panel title=format!("La ovitrampa {trap} ya no está") close>
            <Form sending action="Guardar" submit>
                <fieldset class="stack"><legend>"¿Qué pasó?"</legend>{choices}</fieldset>
                <p class="hint">"Su historial se conserva. Si la usas en otro punto, vuelve a registrarla ahí."</p>
            </Form>
        </Panel>
    }
}

#[component]
pub fn PaddlesPage() -> impl IntoView {
    let work = work();
    let today = dates::today();
    let from = RwSignal::new((today - Duration::days(29)).to_string());
    let to = RwSignal::new(today.to_string());
    let only_there = RwSignal::new(false);
    let search = RwSignal::new(String::new());
    let query = move || {
        let (first, last) = (dates::parse(&from.get())?, dates::parse(&to.get())?);
        let is_valid = first <= last && last - first <= Duration::days(366);
        let center = work.center().filter(|_| is_valid)?;
        Some(format!("?center_id={center}&from={first}&to={last}"))
    };
    let paddles: Remote<Paddles> = remote(work.state, move || query().map(|query| format!("/api/paddles{query}")));
    view! {
        <header class="title"><h1>"Papeletas"</h1><div class="actions"><CenterChoice /></div></header>
        <div class="finders">
            <div class="field"><label for="from">"Desde"</label><input id="from" type="date" bind:value=from /></div>
            <div class="field"><label for="to">"Hasta"</label><input id="to" type="date" bind:value=to /></div>
            <div class="field">
                <label for="paddle-search">"Buscar"</label>
                <input id="paddle-search" type="search" placeholder="Papeleta, ovitrampa, punto o bolsa" bind:value=search />
            </div>
            <div class="chips" role="group" aria-label="Mostrar">
                <button class="chip" aria-pressed=move || (!only_there.get()).to_string() on:click=move |_| only_there.set(false)>
                    "Todas"
                </button>
                <button class="chip" aria-pressed=move || only_there.get().to_string() on:click=move |_| only_there.set(true)>
                    "En campo"
                </button>
            </div>
            {move || {
                query()
                    .map(|query| {
                        view! {
                            <a class="button" rel="external" download="papeletas.csv" href=format!("/api/paddles/export{query}")>
                                "Descargar para Excel"
                            </a>
                        }
                    })
            }}
        </div>
        <Show when=move || query().is_none() && work.center().is_some()>
            <p class="message">"Elige un periodo de hasta un año."</p>
        </Show>
        <Show when=move || query().is_some()>
            {paddles.show_after(Shape::Table, move |Paddles { rows, is_cut }| {
                view! {
                    {is_cut
                        .then(|| view! { <p class="hint">"Se muestran las 1,000 más recientes. Elige menos días o descarga el archivo."</p> })}
                    {move || {
                        let search = search.get();
                        let has = |code: &Option<String>| code.as_deref().is_some_and(|code| matches(&search, code, ""));
                        let shown = rows
                            .iter()
                            .filter(|p| !only_there.get() || p.until.is_none())
                            .filter(|p| {
                                matches(&search, &p.point_code, &p.point_name) || has(&p.code) || has(&p.trap_code) || has(&p.bag_code)
                            })
                            .cloned()
                            .collect();
                        view! { <PaddleTable rows=shown /> }
                    }}
                }
            })}
        </Show>
    }
}

#[component]
fn PaddleTable(rows: Vec<PaddleRow>) -> impl IntoView {
    if rows.is_empty() {
        return view! { <p class="soft">"No hay papeletas en este periodo."</p> }.into_any();
    }
    let now = OffsetDateTime::from_unix_timestamp((js_sys::Date::now() / 1000.0) as i64)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH);
    let day = |at| dates::full(dates::day_of(at));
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
                (None, _) => view! { <span class="badge good">"En campo"</span> }.into_any(),
            };
            let name = row.code.clone().unwrap_or_else(|| "Sin código".to_owned());
            let link = history(row.code.as_ref().unwrap_or(&row.point_code));
            let eggs = row.eggs.map_or("–".to_owned(), |n| whole(n.into()));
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
                    <td><span class="two"><span>{day(row.since)}</span><span class="soft">{row.person_name}</span></span></td>
                    <td>{state}</td>
                    <td class="figures">{whole(days)}</td>
                    <td class="code">{row.bag_code.unwrap_or_else(|| "–".to_owned())}</td>
                    <td class="figures">{eggs}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        <th scope="col">"Papeleta"</th>
                        <th scope="col">"Punto y ovitrampa"</th>
                        <th scope="col">"Puesta"</th>
                        <th scope="col">"Recogida"</th>
                        <th scope="col" class="figures">"Días"</th>
                        <th scope="col">"Bolsa"</th>
                        <th scope="col" class="figures">"Huevos"</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
    .into_any()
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
                    {if current.is_some() { "Cambiar ovitrampa" } else { "Registrar ovitrampa" }}
                </button>
                {current.is_some().then(|| view! { <button class="quiet" on:click=move |_| taking.set(true)>"Ya no está"</button> })}
            </div>
        }
    });
    let header = match (&point, stays.first()) {
        (Some(TracedPoint { code, name, is_active, .. }), _) => view! {
            <div class="two">
                <h2>{name.clone()}</h2>
                <span class="chips">
                    <span class="code soft">{code.clone()}</span>
                    {(!is_active).then(|| view! { <span class="badge">"Retirado"</span> })}
                </span>
            </div>
        }
        .into_any(),
        (None, Some(stay)) => view! { <h2>{format!("Ovitrampa {}", stay.trap_code)}</h2> }.into_any(),
        (None, None) => ().into_any(),
    };
    let of_point = point.is_some();
    let paddle = paddle.map(|paddle| {
        let name = paddle.code.unwrap_or_else(|| "Sin código".to_owned());
        format!("{name}, desde el {}", dates::full(dates::day_of(paddle.since)))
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
        view! { <section class="stack"><h3>"Insumos usados"</h3><ul class="rows">{rows}</ul></section> }
    });
    view! {
        <section class="stack traced">
            <header class="title">{header}{actions}</header>
            <dl class="facts plain">
                {of_point
                    .then(|| view! {
                        <dt>"Ovitrampa"</dt>
                        <dd>
                            {match trap {
                                Some(code) => view! { <a class="code" href=history(&code)>{code.clone()}</a> }.into_any(),
                                None => "Sin registrar".into_any(),
                            }}
                        </dd>
                    })}
                <dt>"Papeleta en el punto"</dt>
                <dd>{paddle.unwrap_or_else(|| "Ninguna registrada".to_owned())}</dd>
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
                            let eggs = whole(c.eggs.into());
                            view! {
                                <div class="bar-slot" role="listitem" aria-label=format!("{day}: {}", count(c.eggs.unsigned_abs() as usize, "huevo", "huevos")) title=day>
                                    <span class="value">{eggs}</span>
                                    <span class="bar-area"><span class="bar-fill" style:height=format!("{height}%")></span></span>
                                    <span class="soft">{format!("{}/{}", c.on.day(), u8::from(c.on.month()))}</span>
                                </div>
                            }
                        })
                        .collect_view();
                    view! {
                        <figure class="chart">
                            <figcaption>"Huevos"<span class="soft">" por papeleta contada"</span></figcaption>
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
    let none = || "Sin datos".to_owned();
    let figures = [
        ("Visitas", whole(found.visits), String::new()),
        (
            "Con huevos",
            found.positivity().map_or_else(none, |v| format!("{} %", short(v))),
            format!("{} de {} contadas", whole(found.positive), whole(found.counted)),
        ),
        ("Huevos por papeleta", found.average().map_or_else(none, short), format!("{} en total", whole(found.eggs))),
        ("Días por papeleta", found.days.map_or_else(none, short), "En promedio".to_owned()),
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
            let day = |at| dates::full(dates::day_of(at));
            let time = match stay.until {
                Some(until) => format!("Del {} al {}", day(stay.since), day(until)),
                None => format!("Desde el {}", day(stay.since)),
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
                        None => view! { <span class="badge good">"Aquí está"</span> },
                    }}
                </li>
            }
        })
        .collect_view();
    view! {
        <section class="stack">
            <h3>{if of_point { "Ovitrampas de este punto" } else { "Dónde ha estado" }}</h3>
            <ul class="rows">{rows}</ul>
        </section>
    }
}
