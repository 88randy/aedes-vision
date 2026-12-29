//! Samples of mosquitoes: add them, send them, and save what the PCR said.

use std::collections::HashSet;

use aedes_domain::wolbachia::{
    NewSample, NewShipment, NewTest, NewTests, Sample, SampleState, Samples, Source, Stage, Tested,
};
use leptos::prelude::*;
use uuid::Uuid;

use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    measures::{count, number, short},
    parts::{CenterChoice, Form, Nothing, Panel, Remote, Sending, Shape, TextField, WithReason, matches, remote, work},
    points::SHOWN,
};

fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Adult => t!("Adultos"),
        Stage::Larva => t!("Larvas"),
    }
}

fn whole(value: i64) -> String {
    number(usize::try_from(value).unwrap_or(0))
}

/// `80 %, 8 de 10`
fn result(tested: Tested) -> Option<String> {
    let share = tested.prevalence()?;
    Some(t!("{} %, {} de {}", short(share), whole(tested.positive), whole(tested.total())))
}

#[derive(Clone, PartialEq)]
enum Open {
    New,
    Ship(Vec<Sample>),
    Tests(Vec<Sample>),
    Void(Uuid),
}

#[component]
pub fn SamplesPage() -> impl IntoView {
    let work = work();
    let samples: Remote<Samples> =
        remote(work.state, move || work.center().map(|id| format!("/api/pcr/samples?center_id={id}")));
    let open = RwSignal::new(None::<Open>);
    let done = RwSignal::new(false);
    let search = RwSignal::new(String::new());
    let selected = RwSignal::new(HashSet::<Uuid>::new());
    Effect::new(move |_| {
        work.center();
        selected.set(HashSet::new());
    });
    let saved = Callback::new(move |()| {
        selected.set(HashSet::new());
        samples.reload();
    });
    let close = Callback::new(move |()| open.set(None));
    let chosen = move || {
        let selected = selected.get();
        let list = samples.value().map(|s| s.samples).unwrap_or_default();
        list.into_iter().filter(|s| selected.contains(&s.id)).collect::<Vec<_>>()
    };
    let tab = move |which: bool, text: &'static str| {
        view! {
            <button
                class="chip"
                aria-pressed=move || (done.get() == which).to_string()
                on:click=move |_| {
                    done.set(which);
                    selected.set(HashSet::new());
                }
            >
                {text}
            </button>
        }
    };
    view! {
        <header class="title">
            <h1>{t!("Muestras de mosquitos")}</h1>
            <div class="actions">
                <CenterChoice />
                <button class="primary" on:click=move |_| open.set(Some(Open::New))>{t!("Agregar muestra")}</button>
            </div>
        </header>
        {samples.show_after(Shape::Table, move |data| {
            if data.samples.is_empty() {
                return view! { <Nothing text=t!("Agrega la primera muestra para saber cuántos mosquitos tienen Wolbachia.") /> }.into_any();
            }
            let samples = StoredValue::new(data.samples);
            view! {
                <div class="filters">
                    <input
                        type="search"
                        aria-label=t!("Buscar muestra")
                        placeholder=t!("Buscar por muestra, bolsa o cuadrante")
                        bind:value=search
                    />
                    <div class="chips" role="group" aria-label=t!("Ver")>{tab(false, t!("Sin resultado"))} {tab(true, t!("Con resultado"))}</div>
                </div>
                {move || {
                    let (done, search) = (done.get(), search.get());
                    let shown: Vec<Sample> = samples
                        .with_value(|samples| {
                            samples
                                .iter()
                                .filter(|s| (s.state() == SampleState::Done) == done)
                                .filter(|s| {
                                    matches(&search, &s.code, &s.quadrant_code)
                                        || s.bag_code.as_deref().is_some_and(|bag| matches(&search, bag, ""))
                                })
                                .cloned()
                                .collect()
                        });
                    view! { <Table shown done selected open /> }
                }}
            }
                .into_any()
        })}
        <Show when=move || !selected.get().is_empty()>
            <div class="assign">
                <strong aria-live="polite">{move || count(selected.get().len(), t!("muestra elegida"), t!("muestras elegidas"))}</strong>
                <button
                    class="button"
                    disabled=move || chosen().iter().any(|s| s.state() == SampleState::Sent)
                    on:click=move |_| open.set(Some(Open::Ship(chosen())))
                >
                    {t!("Enviar a laboratorio")}
                </button>
                <button class="primary" on:click=move |_| open.set(Some(Open::Tests(chosen())))>{t!("Capturar resultados")}</button>
            </div>
        </Show>
        {move || {
            let data = samples.value()?;
            Some(match open.get()? {
                Open::New => view! { <NewOne quadrants=data.quadrants saved close /> }.into_any(),
                Open::Ship(list) => view! { <Ship list laboratories=data.laboratories saved close /> }.into_any(),
                Open::Tests(list) => view! { <Results list saved close /> }.into_any(),
                Open::Void(id) => {
                    view! {
                        <WithReason
                            title=t!("Anular muestra")
                            told=t!("Muestra anulada")
                            text=t!("Deja de contar en la prevalencia. Si el resultado estaba mal, anúlala y agrégala otra vez.")
                            path=format!("/api/pcr/samples/{id}/void")
                            done=saved
                            close
                        />
                    }
                        .into_any()
                }
            })
        }}
    }
}

