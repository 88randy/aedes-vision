use aedes_domain::{
    access::Center,
    people::{CenterChange, NewCenter},
};
use leptos::prelude::*;

use crate::{
    api,
    feedback::tell,
    parts::{Check, Form, Panel, Sending, TextField, work},
};

#[component]
pub fn Centers() -> impl IntoView {
    let work = work();
    let open = RwSignal::new(None::<Option<Center>>);
    let close = Callback::new(move |()| open.set(None));
    view! {
        <header class="title">
            <h1>"Centros"</h1>
            <button class="primary" on:click=move |_| open.set(Some(None))>"Agregar centro"</button>
        </header>
        {work.centers.show(move |centers| {
            if centers.is_empty() {
                return view! { <p>"Agrega el primer centro para empezar."</p> }.into_any();
            }
            let rows = centers
                .into_iter()
                .map(|center| {
                    let edit = center.clone();
                    view! {
                        <li>
                            <button class="row" on:click=move |_| open.set(Some(Some(edit.clone())))>
                                <span>{center.name}</span>
                                <span class="end">
                                    {(!center.is_active).then(|| view! { <span class="badge">"Inactivo"</span> })}
                                    <span class="code soft">{center.code}</span>
                                </span>
                            </button>
                        </li>
                    }
                })
                .collect_view();
            view! { <ul class="rows">{rows}</ul> }.into_any()
        })}
        {move || open.get().map(|center| view! { <Edit center close /> })}
    }
}

#[component]
fn Edit(center: Option<Center>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let is_new = center.is_none();
    let id = center.as_ref().map(|c| c.id);
    let code = RwSignal::new(center.as_ref().map(|c| c.code.clone()).unwrap_or_default());
    let name = RwSignal::new(center.as_ref().map(|c| c.name.clone()).unwrap_or_default());
    let active = RwSignal::new(center.is_none_or(|c| c.is_active));
    let submit = move || {
        let (code, name, is_active) = (code.get_untracked(), name.get_untracked(), active.get_untracked());
        let request = async move {
            match id {
                None => api::post::<Center>("/api/centers", &NewCenter { code, name }).await.map(|_| ()),
                Some(id) => api::put(&format!("/api/centers/{id}"), &CenterChange { name, is_active }).await,
            }
        };
        sending.run(request, move |()| {
            work.centers.reload();
            close.run(());
            tell(if is_new { "Centro agregado" } else { "Cambios guardados" });
        });
    };
    view! {
        <Panel title=if is_new { "Agregar centro" } else { "Centro" } close>
            <Form sending action=if is_new { "Agregar centro" } else { "Guardar cambios" } submit>
                <TextField label="Nombre" value=name />
                <TextField label="Clave" value=code disabled=!is_new />
                {(!is_new)
                    .then(|| view! { <Check label="Activo" checked=active change=Callback::new(move |v| active.set(v)) /> })}
            </Form>
        </Panel>
    }
}
