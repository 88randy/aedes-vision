//! Versions of the phone app: uploading one, sending it a little at a time and seeing how each phone does.

use aedes_domain::{
    app::{AppPhone, AppVersion, AppVersionChange, AppVersionDetail, Audience, MAX_APP_BYTES},
    developer::Client,
};
use leptos::{ev, prelude::*};
use leptos_router::hooks::{use_navigate, use_params_map};
use uuid::Uuid;

use super::{VERSIONS, state};
use crate::trail::name_page;
use crate::words::t;
use crate::{
    api,
    dates::{day_of, full, moment},
    feedback::tell,
    measures::{count, megabytes, number},
    parts::{Form, Nothing, Panel, Remote, Sending, remote},
};

const APPS: &str = "/api/developer/apps";

#[component]
pub fn Versions() -> impl IntoView {
    let versions: Remote<Vec<AppVersion>> = remote(state(), || Some(APPS.to_owned()));
    let adding = RwSignal::new(false);
    view! {
        <header class="title">
            <h1>{t!("Versiones")}</h1>
            <button class="primary" on:click=move |_| adding.set(true)>{t!("Subir versión")}</button>
        </header>
        <p class="soft">{t!("La app de los teléfonos. Se sube aquí y cada teléfono la instala al terminar su jornada.")}</p>
        {versions
            .show(|versions| {
                if versions.is_empty() {
                    return view! { <Nothing text=t!("Sube el APK que genera la publicación para mandarlo a los teléfonos.") /> }
                        .into_any();
                }
                let rows = versions
                    .into_iter()
                    .map(|version| {
                        let day = full(day_of(version.created_at));
                        let reached = (version.sent > 0).then(|| {
                            let all = count(version.sent, t!("teléfono"), t!("teléfonos"));
                            t!("{} de {all}", number(version.updated))
                        });
                        view! {
                            <li>
                                <a class="row" href=format!("{VERSIONS}/{}", version.id)>
                                    <span class="two"><span>{version.name.clone()}</span><span class="soft">{day}</span></span>
                                    <span class="end">{badges(&version)}<span class="soft">{reached}</span></span>
                                </a>
                            </li>
                        }
                    })
                    .collect_view();
                view! { <ul class="rows">{rows}</ul> }.into_any()
            })}
        <Show when=move || adding.get()>
            <Upload close=Callback::new(move |()| adding.set(false)) />
        </Show>
    }
}

/// Only what is out of the ordinary.
fn badges(version: &AppVersion) -> impl IntoView + use<> {
    let is_unsent = version.sent == 0 && !version.is_for_everyone;
    let state = match version {
        AppVersion { stopped_at: Some(_), .. } => Some(t!("Detenida").to_owned()),
        _ if is_unsent => Some(t!("Sin enviar").to_owned()),
        AppVersion { failed: 1.., .. } => Some(t!("{} con problema", number(version.failed))),
        _ => None,
    };
    let required = version.is_required.then(|| t!("Obligatoria").to_owned());
    [state, required].into_iter().flatten().map(|text| view! { <span class="badge">{text}</span> }).collect_view()
}

/// The words for the people who use it, and whether they can go on without it.
#[component]
fn About(notes: RwSignal<String>, is_required: RwSignal<bool>) -> impl IntoView {
    view! {
        <div class="field">
            <label for="notes">{t!("Qué cambió")}</label>
            <textarea id="notes" rows="4" maxlength="1000" bind:value=notes></textarea>
            <span class="soft">{t!("Lo lee quien usa el teléfono.")}</span>
        </div>
        <label class="check">
            <input type="checkbox" bind:checked=is_required />
            <span class="two">
                <span>{t!("Obligatoria")}</span>
                <span class="soft">{t!("Se descarga también con datos y se instala antes de la siguiente jornada")}</span>
            </span>
        </label>
    }
}

