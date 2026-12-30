//! The record of a person, and the account of who is using the application.

use aedes_domain::{
    access::{Me, Role, SecondFactor},
    people::{Account, PasswordChange, PersonPaper, PersonRecord, PersonVisit, RECORD_DAYS},
    signatures::{Paper, Side},
};
use leptos::{prelude::*, task::spawn_local};
use leptos_router::hooks::use_params_map;

use crate::parts::Nothing;
use crate::trail::name_page;
use crate::words::{ChooseLanguage, language, t};
use crate::{
    State, api, dates,
    feedback::tell,
    inventory::amount,
    measures::{count, number},
    parts::{Form, Panel, Remote, Sending, Shape, TextField, remote, work},
    people::{Edit, role_name},
    signatures::paper_folio,
};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Open {
    Access,
    Password,
}

#[component]
pub fn PersonPage() -> impl IntoView {
    let work = work();
    let params = use_params_map();
    let record: Remote<PersonRecord> =
        remote(work.state, move || Some(format!("/api/people/{}/record", params.read().get("id").unwrap_or_default())));
    let open = RwSignal::new(None::<Open>);
    let close = Callback::new(move |()| open.set(None));
    let done = Callback::new(move |()| record.reload());
    view! {
        {record
            .show_after(Shape::Figures, move |record| {
                let person = record.person.clone();
                name_page(person.display_name.clone());
                view! {
                    <header class="title">
                        <div class="two">
                            <h1>{person.display_name}</h1>
                            <span class="chips">
                                <span class="soft">{format!("{}, {}", role_name(person.role), person.email)}</span>
                                {(!person.is_active).then(|| view! { <span class="badge">{t!("Sin acceso")}</span> })}
                            </span>
                        </div>
                        {work
                            .is_admin()
                            .then(|| {
                                view! {
                                    <button class="secondary" on:click=move |_| open.set(Some(Open::Access))>{t!("Cambiar acceso")}</button>
                                }
                            })}
                    </header>
                    <Record record />
                }
            })}
        {move || {
            open.get()?;
            record.for_form().map(|record| view! { <Edit person=record.person done close /> })
        }}
    }
}

/// The same for the person and for whoever is in charge of them.
#[component]
fn Record(record: PersonRecord) -> impl IntoView {
    // The pages behind the links are only for who plans.
    let opens = matches!(work().role, Role::Supervisor | Role::Admin);
    let is_field = record.person.role == Role::Field;
    let figure = |shown: bool, label: &'static str, value: i64, detail: String| {
        (shown || value > 0).then(|| {
            view! {
                <div class="figure">
                    <dt>{label}</dt>
                    <dd><strong>{number(value.unsigned_abs() as usize)}</strong></dd>
                    <dd class="soft">{detail}</dd>
                </div>
            }
        })
    };
    let recent = t!("Últimos {RECORD_DAYS} días");
    let figures = [
        figure(is_field, t!("Días trabajados"), record.days_worked, recent.clone()),
        figure(is_field, t!("Visitas"), record.visits, recent.clone()),
        figure(false, t!("Liberaciones"), record.releases, recent.clone()),
        figure(record.person.role == Role::Lab, t!("Bolsas contadas"), record.counts, recent),
        figure(is_field, t!("Visitas por hacer"), record.planned, t!("Desde hoy").to_owned()),
    ];
    let has_figures = figures.iter().any(Option::is_some);
    let centers = if record.person.role.covers_every_center() {
        t!("Todos los centros").to_owned()
    } else {
        record.centers.join(", ")
    };
    let phones = record
        .phones
        .into_iter()
        .map(|phone| match phone.last_seen_at {
            Some(at) => t!("{}, última conexión {}", phone.name, dates::moment(at)),
            None => phone.name,
        })
        .collect::<Vec<_>>()
        .join("; ");
    let goods = record.goods.into_iter().map(|good| {
        let code = good.lot.code;
        let place = opens.then(|| format!("/existencias/{code}"));
        let name = good.lot.supply_name;
        let detail = t!("{code}, desde el {}", dates::moment(good.since));
        line(place, name, detail, amount(good.quantity, good.lot.unit))
    });
    let motorcycles = record.motorcycles.into_iter().map(|motorcycle| {
        let place = opens.then(|| format!("/motos/{}", motorcycle.id));
        let detail = t!("{}, desde el {}", motorcycle.plate, dates::moment(motorcycle.since));
        line(place, motorcycle.name, detail, t!("Moto"))
    });
    let held: Vec<_> = motorcycles.chain(goods).collect();
    view! {
        {has_figures.then(|| view! { <dl class="figures">{figures.into_iter().collect_view()}</dl> })}
        <section class="stack">
            <h2>{t!("A su cargo")}</h2>
            {if held.is_empty() {
                view! { <Nothing text=t!("No tiene insumos ni moto.") /> }.into_any()
            } else {
                view! { <ul class="rows">{held}</ul> }.into_any()
            }}
        </section>
        {(!record.papers.is_empty()).then(|| view! { <Papers papers=record.papers opens /> })}
        {(!record.last_visits.is_empty()).then(|| view! { <LastVisits visits=record.last_visits opens /> })}
        <section class="stack">
            <h2>{t!("Datos")}</h2>
            <dl class="facts plain">
                <dt>{t!("Centros")}</dt>
                <dd>{centers}</dd>
                <dt>{t!("Entró el")}</dt>
                <dd>{dates::full(dates::day_of(record.joined_at))}</dd>
                {(is_field || !phones.is_empty())
                    .then(|| {
                        let phones = if phones.is_empty() { t!("Sin conectar").to_owned() } else { phones };
                        view! { <dt>{t!("Teléfono")}</dt><dd>{phones}</dd> }
                    })}
            </dl>
        </section>
    }
}

