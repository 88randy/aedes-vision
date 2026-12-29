//! The week as a board: a lane for each person with their days, and what nobody has yet.

mod map;
mod panels;

use std::collections::VecDeque;

use aedes_domain::board::{AbsenceKind, Board, Free, Group, Member, Move, Moved, Moves, Slot, Source, Work};
use leptos::{prelude::*, task::spawn_local};
use uuid::Uuid;
use wasm_bindgen::JsCast;

use crate::map::center_map;
use crate::words::t;
use crate::{
    api, dates,
    feedback::{tell, tell_with_undo},
    measures::count,
    parts::{CenterChoice, Icon, Remote, Shape, Skeleton, WeekChoice, remote, work},
    visits::NextStep,
};
use aedes_domain::filters::CenterMap;

const VISIT: &str = "M12 21s7-6.2 7-11.5a7 7 0 0 0-14 0C5 14.8 12 21 12 21ZM12 7a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5Z";
const RELEASE: &str =
    "M12 9v10M12 9a2 2 0 1 0 0-4 2 2 0 0 0 0 4ZM12 11C9 7 5 6 3 8c0 3 4 5 9 4M12 11c3-4 7-5 9-3 0 3-4 5-9 4";
const ALERT: &str = "M12 4 3 20h18L12 4ZM12 10v4M12 17v.1";

#[derive(Clone, Copy, PartialEq)]
enum Open {
    /// The place is known when it was dropped there and something is missing.
    Card(Source, Option<Slot>),
    Person(Uuid),
    Share,
    Repeat,
    Changes,
}

/// Where something is about to be dropped.
#[derive(Clone, Copy, PartialEq)]
enum Over {
    Nobody,
    Person(Uuid),
    Day(Slot),
}

struct Job {
    body: Moves,
    told: String,
}

#[derive(Clone, Copy)]
struct Desk {
    center: Signal<Option<Uuid>>,
    asked: Remote<Board>,
    /// What is on screen, already with the changes the server has not answered.
    board: RwSignal<Option<Board>>,
    waiting: StoredValue<VecDeque<Job>>,
    busy: RwSignal<bool>,
    message: RwSignal<&'static str>,
    drag: RwSignal<Option<Source>>,
    over: RwSignal<Option<Over>>,
    open: RwSignal<Option<Open>>,
    only: RwSignal<Option<Work>>,
    search: RwSignal<String>,
    /// Where the quadrants are. Asked for when something shows it.
    map: Remote<CenterMap>,
}

/// How the week is seen.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    People,
    Days,
    Map,
}

fn points(value: i32) -> String {
    count(usize::try_from(value).unwrap_or(0), t!("punto"), t!("puntos"))
}

fn quadrant(code: Option<&str>) -> String {
    code.map_or_else(|| t!("Sin cuadrante").to_owned(), str::to_owned)
}

fn work_name(work: Work) -> &'static str {
    match work {
        Work::Visit => t!("Visitas"),
        Work::Release => t!("Liberaciones"),
    }
}

fn absence_name(kind: AbsenceKind) -> &'static str {
    match kind {
        AbsenceKind::Rest => t!("Descanso"),
        AbsenceKind::Vacation => t!("Vacaciones"),
        AbsenceKind::Sick => t!("Incapacidad"),
        AbsenceKind::Other => t!("Ausencia"),
    }
}

fn card_id(source: Source) -> String {
    let work = if source.work == Work::Visit { "v" } else { "r" };
    let quadrant = source.quadrant_id.map(|id| id.to_string()).unwrap_or_default();
    let slot = source.slot.map(|slot| format!("{}-{}", slot.person_id, slot.due_on)).unwrap_or_default();
    format!("card-{work}-{quadrant}-{slot}")
}

/// Cards are drawn again with each change, and the keyboard has to stay where it was.
fn keep_focus(id: Option<String>, change: impl FnOnce()) {
    let before = document().active_element();
    let id = id.or_else(|| before.as_ref().map(web_sys::Element::id).filter(|id| id.starts_with("card-")));
    change();
    let Some(id) = id else { return };
    request_animation_frame(move || {
        // Whoever already went on to something else stays there.
        let now = document().active_element();
        if now != before && now.is_some_and(|e| e.tag_name() != "BODY") {
            return;
        }
        if let Some(card) = document().get_element_by_id(&id) {
            let _ = card.unchecked_into::<web_sys::HtmlElement>().focus();
        }
    });
}

