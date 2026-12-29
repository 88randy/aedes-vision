//! One visit: what happened, whether there are eggs, and which bag.

use crate::feedback::tell;
use crate::words::t;
use aedes_domain::{
    field::{FieldPoint, FieldSupply, Left, LeftPaddle, Outcome, Used},
    phone::{Done, Phone, SaveVisit, Stop, Today},
};
use leptos::{prelude::*, task::spawn_local};
use serde_json::json;

use super::{
    Problem,
    bridge::{self, call, explain},
    home::{Directions, outcome_name},
    pieces::{ADD, BROKEN, Choice, HOUSE, MISSING, PADDLE, Place, Saved, TAKE},
    shared,
};
use crate::{
    dates,
    inventory::amount,
    measures::{count, number},
};

#[derive(Clone, Copy, PartialEq)]
enum Result {
    Collected,
    Closed,
    Installed,
    Damaged,
    Lost,
    Removed,
}

#[component]
pub fn Visit(stop: Stop, working: bool) -> impl IntoView {
    let shared = shared();
    let point = stop.point;
    let form_point = point.clone();
    let rejected = stop.done.as_ref().filter(|d| d.problem.is_some()).cloned();
    let finished = stop.done.clone().filter(|d| d.problem.is_none());
    // A closed house can be tried again; a collected paddle cannot.
    let again = RwSignal::new(false);
    let is_final = finished.as_ref().is_some_and(|d| !matches!(d.outcome, Some(Outcome::Closed)));
    let body = move || {
        match (&finished, again.get()) {
        (Some(done), false) => view! {
            <Saved text=outcome_name(done) />
            <footer>
                {(!is_final && working)
                    .then(|| {
                        view! { <button class="primary" on:click=move |_| again.set(true)>{t!("Visitar otra vez")}</button> }
                    })}
                <button class="quiet" on:click=move |_| shared.back()>{t!("Volver")}</button>
            </footer>
        }
        .into_any(),
        _ if !working && rejected.is_none() => view! {
            <footer>
                <Problem />
                <button class="primary" disabled=shared.busy on:click=move |_| shared.start_workday()>{t!("Iniciar jornada")}</button>
                <button class="quiet" on:click=move |_| shared.back()>{t!("Volver")}</button>
            </footer>
        }
        .into_any(),
        _ => view! { <Form point=form_point.clone() rejected=rejected.clone() /> }.into_any(),
    }
    };
    view! {
        <main class="phone">
            <div class="title">
                <div class="two"><h1>{point.name}</h1><span class="code soft">{point.code}</span></div>
                <Directions latitude=point.latitude longitude=point.longitude />
            </div>
            {body}
        </main>
    }
}

/// The ovitrap and the paddle that should be there.
#[component]
fn There(point: FieldPoint) -> impl IntoView {
    let trap = point.trap.map(|code| t!("Ovitrampa {code}"));
    let paddle = point.paddle.map(|paddle| {
        let days = (dates::today() - dates::day_of(paddle.since)).whole_days().max(0) as usize;
        let name = paddle.code.map_or(t!("Papeleta").to_owned(), |code| t!("Papeleta {code}"));
        match days {
            0 => t!("{name}, puesta hoy"),
            days => t!("{name}, puesta hace {}", count(days, t!("día"), t!("días"))),
        }
    });
    (trap.is_some() || paddle.is_some()).then(|| {
        view! {
            <p class="there">
                {trap.map(|text| view! { <strong>{text}</strong> })}
                {paddle.map(|text| view! { <span class="soft">{text}</span> })}
            </p>
        }
    })
}

/// A label that is scanned, or typed when the camera cannot read it.
#[component]
fn Code(id: &'static str, label: &'static str, value: RwSignal<String>) -> impl IntoView {
    view! {
        <div class="field">
            <label for=id>{label}</label>
            <div class="with-scan">
                <input id=id autocomplete="off" autocapitalize="characters" bind:value=value />
                <button type="button" class="secondary" aria-label=t!("Escanear {}", label.to_lowercase()) on:click=move |_| scan_into(value, None)>
                    {t!("Escanear")}
                </button>
            </div>
        </div>
    }
}