#[component]
fn Table(
    shown: Vec<Sample>,
    done: bool,
    selected: RwSignal<HashSet<Uuid>>,
    open: RwSignal<Option<Open>>,
) -> impl IntoView {
    let total = shown.len();
    if total == 0 {
        return view! { <p class="soft">{t!("Ninguna muestra coincide.")}</p> }.into_any();
    }
    let ids: Vec<Uuid> = shown.iter().take(SHOWN).map(|s| s.id).collect();
    let all = StoredValue::new(ids);
    let is_all = move || all.with_value(|ids| ids.iter().all(|id| selected.get().contains(id)));
    let toggle_all = move |event| {
        selected.set(if event_target_checked(&event) { all.get_value().into_iter().collect() } else { HashSet::new() });
    };
    let rows = shown.into_iter().take(SHOWN).map(|sample| view! { <Row sample selected open /> }).collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <thead>
                    <tr>
                        {(!done)
                            .then(|| {
                                view! {
                                    <th scope="col">
                                        <input type="checkbox" aria-label=t!("Elegir todas") prop:checked=is_all on:change=toggle_all />
                                    </th>
                                }
                            })}
                        <th scope="col">{t!("Muestra")}</th>
                        <th scope="col">{t!("Cuadrante")}</th>
                        <th scope="col">{t!("Recolectada")}</th>
                        <th scope="col">{t!("Estado")}</th>
                        <th scope="col" class="figures">{t!("Mosquitos")}</th>
                        <th scope="col" class="figures">{t!("Con Wolbachia")}</th>
                        <th scope="col"><span class="unseen">{t!("Acciones")}</span></th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <p class="soft">
            {if total > SHOWN {
                t!("Se muestran {SHOWN} de {}. Busca para encontrar las demás.", number(total))
            } else {
                count(total, t!("muestra"), t!("muestras"))
            }}
        </p>
    }
    .into_any()
}

#[component]
fn Row(sample: Sample, selected: RwSignal<HashSet<Uuid>>, open: RwSignal<Option<Open>>) -> impl IntoView {
    let id = sample.id;
    let state = sample.state();
    let (tone, text) = match state {
        SampleState::New => ("", t!("Por enviar o analizar").to_owned()),
        SampleState::Sent => ("", t!("Enviada, {}", sample.shipment.clone().unwrap_or_default())),
        SampleState::Repeat => {
            let left = usize::try_from(sample.pending()).unwrap_or(0);
            ("badge warn", t!("Repetir {}", count(left, t!("inválido"), t!("inválidos"))))
        }
        SampleState::Done => ("", t!("Terminada").to_owned()),
    };
    let from = match &sample.bag_code {
        Some(bag) => t!("{}, bolsa {bag}", stage_name(sample.stage)),
        None => stage_name(sample.stage).to_owned(),
    };
    let toggle = move |_| {
        selected.update(|set| {
            if !set.remove(&id) {
                set.insert(id);
            }
        });
    };
    let label = t!("Elegir {}", sample.code);
    view! {
        <tr>
            {(state != SampleState::Done)
                .then(|| {
                    view! {
                        <td>
                            <input
                                type="checkbox"
                                aria-label=label
                                prop:checked=move || selected.get().contains(&id)
                                on:change=toggle
                            />
                        </td>
                    }
                })}
            <td data-label=t!("Muestra")>
                <span class="two"><span class="code">{sample.code.clone()}</span><span class="soft">{from}</span></span>
            </td>
            <td data-label=t!("Cuadrante") class="code">{sample.quadrant_code.clone()}</td>
            <td data-label=t!("Recolectada")>{dates::full(sample.collected_on)}</td>
            <td data-label=t!("Estado")><span class=tone>{text}</span></td>
            <td data-label=t!("Mosquitos") class="figures">{whole(sample.quantity.into())}</td>
            <td data-label=t!("Con Wolbachia") class="figures">{result(sample.tested).unwrap_or_else(|| "–".to_owned())}</td>
            <td><button class="quiet" on:click=move |_| open.set(Some(Open::Void(id)))>{t!("Anular")}</button></td>
        </tr>
    }
}

