//! Samples of mosquitoes: find them, add them and send them.

use std::collections::BTreeMap;

use aedes_domain::wolbachia::{NewSample, NewShipment, Sample, SampleChoices, SampleState, Source, Stage};
use leptos::prelude::*;
use leptos_router::hooks::use_navigate;
use uuid::Uuid;

use super::{can_write, dengue_text, method_name, result, results::Results, stage_name, state_text};
use crate::filters::{Few, Filter, FilterBar, Filters, InCenter, Pages, Period, QuadrantFilter, Search};
use crate::map::{QuadrantMap, center_map};
use crate::picker::{Choice, Picker};
use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    measures::{count, whole},
    parts::{CenterChoice, Form, Nothing, Panel, Remote, Sending, TextField, remote, work},
};

/// What is chosen stays chosen while someone searches for more.
type Selected = RwSignal<BTreeMap<Uuid, Sample>>;

#[derive(Clone, Copy, PartialEq)]
enum Open {
    New,
    Ship,
    Tests,
}

#[component]
pub fn SamplesPage() -> impl IntoView {
    let work = work();
    let writes = can_write(work);
    let [text, state, stage, dengue, quadrant, from, to] =
        ["text", "state", "stage", "dengue", "quadrant", "from", "to"].map(Filter::new);
    let filters = Filters::new([text, state, stage, dengue, quadrant, from, to]);
    let of = InCenter::new(&[quadrant]);
    let samples: Pages<Sample> =
        Pages::new(work, move || work.center().map(|id| format!("/api/pcr/samples?center_id={id}{}", filters.query())));
    let choices: Remote<SampleChoices> = remote(work.state, move || {
        work.center().filter(|_| writes).map(|id| format!("/api/pcr/choices?center_id={id}"))
    });
    let open = RwSignal::new(None::<Open>);
    let selected: Selected = RwSignal::new(BTreeMap::new());
    Effect::new(move |_| {
        work.center();
        selected.set(BTreeMap::new());
    });
    let saved = Callback::new(move |()| {
        selected.set(BTreeMap::new());
        samples.reload();
    });
    let close = Callback::new(move |()| open.set(None));
    let chosen = move || selected.with(|selected| selected.values().cloned().collect::<Vec<_>>());
    view! {
        <header class="title">
            <h1>{t!("Muestras de mosquitos")}</h1>
            <div class="actions">
                <CenterChoice />
                {writes
                    .then(|| {
                        view! { <button class="primary" on:click=move |_| open.set(Some(Open::New))>{t!("Agregar muestra")}</button> }
                    })}
            </div>
        </header>
        <FilterBar filters>
            <Search filter=text label=t!("Buscar muestra") placeholder=t!("Muestra, bolsa, cuadrante o envío") />
            <Few
                label=t!("Estado")
                filter=state
                any=t!("Todas")
                options=[
                    ("new", t!("Por enviar o analizar")),
                    ("sent", t!("Enviada")),
                    ("repeat", t!("Por repetir")),
                    ("done", t!("Terminada")),
                ]
            />
            <Few label=t!("Etapa") filter=stage any=t!("Todas") options=[("adult", t!("Adultos")), ("larva", t!("Larvas"))] />
            <Few
                label="Dengue"
                filter=dengue
                any=t!("Todas")
                options=[("positive", t!("Positivo")), ("negative", t!("Negativo")), ("unknown", t!("Sin resultado"))]
            />
            <QuadrantFilter of filter=quadrant always=true />
            <Period from to />
        </FilterBar>
        {samples
            .show(move |samples| {
                if samples.is_empty() {
                    let text = if filters.any() {
                        t!("Ninguna muestra coincide.")
                    } else {
                        t!("Agrega la primera muestra para saber cuántos mosquitos tienen Wolbachia.")
                    };
                    return view! { <Nothing text /> }.into_any();
                }
                view! { <Table samples selected writes /> }.into_any()
            })}
        <Show when=move || !selected.with(BTreeMap::is_empty)>
            <div class="assign">
                <strong aria-live="polite">
                    {move || count(selected.with(BTreeMap::len), t!("muestra elegida"), t!("muestras elegidas"))}
                </strong>
                <button
                    class="button"
                    disabled=move || chosen().iter().any(|s| s.state() == SampleState::Sent)
                    on:click=move |_| open.set(Some(Open::Ship))
                >
                    {t!("Enviar a laboratorio")}
                </button>
                <button class="primary" on:click=move |_| open.set(Some(Open::Tests))>{t!("Capturar resultados")}</button>
            </div>
        </Show>
        {move || {
            let asked = open.get()?;
            let list = selected.with_untracked(|selected| selected.values().cloned().collect::<Vec<_>>());
            if asked == Open::Tests {
                return Some(view! { <Results list saved close /> }.into_any());
            }
            let choices = choices.for_form()?;
            Some(if asked == Open::New {
                view! { <NewOne quadrants=choices.quadrants saved close /> }.into_any()
            } else {
                view! { <Ship list laboratories=choices.laboratories close /> }.into_any()
            })
        }}
    }
}