#[component]
fn Upload(close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(state());
    let (notes, is_required) = (RwSignal::new(String::new()), RwSignal::new(false));
    let file = StoredValue::new_local(None::<web_sys::File>);
    let chosen = RwSignal::new(None::<String>);
    let navigate = StoredValue::new(use_navigate());
    let choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        file.set_value(input.files().and_then(|files| files.get(0)));
        chosen.set(file.with_value(|file| file.as_ref().map(web_sys::File::name)));
        sending.message.set("");
    };
    let submit = move || {
        let Some(file) = file.get_value() else { return sending.message.set(t!("Elige el archivo APK.")) };
        if file.size() > MAX_APP_BYTES as f64 {
            return sending.message.set(api::explain("app_too_large"));
        }
        let change = AppVersionChange {
            notes: notes.get_untracked(),
            is_required: is_required.get_untracked(),
            is_stopped: false,
        };
        let request = async move {
            let id: Uuid = api::upload(APPS, file).await?;
            api::put::<()>(&format!("{APPS}/{id}"), &change).await.map(|()| id)
        };
        sending.run(request, move |id| {
            close.run(());
            tell(t!("Versión subida"));
            navigate.with_value(|go| go(&format!("{VERSIONS}/{id}"), Default::default()));
        });
    };
    let action =
        Signal::derive(move || if sending.busy.get() { t!("Subiendo…") } else { t!("Subir versión") }.to_owned());
    view! {
        <Panel title=t!("Subir versión") close>
            <Form sending action submit>
                <div class="field">
                    <label class="file">
                        <input type="file" aria-label=t!("Archivo APK") accept=".apk,application/vnd.android.package-archive" on:change=choose />
                        <span>{move || chosen.get().unwrap_or_else(|| t!("Elegir archivo APK").to_owned())}</span>
                    </label>
                    <span class="soft">{t!("Al subirlo se revisa su firma. Todavía no llega a ningún teléfono.")}</span>
                </div>
                <About notes is_required />
            </Form>
        </Panel>
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Open {
    Send,
    Edit,
    Stop,
}

#[component]
pub fn Version() -> impl IntoView {
    let params = use_params_map();
    let path = Signal::derive(move || format!("{APPS}/{}", params.read().get("id").unwrap_or_default()));
    let detail: Remote<AppVersionDetail> = remote(state(), move || Some(path.get()));
    // Phones answer on their own.
    if let Ok(timer) = set_interval_with_handle(move || detail.reload(), std::time::Duration::from_secs(15)) {
        on_cleanup(move || timer.clear());
    }
    let open = RwSignal::new(None::<Open>);
    let close = Callback::new(move |()| open.set(None));
    let sending = Sending::new(state());
    // The same version with something else.
    let change = move |change: AppVersionChange, told: &'static str| {
        let path = path.get_untracked();
        sending.run(async move { api::put::<()>(&path, &change).await }, move |()| {
            open.set(None);
            detail.reload();
            tell(told);
        });
    };
    view! {
        {detail
            .show(move |AppVersionDetail { version, phones }| {
                name_page(version.name.clone());
                let resume = {
                    let version = version.clone();
                    move |_| change(as_change(&version, false), t!("Envío reanudado"))
                };
                let is_stopped = version.stopped_at.is_some();
                let can_send = !version.is_for_everyone;
                let stopped = version.stopped_at.map(|at| {
                    let day = full(day_of(at));
                    let text = t!("Detenida desde el {day}. Ningún teléfono la recibe. Los que ya la tienen la conservan hasta que subas una más nueva.");
                    view! { <p class="card">{text}</p> }
                });
                let waiting = version.sent - version.updated - version.failed;
                let about = format!("{}, {}", full(day_of(version.created_at)), megabytes(version.size));
                view! {
                    <header class="title">
                        <div class="two">
                            <h1>{t!("Versión {}", version.name)}</h1>
                            <span class="chips"><span class="soft">{about}</span>{badges(&version)}</span>
                        </div>
                        <span class="actions">
                            <button class="quiet" on:click=move |_| open.set(Some(Open::Edit))>{t!("Editar")}</button>
                            {if is_stopped {
                                view! { <button class="primary" disabled=sending.busy on:click=resume>{t!("Reanudar envío")}</button> }
                                    .into_any()
                            } else {
                                view! {
                                    <button class="quiet" on:click=move |_| open.set(Some(Open::Stop))>{t!("Detener envío")}</button>
                                    {can_send
                                        .then(|| {
                                            view! {
                                                <button class="primary" on:click=move |_| open.set(Some(Open::Send))>{t!("Enviar")}</button>
                                            }
                                        })}
                                }
                                    .into_any()
                            }}
                        </span>
                    </header>
                    {stopped}
                    {(!version.notes.is_empty()).then(|| view! { <p class="said">{version.notes.clone()}</p> })}
                    <dl class="figures">
                        <div class="figure"><dt class="soft">{t!("Teléfonos al día")}</dt><dd><strong>{number(version.updated)}</strong></dd></div>
                        <div class="figure"><dt class="soft">{t!("Pendientes")}</dt><dd><strong>{number(waiting)}</strong></dd></div>
                        <div class="figure"><dt class="soft">{t!("Con problema")}</dt><dd><strong>{number(version.failed)}</strong></dd></div>
                    </dl>
                    <section class="stack">
                        <h2>{if version.is_for_everyone { t!("Todos los teléfonos") } else { t!("Teléfonos que la reciben") }}</h2>
                        <Phones phones is_stopped />
                    </section>
                }
            })}
        {move || {
            let shown = open.get()?;
            // News that arrive meanwhile do not erase what is being written.
            let AppVersionDetail { version, phones } = untrack(|| detail.value())?;
            Some(match shown {
                Open::Send => view! { <Send path=path.get_untracked() phones detail close /> }.into_any(),
                Open::Edit => view! { <Edit version sending change=Callback::new(move |new| change(new, t!("Cambios guardados"))) close /> }.into_any(),
                Open::Stop => {
                    let stop = move || change(as_change(&version, true), t!("Envío detenido"));
                    view! {
                        <Panel title=t!("Detener envío") close>
                            <Form sending action=t!("Detener envío") submit=stop>
                                <p>{t!("Los teléfonos que faltan ya no la reciben. Los que ya la tienen la conservan: para corregirlos, sube una versión más nueva.")}</p>
                            </Form>
                        </Panel>
                    }
                        .into_any()
                }
            })
        }}
    }
}

