//! Samples of mosquitoes: add them, send them, and save what the PCR said.

use std::collections::HashSet;

use aedes_domain::wolbachia::{
    NewSample, NewShipment, NewTest, NewTests, Sample, SampleState, Samples, Source, Stage, Tested,
};
use leptos::prelude::*;
use uuid::Uuid;

use crate::{
    api, dates,
    feedback::tell,
    parts::{
        CenterChoice, Form, Panel, Remote, Sending, Shape, TextField, WithReason, count, matches, number, remote, work,
    },
    points::SHOWN,
    results::short,
};

fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Adult => "Adultos",
        Stage::Larva => "Larvas",
    }
}

fn whole(value: i64) -> String {
    number(usize::try_from(value).unwrap_or(0))
}

/// `80 %, 8 de 10`
fn result(tested: Tested) -> Option<String> {
    let share = tested.prevalence()?;
    Some(format!("{} %, {} de {}", short(share), whole(tested.positive), whole(tested.total())))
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
            <h1>"Muestras de mosquitos"</h1>
            <div class="actions">
                <CenterChoice />
                <button class="primary" on:click=move |_| open.set(Some(Open::New))>"Agregar muestra"</button>
            </div>
        </header>
        {samples.show_after(Shape::Table, move |data| {
            if data.samples.is_empty() {
                return view! { <p>"Agrega la primera muestra para saber cuántos mosquitos tienen Wolbachia."</p> }.into_any();
            }
            let samples = StoredValue::new(data.samples);
            view! {
                <div class="filters">
                    <input
                        type="search"
                        aria-label="Buscar muestra"
                        placeholder="Buscar por muestra, bolsa o cuadrante"
                        bind:value=search
                    />
                    <div class="chips" role="group" aria-label="Ver">{tab(false, "Sin resultado")} {tab(true, "Con resultado")}</div>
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
                <strong aria-live="polite">{move || count(selected.get().len(), "muestra elegida", "muestras elegidas")}</strong>
                <button
                    class="button"
                    disabled=move || chosen().iter().any(|s| s.state() == SampleState::Sent)
                    on:click=move |_| open.set(Some(Open::Ship(chosen())))
                >
                    "Enviar a laboratorio"
                </button>
                <button class="primary" on:click=move |_| open.set(Some(Open::Tests(chosen())))>"Capturar resultados"</button>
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
                            title="Anular muestra"
                            told="Muestra anulada"
                            text="Deja de contar en la prevalencia. Si el resultado estaba mal, anúlala y agrégala otra vez."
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
        return view! { <p class="soft">"Ninguna muestra coincide."</p> }.into_any();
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
                                        <input type="checkbox" aria-label="Elegir todas" prop:checked=is_all on:change=toggle_all />
                                    </th>
                                }
                            })}
                        <th scope="col">"Muestra"</th>
                        <th scope="col">"Cuadrante"</th>
                        <th scope="col">"Recolectada"</th>
                        <th scope="col">"Estado"</th>
                        <th scope="col" class="figures">"Mosquitos"</th>
                        <th scope="col" class="figures">"Con Wolbachia"</th>
                        <th scope="col"><span class="unseen">"Acciones"</span></th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <p class="soft">
            {if total > SHOWN {
                format!("Se muestran {SHOWN} de {}. Busca para encontrar las demás.", number(total))
            } else {
                count(total, "muestra", "muestras")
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
        SampleState::New => ("", "Por enviar o analizar".to_owned()),
        SampleState::Sent => ("", format!("Enviada, {}", sample.shipment.clone().unwrap_or_default())),
        SampleState::Repeat => {
            let left = usize::try_from(sample.pending()).unwrap_or(0);
            ("badge warn", format!("Repetir {}", count(left, "inválido", "inválidos")))
        }
        SampleState::Done => ("", "Terminada".to_owned()),
    };
    let from = match &sample.bag_code {
        Some(bag) => format!("{}, bolsa {bag}", stage_name(sample.stage)),
        None => stage_name(sample.stage).to_owned(),
    };
    let toggle = move |_| {
        selected.update(|set| {
            if !set.remove(&id) {
                set.insert(id);
            }
        });
    };
    let label = format!("Elegir {}", sample.code);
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
            <td data-label="Muestra">
                <span class="two"><span class="code">{sample.code.clone()}</span><span class="soft">{from}</span></span>
            </td>
            <td data-label="Cuadrante" class="code">{sample.quadrant_code.clone()}</td>
            <td data-label="Recolectada">{dates::full(sample.collected_on)}</td>
            <td data-label="Estado"><span class=tone>{text}</span></td>
            <td data-label="Mosquitos" class="figures">{whole(sample.quantity.into())}</td>
            <td data-label="Con Wolbachia" class="figures">{result(sample.tested).unwrap_or_else(|| "–".to_owned())}</td>
            <td><button class="quiet" on:click=move |_| open.set(Some(Open::Void(id)))>"Anular"</button></td>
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
            tell("Muestra agregada");
        });
    };
    let options = StoredValue::new(quadrants);
    view! {
        <Panel title="Agregar muestra" close>
            <Form sending action="Agregar muestra" submit>
                <div class="field">
                    <label for="source">"De dónde vienen"</label>
                    <select id="source" on:change=move |e| from_bag.set(event_target_value(&e) == "bag")>
                        <option value="quadrant">"Capturados en un cuadrante"</option>
                        <option value="bag">"Criados de los huevos de una bolsa"</option>
                    </select>
                </div>
                {move || {
                    if from_bag.get() {
                        return view! { <TextField label="Código de la bolsa" value=bag /> }.into_any();
                    }
                    let options = options
                        .get_value()
                        .into_iter()
                        .map(|(id, code)| view! { <option value=id.to_string()>{code}</option> })
                        .collect_view();
                    view! {
                        <div class="field">
                            <label for="quadrant">"Cuadrante"</label>
                            <select
                                id="quadrant"
                                required
                                on:change=move |e| quadrant.set(event_target_value(&e).parse().ok())
                            >
                                <option value="">"Elige el cuadrante"</option>
                                {options}
                            </select>
                        </div>
                    }
                        .into_any()
                }}
                <div class="pair">
                    <TextField label="Cuántos mosquitos" value=quantity kind="number" />
                    <div class="field">
                        <label for="stage">"Etapa"</label>
                        <select
                            id="stage"
                            on:change=move |e| {
                                stage.set(if event_target_value(&e) == "larva" { Stage::Larva } else { Stage::Adult })
                            }
                        >
                            <option value="adult">"Adultos"</option>
                            <option value="larva">"Larvas"</option>
                        </select>
                    </div>
                </div>
                <TextField label="Recolectada el" value=collected kind="date" />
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
            tell("Envío registrado");
        });
    };
    let known = laboratories.into_iter().map(|name| view! { <option value=name></option> }).collect_view();
    view! {
        <Panel title="Enviar a laboratorio" close>
            <Form sending action="Registrar envío" submit>
                <p>
                    {format!("{}, {} mosquitos", count(list.len(), "muestra", "muestras"), whole(mosquitoes.into()))}
                </p>
                <div class="field">
                    <label for="laboratory">"Laboratorio"</label>
                    <input id="laboratory" list="laboratories" required autocomplete="off" bind:value=laboratory />
                    <datalist id="laboratories">{known}</datalist>
                </div>
                <TextField label="Enviada el" value=sent kind="date" />
                <TextField label="Guía (opcional)" value=tracking optional=true />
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
                        return view! { <span class="soft">{format!("De {}", whole(pending.into()))}</span> }
                            .into_any();
                    }
                    match read(&sample, positive, negative) {
                        None => {
                            view! { <span class="problem">{format!("Son más de {}", whole(pending.into()))}</span> }
                                .into_any()
                        }
                        Some(test) => {
                            let invalid = usize::try_from(test.invalid).unwrap_or(0);
                            view! { <span class="soft">{count(invalid, "inválido", "inválidos")}</span> }.into_any()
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
                        <span class="soft">{format!("Cuadrante {}", sample.quadrant_code)}</span>
                    </span>
                    {input("con Wolbachia", positive)}
                    {input("sin Wolbachia", negative)}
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
            tell("Resultados capturados");
        });
    };
    view! {
        <Panel title="Capturar resultados" close>
            <Form sending action="Guardar resultados" submit>
                <TextField label="Analizadas el" value=tested kind="date" />
                <ul class="answers">
                    <li aria-hidden="true" class="soft">
                        <span>"Muestra"</span>
                        <span>"Con Wolbachia"</span>
                        <span>"Sin Wolbachia"</span>
                        <span></span>
                    </li>
                    {fields}
                </ul>
            </Form>
        </Panel>
    }
}
