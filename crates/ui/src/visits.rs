//! One screen to plan the week: which points have a visit, whose, and when.

use std::collections::{HashMap, HashSet};

use aedes_domain::points::{Assignment, AssignmentsSaved, FieldPerson, MAX_WEEKS, NewAssignments, Point};
use aedes_domain::releases::{MAX_RELEASE, NewReleasePlans};
use leptos::prelude::*;
use leptos_router::components::A;
use time::{Date, Duration};
use uuid::Uuid;

use crate::picker::{Choice, Picker};
use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, InCenter, PersonFilter, QuadrantFilter, Search},
    map::{Mark, PointMap},
    measures::count,
    parts::{CenterChoice, Check, Nothing, Remote, Sending, WeekChoice, matches, remote, work},
    points::{self, More, SHOWN},
};

/// Whether a point with these people this week is what the page looks for.
pub fn fits(state: Filter, person: Filter, people: &[Uuid]) -> bool {
    let is_wanted = match state.get().as_str() {
        "free" => people.is_empty(),
        "planned" => !people.is_empty(),
        _ => true,
    };
    let person = person.get();
    is_wanted && (person.is_empty() || people.iter().any(|id| id.to_string() == person))
}

#[component]
pub fn Visits() -> impl IntoView {
    let work = work();
    let points = points::load();
    let start = RwSignal::new(dates::this_week());
    let visits: Remote<Vec<Assignment>> = remote(work.state, move || {
        let (from, to) = (start.get(), start.get() + Duration::days(6));
        work.center().map(|id| format!("/api/assignments?center_id={id}&from={from}&to={to}"))
    });
    let selected = RwSignal::new(HashSet::<Uuid>::new());
    Effect::new(move |_| {
        work.center();
        selected.set(HashSet::new());
    });
    let toggle = Callback::new(move |id: Uuid| {
        selected.update(|set| {
            if !set.remove(&id) {
                set.insert(id);
            }
        });
    });
    let by_point = Memo::new(move |_| {
        let mut map = HashMap::<Uuid, Vec<Assignment>>::new();
        for visit in visits.value().unwrap_or_default() {
            map.entry(visit.point_id).or_default().push(visit);
        }
        map
    });
    let [text, quadrant, person, state] = ["text", "quadrant", "person", "state"].map(Filter::new);
    let filters = Filters::new([text, quadrant, person, state]);
    let of = InCenter::new(&[quadrant, person]);
    let shown = Memo::new(move |_| {
        let (search, by_point) = (text.get(), by_point.get());
        // Nobody knows which are free until the visits are here.
        let is_known = visits.value().is_some();
        points
            .value()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.is_active && matches(&search, &p.code, &p.name) && quadrant.takes(p.quadrant_id))
            .filter(|p| {
                let people: Vec<_> = by_point.get(&p.id).into_iter().flatten().map(|visit| visit.person_id).collect();
                !is_known || fits(state, person, &people)
            })
            .collect::<Vec<Point>>()
    });
    let marks = Memo::new(move |_| {
        let (selected, by_point) = (selected.get(), by_point.get());
        let look = |id| match (selected.contains(id), by_point.contains_key(id)) {
            (true, _) => "selected",
            (_, true) => "assigned",
            _ => "free",
        };
        shown
            .get()
            .iter()
            .map(|p| Mark {
                id: p.id.to_string(),
                code: p.code.clone(),
                lat: p.latitude,
                lon: p.longitude,
                look: look(&p.id),
            })
            .collect::<Vec<_>>()
    });
    let pick = Callback::new(move |id: String| {
        if let Ok(id) = id.parse() {
            toggle.run(id);
        }
    });
    let all = Signal::derive(move || {
        let (shown, selected) = (shown.get(), selected.get());
        !shown.is_empty() && shown.iter().all(|p| selected.contains(&p.id))
    });
    let toggle_all = Callback::new(move |on| {
        // The ones chosen with another filter stay.
        let ids: Vec<Uuid> = shown.with_untracked(|shown| shown.iter().map(|p| p.id).collect());
        selected.update(|set| if on { set.extend(ids) } else { set.retain(|id| !ids.contains(id)) });
    });

    let plan = move || {
        view! {
            {move || visits.problem().map(|text| view! { <p class="message" role="alert">{text}</p> })}
            <PointMap marks pick />
            <FilterBar filters>
                <Search filter=text label=t!("Buscar punto") placeholder=t!("Buscar por código o nombre") />
                <QuadrantFilter of filter=quadrant />
                <PersonFilter of filter=person label=t!("Asignado a") />
                <Few label=t!("Estado") filter=state options=[("free", t!("Sin visita")), ("planned", t!("Con visita"))] />
            </FilterBar>
            <div class="rows">
                <div class="row"><Check label=t!("Elegir todos") checked=all change=toggle_all /></div>
                <ul>
                    <For each=move || shown.get().into_iter().take(SHOWN) key=|p| p.id let:point>
                        <PointRow point selected toggle by_point visits />
                    </For>
                </ul>
            </div>
            {move || view! { <More total=shown.get().len() /> }}
            <Show when=move || !selected.get().is_empty()>
                <Assign selected start saved=Callback::new(move |()| visits.reload()) />
            </Show>
        }
    };
    view! {
        <header class="title">
            <h1>{t!("Visitas")}</h1>
            <div class="actions"><CenterChoice /><WeekChoice start /></div>
        </header>
        {move || {
            points
                .show(move |list| {
                    if list.iter().any(|p| p.is_active) {
                        plan().into_any()
                    } else {
                        view! { <NextStep text=t!("Este centro todavía no tiene puntos.") href="/puntos" link=t!("Ir a Puntos") /> }
                            .into_any()
                    }
                })
                .into_any()
        }}
    }
}

