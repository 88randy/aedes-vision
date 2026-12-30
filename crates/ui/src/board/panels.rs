//! What opens from the board: moving one card, someone's days, sharing, repeating a week and the changes.

use aedes_domain::{
    board::{
        Absence, AbsenceKind, Board, Change, ChangeLine, CopiedWeek, CopyWeek, Free, Move, NewAbsence, Slot, Source,
        Work,
    },
    points::MAX_WEEKS,
    releases::MAX_RELEASE,
};
use leptos::prelude::*;
use leptos_router::components::A;
use time::{Date, Duration};
use uuid::Uuid;

use super::{Desk, Open, absence_name, map::Where, points, quadrant, work_name};
use crate::words::t;
use crate::{
    api, dates,
    feedback::{tell, tell_with_undo},
    filters::{Few, Filter, FilterBar, Filters, InCenter, Pages, Period, PersonFilter, QuadrantFilter},
    measures::count,
    parts::{Form, Panel, Sending, work},
};

pub fn view(desk: Desk, open: Open) -> AnyView {
    // The panel shows the board of the moment in which it opened.
    let Some(board) = desk.board.get_untracked() else { return ().into_any() };
    let close = Callback::new(move |()| desk.open.set(None));
    match open {
        Open::Card(source, to) => view! { <MoveCard desk board source to close /> }.into_any(),
        Open::Person(id) => view! { <PersonWeek desk id close /> }.into_any(),
        Open::Share => view! { <Share desk board close /> }.into_any(),
        Open::Repeat => view! { <Repeat desk board close /> }.into_any(),
        Open::Changes => view! { <Changes desk close /> }.into_any(),
    }
}