impl Desk {
    fn code(self, source: Source) -> String {
        self.board.with_untracked(|board| {
            let board = board.as_ref();
            let group = board.and_then(|b| b.groups.iter().find(|g| g.source == source)).map(|g| g.code.as_deref());
            let free = || board.and_then(|b| b.free.iter().find(|f| f.source() == source)).map(|f| f.code.as_deref());
            quadrant(group.or_else(free).flatten())
        })
    }

    /// Shows the change now and sends it in its turn.
    fn send(self, moves: Vec<Move>, told: String) {
        let week = self.board.with_untracked(|board| board.as_ref().map(|board| board.start));
        let Some((center_id, week)) = self.center.get_untracked().zip(week) else { return };
        if moves.is_empty() {
            return;
        }
        // The keyboard follows the card to its new place.
        let landed = match moves.as_slice() {
            [only] => Some(card_id(Source { slot: only.to, ..only.source })),
            _ => None,
        };
        self.message.set("");
        keep_focus(landed, || {
            self.board.update(|board| {
                if let Some(board) = board {
                    moves.iter().for_each(|step| board.apply(step));
                }
            });
        });
        let body = Moves { id: Uuid::now_v7(), center_id, week, moves };
        self.waiting.update_value(|waiting| waiting.push_back(Job { body, told }));
        if !self.busy.get_untracked() {
            self.busy.set(true);
            spawn_local(self.work_through());
        }
    }

    async fn work_through(self) {
        while let Some(job) = self.waiting.try_update_value(VecDeque::pop_front).flatten() {
            let id = job.body.id;
            match api::post::<Moved>("/api/board/moves", &job.body).await {
                Ok(Moved { skipped: 0, .. }) => tell_with_undo(job.told, move || self.undo(id)),
                Ok(Moved { skipped, .. }) => {
                    let skipped =
                        count(usize::try_from(skipped).unwrap_or(0), t!("punto ya tenía"), t!("puntos ya tenían"));
                    tell_with_undo(t!("{} {skipped} algo ese día y no se movieron.", job.told), move || self.undo(id));
                }
                Err(failure) => {
                    // What came after counted on this one.
                    let _ = self.waiting.try_update_value(VecDeque::clear);
                    let _ = self.message.try_set(failure.text());
                }
            }
        }
        if self.busy.try_set(false).is_none() {
            self.asked.reload();
        }
    }

    fn undo(self, id: Uuid) {
        spawn_local(async move {
            match api::post::<()>(&format!("/api/board/changes/{id}/undo"), &()).await {
                Ok(()) => tell(t!("Todo quedó como estaba")),
                Err(failure) => tell(failure.text()),
            }
            self.asked.reload();
        });
    }

    fn accepts(self, source: Source, over: Over) -> bool {
        self.board.with(|board| {
            let Some(board) = board else { return false };
            match over {
                Over::Nobody => source.slot.is_some_and(|slot| slot.due_on >= board.today),
                Over::Person(id) => {
                    board.best_day(source, id).is_some_and(|due_on| source.slot != Some(Slot { person_id: id, due_on }))
                }
                Over::Day(slot) => source.slot != Some(slot) && board.accepts(slot),
            }
        })
    }

    fn drop_on(self, over: Over) {
        let source = self.drag.get_untracked();
        self.drag.set(None);
        self.over.set(None);
        let Some(source) = source.filter(|source| untrack(|| self.accepts(*source, over))) else { return };
        let to = match over {
            Over::Nobody => None,
            Over::Day(slot) => Some(slot),
            Over::Person(person_id) => self.board.with_untracked(|board| {
                let due_on = board.as_ref()?.best_day(source, person_id)?;
                Some(Slot { person_id, due_on })
            }),
        };
        self.place(Move { source, to, limit: None, quantity: None });
    }

    /// A release without a known amount of capsules asks for it first.
    fn place(self, step: Move) {
        let Move { source, to, quantity, .. } = step;
        let is_known = self.board.with_untracked(|board| {
            let free = board.as_ref().and_then(|b| b.free.iter().find(|f| f.source() == source));
            free.is_none_or(|f| f.quantity.is_some())
        });
        if source.work == Work::Release && to.is_some() && quantity.is_none() && !is_known {
            self.open.set(Some(Open::Card(source, to)));
            return;
        }
        let code = self.code(source);
        let told = match to {
            None => t!("{code} quedó sin asignar."),
            Some(slot) => {
                let name = self.board.with_untracked(|b| b.as_ref()?.person(slot.person_id).map(|p| p.name.clone()));
                t!("{code} quedó con {}, {}.", name.unwrap_or_default(), dates::day(slot.due_on))
            }
        };
        self.send(vec![step], told);
    }
}