#[component]
pub fn NextStep(text: &'static str, href: &'static str, link: &'static str) -> impl IntoView {
    view! {
        <Nothing text>
            {work().is_admin().then(|| view! { <A href=href attr:class="primary">{link}</A> })}
        </Nothing>
    }
}

#[component]
fn PointRow(
    point: Point,
    selected: RwSignal<HashSet<Uuid>>,
    toggle: Callback<Uuid>,
    by_point: Memo<HashMap<Uuid, Vec<Assignment>>>,
    visits: Remote<Vec<Assignment>>,
) -> impl IntoView {
    let sending = Sending::new(work().state);
    let id = point.id;
    let cancel = move |visit: Uuid| {
        let request = async move { api::post::<()>(&format!("/api/assignments/{visit}/cancel"), &()).await };
        sending.run(request, move |()| {
            visits.reload();
            tell(t!("Visita cancelada"));
        });
    };
    let assigned = move || {
        // "Sin visita" is only true once the visits are here.
        visits.value()?;
        let list = by_point.get().get(&id).cloned().unwrap_or_default();
        if list.is_empty() {
            return Some(view! { <span class="soft">{t!("Sin visita")}</span> }.into_any());
        }
        let list = list
            .into_iter()
            .map(|visit| {
                let text = format!("{}, {}", visit.person_name, dates::day(visit.due_on));
                let label = t!("Quitar visita de {text}");
                view! {
                    <span class="visit">
                        {text}
                        <button class="quiet" aria-label=label disabled=sending.busy on:click=move |_| cancel(visit.id)>
                            {t!("Quitar")}
                        </button>
                    </span>
                }
            })
            .collect_view();
        Some(list.into_any())
    };
    view! {
        <li class="row pick">
            <label class="check">
                <input
                    type="checkbox"
                    prop:checked=move || selected.get().contains(&id)
                    on:change=move |_| toggle.run(id)
                />
                <span class="two"><span>{point.name}</span><span class="code soft">{point.code}</span></span>
            </label>
            <span class="end">
                {assigned}
                <span class="problem" role="alert">{sending.message}</span>
            </span>
        </li>
    }
}

