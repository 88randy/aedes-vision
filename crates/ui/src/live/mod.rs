//! Where everyone is now, and the way of each person on a day, over one map.

mod replay;

use std::time::Duration as Wait;

use aedes_domain::{
    field::Outcome,
    results::{PendingStop, Seen, Stop, WorkdayRoute, WorkdaySummary},
};
use leptos::prelude::*;
use serde::Serialize;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;
use wasm_bindgen::JsCast;

use crate::words::t;
use crate::{
    dates,
    filters::{Few, Filter, FilterBar, Filters, Search},
    measures::{about, count},
    parts::{CenterChoice, Icon, Remote, Shape, Skeleton, initials, matches, remote, work},
    points,
};

type Place = (f64, f64);

/// The phone sends every minute.
const REFRESH: Wait = Wait::from_secs(15);
/// After this, the place is where the person was and not where they are.
const RECENT: Duration = Duration::minutes(10);

const BACK: &str = "M19 12H5M11 6l-6 6 6 6";
const PLAY: &str = "M8 5l11 7-11 7z";
const PAUSE: &str = "M8 5v14M16 5v14";
const CENTER: &str = "M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10ZM12 2v5M12 17v5M2 12h5M17 12h5";

fn now() -> OffsetDateTime {
    #[allow(clippy::cast_possible_truncation)]
    let nanoseconds = js_sys::Date::now() as i128 * 1_000_000;
    OffsetDateTime::from_unix_timestamp_nanos(nanoseconds).unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

/// `hace 4 min`
fn ago(passed: Duration) -> String {
    match passed.whole_minutes() {
        ..1 => t!("hace un momento").to_owned(),
        minutes @ 1..60 => t!("hace {minutes} min"),
        minutes => t!("hace {} h {} min", minutes / 60, minutes % 60),
    }
}

/// The first letter of the first two words.
fn told(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Collected { has_eggs, bag_code } => {
            t!("Papeleta {}, bolsa {bag_code}", if *has_eggs { t!("con huevos") } else { t!("sin huevos") })
        }
        Outcome::Closed => t!("Casa cerrada").to_owned(),
        Outcome::Damaged => t!("Ovitrampa dañada").to_owned(),
        Outcome::Lost => t!("Ovitrampa perdida").to_owned(),
        Outcome::Installed => t!("Ovitrampa instalada").to_owned(),
        Outcome::Removed => t!("Ovitrampa retirada").to_owned(),
    }
}

/// How sure the place is.
fn look(day: &WorkdaySummary, now: OffsetDateTime) -> &'static str {
    match day.last {
        _ if !day.is_open => "ended",
        Some(seen) if now - seen.at <= RECENT => "fresh",
        _ => "stale",
    }
}

#[derive(Serialize, PartialEq, Clone)]
struct Person {
    id: String,
    initials: String,
    name: String,
    look: &'static str,
    place: Place,
}

#[derive(Serialize, PartialEq, Clone)]
struct MapStop {
    id: String,
    /// The order of the visit. Without it, nobody has gone yet.
    order: Option<usize>,
    name: String,
    is_problem: bool,
    place: Place,
}

/// Everything the map draws.
#[derive(Serialize, PartialEq, Clone, Default)]
struct Scene {
    people: Vec<Person>,
    stops: Vec<MapStop>,
    known: Vec<Vec<Place>>,
    gaps: Vec<[Place; 2]>,
    /// From the person to the nearest point left.
    next: Option<[Place; 2]>,
    /// The map shows everything again when this changes.
    frame: String,
    /// Each place comes so soon after the last one that nothing has to glide.
    is_replay: bool,
    /// The map keeps this person in sight.
    follow: Option<String>,
    /// What the map shows while there is nobody on it.
    area: Vec<Place>,
}