/// A row that opens a page, or only says something to who cannot open it.
fn line(place: Option<String>, name: String, detail: String, end: impl IntoView + 'static) -> AnyView {
    let inside = view! {
        <span class="two"><span>{name}</span><span class="soft">{detail}</span></span>
        <span class="end">{end}</span>
    };
    match place {
        Some(place) => view! { <li><a class="row" href=place>{inside}</a></li> }.into_any(),
        None => view! { <li class="row">{inside}</li> }.into_any(),
    }
}

#[component]
fn Papers(papers: Vec<PersonPaper>, opens: bool) -> impl IntoView {
    let rows = papers
        .into_iter()
        .map(|paper| {
            let folder = if paper.paper == Paper::Voucher { "/movimientos" } else { "/motos/carta" };
            let name = match (paper.paper, paper.side) {
                (Paper::Voucher, Side::Gives) => t!("Devolución de insumos"),
                (Paper::Voucher, _) => t!("Entrega de insumos"),
                (Paper::Loan, _) => t!("Carta responsiva de moto"),
                (Paper::Return, _) => t!("Devolución de moto"),
            };
            let place = opens.then(|| format!("{folder}/{}", paper.folio));
            let detail = format!("{}, {}", paper_folio(paper.paper, paper.folio), dates::moment(paper.at));
            let (signed_at, is_awaited) = (paper.signed_at, paper.is_awaited);
            let end = match signed_at {
                Some(at) => {
                    let text = t!("Firmó el {}", dates::moment(at));
                    view! { <span class="soft">{text}</span> }.into_any()
                }
                None if is_awaited => view! { <span class="badge warn">{t!("Por firmar")}</span> }.into_any(),
                None => view! { <span class="soft">{t!("Sin firma")}</span> }.into_any(),
            };
            line(place, name.to_owned(), detail, end)
        })
        .collect_view();
    view! { <section class="stack"><h2>{t!("Documentos")}</h2><ul class="rows">{rows}</ul></section> }
}

#[component]
fn LastVisits(visits: Vec<PersonVisit>, opens: bool) -> impl IntoView {
    let rows = visits
        .into_iter()
        .map(|visit| {
            let place = opens.then(|| format!("/historial/{}", visit.point_code));
            let detail = format!("{}, {}", visit.point_code, dates::moment(visit.at));
            let end = visit.bag_code.map_or(t!("Sin bolsa").to_owned(), |code| t!("Bolsa {code}"));
            line(place, visit.point_name, detail, end)
        })
        .collect_view();
    view! { <section class="stack"><h2>{t!("Últimas visitas")}</h2><ul class="rows">{rows}</ul></section> }
}