fn amount(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

#[component]
fn MoveCard(desk: Desk, board: Board, source: Source, to: Option<Slot>, close: Callback<()>) -> impl IntoView {
    let available = board.available(source);
    let person = RwSignal::new(to.or(source.slot).map(|slot| slot.person_id));
    let day = RwSignal::new(to.or(source.slot).map(|slot| slot.due_on));
    let how_many = RwSignal::new(available.to_string());
    let is_part = RwSignal::new(false);
    let is_release = source.work == Work::Release;
    let known = match source.slot {
        None => board.free.iter().find(|f| f.source() == source).and_then(|f| f.quantity),
        Some(_) => board.groups.iter().find(|g| g.source == source).and_then(|g| g.quantity),
    };
    let capsules = RwSignal::new(known.map(|n| n.to_string()).unwrap_or_default());
    // Already on the board with different amounts, so leaving it empty keeps them.
    let needs_capsules = is_release && source.slot.is_none();
    let slot = move || Some(Slot { person_id: person.get()?, due_on: day.get()? });
    let title = format!("{}, {}", desk.code(source), work_name(source.work).to_lowercase());
    let board = StoredValue::new(board);

    let choose = move |id: Uuid| {
        person.set(Some(id));
        board.with_value(|board| {
            let keeps = day.get_untracked().is_some_and(|due_on| board.accepts(Slot { person_id: id, due_on }));
            if !keeps {
                day.set(board.best_day(source, id));
            }
        });
    };
    let people = board.with_value(|board| {
        let own = board.people.iter().filter(|p| p.is_active).map(|p| {
            let id = p.id;
            let total: i32 = board.days().map(|due_on| board.load(Slot { person_id: id, due_on })).sum();
            let is_free = board.days().any(|due_on| board.accepts(Slot { person_id: id, due_on }));
            view! {
                <label class="choice who-choice">
                    <input
                        type="radio"
                        name="person"
                        disabled=!is_free
                        prop:checked=move || person.get() == Some(id)
                        on:change=move |_| choose(id)
                    />
                    <span>{p.name.clone()}</span>
                    <span class="soft">{if is_free { points(total) } else { t!("No está").to_owned() }}</span>
                </label>
            }
        });
        own.collect_view()
    });
    let days = move || {
        let id = person.get()?;
        Some(board.with_value(|board| {
            let days = board.days().map(|due_on| {
                let slot = Slot { person_id: id, due_on };
                let load = match board.absence(slot) {
                    Some(kind) => absence_name(kind).to_owned(),
                    None => points(board.load(slot)),
                };
                view! {
                    <label class="choice day-choice">
                        <input
                            type="radio"
                            name="day"
                            disabled=!board.accepts(slot)
                            prop:checked=move || day.get() == Some(due_on)
                            on:change=move |_| day.set(Some(due_on))
                        />
                        <span>{dates::day(due_on)}</span>
                        <span class="soft">{load}</span>
                    </label>
                }
            });
            view! {
                <fieldset>
                    <legend>{t!("Día")}</legend>
                    <div class="choices">{days.collect_view()}</div>
                </fieldset>
            }
        }))
    };
    let limit = move || {
        if !is_part.get() {
            return available;
        }
        how_many.get().trim().parse::<i32>().unwrap_or(0).clamp(0, available)
    };
    let result = move || {
        let slot = slot()?;
        let before = board.with_value(|board| board.load(slot));
        let after = if source.slot == Some(slot) { before } else { before + limit() };
        let text = t!("Ese día quedaría con {}.", points(after));
        Some(view! { <p class="soft" role="status">{text}</p> })
    };
    let is_ready = move || {
        slot().is_some_and(|slot| Some(slot) != source.slot && board.with_value(|b| b.accepts(slot))) && limit() > 0
    };
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let quantity = capsules.get_untracked().trim().parse().ok().filter(|_| is_release);
        if !untrack(is_ready) || (needs_capsules && quantity.is_none()) {
            return;
        }
        let limit = Some(untrack(limit)).filter(|n| *n < available);
        desk.open.set(None);
        desk.place(Move { source, to: untrack(slot), limit, quantity });
    };
    let remove = move |_| {
        desk.open.set(None);
        desk.place(Move { source, to: None, limit: None, quantity: None });
    };
    let part = move |text: String, about: &'static str, value: bool| {
        view! {
            <label class="check">
                <input type="radio" name="part" prop:checked=move || is_part.get() == value on:change=move |_| is_part.set(value) />
                <span class="two"><span>{text}</span><span class="soft">{about}</span></span>
            </label>
        }
    };
    let whole = match source.quadrant_id {
        Some(_) => t!("Todo el cuadrante, {}", points(available)),
        None => t!("Todos, {}", points(available)),
    };
    // One point has no parts.
    let amount = (available > 1).then(|| {
        view! {
            <fieldset>
                <legend>{t!("Cuánto")}</legend>
                {part(whole, t!("Incluye todas sus manzanas"), false)}
                {part(t!("Solo una parte").to_owned(), t!("Los puntos se toman por manzana"), true)}
                <Show when=move || is_part.get()>
                    <div class="field">
                        <label for="how-many">{t!("Cuántos puntos")}</label>
                        <input id="how-many" type="number" min="1" max=available.to_string() required bind:value=how_many />
                    </div>
                </Show>
            </fieldset>
        }
    });
    let by_point = if is_release { "/plan-liberaciones" } else { "/visitas" };
    view! {
        <Panel title close>
            <form class="stack" on:submit=submit>
                <Where desk source />
                {amount}
                <fieldset>
                    <legend>{t!("Persona")}</legend>
                    <div class="choices list">{people}</div>
                </fieldset>
                {days}
                {is_release
                    .then(|| {
                        view! {
                            <div class="field">
                                <label for="capsules">{t!("Cápsulas en cada punto")}</label>
                                <input
                                    id="capsules"
                                    type="number"
                                    min="1"
                                    max=MAX_RELEASE.to_string()
                                    required=needs_capsules
                                    bind:value=capsules
                                />
                            </div>
                        }
                    })}
                {result}
                <button class="primary" disabled=move || !is_ready()>
                    {move || match (source.slot.is_some(), limit()) {
                        (true, n) => t!("Mover {}", points(n)),
                        (false, n) => t!("Asignar {}", points(n)),
                    }}
                </button>
                {source.slot.is_some().then(|| view! { <button type="button" class="secondary" on:click=remove>{t!("Quitar de la semana")}</button> })}
                <A href=by_point attr:class="quiet">{t!("Elegir punto por punto")}</A>
            </form>
        </Panel>
    }
}