/// Stays at the bottom while there are points selected. Releases also need how many capsules.
#[component]
pub fn Assign(
    selected: RwSignal<HashSet<Uuid>>,
    start: RwSignal<Date>,
    saved: Callback<()>,
    #[prop(optional)] releases: bool,
) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let people: Remote<Vec<FieldPerson>> =
        remote(work.state, move || work.center().map(|id| format!("/api/centers/{id}/field-people")));
    let person = RwSignal::new(String::new());
    let today = dates::today();
    let date = RwSignal::new(start.get_untracked().max(today).to_string());
    // The day is always of the week on screen.
    Effect::new(move |_| {
        let start = start.get();
        if dates::parse(&date.get_untracked()).is_none_or(|day| dates::week_of(day) != start) {
            date.set(start.max(today).to_string());
        }
    });
    let weeks = RwSignal::new(1_u8);
    let quantity = RwSignal::new(String::new());
    let (one, many) = if releases { (t!("liberación"), t!("liberaciones")) } else { (t!("visita"), t!("visitas")) };
    let notice = RwSignal::new(String::new());

    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let (Some(center_id), Some(person_id), Some(due_on)) =
            (work.center(), person.get_untracked().parse::<Uuid>().ok(), dates::parse(&date.get_untracked()))
        else {
            return;
        };
        let point_ids = selected.get_untracked().into_iter().collect();
        let weeks = weeks.get_untracked();
        let quantity = quantity.get_untracked().trim().parse().unwrap_or(0);
        let request = async move {
            if releases {
                let body = NewReleasePlans { center_id, point_ids, person_id, due_on, weeks, quantity };
                api::post::<AssignmentsSaved>("/api/release-plans", &body).await
            } else {
                let body = NewAssignments { center_id, point_ids, person_id, due_on, weeks };
                api::post::<AssignmentsSaved>("/api/assignments", &body).await
            }
        };
        sending.run(request, move |result| {
            start.set(dates::week_of(due_on));
            saved.run(());
            if result.skipped == 0 {
                selected.set(HashSet::new());
                tell(t!("Se asignaron {}.", count(result.created, one, many)));
            } else {
                notice.set(t!(
                    "Se asignaron {}. {} ya tenían {one} ese día y quedaron igual.",
                    count(result.created, one, many),
                    count(result.skipped, t!("punto"), t!("puntos")),
                ));
            }
        });
    };
    let nobody = move || people.value().is_some_and(|list| list.is_empty());
    let choices = Signal::derive(move || {
        let people = people.value().unwrap_or_default().into_iter();
        people.map(|p| Choice::new(p.id, p.display_name)).collect::<Vec<_>>()
    });
    let repeat = (2..=MAX_WEEKS)
        .map(|n| view! { <option value=n.to_string()>{t!("Cada semana, {n} semanas")}</option> })
        .collect_view();
    view! {
        <form class="assign" on:submit=submit>
            <strong aria-live="polite">{move || count(selected.get().len(), t!("punto elegido"), t!("puntos elegidos"))}</strong>
            <Picker
                label=t!("Persona")
                choices
                value=person
                pick=Callback::new(move |id| person.set(id))
                empty=t!("Elige a la persona")
                required=true
                bare=true
            />
            <input type="date" aria-label=t!("Fecha") required min=today.to_string() bind:value=date />
            <select aria-label=t!("Repetir") on:change=move |e| weeks.set(event_target_value(&e).parse().unwrap_or(1))>
                <option value="1">{t!("Solo ese día")}</option>
                {repeat}
            </select>
            {releases
                .then(|| {
                    view! {
                        <input
                            type="number"
                            min="1"
                            max=MAX_RELEASE.to_string()
                            required
                            aria-label=t!("Cápsulas por punto")
                            placeholder=t!("Cápsulas por punto")
                            bind:value=quantity
                        />
                    }
                })}
            <button class="primary" disabled=sending.busy>{t!("Asignar {many}")}</button>
            <Show when=nobody>
                <p>{t!("Este centro no tiene personal de campo. Invita a alguien desde Personas.")}</p>
            </Show>
            <p class="problem" role="alert">{sending.message}</p>
            <p role="status">{notice}</p>
        </form>
    }
}