/// Everyone has this page, whatever they do.
#[component]
pub fn AccountPage() -> impl IntoView {
    let state = work().state;
    let me: Me = expect_context();
    let account: Remote<Account> = remote(state, || Some("/api/me/account".to_owned()));
    let record: Remote<PersonRecord> = remote(state, || Some("/api/me/record".to_owned()));
    let open = RwSignal::new(None::<Open>);
    let close = Callback::new(move |()| open.set(None));
    let sending = Sending::new(state);
    let close_others = move |_| {
        sending.run(async { api::post::<()>("/api/me/sessions/close", &()).await }, move |()| {
            account.reload();
            tell(t!("Las otras sesiones se cerraron"));
        });
    };
    let (name, email) = (me.display_name.clone(), me.email.clone());
    // The same steps as when an admin enters for the first time.
    let me = StoredValue::new(me);
    let protect = move |_| state.set(State::In(Me { second_factor: SecondFactor::Enroll, ..me.get_value() }));
    view! {
        <header class="title">
            <div class="two"><h1>{name}</h1><span class="soft">{email}</span></div>
        </header>
        <section class="stack">
            <h2>{t!("Seguridad")}</h2>
            {account
                .show(move |account| {
                    let others = usize::try_from(account.other_sessions).unwrap_or(0);
                    let second = if account.has_second_factor {
                        view! { <span class="soft">{t!("Activo")}</span> }.into_any()
                    } else {
                        view! { <button class="secondary" on:click=protect>{t!("Activar")}</button> }.into_any()
                    };
                    view! {
                        <ul class="rows">
                            <li class="row">
                                <span class="two">
                                    <span>{t!("Contraseña")}</span>
                                    <span class="soft">{t!("Al cambiarla se cierran tus otras sesiones")}</span>
                                </span>
                                <button
                                    class="secondary"
                                    aria-label=t!("Cambiar contraseña")
                                    on:click=move |_| open.set(Some(Open::Password))
                                >
                                    {t!("Cambiar")}
                                </button>
                            </li>
                            <li class="row">
                                <span class="two">
                                    <span>{t!("Código al entrar")}</span>
                                    <span class="soft">{t!("Además de tu contraseña, pide un código de una app en tu teléfono")}</span>
                                </span>
                                {second}
                            </li>
                            <li class="row">
                                <span class="two">
                                    <span>{t!("Idioma")}</span>
                                    <span class="soft">{t!("Solo cambia en este navegador")}</span>
                                </span>
                                <div class="language"><ChooseLanguage nothing=t!("El de la organización") /></div>
                            </li>
                            <li class="row">
                                <span class="two">
                                    <span>{t!("Otras sesiones")}</span>
                                    <span class="soft">
                                        {if others == 0 {
                                            t!("Tu cuenta solo está abierta aquí").to_owned()
                                        } else {
                                            count(others, t!("sesión abierta en otro lugar"), t!("sesiones abiertas en otros lugares"))
                                        }}
                                    </span>
                                </span>
                                {(others > 0)
                                    .then(|| {
                                        view! {
                                            <button class="secondary" disabled=sending.busy on:click=close_others>{t!("Cerrarlas")}</button>
                                        }
                                    })}
                            </li>
                        </ul>
                    }
                })}
            <Show when=move || !sending.message.get().is_empty()>
                <p class="message" role="alert">{sending.message}</p>
            </Show>
        </section>
        <ByEmail />
        {record.show(|record| view! { <Record record /> })}
        {move || open.get().map(|_| view! { <ChangePassword account close /> })}
    }
}

/// Nothing when the server does not write emails, or when the notices of this person arrive on the phone.
#[component]
fn ByEmail() -> impl IntoView {
    let sending = Sending::new(work().state);
    let wants = RwSignal::new(None::<bool>);
    spawn_local(async move {
        wants.set(api::get::<Option<bool>>("/api/notices/email").await.ok().flatten());
    });
    let change = move |on: bool| {
        let request = async move { api::put::<()>("/api/notices/email", &on).await };
        sending.run(request, move |()| {
            wants.set(Some(on));
            tell(if on { t!("Te escribiremos por correo") } else { t!("Ya no te escribiremos por correo") });
        });
    };
    let action = move || if wants.get() == Some(true) { t!("Apagar") } else { t!("Activar") };
    view! {
        <Show when=move || wants.get().is_some()>
            <section class="stack">
                <h2>{t!("Avisos")}</h2>
                <ul class="rows">
                    <li class="row">
                        <span class="two">
                            <span>{t!("Avisos por correo")}</span>
                            <span class="soft">
                                {move || if wants.get() == Some(true) {
                                    t!("Te escribimos lo que no has visto aquí después de 10 minutos, y al momento lo urgente")
                                } else {
                                    t!("Apagados. Los avisos siguen en la campana")
                                }}
                            </span>
                        </span>
                        <button
                            class="secondary"
                            disabled=sending.busy
                            aria-label=move || format!("{}: {}", t!("Avisos por correo"), action())
                            on:click=move |_| change(wants.get_untracked() != Some(true))
                        >
                            {action}
                        </button>
                    </li>
                </ul>
                <Show when=move || !sending.message.get().is_empty()>
                    <p class="message" role="alert">{sending.message}</p>
                </Show>
            </section>
        </Show>
    }
}

#[component]
fn ChangePassword(account: Remote<Account>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let (current, new) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let submit = move || {
        let body = PasswordChange { current: current.get_untracked(), new: new.get_untracked(), language: language() };
        sending.run(async move { api::post::<()>("/api/me/password", &body).await }, move |()| {
            account.reload();
            close.run(());
            tell(t!("Contraseña cambiada"));
        });
    };
    view! {
        <Panel title=t!("Cambiar contraseña") close>
            <Form sending action=t!("Cambiar contraseña") submit>
                <TextField label=t!("Contraseña actual") value=current kind="password" complete="current-password" />
                <TextField label=t!("Contraseña nueva") value=new kind="password" complete="new-password" />
                <p class="soft">{t!("Al menos 12 caracteres. Una frase larga es más fácil de recordar.")}</p>
            </Form>
        </Panel>
    }
}