#[component]
fn Table(samples: Vec<Sample>, selected: Selected, writes: bool) -> impl IntoView {
    let open: Vec<Sample> = samples.iter().filter(|s| s.state() != SampleState::Done).cloned().collect();
    let can_choose = writes && samples.iter().any(Sample::can_test);
    let open = StoredValue::new(open);
    let is_all = move || {
        open.with_value(|open| {
            !open.is_empty() && selected.with(|chosen| open.iter().all(|s| chosen.contains_key(&s.id)))
        })
    };
    let toggle_all = move |event| {
        let is_on = event_target_checked(&event);
        selected.update(|chosen| {
            for sample in open.get_value() {
                if is_on {
                    chosen.insert(sample.id, sample);
                } else {
                    chosen.remove(&sample.id);
                }
            }
        });
    };
    let rows = samples.into_iter().map(|sample| view! { <Row sample selected can_choose /> }).collect_view();
    view! {
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        {can_choose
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
                        <th scope="col">"Dengue"</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

#[component]
fn Row(sample: Sample, selected: Selected, can_choose: bool) -> impl IntoView {
    let id = sample.id;
    let can_test = sample.can_test();
    let (alarm, dengue) = dengue_text(sample.dengue);
    let (tone, text) = state_text(&sample);
    let from = match &sample.bag_code {
        Some(bag) => t!("{}, bolsa {bag}", stage_name(sample.stage)),
        None => t!("{}, {}", stage_name(sample.stage), method_name(sample.method).to_lowercase()),
    };
    let label = t!("Elegir {}", sample.code);
    let whole_sample = StoredValue::new(sample.clone());
    let toggle = move |event| {
        let is_on = event_target_checked(&event);
        selected.update(|chosen| {
            if is_on {
                chosen.insert(id, whole_sample.get_value());
            } else {
                chosen.remove(&id);
            }
        });
    };
    let choice = can_choose.then(|| {
        let input = can_test.then(|| {
            view! {
                <input
                    type="checkbox"
                    aria-label=label
                    prop:checked=move || selected.with(|chosen| chosen.contains_key(&id))
                    on:change=toggle
                />
            }
        });
        view! { <td>{input}</td> }
    });
    view! {
        <tr>
            {choice}
            <td data-label=t!("Muestra")>
                <span class="two"><a class="code open" href=format!("/muestras/{id}")>{sample.code}</a><span class="soft">{from}</span></span>
            </td>
            <td data-label=t!("Cuadrante") class="code">{sample.quadrant_code}</td>
            <td data-label=t!("Recolectada")>{dates::full(sample.collected_on)}</td>
            <td data-label=t!("Estado")><span class=tone>{text}</span></td>
            <td data-label=t!("Mosquitos") class="figures">{whole(sample.quantity)}</td>
            <td data-label=t!("Con Wolbachia") class="figures">{result(sample.tested).unwrap_or_else(|| "–".to_owned())}</td>
            <td data-label="Dengue"><span class=alarm>{dengue}</span></td>
        </tr>
    }
}

#[component]
fn NewOne(quadrants: Vec<(Uuid, String)>, saved: Callback<()>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let from_bag = RwSignal::new(false);
    let bag = RwSignal::new(String::new());
    let quadrant = RwSignal::new(String::new());
    let map = center_map(work, move || !from_bag.get());
    let stage = RwSignal::new(Stage::Adult);
    let quantity = RwSignal::new(String::new());
    let collected = RwSignal::new(dates::today().to_string());
    let submit = move || {
        let source = if from_bag.get_untracked() {
            Some(Source::Bag(bag.get_untracked()))
        } else {
            quadrant.get_untracked().parse().ok().map(Source::Quadrant)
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
            // A bag is eggs that were raised; without one, the stage says where they came from.
            method: None,
        };
        sending.run(async move { api::post::<String>("/api/pcr/samples", &body).await }, move |_| {
            saved.run(());
            close.run(());
            tell(t!("Muestra agregada"));
        });
    };
    let choices: Vec<_> = quadrants.into_iter().map(|(id, code)| Choice::new(id, code)).collect();
    let choices = Signal::stored(choices);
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
                    let pick = Callback::new(move |id| quadrant.set(id));
                    let has_map = move || map.value().is_some_and(|map| !map.quadrants.is_empty());
                    view! {
                        <Picker
                            label=t!("Cuadrante")
                            choices
                            value=quadrant
                            pick
                            empty=t!("Elige el cuadrante")
                            required=true
                        />
                        <Show when=has_map>
                            <QuadrantMap map=Signal::derive(move || map.value()) value=quadrant pick />
                        </Show>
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

/// It opens the shipment, where the list is printed and the receipt is kept.
#[component]
fn Ship(list: Vec<Sample>, laboratories: Vec<String>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let go = use_navigate();
    let sending = Sending::new(work.state);
    let laboratory = RwSignal::new(laboratories.first().cloned().unwrap_or_default());
    let tracking = RwSignal::new(String::new());
    let sent = RwSignal::new(dates::today().to_string());
    let ids: Vec<Uuid> = list.iter().map(|s| s.id).collect();
    // Those that are done for Wolbachia can only go for dengue.
    let is_only_dengue = list.iter().any(|s| s.pending() == 0);
    let asks_dengue = RwSignal::new(is_only_dengue);
    let mosquitoes: i32 = list.iter().map(|s| if s.pending() > 0 { s.pending() } else { s.quantity }).sum();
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
            asks_dengue: asks_dengue.get_untracked(),
        };
        let go = go.clone();
        sending.run(async move { api::post::<(Uuid, String)>("/api/pcr/shipments", &body).await }, move |(id, _)| {
            close.run(());
            tell(t!("Envío registrado"));
            go(&format!("/envios/{id}"), Default::default());
        });
    };
    let known = laboratories.into_iter().map(|name| view! { <option value=name></option> }).collect_view();
    view! {
        <Panel title=t!("Enviar a laboratorio") close>
            <Form sending action=t!("Registrar envío") submit>
                <p>
                    {t!("{}, {} mosquitos", count(list.len(), t!("muestra"), t!("muestras")), whole(mosquitoes))}
                </p>
                <div class="field">
                    <label for="laboratory">{t!("Laboratorio")}</label>
                    <input id="laboratory" list="laboratories" required autocomplete="off" bind:value=laboratory />
                    <datalist id="laboratories">{known}</datalist>
                </div>
                <TextField label=t!("Enviada el") value=sent kind="date" />
                <label class="check">
                    <input type="checkbox" disabled=is_only_dengue bind:checked=asks_dengue />
                    <span>{t!("También buscar dengue")}</span>
                </label>
                <TextField label=t!("Guía (opcional)") value=tracking optional=true />
            </Form>
        </Panel>
    }
}