#[component]
pub fn Live() -> impl IntoView {
    let work = work();
    let points = points::load();
    let on = RwSignal::new(dates::today().to_string());
    let open = RwSignal::new(None::<Uuid>);
    let days: Remote<Vec<WorkdaySummary>> = remote(work.state, move || {
        let on = dates::parse(&on.get())?;
        work.center().map(|id| format!("/api/workdays?center_id={id}&on={on}"))
    });
    let route: Remote<WorkdayRoute> = remote(work.state, move || open.get().map(|id| format!("/api/workdays/{id}")));
    let clock = RwSignal::new(now());
    let is_today = move || on.get() == dates::today().to_string();
    // After a failed refresh the map keeps what it had.
    let known = Memo::new(move |before: Option<&Vec<WorkdaySummary>>| {
        days.value().or_else(|| before.filter(|_| days.problem().is_some()).cloned()).unwrap_or_default()
    });
    let [text, state] = ["text", "state"].map(Filter::new);
    let shown = Memo::new(move |_| {
        let (search, state) = (text.get(), state.get());
        let mut days = known.get();
        days.retain(|day| {
            matches(&search, &day.person_name, "") && (state.is_empty() || day.is_open == (state == "open"))
        });
        days
    });
    let refresh = move || {
        // Nobody is looking at a hidden page, and past days change only while someone still works.
        let can_change = || untrack(is_today) || known.with_untracked(|days| days.iter().any(|day| day.is_open));
        if document().hidden() || !can_change() {
            return;
        }
        clock.set(now());
        days.reload();
        if open.get_untracked().is_some() {
            route.reload();
        }
    };
    let timer = set_interval_with_handle(refresh, REFRESH);
    let back = window_event_listener(leptos::ev::visibilitychange, move |_| refresh());
    on_cleanup(move || {
        back.remove();
        if let Ok(timer) = timer {
            timer.clear();
        }
    });
    Effect::new(move |_| {
        on.track();
        work.center();
        open.set(None);
    });

    let day = Memo::new(move |_| open.get().and_then(|id| known.get().into_iter().find(|day| day.id == id)));
    let way = Memo::new(move |before: Option<&Option<WorkdayRoute>>| {
        open.get()?;
        route.value().or_else(|| before.filter(|_| route.problem().is_some()).cloned().flatten())
    });
    let trip = Trip {
        moment: RwSignal::new(None),
        is_playing: RwSignal::new(false),
        framed: RwSignal::new(0),
        // Without a track, the visits still say where the person was.
        track: Memo::new(move |_| way.get().map(|way| tracked(&way)).unwrap_or_default()),
    };
    Effect::new(move |_| {
        open.track();
        trip.moment.set(None);
        trip.is_playing.set(false);
    });
    let scene = Memo::new(move |_| {
        let (Some(day), Some(way)) = (day.get(), way.get()) else {
            let people: Vec<Person> =
                shown.get().iter().filter_map(|day| person(day, clock.get(), day.last?.place)).collect();
            // While its route arrives, the chosen person stays on the map.
            let area: Vec<Place> = if people.is_empty() {
                points.value().iter().flatten().filter(|p| p.is_active).map(|p| (p.latitude, p.longitude)).collect()
            } else {
                Vec::new()
            };
            let frame = open
                .get()
                .map_or_else(|| format!("{} {} {}", on.get(), people.len(), area.len()), |id| format!("wait {id}"));
            return Scene { people, area, frame, ..Scene::default() };
        };
        trip.scene(&day, &way, clock.get())
    });
    let json = Memo::new(move |_| serde_json::to_string(&scene.get()).unwrap_or_default());
    let pick = move |event: web_sys::Event| {
        let id = event.unchecked_ref::<web_sys::CustomEvent>().detail().as_string();
        if let Some(id) = id
            .and_then(|id| id.parse().ok())
            .filter(|id| known.with_untracked(|days| days.iter().any(|day| day.id == *id)))
        {
            open.set(Some(id));
        }
    };
    view! {
        <header class="title">
            <h1>{t!("Recorridos")}</h1>
            <div class="actions">
                <CenterChoice />
                <input type="date" aria-label=t!("Día") max=dates::today().to_string() bind:value=on />
            </div>
        </header>
        <section class="live-map" aria-label=t!("Recorridos en el mapa")>
            <live-map prop:scene=move || json.get() on:pick=pick></live-map>
            <div class="sheet">
                {move || {
                    if open.get().is_some() {
                        view! { <OnePerson open day way route trip clock /> }.into_any()
                    } else {
                        view! { <Everyone days known shown text state open clock is_today=Signal::derive(is_today) /> }.into_any()
                    }
                }}
            </div>
        </section>
    }
}

