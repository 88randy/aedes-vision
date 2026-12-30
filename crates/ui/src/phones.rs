//! Phones of the field staff: connecting one, what it records and disconnecting it.

use std::time::Duration;

use aedes_domain::{
    app::FirstApp,
    field::{Device, DeviceChange, LocationMode, NewDevice, NewDeviceCode, Pairing},
    points::FieldPerson,
};
use leptos::prelude::*;
use leptos_router::components::A;
use uuid::Uuid;

use crate::picker::{Choice, Picker};
use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, Search},
    parts::{Form, Nothing, Panel, Remote, Sending, TextField, matches, remote, work},
    qr::Qr,
};

/// Without a word for this long, something is wrong with a phone.
const QUIET_DAYS: i64 = 7;

fn modes() -> [(LocationMode, &'static str, &'static str); 2] {
    [
        (LocationMode::Visits, t!("Solo al guardar una visita"), t!("Comprueba que la visita fue en el punto")),
        (LocationMode::Full, t!("Todo el recorrido"), t!("Mientras la jornada está abierta. Usa más batería")),
    ]
}

#[derive(Clone)]
enum Open {
    Connect,
    Phone(Device),
}

#[component]
pub fn Phones() -> impl IntoView {
    let phones: Remote<Vec<Device>> = remote(work().state, || Some("/api/devices".to_owned()));
    let open = RwSignal::new(None::<Open>);
    let close = Callback::new(move |()| {
        open.set(None);
        phones.reload();
    });
    let [text, state, app] = ["text", "state", "app"].map(Filter::new);
    let filters = Filters::new([text, state, app]);
    let versions = Signal::derive(move || {
        let mut names: Vec<_> = phones.value().unwrap_or_default().into_iter().filter_map(|p| p.app_name).collect();
        names.sort_unstable();
        names.dedup();
        names.into_iter().rev().map(|name| Choice::new(&name, name.clone())).collect::<Vec<_>>()
    });
    view! {
        <header class="title">
            <h1>{t!("Teléfonos")}</h1>
            <button class="primary" on:click=move |_| open.set(Some(Open::Connect))>{t!("Conectar teléfono")}</button>
        </header>
        {phones.show(move |list| {
            if list.is_empty() {
                return view! { <Nothing text=t!("Conecta el teléfono de cada persona de campo.") /> }.into_any();
            }
            let list = StoredValue::new(list);
            let rows = move || {
                let (search, state, app) = (text.get(), state.get(), app.get());
                let quiet = dates::now() - time::Duration::days(QUIET_DAYS);
                let takes = |phone: &&Device| {
                    let is_there = match state.as_str() {
                        "connected" => phone.is_connected,
                        "waiting" => !phone.is_connected,
                        "quiet" => phone.is_connected && phone.last_seen_at.is_none_or(|at| at < quiet),
                        "failed" => phone.has_app_problem,
                        _ => true,
                    };
                    is_there && matches(&search, &phone.person_name, &phone.name) && (app.is_empty() || phone.app_name.as_ref() == Some(&app))
                };
                let shown: Vec<_> = list.with_value(|list| list.iter().filter(takes).cloned().collect());
                if shown.is_empty() {
                    return view! { <Nothing text=t!("Ningún teléfono coincide.") /> }.into_any();
                }
                let rows = shown
                .into_iter()
                .map(|phone| {
                    let edit = phone.clone();
                    let about = match &phone.app_name {
                        Some(version) => format!("{}, {}", phone.name, t!("versión {version}")),
                        None => phone.name.clone(),
                    };
                    let seen = phone.last_seen_at.map(|at| t!("Última conexión: {}", dates::moment(at)));
                    view! {
                        <li>
                            <button class="row" on:click=move |_| open.set(Some(Open::Phone(edit.clone())))>
                                <span class="two"><span>{phone.person_name}</span><span class="soft">{about}</span></span>
                                <span class="end">
                                    {phone.has_app_problem.then(|| view! { <span class="badge">{t!("No se pudo actualizar")}</span> })}
                                    {(!phone.is_connected).then(|| view! { <span class="badge">{t!("Sin conectar")}</span> })}
                                    <span class="soft">{seen}</span>
                                </span>
                            </button>
                        </li>
                    }
                })
                .collect_view();
                view! { <ul class="rows">{rows}</ul> }.into_any()
            };
            view! {
                <FilterBar filters>
                    <Search filter=text label=t!("Buscar teléfono") placeholder=t!("Persona o teléfono") />
                    <Few
                        label=t!("Estado")
                        filter=state
                        options=[
                            ("connected", t!("Conectados")),
                            ("waiting", t!("Sin conectar")),
                            ("quiet", t!("Sin señal en 7 días")),
                            ("failed", t!("No se pudo actualizar")),
                        ]
                    />
                    <Picker label=t!("Versión") choices=versions value=app.value() pick=Callback::new(move |name: String| app.set(name)) empty=t!("Todas") clears=true />
                </FilterBar>
                {rows}
            }
                .into_any()
        })}
        {move || {
            open.get()
                .map(|which| match which {
                    Open::Connect => view! { <Connect phones close /> }.into_any(),
                    Open::Phone(phone) => view! { <Edit phone close /> }.into_any(),
                })
        }}
    }
}