/// Without a camera the code can still be typed.
fn scan_into(value: RwSignal<String>, typing: Option<RwSignal<bool>>) {
    let shared = shared();
    shared.problem.set("");
    spawn_local(async move {
        match bridge::scan().await {
            Ok(Some(code)) => _ = value.try_set(code.trim().to_uppercase()),
            Ok(None) => {}
            Err(code) => {
                shared.problem.set(explain(&code));
                if let Some(typing) = typing {
                    typing.try_set(true);
                }
            }
        }
    });
}

#[component]
fn YesNo(id: &'static str, question: &'static str, answer: RwSignal<Option<bool>>) -> impl IntoView {
    let choice = move |value: bool, text: &'static str| {
        let chosen = Signal::derive(move || answer.get() == Some(value));
        view! { <Choice text chosen choose=Callback::new(move |()| answer.set(Some(value))) /> }
    };
    view! {
        <div class="field">
            <h2 id=id>{question}</h2>
            <div class="pair" role="group" aria-labelledby=id>{choice(true, t!("Sí"))}{choice(false, t!("No"))}</div>
        </div>
    }
}

type Amounts = Vec<(FieldSupply, RwSignal<i32>)>;

#[component]
fn Supplies(amounts: StoredValue<Amounts>) -> impl IntoView {
    let rows = amounts
        .get_value()
        .into_iter()
        .map(|(supply, quantity)| {
            let name = supply.name.clone();
            let less = t!("Menos {name}");
            let more = t!("Más {name}");
            view! {
                <li>
                    <span class="two">
                        <span>{name}</span>
                        <span class="soft">{t!("Llevas {}", amount(supply.left.max(0), supply.unit))}</span>
                    </span>
                    <span class="stepper">
                        <button
                            type="button"
                            aria-label=less
                            disabled=move || quantity.get() == 0
                            on:click=move |_| quantity.update(|n| *n -= 1)
                        >
                            "\u{2212}"
                        </button>
                        <output>{quantity}</output>
                        <button type="button" aria-label=more on:click=move |_| quantity.update(|n| *n += 1)>"+"</button>
                    </span>
                </li>
            }
        })
        .collect_view();
    let told = move || {
        let used: Vec<_> = amounts.with_value(|all| {
            all.iter()
                .filter(|(_, n)| n.get() > 0)
                .map(|(s, n)| format!("{}: {}", s.name, number(n.get().unsigned_abs() as usize)))
                .collect()
        });
        if used.is_empty() { t!("Nada").to_owned() } else { used.join(", ") }
    };
    view! {
        <details class="supplies">
            <summary><span class="two"><strong>{t!("Insumos usados")}</strong><span class="soft">{told}</span></span></summary>
            <ul>{rows}</ul>
        </details>
    }
}

/// The lots this person carries, starting with what this visit had or what the last one used.
fn amounts(today: &Today, had: &[Used], usual: &[Used]) -> Amounts {
    let start = if had.is_empty() { usual } else { had };
    let of = |lot| start.iter().find(|u| u.lot_id == lot).map_or(0, |u| u.quantity);
    let kept = today.supplies.iter().filter(|s| s.left > 0 || had.iter().any(|u| u.lot_id == s.lot_id));
    kept.map(|s| (s.clone(), RwSignal::new(of(s.lot_id)))).collect()
}