fn person(day: &WorkdaySummary, now: OffsetDateTime, place: Place) -> Option<Person> {
    let name = day.person_name.clone();
    Some(Person { id: day.id.to_string(), initials: initials(&name), name, look: look(day, now), place })
}

fn tracked(way: &WorkdayRoute) -> Vec<Seen> {
    if way.track.is_empty() {
        way.stops.iter().filter_map(|stop| Some(Seen { at: stop.at, place: stop.place? })).collect()
    } else {
        way.track.clone()
    }
}

/// The nearest point left, in a straight line.
fn nearest(from: Option<Place>, pending: &[PendingStop]) -> Option<(&PendingStop, f64)> {
    let from = from?;
    pending.iter().map(|stop| (stop, replay::meters(from, stop.place))).min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The workday on screen, as it is or as it was at some moment.
#[derive(Clone, Copy)]
struct Trip {
    /// Nothing means the newest.
    moment: RwSignal<Option<OffsetDateTime>>,
    is_playing: RwSignal<bool>,
    framed: RwSignal<u32>,
    track: Memo<Vec<Seen>>,
}

impl Trip {
    fn ends(self) -> Option<(OffsetDateTime, OffsetDateTime)> {
        self.track.with(|track| Some((track.first()?.at, track.last()?.at))).filter(|(first, last)| first < last)
    }

    fn scene(self, day: &WorkdaySummary, way: &WorkdayRoute, now: OffsetDateTime) -> Scene {
        let moment = self.moment.get();
        let whole = self.track.get();
        let passed = moment.map_or_else(|| whole.clone(), |at| replay::until(&whole, at));
        let place = passed.last().map(|seen| seen.place).or_else(|| Some(day.last?.place));
        // Straight lines between visits would look like a route that nobody recorded.
        let lines = if way.track.is_empty() { replay::Lines::default() } else { replay::lines(&passed) };
        let is_done = |stop: &Stop| moment.is_none_or(|at| stop.at <= at);
        let done = way.stops.iter().enumerate().filter_map(|(i, stop)| {
            Some(MapStop {
                id: stop.visit_id.to_string(),
                order: is_done(stop).then_some(i + 1),
                name: stop.point_name.clone(),
                is_problem: is_done(stop) && matches!(stop.outcome, Outcome::Closed | Outcome::Damaged | Outcome::Lost),
                place: stop.place?,
            })
        });
        let left = way.pending.iter().map(|stop| MapStop {
            id: stop.assignment_id.to_string(),
            order: None,
            name: stop.point_name.clone(),
            is_problem: false,
            place: stop.place,
        });
        let next = (day.is_open && moment.is_none()).then(|| nearest(place, &way.pending)).flatten();
        Scene {
            people: place.and_then(|place| person(day, now, place)).into_iter().collect(),
            stops: done.chain(left).collect(),
            known: lines.known,
            gaps: lines.gaps,
            next: place.zip(next).map(|(place, (stop, _))| [place, stop.place]),
            frame: format!("{} {}", day.id, self.framed.get()),
            is_replay: moment.is_some(),
            follow: (day.is_open || moment.is_some()).then(|| day.id.to_string()),
            area: Vec::new(),
        }
    }
}

#[component]
fn Everyone(
    days: Remote<Vec<WorkdaySummary>>,
    known: Memo<Vec<WorkdaySummary>>,
    open: RwSignal<Option<Uuid>>,
    clock: RwSignal<OffsetDateTime>,
    is_today: Signal<bool>,
    shown: Memo<Vec<WorkdaySummary>>,
    text: Filter,
    state: Filter,
) -> impl IntoView {
    let working = move || known.with(|days| days.iter().filter(|day| day.is_open).count());
    let title = move || match (is_today.get(), working()) {
        (false, _) => count(known.with(Vec::len), t!("jornada"), t!("jornadas")),
        (true, 0) => t!("Nadie está en campo ahora").to_owned(),
        (true, 1) => t!("1 persona en campo").to_owned(),
        (true, people) => t!("{people} personas en campo"),
    };
    view! {
        <h2>{title}</h2>
        {move || days.problem().map(|text| view! { <p class="message" role="alert">{text}</p> })}
        <Show when=move || known.with(Vec::is_empty) && days.value().is_some()>
            <p class="soft">{t!("Nadie inició jornada este día.")}</p>
        </Show>
        <Show when=move || known.with(|days| days.len() > 1)>
            <FilterBar filters=Filters::new([text, state])>
                <Search filter=text label=t!("Buscar persona") placeholder=t!("Nombre de la persona") />
                <Few label=t!("Jornada") filter=state any=t!("Todas") options=[("open", t!("En campo")), ("ended", t!("Terminada"))] />
            </FilterBar>
        </Show>
        <Show when=move || shown.with(Vec::is_empty) && known.with(|days| !days.is_empty())>
            <p class="soft">{t!("Ninguna persona coincide.")}</p>
        </Show>
        <ul class="people">
            <For each=move || shown.get() key=|day| day.id let:day>
                <PersonRow id=day.id known open clock />
            </For>
        </ul>
    }
}

/// `Última posición hace 4 min`
fn position(day: &WorkdaySummary, now: OffsetDateTime) -> String {
    match (day.is_open, day.last, day.ended_at) {
        (true, Some(seen), _) => t!("Última posición {}", ago(now - seen.at)),
        (true, None, _) => t!("Aún no hay una posición").to_owned(),
        (false, _, Some(end)) => t!("{} a {}", dates::hour(day.started_at), dates::hour(end)),
        (false, _, None) => t!("Desde las {}, sin terminar", dates::hour(day.started_at)),
    }
}

/// The visits outside the plan also count as work.
fn progress(day: &WorkdaySummary) -> String {
    if day.planned == 0 {
        return count(day.visits.unsigned_abs() as usize, t!("visita"), t!("visitas"));
    }
    t!("{} de {} puntos", day.planned - day.pending, day.planned)
}

#[component]
fn Progress(#[prop(into)] day: Signal<Option<WorkdaySummary>>) -> impl IntoView {
    let part = move || day.get().filter(|day| day.planned > 0).map(|day| (day.planned - day.pending, day.planned));
    move || {
        part().map(|(done, planned)| {
            #[allow(clippy::cast_precision_loss)]
            let width = format!("{:.1}%", done as f64 * 100.0 / planned as f64);
            view! { <span class="progress" aria-hidden="true"><i style:width=width></i></span> }
        })
    }
}

#[component]
fn PersonRow(
    id: Uuid,
    known: Memo<Vec<WorkdaySummary>>,
    open: RwSignal<Option<Uuid>>,
    clock: RwSignal<OffsetDateTime>,
) -> impl IntoView {
    let day = Memo::new(move |_| known.with(|days| days.iter().find(|day| day.id == id).cloned()));
    let with = move |read: fn(&WorkdaySummary, OffsetDateTime) -> String| {
        move || day.with(|day| day.as_ref().map(|day| read(day, clock.get())))
    };
    let state = move || day.with(|day| day.as_ref().map_or("", |day| look(day, clock.get())));
    view! {
        <li>
            <button on:click=move |_| open.set(Some(id))>
                <span class=move || format!("face {}", state()) aria-hidden="true">{with(|day, _| initials(&day.person_name))}</span>
                <span class="who">
                    <strong>{with(|day, _| day.person_name.clone())}</strong>
                    <span class="soft">{with(position)}</span>
                    <Progress day />
                </span>
                <span class="far">{with(|day, _| progress(day))}</span>
            </button>
        </li>
    }
}

#[component]
fn OnePerson(
    open: RwSignal<Option<Uuid>>,
    day: Memo<Option<WorkdaySummary>>,
    way: Memo<Option<WorkdayRoute>>,
    route: Remote<WorkdayRoute>,
    trip: Trip,
    clock: RwSignal<OffsetDateTime>,
) -> impl IntoView {
    let with = move |read: fn(&WorkdaySummary, OffsetDateTime) -> String| {
        move || day.with(|day| day.as_ref().map(|day| read(day, clock.get())))
    };
    let headline = move || {
        let (day, way) = (day.get()?, way.get()?);
        if let Some(at) = trip.moment.get() {
            return Some((t!("A las {}", dates::hour(at)), t!("Repetición del recorrido").to_owned()));
        }
        let from = trip.track.with(|track| track.last().map(|seen| seen.place)).or_else(|| Some(day.last?.place));
        Some(match (day.is_open, nearest(from, &way.pending)) {
            (false, _) => (t!("Jornada terminada").to_owned(), progress(&day)),
            (true, Some((stop, far))) => {
                (t!("Punto pendiente más cercano: {}", stop.point_name), t!("A {} en línea recta", about(far)))
            }
            (true, None) if way.pending.is_empty() && day.planned > 0 => {
                (t!("Visitó todos sus puntos").to_owned(), t!("La jornada sigue abierta").to_owned())
            }
            (true, None) => (t!("En campo").to_owned(), progress(&day)),
        })
    };
    let note = move || {
        let way = way.get()?;
        match (way.is_whole, way.track.is_empty()) {
            (false, _) => Some(t!("También visitó otro centro. Aquí solo ves sus visitas en los tuyos.")),
            (true, true) if way.stops.is_empty() => Some(t!("Todavía no hay visitas ni posiciones.")),
            (true, true) => Some(t!("Este teléfono solo comparte el lugar de cada visita, no el recorrido.")),
            (true, false) => None,
        }
    };
    view! {
        <div class="line">
            <button class="button" on:click=move |_| open.set(None)><Icon path=BACK />{t!("Todos")}</button>
            <button class="button" data-tip=t!("Centrar el mapa") on:click=move |_| trip.framed.update(|n| *n += 1)>
                <Icon path=CENTER />{t!("Centrar")}
            </button>
        </div>
        <div class="driver">
            <span
                class=move || format!("face {}", day.with(|day| day.as_ref().map_or("", |day| look(day, clock.get()))))
                aria-hidden="true"
            >
                {with(|day, _| initials(&day.person_name))}
            </span>
            <span class="who">
                <h2>{with(|day, _| day.person_name.clone())}</h2>
                <span class="soft">{with(position)}</span>
                <span class="soft">
                    {with(|day, now| match day.connected_at {
                        Some(at) => t!("Teléfono conectado {}", ago(now - at)),
                        None => String::new(),
                    })}
                </span>
            </span>
        </div>
        {move || {
            headline()
                .map(|(what, more)| {
                    view! { <div class="headline"><strong>{what}</strong><span>{more}</span></div> }
                })
        }}
        <Progress day />
        <Player trip />
        {move || route.problem().map(|text| view! { <p class="message" role="alert">{text}</p> })}
        {move || note().map(|text| view! { <p class="soft">{text}</p> })}
        {move || way.with(Option::is_none).then(|| view! { <Skeleton shape=Shape::List /> })}
        <Timeline day way trip />
    }
}

/// Repeats the workday in about half a minute.
#[component]
fn Player(trip: Trip) -> impl IntoView {
    const STEPS: i32 = 600;
    let step = move |play: bool| {
        let Some((first, last)) = untrack(move || trip.ends()) else { return };
        let at = trip.moment.get_untracked().unwrap_or(first) + (last - first) / STEPS;
        if at >= last {
            trip.is_playing.set(false);
            trip.moment.set(None);
        } else if play {
            trip.moment.set(Some(at));
        }
    };
    let timer = set_interval_with_handle(
        move || {
            if trip.is_playing.get_untracked() {
                step(true);
            }
        },
        Wait::from_millis(50),
    );
    on_cleanup(move || {
        if let Ok(timer) = timer {
            timer.clear();
        }
    });
    let value = move || {
        let (Some((first, last)), Some(at)) = (trip.ends(), trip.moment.get()) else { return f64::from(STEPS) };
        (at - first) / (last - first) * f64::from(STEPS)
    };
    let slide = move |event| {
        trip.is_playing.set(false);
        let (Ok(value), Some((first, last))) =
            (event_target_value(&event).parse::<i32>(), untrack(move || trip.ends()))
        else {
            return;
        };
        trip.moment.set((value < STEPS).then(|| first + (last - first) * value / STEPS));
    };
    let name = move || if trip.is_playing.get() { t!("Pausar") } else { t!("Repetir el recorrido") };
    view! {
        <Show when=move || trip.ends().is_some()>
            <div class="player">
                <button class="button" data-tip=name aria-label=name on:click=move |_| trip.is_playing.update(|on| *on = !*on)>
                    {move || view! { <Icon path=if trip.is_playing.get() { PAUSE } else { PLAY } /> }}
                </button>
                <input
                    type="range"
                    min=0
                    max=STEPS
                    aria-label=t!("Momento del recorrido")
                    aria-valuetext=move || trip.moment.get().map_or_else(|| t!("Lo más reciente").to_owned(), dates::hour)
                    prop:value=value
                    on:input=slide
                />
                <output>{move || trip.moment.get().or(trip.ends().map(|(_, last)| last)).map(dates::hour)}</output>
            </div>
        </Show>
    }
}

/// The visits made, newest last, and the points left.
#[component]
fn Timeline(day: Memo<Option<WorkdaySummary>>, way: Memo<Option<WorkdayRoute>>, trip: Trip) -> impl IntoView {
    let started = Memo::new(move |_| day.with(|day| day.as_ref().map(|day| day.started_at)));
    let ended = Memo::new(move |_| day.with(|day| day.as_ref().and_then(|day| day.ended_at)));
    let done = move || {
        let way = way.get()?;
        let rows = way.stops.into_iter().enumerate().map(|(i, stop)| {
            let at = stop.at;
            let is_problem = matches!(stop.outcome, Outcome::Closed | Outcome::Damaged | Outcome::Lost);
            let is_later = move || trip.moment.get().is_some_and(|moment| at > moment);
            view! {
                <li class:later=is_later class:problem-stop=is_problem>
                    <i aria-hidden="true">{i + 1}</i>
                    <div><strong>{stop.point_name}</strong><span class="soft">{told(&stop.outcome)}</span></div>
                    <time>{dates::hour(at)}</time>
                </li>
            }
        });
        Some(rows.collect_view())
    };
    let left = move || {
        let way = way.get()?;
        let rows = way.pending.into_iter().map(|stop| {
            view! {
                <li class="later">
                    <i aria-hidden="true"></i>
                    <div><strong>{stop.point_name}</strong><span class="soft">{stop.point_code}</span></div>
                    <span class="soft">{t!("Pendiente")}</span>
                </li>
            }
        });
        Some(rows.collect_view())
    };
    view! {
        <ol class="way">
            <li class="mark"><i aria-hidden="true"></i><div>{t!("Inició jornada")}</div><time>{move || started.get().map(dates::hour)}</time></li>
            {done}
            {move || {
                ended
                    .get()
                    .map(|at| {
                        view! { <li class="mark"><i aria-hidden="true"></i><div>{t!("Terminó jornada")}</div><time>{dates::hour(at)}</time></li> }
                    })
            }}
            {left}
        </ol>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_read_ages_distances_and_initials() {
        assert_eq!(ago(Duration::seconds(40)), "hace un momento");
        assert_eq!(ago(Duration::minutes(7)), "hace 7 min");
        assert_eq!(ago(Duration::minutes(75)), "hace 1 h 15 min");
        assert_eq!((about(318.0), about(1440.0)), ("320 m".to_owned(), "1.4 km".to_owned()));
        assert_eq!((initials("luz mora ríos"), initials("Ana")), ("LM".to_owned(), "A".to_owned()));
    }
}
