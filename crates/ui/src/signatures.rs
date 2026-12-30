//! Signing with a finger, a pen or a mouse, and the signatures of each paper.

use aedes_domain::signatures::{
    Drawing, HEIGHT, MAX_POINTS, NewSignature, Paper, Side, Signer, Unsigned, UnsignedList, WIDTH,
};
use leptos::{ev::PointerEvent, prelude::*};
use wasm_bindgen::JsCast;

use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    filters::{Filter, FilterBar, Filters, Search},
    measures::number,
    parts::{Ask, Form, Remote, Sending, remote, work},
};

/// Closer points add nothing to the line.
const STEP: f64 = 4.0;
/// How many papers to sign are in sight before asking for the rest.
const FEW: usize = 5;

fn view_box() -> String {
    format!("0 0 {WIDTH} {HEIGHT}")
}

/// Where the pointer is inside the box, however large it is on this screen.
fn position(event: &PointerEvent) -> Option<(u16, u16)> {
    let pad: web_sys::Element = event.current_target()?.dyn_into().ok()?;
    let area = pad.get_bounding_client_rect();
    let place = |at: f64, start: f64, size: f64, limit: u16| {
        ((at - start) / size * f64::from(limit)).round().clamp(0.0, f64::from(limit)) as u16
    };
    Some((
        place(event.client_x().into(), area.left(), area.width(), WIDTH),
        place(event.client_y().into(), area.top(), area.height(), HEIGHT),
    ))
}

#[component]
pub fn SignaturePad(drawing: RwSignal<Drawing>, #[prop(into)] label: String) -> impl IntoView {
    // The palm also touches the screen, and only the first touch draws.
    let drawn_by = StoredValue::new(None::<i32>);
    let down = move |event: PointerEvent| {
        if drawn_by.get_value().is_some() || event.button() != 0 {
            return;
        }
        event.prevent_default();
        let Some(at) = position(&event) else { return };
        if let Some(pad) = event.current_target().and_then(|pad| pad.dyn_into::<web_sys::Element>().ok()) {
            let _ = pad.set_pointer_capture(event.pointer_id());
        }
        drawn_by.set_value(Some(event.pointer_id()));
        drawing.update(|drawing| {
            if drawing.points() < MAX_POINTS {
                drawing.0.push(vec![at]);
            }
        });
    };
    let moving = move |event: PointerEvent| {
        if drawn_by.get_value() != Some(event.pointer_id()) {
            return;
        }
        let Some((x, y)) = position(&event) else { return };
        let is_far =
            |last: &(u16, u16)| (f64::from(last.0) - f64::from(x)).hypot(f64::from(last.1) - f64::from(y)) >= STEP;
        let adds = drawing.with_untracked(|drawing| {
            drawing.points() < MAX_POINTS && drawing.0.last().and_then(|line| line.last()).is_some_and(is_far)
        });
        if adds {
            drawing.update(|drawing| drawing.0.last_mut().into_iter().for_each(|line| line.push((x, y))));
        }
    };
    let up = move |event: PointerEvent| {
        if drawn_by.get_value() == Some(event.pointer_id()) {
            drawn_by.set_value(None);
        }
    };
    let is_empty = move || drawing.with(|drawing| drawing.0.is_empty());
    view! {
        <div class="pad">
            <svg
                viewBox=view_box()
                role="img"
                aria-label=label
                on:pointerdown=down
                on:pointermove=moving
                on:pointerup=up
                on:pointercancel=up
            >
                <path class="line" d=format!("M40 {y}H{}", WIDTH - 40, y = HEIGHT - 60)></path>
                <path class="ink" d=move || drawing.with(Drawing::path)></path>
            </svg>
            <button type="button" class="quiet" disabled=is_empty on:click=move |_| drawing.set(Drawing::default())>
                {t!("Borrar")}
            </button>
        </div>
    }
}

#[component]
fn Ink(drawing: Drawing) -> impl IntoView {
    view! {
        <svg viewBox=view_box() role="img" aria-label=t!("Firma")>
            <path class="ink" d=drawing.path()></path>
        </svg>
    }
}

fn side_name(side: Side) -> &'static str {
    match side {
        Side::Gives => t!("Entregó"),
        Side::Receives => t!("Recibió"),
        Side::Records => t!("Registró"),
    }
}

/// `F-000012`
pub fn paper_folio(paper: Paper, number: i32) -> String {
    match paper {
        Paper::Voucher => format!("F-{number:06}"),
        Paper::Loan | Paper::Return => format!("R-{number:06}"),
    }
}

/// Who signed, and who can sign now. What stays unsigned prints as a line to sign by hand.
#[component]
pub fn Signers(paper: Paper, folio: i32) -> impl IntoView {
    let path = StoredValue::new(format!("/api/signatures/{}/{folio}", paper.as_str()));
    let signers: Remote<Vec<Signer>> = remote(work().state, move || Some(path.get_value()));
    let signing = RwSignal::new(None::<Signer>);
    let close = Callback::new(move |()| signing.set(None));
    view! {
        {signers
            .show(move |signers| {
                let all = signers.into_iter().map(|signer| view! { <One signer signing /> }).collect_view();
                view! { <div class="signers">{all}</div> }
            })}
        {move || {
            signing
                .get()
                .map(|signer| {
                    view! { <Sign signer path=path.get_value() done=Callback::new(move |()| signers.reload()) close /> }
                })
        }}
    }
}