fn as_change(version: &AppVersion, is_stopped: bool) -> AppVersionChange {
    AppVersionChange { notes: version.notes.clone(), is_required: version.is_required, is_stopped }
}

#[component]
fn Phones(phones: Vec<AppPhone>, is_stopped: bool) -> impl IntoView {
    let mut phones: Vec<_> = phones.into_iter().filter(|phone| phone.is_sent).collect();
    if phones.is_empty() {
        return view! { <Nothing text=t!("Todavía no llega a ninguno. Envíala primero a un teléfono de prueba.") /> }
            .into_any();
    }
    // What needs someone goes first.
    phones.sort_by_key(|phone| (phone.problem.is_none(), phone.is_updated));
    let rows = phones
        .into_iter()
        .map(|phone| {
            let about = match &phone.app_name {
                Some(version) => format!("{}, {}", phone.client_name, t!("versión {version}")),
                None => phone.client_name.clone(),
            };
            let problem = phone.problem.as_deref().map(|code| view! { <span class="badge">{explain(code)}</span> });
            let told = match (&phone.problem, phone.is_updated, phone.last_seen_at) {
                (None, true, _) => t!("Al día").to_owned(),
                (None, false, Some(at)) if !is_stopped => t!("Pendiente. Última conexión: {}", moment(at)),
                _ => String::new(),
            };
            view! {
                <li class="row">
                    <span class="two"><span>{phone.name}</span><span class="soft">{about}</span></span>
                    <span class="end">{problem}<span class="soft">{told}</span></span>
                </li>
            }
        })
        .collect_view();
    view! { <ul class="rows">{rows}</ul> }.into_any()
}