/// Days off, and what they still have on days when they are not there.
#[component]
fn PersonWeek(desk: Desk, id: Uuid, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let kind = RwSignal::new(AbsenceKind::Rest);
    let name = desk.board.with_untracked(|b| b.as_ref()?.person(id).map(|p| p.name.clone())).unwrap_or_default();
    let today = desk.board.with_untracked(|b| b.as_ref().map(|b| b.start.max(b.today))).unwrap_or(Date::MIN);
    let from = RwSignal::new(today.to_string());
    let to = RwSignal::new(today.to_string());
    let is_active = desk.board.with_untracked(|b| b.as_ref()?.person(id).map(|p| p.is_active)).unwrap_or(false);
    let submit = move || {
        let read = |value: RwSignal<String>| dates::parse(&value.get_untracked());
        let Some((from, to)) = read(from).zip(read(to)) else { return };
        let body = NewAbsence { person_id: id, kind: kind.get_untracked(), from, to };
        sending.run(async move { api::post::<Uuid>("/api/absences", &body).await }, move |_| {
            desk.asked.reload();
            tell(t!("Días registrados"));
        });
    };
    let cancel = move |absence: Uuid| {
        let path = format!("/api/absences/{absence}/cancel");
        sending.run(async move { api::post::<()>(&path, &()).await }, move |()| {
            desk.asked.reload();
            tell(t!("Ausencia quitada"));
        });
    };
    let absences = move || {
        let own: Vec<Absence> =
            desk.board.with(|b| b.as_ref()?.person(id).map(|p| p.absences.clone())).unwrap_or_default();
        (!own.is_empty()).then(|| {
            let rows = own.into_iter().map(|absence| {
                let when = if absence.from == absence.to {
                    dates::day(absence.from)
                } else {
                    t!("{} al {}", dates::day(absence.from), dates::day(absence.to))
                };
                let label = t!("Quitar {} del {when}", absence_name(absence.kind).to_lowercase());
                view! {
                    <li class="row">
                        <span class="two"><span>{absence_name(absence.kind)}</span><span class="soft">{when}</span></span>
                        <button class="quiet" aria-label=label disabled=sending.busy on:click=move |_| cancel(absence.id)>
                            {t!("Quitar")}
                        </button>
                    </li>
                }
            });
            view! { <ul class="rows">{rows.collect_view()}</ul> }
        })
    };
    // Only what can still move: from today, and not done.
    let own = move |only_away: bool| {
        desk.board.with(|board| {
            let Some(board) = board else { return (Vec::new(), 0) };
            let is_active = board.person(id).is_some_and(|p| p.is_active);
            let groups = board.groups.iter().filter(|g| {
                let slot = g.source.slot.filter(|s| s.person_id == id && s.due_on >= board.today);
                g.pending() > 0 && slot.is_some_and(|s| !only_away || !is_active || board.absence(s).is_some())
            });
            groups.fold((Vec::new(), 0), |(mut sources, total), group| {
                sources.push(group.source);
                (sources, total + group.pending())
            })
        })
    };
    let hand_over = move |only_away: bool| {
        let (sources, _) = untrack(|| own(only_away));
        let moves = desk.board.with_untracked(|board| {
            let Some(board) = board else { return Vec::new() };
            let others: Vec<Uuid> = board.people.iter().filter(|p| p.is_active && p.id != id).map(|p| p.id).collect();
            board.share(&sources, &others)
        });
        if moves.is_empty() {
            desk.message.set(t!("Nadie más está disponible esta semana."));
        }
        desk.open.set(None);
        desk.send(moves, t!("Lo pendiente quedó repartido entre los demás.").to_owned());
    };
    let pending = move || {
        let ((_, away), (_, all)) = (own(true), own(false));
        view! {
            {(away > 0)
                .then(|| {
                    view! {
                        <div class="card">
                            <p>{t!("Tiene {} en días que no estará.", points(away))}</p>
                            <button class="primary" on:click=move |_| hand_over(true)>{t!("Repartir entre los demás")}</button>
                        </div>
                    }
                })}
            {(all > away)
                .then(|| {
                    view! {
                        <button class="secondary" on:click=move |_| hand_over(false)>
                            {t!("Repartir todo lo pendiente, {}", points(all))}
                        </button>
                    }
                })}
        }
    };
    let kinds = AbsenceKind::ALL
        .map(|value| {
            view! {
                <label class="choice">
                    <input
                        type="radio"
                        name="kind"
                        prop:checked=move || kind.get() == value
                        on:change=move |_| kind.set(value)
                    />
                    <span>{absence_name(value)}</span>
                </label>
            }
        })
        .collect_view();
    view! {
        <Panel title=name close>
            <div class="stack">
                {pending}
                {is_active
                    .then(|| {
                        view! {
                            <h3>{t!("Días que no está")}</h3>
                            {absences}
                            <Form sending action=t!("Agregar") submit>
                                <div class="choices" role="group" aria-label=t!("Motivo")>{kinds}</div>
                                <div class="pair">
                                    <div class="field">
                                        <label for="away-from">{t!("Desde")}</label>
                                        <input id="away-from" type="date" required bind:value=from />
                                    </div>
                                    <div class="field">
                                        <label for="away-to">{t!("Hasta")}</label>
                                        <input id="away-to" type="date" required bind:value=to />
                                    </div>
                                </div>
                            </Form>
                        }
                    })}
            </div>
        </Panel>
    }
}