#[component]
fn One(signer: Signer, signing: RwSignal<Option<Signer>>) -> impl IntoView {
    let asked = signer.clone();
    let name = signer.signature.as_ref().map(|s| s.by.clone()).or(signer.name);
    let when = signer.signature.as_ref().map(|signature| {
        let place = signature.in_front_of.as_ref().map(|name| t!(", en la pantalla de {name}")).unwrap_or_default();
        view! { <span class="soft">{dates::moment(signature.at)}{place}</span> }
    });
    let mark = match signer.signature {
        Some(signature) => view! { <div class="mark"><Ink drawing=signature.drawing /></div> }.into_any(),
        None if signer.can_sign => {
            let class = if signer.is_awaited { "primary no-print" } else { "secondary no-print" };
            view! { <div class="mark"><button class=class on:click=move |_| signing.set(Some(asked.clone()))>{t!("Firmar")}</button></div> }
                .into_any()
        }
        None => view! { <div class="mark"><span class="soft no-print">{t!("Sin firmar")}</span></div> }.into_any(),
    };
    view! {
        <section>
            {mark}
            <strong>{format!("{}{}", side_name(signer.side), name.map(|n| format!(": {n}")).unwrap_or_default())}</strong>
            {when}
        </section>
    }
}

#[component]
fn Sign(signer: Signer, path: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let drawing = RwSignal::new(Drawing::default());
    // The problem was the drawing that is changing now.
    Effect::new(move |_| {
        drawing.track();
        sending.message.set("");
    });
    // Whoever is in front of the screen has to know whose signature it is.
    let title = match signer.name.filter(|_| signer.is_awaited) {
        Some(name) => t!("Firma de {name}"),
        None => t!("Tu firma").to_owned(),
    };
    let submit = move || {
        let (path, body) = (path.clone(), NewSignature { side: signer.side, drawing: drawing.get_untracked() });
        sending.run(async move { api::post::<()>(&path, &body).await }, move |()| {
            done.run(());
            close.run(());
            tell(t!("Firma guardada"));
        });
    };
    view! {
        <Ask title close>
            <Form sending action=t!("Guardar firma") submit>
                <SignaturePad drawing label=t!("Firma aquí") />
            </Form>
        </Ask>
    }
}

/// What someone received or gave back and has not signed.
#[component]
pub fn ToSign(papers: &'static [Paper]) -> impl IntoView {
    let work = work();
    let text = Filter::here("text");
    let filters = Filters::new([text]);
    let of_motorcycles = !papers.contains(&Paper::Voucher);
    let unsigned: Remote<UnsignedList> = remote(work.state, move || {
        let query = filters.query();
        work.center().map(|id| format!("/api/unsigned?center_id={id}&motorcycles={of_motorcycles}{query}"))
    });
    // The papers are the way to the rest of the page, so only the newest are in sight.
    let is_whole = RwSignal::new(false);
    let total = Memo::new(move |before: Option<&i64>| {
        let found = unsigned.value().map(|list| list.total);
        if filters.any() { before.copied().unwrap_or(0) } else { found.or(before.copied()).unwrap_or(0) }
    });
    let list = move || {
        unsigned.value().map(|UnsignedList { rows, .. }| {
            if rows.is_empty() {
                return view! { <p class="soft">{t!("Ningún documento coincide.")}</p> }.into_any();
            }
            let shown = if is_whole.get() { rows.len() } else { FEW };
            let rows = rows
                .into_iter()
                .take(shown)
                .map(|Unsigned { paper, folio, at, side, person_name }| {
                    let path = if paper == Paper::Voucher { "/movimientos" } else { "/motos/carta" };
                    let what = match (side, &person_name) {
                        (_, None) => t!("llegó de otro centro"),
                        (Side::Gives, _) => t!("devolución"),
                        _ => t!("entrega"),
                    };
                    view! {
                        <li>
                            <a class="row" href=format!("{path}/{folio}")>
                                <span class="two">
                                    <span>{person_name.unwrap_or_else(|| t!("Este centro").to_owned())}</span>
                                    <span class="soft">{format!("{}, {what}, {}", paper_folio(paper, folio), dates::moment(at))}</span>
                                </span>
                            </a>
                        </li>
                    }
                })
                .collect_view();
            view! { <ul class="rows">{rows}</ul> }.into_any()
        })
    };
    let has_more = Memo::new(move |_| total.get() > FEW as i64);
    view! {
        <Show when=move || total.with(|total| *total > 0)>
            <section class="stack">
                <h2>{t!("Por firmar")} ": " {move || number(total.get().unsigned_abs() as usize)}</h2>
                <Show when=move || has_more.get()>
                    <FilterBar filters>
                        <Search filter=text label=t!("Buscar documento por firmar") placeholder=t!("Folio o persona") />
                    </FilterBar>
                </Show>
                {list}
                <Show when=move || has_more.get() && !filters.any()>
                    <button class="secondary rest" on:click=move |_| is_whole.update(|whole| *whole = !*whole)>
                        {move || if is_whole.get() { t!("Ver menos") } else { t!("Ver todos") }}
                    </button>
                </Show>
            </section>
        </Show>
    }
}