#[component]
fn NewOne(quadrants: Vec<(Uuid, String)>, saved: Callback<()>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let from_bag = RwSignal::new(false);
    let bag = RwSignal::new(String::new());
    let quadrant = RwSignal::new(None::<Uuid>);
    let stage = RwSignal::new(Stage::Adult);
    let quantity = RwSignal::new(String::new());
    let collected = RwSignal::new(dates::today().to_string());
    let submit = move || {
        let source = if from_bag.get_untracked() {
            Some(Source::Bag(bag.get_untracked()))
        } else {
            quadrant.get_untracked().map(Source::Quadrant)
        };
        let (Some(center_id), Some(collected_on), Some(source)) =
            (work.center(), dates::parse(&collected.get_untracked()), source)
        else {
            return;
        };
        let body = NewSample {
            center_id,
            source,
            stage: stage.get_untracked(),
            collected_on,
            quantity: quantity.get_untracked().trim().parse().unwrap_or(0),
        };
        sending.run(async move { api::post::<String>("/api/pcr/samples", &body).await }, move |_| {
            saved.run(());
            close.run(());
            tell(t!("Muestra agregada"));
        });
    };
    let options = StoredValue::new(quadrants);
    view! {
        <Panel title=t!("Agregar muestra") close>
            <Form sending action=t!("Agregar muestra") submit>
                <div class="field">
                    <label for="source">{t!("De dónde vienen")}</label>
                    <select id="source" on:change=move |e| from_bag.set(event_target_value(&e) == "bag")>
                        <option value="quadrant">{t!("Capturados en un cuadrante")}</option>
                        <option value="bag">{t!("Criados de los huevos de una bolsa")}</option>
                    </select>
                </div>
                {move || {
                    if from_bag.get() {
                        return view! { <TextField label=t!("Código de la bolsa") value=bag /> }.into_any();
                    }
                    let options = options
                        .get_value()
                        .into_iter()
                        .map(|(id, code)| view! { <option value=id.to_string()>{code}</option> })
                        .collect_view();
                    view! {
                        <div class="field">
                            <label for="quadrant">{t!("Cuadrante")}</label>
                            <select
                                id="quadrant"
                                required
                                on:change=move |e| quadrant.set(event_target_value(&e).parse().ok())
                            >
                                <option value="">{t!("Elige el cuadrante")}</option>
                                {options}
                            </select>
                        </div>
                    }
                        .into_any()
                }}
                <div class="pair">
                    <TextField label=t!("Cuántos mosquitos") value=quantity kind="number" />
                    <div class="field">
                        <label for="stage">{t!("Etapa")}</label>
                        <select
                            id="stage"
                            on:change=move |e| {
                                stage.set(if event_target_value(&e) == "larva" { Stage::Larva } else { Stage::Adult })
                            }
                        >
                            <option value="adult">{t!("Adultos")}</option>
                            <option value="larva">{t!("Larvas")}</option>
                        </select>
                    </div>
                </div>
                <TextField label=t!("Recolectada el") value=collected kind="date" />
            </Form>
        </Panel>
    }
}