#[component]
pub fn Assignments() -> impl IntoView {
    let work = work();
    let start = RwSignal::new(dates::this_week());
    let asked: Remote<Board> =
        remote(work.state, move || work.center().map(|id| format!("/api/board?center_id={id}&on={}", start.get())));
    let look = RwSignal::new(Look::People);
    let open = RwSignal::new(None);
    let desk = Desk {
        center: Signal::derive(move || work.center()),
        asked,
        board: RwSignal::new(None),
        waiting: StoredValue::new(VecDeque::new()),
        busy: RwSignal::new(false),
        message: RwSignal::new(""),
        drag: RwSignal::new(None),
        over: RwSignal::new(None),
        open,
        only: RwSignal::new(None),
        search: RwSignal::new(String::new()),
        map: center_map(work, move || look.get() == Look::Map || matches!(open.get(), Some(Open::Card(..)))),
    };
    Effect::new(move |_| {
        let answer = asked.value();
        if answer.is_some() && desk.busy.get_untracked() {
            return;
        }
        if desk.board.with_untracked(|board| *board != answer) {
            keep_focus(None, || desk.board.set(answer));
        }
    });
    let is_over = move || desk.board.with(|b| b.as_ref().is_none_or(|b| b.days().all(|day| day < b.today)));
    let has_free = move || desk.board.with(|b| b.as_ref().is_some_and(|b| !b.free.is_empty() && !b.people.is_empty()));
    let has_previous = move || desk.board.with(|b| b.as_ref().is_some_and(|b| b.previous.is_some()));
    let show = move |what| move |_| desk.open.set(Some(what));
    let only = move |text: &'static str, what: Option<Work>| {
        view! {
            <button aria-pressed=move || (desk.only.get() == what).to_string() on:click=move |_| desk.only.set(what)>
                {text}
            </button>
        }
    };
    let seen = move |text: &'static str, what: Look| {
        view! {
            <button aria-pressed=move || (look.get() == what).to_string() on:click=move |_| look.set(what)>
                {text}
            </button>
        }
    };
    // Apart, so the same board is not drawn again only because it was asked for again.
    let problem = Memo::new(move |_| asked.problem());
    let lanes = move || {
        if let Some(text) = problem.get() {
            return view! { <p class="message" role="alert">{text}</p> }.into_any();
        }
        desk.board.with(|board| match board {
            None => view! { <Skeleton shape=Shape::Board /> }.into_any(),
            Some(board) if board.people.is_empty() => view! {
                <NextStep text=t!("Este centro no tiene personal de campo.") href="/personas" link=t!("Invitar a alguien") />
            }
            .into_any(),
            Some(_) if look.get() == Look::Map => view! { <map::OnMap desk /> }.into_any(),
            Some(board) => {
                let busiest = board.busiest();
                let lanes = board.people.iter().map(|person| lane(desk, board, person, busiest)).collect_view();
                view! {
                    <div class="lanes" class:by-day=move || look.get() == Look::Days class:dragging=move || desk.drag.get().is_some()>
                        {nobody(desk, board)} {lanes}
                    </div>
                }
                .into_any()
            }
        })
    };
    view! {
        <header class="title">
            <h1>{t!("Asignación")}</h1>
            <div class="actions"><CenterChoice /><WeekChoice start /></div>
        </header>
        <div class="toolbar">
            <div class="segments" role="group" aria-label=t!("Qué trabajo")>
                {only(t!("Todo"), None)} {only(t!("Visitas"), Some(Work::Visit))} {only(t!("Liberaciones"), Some(Work::Release))}
            </div>
            <div class="segments" role="group" aria-label=t!("Cómo verlo")>{seen(t!("Por persona"), Look::People)} {seen(t!("Por día"), Look::Days)} {seen(t!("Mapa"), Look::Map)}</div>
            <input type="search" aria-label=t!("Buscar cuadrante") placeholder=t!("Buscar cuadrante") bind:value=desk.search />
            <div class="end">
                <button class="quiet" on:click=show(Open::Changes)>{t!("Cambios")}</button>
                <Show when=move || has_previous() && !is_over()>
                    <button class="secondary" on:click=show(Open::Repeat)>{t!("Repetir semana")}</button>
                </Show>
                <Show when=move || has_free() && !is_over()>
                    <button class="primary" on:click=show(Open::Share)>{t!("Repartir")}</button>
                </Show>
            </div>
        </div>
        <div role="alert">
            {move || Some(desk.message.get()).filter(|text| !text.is_empty()).map(|text| view! { <p class="message">{text}</p> })}
        </div>
        <Show when=move || desk.board.with(Option::is_some) && is_over()>
            <p class="soft">{t!("Esta semana ya pasó. Aquí ves cómo quedó.")}</p>
        </Show>
        {move || {
            lanes.into_any()
        }}
        {move || desk.open.get().map(|open| panels::view(desk, open))}
    }
}

