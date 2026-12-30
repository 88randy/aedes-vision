//! What the PCR said, written by hand or taken from the file of the laboratory.

use std::collections::HashMap;

use aedes_domain::wolbachia::{Dengue, Found, MAX_CT, NewTest, NewTests, Sample};
use leptos::{ev, prelude::*, task::spawn_local};
use uuid::Uuid;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use super::dengue_name;
use crate::spreadsheet::{self, Doubt, RawAnswer, hundredths};
use crate::words::{language, t};
use crate::{
    api, dates,
    feedback::tell,
    measures::{count, decimals, whole},
    parts::{Check, Form, Panel, Sending, TextField, work},
};

/// More would not be read.
const PROBLEMS: usize = 5;

/// A sample and what is written for it.
#[derive(Clone)]
struct Line {
    sample: Sample,
    positive: RwSignal<String>,
    negative: RwSignal<String>,
    ct: RwSignal<String>,
    /// Empty when nobody looked for it.
    dengue: RwSignal<String>,
    dengue_ct: RwSignal<String>,
}

impl Line {
    fn new(sample: Sample) -> Self {
        let [positive, negative, ct, dengue, dengue_ct] = std::array::from_fn(|_| RwSignal::new(String::new()));
        Self { sample, positive, negative, ct, dengue, dengue_ct }
    }

    fn write(&self, found: Found) {
        let ct = |ct: Option<i32>| ct.map_or_else(String::new, |ct| decimals(f64::from(ct) / 100.0, 2));
        if found.mosquitoes() > 0 {
            self.positive.set(found.positive.to_string());
            self.negative.set(found.negative.to_string());
            self.ct.set(ct(found.ct));
        }
        if let Some(dengue) = found.dengue {
            self.dengue.set(dengue.as_str().to_owned());
            self.dengue_ct.set(ct(found.dengue_ct));
        }
    }

    fn is_positive(&self) -> bool {
        self.positive.get().trim().parse().is_ok_and(|n: i32| n > 0)
    }

    fn has_dengue(&self) -> bool {
        Dengue::parse(&self.dengue.get()).is_some_and(Dengue::is_positive)
    }

    fn is_blank(&self) -> bool {
        self.positive.get().trim().is_empty() && self.negative.get().trim().is_empty()
    }

    /// Mosquitoes that were invalid, when what is written makes sense.
    fn invalid(&self) -> Option<i32> {
        let number = |text: RwSignal<String>| text.get().trim().parse::<i32>().ok().filter(|n| *n >= 0);
        let rest = self.sample.pending().checked_sub(number(self.positive)?)?.checked_sub(number(self.negative)?)?;
        (rest >= 0).then_some(rest)
    }

    /// With `more`, also what it says about dengue and each Ct.
    fn read(&self, more: bool) -> Result<NewTest, &'static str> {
        let ct = |text: RwSignal<String>, is_used: bool| {
            let text = text.get();
            if !is_used || text.trim().is_empty() {
                return Ok(None);
            }
            hundredths(&text).filter(|ct| (1..=MAX_CT).contains(ct)).map(Some).ok_or("invalid_ct")
        };
        let dengue = if more { Dengue::parse(&self.dengue.get()) } else { None };
        let mut found = Found { dengue, dengue_ct: ct(self.dengue_ct, more && self.has_dengue())?, ..Found::default() };
        if !(self.is_blank() && dengue.is_some()) {
            let number = |text: RwSignal<String>| text.get().trim().parse().map_err(|_| "result_mismatch");
            (found.positive, found.negative) = (number(self.positive)?, number(self.negative)?);
            found.invalid = self.invalid().ok_or("result_mismatch")?;
            found.ct = ct(self.ct, more && self.is_positive())?;
        }
        let is_right = found.fits(self.sample.pending());
        if is_right { Ok(NewTest { sample_id: self.sample.id, found }) } else { Err("result_mismatch") }
    }
}

/// Writes what the file says in the lines of its samples. What does not match is told and left as it was.
fn fill(lines: &[Line], file: Vec<(usize, RawAnswer)>) -> (usize, Vec<String>) {
    let by_code: HashMap<&str, &Line> = lines.iter().map(|line| (line.sample.code.as_str(), line)).collect();
    let (mut filled, mut problems) = (0, Vec::new());
    for (row, answer) in file {
        let code = answer.code.to_uppercase();
        let Some(line) = by_code.get(code.as_str()) else {
            problems.push(t!("Fila {row}: {code} no está en esta lista."));
            continue;
        };
        let pending = line.sample.pending();
        match answer.read(pending) {
            Err(Doubt::Quantities) => {
                problems.push(t!("Fila {row}: las cantidades de {code} no suman {}.", whole(pending)));
            }
            Err(Doubt::Dengue) => problems.push(t!("Fila {row}: no se entiende el dengue de {code}.")),
            Err(Doubt::Ct) => problems.push(t!("Fila {row}: el Ct de {code} no es válido o no tiene un positivo.")),
            Ok(found) => {
                line.write(found);
                filled += 1;
            }
        }
    }
    (filled, problems)
}