#[component]
fn Form(point: FieldPoint, rejected: Option<Done>) -> impl IntoView {
    let shared = shared();
    let point_id = point.id;
    let known = point.trap.is_some();
    let corrects = rejected.as_ref().and_then(|d| d.visit);
    let problem = rejected.as_ref().and_then(|d| d.problem.clone()).unwrap_or_default();
    let reason = rejected.as_ref().and_then(|d| d.problem.as_deref()).map(explain);
    let before = rejected.unwrap_or_default();
    let (result, eggs, bag) = match before.outcome {
        Some(Outcome::Collected { has_eggs, bag_code }) => (Some(Result::Collected), Some(has_eggs), bag_code),
        Some(Outcome::Closed) => (Some(Result::Closed), None, String::new()),
        Some(Outcome::Damaged) => (Some(Result::Damaged), None, String::new()),
        Some(Outcome::Lost) => (Some(Result::Lost), None, String::new()),
        Some(Outcome::Installed) => (Some(Result::Installed), None, String::new()),
        Some(Outcome::Removed) => (Some(Result::Removed), None, String::new()),
        None => (None, None, String::new()),
    };
    // What the server did not accept has to be written again; the rest stays.
    let keep = |code: String, wrong: &[&str]| if wrong.contains(&problem.as_str()) { String::new() } else { code };
    let bag = keep(bag, &["bag_used", "not_a_bag", "invalid_code_format", "same_label"]);
    let trap =
        keep(before.left.trap_code.clone().unwrap_or_default(), &["not_a_trap", "invalid_code_format", "same_label"]);
    let paddle = before.left.new_paddle().1.unwrap_or_default().to_owned();
    let paddle = keep(paddle, &["paddle_used", "not_a_paddle", "invalid_code_format", "same_label"]);
    let is_replaced = matches!(result, Some(Result::Damaged | Result::Lost)).then_some(!trap.is_empty());

    let new_paddle = RwSignal::new(Some(before.left.paddle != Some(LeftPaddle::None)));
    let another = RwSignal::new(is_replaced);
    let other_trap = RwSignal::new(!trap.is_empty());
    let result = RwSignal::new(result);
    let eggs = RwSignal::new(eggs);
    let (bag, trap, paddle) = (RwSignal::new(bag), RwSignal::new(trap), RwSignal::new(paddle));
    let typing = RwSignal::new(false);
    let (collecting, installing) = shared.phone.with_untracked(|phone| match phone {
        Some(Phone::Ready(today)) => (
            amounts(today, &before.supplies, &today.usual.collecting),
            amounts(today, &before.supplies, &today.usual.installing),
        ),
        _ => Default::default(),
    });
    let has_supplies = !collecting.is_empty();
    let (collecting, installing) = (StoredValue::new(collecting), StoredValue::new(installing));

    let place = Place::look(corrects.is_none());

    // Another ovitrap stays in place of the damaged or lost one.
    let brings = Memo::new(move |_| match result.get() {
        Some(Result::Installed) => true,
        Some(Result::Damaged | Result::Lost) => another.get() == Some(true),
        _ => false,
    });
    let is_collected = move || result.get() == Some(Result::Collected);
    let is_empty = |code: RwSignal<String>| code.get().trim().is_empty();
    let outcome = move || {
        let answered = another.get().is_some();
        Some(match result.get()? {
            Result::Closed => Outcome::Closed,
            Result::Removed => Outcome::Removed,
            Result::Installed if !is_empty(trap) => Outcome::Installed,
            Result::Damaged if answered && !(brings.get() && is_empty(trap)) => Outcome::Damaged,
            Result::Lost if answered && !(brings.get() && is_empty(trap)) => Outcome::Lost,
            Result::Collected if !is_empty(bag) => Outcome::Collected { has_eggs: eggs.get()?, bag_code: bag.get() },
            _ => return None,
        })
    };
    // The label without which the visit cannot be saved.
    let missing = Memo::new(move |_| {
        if is_collected() && eggs.get().is_some() && is_empty(bag) {
            Some((t!("Escanear bolsa"), bag))
        } else if brings.get() && is_empty(trap) {
            Some((t!("Escanear ovitrampa"), trap))
        } else {
            None
        }
    });
    let save = move |_| {
        let Some(outcome) = outcome() else { return };
        // Fields that are no longer on screen say nothing.
        let leaves = is_collected() || brings.get();
        let trap_code = (brings.get() || is_collected() && (!known || other_trap.get())).then(|| trap.get());
        let paddle = leaves.then(|| match new_paddle.get() {
            Some(false) => LeftPaddle::None,
            _ => LeftPaddle::New(Some(paddle.get())),
        });
        let amounts = if is_collected() { collecting } else { installing };
        let supplies = if leaves {
            amounts.with_value(|all| all.iter().map(|(s, n)| Used { lot_id: s.lot_id, quantity: n.get() }).collect())
        } else {
            Vec::new()
        };
        shared.run(async move {
            let location = place.now().await;
            let left = Left { trap_code, paddle };
            let visit = SaveVisit { point_id, corrects, outcome, left, supplies, location };
            call::<()>("save_visit", &json!({ "today": dates::today(), "visit": visit })).await?;
            shared.finish().await;
            let located = location.is_some() || corrects.is_some();
            tell(if located { t!("Visita guardada") } else { t!("Visita guardada sin ubicación") });
            Ok(())
        });
    };
    let choice = move |value: Result, icon: &'static str, text: &'static str| {
        let chosen = Signal::derive(move || result.get() == Some(value));
        let choose = Callback::new(move |()| {
            result.set(Some(value));
            shared.problem.set("");
        });
        view! { <Choice text chosen choose icon /> }
    };
    view! {
        {reason.map(|text| view! { <p class="problem">{text}</p> })}
        <There point />
        <div class="choices tiles" role="group" aria-label=t!("Qué pasó")>
            {choice(Result::Collected, PADDLE, t!("Papeleta recolectada"))}
            {choice(Result::Closed, HOUSE, t!("Casa cerrada"))}
            {(!known).then(|| choice(Result::Installed, ADD, t!("Instalé la ovitrampa")))}
            {choice(Result::Damaged, BROKEN, t!("Ovitrampa dañada"))}
            {choice(Result::Lost, MISSING, t!("No encontré la ovitrampa"))}
            {known.then(|| choice(Result::Removed, TAKE, t!("Retiré la ovitrampa")))}
        </div>
        <Show when=is_collected>
            <YesNo id="eggs" question=t!("¿Tiene huevos?") answer=eggs />
            <Show when=move || !bag.get().is_empty() || typing.get()>
                <div class="field">
                    <label for="bag">{t!("Bolsa")}</label>
                    <input id="bag" autocomplete="off" autocapitalize="characters" bind:value=bag />
                </div>
            </Show>
        </Show>
        <Show when=move || matches!(result.get(), Some(Result::Damaged | Result::Lost))>
            <YesNo id="another" question=t!("¿Dejaste otra ovitrampa?") answer=another />
        </Show>
        <Show when=move || brings.get()>
            <Code id="trap" label=t!("Ovitrampa nueva") value=trap />
        </Show>
        <Show when=move || (is_collected() && !is_empty(bag)) || brings.get()>
            <YesNo id="paddle-stays" question=t!("¿Pusiste papeleta nueva?") answer=new_paddle />
            <Show when=move || new_paddle.get() == Some(true)>
                <Code id="paddle" label=t!("Papeleta (opcional)") value=paddle />
            </Show>
            <Show when=move || is_collected() && (!known || other_trap.get())>
                <Code id="trap-there" label=t!("Ovitrampa (opcional)") value=trap />
            </Show>
            <Show when=move || is_collected() && known && !other_trap.get()>
                <button class="quiet" on:click=move |_| other_trap.set(true)>{t!("La ovitrampa es otra")}</button>
            </Show>
            {move || has_supplies.then(|| view! { <Supplies amounts=if is_collected() { collecting } else { installing } /> })}
        </Show>
        <footer>
            <Problem />
            <p role="status">{move || place.message()}</p>
            {move || match missing.get() {
                Some((text, code)) => {
                    let is_bag = is_collected();
                    view! {
                        <button class="primary" on:click=move |_| scan_into(code, is_bag.then_some(typing))>{text}</button>
                        <Show when=move || is_bag && !typing.get()>
                            <button class="quiet" on:click=move |_| typing.set(true)>{t!("Escribir el código")}</button>
                        </Show>
                    }
                        .into_any()
                }
                None => {
                    view! {
                        <button class="primary" disabled=move || outcome().is_none() || shared.busy.get() on:click=save>
                            {t!("Guardar visita")}
                        </button>
                    }
                        .into_any()
                }
            }}
            <button class="quiet" disabled=shared.busy on:click=move |_| shared.back()>{t!("Volver")}</button>
        </footer>
    }
}
