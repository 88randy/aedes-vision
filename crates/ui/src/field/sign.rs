//! Signing for what this person received or gave back, with or without signal.

use aedes_domain::{
    phone::SignPaper,
    signatures::{Drawing, FieldPaper, PaperContent, Side},
};
use leptos::prelude::*;
use serde_json::json;

use super::{Problem, Screen, bridge::call, shared};
use crate::words::t;
use crate::{
    dates,
    feedback::tell,
    inventory::{amount, kind_name},
    measures::road,
    signatures::{SignaturePad, paper_folio},
};

fn title(paper: &FieldPaper) -> &'static str {
    match &paper.content {
        PaperContent::Voucher { .. } if paper.side == Side::Receives => t!("Insumos que recibiste"),
        PaperContent::Voucher { .. } => t!("Cierre de tu día"),
        PaperContent::Loan { .. } => t!("Moto que recibiste"),
        PaperContent::Return { .. } => t!("Moto que devolviste"),
    }
}

#[component]
pub fn ToSign(papers: Vec<FieldPaper>) -> impl IntoView {
    let shared = shared();
    (!papers.is_empty()).then(|| {
        let rows = papers
            .into_iter()
            .map(|paper| {
                let about = format!("{}, {}", paper.other_name, dates::moment(paper.at));
                let name = title(&paper);
                view! {
                    <li>
                        <button class="row" disabled=shared.busy on:click=move |_| shared.open(Screen::Sign(paper.clone()))>
                            <span class="two"><span>{name}</span><span class="soft">{about}</span></span>
                        </button>
                    </li>
                }
            })
            .collect_view();
        view! { <section class="stack"><h2>{t!("Por firmar")}</h2><ul class="rows">{rows}</ul></section> }
    })
}

#[component]
pub fn Sign(paper: FieldPaper) -> impl IntoView {
    let shared = shared();
    let drawing = RwSignal::new(Drawing::default());
    let (kind, folio) = (paper.paper(), paper.folio);
    let save = move |_| {
        shared.run(async move {
            let signature = SignPaper { paper: kind, folio, drawing: drawing.get_untracked() };
            call::<()>("sign", &json!({ "today": dates::today(), "signature": signature })).await?;
            shared.finish().await;
            tell(t!("Firma guardada"));
            Ok(())
        });
    };
    let name = title(&paper);
    let motorcycle = |name: String, odometer: i32, note: Option<String>| {
        view! {
            <p>{t!("{name}, con {}", road(odometer))}</p>
            {note.map(|note| view! { <p class="said">{note}</p> })}
        }
    };
    let receives = paper.side == Side::Receives;
    let content = match paper.content {
        PaperContent::Voucher { lines } => {
            let rows = lines
                .into_iter()
                .map(|line| {
                    let kind = (!receives).then(|| format!("{}, ", kind_name(line.kind)));
                    view! {
                        <li class="row">
                            <span class="two">
                                <span>{line.supply_name}</span>
                                <span class="soft">{kind}<span class="code">{line.lot_code}</span></span>
                            </span>
                            <strong class="end">{amount(line.quantity.into(), line.unit)}</strong>
                        </li>
                    }
                })
                .collect_view();
            view! { <ul class="rows">{rows}</ul> }.into_any()
        }
        PaperContent::Loan { motorcycle: name, odometer, note, terms } => {
            view! { {motorcycle(name, odometer, note)} <p class="terms">{terms}</p> }.into_any()
        }
        PaperContent::Return { motorcycle: name, odometer, note } => motorcycle(name, odometer, note).into_any(),
    };
    let is_ready = move || drawing.with(|drawing| drawing.check().is_ok());
    view! {
        <main class="phone">
            <h1>{name}</h1>
            <p class="soft">
                <span class="code">{paper_folio(kind, folio)}</span>
                {format!(", {}, {}", paper.other_name, dates::moment(paper.at))}
            </p>
            {content}
            <SignaturePad drawing label=t!("Firma aquí") />
            <footer>
                <Problem />
                <button class="primary" disabled=move || !is_ready() || shared.busy.get() on:click=save>
                    {t!("Guardar firma")}
                </button>
                <button class="quiet" disabled=shared.busy on:click=move |_| shared.back()>{t!("Volver")}</button>
            </footer>
        </main>
    }
}