/// People with their points, before saying yes.
fn summary(people: Vec<(String, usize)>) -> impl IntoView {
    let rows = people.into_iter().map(|(name, amount)| {
        view! { <li class="row"><span>{name}</span><span class="soft">{count(amount, t!("punto"), t!("puntos"))}</span></li> }
    });
    view! { <ul class="rows">{rows.collect_view()}</ul> }
}

#[component]
fn Share(desk: Desk, board: Board, close: Callback<()>) -> impl IntoView {
    let only = desk.only.get_untracked();
    let free: Vec<&Free> = board.free.iter().filter(|f| only.is_none_or(|only| only == f.work)).collect();
    let sources: Vec<Source> = free.iter().map(|f| f.source()).collect();
    let everyone: Vec<Uuid> = board.people.iter().filter(|p| p.is_active).map(|p| p.id).collect();
    let moves = board.share(&sources, &everyone);
    let mut after = board.clone();
    moves.iter().for_each(|step| after.apply(step));
    let total = |board: &Board, id: Uuid| -> i32 {
        board.days().map(|due_on| board.load(Slot { person_id: id, due_on })).sum()
    };
    let people = board.people.iter().filter_map(|p| {
        let added = total(&after, p.id) - total(&board, p.id);
        (added > 0).then(|| (p.name.clone(), usize::try_from(added).unwrap_or(0)))
    });
    let people: Vec<_> = people.collect();
    let unknown: i32 = free.iter().filter(|f| f.work == Work::Release && f.quantity.is_none()).map(|f| f.points).sum();
    let left =
        after.free.iter().filter(|f| only.is_none_or(|only| only == f.work)).map(|f| f.points).sum::<i32>() - unknown;
    let is_empty = moves.is_empty();
    let accept = move |_| {
        desk.open.set(None);
        desk.send(moves.clone(), t!("El trabajo quedó repartido.").to_owned());
    };
    view! {
        <Panel title=t!("Repartir lo que falta") close>
            <div class="stack">
                <p>
                    {t!(
                        "Cada cuadrante va con quien lo tuvo antes. Los que nadie ha tenido van a los días con menos puntos, sin usar descansos.",
                    )}
                </p>
                {(!is_empty).then(|| summary(people))}
                {(left > 0)
                    .then(|| view! { <p class="notice">{t!("{} quedan sin asignar porque nadie está disponible.", points(left))}</p> })}
                {(unknown > 0)
                    .then(|| {
                        let text = t!(
                            "{} de liberación nunca han tenido cápsulas. Asígnalos una vez a mano para decir cuántas.",
                            points(unknown),
                        );
                        view! { <p class="notice">{text}</p> }
                    })}
                {(!is_empty).then(|| view! { <button class="primary" on:click=accept.clone()>{t!("Repartir")}</button> })}
            </div>
        </Panel>
    }
}