#[component]
fn Mode(mode: RwSignal<LocationMode>) -> impl IntoView {
    let choices = modes()
        .iter()
        .map(|(value, name, about)| {
            let value = *value;
            view! {
                <label class="check">
                    <input type="radio" name="mode" prop:checked=move || mode.get() == value on:change=move |_| mode.set(value) />
                    <span class="two"><span>{*name}</span><span class="soft">{*about}</span></span>
                </label>
            }
        })
        .collect_view();
    view! { <fieldset><legend>{t!("Qué ubicación registra")}</legend>{choices}</fieldset> }
}

#[component]
fn Connect(phones: Remote<Vec<Device>>, close: Callback<()>) -> impl IntoView {
    let state = work().state;
    let sending = Sending::new(state);
    let people: Remote<Vec<FieldPerson>> = remote(state, || Some("/api/devices/people".to_owned()));
    let person = RwSignal::new(String::new());
    let name = RwSignal::new(String::new());
    let mode = RwSignal::new(LocationMode::Visits);
    let code = RwSignal::new(None::<NewDeviceCode>);
    let submit = move || {
        let Ok(person_id) = person.get_untracked().parse::<Uuid>() else { return };
        let body = NewDevice { person_id, name: name.get_untracked(), location_mode: mode.get_untracked() };
        sending.run(async move { api::post("/api/devices", &body).await }, move |new| code.set(Some(new)));
    };
    let form = move || {
        people.show(move |people| {
            if people.is_empty() {
                return view! { <p>{t!("Primero invita a una persona de campo. ")} <A href="/personas">{t!("Ir a Personas")}</A></p> }
                    .into_any();
            }
            let choices: Vec<_> = people.into_iter().map(|p| Choice::new(p.id, p.display_name)).collect();
            view! {
                <Form sending action=t!("Crear código") submit>
                    <Picker
                        label=t!("Quién lo usa")
                        choices
                        value=person
                        pick=Callback::new(move |id| person.set(id))
                        empty=t!("Elige a la persona")
                        required=true
                    />
                    <TextField label=t!("Nombre del teléfono") value=name />
                    <Mode mode />
                </Form>
            }
            .into_any()
        })
    };
    view! {
        <Panel title=t!("Conectar teléfono") close>
            {move || match code.get() {
                None => form().into_any(),
                Some(code) => view! { <Scan code phones close /> }.into_any(),
            }}
        </Panel>
    }
}

/// Where to get the application, once the development team sent a version to everyone.
#[component]
fn Install() -> impl IntoView {
    let first: Remote<Option<FirstApp>> = remote(work().state, || Some("/api/devices/app".to_owned()));
    let open = RwSignal::new(false);
    let link = StoredValue::new(format!("{}/api/aedes-vision.apk", window().location().origin().unwrap_or_default()));
    view! {
        <Show when=move || first.value().flatten().is_some()>
            <button class="quiet" aria-expanded=move || open.get().to_string() on:click=move |_| open.update(|v| *v = !*v)>
                {t!("Instalar la aplicación primero")}
            </button>
            <Show when=move || open.get()>
                <p>{t!("Escanea este código con la cámara del teléfono, descarga el archivo y ábrelo para instalarlo.")}</p>
                <div class="qr"><Qr text=link.get_value() label=t!("Dirección para descargar la aplicación") /></div>
            </Show>
        </Show>
    }
}

/// Waits for the phone to scan the code.
#[component]
fn Scan(code: NewDeviceCode, phones: Remote<Vec<Device>>, close: Callback<()>) -> impl IntoView {
    if let Ok(timer) = set_interval_with_handle(move || phones.reload(), Duration::from_secs(3)) {
        on_cleanup(move || timer.clear());
    }
    let id = code.id;
    let connected = Memo::new(move |_| phones.value().unwrap_or_default().iter().any(|p| p.id == id && p.is_connected));
    let server = window().location().origin().unwrap_or_default();
    let text = Pairing { server, code: code.code }.to_text();
    move || {
        if connected.get() {
            return view! {
                <div class="stack">
                    <p role="status">{t!("El teléfono ya está conectado.")}</p>
                    <button class="primary" on:click=move |_| close.run(())>{t!("Listo")}</button>
                </div>
            }
            .into_any();
        }
        view! {
            <div class="stack">
                <Install />
                <p>{t!("Abre Aedes Vision en el teléfono y escanea este código. Vence en 15 minutos.")}</p>
                <div class="qr large"><Qr text=text.clone() label=t!("Código para conectar el teléfono") /></div>
            </div>
        }
        .into_any()
    }
}

#[component]
fn Edit(phone: Device, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let mode = RwSignal::new(phone.location_mode);
    let id = phone.id;
    let submit = move || {
        let body = DeviceChange { location_mode: mode.get_untracked() };
        sending.run(async move { api::put::<()>(&format!("/api/devices/{id}"), &body).await }, move |()| {
            close.run(());
            tell(t!("Cambios guardados"));
        });
    };
    let revoke = move |_| {
        let request = async move { api::post::<()>(&format!("/api/devices/{id}/revoke"), &()).await };
        sending.run(request, move |()| {
            close.run(());
            tell(t!("Teléfono desconectado"));
        });
    };
    view! {
        <Panel title=phone.name close>
            <p>{phone.person_name}</p>
            <Form sending action=t!("Guardar cambios") submit><Mode mode /></Form>
            <p class="soft">{t!("Al desconectarlo deja de recibir y enviar datos. Para usarlo otra vez hay que escanear un código nuevo.")}</p>
            <button class="quiet" on:click=revoke>{t!("Desconectar teléfono")}</button>
        </Panel>
    }
}