/// The template to fill and the file already filled.
#[component]
fn FromFile(lines: Vec<Line>, shipment: Option<Uuid>, more: RwSignal<bool>) -> impl IntoView {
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
                    if lines.iter().any(|line| untrack(|| !line.ct.get().is_empty() || !line.dengue.get().is_empty())) {
                        more.set(true);
                    }
                    let hidden = problems.len().saturating_sub(PROBLEMS);
                    problems.truncate(PROBLEMS);
                    if hidden > 0 {
                        problems.push(t!("Y {}.", count(hidden, t!("fila más"), t!("filas más"))));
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
    #[prop(optional)] asks_dengue: bool,
    saved: Callback<()>,
    close: Callback<()>,
) -> impl IntoView {
    let sending = Sending::new(work().state);
    let tested = RwSignal::new(dates::today().to_string());
    let is_only_dengue = list.iter().all(|sample| sample.pending() == 0);
    // They have nothing else to say.
    let needs_more = list.iter().any(|sample| sample.pending() == 0);
    let more = RwSignal::new(asks_dengue || needs_more);
    let lines: Vec<Line> = list.into_iter().map(Line::new).collect();
    let fields = lines.iter().cloned().map(|line| view! { <Fields line more /> }).collect_view();
    let for_file = lines.clone();
    let submit = move || {
        let tests = lines.iter().map(|line| untrack(|| line.read(more.get()))).collect::<Result<Vec<_>, _>>();
        let tests = match tests {
            Ok(tests) => tests,
            Err(code) => return sending.message.set(api::explain(code)),
        };
        let Some(tested_on) = dates::parse(&tested.get_untracked()) else { return };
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
                <FromFile lines=for_file shipment more />
                <TextField label=t!("Analizadas el") value=tested kind="date" />
                {(!needs_more)
                    .then(|| view! { <Check label=t!("Capturar también dengue y Ct") checked=more change=Callback::new(move |on| more.set(on)) /> })}
                {move || (more.get() && !is_only_dengue).then(|| view! { <p class="soft">{t!("Si hay varios positivos, escribe el Ct más bajo.")}</p> })}
                <ul class="answers">
                    {(!is_only_dengue)
                        .then(|| {
                            view! {
                                <li aria-hidden="true" class="soft">
                                    <span>{t!("Con Wolbachia")}</span>
                                    <span>{t!("Sin Wolbachia")}</span>
                                    <span></span>
                                </li>
                            }
                        })}
                    {fields}
                </ul>
            </Form>
        </Panel>
    }
}

#[component]
fn Fields(line: Line, more: RwSignal<bool>) -> impl IntoView {
    let (code, pending) = (line.sample.code.clone(), line.sample.pending());
    let Line { positive, negative, ct, dengue, dengue_ct, .. } = line.clone();
    let line = StoredValue::new(line);
    let of = move |ask: fn(&Line) -> bool| line.with_value(ask);
    let hint = move || {
        if positive.get().is_empty() || negative.get().is_empty() {
            return view! { <span class="soft">{t!("De {}", whole(pending))}</span> }.into_any();
        }
        match line.with_value(Line::invalid) {
            None => view! { <span class="problem">{t!("Son más de {}", whole(pending))}</span> }.into_any(),
            Some(invalid) => view! { <span class="soft">{super::invalid(invalid)}</span> }.into_any(),
        }
    };
    let mosquitoes = {
        let code = code.clone();
        // Without mosquitoes it can still say something about dengue.
        let is_required = move || !(more.get() && !dengue.get().is_empty() && of(Line::is_blank));
        let input = move |label: &str, value: RwSignal<String>| {
            view! {
                <input
                    type="number"
                    min="0"
                    max=pending.to_string()
                    required=is_required
                    aria-label=format!("{code}, {label}")
                    bind:value=value
                />
            }
        };
        (pending > 0).then(|| {
            view! {
                {input(t!("con Wolbachia"), positive)}
                {input(t!("sin Wolbachia"), negative)}
                <span role="status">{hint}</span>
            }
        })
    };
    let ct_field = {
        let code = code.clone();
        move |label: &'static str, value: RwSignal<String>, is_used: fn(&Line) -> bool| {
            let id = format!("{code}-{label}").replace(' ', "-");
            view! {
                <div class="field">
                    <label for=id.clone()>{label}</label>
                    <input
                        id=id
                        type="text"
                        inputmode="decimal"
                        aria-label=format!("{code}, {label}")
                        disabled=move || !of(is_used)
                        bind:value=value
                    />
                </div>
            }
        }
    };
    let knows_dengue = line.with_value(|line| line.sample.knows_dengue());
    let extra = move || {
        let ct_field = ct_field.clone();
        let id = format!("{code}-dengue");
        let options =
            Dengue::ALL.map(|one| view! { <option value=one.as_str()>{dengue_name(one)}</option> }).collect_view();
        let label = format!("{code}, dengue");
        view! {
            {(pending > 0).then(|| ct_field(t!("Ct Wolbachia"), ct, Line::is_positive))}
            {(!knows_dengue)
                .then(|| {
                    view! {
                        <div class="field">
                            <label for=id.clone()>"Dengue"</label>
                            <select id=id aria-label=label required=pending == 0 bind:value=dengue>
                                <option value="">{t!("No se buscó")}</option>
                                {options}
                            </select>
                        </div>
                        {ct_field(t!("Ct dengue"), dengue_ct, Line::has_dengue)}
                    }
                })}
        }
    };
    let (name, quadrant) = line.with_value(|line| (line.sample.code.clone(), line.sample.quadrant_code.clone()));
    view! {
        <li>
            <span class="two">
                <span class="code">{name}</span>
                <span class="soft">{t!("Cuadrante {quadrant}")}</span>
            </span>
            {mosquitoes}
            {move || more.get().then(|| view! { <div class="extra">{extra()}</div> })}
        </li>
    }
}