#[component]
fn Repeat(desk: Desk, board: Board, close: Callback<()>) -> impl IntoView {
    let state = work().state;
    let sending = Sending::new(state);
    let weeks = RwSignal::new(1_u8);
    let found = RwSignal::new(None::<CopiedWeek>);
    let (from, to) = (board.previous.unwrap_or(board.start), board.start);
    let ask = move |save: bool| {
        let center_id = desk.center.get_untracked();
        let weeks = weeks.get_untracked();
        async move {
            let body = CopyWeek { id: Uuid::now_v7(), center_id: center_id.unwrap_or_default(), from, to, weeks, save };
            api::post::<CopiedWeek>("/api/board/copy", &body).await.map(|copied| (body.id, copied))
        }
    };
    // The answer of another number of weeks is not worth showing.
    let asking = Sending::new(state);
    Effect::new(move |last: Option<u8>| {
        let asked = weeks.get();
        let is_busy = asking.busy.get();
        // Once for each number, also when it fails.
        if last == Some(asked) || is_busy {
            return last.unwrap_or(0);
        }
        asking.run(ask(false), move |(_, copied)| {
            if weeks.get_untracked() == asked {
                found.set(Some(copied));
            }
        });
        asked
    });
    let submit = move || {
        sending.run(ask(true), move |(id, _)| {
            desk.open.set(None);
            desk.asked.reload();
            tell_with_undo(t!("La semana quedó repetida."), move || desk.undo(id));
        });
    };
    let options = (1..=MAX_WEEKS)
        .map(|n| view! { <option value=n.to_string()>{count(usize::from(n), t!("semana"), t!("semanas"))}</option> })
        .collect_view();
    let last = move || to + Duration::weeks(i64::from(weeks.get()) - 1);
    let result = move || {
        found.get().map(|found| {
            let is_empty = found.people.is_empty();
            let people = found.people.into_iter().map(|(name, n)| (name, amount(n))).collect();
            view! {
                {if is_empty {
                    view! { <p class="notice">{t!("No hay nada nuevo que copiar.")}</p> }.into_any()
                } else {
                    summary(people).into_any()
                }}
                {(found.skipped > 0)
                    .then(|| {
                        let text = t!(
                            "{} no se copian: el día ya pasó, ya tienen a alguien o la persona no está.",
                            count(amount(found.skipped), t!("visita o liberación"), t!("visitas o liberaciones")),
                        );
                        view! { <p class="soft">{text}</p> }
                    })}
            }
        })
    };
    view! {
        <Panel title=t!("Repetir semana") close>
            <Form sending action=t!("Repetir") submit>
                <p>{t!("Copia a las mismas personas, días y cápsulas de la {}.", lower_first(&dates::week(from)))}</p>
                <div class="field">
                    <label for="weeks">{t!("Cuántas semanas")}</label>
                    <select id="weeks" on:change=move |e| weeks.set(event_target_value(&e).parse().unwrap_or(1))>
                        {options}
                    </select>
                    <span class="soft">{move || t!("Hasta la {}", lower_first(&dates::week(last())))}</span>
                </div>
                {result}
                <p class="message" role="alert">{asking.message}</p>
            </Form>
        </Panel>
    }
}

