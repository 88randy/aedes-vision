//! What this person should know, behind a bell. Opening it is enough to have seen it.

use std::time::Duration;

use aedes_domain::notices::{IncidentNews, Looked, News, Notice};
use leptos::{html, prelude::*, task::spawn_local};

use crate::{
    api, dates,
    measures::number,
    parts::{Icon, Remote, remote, work},
    shell::close_menus,
    words::t,
};

const BELL: &str = "M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15L6 16ZM10 21h4";
const REST: Duration = Duration::from_secs(60);

#[component]
pub fn Bell() -> impl IntoView {
    let notices: Remote<Vec<Notice>> = remote(work().state, || Some("/api/notices".to_owned()));
    let is_open = RwSignal::new(false);
    let list = NodeRef::<html::Div>::new();
    let fresh = Memo::new(move |_| notices.value().unwrap_or_default().iter().filter(|notice| notice.is_new).count());
    // What is being read does not change under the eyes.
    let refresh = move || {
        if !is_open.get_untracked() {
            notices.reload();
        }
    };
    if let Ok(timer) = set_interval_with_handle(refresh, REST) {
        on_cleanup(move || timer.clear());
    }
    let turn = move |_| {
        let opened = list.get_untracked().is_some_and(|list| list.matches(":popover-open").unwrap_or(false));
        is_open.set(opened);
        if !opened {
            notices.reload();
            return;
        }
        let newest = notices.value().and_then(|all| all.first().filter(|notice| notice.is_new).map(|notice| notice.at));
        if let Some(until) = newest {
            // If it does not arrive they only stay marked as new.
            spawn_local(async move {
                let _ = api::post::<()>("/api/notices/seen", &Looked { until }).await;
            });
        }
    };
    let label = move || match fresh.get() {
        0 => t!("Avisos").to_owned(),
        fresh => t!("Avisos, {} sin ver", number(fresh)),
    };
    view! {
        <button class="square bell" popovertarget="notices" aria-label=label>
            <Icon path=BELL />
            {move || (fresh.get() > 0 && !is_open.get()).then(|| view! { <span class="count" aria-hidden="true">{number(fresh.get())}</span> })}
        </button>
        <div class="notices" id="notices" popover="auto" node_ref=list on:toggle=turn>
            <h2>{t!("Avisos")}</h2>
            {move || match notices.value() {
                Some(all) if !all.is_empty() => {
                    view! { <ul>{all.into_iter().map(|notice| view! { <Row notice /> }).collect_view()}</ul> }.into_any()
                }
                Some(_) => view! { <p class="soft">{t!("No hay avisos de los últimos 30 días.")}</p> }.into_any(),
                None => view! { <p class="soft">{notices.problem().unwrap_or(t!("Cargando"))}</p> }.into_any(),
            }}
        </div>
    }
}

#[component]
fn Row(notice: Notice) -> impl IntoView {
    let Notice { at, is_new, what, .. } = notice;
    let when = view! {
        <span class="soft">{dates::moment(at)}{is_new.then(|| view! { <span class="badge">{t!("Nuevo")}</span> })}</span>
    };
    match what {
        News::Announced { body } => view! {
            <li>
                <article><strong>{t!("Equipo de desarrollo")}</strong><p class="said">{body}</p>{when}</article>
            </li>
        }
        .into_any(),
        News::Incident { code, person, text, step } => {
            let title = match step {
                IncidentNews::Reported => t!("{} reportó la incidencia {}", person, code),
                IncidentNews::Assigned => t!("{} te asignó la incidencia {}", person, code),
                IncidentNews::Commented => t!("{} comentó en la incidencia {}", person, code),
                IncidentNews::Closed => t!("{} resolvió la incidencia {}", person, code),
                IncidentNews::Reopened => t!("{} volvió a abrir la incidencia {}", person, code),
            };
            view! {
                <li>
                    <a href=format!("/incidencias/{code}") on:click=|_| close_menus()>
                        <strong>{title}</strong>
                        <span class="brief">{text}</span>
                        {when}
                    </a>
                </li>
            }
            .into_any()
        }
        News::Heat { center, highest, started_on, ended_on } => view! {
            <li>
                <a href="/wolbachia" on:click=|_| close_menus()>
                    <strong>{t!("Calor en {}", center)}</strong>
                    <span class="brief">
                        {t!(
                            "Del {} al {} la temperatura llegó a {} °C. Una medición de Wolbachia de las semanas que siguen se lee con eso en mente.",
                            dates::day(started_on),
                            dates::day(ended_on),
                            crate::measures::decimals(highest, 1),
                        )}
                    </span>
                    {when}
                </a>
            </li>
        }
        .into_any(),
    }
}