/// What a lane or a day does while something is dragged over it.
fn drops(desk: Desk, over: Over) -> (impl Fn(web_sys::DragEvent) + Copy, impl Fn(web_sys::DragEvent) + Copy) {
    let enter = move |event: web_sys::DragEvent| {
        event.stop_propagation();
        let fits = desk.drag.get_untracked().is_some_and(|source| untrack(|| desk.accepts(source, over)));
        if fits {
            event.prevent_default();
        }
        let next = fits.then_some(over);
        if desk.over.get_untracked() != next {
            desk.over.set(next);
        }
    };
    let leave = move |event: web_sys::DragEvent| {
        event.stop_propagation();
        event.prevent_default();
        desk.drop_on(over);
    };
    (enter, leave)
}

fn is_shown(desk: Desk, work: Work, code: Option<&str>) -> bool {
    let search = desk.search.get().trim().to_uppercase();
    desk.only.get().is_none_or(|only| only == work) && quadrant(code).to_uppercase().contains(&search)
}

fn nobody(desk: Desk, board: &Board) -> impl IntoView + use<> {
    let free: Vec<Free> = board.free.clone();
    let names: Vec<(Uuid, String)> = board.people.iter().map(|p| (p.id, p.name.clone())).collect();
    let total = points(free.iter().map(|f| f.points).sum());
    let (enter, leave) = drops(desk, Over::Nobody);
    let is_empty = free.is_empty();
    let can_drag = board.days().any(|day| day >= board.today);
    let cards = move || {
        let shown = free.iter().filter(|f| is_shown(desk, f.work, f.code.as_deref()));
        shown
            .map(|free| {
                let last = free.last.and_then(|last| names.iter().find(|(id, _)| *id == last.person_id));
                let notes = view! {
                    {(free.missed > 0)
                        .then(|| {
                            let text = if free.missed == 1 { t!("quedó sin hacer") } else { t!("quedaron sin hacer") };
                            view! { <span class="badge warn">{format!("{} {text}", points(free.missed))}</span> }
                        })}
                    {last.map(|(_, name)| view! { <span class="soft">{t!("Antes: {name}")}</span> })}
                };
                card(desk, free.source(), free.code.as_deref(), points(free.points), can_drag, notes.into_any())
            })
            .collect_view()
    };
    view! {
        <section
            class="lane nobody"
            class:over=move || desk.over.get() == Some(Over::Nobody)
            aria-labelledby="lane-nobody"
            on:dragover=enter
            on:drop=leave
        >
            <header>
                <h2 id="lane-nobody">{t!("Sin asignar")}</h2>
                <span class="soft">{total}</span>
            </header>
            <ul>{cards}</ul>
            {is_empty.then(|| view! { <p class="soft">{t!("Todo tiene a alguien esta semana.")}</p> })}
        </section>
    }
}

fn lane(desk: Desk, board: &Board, person: &Member, busiest: i32) -> impl IntoView + use<> {
    let id = person.id;
    let slot = move |due_on| Slot { person_id: id, due_on };
    let total: i32 = board.days().map(|day| board.load(slot(day))).sum();
    let stranded = board.groups.iter().filter(|g| {
        let own = g.source.slot.filter(|s| s.person_id == id && s.due_on >= board.today);
        own.is_some_and(|s| !person.is_active || board.absence(s).is_some())
    });
    let stranded: i32 = stranded.map(Group::pending).sum();
    let notes = view! {
        {(stranded > 0)
            .then(|| {
                let text = t!("{} por reasignar", points(stranded));
                view! { <span class="badge bad"><Icon path=ALERT />{text}</span> }
            })}
        {(!person.is_active).then(|| view! { <span class="badge">{t!("Ya no está en el centro")}</span> })}
    };
    let days = board.days().map(|day| slot_view(desk, board, slot(day), busiest)).collect_view();
    let (enter, leave) = drops(desk, Over::Person(id));
    let title = format!("lane-{id}");
    view! {
        <section
            class="lane"
            class:over=move || desk.over.get() == Some(Over::Person(id))
            aria-labelledby=title
            on:dragover=enter
            on:drop=leave
        >
            <header>
                <h2 id=title.clone()>
                    <button data-tip=t!("Descansos y pendientes") on:click=move |_| desk.open.set(Some(Open::Person(id)))>
                        {person.name.clone()}
                    </button>
                </h2>
                <span class="soft">{points(total)}</span>
                <span class="notes">{notes}</span>
            </header>
            <div class="days">{days}</div>
        </section>
    }
}