/// Why Android did not install it.
fn explain(code: &str) -> &'static str {
    match code {
        "storage" => t!("Sin espacio en el teléfono"),
        "blocked" => t!("El teléfono no permite instalarla"),
        "conflict" => t!("Tiene una app con otra firma"),
        "incompatible" => t!("No es compatible con el teléfono"),
        _ => t!("No se pudo instalar"),
    }
}

#[component]
fn Edit(
    version: AppVersion,
    sending: Sending,
    change: Callback<AppVersionChange>,
    close: Callback<()>,
) -> impl IntoView {
    let (notes, is_required) = (RwSignal::new(version.notes), RwSignal::new(version.is_required));
    let is_stopped = version.stopped_at.is_some();
    let submit = move || {
        change.run(AppVersionChange {
            notes: notes.get_untracked(),
            is_required: is_required.get_untracked(),
            is_stopped,
        });
    };
    view! {
        <Panel title=t!("Editar") close>
            <Form sending action=t!("Guardar cambios") submit><About notes is_required /></Form>
        </Panel>
    }
}

#[derive(Clone, Copy, PartialEq)]
enum To {
    Phone,
    Client,
    Everyone,
}

#[component]
fn Send(path: String, phones: Vec<AppPhone>, detail: Remote<AppVersionDetail>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(state());
    let clients: Remote<Vec<Client>> = remote(state(), || Some("/api/developer/organizations".to_owned()));
    let to = RwSignal::new(To::Phone);
    let chosen = RwSignal::new(String::new());
    let phones = StoredValue::new(phones);
    let path = StoredValue::new(format!("{path}/send"));
    let submit = move || {
        let id = chosen.get_untracked().parse::<Uuid>();
        let audience = match (to.get_untracked(), id) {
            (To::Everyone, _) => Audience::Everyone,
            (To::Phone, Ok(id)) => Audience::Phone(id),
            (To::Client, Ok(id)) => Audience::Client(id),
            _ => return,
        };
        let path = path.get_value();
        sending.run(async move { api::post::<()>(&path, &audience).await }, move |()| {
            close.run(());
            detail.reload();
            tell(t!("Versión enviada"));
        });
    };
    let choices = [
        (To::Phone, t!("Un teléfono"), t!("Para probarla antes que nadie")),
        (To::Client, t!("Una empresa"), t!("A todos sus teléfonos, también los que conecte después")),
        (To::Everyone, t!("Todos"), t!("También será la que instalen los teléfonos nuevos")),
    ]
    .map(|(value, name, about)| {
        let choose = move |_| {
            chosen.set(String::new());
            to.set(value);
        };
        view! {
            <label class="check">
                <input type="radio" name="to" prop:checked=move || to.get() == value on:change=choose />
                <span class="two"><span>{name}</span><span class="soft">{about}</span></span>
            </label>
        }
    })
    .collect_view();
    let which = move || {
        let (label, first, options): (_, _, Vec<(Uuid, String)>) = match to.get() {
            To::Everyone => return None,
            To::Phone => (
                t!("Teléfono"),
                t!("Elige el teléfono"),
                phones.with_value(|all| {
                    all.iter()
                        .filter(|p| !p.is_sent)
                        .map(|p| (p.id, format!("{}, {}", p.name, p.client_name)))
                        .collect()
                }),
            ),
            To::Client => (
                t!("Empresa"),
                t!("Elige la empresa"),
                clients.value().unwrap_or_default().into_iter().map(|c| (c.id, c.name)).collect(),
            ),
        };
        let options =
            options.into_iter().map(|(id, name)| view! { <option value=id.to_string()>{name}</option> }).collect_view();
        Some(view! {
            <div class="field">
                <label for="which">{label}</label>
                <select id="which" required on:change=move |e| chosen.set(event_target_value(&e))>
                    <option value="">{first}</option>
                    {options}
                </select>
            </div>
        })
    };
    view! {
        <Panel title=t!("Enviar") close>
            <Form sending action=t!("Enviar versión") submit>
                <fieldset><legend>{t!("A quién")}</legend>{choices}</fieldset>
                {which}
            </Form>
        </Panel>
    }
}
