//! What the PCR said, written by hand or taken from the file of the laboratory.

use std::collections::HashMap;

use aedes_domain::wolbachia::{NewTest, NewTests, Sample};
use leptos::{ev, prelude::*, task::spawn_local};
use uuid::Uuid;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::spreadsheet::{self, RawAnswer};
use crate::words::{language, t};
use crate::{
    api, dates,
    feedback::tell,
    measures::{count, whole},
    parts::{Form, Panel, Sending, TextField, work},
};

/// More would not be read.
const PROBLEMS: usize = 5;

/// A sample and what is written for it.
type Line = (Sample, RwSignal<String>, RwSignal<String>);

/// Writes what the file says in the lines of its samples. What does not match is told and left as it was.
fn fill(lines: &[Line], file: Vec<(usize, RawAnswer)>) -> (usize, Vec<String>) {
    let by_code: HashMap<&str, &Line> = lines.iter().map(|line| (line.0.code.as_str(), line)).collect();
    let (mut filled, mut problems) = (0, Vec::new());
    for (row, answer) in file {
        let code = answer.code.to_uppercase();
        let Some((sample, positive, negative)) = by_code.get(code.as_str()) else {
            problems.push(t!("Fila {row}: {code} no está en esta lista."));
            continue;
        };
        let pending = sample.pending();
        match answer.read(pending) {
            None => problems.push(t!("Fila {row}: las cantidades de {code} no suman {}.", whole(pending))),
            Some((with, without)) => {
                positive.set(with.to_string());
                negative.set(without.to_string());
                filled += 1;
            }
        }
    }
    (filled, problems)
}

/// The template to fill and the file already filled.
#[component]
fn FromFile(lines: Vec<Line>, shipment: Option<Uuid>) -> impl IntoView {
    let told = RwSignal::new((String::new(), Vec::<String>::new()));
    let is_reading = RwSignal::new(false);
    let choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        let Some(file) = input.files().and_then(|files| files.get(0)) else { return };
        is_reading.set(true);
        let lines = lines.clone();
        spawn_local(async move {
            let read = JsFuture::from(file.array_buffer()).await;
            // The panel may have been closed while reading.
            if is_reading.try_set(false).is_some() {
                return;
            }
            // Choosing the same file again, once corrected, has to work.
            input.set_value("");
            let bytes = read.map(|buffer| js_sys::Uint8Array::new(buffer.unchecked_ref()).to_vec());
            told.set(match bytes.map_err(|_| "unreadable_file").and_then(spreadsheet::answers) {
                Err(code) => (String::new(), vec![api::explain(code).to_owned()]),
                Ok(file) => {
                    let (filled, mut problems) = fill(&lines, file);
                    let more = problems.len().saturating_sub(PROBLEMS);
                    problems.truncate(PROBLEMS);
                    if more > 0 {
                        problems.push(t!("Y {}.", count(more, t!("fila más"), t!("filas más"))));
                    }
                    let total = count(lines.len(), t!("muestra"), t!("muestras"));
                    (t!("Se llenaron {filled} de {total}. Revisa y guarda."), problems)
                }
            });
        });
    };
    let template = shipment.map(|id: Uuid| {
        let href = format!("/api/pcr/shipments/{id}/template?language={}", language().as_str());
        view! { <a class="button" rel="external" download="" href=href>{t!("Descargar plantilla")}</a> }
    });
    view! {
        <div class="pair">
            <label class="offer plain">
                <input type="file" accept=".xlsx,.xls,.ods,.csv" disabled=is_reading on:change=choose />
                <span>{t!("Llenar desde un archivo")}</span>
            </label>
            {template}
        </div>
        {move || {
            let (done, problems) = told.get();
            let problems = problems.into_iter().map(|text| view! { <p class="message" role="alert">{text}</p> }).collect_view();
            view! {
                {(!done.is_empty()).then(|| view! { <p role="status">{done}</p> })}
                {problems}
            }
        }}
    }
}

/// Only what was positive and negative is written. The rest was invalid.
#[component]
pub fn Results(
    list: Vec<Sample>,
    /// Its template can be downloaded.
    #[prop(optional_no_strip)]
    shipment: Option<Uuid>,
    saved: Callback<()>,
    close: Callback<()>,
) -> impl IntoView {
    let sending = Sending::new(work().state);
    let tested = RwSignal::new(dates::today().to_string());
    let rows: Vec<Line> =
        list.into_iter().map(|s| (s, RwSignal::new(String::new()), RwSignal::new(String::new()))).collect();
    let read = |sample: &Sample, positive: RwSignal<String>, negative: RwSignal<String>| {
        let (positive, negative) = (positive.get().trim().parse().ok()?, negative.get().trim().parse().ok()?);
        let invalid = sample.pending().checked_sub(positive)?.checked_sub(negative)?;
        let test = NewTest { sample_id: sample.id, positive, negative, invalid };
        test.fits(sample.pending()).then_some(test)
    };
    let lines = rows.clone();
    let fields = rows
        .iter()
        .cloned()
        .map(|(sample, positive, negative)| {
            let pending = sample.pending();
            let hint = {
                let sample = sample.clone();
                move || {
                    if positive.get().is_empty() || negative.get().is_empty() {
                        return view! { <span class="soft">{t!("De {}", whole(pending))}</span> }.into_any();
                    }
                    match read(&sample, positive, negative) {
                        None => view! { <span class="problem">{t!("Son más de {}", whole(pending))}</span> }.into_any(),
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
                <FromFile lines shipment />
                <TextField label=t!("Analizadas el") value=tested kind="date" />
                <ul class="answers">
                    <li aria-hidden="true" class="soft">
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