fn slot_view(desk: Desk, board: &Board, slot: Slot, busiest: i32) -> impl IntoView + use<> {
    let load = board.load(slot);
    let part = f64::from(load) / f64::from(busiest.max(1));
    let day = slot.due_on;
    let (is_today, is_past, is_idle) = (day == board.today, day < board.today, load == 0 && !board.is_work_day(day));
    let away = board.absence(slot).map(absence_name);
    let groups: Vec<Group> = board.groups.iter().filter(|g| g.source.slot == Some(slot)).cloned().collect();
    let cards = move || {
        groups
            .iter()
            .filter(|g| is_shown(desk, g.source.work, g.code.as_deref()))
            .map(|group| {
                let left = group.pending();
                let notes = view! {
                    {group
                        .quantity
                        .map(|n| {
                            let each = count(usize::try_from(n).unwrap_or(0), t!("cápsula"), t!("cápsulas"));
                            view! { <span class="soft">{t!("{each} en cada uno")}</span> }
                        })}
                    {match (left, group.done) {
                        (0, _) => Some(view! { <span class="badge good">{t!("Terminado")}</span> }.into_any()),
                        _ if is_past => {
                            Some(view! { <span class="badge warn">{t!("Faltaron {left}")}</span> }.into_any())
                        }
                        (_, 0) => None,
                        (_, done) => Some(view! { <span class="soft">{t!("{done} de {}", group.points)}</span> }.into_any()),
                    }}
                };
                card(desk, group.source, group.code.as_deref(), points(group.points), left > 0, notes.into_any())
            })
            .collect_view()
    };
    let (enter, leave) = drops(desk, Over::Day(slot));
    let can = move || desk.drag.get().is_some_and(|source| desk.accepts(source, Over::Day(slot)));
    view! {
        <div
            class="slot"
            class:today=is_today
            class:past=is_past
            class:idle=is_idle
            class:away=away.is_some()
            class:can=can
            class:over=move || desk.over.get() == Some(Over::Day(slot))
            on:dragover=enter
            on:drop=leave
        >
            <h3>
                <span>{dates::day(day)}</span>
                {match away {
                    Some(text) => view! { <span class="soft">{text}</span> }.into_any(),
                    None => {
                        let text = if load > 0 { points(load) } else { t!("Libre").to_owned() };
                        view! { <span class="soft">{text}</span> }.into_any()
                    }
                }}
            </h3>
            {(load > 0)
                .then(|| {
                    view! {
                        <span class="load" aria-hidden="true">
                            <i style:width=format!("{}%", part * 100.0)></i>
                        </span>
                    }
                })}
            <ul>{cards}</ul>
        </div>
    }
}

/// Dragged with the mouse, or opened to choose the place, which also works with the keyboard and on a phone.
fn card(
    desk: Desk,
    source: Source,
    code: Option<&str>,
    amount: String,
    can_move: bool,
    notes: AnyView,
) -> impl IntoView + use<> {
    let code = quadrant(code);
    let label = format!("{code}, {}, {amount}", work_name(source.work).to_lowercase());
    let (class, icon) = match source.work {
        Work::Visit => ("task", VISIT),
        Work::Release => ("task release", RELEASE),
    };
    let title = code.clone();
    let start = move |event: web_sys::DragEvent| {
        if let Some(data) = event.data_transfer() {
            let _ = data.set_data("text/plain", &code);
            data.set_effect_allowed("move");
        }
        // After the browser takes the picture of the card.
        request_animation_frame(move || desk.drag.set(Some(source)));
    };
    let open = move || {
        if can_move {
            desk.open.set(Some(Open::Card(source, None)));
        }
    };
    let press = move |event: web_sys::KeyboardEvent| {
        if matches!(event.key().as_str(), "Enter" | " ") {
            event.prevent_default();
            open();
        }
    };
    // Not a button, because some browsers do not let them be dragged.
    view! {
        <li>
            <div
                role="button"
                tabindex="0"
                id=card_id(source)
                class=class
                class:dragged=move || desk.drag.get() == Some(source)
                draggable=can_move.to_string()
                aria-label=label
                aria-disabled=(!can_move).then_some("true")
                on:dragstart=start
                on:dragend=move |_| {
                    desk.drag.set(None);
                    desk.over.set(None);
                }
                on:click=move |_| open()
                on:keydown=press
            >
                <span class="head"><Icon path=icon /><strong>{title}</strong><span>{amount}</span></span>
                <span class="notes">{notes}</span>
            </div>
        </li>
    }
}