#[component]
fn Ship(list: Vec<Sample>, laboratories: Vec<String>, saved: Callback<()>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let laboratory = RwSignal::new(laboratories.first().cloned().unwrap_or_default());
    let tracking = RwSignal::new(String::new());
    let sent = RwSignal::new(dates::today().to_string());
    let ids: Vec<Uuid> = list.iter().map(|s| s.id).collect();
    let mosquitoes: i32 = list.iter().map(Sample::pending).sum();
    let submit = move || {
        let (Some(center_id), Some(sent_on)) = (work.center(), dates::parse(&sent.get_untracked())) else {
            return;
        };
        let body = NewShipment {
            center_id,
            sample_ids: ids.clone(),
            laboratory: laboratory.get_untracked(),
            tracking: tracking.get_untracked(),
            sent_on,
        };
        sending.run(async move { api::post::<String>("/api/pcr/shipments", &body).await }, move |_| {
            saved.run(());
            close.run(());
            tell(t!("Envío registrado"));
        });
    };
    let known = laboratories.into_iter().map(|name| view! { <option value=name></option> }).collect_view();
    view! {
        <Panel title=t!("Enviar a laboratorio") close>
            <Form sending action=t!("Registrar envío") submit>
                <p>
                    {t!("{}, {} mosquitos", count(list.len(), t!("muestra"), t!("muestras")), whole(mosquitoes.into()))}
                </p>
                <div class="field">
                    <label for="laboratory">{t!("Laboratorio")}</label>
                    <input id="laboratory" list="laboratories" required autocomplete="off" bind:value=laboratory />
                    <datalist id="laboratories">{known}</datalist>
                </div>
                <TextField label=t!("Enviada el") value=sent kind="date" />
                <TextField label=t!("Guía (opcional)") value=tracking optional=true />
            </Form>
        </Panel>
    }
}

/// Only what was positive and negative is written. The rest was invalid.
#[component]
fn Results(list: Vec<Sample>, saved: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let tested = RwSignal::new(dates::today().to_string());
    let rows: Vec<_> =
        list.into_iter().map(|s| (s, RwSignal::new(String::new()), RwSignal::new(String::new()))).collect();
    let read = |sample: &Sample, positive: RwSignal<String>, negative: RwSignal<String>| {
        let (positive, negative) = (positive.get().trim().parse().ok()?, negative.get().trim().parse().ok()?);
        let invalid = sample.pending().checked_sub(positive)?.checked_sub(negative)?;
        let test = NewTest { sample_id: sample.id, positive, negative, invalid };
        test.fits(sample.pending()).then_some(test)
    };
    let fields = rows
        .iter()
        .cloned()
        .map(|(sample, positive, negative)| {
            let pending = sample.pending();
            let hint = {
                let sample = sample.clone();
                move || {
                    if positive.get().is_empty() || negative.get().is_empty() {
                        return view! { <span class="soft">{t!("De {}", whole(pending.into()))}</span> }.into_any();
                    }
                    match read(&sample, positive, negative) {
                        None => view! { <span class="problem">{t!("Son más de {}", whole(pending.into()))}</span> }
                            .into_any(),
                        Some(test) => {
                            let invalid = usize::try_from(test.invalid).unwrap_or(0);
                            view! { <span class="soft">{count(invalid, t!("inválido"), t!("inválidos"))}</span> }
                                .into_any()
                        }
                    }
                }
            };
            let input = |label: &str, value: RwSignal<String>| {
                view! {
                    <input
                        type="number"
                        min="0"
                        max=pending.to_string()
                        required
                        aria-label=format!("{}, {label}", sample.code)
                        bind:value=value
                    />
                }
            };
            view! {
                <li>
                    <span class="two">
                        <span class="code">{sample.code.clone()}</span>
                        <span class="soft">{t!("Cuadrante {}", sample.quadrant_code)}</span>
                    </span>
                    {input(t!("con Wolbachia"), positive)}
                    {input(t!("sin Wolbachia"), negative)}
                    <span role="status">{hint}</span>
                </li>
            }
        })
        .collect_view();
    let submit = move || {
        let tests: Option<Vec<NewTest>> =
            rows.iter().map(|(s, positive, negative)| untrack(|| read(s, *positive, *negative))).collect();
        let (Some(tests), Some(tested_on)) = (tests, dates::parse(&tested.get_untracked())) else {
            sending.message.set(api::explain("result_mismatch"));
            return;
        };
        let body = NewTests { tests, tested_on };
        sending.run(async move { api::post::<()>("/api/pcr/tests", &body).await }, move |()| {
            saved.run(());
            close.run(());
            tell(t!("Resultados capturados"));
        });
    };
    view! {
        <Panel title=t!("Capturar resultados") close>
            <Form sending action=t!("Guardar resultados") submit>
                <TextField label=t!("Analizadas el") value=tested kind="date" />
                <ul class="answers">
                    <li aria-hidden="true" class="soft">
                        <span>{t!("Muestra")}</span>
                        <span>{t!("Con Wolbachia")}</span>
                        <span>{t!("Sin Wolbachia")}</span>
                        <span></span>
                    </li>
                    {fields}
                </ul>
            </Form>
        </Panel>
    }
}