fn lower_first(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_lowercase().chain(letters).collect()).unwrap_or_default()
}

#[component]
fn Changes(desk: Desk, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let [from, to, kind, quadrant, person] = ["from", "to", "kind", "quadrant", "person"].map(Filter::here);
    let filters = Filters::new([from, to, kind, quadrant, person]);
    let of = InCenter::new(&[quadrant, person]);
    let changes: Pages<Change> = Pages::new(work(), move || {
        desk.center.get().map(|id| format!("/api/board/changes?center_id={id}{}", filters.query()))
    });
    let undo = move |id: Uuid| {
        sending.run(async move { api::post::<()>(&format!("/api/board/changes/{id}/undo"), &()).await }, move |()| {
            changes.reload();
            desk.asked.reload();
            tell(t!("Todo quedó como estaba"));
        });
    };
    let row = move |change: Change| {
        let id = change.id;
        let lines = change.lines.iter().map(|line| view! { <span>{say(line)}</span> }).collect_view();
        let end = if change.is_undone {
            view! { <span class="badge">{t!("Deshecho")}</span> }.into_any()
        } else {
            view! { <button class="quiet" disabled=sending.busy on:click=move |_| undo(id)>{t!("Deshacer")}</button> }
                .into_any()
        };
        view! {
            <li class="row" class:is-void=change.is_undone>
                <span class="two">
                    {lines} <span class="soft">{format!("{}, {}", change.by, dates::moment(change.at))}</span>
                </span>
                {end}
            </li>
        }
    };
    view! {
        <Panel title=t!("Cambios") close>
            <p class="message" role="alert">{sending.message}</p>
            <div class="stack">
            <FilterBar filters>
                <Few
                    label=t!("Qué se hizo")
                    filter=kind
                    options=[
                        ("assigned", t!("Se asignó")),
                        ("moved", t!("Se movió")),
                        ("removed", t!("Se quitó")),
                        ("copied", t!("Se repitió la semana")),
                    ]
                />
                <QuadrantFilter of filter=quadrant no_map=true />
                <PersonFilter of filter=person />
                <Period from to />
            </FilterBar>
            {changes.show(move |changes| {
                if changes.is_empty() && filters.any() {
                    return view! { <p>{t!("Ningún cambio coincide.")}</p> }.into_any();
                }
                if changes.is_empty() {
                    return view! { <p>{t!("Aquí aparece cada cambio, con quién lo hizo.")}</p> }.into_any();
                }
                view! { <ul class="rows">{changes.into_iter().map(row).collect_view()}</ul> }.into_any()
            })}
            </div>
        </Panel>
    }
}

/// `C-1, 12 visitas: de Leo, lun 4 ene, a Ana, mar 5 ene`
fn say(line: &ChangeLine) -> String {
    let what = match line.work {
        Work::Visit => count(amount(line.points), t!("visita"), t!("visitas")),
        Work::Release => count(amount(line.points), t!("liberación"), t!("liberaciones")),
    };
    let place = |named: &(String, Date)| format!("{}, {}", named.0, dates::day(named.1));
    let path = match (&line.from, &line.to) {
        (Some(from), Some(to)) => t!("de {} a {}", place(from), place(to)),
        (None, Some(to)) => t!("para {}", place(to)),
        (Some(from), None) => t!("ya no las tiene {}", place(from)),
        (None, None) => String::new(),
    };
    format!("{}, {what}: {path}", quadrant(line.code.as_deref()))
}
