//! Problems of the field: the list, and one with everything that was done about it.

use aedes_domain::filters::NONE;
use aedes_domain::incidents::{
    Happened, Incident, IncidentEvent, IncidentKind, IncidentPage, IncidentStep, NewIncident,
};
use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_params_map};
use uuid::Uuid;

use crate::parts::Nothing;
use crate::picker::{Choice, Picker};
use crate::trail::name_page;
use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, InCenter, Pages, Period, PersonFilter, Search},
    map::{Mark, PointMap},
    parts::{CenterChoice, Check, Form, Panel, Remote, Sending, Shape, remote, work},
};

pub fn kind_name(kind: IncidentKind) -> &'static str {
    match kind {
        IncidentKind::Ovitrap => t!("Ovitrampa"),
        IncidentKind::Community => t!("Vecinos"),
        IncidentKind::Safety => t!("Zona insegura"),
        IncidentKind::Accident => t!("Accidente o lesión"),
        IncidentKind::Motorcycle => t!("Moto"),
        IncidentKind::Phone => t!("Teléfono"),
        IncidentKind::Supplies => t!("Falta material"),
        IncidentKind::Other => t!("Otra cosa"),
    }
}

fn choices(people: Vec<(Uuid, String)>) -> Vec<Choice> {
    people.into_iter().map(|(id, name)| Choice::new(id, name)).collect()
}

#[component]
pub fn Incidents() -> impl IntoView {
    let work = work();
    let adding = RwSignal::new(false);
    let closed = Filter::new("closed");
    let (text, from, to) = (Filter::new("text"), Filter::new("from"), Filter::new("to"));
    let (kind, urgent) = (Filter::new("kind"), Filter::new("urgent"));
    let (assignee, person) = (Filter::new("assignee"), Filter::new("person"));
    let filters = Filters::new([text, from, to, kind, urgent, assignee, person]);
    let of = InCenter::new(&[assignee, person]);
    let is_closed = move || !closed.get().is_empty();
    let list: Pages<Incident> = Pages::new(work, move || {
        let state = if is_closed() { "&closed=true" } else { "" };
        work.center().map(|id| format!("/api/incidents?center_id={id}{state}{}", filters.query()))
    });
    // The number in the menu can be old.
    work.incidents.reload();
    let tab = move |which: bool, name: &'static str| {
        view! {
            <button
                class="chip"
                aria-pressed=move || (is_closed() == which).to_string()
                on:click=move |_| closed.set(if which { "true" } else { "" })
            >
                {name}
            </button>
        }
    };
    let kinds = IncidentKind::ALL.map(|kind| (kind.as_str(), kind_name(kind)));
    let solvers = Signal::derive(move || {
        let people = work.incidents.value().map(|open| open.people).unwrap_or_default();
        let mut choices = choices(people);
        choices.push(Choice::new(NONE, t!("Sin asignar")));
        choices
    });
    view! {
        <header class="title">
            <h1>{t!("Incidencias")}</h1>
            <div class="actions">
                <CenterChoice />
                <button class="primary" on:click=move |_| adding.set(true)>{t!("Reportar incidencia")}</button>
            </div>
        </header>
        <div class="chips" role="group" aria-label=t!("Ver")>{tab(false, t!("Abiertas"))} {tab(true, t!("Resueltas"))}</div>
        <FilterBar filters>
            <Search filter=text label=t!("Buscar incidencia") placeholder=t!("Buscar por folio, texto o persona") />
            <Period from to />
            <Few label=t!("De qué se trata") filter=kind options=kinds />
            <Few label=t!("Urgencia") filter=urgent any=t!("Todas") options=[("true", t!("Solo urgentes"))] />
            <Picker label=t!("Responsable") choices=solvers value=assignee.value() pick=Callback::new(move |id: String| assignee.set(id)) empty=t!("Todos") clears=true />
            <PersonFilter of filter=person label=t!("Reportó") />
        </FilterBar>
        {list
            .show(move |shown| {
                if shown.is_empty() {
                    let text = match (filters.any(), is_closed()) {
                        (true, _) => t!("Ninguna incidencia coincide."),
                        (false, true) => t!("Todavía no hay incidencias resueltas."),
                        (false, false) => t!("No hay incidencias abiertas."),
                    };
                    return view! { <Nothing text /> }.into_any();
                }
                view! { <Table shown /> }.into_any()
            })}
        {move || {
            // Who can take care of it is optional, so a list that did not arrive stops nobody.
            let people = adding.get().then(|| work.incidents.value().map(|i| i.people).unwrap_or_default())?;
            Some(view! { <NewOne people close=Callback::new(move |()| adding.set(false)) /> })
        }}
    }
}

#[component]
fn Table(shown: Vec<Incident>) -> impl IntoView {
    let rows = shown.into_iter().map(|incident| view! { <Row incident /> }).collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">{t!("Incidencia")}</th>
                        <th scope="col">{t!("Qué pasó")}</th>
                        <th scope="col">{t!("Reportó")}</th>
                        <th scope="col">{t!("Responsable")}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

#[component]
fn Row(incident: Incident) -> impl IntoView {
    let is_closed = incident.closed_at.is_some();
    view! {
        <tr>
            <td data-label=t!("Incidencia")>
                <span class="two">
                    <a class="code" href=format!("/incidencias/{}", incident.code)>{incident.code.clone()}</a>
                    <span class="soft">{kind_name(incident.kind)}</span>
                </span>
            </td>
            <td data-label=t!("Qué pasó")>
                <span class="two">
                    <span class="brief">{incident.description}</span>
                    {(incident.is_urgent && !is_closed).then(|| view! { <span class="badge bad">{t!("Urgente")}</span> })}
                </span>
            </td>
            <td data-label=t!("Reportó")>
                <span class="two"><span>{incident.reported_by}</span><span class="soft">{dates::moment(incident.at)}</span></span>
            </td>
            <td data-label=t!("Responsable")>
                {match incident.assignee {
                    Some((_, name)) => {
                        let solved = incident.closed_at.map(|at| view! { <span class="soft">{t!("Resuelta el {}", dates::moment(at))}</span> });
                        view! { <span class="two"><span>{name}</span>{solved}</span> }.into_any()
                    }
                    None if is_closed => view! { <span class="soft">{incident.closed_at.map(|at| t!("Resuelta el {}", dates::moment(at)))}</span> }.into_any(),
                    None => view! { <span class="badge warn">{t!("Sin asignar")}</span> }.into_any(),
                }}
            </td>
        </tr>
    }
}

#[component]
fn NewOne(people: Vec<(Uuid, String)>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let kind = RwSignal::new(IncidentKind::Ovitrap);
    let description = RwSignal::new(String::new());
    let is_urgent = RwSignal::new(false);
    let assignee = RwSignal::new(String::new());
    let navigate = use_navigate();
    let submit = move || {
        let Some(center_id) = work.center() else { return };
        let body = NewIncident {
            center_id,
            kind: kind.get_untracked(),
            description: description.get_untracked(),
            is_urgent: is_urgent.get_untracked(),
            assignee_id: assignee.get_untracked().parse().ok(),
        };
        let navigate = navigate.clone();
        sending.run(async move { api::post::<String>("/api/incidents", &body).await }, move |code| {
            work.incidents.reload();
            navigate(&format!("/incidencias/{code}"), Default::default());
            tell(t!("Incidencia agregada"));
        });
    };
    let kinds = IncidentKind::ALL
        .map(|kind| view! { <option value=kind.as_str()>{kind_name(kind)}</option> })
        .into_iter()
        .collect_view();
    view! {
        <Panel title=t!("Reportar incidencia") close>
            <Form sending action=t!("Reportar incidencia") submit>
                <div class="field">
                    <label for="incident-kind">{t!("De qué se trata")}</label>
                    <select
                        id="incident-kind"
                        on:change=move |e| kind.set(IncidentKind::parse(&event_target_value(&e)).unwrap_or(IncidentKind::Other))
                    >
                        {kinds}
                    </select>
                </div>
                <LongText label=t!("Qué pasó") value=description />
                <Picker
                    label=t!("Responsable (opcional)")
                    choices=choices(people)
                    value=assignee
                    pick=Callback::new(move |id| assignee.set(id))
                    empty=t!("Sin asignar")
                    clears=true
                />
                <Check label=t!("Es urgente") checked=is_urgent change=Callback::new(move |v| is_urgent.set(v)) />
            </Form>
        </Panel>
    }
}

#[component]
pub fn LongText(label: &'static str, value: RwSignal<String>, #[prop(optional)] optional: bool) -> impl IntoView {
    let id = format!("text-{}", label.to_lowercase().replace(' ', "-"));
    view! {
        <div class="field">
            <label for=id.clone()>{label}</label>
            <textarea id=id rows="4" maxlength="1000" required=!optional bind:value=value></textarea>
        </div>
    }
}

/// What the panel asks before closing or opening again.
#[derive(Clone, Copy, PartialEq)]
enum Asked {
    Close,
    Reopen,
}

#[component]
pub fn IncidentDetail() -> impl IntoView {
    let params = use_params_map();
    let code = Memo::new(move |_| params.read().get("code").unwrap_or_default());
    let path = move || format!("/api/incidents/{}", js_sys::encode_uri_component(&code.get()));
    let work = work();
    let page: Remote<IncidentPage> = remote(work.state, move || Some(path()));
    let asked = RwSignal::new(None::<Asked>);
    // What is being written stays when something else is saved.
    let comment = RwSignal::new(String::new());
    Effect::new(move |_| {
        code.track();
        comment.set(String::new());
    });
    let steps = Signal::derive(move || format!("{}/steps", path()));
    let done = Callback::new(move |()| {
        page.reload();
        work.incidents.reload();
    });
    view! {
        {page.show_after(Shape::Text, move |page| view! { <Detail page steps asked comment done /> })}
        {move || {
            asked
                .get()
                .map(|asked_for| view! { <Reason asked=asked_for steps done close=Callback::new(move |()| asked.set(None)) /> })
        }}
    }
}

#[component]
fn Detail(
    page: IncidentPage,
    steps: Signal<String>,
    asked: RwSignal<Option<Asked>>,
    comment: RwSignal<String>,
    done: Callback<()>,
) -> impl IntoView {
    let IncidentPage { incident, events, people } = page;
    let sending = Sending::new(work().state);
    let send = move |step: IncidentStep| {
        let path = steps.get_untracked();
        let is_comment = matches!(step, IncidentStep::Comment(_));
        sending.run(async move { api::post::<()>(&path, &step).await }, move |()| {
            if is_comment {
                comment.set(String::new());
            }
            done.run(());
        });
    };
    let is_closed = incident.closed_at.is_some();
    let current = incident.assignee.as_ref().map(|(id, _)| *id);
    // Someone who left the center can still be the one in charge.
    let gone = incident.assignee.clone().filter(|(id, _)| people.iter().all(|(other, _)| other != id));
    let in_charge = gone.map_or(t!("Sin asignar").to_owned(), |(_, name)| name);
    let marks: Vec<Mark> = incident
        .location
        .map(|place| Mark {
            id: incident.code.clone(),
            code: incident.code.clone(),
            lat: place.latitude,
            lon: place.longitude,
            look: "selected",
        })
        .into_iter()
        .collect();
    let has_place = !marks.is_empty();
    let marks = Signal::stored(marks);
    let is_urgent = incident.is_urgent;
    name_page(incident.code.clone());
    let first = view! {
        <li>
            <strong>{t!("Reportó la incidencia")}</strong>
            <span class="soft">{format!("{}, {}", incident.reported_by, dates::moment(incident.at))}</span>
        </li>
    };
    view! {
        <header class="title">
            <div class="two">
                <h1>{kind_name(incident.kind)}</h1>
                <span class="chips">
                    <span class="code soft">{incident.code.clone()}</span>
                    {(is_urgent && !is_closed).then(|| view! { <span class="badge bad">{t!("Urgente")}</span> })}
                    {is_closed.then(|| view! { <span class="badge good">{t!("Resuelta")}</span> })}
                </span>
            </div>
            <div class="actions">
                {if is_closed {
                    view! { <button class="secondary" on:click=move |_| asked.set(Some(Asked::Reopen))>{t!("Abrir otra vez")}</button> }
                        .into_any()
                } else {
                    view! {
                        <button class="quiet" disabled=sending.busy on:click=move |_| send(IncidentStep::Urgent(!is_urgent))>
                            {if is_urgent { t!("Ya no es urgente") } else { t!("Marcar como urgente") }}
                        </button>
                        <button class="primary" on:click=move |_| asked.set(Some(Asked::Close))>{t!("Resolver")}</button>
                    }
                        .into_any()
                }}
            </div>
        </header>
        <div class="incident">
            <section class="stack">
                <p class="said">{incident.description}</p>
                <Picker
                    label=t!("Responsable")
                    choices=choices(people)
                    value=Signal::stored(current.map(|id| id.to_string()).unwrap_or_default())
                    pick=Callback::new(move |id: String| {
                        if let Ok(person) = id.parse() {
                            send(IncidentStep::Assign(person));
                        }
                    })
                    empty=in_charge
                    disabled=Signal::derive(move || is_closed || sending.busy.get())
                />
                <p class="message" role="alert">{sending.message}</p>
                {if has_place {
                    view! { <PointMap marks pick=Callback::new(|_| ()) /> }.into_any()
                } else {
                    view! { <p class="soft">{t!("Se reportó sin ubicación.")}</p> }.into_any()
                }}
            </section>
            <section>
                <h2>{t!("Seguimiento")}</h2>
                <div class="trace">
                    <ol>{first} {events.into_iter().map(|event| view! { <Event event /> }).collect_view()}</ol>
                </div>
                <form
                    class="stack comment"
                    on:submit=move |event| {
                        event.prevent_default();
                        send(IncidentStep::Comment(comment.get_untracked()));
                    }
                >
                    <LongText label=t!("Comentario") value=comment />
                    <button class="secondary" disabled=sending.busy>{t!("Agregar comentario")}</button>
                </form>
            </section>
        </div>
    }
}

#[component]
fn Event(event: IncidentEvent) -> impl IntoView {
    let (what, note) = match event.what {
        Happened::Assigned { to } => (t!("Quedó a cargo de {to}"), String::new()),
        Happened::Commented { note } => (t!("Comentó").to_owned(), note),
        Happened::Raised => (t!("Marcó como urgente").to_owned(), String::new()),
        Happened::Lowered => (t!("Quitó lo urgente").to_owned(), String::new()),
        Happened::Closed { note } => (t!("Resolvió la incidencia").to_owned(), note),
        Happened::Reopened { note } => (t!("Abrió otra vez la incidencia").to_owned(), note),
    };
    view! {
        <li>
            <strong>{what}</strong>
            {(!note.is_empty()).then(|| view! { <span class="said">{note}</span> })}
            <span class="soft">{format!("{}, {}", event.person_name, dates::moment(event.at))}</span>
        </li>
    }
}

#[component]
fn Reason(asked: Asked, steps: Signal<String>, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let text = RwSignal::new(String::new());
    let (title, label, help) = match asked {
        Asked::Close => {
            (t!("Resolver incidencia"), t!("Qué se hizo"), t!("Quien la reportó verá esta respuesta en su teléfono."))
        }
        Asked::Reopen => (t!("Abrir otra vez"), t!("Por qué"), t!("La incidencia vuelve a la lista de abiertas.")),
    };
    let submit = move || {
        let note = text.get_untracked();
        let step = if asked == Asked::Close { IncidentStep::Close(note) } else { IncidentStep::Reopen(note) };
        let path = steps.get_untracked();
        sending.run(async move { api::post::<()>(&path, &step).await }, move |()| {
            done.run(());
            close.run(());
            tell(if asked == Asked::Close { t!("Incidencia resuelta") } else { t!("Incidencia abierta otra vez") });
        });
    };
    view! {
        <Panel title close>
            <Form sending action=title submit>
                <p>{help}</p>
                <LongText label value=text />
            </Form>
        </Panel>
    }
}
